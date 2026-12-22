use std::time::{Duration, Instant};

use tss_mock::{Fault, MockServer, Options};
use tss_stoat::{ApiUrl, ClientConfig, Connector, Delivery, Error, ProfileEdit};

use crate::{click, client, fast_client, id, mock, pair, text_message};

const SELF: &str = "GET /users/@me";

fn count(mock: &MockServer, operation: &str) -> usize {
    mock.records()
        .iter()
        .filter(|record| record.operation == operation)
        .count()
}

#[tokio::test]
async fn reads_are_tried_again() {
    let mock = mock().await;
    let client = client(&mock, &mock.create_user("alice")).await;
    let before = count(&mock, SELF);
    mock.fail_next(SELF, Fault::Status(503));
    mock.fail_next(SELF, Fault::LostRequest);
    client.fetch_self().await.unwrap();
    assert_eq!(count(&mock, SELF) - before, 3);
    for _ in 0..4 {
        mock.fail_next(SELF, Fault::Status(502));
    }
    assert!(matches!(
        client.fetch_self().await,
        Err(Error::Api { status: 502, .. })
    ));
    // A refusal is final.
    mock.fail_next(SELF, Fault::Status(404));
    let before = count(&mock, SELF);
    assert!(client.fetch_self().await.is_err());
    assert_eq!(count(&mock, SELF) - before, 1);
}

#[tokio::test]
async fn i8_i9_writes_are_never_repeated_after_a_doubt() {
    let pair = pair().await;
    let operation = "PATCH /users/{target}";
    for fault in [
        Fault::Status(503),
        Fault::LostRequest,
        Fault::LostAnswer,
        Fault::Delay(10_000),
    ] {
        let before = count(&pair.mock, operation);
        pair.mock.fail_next(operation, fault.clone());
        let edit = ProfileEdit {
            display_name: Some("Alice".into()),
            ..ProfileEdit::default()
        };
        let error = pair.alice.edit_self(&edit, &click()).await.unwrap_err();
        assert_eq!(error.delivery(), Delivery::Unknown, "{fault:?}");
        assert_eq!(count(&pair.mock, operation) - before, 1, "{fault:?}");
    }
}

#[tokio::test]
async fn redirects_are_not_followed() {
    let mock = mock().await;
    let stranger = crate::mock().await;
    let client = client(&mock, &mock.create_user("alice")).await;
    mock.fail_next(
        SELF,
        Fault::Redirect(format!("{}/users/@me", stranger.url())),
    );
    assert!(matches!(
        client.fetch_self().await,
        Err(Error::InvalidResponse(_))
    ));
    assert!(stranger.records().is_empty());
}

#[tokio::test]
async fn unreachable_server_is_a_connection_error() {
    let url = {
        let mock = mock().await;
        mock.url()
    };
    // The port is free again after the server stops.
    tokio::time::sleep(Duration::from_millis(50)).await;
    let result = Connector::discover(ApiUrl::parse(&url).unwrap(), fast_client()).await;
    let error = result.err().unwrap();
    // Windows tries a closed port again for two seconds, longer than the test waits.
    let is_slow = cfg!(windows) && matches!(error, Error::Timeout);
    assert!(
        is_slow || matches!(error, Error::Connect | Error::ConnectionLost),
        "{error}"
    );
}

#[tokio::test]
async fn i10_the_instance_configuration_is_checked() {
    let mock = mock().await;
    let base = mock.url();
    let configuration = |ws: &str, files: &str| {
        let limits =
            r#"{"message_length":2000,"message_attachments":5,"file_upload_size_limits":{}}"#;
        format!(
            r#"{{"revolt":"0.16.6","ws":"{ws}","features":{{
                "autumn":{{"enabled":true,"url":"{files}"}},"january":{{"enabled":false,"url":""}},
                "limits":{{"global":{{"group_size":100,"message_replies":5,"message_reactions":20,"body_limit_size":1000}},
                "new_user":{limits},"default":{limits}}}}}}}"#
        )
    };
    let ws = base.replacen("http", "ws", 1);
    for (ws, files, accepted) in [
        (ws.as_str(), base.as_str(), true),
        ("ws://example.org", base.as_str(), false),
        (ws.as_str(), "http://files.example.org", false),
        (ws.as_str(), "https://user@example.org", false),
        (ws.as_str(), "file:///etc/passwd", false),
    ] {
        mock.fail_next("GET /", Fault::Body(configuration(ws, files)));
        let result = Connector::discover(ApiUrl::parse(&base).unwrap(), fast_client()).await;
        assert_eq!(result.is_ok(), accepted, "{ws} {files}");
    }
}

#[tokio::test]
async fn rate_limits_are_respected() {
    let mock = MockServer::start(Options {
        rate_limits: true,
        ..Options::default()
    })
    .await
    .unwrap();
    let (a, b) = (mock.create_user("alice"), mock.create_user("bob"));
    mock.befriend(&a, &b);
    let alice = client(&mock, &a).await;
    let dm = alice
        .open_dm(&id(&b.id), &click())
        .await
        .unwrap()
        .id()
        .clone();
    let start = Instant::now();
    // The limit is 10 messages in 10 seconds.
    for n in 0..11 {
        alice
            .send_message(&dm, &text_message(&format!("m{n}")), &click())
            .await
            .unwrap();
    }
    assert!(
        start.elapsed() > Duration::from_secs(9),
        "{:?}",
        start.elapsed()
    );
    // The client waited by itself: the server refused nothing.
    assert_eq!(count(&mock, "POST /channels/{target}/messages"), 11);

    // Without the patience, the caller learns the time to wait.
    let config = ClientConfig {
        max_rate_limit_wait: Duration::from_secs(1),
        ..fast_client()
    };
    let connector = Connector::discover(ApiUrl::parse(&mock.url()).unwrap(), config)
        .await
        .unwrap();
    let alice = connector
        .resume(mock.create_session(&a).into())
        .await
        .unwrap();
    let error = loop {
        if let Err(error) = alice.send_message(&dm, &text_message("x"), &click()).await {
            break error;
        }
    };
    assert!(
        matches!(error, Error::RateLimited { retry_after } if retry_after > Duration::from_secs(1)),
        "{error}"
    );
    assert_eq!(error.delivery(), Delivery::NotSent);
    mock.assert_no_violation();
}
