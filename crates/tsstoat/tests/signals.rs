//! The system asks the program to stop. Alone in its process: a signal reaches
//! the whole process.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]
use rustix::process::{Signal, getpid, kill_process};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tss_ipc::*;
use tss_web::{Backend, MediaBody, Upload};
use tsstoat::cli::Options;

#[derive(Default)]
struct Vault(AtomicUsize);

impl Backend for Vault {
    async fn dispatch(&self, command: Command) -> Result<Reply, ApiError> {
        assert!(matches!(command, Command::Lock));
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(Reply::Done)
    }
    fn is_unlocked(&self) -> bool {
        true
    }
    fn events(&self) -> std::pin::Pin<Box<dyn tokio_stream::Stream<Item = Event> + Send>> {
        Box::pin(tokio_stream::pending())
    }
    fn upload_limit(&self) -> usize {
        0
    }
    async fn upload(&self, _: Upload) -> Result<UploadReceipt, ApiError> {
        Err(ErrorCode::Unsupported.into())
    }
    async fn media(&self, _: MediaRef) -> Result<MediaBody, ApiError> {
        Err(ErrorCode::Unsupported.into())
    }
}

#[tokio::test]
async fn each_stop_signal_locks_the_vault() {
    let vault = Arc::new(Vault::default());
    let directory = tempfile::tempdir().unwrap();
    let options = Options {
        open_browser: false,
        ..Options::default()
    };
    for (count, signal) in [Signal::INT, Signal::TERM, Signal::HUP]
        .into_iter()
        .enumerate()
    {
        let path: &Path = directory.path();
        let program = tsstoat::run::run(Arc::clone(&vault), path, &options);
        let send = async {
            // `run` installs its handlers before its first pause.
            tokio::time::sleep(Duration::from_millis(100)).await;
            kill_process(getpid(), signal).unwrap();
        };
        let both = async { tokio::join!(program, send).0 };
        let end = tokio::time::timeout(Duration::from_secs(10), both).await;
        end.unwrap().unwrap();
        assert_eq!(vault.0.load(Ordering::SeqCst), count + 1);
    }
}
