//! Owner-local interface for publishing stored Aeron frames.

use std::{error::Error, fmt};

use aerolith_codec::frame::{
    DATA_HEADER_LENGTH, FRAME_ALIGNMENT, FrameError, FrameHeader, FrameKind, split_frame,
    valid_term_length,
};

/// The outcome of a synchronous publication attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfferOutcome {
    Published,
    BackPressured,
    AdminAction,
    NotConnected,
    Closed,
    MaxPositionExceeded,
}

/// Exclusive replay publication. The owner must serialize calls.
/// Backend buffers and errors stay on the adapter side of this interface.
pub trait ReplayPublication {
    type Error: Error;

    /// Append contiguous aligned data frames from one term. Apply the new publication
    /// identity while preserving flags, reserved values and frame boundaries.
    /// Non-published outcomes consume none of the supplied frames.
    fn offer_block(&mut self, block: &[u8]) -> Result<OfferOutcome, Self::Error>;

    /// Append one padding frame, accounting for the header separately.
    fn append_padding(&mut self, payload_length: usize) -> Result<OfferOutcome, Self::Error>;
}

#[derive(Debug)]
pub enum ForwardError<E> {
    Frame(FrameError),
    Publication(E),
}

impl<E: Error> fmt::Display for ForwardError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Frame(error) => write!(f, "invalid replay block: {error}"),
            Self::Publication(error) => write!(f, "replay publication failed: {error}"),
        }
    }
}

impl<E: Error + 'static> Error for ForwardError<E> {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Frame(error) => Some(error),
            Self::Publication(error) => Some(error),
        }
    }
}

/// Forwards checked segment records through an injected publication adapter.
pub struct ReplayForwarder<P> {
    publication: P,
    position: i64,
    term_length: u32,
}

impl<P: ReplayPublication> ReplayForwarder<P> {
    pub fn new(publication: P, position: i64, term_length: u32) -> Result<Self, FrameError> {
        if !valid_term_length(term_length) {
            return Err(FrameError::InvalidGeometry);
        }
        if position < 0 || position % FRAME_ALIGNMENT as i64 != 0 {
            return Err(FrameError::InvalidPosition);
        }
        Ok(Self {
            publication,
            position,
            term_length,
        })
    }

    pub fn position(&self) -> i64 {
        self.position
    }

    /// Offers one padding frame or one contiguous data block starting at the cursor.
    /// The caller retains the block and can retry when the adapter reports backpressure.
    pub fn forward(&mut self, block: &[u8]) -> Result<OfferOutcome, ForwardError<P::Error>> {
        let first = FrameHeader::read(block).map_err(ForwardError::Frame)?;
        let offset = (self.position & (i64::from(self.term_length) - 1)) as usize;
        if first.term_offset as usize != offset {
            return Err(ForwardError::Frame(FrameError::InvalidPosition));
        }
        let length = validate(block, first).map_err(ForwardError::Frame)?;
        if length > self.term_length as usize - offset {
            return Err(ForwardError::Frame(FrameError::InvalidLength));
        }
        let next = self
            .position
            .checked_add(
                i64::try_from(length).map_err(|_| ForwardError::Frame(FrameError::Overflow))?,
            )
            .ok_or(ForwardError::Frame(FrameError::Overflow))?;

        let outcome = match first.kind {
            FrameKind::Data => self.publication.offer_block(block),
            FrameKind::Padding => self
                .publication
                .append_padding(first.frame_length - DATA_HEADER_LENGTH),
        }
        .map_err(ForwardError::Publication)?;
        if outcome == OfferOutcome::Published {
            self.position = next;
        }
        Ok(outcome)
    }
}

fn validate(block: &[u8], first: FrameHeader) -> Result<usize, FrameError> {
    if first.kind == FrameKind::Padding {
        let length = first.aligned_length()?;
        return if block.len() == DATA_HEADER_LENGTH || block.len() == length {
            Ok(length)
        } else {
            Err(FrameError::InvalidLength)
        };
    }

    let mut rest = block;
    let mut offset = first.term_offset as usize;
    while !rest.is_empty() {
        let (header, frame, tail) = split_frame(rest)?;
        if header.kind != FrameKind::Data
            || header.term_id != first.term_id
            || header.stream_id != first.stream_id
            || header.term_offset as usize != offset
        {
            return Err(FrameError::InvalidPosition);
        }
        offset = offset
            .checked_add(frame.len())
            .ok_or(FrameError::Overflow)?;
        rest = tail;
    }
    Ok(block.len())
}
