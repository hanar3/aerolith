#![cfg(unix)]

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::io;
use std::path::PathBuf;
use std::rc::Rc;

use aerolith_archive::recording::{
    BlockPoll, ImageInfo, RecordingArchive, RecordingConfig, RecordingTransport,
};
use aerolith_archive::storage::{ArchiveStorage, RecordingId, StorageConfig};
use aerolith_archive::transport::OfferOutcome;
use aerolith_codec::{ARCHIVE_SCHEMA_ID, Message, encode, template};

#[derive(Default)]
struct State {
    requests: VecDeque<Vec<u8>>,
    responses: Vec<Vec<u8>>,
    subscriptions: BTreeMap<i64, String>,
    blocks: VecDeque<Vec<u8>>,
    counters: BTreeMap<i64, i64>,
    backpressure: bool,
    ended: bool,
    reject_registration: bool,
    consumed: usize,
    next: i64,
}

#[derive(Clone)]
struct Transport(Rc<RefCell<State>>);

impl RecordingTransport for Transport {
    fn subscribe(&mut self, channel: &str, _: i32) -> io::Result<i64> {
        let mut state = self.0.borrow_mut();
        state.next += 1;
        let id = state.next;
        state.subscriptions.insert(id, channel.into());
        Ok(id)
    }

    fn remove_subscription(&mut self, subscription: i64) -> io::Result<()> {
        self.0.borrow_mut().subscriptions.remove(&subscription);
        Ok(())
    }

    fn images(&mut self, subscription: i64, _: usize, out: &mut Vec<i64>) -> io::Result<bool> {
        let state = self.0.borrow();
        if subscription == 1 {
            out.push(10);
        } else if state.reject_registration {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "registration rejected",
            ));
        } else if state.subscriptions.contains_key(&subscription) {
            out.push(11);
        }
        Ok(true)
    }

    fn image_info(&mut self, _: i64, _: i64) -> io::Result<Option<ImageInfo>> {
        Ok(Some(ImageInfo {
            join_position: 0,
            initial_term_id: 15,
            term_length: 65_536,
            mtu_length: 1024,
            session_id: 33,
            source_identity: "aeron:ipc".into(),
        }))
    }

    fn poll_control(&mut self, _: i64, _: i64, out: &mut [u8]) -> io::Result<Option<usize>> {
        let Some(message) = self.0.borrow_mut().requests.pop_front() else {
            return Ok(None);
        };
        out[..message.len()].copy_from_slice(&message);
        Ok(Some(message.len()))
    }

    fn poll_block(
        &mut self,
        _: i64,
        _: i64,
        _: usize,
        mut consume: impl FnMut(&[u8]) -> bool,
    ) -> io::Result<BlockPoll> {
        let mut state = self.0.borrow_mut();
        if let Some(block) = state.blocks.front() {
            if consume(block) {
                state.blocks.pop_front();
                state.consumed += 1;
                return Ok(BlockPoll::Consumed);
            }
        } else if state.ended {
            return Ok(BlockPoll::EndOfImage);
        }
        Ok(BlockPoll::Idle)
    }

    fn publication(&mut self, _: &str, _: i32) -> io::Result<i64> {
        Ok(42)
    }

    fn offer(&mut self, _: i64, message: &[u8]) -> io::Result<OfferOutcome> {
        let mut state = self.0.borrow_mut();
        if state.backpressure {
            return Ok(OfferOutcome::BackPressured);
        }
        state.responses.push(message.into());
        Ok(OfferOutcome::Published)
    }

    fn remove_publication(&mut self, _: i64) -> io::Result<()> {
        Ok(())
    }

    fn add_counter(&mut self, type_id: i32, key: &[u8], _: &str) -> io::Result<i64> {
        assert_eq!(type_id, 100);
        assert_eq!(&key[..8], &0i64.to_le_bytes());
        assert_eq!(&key[8..12], &33i32.to_le_bytes());
        assert_eq!(&key[key.len() - 8..], &1i64.to_le_bytes());
        Ok(88)
    }

    fn set_counter(&mut self, counter: i64, position: i64) -> io::Result<bool> {
        self.0.borrow_mut().counters.insert(counter, position);
        Ok(true)
    }

    fn remove_counter(&mut self, counter: i64) -> io::Result<()> {
        self.0.borrow_mut().counters.remove(&counter);
        Ok(())
    }
}

struct Scenario {
    archive: Option<RecordingArchive<Transport>>,
    state: Rc<RefCell<State>>,
    path: PathBuf,
}

