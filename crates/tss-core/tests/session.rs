//! Life of the vault and of the session, against the simulated server.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::time::Duration;

use common::*;
use tss_ipc::{
    AccountProof, Command, Connection, ErrorCode, Event, LoginOutcome, MfaMethod, Mute,
    NotificationLevel, NotificationRule, NotificationTarget, Phase, Reply, SecretInput, ServerId,
    Settings,
};
use tss_mock::{Fault, MockServer, Options};

#[tokio::test]
async fn first_launch_to_sign_out() {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let user = mock.create_user("alice");
    let base = tempfile::tempdir().unwrap();
    let program = program(base.path());
    let mut events = program.sessions().subscribe();
    assert_eq!(phase(&program), Phase::NoVault);
    assert_eq!(
        run(&program, Command::GetSettings).await.unwrap_err(),
        ErrorCode::Locked
    );
    create(&program).await;
    assert_eq!(phase(&program), Phase::LoggedOut);

    let reply = run(&program, login(&mock, &user)).await.unwrap();
    assert!(matches!(reply, Reply::Login(LoginOutcome::LoggedIn)));
    assert_eq!(phase(&program), Phase::Ready);
    until(&mut events, online).await;
    let me = program
        .sessions()
        .with_state(|state, _| state.me().clone())
        .unwrap();
    assert_eq!(me.as_str(), user.id);
    assert_eq!(
        run(&program, login(&mock, &user)).await.unwrap_err(),
        ErrorCode::Conflict
    );

    // The instance is unreachable: the session stays, so it can be ended later.
    mock.fail_next("POST /auth/session/logout", Fault::LostRequest);
    let error = run(&program, Command::Logout).await.unwrap_err();
    assert_eq!(error, ErrorCode::Offline);
    assert_eq!(phase(&program), Phase::Ready);
    run(&program, Command::Logout).await.unwrap();
    assert_eq!(phase(&program), Phase::LoggedOut);
    mock.assert_no_violation();
}

#[tokio::test]
async fn sign_in_with_a_second_factor() {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let user = mock.create_user("alice");
    let totp = mock.enable_totp(&user);
    let base = tempfile::tempdir().unwrap();
    let program = program(base.path());
    create(&program).await;
    let reply = run(&program, login(&mock, &user)).await.unwrap();
    let Reply::Login(LoginOutcome::Mfa { ticket, methods }) = reply else {
        panic!("a second factor is necessary")
    };
    assert_eq!(methods, [MfaMethod::Totp, MfaMethod::Recovery]);
    let answer = |code: &str| Command::LoginMfa {
        ticket: ticket.clone(),
        method: MfaMethod::Totp,
        code: secret(code),
    };
    let error = run(&program, answer("000")).await.unwrap_err();
    assert_eq!(error, ErrorCode::InvalidMfaCode);
    run(&program, answer(&tss_mock::totp_code(&totp)))
        .await
        .unwrap();
    assert_eq!(phase(&program), Phase::Ready);
    // The ticket is gone.
    let error = run(&program, answer("000")).await.unwrap_err();
    assert_eq!(error, ErrorCode::NotFound);
}

#[tokio::test]
async fn i2_no_reply_and_no_file_holds_the_token() {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let user = mock.create_user("alice");
    let token = mock.create_session(&user);
    let base = tempfile::tempdir().unwrap();
    let program = program(base.path());
    let mut events = program.sessions().subscribe();
    create(&program).await;
    let import = |token: &str| Command::ImportToken {
        instance: mock.url(),
        token: secret(token),
    };
    let error = run(&program, import("wrong")).await.unwrap_err();
    assert_eq!(error, ErrorCode::InvalidCredentials);
    let reply = run(&program, import(&token)).await.unwrap();
    assert!(!serde_json::to_string(&reply).unwrap().contains(&token));
    until(&mut events, |event| {
        assert!(!serde_json::to_string(event).unwrap().contains(&token));
        online(event)
    })
    .await;
    let directory = base.path().join("profile-test");
    for file in std::fs::read_dir(directory).unwrap() {
        let path = file.unwrap().path();
        // Windows lets nobody read the lock file while the program runs. It is empty.
        if path.ends_with("lock") {
            assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
            continue;
        }
        let content = std::fs::read(path).unwrap();
        assert!(!content.windows(token.len()).any(|w| w == token.as_bytes()));
    }
}

