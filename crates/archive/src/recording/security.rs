//! Credentials and authorization for an owner-driven Archive control session.

/// A decision made by the application's authentication policy.
pub enum Authentication {
    Accept { principal: Vec<u8> },
    Challenge { payload: Vec<u8>, state: Vec<u8> },
    Reject,
}

/// Policy callbacks execute on the Archive owner. Keep them bounded and nonblocking.
/// A challenge's opaque state is retained only by its control session.
pub trait ControlSecurity {
    fn authenticate(&mut self, credentials: &[u8]) -> Authentication;

    fn respond(&mut self, state: &[u8], credentials: &[u8]) -> Authentication;

    fn authorize(&mut self, principal: &[u8], schema_id: u16, template_id: u16) -> bool;
}

pub(super) struct AllowAll;

impl ControlSecurity for AllowAll {
    fn authenticate(&mut self, _: &[u8]) -> Authentication {
        Authentication::Accept { principal: vec![] }
    }

    fn respond(&mut self, _: &[u8], _: &[u8]) -> Authentication {
        Authentication::Reject
    }

    fn authorize(&mut self, _: &[u8], _: u16, _: u16) -> bool {
        true
    }
}

pub(super) enum SessionAuth {
    Pending,
    Challenged(Vec<u8>),
    Authenticated(Vec<u8>),
    Rejected,
}
