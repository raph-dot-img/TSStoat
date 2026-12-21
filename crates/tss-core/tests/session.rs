//! Life of the vault and of the session, against the simulated server.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::broadcast::Receiver;
use tss_core::session::{Config, Sessions};
use tss_ipc::{
    Command, Connection, ErrorCode, Event, LoginOutcome, MfaMethod, Phase, Reply, SecretInput,
    Settings,
};
use tss_mock::{Fault, MockServer, Options, TestUser};
use tss_stoat::ClientConfig;
use tss_stoat::gateway::GatewayConfig;
use tss_store::Profile;

const PASSPHRASE: &str = "velours-cactus-orbite-lundi";

fn secret(text: &str) -> SecretInput {
    SecretInput::from(text.to_owned())
}

fn sessions(base: &Path) -> Arc<Sessions> {
    let config = Config {
        profile_name: "test".into(),
        version: "0".into(),
        features: Vec::new(),
        client: ClientConfig {
            request_timeout: Duration::from_secs(2),
            ..ClientConfig::default()
        },
        gateway: GatewayConfig {
            min_backoff: Duration::from_millis(20),
            max_backoff: Duration::from_millis(80),
            ..GatewayConfig::default()
        },
    };
    Sessions::new(Profile::open(base, "test").unwrap(), config)
}

async fn run(sessions: &Arc<Sessions>, command: Command) -> Result<Reply, ErrorCode> {
    match sessions.dispatch(command).await {
        Ok(Ok(reply)) => Ok(reply),
        Ok(Err(command)) => panic!("not handled: {command:?}"),
        Err(error) => Err(error.code),
    }
}

async fn create(sessions: &Arc<Sessions>) {
    let passphrase = secret(PASSPHRASE);
    run(sessions, Command::CreateVault { passphrase })
        .await
        .unwrap();
}

async fn unlock(sessions: &Arc<Sessions>) {
    let passphrase = secret(PASSPHRASE);
    run(sessions, Command::Unlock { passphrase }).await.unwrap();
}

fn login(mock: &MockServer, user: &TestUser) -> Command {
    Command::Login {
        instance: mock.url(),
        email: user.email.clone(),
        password: secret(&user.password),
    }
}

fn phase(sessions: &Sessions) -> Phase {
    sessions.status().unwrap().phase
}

async fn until(events: &mut Receiver<Event>, wanted: impl Fn(&Event) -> bool) {
    let wait = async { while !wanted(&events.recv().await.unwrap()) {} };
    tokio::time::timeout(Duration::from_secs(10), wait)
        .await
        .expect("the event did not arrive");
}

fn online(event: &Event) -> bool {
    matches!(event, Event::Connection(Connection::Online))
}

fn is_phase(event: &Event, phase: Phase) -> bool {
    matches!(event, Event::Status(status) if status.phase == phase)
}

#[tokio::test]
async fn first_launch_to_sign_out() {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let user = mock.create_user("alice");
    let base = tempfile::tempdir().unwrap();
    let sessions = sessions(base.path());
    let mut events = sessions.subscribe();
    assert_eq!(phase(&sessions), Phase::NoVault);
    assert_eq!(
        run(&sessions, Command::GetSettings).await.unwrap_err(),
        ErrorCode::Locked
    );
    create(&sessions).await;
    assert_eq!(phase(&sessions), Phase::LoggedOut);

    let reply = run(&sessions, login(&mock, &user)).await.unwrap();
    assert!(matches!(reply, Reply::Login(LoginOutcome::LoggedIn)));
    assert_eq!(phase(&sessions), Phase::Ready);
    until(&mut events, online).await;
    let me = sessions.with_state(|state, _| state.me().clone()).unwrap();
    assert_eq!(me.as_str(), user.id);
    assert_eq!(
        run(&sessions, login(&mock, &user)).await.unwrap_err(),
        ErrorCode::Conflict
    );

    // The instance is unreachable: the session stays, so it can be ended later.
    mock.fail_next("POST /auth/session/logout", Fault::LostRequest);
    let error = run(&sessions, Command::Logout).await.unwrap_err();
    assert_eq!(error, ErrorCode::Offline);
    assert_eq!(phase(&sessions), Phase::Ready);
    run(&sessions, Command::Logout).await.unwrap();
    assert_eq!(phase(&sessions), Phase::LoggedOut);
    mock.assert_no_violation();
}