#[tokio::test]
async fn i7_account_secrets_stay_out_of_files_and_events() {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let user = mock.create_user("alice");
    let base = tempfile::tempdir().unwrap();
    let program = program(base.path());
    let mut events = program.sessions().subscribe();
    create(&program).await;
    run(&program, login(&mock, &user)).await.unwrap();
    until(&mut events, online).await;

    let proof = AccountProof {
        method: MfaMethod::Password,
        code: secret(&user.password),
    };
    let reply = run(&program, Command::BeginTotp { proof }).await.unwrap();
    let Reply::TotpSetup(setup) = reply else {
        panic!("not a key")
    };
    let code = secret(&tss_mock::totp_code(setup.secret.expose()));
    run(&program, Command::ConfirmTotp { code }).await.unwrap();
    let mut secrets = vec![setup.secret.expose(), user.password.as_str()];
    secrets.extend(setup.recovery_codes.iter().map(SecretInput::expose));
    // This change gives an event. Nothing before it said a secret.
    let rename = Command::ChangeUsername {
        username: "alicia".into(),
        password: secret(&user.password),
    };
    run(&program, rename).await.unwrap();
    until(&mut events, |event| {
        let text = serde_json::to_string(event).unwrap();
        assert!(!secrets.iter().any(|secret| text.contains(secret)));
        text.contains("alicia")
    })
    .await;
    for file in std::fs::read_dir(base.path().join("profile-test")).unwrap() {
        let path = file.unwrap().path();
        if path.ends_with("lock") {
            continue;
        }
        let content = std::fs::read(path).unwrap();
        for secret in &secrets {
            let secret = secret.as_bytes();
            assert!(!content.windows(secret.len()).any(|w| w == secret));
        }
    }
    mock.assert_no_violation();
}

#[tokio::test]
async fn two_pages_that_prepare_a_second_factor_show_the_same_codes() {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let user = mock.create_user("alice");
    let base = tempfile::tempdir().unwrap();
    let program = program(base.path());
    let mut events = program.sessions().subscribe();
    create(&program).await;
    run(&program, login(&mock, &user)).await.unwrap();
    until(&mut events, online).await;
    // The first page waits while the second one starts.
    mock.fail_next("PATCH /auth/mfa/recovery", Fault::Delay(200));
    let begin = || {
        let proof = AccountProof {
            method: MfaMethod::Password,
            code: secret(&user.password),
        };
        run(&program, Command::BeginTotp { proof })
    };
    let codes = |reply| match reply {
        Ok(Reply::TotpSetup(setup)) => setup
            .recovery_codes
            .iter()
            .map(|code| code.expose().to_owned())
            .collect::<Vec<_>>(),
        other => panic!("not a key: {other:?}"),
    };
    let (first, second) = tokio::join!(begin(), begin());
    assert_eq!(codes(first), codes(second));
    mock.assert_no_violation();
}

