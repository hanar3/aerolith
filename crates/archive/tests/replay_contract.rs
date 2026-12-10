use std::collections::VecDeque;
use std::convert::Infallible;

use aerolith_archive::transport::{OfferOutcome, ReplayForwarder, ReplayPublication};

#[derive(Debug, PartialEq, Eq)]
enum Attempt {
    Block(Vec<u8>),
    Padding(usize),
}

struct DeterministicPublication<'a> {
    outcomes: VecDeque<OfferOutcome>,
    attempts: &'a mut Vec<Attempt>,
}

impl ReplayPublication for DeterministicPublication<'_> {
    type Error = Infallible;

    fn offer_block(&mut self, block: &[u8]) -> Result<OfferOutcome, Self::Error> {
        self.attempts.push(Attempt::Block(block.to_vec()));
        Ok(self.outcomes.pop_front().unwrap())
    }

    fn append_padding(&mut self, payload_length: usize) -> Result<OfferOutcome, Self::Error> {
        self.attempts.push(Attempt::Padding(payload_length));
        Ok(self.outcomes.pop_front().unwrap())
    }
}

fn frame(length: i32, kind: u16, offset: i32) -> [u8; 64] {
    let mut bytes = [0; 64];
    bytes[..4].copy_from_slice(&length.to_le_bytes());
    bytes[5] = 0xc0;
    bytes[6..8].copy_from_slice(&kind.to_le_bytes());
    bytes[8..12].copy_from_slice(&offset.to_le_bytes());
    bytes[20..24].copy_from_slice(&11i32.to_le_bytes());
    bytes[24..32].copy_from_slice(&39i64.to_le_bytes());
    bytes
}

#[test]
fn replay_retries_block_before_advancing_or_appending_padding() {
    let mut attempts = Vec::new();
    let adapter = DeterministicPublication {
        outcomes: [
            OfferOutcome::BackPressured,
            OfferOutcome::Published,
            OfferOutcome::Published,
        ]
        .into(),
        attempts: &mut attempts,
    };
    let mut replay = ReplayForwarder::new(adapter, 1_024, 65_536).unwrap();
    let frame = frame(55, 1, 1_024);
    assert_eq!(replay.forward(&frame).unwrap(), OfferOutcome::BackPressured);
    assert_eq!(replay.position(), 1_024);
    assert_eq!(replay.forward(&frame).unwrap(), OfferOutcome::Published);
    assert_eq!(replay.position(), 1_088);

    let padding = self::frame(160, 0, 1_088);
    assert_eq!(
        replay.forward(&padding[..32]).unwrap(),
        OfferOutcome::Published
    );
    assert_eq!(replay.position(), 1_248);
    assert_eq!(
        attempts,
        [
            Attempt::Block(frame.to_vec()),
            Attempt::Block(frame.to_vec()),
            Attempt::Padding(128)
        ]
    );
}

#[test]
fn invalid_block_and_overflow_do_not_reach_the_adapter() {
    let mut attempts = Vec::new();
    let adapter = DeterministicPublication {
        outcomes: VecDeque::new(),
        attempts: &mut attempts,
    };
    let mut replay = ReplayForwarder::new(adapter, i64::MAX & !31, 65_536).unwrap();
    assert!(replay.forward(&frame(55, 1, 65_504)).is_err());
    assert!(replay.forward(&frame(55, 1, 1)[..56]).is_err());
    assert_eq!(replay.position(), i64::MAX & !31);
    assert!(attempts.is_empty());
}

#[test]
fn replay_accepts_partial_padding_header_at_term_boundary_then_data_in_the_next_term() {
    let mut attempts = Vec::new();
    let adapter = DeterministicPublication {
        outcomes: [OfferOutcome::Published, OfferOutcome::Published].into(),
        attempts: &mut attempts,
    };
    let mut replay = ReplayForwarder::new(adapter, 65_472, 65_536).unwrap();
    assert!(replay.forward(&frame(96, 0, 65_472)[..32]).is_err());
    assert_eq!(replay.position(), 65_472);
    assert_eq!(
        replay.forward(&frame(64, 0, 65_472)[..32]).unwrap(),
        OfferOutcome::Published
    );
    assert_eq!(replay.position(), 65_536);
    let mut next = frame(55, 1, 0);
    next[20..24].copy_from_slice(&12i32.to_le_bytes());
    assert_eq!(replay.forward(&next).unwrap(), OfferOutcome::Published);
    assert_eq!(replay.position(), 65_600);
    assert_eq!(
        attempts,
        [Attempt::Padding(32), Attempt::Block(next.to_vec())]
    );
}