#[tokio::test]
async fn sign_in_with_a_second_factor() {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let user = mock.create_user("alice");
    let totp = mock.enable_totp(&user);
    let base = tempfile::tempdir().unwrap();
    let sessions = sessions(base.path());
    create(&sessions).await;
    let reply = run(&sessions, login(&mock, &user)).await.unwrap();
    let Reply::Login(LoginOutcome::Mfa { ticket, methods }) = reply else {
        panic!("a second factor is necessary")
    };
    assert_eq!(methods, [MfaMethod::Totp, MfaMethod::Recovery]);
    let answer = |code: &str| Command::LoginMfa {
        ticket: ticket.clone(),
        method: MfaMethod::Totp,
        code: secret(code),
    };
    let error = run(&sessions, answer("000")).await.unwrap_err();
    assert_eq!(error, ErrorCode::InvalidMfaCode);
    run(&sessions, answer(&tss_mock::totp_code(&totp)))
        .await
        .unwrap();
    assert_eq!(phase(&sessions), Phase::Ready);
    // The ticket is gone.
    let error = run(&sessions, answer("000")).await.unwrap_err();
    assert_eq!(error, ErrorCode::NotFound);
}

#[tokio::test]
async fn i2_no_reply_and_no_file_holds_the_token() {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let user = mock.create_user("alice");
    let token = mock.create_session(&user);
    let base = tempfile::tempdir().unwrap();
    let sessions = sessions(base.path());
    let mut events = sessions.subscribe();
    create(&sessions).await;
    let import = |token: &str| Command::ImportToken {
        instance: mock.url(),
        token: secret(token),
    };
    let error = run(&sessions, import("wrong")).await.unwrap_err();
    assert_eq!(error, ErrorCode::InvalidCredentials);
    let reply = run(&sessions, import(&token)).await.unwrap();
    assert!(!serde_json::to_string(&reply).unwrap().contains(&token));
    until(&mut events, |event| {
        assert!(!serde_json::to_string(event).unwrap().contains(&token));
        online(event)
    })
    .await;
    let directory = base.path().join("profile-test");
    for file in std::fs::read_dir(directory).unwrap() {
        let content = std::fs::read(file.unwrap().path()).unwrap();
        assert!(!content.windows(token.len()).any(|w| w == token.as_bytes()));
    }
}

