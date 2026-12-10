//! Aeron Data and Padding frames stored in Archive segments.

use std::{error::Error, fmt};

use crate::{CodecError, read_at};

pub const FRAME_ALIGNMENT: usize = 32;
pub const DATA_HEADER_LENGTH: usize = 32;
pub const TERM_MIN_LENGTH: u32 = 64 * 1024;
pub const TERM_MAX_LENGTH: u32 = 1024 * 1024 * 1024;

pub fn valid_term_length(length: u32) -> bool {
    length.is_power_of_two() && (TERM_MIN_LENGTH..=TERM_MAX_LENGTH).contains(&length)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameError {
    Truncated,
    InvalidLength,
    InvalidVersion,
    InvalidType,
    InvalidGeometry,
    InvalidPosition,
    Overflow,
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Truncated => "truncated Aeron frame",
            Self::InvalidLength => "invalid Aeron frame length",
            Self::InvalidVersion => "unsupported Aeron frame version",
            Self::InvalidType => "expected Aeron data or padding",
            Self::InvalidGeometry => "invalid term or segment length",
            Self::InvalidPosition => "invalid Aeron position",
            Self::Overflow => "Aeron position overflow",
        })
    }
}

impl Error for FrameError {}

impl From<CodecError> for FrameError {
    fn from(_: CodecError) -> Self {
        Self::Truncated
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameKind {
    Padding,
    Data,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameHeader {
    pub frame_length: usize,
    pub kind: FrameKind,
    pub flags: u8,
    pub term_offset: i32,
    pub session_id: i32,
    pub stream_id: i32,
    pub term_id: i32,
    pub reserved_value: i64,
}

impl FrameHeader {
    pub fn read(bytes: &[u8]) -> Result<Self, FrameError> {
        let header = bytes
            .get(..DATA_HEADER_LENGTH)
            .ok_or(FrameError::Truncated)?;
        let length = i32::from_le_bytes(read_at(header, 0)?);
        if length < DATA_HEADER_LENGTH as i32 {
            return Err(FrameError::InvalidLength);
        }
        if header[4] != 0 {
            return Err(FrameError::InvalidVersion);
        }
        let kind = match u16::from_le_bytes(read_at(header, 6)?) {
            0 => FrameKind::Padding,
            1 => FrameKind::Data,
            _ => return Err(FrameError::InvalidType),
        };
        Ok(Self {
            frame_length: length as usize,
            kind,
            flags: header[5],
            term_offset: i32::from_le_bytes(read_at(header, 8)?),
            session_id: i32::from_le_bytes(read_at(header, 12)?),
            stream_id: i32::from_le_bytes(read_at(header, 16)?),
            term_id: i32::from_le_bytes(read_at(header, 20)?),
            reserved_value: i64::from_le_bytes(read_at(header, 24)?),
        })
    }

    pub fn aligned_length(self) -> Result<usize, FrameError> {
        self.frame_length
            .checked_add(FRAME_ALIGNMENT - 1)
            .map(|length| length & !(FRAME_ALIGNMENT - 1))
            .ok_or(FrameError::Overflow)
    }
}

/// Splits the next stored frame. Padding's header is physically significant, but
/// its full aligned length remains part of the logical position and segment extent.
pub fn split_frame(bytes: &[u8]) -> Result<(FrameHeader, &[u8], &[u8]), FrameError> {
    let header = FrameHeader::read(bytes)?;
    let (frame, tail) = bytes
        .split_at_checked(header.aligned_length()?)
        .ok_or(FrameError::Truncated)?;
    Ok((header, frame, tail))
}

pub fn segment_base_position(
    start: i64,
    position: i64,
    term_length: u32,
    segment_length: u32,
) -> Result<i64, FrameError> {
    if !valid_term_length(term_length)
        || !valid_term_length(segment_length)
        || segment_length < term_length
    {
        return Err(FrameError::InvalidGeometry);
    }
    if start < 0 || position < start {
        return Err(FrameError::InvalidPosition);
    }
    let term_base = start & !(i64::from(term_length) - 1);
    let offset = (position - term_base) & !(i64::from(segment_length) - 1);
    // The rounded-down result is bounded by the input position.
    Ok(term_base + offset)
}
