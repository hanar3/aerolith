//! Fixed fixture credentials for the standalone interoperability harness.

use std::cell::Cell;
use std::rc::Rc;

use aerolith_archive::client::Credentials;
use aerolith_archive::recording::{Authentication, ControlSecurity};

pub struct ChallengeFixture;

impl ControlSecurity for ChallengeFixture {
    fn authenticate(&mut self, _: &[u8]) -> Authentication {
        Authentication::Challenge {
            payload: b"m5-challenge".to_vec(),
            state: vec![],
        }
    }

    fn respond(&mut self, _: &[u8], credentials: &[u8]) -> Authentication {
        if credentials == b"m5-answer" {
            Authentication::Accept {
                principal: b"fixture-reader".to_vec(),
            }
        } else {
            Authentication::Reject
        }
    }

    fn authorize(&mut self, principal: &[u8], _: u16, template: u16) -> bool {
        principal == b"fixture-reader" && template != 63
    }
}

pub struct FixtureCredentials(pub Rc<Cell<bool>>);

impl Credentials for FixtureCredentials {
    fn initial(&mut self) -> &[u8] {
        &[]
    }

    fn challenge(&mut self, payload: &[u8]) -> &[u8] {
        assert_eq!(payload, b"m5-challenge");
        self.0.set(true);
        b"m5-answer"
    }
}
