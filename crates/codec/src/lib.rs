//! Checked binary layouts for the pinned Aeron Archive schemas.
#![forbid(unsafe_code)]

use std::{error::Error, fmt};

pub mod frame;

#[rustfmt::skip]
mod generated;

pub const HEADER_LENGTH: usize = 8;
pub const ARCHIVE_SCHEMA_ID: u16 = 101;
pub const MARK_SCHEMA_ID: u16 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodecError {
    Truncated,
    UnknownTemplate,
    InvalidVersion,
    InvalidBlockLength,
    VariableFieldTooLong,
    TrailingBytes,
    WrongFieldCount,
    ValueOutOfRange,
}

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Truncated => "buffer is too short",
            Self::UnknownTemplate => "unknown SBE schema or template",
            Self::InvalidVersion => "template is unavailable at the acting version",
            Self::InvalidBlockLength => "fixed fields do not fit the acting block length",
            Self::VariableFieldTooLong => "variable field exceeds the schema limit",
            Self::TrailingBytes => "unexpected bytes after the last field",
            Self::WrongFieldCount => "wrong number of fixed or variable fields",
            Self::ValueOutOfRange => "fixed field value does not fit its encoding",
        })
    }
}

impl Error for CodecError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub block_length: u16,
    pub template_id: u16,
    pub schema_id: u16,
    pub version: u16,
}

impl Header {
    pub fn read(bytes: &[u8]) -> Result<Self, CodecError> {
        let [a, b, c, d, e, f, g, h] = read_at(bytes, 0)?;
        Ok(Self {
            block_length: u16::from_le_bytes([a, b]),
            template_id: u16::from_le_bytes([c, d]),
            schema_id: u16::from_le_bytes([e, f]),
            version: u16::from_le_bytes([g, h]),
        })
    }
}

pub(crate) fn read_at<const N: usize>(bytes: &[u8], offset: usize) -> Result<[u8; N], CodecError> {
    bytes
        .get(offset..)
        .and_then(|tail| tail.first_chunk::<N>())
        .copied()
        .ok_or(CodecError::Truncated)
}

#[derive(Debug, Clone, Copy)]
enum ScalarKind {
    I8,
    I32,
    I64,
}

impl ScalarKind {
    const fn width(self) -> usize {
        match self {
            Self::I8 => 1,
            Self::I32 => 4,
            Self::I64 => 8,
        }
    }

    fn fits(self, value: i64) -> bool {
        match self {
            Self::I8 => i8::try_from(value).is_ok(),
            Self::I32 => i32::try_from(value).is_ok(),
            Self::I64 => true,
        }
    }

    fn read(self, bytes: &[u8], offset: usize) -> Result<i64, CodecError> {
        Ok(match self {
            Self::I8 => i8::from_le_bytes(read_at(bytes, offset)?).into(),
            Self::I32 => i32::from_le_bytes(read_at(bytes, offset)?).into(),
            Self::I64 => i64::from_le_bytes(read_at(bytes, offset)?),
        })
    }
}

#[derive(Debug)]
pub struct FixedField {
    pub name: &'static str,
    pub offset: usize,
    pub since: u16,
    kind: ScalarKind,
    pub null: i64,
}

#[derive(Debug)]
pub struct VariableField {
    pub name: &'static str,
    pub since: u16,
    pub max_length: u32,
}

#[derive(Debug)]
#[non_exhaustive]
pub struct Template {
    pub schema_id: u16,
    pub schema_version: u16,
    pub id: u16,
    pub name: &'static str,
    pub since: u16,
    pub block_length: u16,
    pub fixed: &'static [FixedField],
    pub variable: &'static [VariableField],
}

pub use generated::TEMPLATES;

pub fn template(schema_id: u16, template_id: u16) -> Option<&'static Template> {
    // The two schemas are small and store templates in ascending ID order.
    let schemas = TEMPLATES.partition_point(|entry| entry.schema_id == ARCHIVE_SCHEMA_ID);
    let entries = match schema_id {
        ARCHIVE_SCHEMA_ID => &TEMPLATES[..schemas],
        MARK_SCHEMA_ID => &TEMPLATES[schemas..],
        _ => return None,
    };
    entries
        .binary_search_by_key(&template_id, |entry| entry.id)
        .ok()
        .map(|index| &entries[index])
}

/// A borrowed SBE message whose fixed and known variable fields have been checked.
#[derive(Debug)]
pub struct Message<'a> {
    header: Header,
    template: &'static Template,
    fixed: &'a [u8],
    variable: &'a [u8],
}

impl<'a> Message<'a> {
    pub fn header(&self) -> Header {
        self.header
    }

