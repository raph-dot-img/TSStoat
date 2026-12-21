use std::sync::mpsc;
use std::{io, thread};

use thiserror::Error;
use tokio::sync::oneshot;

use crate::engine::Engine;

type Job = Box<dyn FnOnce(&mut Engine) + Send>;

/// The thread stopped, because an operation panicked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("the cryptography thread stopped")]
pub struct EngineStopped;

/// Owns an [`Engine`] on its own thread.
///
/// Signatures and key generation take up to a second, so they must not run on an
/// asynchronous thread. The thread ends, and erases the keys, when the last clone
/// of the handle is dropped.
#[derive(Clone)]
pub struct CryptoHandle(mpsc::Sender<Job>);

impl CryptoHandle {
    pub fn spawn(mut engine: Engine) -> io::Result<Self> {
        let (sender, jobs) = mpsc::channel::<Job>();
        thread::Builder::new()
            .name("tss-crypto".into())
            .spawn(move || {
                for job in jobs {
                    job(&mut engine);
                }
            })?;
        Ok(Self(sender))
    }

    /// Runs `job` after the jobs that came before it. Use [`Engine::transact`] in
    /// the job, so that no other job comes between an operation and its commit.
    ///
    /// The job runs to its end even if the caller drops the future.
    pub async fn call<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Engine) -> T + Send + 'static,
    ) -> Result<T, EngineStopped> {
        let (answer, result) = oneshot::channel();
        self.0
            .send(Box::new(move |engine| {
                // The caller may be gone. The changes are saved anyway.
                let _ = answer.send(job(engine));
            }))
            .map_err(|_| EngineStopped)?;
        result.await.map_err(|_| EngineStopped)
    }
}