#[tokio::test]
async fn unlock_reconnects_even_if_the_instance_answers_late() {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let user = mock.create_user("alice");
    let base = tempfile::tempdir().unwrap();
    let sessions = sessions(base.path());
    let mut events = sessions.subscribe();
    create(&sessions).await;
    run(&sessions, login(&mock, &user)).await.unwrap();
    until(&mut events, online).await;

    run(&sessions, Command::Lock).await.unwrap();
    assert_eq!(phase(&sessions), Phase::Locked);
    assert_eq!(sessions.client().unwrap_err().code, ErrorCode::Locked);
    // The lock also cuts the connection.
    for _ in 0..100 {
        if mock.connection_count() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(mock.connection_count(), 0);

    let error = run(
        &sessions,
        Command::Unlock {
            passphrase: secret("tambour-glacier-virgule-neuf"),
        },
    );
    assert_eq!(error.await.unwrap_err(), ErrorCode::WrongPassphrase);

    // The client tries again by itself, so one fault is not sufficient.
    for _ in 0..6 {
        mock.fail_next("GET /", Fault::LostRequest);
    }
    unlock(&sessions).await;
    // The vault is usable before the instance answers.
    assert_eq!(phase(&sessions), Phase::Ready);
    until(&mut events, |event| {
        matches!(event, Event::Connection(Connection::Offline { .. }))
    })
    .await;
    until(&mut events, online).await;
    assert!(sessions.client().is_ok());
    mock.assert_no_violation();
}

#[tokio::test]
async fn a_session_revoked_elsewhere_signs_out() {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let user = mock.create_user("alice");
    let base = tempfile::tempdir().unwrap();
    let sessions = sessions(base.path());
    let mut events = sessions.subscribe();
    create(&sessions).await;
    run(&sessions, login(&mock, &user)).await.unwrap();
    until(&mut events, online).await;
    sessions
        .client()
        .unwrap()
        .logout(&tss_stoat::HumanAction::from_click())
        .await
        .unwrap();
    until(&mut events, |event| is_phase(event, Phase::LoggedOut)).await;
    // The token is gone from the vault too.
    run(&sessions, Command::Lock).await.unwrap();
    unlock(&sessions).await;
    assert_eq!(phase(&sessions), Phase::LoggedOut);
}

#[tokio::test]
async fn a_profile_belongs_to_one_account() {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let (alice, bob) = (mock.create_user("alice"), mock.create_user("bob"));
    let base = tempfile::tempdir().unwrap();
    let sessions = sessions(base.path());
    create(&sessions).await;
    run(&sessions, login(&mock, &alice)).await.unwrap();
    // The client is available as soon as the task runs.
    while run(&sessions, Command::Logout).await.is_err() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let error = run(&sessions, login(&mock, &bob)).await.unwrap_err();
    assert_eq!(error, ErrorCode::Conflict);
    assert_eq!(phase(&sessions), Phase::LoggedOut);
    run(&sessions, login(&mock, &alice)).await.unwrap();
}

#[tokio::test]
async fn settings_are_checked_and_kept() {
    let base = tempfile::tempdir().unwrap();
    let sessions = sessions(base.path());
    create(&sessions).await;
    let settings = |minutes| Settings {
        auto_lock_minutes: minutes,
        ..Settings::default()
    };
    for minutes in [0, 100_000] {
        let error = run(&sessions, Command::SetSettings(settings(minutes)));
        assert_eq!(error.await.unwrap_err(), ErrorCode::BadRequest);
    }
    run(&sessions, Command::SetSettings(settings(7)))
        .await
        .unwrap();
    run(&sessions, Command::Lock).await.unwrap();
    unlock(&sessions).await;
    let reply = run(&sessions, Command::GetSettings).await.unwrap();
    assert!(matches!(reply, Reply::Settings(kept) if kept == settings(7)));
}

#[tokio::test]
async fn passphrase_commands() {
    let base = tempfile::tempdir().unwrap();
    let sessions = sessions(base.path());
    let reply = run(&sessions, Command::GeneratePassphrase).await.unwrap();
    let Reply::Passphrase(phrase) = reply else {
        panic!("another reply")
    };
    let estimate = |passphrase| run(&sessions, Command::EstimatePassphrase { passphrase });
    let good = estimate(phrase).await.unwrap();
    assert!(matches!(good, Reply::Strength(s) if s.acceptable && s.bits > 50));
    let weak = estimate(secret("password")).await.unwrap();
    assert!(matches!(weak, Reply::Strength(s) if !s.acceptable && s.bits < 20));

    create(&sessions).await;
    let new = secret("tambour-glacier-virgule-neuf");
    let change = Command::ChangePassphrase {
        current: secret(PASSPHRASE),
        new: new.clone(),
    };
    run(&sessions, change).await.unwrap();
    run(&sessions, Command::Lock).await.unwrap();
    run(&sessions, Command::Unlock { passphrase: new })
        .await
        .unwrap();
}
