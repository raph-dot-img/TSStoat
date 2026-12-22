//! The backup commands of the real binary, without the network.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use secrecy::SecretString;
use tss_core::offline::Offline;
use tss_core::program::Program;
use tss_core::session::Config;
use tss_crypto::BackupTrust;
use tss_ipc::{Command as Order, Reply, SecretInput};
use tss_mock::{MockServer, Options, TestUser};
use tss_store::Profile;

const VAULT: &str = "velours-cactus-orbite-lundi";
const BACKUP: &str = "bruyère-canot-lanterne-mardi-sifflet";

/// Where the program puts its profiles, if `home` is the directory of the user.
fn base_in(home: &Path) -> PathBuf {
    if cfg!(windows) {
        home.join("TSStoat")
    } else if cfg!(target_os = "macos") {
        home.join("Library/Application Support/TSStoat")
    } else {
        home.join(".local/share/tsstoat")
    }
}

/// A profile that signed in once, and is closed.
async fn profile(mock: &MockServer, user: &TestUser) -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let base = base_in(home.path());
    let config = Config {
        profile_name: "default".into(),
        default_instance: String::new(),
        version: "0".into(),
        features: Vec::new(),
        client: tss_stoat::ClientConfig::default(),
        gateway: tss_stoat::gateway::GatewayConfig::default(),
    };
    let program = Program::new(Profile::open(&base, "default").unwrap(), config);
    let secret = |text: &str| SecretInput::from(text.to_owned());
    let passphrase = secret(VAULT);
    program
        .dispatch(Order::CreateVault { passphrase })
        .await
        .unwrap();
    let login = Order::Login {
        instance: mock.url(),
        email: user.email.clone(),
        password: secret(&user.password),
    };
    program.dispatch(login).await.unwrap();
    // The answer waits for the keys of the new account.
    for _ in 0..200 {
        if let Ok(Reply::Devices(_)) = program.dispatch(Order::ListDevices).await {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    program.sessions().shut_down().await;
    home
}

fn tsstoat(home: &Path, arguments: &[&str], input: &[&str]) -> Output {
    // Never the binary of the release: it refuses the `http` address of the
    // simulated server that these profiles contain.
    let mut child = Command::new(env!("CARGO_BIN_EXE_tsstoat"))
        .args(arguments)
        .env("HOME", home)
        .env("LOCALAPPDATA", home)
        .env_remove("XDG_DATA_HOME")
        .env("LC_ALL", "fr_FR.UTF-8")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let lines: String = input.iter().map(|line| format!("{line}\n")).collect();
    // A program that already stopped does not read.
    let _ = child.stdin.take().unwrap().write_all(lines.as_bytes());
    child.wait_with_output().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_backup_goes_from_one_installation_to_another() {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let user = mock.create_user("alice");
    let (old, new) = (profile(&mock, &user).await, profile(&mock, &user).await);
    let calls = mock.records().len();
    let place = tempfile::tempdir().unwrap();
    let file = place.path().join("tsstoat.age");
    let file = file.to_str().unwrap();

    let export = |input: &[&str]| tsstoat(old.path(), &["backup", "export", file], input);
    let refused = export(&["another phrase", BACKUP]);
    assert_eq!(refused.status.code(), Some(1));
    assert!(!Path::new(file).exists());
    let made = export(&[VAULT, BACKUP]);
    assert!(made.status.success(), "{made:?}");
    let backup = std::fs::read(file).unwrap();
    assert!(backup.starts_with(b"age-encryption.org/v1"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    // It never writes over a file.
    assert_eq!(export(&[VAULT, BACKUP]).status.code(), Some(1));
    assert_eq!(std::fs::read(file).unwrap(), backup);

    let import = |input: &[&str]| tsstoat(new.path(), &["backup", "import", file], input);
    let trust = || {
        let base = base_in(new.path());
        let vault = Offline::open(
            &Profile::open(&base, "default").unwrap(),
            &SecretString::from(VAULT),
        );
        let summary = vault.unwrap().inspect(&backup, &SecretString::from(BACKUP));
        summary.unwrap().trust
    };
    assert!(import(&[VAULT, BACKUP, "non"]).status.success());
    assert!(matches!(trust(), BackupTrust::SelfConsistentOnly));
    let done = import(&[VAULT, BACKUP, "oui"]);
    assert!(done.status.success(), "{done:?}");
    assert!(matches!(trust(), BackupTrust::KnownKey));

    // No passphrase comes out, and the network stays silent (I10).
    for output in [&made, &refused, &done] {
        for text in [&output.stdout, &output.stderr] {
            let text = String::from_utf8_lossy(text);
            assert!(!text.contains(VAULT) && !text.contains(BACKUP), "{text}");
        }
    }
    assert_eq!(mock.records().len(), calls);
}
