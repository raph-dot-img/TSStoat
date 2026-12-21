use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::time::Instant;

/// Longest window that the client believes. A hostile instance could announce years.
const MAX_WINDOW: Duration = Duration::from_secs(60);
/// Above this number of buckets, expired ones are dropped.
const PRUNE_ABOVE: usize = 256;

#[derive(Debug, Clone, Copy)]
struct Bucket {
    remaining: u32,
    reset_at: Instant,
}

/// Follows the fixed windows of the server, so that the client waits instead of being refused.
#[derive(Debug, Default)]
pub(crate) struct RateLimiter {
    buckets: Mutex<HashMap<String, Bucket>>,
}

impl RateLimiter {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Bucket>> {
        // The map stays valid after a panic: every update is a single insertion.
        self.buckets.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes one call from the bucket, or returns the time to wait.
    pub(crate) fn try_acquire(&self, bucket: &str) -> Result<(), Duration> {
        let now = Instant::now();
        let mut buckets = self.lock();
        match buckets.get_mut(bucket) {
            Some(entry) if entry.reset_at > now => {
                if entry.remaining == 0 {
                    return Err(entry.reset_at - now);
                }
                entry.remaining -= 1;
            }
            Some(_) => {
                buckets.remove(bucket);
            }
            None => {}
        }
        Ok(())
    }

    /// Records the headers of an answer.
    pub(crate) fn update(&self, bucket: &str, remaining: u32, reset_after: Duration) {
        let now = Instant::now();
        let reset_at = now + reset_after.min(MAX_WINDOW);
        let mut buckets = self.lock();
        if buckets.len() > PRUNE_ABOVE {
            buckets.retain(|_, entry| entry.reset_at > now);
        }
        // Answers can arrive out of order: inside one window, the count only goes down.
        let remaining = match buckets.get(bucket) {
            Some(entry) if entry.reset_at > now => remaining.min(entry.remaining),
            _ => remaining,
        };
        buckets.insert(
            bucket.to_owned(),
            Bucket {
                remaining,
                reset_at,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn waits_for_the_end_of_the_window() {
        let limiter = RateLimiter::default();
        assert!(limiter.try_acquire("a").is_ok());
        limiter.update("a", 1, Duration::from_secs(10));
        assert!(limiter.try_acquire("a").is_ok());
        assert_eq!(limiter.try_acquire("a"), Err(Duration::from_secs(10)));
        assert!(limiter.try_acquire("b").is_ok());
        tokio::time::advance(Duration::from_secs(10)).await;
        assert!(limiter.try_acquire("a").is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn a_hostile_window_is_capped() {
        let limiter = RateLimiter::default();
        limiter.update("a", 0, Duration::from_secs(u64::MAX / 2));
        assert_eq!(limiter.try_acquire("a"), Err(MAX_WINDOW));
    }
}
