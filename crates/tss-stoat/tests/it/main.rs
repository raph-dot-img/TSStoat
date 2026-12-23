//! Tests of the client against the simulated server. No test uses the network.

#![allow(clippy::unwrap_used, clippy::expect_used)] // clippy.toml covers only functions marked as tests.

mod account;
mod gateway;
mod hostile;
mod media;
mod messages;
mod proxy;
mod requests;
mod servers;
mod users;

use std::time::Duration;

use secrecy::SecretString;
use tss_mock::{MockServer, Options, TestUser};
use tss_stoat::gateway::{Gateway, GatewayConfig, GatewayEvent};
use tss_stoat::model::Channel;
use tss_stoat::state::StoatState;
use tss_stoat::{ApiUrl, Client, ClientConfig, Connector, HumanAction, Id, Nonce, OutgoingMessage};

fn id(text: &str) -> Id {
    Id::parse(text).unwrap()
}

fn click() -> HumanAction {
    HumanAction::from_click()
}

fn text_message(content: &str) -> OutgoingMessage {
    OutgoingMessage {
        nonce: Nonce::random().unwrap(),
        content: content.into(),
        attachments: Vec::new(),
        replies: Vec::new(),
    }
}

fn fast_client() -> ClientConfig {
    ClientConfig {
        request_timeout: Duration::from_secs(2),
        max_rate_limit_wait: Duration::from_secs(15),
        ..ClientConfig::default()
    }
}

fn fast_gateway() -> GatewayConfig {
    GatewayConfig {
        connect_timeout: Duration::from_secs(2),
        ping_interval: Duration::from_millis(100),
        pong_timeout: Duration::from_millis(200),
        min_backoff: Duration::from_millis(10),
        max_backoff: Duration::from_millis(40),
        ..GatewayConfig::default()
    }
}

async fn mock() -> MockServer {
    MockServer::start(Options::default()).await.unwrap()
}

async fn connector(mock: &MockServer) -> Connector {
    Connector::discover(ApiUrl::parse(&mock.url()).unwrap(), fast_client())
        .await
        .unwrap()
}

async fn client(mock: &MockServer, user: &TestUser) -> Client {
    let token = SecretString::from(mock.create_session(user));
    connector(mock).await.resume(token).await.unwrap()
}

/// Two friends with a direct message channel.
struct Pair {
    mock: MockServer,
    alice: Client,
    bob: Client,
    alice_user: TestUser,
    bob_user: TestUser,
    dm: Id,
}

async fn pair() -> Pair {
    let mock = mock().await;
    let (alice_user, bob_user) = (mock.create_user("alice"), mock.create_user("bob"));
    mock.befriend(&alice_user, &bob_user);
    let (alice, bob) = (
        client(&mock, &alice_user).await,
        client(&mock, &bob_user).await,
    );
    let dm = alice
        .open_dm(&id(&bob_user.id), &click())
        .await
        .unwrap()
        .id()
        .clone();
    Pair {
        mock,
        alice,
        bob,
        alice_user,
        bob_user,
        dm,
    }
}

/// A client that applies the events to its state, as the application does.
struct Live {
    gateway: Gateway,
    state: StoatState,
}

impl Live {
    async fn connect(client: &Client) -> Self {
        let gateway = client.connect_events(fast_gateway()).unwrap();
        let mut live = Self {
            gateway,
            state: StoatState::new(client.user_id().clone()),
        };
        live.until(|event, _| matches!(event, GatewayEvent::Ready(_)))
            .await;
        live
    }

    /// Applies events until one of them matches.
    async fn until(
        &mut self,
        mut wanted: impl FnMut(&GatewayEvent, &StoatState) -> bool,
    ) -> GatewayEvent {
        let wait = async {
            loop {
                let event = self.gateway.next().await.expect("the connection stopped");
                match &event {
                    GatewayEvent::Ready(ready) => self.state.ready((**ready).clone()),
                    GatewayEvent::Event(event) => self.state.apply(event),
                    GatewayEvent::Disconnected { .. } | GatewayEvent::Stopped(_) => {}
                }
                if wanted(&event, &self.state) {
                    return event;
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(5), wait)
            .await
            .expect("the event did not arrive")
    }

    /// Applies events until the state matches.
    async fn state_until(&mut self, wanted: impl Fn(&StoatState) -> bool) {
        if !wanted(&self.state) {
            self.until(|_, state| wanted(state)).await;
        }
    }
}

fn recipients(state: &StoatState, channel: &Id) -> usize {
    state
        .channel(channel)
        .map_or(0, |channel: &Channel| channel.recipients().len())
}