    pub fn template(&self) -> &'static Template {
        self.template
    }

    /// Reads one complete message. A newer acting version can carry additional fields.
    pub fn decode(bytes: &'a [u8]) -> Result<Self, CodecError> {
        let header = Header::read(bytes)?;
        let body = &bytes[HEADER_LENGTH..];
        let (message, length) = Self::decode_body(header, body)?;
        if length != body.len() && header.version <= message.template.schema_version {
            return Err(CodecError::TrailingBytes);
        }
        Ok(message)
    }

    /// Reads a body with a caller-supplied framing header, for catalog records and mark data.
    /// Returns the known body length so the caller can validate alignment or an enclosing record.
    pub fn decode_body(header: Header, body: &'a [u8]) -> Result<(Self, usize), CodecError> {
        let template =
            template(header.schema_id, header.template_id).ok_or(CodecError::UnknownTemplate)?;
        if header.version < template.since {
            return Err(CodecError::InvalidVersion);
        }
        let block = header.block_length as usize;
        let minimum = if header.version >= template.schema_version {
            template.block_length as usize
        } else {
            template
                .fixed
                .iter()
                .filter(|field| field.since <= header.version)
                .map(|field| field.offset + field.kind.width())
                .max()
                .unwrap_or_default()
        };
        if block < minimum {
            return Err(CodecError::InvalidBlockLength);
        }

        let (fixed, tail) = body.split_at_checked(block).ok_or(CodecError::Truncated)?;
        let mut rest = tail;
        for field in template
            .variable
            .iter()
            .filter(|field| field.since <= header.version)
        {
            (_, rest) = take_variable(rest, field.max_length)?;
        }
        let variable = &tail[..tail.len() - rest.len()];
        Ok((
            Self {
                header,
                template,
                fixed,
                variable,
            },
            body.len() - rest.len(),
        ))
    }

    /// Returns the schema's null value for an indexed fixed field absent in the acting version.
    pub fn fixed(&self, index: usize) -> Option<i64> {
        let field = self.template.fixed.get(index)?;
        if self.header.version < field.since {
            return Some(field.null);
        }
        field.kind.read(self.fixed, field.offset).ok()
    }

    /// Visits variable fields in schema order. Fields absent in the acting version yield `None`.
    pub fn variable(&self) -> impl Iterator<Item = Option<&'a [u8]>> + '_ {
        let mut rest = self.variable;
        self.template.variable.iter().map(move |field| {
            if self.header.version < field.since {
                return None;
            }
            let (value, remaining) = take_variable(rest, field.max_length).ok()?;
            rest = remaining;
            Some(value)
        })
    }
}

fn take_variable(bytes: &[u8], maximum: u32) -> Result<(&[u8], &[u8]), CodecError> {
    let length = u32::from_le_bytes(read_at(bytes, 0)?);
    if length > maximum {
        return Err(CodecError::VariableFieldTooLong);
    }
    bytes[4..]
        .split_at_checked(length as usize)
        .ok_or(CodecError::Truncated)
}

/// Writes a current-version SBE message in schema order into the caller's buffer.
/// Validation completes before writing any bytes. Values are raw scalars and byte fields.
pub fn encode(
    out: &mut [u8],
    template: &'static Template,
    fixed: &[i64],
    variable: &[&[u8]],
) -> Result<usize, CodecError> {
    if fixed.len() != template.fixed.len() || variable.len() != template.variable.len() {
        return Err(CodecError::WrongFieldCount);
    }
    for (field, &value) in template.fixed.iter().zip(fixed) {
        if !field.kind.fits(value) {
            return Err(CodecError::ValueOutOfRange);
        }
    }

    let fixed_end = HEADER_LENGTH + template.block_length as usize;
    let mut end = fixed_end;
    for (field, bytes) in template.variable.iter().zip(variable) {
        if bytes.len() > field.max_length as usize {
            return Err(CodecError::VariableFieldTooLong);
        }
        end = end
            .checked_add(4 + bytes.len())
            .ok_or(CodecError::Truncated)?;
    }
    let out = out.get_mut(..end).ok_or(CodecError::Truncated)?;

    let header = [
        template.block_length,
        template.id,
        template.schema_id,
        template.schema_version,
    ];
    for (destination, value) in out[..HEADER_LENGTH].chunks_exact_mut(2).zip(header) {
        destination.copy_from_slice(&value.to_le_bytes());
    }
    out[HEADER_LENGTH..fixed_end].fill(0);
    for (field, &value) in template.fixed.iter().zip(fixed) {
        let offset = HEADER_LENGTH + field.offset;
        let width = field.kind.width();
        out[offset..offset + width].copy_from_slice(&value.to_le_bytes()[..width]);
    }

    let mut offset = fixed_end;
    for bytes in variable {
        out[offset..offset + 4].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
        offset += 4;
        out[offset..offset + bytes.len()].copy_from_slice(bytes);
        offset += bytes.len();
    }
    Ok(end)
}
