//! Native Aeron Archive foundations.
#![forbid(unsafe_code)]

pub mod transport;

#[cfg(unix)]
pub mod storage;

#[cfg(unix)]
pub mod recording;
