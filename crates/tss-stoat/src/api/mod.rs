//! Calls of the REST API, grouped by subject.

pub(crate) mod account;
pub(crate) mod auth;
pub(crate) mod channels;
pub(crate) mod messages;
pub(crate) mod servers;
pub(crate) mod users;

use std::fmt;
use std::sync::Arc;

use bytes::Bytes;
use secrecy::SecretString;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::error::{Error, Result};
use crate::gateway::{Gateway, GatewayConfig};
use crate::http::{Call, ClientConfig, Http};
use crate::ids::Id;
use crate::instance::{ApiUrl, Instance};
use crate::media::MediaClient;
use crate::net::Resolver;

pub use account::{NewPassword, TotpSecret};
pub use channels::{ChannelEdit, DefaultPermissions, NewGroup, NewInvite};
pub use servers::{
    AuditLogQuery, ChannelKind, CreatedServer, DeleteMessages, MemberEdit, NewChannel, RoleEdit,
    ServerEdit, ServerWithChannels, WebhookEdit,
};
pub use users::{ProfileEdit, ProfileText};

/// An instance before sign-in.
#[derive(Clone)]
pub struct Connector {
    pub(crate) http: Http,
    pub(crate) instance: Arc<Instance>,
}

impl Connector {
    /// Reads the configuration of an instance.
    pub async fn discover(api: ApiUrl, config: ClientConfig) -> Result<Self> {
        let resolver = Resolver::new(&api, config.proxy.is_some());
        resolver.check(api.url())?;
        let http = Http::new(config, resolver.clone())?;
        let instance = http.discover(api).await?;
        for url in [
            Some(&instance.events),
            instance.files.as_ref(),
            instance.proxy.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            resolver.check(url)?;
        }
        Ok(Self {
            http,
            instance: Arc::new(instance),
        })
    }

    pub fn instance(&self) -> &Instance {
        &self.instance
    }

    /// Ends every call of this connector and of its clients, now and later. The program uses it
    /// before it changes the route of the traffic.
    pub fn close(&self) {
        self.http.close();
    }

    /// Uses a session token that already exists: a stored one, or one that the user pasted.
    /// The call checks the token and reads the account identifier.
    pub async fn resume(&self, token: SecretString) -> Result<Client> {
        let client = Client {
            connector: self.clone(),
            token: Arc::new(token),
            user_id: Id::system(),
        };
        let user = client.fetch_self().await?;
        Ok(Client {
            user_id: user.id,
            ..client
        })
    }
}

/// A signed-in account on an instance. A copy is cheap and shares the connections.
#[derive(Clone)]
pub struct Client {
    connector: Connector,
    token: Arc<SecretString>,
    user_id: Id,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("user_id", &self.user_id)
            .finish_non_exhaustive()
    }
}

impl Client {
    /// A client that tries each call once and never waits for a rate limit. Use it
    /// when the caller has to check something just before the call leaves.
    #[must_use]
    pub fn without_waiting(&self) -> Self {
        let mut client = self.clone();
        client.connector.http.impatient = true;
        client
    }

    pub fn instance(&self) -> &Instance {
        &self.connector.instance
    }

    /// See [`Connector::close`]. The event connection ends when its [`Gateway`] is dropped.
    pub fn close(&self) {
        self.connector.close();
    }

    /// Identifier of the signed-in account.
    pub fn user_id(&self) -> &Id {
        &self.user_id
    }

    /// Opens the event connection.
    pub fn connect_events(&self, config: GatewayConfig) -> Result<Gateway> {
        let proxy = self.http().config.proxy.clone();
        let resolver = Resolver::new(&self.instance().api, proxy.is_some());
        Gateway::connect(
            self.instance().events.clone(),
            resolver,
            proxy,
            self.token.clone(),
            config,
        )
    }

    /// Client for avatars, images and attachments. It never sends the session token.
    pub fn media(&self) -> MediaClient {
        MediaClient::new(self.connector.http.clone(), self.connector.instance.clone())
    }

    pub(crate) fn http(&self) -> &Http {
        &self.connector.http
    }

    pub(crate) fn token(&self) -> &SecretString {
        &self.token
    }

    async fn get<T: DeserializeOwned>(&self, call: Call<'_>) -> Result<T> {
        self.http()
            .json(&self.instance().api, Some(&self.token), call)
            .await
    }

    async fn run(&self, call: Call<'_>) -> Result<()> {
        self.http()
            .execute(&self.instance().api, Some(&self.token), call)
            .await
            .map(|_: Bytes| ())
    }

    /// Reads a list and skips each malformed element.
    async fn list<T: DeserializeOwned>(&self, call: Call<'_>) -> Result<Vec<T>> {
        let values: Value = self.get(call).await?;
        crate::model::lossy_vec(values).map_err(|_| Error::InvalidResponse("a list was expected"))
    }
}

/// Checks a text against the length that the server accepts, counted in characters.
fn check_length(text: &str, min: usize, max: usize, name: &'static str) -> Result<()> {
    if (min..=max).contains(&text.chars().count()) {
        Ok(())
    } else {
        Err(Error::InvalidRequest(name))
    }
}
