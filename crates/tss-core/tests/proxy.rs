//! The whole program behind a proxy: nothing goes around it (I10, ADR 0101).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::time::Duration;

use common::*;
use tss_core::program::Program;
use tss_ipc::{
    Command, Connection, Delivery, ErrorCode, Event, LoginOutcome, Phase, Privacy, Proxy, Reply,
    RequestId, Settings, UserId,
};
use tss_mock::{MockServer, Options, SocksProxy, Trap};

/// The server announces the port of the trap. Only a proxy leads to the real one.
async fn hidden() -> (Trap, MockServer) {
    let trap = Trap::start().await.unwrap();
    let options = Options {
        announced_port: Some(trap.port()),
        ..Options::default()
    };
    (trap, MockServer::start(options).await.unwrap())
}

fn tor(proxy: &SocksProxy) -> Proxy {
    Proxy::Tor {
        address: proxy.address().to_string(),
    }
}

async fn current(program: &Program) -> Proxy {
    match run(program, Command::GetProxy).await {
        Ok(Reply::Proxy(proxy)) => proxy,
        other => panic!("{other:?}"),
    }
}

fn offline(event: &Event) -> bool {
    matches!(event, Event::Connection(Connection::Offline { .. }))
}

#[tokio::test]
async fn i10_nothing_goes_around_the_proxy_from_the_first_connection() {
    let (trap, mock) = hidden().await;
    let user = mock.create_user("alice");
    let proxy = SocksProxy::start(0, mock.address()).await.unwrap();
    let (port, tor) = (proxy.address().port(), tor(&proxy));
    let base = tempfile::tempdir().unwrap();
    let program = program(base.path());
    let mut events = program.sessions().subscribe();

    // Before the vault exists, there is no route and no connection.
    let set = || Command::SetProxy(tor.clone());
    assert_eq!(run(&program, set()).await.unwrap_err(), ErrorCode::Locked);
    create(&program).await;
    assert_eq!(current(&program).await, Proxy::Direct);
    run(&program, set()).await.unwrap();
    assert_eq!(phase(&program), Phase::LoggedOut);

    // First sign-in, then the events.
    let reply = run(&program, login(&mock, &user)).await.unwrap();
    assert!(matches!(reply, Reply::Login(LoginOutcome::LoggedIn)));
    until(&mut events, online).await;

    // The other settings do not touch the route, and the same route again changes nothing.
    let settings = Command::SetSettings(Settings::default());
    run(&program, settings).await.unwrap();
    run(&program, set()).await.unwrap();
    assert_eq!(current(&program).await, tor);
    assert_eq!(phase(&program), Phase::Ready);

    // The proxy falls, and the program starts again without it.
    let first = proxy.visits();
    proxy.stop().await;
    until(&mut events, offline).await;
    run(&program, Command::Lock).await.unwrap();
    unlock(&program).await;
    // After several tries of the same call.
    until(&mut events, offline).await;
    let proxy = SocksProxy::start(port, mock.address()).await.unwrap();
    until(&mut events, online).await;

    assert_eq!(trap.visits(), 0, "a connection avoided the proxy");
    let second = proxy.visits();
    assert!(first.iter().chain(&second).all(|visit| visit.by_name));
    // Each unlock takes new circuits.
    assert!(first[0].user.is_some() && second[0].user.is_some());
    assert_ne!(first[0].user, second[0].user);
    mock.assert_no_violation();
}

#[tokio::test]
async fn i10_a_sign_in_without_the_proxy_fails_and_stays_silent() {
    let (trap, mock) = hidden().await;
    let user = mock.create_user("alice");
    let proxy = SocksProxy::start(0, mock.address()).await.unwrap();
    let route = tor(&proxy);
    proxy.stop().await;
    let base = tempfile::tempdir().unwrap();
    let program = program(base.path());
    create(&program).await;
    run(&program, Command::SetProxy(route)).await.unwrap();
    let error = run(&program, login(&mock, &user)).await.unwrap_err();
    assert_eq!(error, ErrorCode::ProxyFailed);
    assert_eq!(trap.visits(), 0);

    let name = Proxy::Socks5 {
        address: "proxy.example.org:1080".into(),
    };
    let error = run(&program, Command::SetProxy(name)).await.unwrap_err();
    assert_eq!(error, ErrorCode::BadRequest);
    assert_ne!(current(&program).await, Proxy::Direct);
}

#[tokio::test]
async fn i10_a_change_of_route_locks_the_vault() {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let user = mock.create_user("alice");
    let base = tempfile::tempdir().unwrap();
    let program = program(base.path());
    let mut events = program.sessions().subscribe();
    create(&program).await;
    run(&program, login(&mock, &user)).await.unwrap();
    until(&mut events, online).await;
    // Calls that started before a lock, and before the change of route.
    let older = program.sessions().client().unwrap();
    run(&program, Command::Lock).await.unwrap();
    unlock(&program).await;
    until(&mut events, online).await;
    let old = program.sessions().client().unwrap();

    let proxy = SocksProxy::start(0, mock.address()).await.unwrap();
    run(&program, Command::SetProxy(tor(&proxy))).await.unwrap();
    assert_eq!(phase(&program), Phase::Locked);
    // A task that still had an old connection cannot use it.
    let before = mock.records().len();
    assert!(old.fetch_self().await.is_err());
    assert!(older.fetch_self().await.is_err());
    assert_eq!(mock.records().len(), before);

    unlock(&program).await;
    until(&mut events, online).await;
    assert!(proxy.visits().len() >= 2);
}

#[tokio::test]
async fn a_message_written_without_the_proxy_leaves_once_it_is_back() {
    let (trap, mock) = hidden().await;
    let (alice, bob) = (mock.create_user("alice"), mock.create_user("bob"));
    mock.befriend(&alice, &bob);
    let proxy = SocksProxy::start(0, mock.address()).await.unwrap();
    let port = proxy.address().port();
    let base = tempfile::tempdir().unwrap();
    let program = program(base.path());
    let mut events = program.sessions().subscribe();
    create(&program).await;
    run(&program, Command::SetProxy(tor(&proxy))).await.unwrap();
    run(&program, login(&mock, &alice)).await.unwrap();
    until(&mut events, online).await;
    let user = UserId::new(&bob.id).unwrap();
    let Reply::Channel(channel) = run(&program, Command::OpenDirect { user }).await.unwrap() else {
        panic!("another reply")
    };

    proxy.stop().await;
    until(&mut events, offline).await;
    let message = Command::SendMessage {
        request: RequestId::new("r1").unwrap(),
        channel: channel.id,
        content: "hello".into(),
        replies: Vec::new(),
        mention_replied: false,
        uploads: Vec::new(),
        expected_privacy: Privacy::Clear,
    };
    run(&program, message).await.unwrap();
    // Time for a first try, which fails.
    tokio::time::sleep(Duration::from_millis(500)).await;

    let _proxy = SocksProxy::start(port, mock.address()).await.unwrap();
    let sent = |event: &Event| matches!(event, Event::Message(m) if m.delivery == Delivery::Sent);
    until(&mut events, sent).await;
    let sends = mock.records();
    let sends = sends
        .iter()
        .filter(|record| record.operation == "POST /channels/{target}/messages");
    assert_eq!(sends.count(), 1);
    assert_eq!(trap.visits(), 0);
}
