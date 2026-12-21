use super::*;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use tss_ipc::*;
use tss_web::{MediaBody, Upload};

/// A program that only remembers if it is locked.
#[derive(Default)]
struct Vault {
    locked: AtomicBool,
    stuck: bool,
}

impl Backend for Vault {
    async fn dispatch(&self, command: Command) -> Result<Reply, ApiError> {
        if self.stuck {
            std::future::pending::<()>().await;
        }
        if matches!(command, Command::Lock) {
            self.locked.store(true, Ordering::SeqCst);
        }
        Ok(Reply::Done)
    }
    fn is_unlocked(&self) -> bool {
        !self.locked.load(Ordering::SeqCst)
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

/// Terminal that the test can read.
#[derive(Clone, Default)]
struct Screen(Arc<Mutex<Vec<u8>>>);

impl Write for Screen {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Screen {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

struct Lab {
    directory: tempfile::TempDir,
    vault: Arc<Vault>,
    screen: Screen,
    /// Paths that the browser received.
    opened: Arc<Mutex<Vec<PathBuf>>>,
    enter: mpsc::Sender<()>,
    stop: oneshot::Sender<()>,
    program: tokio::task::JoinHandle<io::Result<()>>,
}

fn start(open_browser: bool, vault: Vault) -> Lab {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("open-1.html"), "old").unwrap();
    std::fs::write(directory.path().join("open-me.html"), "not ours").unwrap();
    let (vault, screen) = (Arc::new(vault), Screen::default());
    let opened = Arc::new(Mutex::new(Vec::new()));
    let (enter, reopen) = mpsc::channel(1);
    let (stop, stopped) = oneshot::channel();
    let console = Console {
        open_browser,
        texts: texts(),
        output: screen.clone(),
        open: {
            let opened = Arc::clone(&opened);
            move |path: &Path| {
                opened.lock().unwrap().push(path.to_owned());
                Ok(())
            }
        },
    };
    let program = tokio::spawn({
        let (vault, path) = (Arc::clone(&vault), directory.path().to_owned());
        async move {
            let stop = async { drop(stopped.await) };
            run_with(vault, &path, console, reopen, stop).await
        }
    });
    Lab {
        directory,
        vault,
        screen,
        opened,
        enter,
        stop,
        program,
    }
}

async fn eventually<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    for _ in 0..500 {
        if let Some(found) = check() {
            return found;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never: {what}");
}

/// Address in the terminal or in the launch file.
fn address(text: &str) -> Option<String> {
    let start = text.rfind("http://127.0.0.1:")?;
    let end = text[start..].find(['"', '\n'])?;
    Some(text[start..start + end].to_owned())
}

/// Uses the one-time address as the page does.
async fn exchange(address: &str) -> u16 {
    let (origin, token) = address.split_once("/#").unwrap();
    // `tss-stoat` builds reqwest without a default provider.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    client
        .post(format!("{origin}{}", paths::SESSION))
        .header("Origin", origin)
        .json(&serde_json::json!({ "bootstrap": token }))
        .send()
        .await
        .unwrap()
        .status()
        .as_u16()
}

fn launch_files(lab: &Lab) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(lab.directory.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn the_browser_receives_a_private_file_and_no_token() {
    let lab = start(true, Vault::default());
    let path = eventually("a file is opened", || lab.opened.lock().unwrap().pop()).await;
    // The path is visible to the other users, the content is not.
    let page = std::fs::read_to_string(&path).unwrap();
    let address = address(&page).unwrap();
    let token = address.split_once('#').unwrap().1;
    assert!(!path.to_str().unwrap().contains(token));
    assert!(!lab.screen.text().contains(token));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    // The file of a crashed program is gone, and only that one.
    let own = path.file_name().unwrap().to_str().unwrap().to_owned();
    assert_eq!(launch_files(&lab), [own, "open-me.html".to_owned()]);

    assert_eq!(exchange(&address).await, 200);
    eventually("the file is deleted", || (!path.exists()).then_some(())).await;

    // Enter opens the interface again, with another token.
    lab.enter.send(()).await.unwrap();
    let again = eventually("a file is opened", || lab.opened.lock().unwrap().pop()).await;
    let page = std::fs::read_to_string(&again).unwrap();
    assert_ne!(self::address(&page).unwrap(), address);

    // The stop deletes a file that nobody used, and locks the vault.
    assert!(lab.vault.is_unlocked());
    lab.stop.send(()).unwrap();
    lab.program.await.unwrap().unwrap();
    assert!(!again.exists());
    assert!(!lab.vault.is_unlocked());
}

#[tokio::test]
async fn no_open_shows_the_address_and_opens_nothing() {
    let lab = start(false, Vault::default());
    let shown = eventually("an address", || address(&lab.screen.text())).await;
    assert!(lab.opened.lock().unwrap().is_empty());
    assert_eq!(launch_files(&lab), ["open-me.html"]);
    assert_eq!(exchange(&shown).await, 200);
    assert_eq!(exchange(&shown).await, 401);
    lab.stop.send(()).unwrap();
    lab.program.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_blocked_program_still_stops_and_says_it() {
    let vault = Vault {
        stuck: true,
        ..Vault::default()
    };
    let lab = start(false, vault);
    lab.stop.send(()).unwrap();
    let error = lab.program.await.unwrap().unwrap_err();
    assert!(error.to_string().contains("did not lock"));
}
