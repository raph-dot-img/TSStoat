//! Everything goes through the proxy, or nothing leaves (I10, ADR 0101).

use std::time::Duration;

use secrecy::SecretString;
use tss_mock::{MockServer, Options, SocksProxy, TestUser, Trap};
use tss_stoat::gateway::GatewayEvent;
use tss_stoat::media::Upload;
use tss_stoat::model::FileTag;
use tss_stoat::{ApiUrl, Client, ClientConfig, Connector, Delivery, Error, Proxy};

use crate::{click, fast_client, fast_gateway};

/// The server announces the port of the trap. Only the proxy leads to the real one.
struct Hidden {
    trap: Trap,
    mock: MockServer,
    alice: TestUser,
}

async fn hidden() -> Hidden {
    let trap = Trap::start().await.unwrap();
    let mock = MockServer::start(Options {
        announced_port: Some(trap.port()),
        ..Options::default()
    })
    .await
    .unwrap();
    let alice = mock.create_user("alice");
    Hidden { trap, mock, alice }
}

impl Hidden {
    async fn discover(&self, proxy: Proxy) -> Result<Connector, Error> {
        let config = ClientConfig {
            proxy: Some(proxy),
            ..fast_client()
        };
        Connector::discover(ApiUrl::parse(&self.mock.url()).unwrap(), config).await
    }

    async fn client(&self, proxy: Proxy) -> Client {
        let token = SecretString::from(self.mock.create_session(&self.alice));
        let connector = self.discover(proxy).await.unwrap();
        connector.resume(token).await.unwrap()
    }
}

/// Uses the file server and the API.
async fn upload(client: &Client) -> Result<(), Error> {
    let upload = Upload {
        name: "a.txt".into(),
        bytes: "text".into(),
    };
    let tag = FileTag::Attachments;
    client.upload_file(&tag, &upload, None, &click()).await?;
    let media = client.media();
    media.default_avatar(client.user_id(), 100_000).await?;
    Ok(())
}

#[tokio::test]
async fn i10_all_the_traffic_goes_through_the_proxy() {
    let hidden = hidden().await;
    let proxy = SocksProxy::start(0, hidden.mock.address()).await.unwrap();
    let address = proxy.address().to_string();
    let client = hidden.client(Proxy::tor(&address).unwrap()).await;
    upload(&client).await.unwrap();
    let mut events = client.connect_events(fast_gateway()).unwrap();
    assert!(matches!(events.next().await, Some(GatewayEvent::Ready(_))));

    // The proxy falls: the client stays offline, and a write says that nothing left.
    let port = proxy.address().port();
    let first = proxy.visits();
    proxy.stop().await;
    for _ in 0..3 {
        while !matches!(
            events.next().await.unwrap(),
            GatewayEvent::Disconnected { .. }
        ) {}
    }
    let error = upload(&client).await.unwrap_err();
    assert!(matches!(error, Error::Proxy), "{error}");
    assert_eq!(error.delivery(), Delivery::NotSent);
    let other = hidden.discover(Proxy::tor(&address).unwrap()).await;
    assert!(matches!(other, Err(Error::Proxy)));

    // It comes back: the client too.
    let proxy = SocksProxy::start(port, hidden.mock.address())
        .await
        .unwrap();
    let ready = async { while !matches!(events.next().await, Some(GatewayEvent::Ready(_))) {} };
    tokio::time::timeout(Duration::from_secs(10), ready)
        .await
        .unwrap();
    upload(&client).await.unwrap();

    assert_eq!(hidden.trap.visits(), 0, "a connection avoided the proxy");
    let visits = [first, proxy.visits()].concat();
    // HTTP and events, before and after.
    assert!(visits.len() >= 4, "{visits:?}");
    for visit in &visits {
        assert!(visit.by_name, "the client resolved a name: {visit:?}");
        assert_eq!(
            (visit.host.as_str(), visit.port),
            ("localhost", hidden.trap.port())
        );
        assert_eq!(visit.user, visits[0].user, "one account, one circuit");
    }
    assert!(visits[0].user.is_some());
    hidden.mock.assert_no_violation();
}

/// Without this test, a trap that sees nothing would prove nothing.
#[tokio::test]
async fn the_trap_sees_a_direct_connection() {
    let hidden = hidden().await;
    let api = ApiUrl::parse(&hidden.mock.url()).unwrap();
    assert!(Connector::discover(api, fast_client()).await.is_err());
    assert!(hidden.trap.visits() > 0);
}

#[tokio::test]
async fn another_proxy_gets_no_name_and_each_tor_route_has_its_own() {
    let hidden = hidden().await;
    let proxy = SocksProxy::start(0, hidden.mock.address()).await.unwrap();
    let address = proxy.address().to_string();
    for route in [
        Proxy::socks5(&address),
        Proxy::tor(&address),
        Proxy::tor(&address),
    ] {
        hidden.discover(route.unwrap()).await.unwrap();
    }
    let users: Vec<_> = proxy.visits().into_iter().map(|visit| visit.user).collect();
    assert_eq!(users.len(), 3);
    assert!(users[0].is_none() && users[1].is_some() && users[2].is_some());
    assert_ne!(users[1], users[2]);
}

#[tokio::test]
async fn a_closed_client_sends_nothing_more() {
    let hidden = hidden().await;
    let proxy = SocksProxy::start(0, hidden.mock.address()).await.unwrap();
    let route = Proxy::tor(&proxy.address().to_string()).unwrap();
    let client = hidden.client(route).await;
    let copy = client.clone();
    client.close();
    let before = hidden.mock.records().len();
    let error = upload(&copy).await.unwrap_err();
    assert!(matches!(error, Error::ConnectionLost));
    assert_eq!(hidden.mock.records().len(), before);
}
