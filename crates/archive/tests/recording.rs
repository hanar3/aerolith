#![cfg(unix)]

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::io;
use std::path::PathBuf;
use std::rc::Rc;

use aerolith_archive::recording::{
    Authentication, BlockPoll, ControlSecurity, ImageInfo, RecordingArchive, RecordingConfig,
    RecordingTransport, ReplayCounter, ReplayPublicationSpec, ReplayTransport,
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
    removed_publications: usize,
    replays: BTreeMap<i64, i64>,
    replay_attempts: Vec<(i64, Vec<u8>)>,
    replay_outcomes: VecDeque<OfferOutcome>,
    limit: Option<ReplayCounter>,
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
        self.0.borrow_mut().removed_publications += 1;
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

impl ReplayTransport for Transport {
    fn open_replay(&mut self, spec: &ReplayPublicationSpec<'_>) -> io::Result<i64> {
        let mut state = self.0.borrow_mut();
        state.next += 1;
        let id = state.next;
        state.replays.insert(id, spec.position);
        Ok(id)
    }

    fn replay_ready(&mut self, publication: i64) -> io::Result<Option<i32>> {
        Ok(self
            .0
            .borrow()
            .replays
            .contains_key(&publication)
            .then_some(publication as i32))
    }

    fn replay_connected(&mut self, publication: i64) -> io::Result<bool> {
        Ok(self.0.borrow().replays.contains_key(&publication))
    }

    fn offer_replay_block(&mut self, publication: i64, block: &[u8]) -> io::Result<OfferOutcome> {
        let mut state = self.0.borrow_mut();
        state.replay_attempts.push((publication, block.to_vec()));
        let outcome = state
            .replay_outcomes
            .pop_front()
            .unwrap_or(OfferOutcome::Published);
        if outcome == OfferOutcome::Published {
            *state.replays.get_mut(&publication).unwrap() += block.len() as i64;
        }
        Ok(outcome)
    }

    fn offer_replay_padding(
        &mut self,
        publication: i64,
        length: usize,
    ) -> io::Result<OfferOutcome> {
        *self.0.borrow_mut().replays.get_mut(&publication).unwrap() += (length + 32) as i64;
        Ok(OfferOutcome::Published)
    }

    fn remove_replay(&mut self, publication: i64) -> io::Result<()> {
        self.0.borrow_mut().replays.remove(&publication);
        Ok(())
    }

    fn replay_counter(&mut self, id: i32) -> io::Result<Option<ReplayCounter>> {
        assert_eq!(id, 99);
        Ok(self.0.borrow().limit)
    }
}

struct Scenario {
    archive: Option<RecordingArchive<Transport>>,
    state: Rc<RefCell<State>>,
    path: PathBuf,
}

impl Scenario {
    fn new(label: &str) -> Self {
        Self::create(label, |transport, storage, config| {
            RecordingArchive::new(transport, storage, config).unwrap()
        })
    }

    fn create(
        label: &str,
        build: impl FnOnce(Transport, ArchiveStorage, RecordingConfig) -> RecordingArchive<Transport>,
    ) -> Self {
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
        let archive = build(
            Transport(Rc::clone(&state)),
            storage,
            RecordingConfig {
                segment_length: 65_536,
                ..RecordingConfig::default()
            },
        );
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

fn capture_two_frames(scenario: &mut Scenario) {
    scenario.connect();
    scenario.tick();
    scenario.send(4, &[1, 21, 44, 0], &[b"aeron:ipc"]);
    scenario.tick();
    let mut second = frame();
    second[8..12].copy_from_slice(&64i32.to_le_bytes());
    scenario.state.borrow_mut().blocks.extend([frame(), second]);
    scenario.tick();
    scenario.tick();
}

#[test]
fn replay_retries_the_same_frame_and_never_reads_a_reused_counter_as_a_limit() {
    let mut scenario = Scenario::new("replay-bound");
    capture_two_frames(&mut scenario);
    let counter = ReplayCounter {
        registration_id: 100,
        position: 60,
        active: true,
    };
    scenario.state.borrow_mut().limit = Some(counter);

    scenario.send(18, &[1, 22, 0, 0, -1, 99, 46, -1, -1], &[b"aeron:ipc"]);
    scenario.tick();
    scenario.tick();
    assert!(scenario.state.borrow().replay_attempts.is_empty());

    {
        let mut state = scenario.state.borrow_mut();
        state.limit = Some(ReplayCounter {
            position: 64,
            ..counter
        });
        state.replay_outcomes.push_back(OfferOutcome::BackPressured);
    }
    scenario.tick();
    assert_eq!(
        scenario
            .state
            .borrow()
            .replays
            .values()
            .copied()
            .collect::<Vec<_>>(),
        [0]
    );
    scenario.tick();
    assert_eq!(
        scenario
            .state
            .borrow()
            .replays
            .values()
            .copied()
            .collect::<Vec<_>>(),
        [64]
    );

    scenario.state.borrow_mut().limit = Some(ReplayCounter {
        registration_id: 101,
        position: 128,
        ..counter
    });
    scenario.tick();
    let state = scenario.state.borrow();
    assert_eq!(state.replay_attempts.len(), 2);
    assert_eq!(state.replay_attempts[0], state.replay_attempts[1]);
    assert!(state.replays.is_empty());
}

#[test]
fn finite_length_rounds_to_a_frame_and_cancellation_is_idempotent() {
    let mut scenario = Scenario::new("replay-finite");
    capture_two_frames(&mut scenario);
    scenario.send(14, &[1, 22, 2], &[]);
    scenario.tick();
    scenario.tick();

    scenario.send(6, &[1, 23, 0, 64, 1, 45, -1, -1], &[b"aeron:ipc"]);
    scenario.tick();
    let id = {
        let state = scenario.state.borrow();
        let response = Message::decode(state.responses.last().unwrap()).unwrap();
        assert_eq!(response.fixed(1), Some(23));
        response.fixed(2).unwrap()
    };
    scenario.tick();
    scenario.tick();
    {
        let state = scenario.state.borrow();
        assert_eq!(state.replay_attempts.len(), 1);
        assert_eq!(&state.replay_attempts[0].1[8..12], &64i32.to_le_bytes());
        assert!(state.replays.is_empty());
    }
    scenario.send(7, &[1, 24, id], &[]);
    scenario.tick();
    let state = scenario.state.borrow();
    let response = Message::decode(state.responses.last().unwrap()).unwrap();
    assert_eq!(response.fixed(1), Some(24));
    assert_eq!(response.fixed(3), Some(0));
}

struct ChallengePolicy;

impl ControlSecurity for ChallengePolicy {
    fn authenticate(&mut self, credentials: &[u8]) -> Authentication {
        assert!(credentials.is_empty());
        Authentication::Challenge {
            payload: b"challenge".to_vec(),
            state: vec![1, 2, 3],
        }
    }

    fn respond(&mut self, state: &[u8], credentials: &[u8]) -> Authentication {
        assert_eq!(state, [1, 2, 3]);
        if credentials == b"valid" {
            Authentication::Accept {
                principal: b"reader".to_vec(),
            }
        } else {
            Authentication::Reject
        }
    }

    fn authorize(&mut self, principal: &[u8], schema: u16, template: u16) -> bool {
        assert_eq!(principal, b"reader");
        assert_eq!(schema, ARCHIVE_SCHEMA_ID);
        matches!(template, 61 | 68)
    }
}

#[test]
fn challenge_gates_commands_and_denial_preserves_correlation() {
    let mut scenario = Scenario::create("challenge", |transport, storage, config| {
        RecordingArchive::with_security(transport, storage, config, ChallengePolicy).unwrap()
    });
    scenario.connect();
    scenario.tick();
    scenario.send(68, &[1, 21], &[]);
    scenario.tick();
    assert_eq!(scenario.state.borrow().responses.len(), 1);
    scenario.send(60, &[1, 22], &[b"valid"]);
    scenario.tick();
    scenario.send(68, &[1, 23], &[]);
    scenario.tick();
    scenario.send(4, &[1, 24, 44, 0], &[b"aeron:ipc"]);
    scenario.tick();

    let state = scenario.state.borrow();
    let responses: Vec<_> = state
        .responses
        .iter()
        .map(|bytes| Message::decode(bytes).unwrap())
        .collect();
    assert_eq!(responses.len(), 4);
    assert_eq!(responses[0].header().template_id, 59);
    assert_eq!(
        responses[0].variable().next(),
        Some(Some(b"challenge".as_slice()))
    );
    assert_eq!(
        (responses[1].fixed(1), responses[1].fixed(3)),
        (Some(22), Some(0))
    );
    assert_eq!(
        (responses[2].fixed(1), responses[2].fixed(2)),
        (Some(23), Some(1))
    );
    assert_eq!(
        (
            responses[3].fixed(1),
            responses[3].fixed(2),
            responses[3].fixed(3)
        ),
        (Some(24), Some(13), Some(1))
    );
    assert_eq!(state.subscriptions.len(), 1);
}

#[test]
fn rejected_challenge_retries_the_reply_before_closing() {
    let mut scenario = Scenario::create("rejected-challenge", |transport, storage, config| {
        RecordingArchive::with_security(transport, storage, config, ChallengePolicy).unwrap()
    });
    scenario.connect();
    scenario.tick();
    scenario.state.borrow_mut().backpressure = true;
    scenario.send(60, &[1, 99], &[b"invalid"]);
    scenario.tick();
    assert_eq!(scenario.state.borrow().removed_publications, 0);
    scenario.state.borrow_mut().backpressure = false;
    scenario.tick();
    let state = scenario.state.borrow();
    assert_eq!(state.removed_publications, 1);
    let response = Message::decode(&state.responses[1]).unwrap();
    assert_eq!(
        (response.fixed(1), response.fixed(2), response.fixed(3)),
        (Some(99), Some(10), Some(1))
    );
}

#[test]
fn listing_holds_its_slot_during_response_backpressure() {
    let mut scenario = Scenario::new("listing");
    scenario.connect();
    scenario.tick();
    scenario.send(4, &[1, 21, 44, 0], &[b"aeron:ipc"]);
    scenario.tick();
    scenario.tick();

    scenario.state.borrow_mut().backpressure = true;
    let previous = scenario.state.borrow().responses.len();
    scenario.send(8, &[1, 22, 0, 2], &[]);
    scenario.tick();
    scenario.send(10, &[1, 23, 0], &[]);
    scenario.tick();
    assert_eq!(scenario.state.borrow().responses.len(), previous);

    scenario.state.borrow_mut().backpressure = false;
    scenario.tick();
    scenario.tick();
    scenario.tick();
    let state = scenario.state.borrow();
    let results: Vec<_> = state.responses[previous..]
        .iter()
        .map(|bytes| Message::decode(bytes).unwrap())
        .collect();
    assert_eq!(results.len(), 3);
    assert_eq!(results[0].header().template_id, 22);
    assert_eq!(results[0].fixed(1), Some(22));
    assert_eq!(
        (
            results[1].fixed(1),
            results[1].fixed(2),
            results[1].fixed(3)
        ),
        (Some(23), Some(1), Some(1))
    );
    assert_eq!(
        (results[2].fixed(1), results[2].fixed(3)),
        (Some(22), Some(2))
    );
}

#[test]
fn stalled_response_expires_and_releases_the_only_control_slot() {
    use std::time::{Duration, Instant};

    let timeout = Duration::from_millis(2);
    let mut scenario = Scenario::create("control-timeout", |transport, storage, mut config| {
        config.max_control_sessions = 1;
        config.response_timeout = timeout;
        RecordingArchive::new(transport, storage, config).unwrap()
    });
    scenario.state.borrow_mut().backpressure = true;
    scenario.connect();
    scenario.tick();
    assert!(scenario.state.borrow().responses.is_empty());

    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        std::hint::spin_loop();
    }
    scenario.tick();
    assert_eq!(scenario.state.borrow().removed_publications, 1);

    scenario.state.borrow_mut().backpressure = false;
    scenario.connect();
    scenario.tick();
    let state = scenario.state.borrow();
    assert_eq!(state.responses.len(), 1);
    assert_eq!(
        Message::decode(&state.responses[0]).unwrap().fixed(0),
        Some(2)
    );
}

#[test]
fn identity_stop_retires_admission_and_preserves_the_stopped_descriptor() {
    let mut scenario = Scenario::new("identity-stop");
    scenario.connect();
    scenario.tick();
    scenario.send(4, &[1, 21, 44, 0], &[b"aeron:ipc"]);
    scenario.tick();
    scenario.tick();
    scenario.state.borrow_mut().blocks.push_back(frame());
    scenario.tick();

    scenario.send(65, &[1, 22, 0], &[]);
    scenario.tick();
    scenario.send(65, &[1, 23, 0], &[]);
    scenario.tick();
    scenario.tick();
    scenario.send(16, &[1, 24, 0, 33, 44], &[b"ipc"]);
    scenario.tick();

    assert!(!scenario.state.borrow().subscriptions.contains_key(&2));
    let state = scenario.state.borrow();
    let results: Vec<_> = state
        .responses
        .iter()
        .map(|bytes| Message::decode(bytes).unwrap())
        .collect();
    let relevant = |correlation| {
        results
            .iter()
            .find(|message| {
                message.header().template_id == 1 && message.fixed(1) == Some(correlation)
            })
            .unwrap()
            .fixed(2)
    };
    assert_eq!(relevant(22), Some(1));
    assert_eq!(relevant(23), Some(0));
    assert_eq!(relevant(24), Some(0));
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
