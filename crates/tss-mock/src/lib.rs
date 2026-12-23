//! Simulated Stoat server, for tests only.
//!
//! It serves the API, the events, the files and the media proxy on one loopback port. It checks
//! each call and each answer against the frozen OpenAPI specification: a test must end with
//! [`MockServer::assert_no_violation`]. It can also attack its clients, see [`Hostility`].
//!
//! It is not a server for real people: passwords are kept in memory as they are.
#![forbid(unsafe_code)]

mod handlers;
mod id;
mod server;
mod socks;
mod spec;
mod totp;
mod world;
mod ws;

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

pub use socks::{SocksProxy, Trap, Visit};
pub use totp::code as totp_code;
pub use world::{Fault, Hostility, Record};

use server::{Shared, lock};
use world::{Outgoing, World};

/// A running server. It stops when this value is dropped.
pub struct MockServer {
    address: SocketAddr,
    /// Address that the clients know.
    base: String,
    world: Shared,
    task: JoinHandle<()>,
}

/// Settings of a simulated server.
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Port on `127.0.0.1`. 0 takes a free one.
    pub port: u16,
    /// Applies the limits of the real server. They slow a test down.
    pub rate_limits: bool,
    /// Port that the server announces instead of its own. The tests of the proxy put a trap
    /// there, so a client that goes around the proxy is seen.
    pub announced_port: Option<u16>,
}

/// An account created for a test.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestUser {
    pub id: String,
    pub email: String,
    pub password: String,
}

fn enable_totp(world: &mut World, user: &str) -> String {
    let secret = totp::secret(id::random());
    if let Some(account) = world.accounts.get_mut(user) {
        account.totp = Some((secret.clone(), true));
        account.recovery = vec!["recovery-one".into(), "recovery-two".into()];
    }
    secret
}

/// Sends an event as it is, without the changes of `Hostility`.
fn inject(world: &mut World, users: &[String], event: &Value) {
    for connection in world
        .connections
        .iter()
        .filter(|connection| users.contains(&connection.user))
    {
        let _ = connection.sender.send(Outgoing::Text(event.to_string()));
    }
}

impl MockServer {
    pub async fn start(options: Options) -> std::io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, options.port)).await?;
        let address = listener.local_addr()?;
        let base = match options.announced_port {
            Some(port) => format!("http://localhost:{port}"),
            None => format!("http://{address}"),
        };
        let world = Arc::new(Mutex::new(World::new(base.clone(), options.rate_limits)));
        let router = server::router(world.clone());
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        Ok(Self {
            address,
            base,
            world,
            task,
        })
    }

    /// Waits until the server stops.
    pub async fn wait(mut self) {
        let _ = (&mut self.task).await;
    }

    /// Address of the API, as the server announces it.
    pub fn url(&self) -> String {
        self.base.clone()
    }

    /// Where the server really listens.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Creates an account. Its password is long enough and unique.
    pub fn create_user(&self, username: &str) -> TestUser {
        let (email, password) = (
            format!("{username}@example.org"),
            format!("password of {username}"),
        );
        let id = lock(&self.world).create_user(username, &email, &password);
        TestUser {
            id,
            email,
            password,
        }
    }

    /// Activates the second factor, and returns the secret of the authenticator.
    pub fn enable_totp(&self, user: &TestUser) -> String {
        enable_totp(&mut lock(&self.world), &user.id)
    }

    /// Opens a session without the sign-in. Returns the token.
    pub fn create_session(&self, user: &TestUser) -> String {
        lock(&self.world).session(&user.id, "test").1
    }

    /// The account has not finished the sign-up.
    pub fn remove_name(&self, user: &TestUser) {
        if let Some(account) = lock(&self.world).accounts.get_mut(&user.id) {
            account.named = false;
        }
    }

    /// The instance has new terms, and the user did not accept them.
    pub fn change_policy(&self, user: &TestUser) {
        if let Some(account) = lock(&self.world).accounts.get_mut(&user.id) {
            account.policy_accepted = false;
        }
    }

    pub fn befriend(&self, a: &TestUser, b: &TestUser) {
        lock(&self.world).relate(&a.id, &b.id, ("Friend", "Friend"));
    }

    pub fn set_hostility(&self, hostility: Hostility) {
        lock(&self.world).hostility = hostility;
    }

    /// Prepares a failure for the next call of an operation, such as `GET /users/@me`, or
    /// `UPLOAD` or `DOWNLOAD`. Several failures run in order.
    pub fn fail_next(&self, operation: &str, fault: Fault) {
        lock(&self.world).faults.push((operation.into(), fault));
    }

    /// Sends an arbitrary event to an account.
    pub fn send_event(&self, user: &TestUser, event: &Value) {
        inject(
            &mut lock(&self.world),
            std::slice::from_ref(&user.id),
            event,
        );
    }

    /// Writes a message into a channel as another person, without their action.
    pub fn post(&self, channel: &str, author: &str, content: &str) -> String {
        let mut world = lock(&self.world);
        let id = world.ids.next();
        world.store_message(
            channel,
            json!({ "_id": id, "channel": channel, "author": author, "content": content }),
        );
        id
    }

    /// Replaces an object of the history, as an administrator of the server could.
    pub fn tamper_message(&self, channel: &str, message: &str, change: impl FnOnce(&mut Value)) {
        if let Some(message) = lock(&self.world)
            .messages
            .get_mut(channel)
            .and_then(|messages| messages.get_mut(message))
        {
            change(message);
        }
    }

    /// Cuts every event connection without a goodbye.
    pub fn cut_connections(&self) {
        lock(&self.world).disconnect(None, None);
    }

    pub fn connection_count(&self) -> usize {
        lock(&self.world).connections.len()
    }

    /// Everything that the clients sent.
    pub fn records(&self) -> Vec<Record> {
        lock(&self.world).records.clone()
    }

    /// `true` when a client sent this text or these bytes, in an address or in a body.
    pub fn has_received(&self, needle: &[u8]) -> bool {
        let contains = |hay: &[u8]| {
            !needle.is_empty() && hay.windows(needle.len()).any(|window| window == needle)
        };
        lock(&self.world)
            .records
            .iter()
            .any(|record| contains(&record.body) || contains(record.path.as_bytes()))
    }

    /// Differences between the traffic and the specification.
    pub fn violations(&self) -> Vec<String> {
        lock(&self.world).violations.clone()
    }

    /// Ends the test when the traffic does not follow the specification.
    #[track_caller]
    pub fn assert_no_violation(&self) {
        let violations = self.violations();
        assert!(
            violations.is_empty(),
            "traffic outside the specification: {violations:#?}"
        );
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.task.abort();
        lock(&self.world).disconnect(None, None);
    }
}
