//! The one-time token and the session token of the interface.
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;
use tss_ipc::{SecretInput, SessionGrant};
use zeroize::Zeroizing;

pub const BOOTSTRAP_LIFETIME: Duration = Duration::from_secs(60);
/// Enough for several launches, bounded so that memory does not grow.
const MAX_SESSIONS: usize = 16;

type Token = Zeroizing<String>;

#[derive(Default)]
struct State {
    bootstrap: Option<(Token, Instant)>,
    sessions: Vec<Session>,
}

struct Session {
    token: Token,
    proof: Token,
}

#[derive(Default)]
pub struct Access(Mutex<State>);

/// 256 random bits in hexadecimal.
fn random_token() -> Result<Token, getrandom::Error> {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut bytes = Zeroizing::new([0u8; 32]);
    getrandom::fill(bytes.as_mut())?;
    let mut token = Zeroizing::new(String::with_capacity(64));
    for byte in bytes.iter() {
        token.push(char::from(DIGITS[usize::from(byte >> 4)]));
        token.push(char::from(DIGITS[usize::from(byte & 15)]));
    }
    Ok(token)
}

fn same(a: &str, b: &str) -> bool {
    a.as_bytes().ct_eq(b.as_bytes()).into()
}

impl Access {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn new_bootstrap(&self) -> Result<Token, getrandom::Error> {
        let token = random_token()?;
        self.state().bootstrap = Some((token.clone(), Instant::now()));
        Ok(token)
    }

    /// `true` while a one-time token can still be used.
    pub fn is_waiting(&self) -> bool {
        self.state()
            .bootstrap
            .as_ref()
            .is_some_and(|(_, created)| created.elapsed() < BOOTSTRAP_LIFETIME)
    }

    /// Exchanges the one-time token. A wrong try does not consume it, or any
    /// local program could block the launch.
    pub fn exchange(&self, token: &str) -> Result<Option<SessionGrant>, getrandom::Error> {
        self.exchange_at(token, Instant::now())
    }

    fn exchange_at(
        &self,
        token: &str,
        now: Instant,
    ) -> Result<Option<SessionGrant>, getrandom::Error> {
        let mut state = self.state();
        let Some((expected, created)) = &state.bootstrap else {
            return Ok(None);
        };
        if now.saturating_duration_since(*created) >= BOOTSTRAP_LIFETIME {
            state.bootstrap = None;
            return Ok(None);
        }
        if !same(expected, token) {
            return Ok(None);
        }
        let session = Session {
            token: random_token()?,
            proof: random_token()?,
        };
        let grant = SessionGrant {
            session: SecretInput::from(session.token.to_string()),
            proof: SecretInput::from(session.proof.to_string()),
        };
        state.bootstrap = None;
        if state.sessions.len() == MAX_SESSIONS {
            state.sessions.remove(0);
        }
        state.sessions.push(session);
        Ok(Some(grant))
    }

    pub fn is_valid(&self, token: &str) -> bool {
        self.proof(token).is_some()
    }

    /// What shows the page of this session that it talks to the same program.
    pub fn proof(&self, token: &str) -> Option<SecretInput> {
        self.state().sessions.iter().fold(None, |found, session| {
            if same(&session.token, token) {
                Some(SecretInput::from(session.proof.to_string()))
            } else {
                found
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_time_token_works_once() {
        let access = Access::default();
        let token = access.new_bootstrap().unwrap();
        assert_eq!(token.len(), 64);
        assert!(access.is_waiting());
        assert!(access.exchange("").unwrap().is_none());
        let session = access.exchange(&token).unwrap().unwrap();
        assert!(access.exchange(&token).unwrap().is_none());
        assert!(!access.is_waiting());
        assert!(access.is_valid(session.session.expose()));
        let proof = access.proof(session.session.expose()).unwrap();
        assert_eq!(proof.expose(), session.proof.expose());
        assert!(!access.is_valid(proof.expose()));
        assert!(!access.is_valid(&token));
        assert!(!access.is_valid(""));
    }

    #[test]
    fn one_time_token_expires() {
        let access = Access::default();
        let token = access.new_bootstrap().unwrap();
        let late = Instant::now() + BOOTSTRAP_LIFETIME;
        assert!(access.exchange_at(&token, late).unwrap().is_none());
        assert!(access.exchange(&token).unwrap().is_none());
    }

    #[test]
    fn number_of_sessions_is_bounded() {
        let access = Access::default();
        let mut sessions = Vec::new();
        for _ in 0..=MAX_SESSIONS {
            let token = access.new_bootstrap().unwrap();
            sessions.push(access.exchange(&token).unwrap().unwrap());
        }
        assert!(!access.is_valid(sessions[0].session.expose()));
        assert!(access.is_valid(sessions[1].session.expose()));
    }
}