#[tokio::test]
async fn unlock_reconnects_even_if_the_instance_answers_late() {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let user = mock.create_user("alice");
    let base = tempfile::tempdir().unwrap();
    let program = program(base.path());
    let mut events = program.sessions().subscribe();
    create(&program).await;
    run(&program, login(&mock, &user)).await.unwrap();
    until(&mut events, online).await;

    run(&program, Command::Lock).await.unwrap();
    assert_eq!(phase(&program), Phase::Locked);
    assert_eq!(
        program.sessions().client().unwrap_err().code,
        ErrorCode::Locked
    );
    // The lock also cuts the connection.
    for _ in 0..100 {
        if mock.connection_count() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(mock.connection_count(), 0);

    let error = run(
        &program,
        Command::Unlock {
            passphrase: secret("tambour-glacier-virgule-neuf"),
        },
    );
    assert_eq!(error.await.unwrap_err(), ErrorCode::WrongPassphrase);

    // The client tries again by itself, so one fault is not sufficient.
    for _ in 0..6 {
        mock.fail_next("GET /", Fault::LostRequest);
    }
    unlock(&program).await;
    // The vault is usable before the instance answers.
    assert_eq!(phase(&program), Phase::Ready);
    let reply = run(&program, Command::Snapshot).await.unwrap();
    assert!(matches!(reply, Reply::Snapshot(snapshot) if snapshot.me.as_str() == user.id));
    until(&mut events, |event| {
        matches!(event, Event::Connection(Connection::Offline { .. }))
    })
    .await;
    until(&mut events, online).await;
    assert!(program.sessions().client().is_ok());
    mock.assert_no_violation();
}

#[tokio::test]
async fn a_session_revoked_elsewhere_signs_out() {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let user = mock.create_user("alice");
    let base = tempfile::tempdir().unwrap();
    let program = program(base.path());
    let mut events = program.sessions().subscribe();
    create(&program).await;
    run(&program, login(&mock, &user)).await.unwrap();
    until(&mut events, online).await;
    program
        .sessions()
        .client()
        .unwrap()
        .logout(&tss_stoat::HumanAction::from_click())
        .await
        .unwrap();
    until(&mut events, |event| is_phase(event, Phase::LoggedOut)).await;
    // The token is gone from the vault too.
    run(&program, Command::Lock).await.unwrap();
    unlock(&program).await;
    assert_eq!(phase(&program), Phase::LoggedOut);
}

#[tokio::test]
async fn a_profile_belongs_to_one_account() {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let (alice, bob) = (mock.create_user("alice"), mock.create_user("bob"));
    let base = tempfile::tempdir().unwrap();
    let program = program(base.path());
    create(&program).await;
    run(&program, login(&mock, &alice)).await.unwrap();
    // The client is available as soon as the task runs.
    while run(&program, Command::Logout).await.is_err() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let error = run(&program, login(&mock, &bob)).await.unwrap_err();
    assert_eq!(error, ErrorCode::Conflict);
    assert_eq!(phase(&program), Phase::LoggedOut);
    run(&program, login(&mock, &alice)).await.unwrap();
}

#[tokio::test]
async fn settings_are_checked_and_kept() {
    let base = tempfile::tempdir().unwrap();
    let program = program(base.path());
    create(&program).await;
    let settings = |minutes| Settings {
        auto_lock_minutes: minutes,
        glass: false,
        ..Settings::default()
    };
    for minutes in [0, 100_000] {
        let error = run(&program, Command::SetSettings(settings(minutes)));
        assert_eq!(error.await.unwrap_err(), ErrorCode::BadRequest);
    }
    run(&program, Command::SetSettings(settings(7)))
        .await
        .unwrap();
    run(&program, Command::Lock).await.unwrap();
    unlock(&program).await;
    let reply = run(&program, Command::GetSettings).await.unwrap();
    assert!(matches!(reply, Reply::Settings(kept) if kept == settings(7)));
}

#[tokio::test]
async fn passphrase_commands() {
    let base = tempfile::tempdir().unwrap();
    let program = program(base.path());
    let reply = run(&program, Command::GeneratePassphrase).await.unwrap();
    let Reply::Passphrase(phrase) = reply else {
        panic!("another reply")
    };
    let estimate = |passphrase| run(&program, Command::EstimatePassphrase { passphrase });
    let good = estimate(phrase).await.unwrap();
    assert!(matches!(good, Reply::Strength(s) if s.acceptable && s.bits > 50));
    let weak = estimate(secret("password")).await.unwrap();
    assert!(matches!(weak, Reply::Strength(s) if !s.acceptable && s.bits < 20));

    create(&program).await;
    let new = secret("tambour-glacier-virgule-neuf");
    let change = Command::ChangePassphrase {
        current: secret(PASSPHRASE),
        new: new.clone(),
    };
    run(&program, change).await.unwrap();
    run(&program, Command::Lock).await.unwrap();
    run(&program, Command::Unlock { passphrase: new })
        .await
        .unwrap();
}

#[tokio::test]
async fn the_notification_rules_are_shared_with_the_other_clients() {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let user = mock.create_user("alice");
    let bases = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
    let programs = bases.each_ref().map(|base| program(base.path()));
    let mut events = programs.each_ref().map(|p| p.sessions().subscribe());
    for (program, events) in programs.iter().zip(&mut events) {
        create(program).await;
        run(program, login(&mock, &user)).await.unwrap();
        until(events, online).await;
    }
    let target = NotificationTarget::Server(ServerId::new("01HZX2N8R7Q8Z3V8T0WJ2M4K5P").unwrap());
    let rule = NotificationRule {
        level: Some(NotificationLevel::All),
        mute: Some(Mute { until: None }),
    };
    let command = Command::SetNotificationRule {
        target: target.clone(),
        rule,
    };
    run(&programs[0], command).await.unwrap();
    for (program, events) in programs.iter().zip(&mut events) {
        until(
            events,
            |event| matches!(event, Event::NotificationRules(rules) if rules.get(&target) == rule),
        )
        .await;
        let Reply::Snapshot(snapshot) = run(program, Command::Snapshot).await.unwrap() else {
            panic!("no snapshot");
        };
        assert_eq!(snapshot.notifications.get(&target), rule);
    }

    // They come back after a lock.
    run(&programs[1], Command::Lock).await.unwrap();
    unlock(&programs[1]).await;
    until(
        &mut events[1],
        |event| matches!(event, Event::NotificationRules(rules) if rules.get(&target) == rule),
    )
    .await;
    mock.assert_no_violation();
}

#[tokio::test]
async fn an_account_without_a_name_goes_back_to_the_official_client() {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let user = mock.create_user("alice");
    mock.remove_name(&user);
    let base = tempfile::tempdir().unwrap();
    let program = program(base.path());
    create(&program).await;
    assert_eq!(
        run(&program, login(&mock, &user)).await.unwrap_err(),
        ErrorCode::AccountUnfinished
    );
    assert_eq!(phase(&program), Phase::LoggedOut);
    let last = mock.records().pop().unwrap();
    assert_eq!(last.operation, "POST /auth/session/logout");
    mock.assert_no_violation();
}
