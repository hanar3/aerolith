#![no_main]
#![forbid(unsafe_code)]

use aerolith_codec::{Message, frame};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: &[u8]| {
    if let Ok(message) = Message::decode(input) {
        for index in 0..message.template().fixed.len() {
            assert!(message.fixed(index).is_some());
        }
        for _ in message.variable() {}
    }
    if let Ok((header, encoded, rest)) = frame::split_frame(input) {
        assert_eq!(header.aligned_length().unwrap(), encoded.len());
        assert_eq!(input.len(), encoded.len() + rest.len());
    }
});