impl Scenario {
    fn new(label: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("aerolith-recording-{}-{label}", std::process::id()));
        fs::create_dir(&path).unwrap();
        let storage = ArchiveStorage::open(
            &path,
            StorageConfig {
                archive_id: 1,
                ..StorageConfig::default()
            },
        )
        .unwrap();
        let state = Rc::new(RefCell::new(State::default()));
        let archive = RecordingArchive::new(
            Transport(Rc::clone(&state)),
            storage,
            RecordingConfig {
                segment_length: 65_536,
                ..RecordingConfig::default()
            },
        )
        .unwrap();
        Self {
            archive: Some(archive),
            state,
            path,
        }
    }

    fn send(&mut self, id: u16, fixed: &[i64], variable: &[&[u8]]) {
        let mut buffer = [0; 256];
        let size = encode(
            &mut buffer,
            template(ARCHIVE_SCHEMA_ID, id).unwrap(),
            fixed,
            variable,
        )
        .unwrap();
        self.state
            .borrow_mut()
            .requests
            .push_back(buffer[..size].to_vec());
    }

    fn connect(&mut self) {
        self.send(
            58,
            &[20, 31, (1 << 16) | (12 << 8)],
            &[b"aeron:ipc", b"", b""],
        );
    }

    fn tick(&mut self) {
        self.archive.as_mut().unwrap().do_work().unwrap();
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        drop(self.archive.take());
        fs::remove_dir_all(&self.path).unwrap();
    }
}

fn frame() -> Vec<u8> {
    let mut bytes = vec![0; 64];
    bytes[..4].copy_from_slice(&36i32.to_le_bytes());
    bytes[5..8].copy_from_slice(&[0xc0, 1, 0]);
    bytes[12..16].copy_from_slice(&33i32.to_le_bytes());
    bytes[16..20].copy_from_slice(&44i32.to_le_bytes());
    bytes[20..24].copy_from_slice(&15i32.to_le_bytes());
    bytes[32..36].copy_from_slice(b"test");
    bytes
}

#[test]
fn recording_signals_and_progress_follow_storage_through_backpressure_and_auto_stop() {
    let mut scenario = Scenario::new("lifecycle");
    scenario.state.borrow_mut().backpressure = true;
    scenario.connect();
    scenario.tick();
    assert!(scenario.state.borrow().responses.is_empty());
    scenario.state.borrow_mut().backpressure = false;
    scenario.tick();

    scenario.send(
        63,
        &[1, 21, 44, 0, 1],
        &[b"aeron:udp?endpoint=localhost:9000|mtu=1024"],
    );
    scenario.tick();
    scenario.state.borrow_mut().blocks.push_back(frame());
    scenario.tick();
    assert_eq!(
        scenario.state.borrow().subscriptions[&2],
        "aeron-spy:aeron:udp?endpoint=localhost:9000"
    );
    assert_eq!(scenario.state.borrow().counters[&88], 64);
    scenario.state.borrow_mut().ended = true;
    scenario.tick();

    let state = scenario.state.borrow();
    assert!(!state.subscriptions.contains_key(&2));
    assert!(state.counters.is_empty());
    let messages: Vec<_> = state
        .responses
        .iter()
        .map(|bytes| Message::decode(bytes).unwrap())
        .collect();
    assert_eq!(
        messages
            .iter()
            .map(|message| message.header().template_id)
            .collect::<Vec<_>>(),
        [1, 1, 24, 24]
    );
    assert_eq!(messages[2].fixed(5), Some(0));
    assert_eq!(messages[3].fixed(4), Some(64));
    assert_eq!(messages[3].fixed(5), Some(1));
    assert_eq!(
        scenario
            .archive
            .as_ref()
            .unwrap()
            .recording(RecordingId(0))
            .unwrap()
            .unwrap()
            .stop_position,
        Some(64)
    );
}

#[test]
fn invalid_registration_gets_correlated_error_and_rejected_block_does_not_advance() {
    let mut scenario = Scenario::new("failure");
    scenario.connect();
    scenario.tick();
    scenario.state.borrow_mut().reject_registration = true;
    scenario.send(4, &[1, 21, 44, 1], &[b"aeron:udp"]);
    scenario.tick();
    {
        let state = scenario.state.borrow();
        let response = Message::decode(state.responses.last().unwrap()).unwrap();
        assert_eq!(response.fixed(1), Some(21));
        assert_eq!(response.fixed(3), Some(1));
        assert!(!state.subscriptions.contains_key(&2));
    }

    scenario.state.borrow_mut().reject_registration = false;
    scenario.send(4, &[1, 22, 44, 0], &[b"aeron:ipc"]);
    scenario.tick();
    let mut wrong = frame();
    wrong[8] = 32;
    scenario.state.borrow_mut().blocks.push_back(wrong);
    assert!(scenario.archive.as_mut().unwrap().do_work().is_err());
    let state = scenario.state.borrow();
    assert_eq!(state.consumed, 0);
    assert_eq!(state.counters[&88], 0);
}
