#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

pub mod transport;

#[cfg(unix)]
pub mod storage;

#[cfg(unix)]
pub mod recording;

#[cfg(unix)]
pub mod client;
