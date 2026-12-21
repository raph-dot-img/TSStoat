use std::time::SystemTime;

/// Proof that a person asked for a write on Stoat (invariant I9).
///
/// The rules of Stoat forbid automatic activity of a user account. Every write of this crate
/// takes a `&HumanAction`. Only the code that handles a click, or the outbox that finishes a
/// recorded request, may create one. This makes those places easy to list in a review.
#[derive(Debug)]
pub struct HumanAction {
    requested_at: SystemTime,
}

impl HumanAction {
    /// The user has just asked for this action in the interface.
    pub fn from_click() -> Self {
        Self {
            requested_at: SystemTime::now(),
        }
    }

    /// The user asked for this action earlier, and the outbox recorded the request.
    pub fn from_recorded_request(requested_at: SystemTime) -> Self {
        Self { requested_at }
    }

    pub fn requested_at(&self) -> SystemTime {
        self.requested_at
    }
}
