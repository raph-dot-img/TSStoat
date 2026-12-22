use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const FIRST_DELAY: Duration = Duration::from_secs(1);
const MAX_DELAY: Duration = Duration::from_secs(300);
/// Typing errors that cost no delay.
const FREE_FAILURES: u32 = 2;

/// Growing delay between tries of a passphrase.
#[derive(Default)]
pub struct Throttle(Mutex<State>);

#[derive(Default)]
struct State {
    failures: u32,
    blocked_until: Option<Instant>,
    running: bool,
}

/// One try at a time, so that parallel requests cannot pass the delay.
pub struct Attempt {
    throttle: Arc<Throttle>,
}

impl Throttle {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn remaining(&self) -> Duration {
        self.remaining_at(Instant::now())
    }

    fn remaining_at(&self, now: Instant) -> Duration {
        self.state()
            .blocked_until
            .map_or(Duration::ZERO, |until| until.saturating_duration_since(now))
    }

    /// Starts a try, or tells how long to wait.
    pub fn begin(self: &Arc<Self>) -> Result<Attempt, Duration> {
        self.begin_at(Instant::now())
    }

    fn begin_at(self: &Arc<Self>, now: Instant) -> Result<Attempt, Duration> {
        let mut state = self.state();
        if let Some(until) = state.blocked_until
            && until > now
        {
            return Err(until - now);
        }
        if state.running {
            return Err(FIRST_DELAY);
        }
        state.running = true;
        Ok(Attempt {
            throttle: Arc::clone(self),
        })
    }
}

impl Attempt {
    pub fn succeeded(self) {
        let mut state = self.throttle.state();
        state.failures = 0;
        state.blocked_until = None;
    }

    pub fn failed(self) {
        self.failed_at(Instant::now());
    }

    fn failed_at(self, now: Instant) {
        let mut state = self.throttle.state();
        state.failures = state.failures.saturating_add(1);
        if let Some(step) = state.failures.checked_sub(FREE_FAILURES + 1) {
            let delay = FIRST_DELAY.saturating_mul(1 << step.min(16)).min(MAX_DELAY);
            state.blocked_until = Some(now + delay);
        }
    }
}

impl Drop for Attempt {
    fn drop(&mut self) {
        self.throttle.state().running = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delay_grows_and_success_clears_it() {
        let throttle = Arc::new(Throttle::default());
        let mut now = Instant::now();
        let mut delays = Vec::new();
        for _ in 0..13 {
            throttle.begin_at(now).ok().unwrap().failed_at(now);
            let wait = throttle.remaining_at(now);
            if !wait.is_zero() {
                assert_eq!(throttle.begin_at(now).err(), Some(wait));
            }
            delays.push(wait.as_secs());
            now += wait;
        }
        assert_eq!(delays, [0, 0, 1, 2, 4, 8, 16, 32, 64, 128, 256, 300, 300]);
        throttle.begin_at(now).ok().unwrap().succeeded();
        throttle.begin_at(now).ok().unwrap().failed_at(now);
        assert!(throttle.remaining_at(now).is_zero());
    }

    #[test]
    fn parallel_tries_are_refused() {
        let throttle = Arc::new(Throttle::default());
        let first = throttle.begin().ok().unwrap();
        assert!(throttle.begin().is_err());
        drop(first);
        assert!(throttle.begin().is_ok());
    }
}
