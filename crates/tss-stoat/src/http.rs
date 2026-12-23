use std::sync::Arc;
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use reqwest::header::{HeaderMap, HeaderValue};
use reqwest::{RequestBuilder, Response, StatusCode};
use secrecy::{ExposeSecret, SecretString};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::watch;

use crate::action::HumanAction;
use crate::error::{ApiErrorKind, Error, Result};
use crate::instance::{ApiUrl, Instance};
use crate::net::Resolver;
use crate::proxy::Proxy;
use crate::ratelimit::RateLimiter;
use crate::routes::{Method, Route};
use crate::tls;

/// Settings of the network layer.
#[derive(Debug, Clone)]
pub struct ClientConfig {
    /// Sent with each request. It names the software and its version, nothing else.
    pub user_agent: String,
    pub connect_timeout: Duration,
    /// Limit for one call, retries not included.
    pub request_timeout: Duration,
    /// Limit for one file transfer.
    pub transfer_timeout: Duration,
    /// Longest wait for a rate limit before the call returns `Error::RateLimited`.
    pub max_rate_limit_wait: Duration,
    /// Largest JSON answer.
    pub max_response_bytes: u64,
    /// Route of all the traffic. `None` connects directly.
    pub proxy: Option<Proxy>,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            user_agent: concat!("tss-stoat/", env!("CARGO_PKG_VERSION")).into(),
            connect_timeout: Duration::from_secs(10),
            request_timeout: Duration::from_secs(30),
            transfer_timeout: Duration::from_secs(600),
            max_rate_limit_wait: Duration::from_secs(20),
            max_response_bytes: 32 * 1024 * 1024,
            proxy: None,
        }
    }
}

/// A moderation action, with the optional reason that the audit log of the server keeps.
#[derive(Debug, Clone, Copy)]
pub struct ServerAction<'a> {
    pub action: &'a HumanAction,
    pub reason: Option<&'a str>,
}

impl<'a> From<&'a HumanAction> for ServerAction<'a> {
    fn from(action: &'a HumanAction) -> Self {
        Self {
            action,
            reason: None,
        }
    }
}

const ERROR_BODY_LIMIT: u64 = 64 * 1024;
/// New tries after a refused or broken call, when a new try is safe.
const MAX_RETRIES: u32 = 3;

/// One call: route, path values and the optional parts.
pub(crate) struct Call<'a> {
    route: Route,
    params: &'a [&'a str],
    query: Vec<(&'static str, String)>,
    body: Option<Bytes>,
    mfa_ticket: Option<&'a SecretString>,
    reason: Option<&'a str>,
}

impl<'a> Call<'a> {
    /// A call that only reads.
    pub(crate) fn read(route: Route, params: &'a [&'a str]) -> Result<Self> {
        if route.is_write() {
            return Err(Error::InvalidRequest(
                "this call needs an action of the user",
            ));
        }
        Ok(Self::new(route, params))
    }

    /// A call that changes something on Stoat (invariant I9).
    pub(crate) fn write(route: Route, params: &'a [&'a str], _action: &HumanAction) -> Self {
        Self::new(route, params)
    }

    fn new(route: Route, params: &'a [&'a str]) -> Self {
        Self {
            route,
            params,
            query: Vec::new(),
            body: None,
            mfa_ticket: None,
            reason: None,
        }
    }

    pub(crate) fn query(mut self, name: &'static str, value: Option<impl ToString>) -> Self {
        if let Some(value) = value {
            self.query.push((name, value.to_string()));
        }
        self
    }

    pub(crate) fn json(mut self, body: &impl Serialize) -> Result<Self> {
        self.body = Some(
            serde_json::to_vec(body)
                .map_err(|_| Error::InvalidRequest("body"))?
                .into(),
        );
        Ok(self)
    }

    pub(crate) fn ticket(mut self, ticket: Option<&'a SecretString>) -> Self {
        self.mfa_ticket = ticket;
        self
    }

    pub(crate) fn reason(mut self, reason: Option<&'a str>) -> Self {
        self.reason = reason;
        self
    }
}

/// Rules of one exchange.
#[derive(Clone, Copy)]
pub(crate) struct Policy<'a> {
    pub(crate) bucket: &'a str,
    pub(crate) is_write: bool,
    pub(crate) max_bytes: u64,
    /// `true` returns a redirect to the caller. Otherwise a redirect is an error.
    pub(crate) redirects: bool,
}

pub(crate) struct Answer {
    pub(crate) content_type: Option<String>,
    /// Address of a redirect.
    pub(crate) location: Option<Vec<u8>>,
    pub(crate) body: Bytes,
}

#[derive(Clone)]
pub(crate) struct Http {
    client: reqwest::Client,
    limiter: Arc<RateLimiter>,
    pub(crate) config: Arc<ClientConfig>,
    /// One try only, without any wait.
    pub(crate) impatient: bool,
    /// Becomes `true` once, for all the copies.
    closed: Arc<watch::Sender<bool>>,
}

/// A proxy adds time to each connection: Tor builds a circuit through three relays.
pub(crate) const PROXY_PATIENCE: u32 = 3;

impl Http {
    pub(crate) fn new(mut config: ClientConfig, resolver: Resolver) -> Result<Self> {
        if config.proxy.is_some() {
            config.connect_timeout *= PROXY_PATIENCE;
            config.request_timeout *= PROXY_PATIENCE;
        }
        Ok(Self {
            client: client(&config, resolver)?,
            limiter: Arc::default(),
            config: Arc::new(config),
            impatient: false,
            closed: Arc::new(watch::Sender::new(false)),
        })
    }

    pub(crate) async fn discover(&self, api: ApiUrl) -> Result<Instance> {
        let body = self
            .execute(&api, None, Call::read(Route::Root, &[])?)
            .await?;
        Instance::from_json(api, &body)
    }

    pub(crate) async fn json<T: DeserializeOwned>(
        &self,
        api: &ApiUrl,
        token: Option<&SecretString>,
        call: Call<'_>,
    ) -> Result<T> {
        let body = self.execute(api, token, call).await?;
        serde_json::from_slice(&body).map_err(|_| Error::InvalidResponse("unexpected JSON"))
    }

    pub(crate) async fn execute(
        &self,
        api: &ApiUrl,
        token: Option<&SecretString>,
        call: Call<'_>,
    ) -> Result<Bytes> {
        let url = format!(
            "{}{}",
            api.as_str().trim_end_matches('/'),
            call.route.path(call.params)?
        );
        let bucket = call.route.bucket(call.params);
        let mut headers = HeaderMap::new();
        if let Some(token) = token {
            headers.insert("x-session-token", secret_header(token)?);
        }
        if let Some(ticket) = call.mfa_ticket {
            headers.insert("x-mfa-ticket", secret_header(ticket)?);
        }
        if let Some(reason) = call.reason {
            headers.insert("x-audit-log-reason", reason_header(reason)?);
        }
        if call.body.is_some() {
            headers.insert("content-type", HeaderValue::from_static("application/json"));
        }
        let method = match call.route.method() {
            Method::Get => reqwest::Method::GET,
            Method::Post => reqwest::Method::POST,
            Method::Put => reqwest::Method::PUT,
            Method::Patch => reqwest::Method::PATCH,
            Method::Delete => reqwest::Method::DELETE,
        };
        let request = || {
            let mut request = self
                .client
                .request(method.clone(), &url)
                .headers(headers.clone())
                .timeout(self.config.request_timeout);
            if !call.query.is_empty() {
                request = request.query(&call.query);
            }
            match &call.body {
                Some(body) => request.body(body.clone()),
                None => request,
            }
        };
        let policy = Policy {
            bucket: &bucket,
            // A ticket serves once: a new try would say that the proof is wrong.
            is_write: call.route.is_write() || call.mfa_ticket.is_some(),
            max_bytes: self.config.max_response_bytes,
            redirects: false,
        };
        self.send(policy, request).await.map(|answer| answer.body)
    }

    pub(crate) fn close(&self) {
        self.closed.send_replace(true);
    }

    /// Sends a request, waits for rate limits, and tries again when it is safe. Stops at once
    /// when the client is closed.
    pub(crate) async fn send(
        &self,
        policy: Policy<'_>,
        request: impl Fn() -> RequestBuilder,
    ) -> Result<Answer> {
        let mut closed = self.closed.subscribe();
        let closed = async move {
            let _ = closed.wait_for(|closed| *closed).await;
        };
        tokio::select! {
            biased;
            // The server may have the request: the caller must look for its effect.
            () = closed => Err(Error::ConnectionLost),
            answer = self.send_until_done(policy, request) => answer,
        }
    }

    async fn send_until_done(
        &self,
        policy: Policy<'_>,
        request: impl Fn() -> RequestBuilder,
    ) -> Result<Answer> {
        let mut waited = Duration::ZERO;
        let mut retries = 0;
        loop {
            while let Err(wait) = self.limiter.try_acquire(policy.bucket) {
                self.wait_for_limit(&mut waited, wait).await?;
            }
            let error = match self.attempt(policy, &request).await {
                Ok(answer) => return Ok(answer),
                Err(error) => error,
            };
            if retries == MAX_RETRIES || self.impatient {
                return Err(error);
            }
            retries += 1;
            match &error {
                // The server refuses the call before it runs it, so a new try is safe.
                Error::RateLimited { retry_after } => {
                    self.wait_for_limit(&mut waited, *retry_after).await?
                }
                Error::Connect | Error::Proxy => tokio::time::sleep(backoff(retries)).await,
                Error::ConnectionLost
                | Error::Api {
                    status: 502..=504, ..
                } if !policy.is_write => {
                    tokio::time::sleep(backoff(retries)).await;
                }
                _ => return Err(error),
            }
        }
    }

    async fn wait_for_limit(&self, waited: &mut Duration, wait: Duration) -> Result<()> {
        if self.impatient || waited.saturating_add(wait) > self.config.max_rate_limit_wait {
            return Err(Error::RateLimited { retry_after: wait });
        }
        *waited += wait;
        tokio::time::sleep(wait).await;
        Ok(())
    }

    async fn attempt(
        &self,
        policy: Policy<'_>,
        request: &impl Fn() -> RequestBuilder,
    ) -> Result<Answer> {
        let response = request().send().await.map_err(|error| {
            match (transport_error(&error), &self.config.proxy) {
                (Error::Connect, Some(_)) => Error::Proxy,
                (error, _) => error,
            }
        })?;
        self.record_limit(policy.bucket, response.headers());
        let status = response.status();
        if status.is_success() {
            let content_type = response
                .headers()
                .get("content-type")
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned);
            let body = read_body(response, policy.max_bytes).await?;
            return Ok(Answer {
                content_type,
                location: None,
                body,
            });
        }
        if status.is_redirection() {
            let location = response
                .headers()
                .get("location")
                .map(|value| value.as_bytes().to_vec());
            return match location {
                Some(_) if policy.redirects => Ok(Answer {
                    content_type: None,
                    location,
                    body: Bytes::new(),
                }),
                _ => Err(Error::InvalidResponse("unexpected redirect")),
            };
        }
        let body = read_body(response, ERROR_BODY_LIMIT)
            .await
            .unwrap_or_default();
        let body: Value = serde_json::from_slice(&body).unwrap_or_default();
        if status == StatusCode::TOO_MANY_REQUESTS && body.get("type").is_none() {
            let millis = body
                .get("retry_after")
                .and_then(Value::as_u64)
                .unwrap_or(1_000);
            // One millisecond more: the server compares with "greater than".
            return Err(Error::RateLimited {
                retry_after: Duration::from_millis(millis.saturating_add(1)),
            });
        }
        Err(Error::Api {
            status: status.as_u16(),
            kind: ApiErrorKind::from_json(&body),
        })
    }

    fn record_limit(&self, bucket: &str, headers: &HeaderMap) {
        let number = |name: &str| headers.get(name)?.to_str().ok()?.parse::<u64>().ok();
        if let (Some(remaining), Some(reset)) = (
            number("x-ratelimit-remaining"),
            number("x-ratelimit-reset-after"),
        ) {
            self.limiter.update(
                bucket,
                remaining.try_into().unwrap_or(u32::MAX),
                Duration::from_millis(reset),
            );
        }
    }

    pub(crate) fn client(&self) -> &reqwest::Client {
        &self.client
    }
}

/// Refuses every name. Behind a proxy, reqwest has no reason to ask: if it ever does, the call
/// fails instead of a leak.
struct NoLookup;

impl reqwest::dns::Resolve for NoLookup {
    fn resolve(&self, _: reqwest::dns::Name) -> reqwest::dns::Resolving {
        Box::pin(async { Err("no name is resolved outside of the proxy".into()) })
    }
}

/// Base of every HTTP client of the program: no proxy from the environment, no redirect, no
/// cookie. With a proxy, no connection and no DNS question goes around it.
pub fn client_builder(proxy: Option<&Proxy>) -> Result<reqwest::ClientBuilder> {
    let builder = reqwest::Client::builder()
        .tls_backend_preconfigured(tls::client_config(&[b"h2", b"http/1.1"], proxy.is_some())?)
        .https_only(!cfg!(feature = "insecure-loopback"))
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .referer(false);
    Ok(match proxy {
        Some(proxy) => builder
            .proxy(proxy.for_http()?)
            .dns_resolver(Arc::new(NoLookup)),
        None => builder,
    })
}

fn client(config: &ClientConfig, resolver: Resolver) -> Result<reqwest::Client> {
    let mut builder = client_builder(config.proxy.as_ref())?;
    if config.proxy.is_none() {
        builder = builder.dns_resolver(Arc::new(resolver));
    }
    builder
        .user_agent(&config.user_agent)
        .connect_timeout(config.connect_timeout)
        .build()
        .map_err(|_| Error::Tls)
}

/// Exponential wait with a random part, so that clients do not come back together.
fn backoff(attempt: u32) -> Duration {
    let ceiling = 250u64 << attempt.min(6);
    Duration::from_millis(ceiling / 2 + random_below(ceiling / 2 + 1))
}

/// Random number for timing only. A failure of the generator gives 0.
pub(crate) fn random_below(bound: u64) -> u64 {
    getrandom::u64().unwrap_or(0) % bound.max(1)
}

fn transport_error(error: &reqwest::Error) -> Error {
    if error.is_connect() {
        Error::Connect
    } else if error.is_timeout() {
        Error::Timeout
    } else if error.is_builder() {
        Error::InvalidRequest("request")
    } else {
        Error::ConnectionLost
    }
}

/// Reads an answer and stops at the limit, whatever the server announces.
async fn read_body(mut response: Response, limit: u64) -> Result<Bytes> {
    if response
        .content_length()
        .is_some_and(|length| length > limit)
    {
        return Err(Error::ResponseTooLarge { limit });
    }
    let mut body = BytesMut::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| transport_error(&e))? {
        if (body.len() + chunk.len()) as u64 > limit {
            return Err(Error::ResponseTooLarge { limit });
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body.freeze())
}

pub(crate) fn secret_header(secret: &SecretString) -> Result<HeaderValue> {
    let mut value = HeaderValue::from_str(secret.expose_secret())
        .map_err(|_| Error::InvalidRequest("malformed token"))?;
    value.set_sensitive(true);
    Ok(value)
}

fn reason_header(reason: &str) -> Result<HeaderValue> {
    if reason.len() > 512 {
        return Err(Error::InvalidRequest("reason longer than 512 bytes"));
    }
    HeaderValue::from_bytes(reason.as_bytes()).map_err(|_| Error::InvalidRequest("reason"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn i9_a_write_route_needs_a_human_action() {
        for route in Route::ALL {
            assert_eq!(
                Call::read(*route, &[]).is_err(),
                route.is_write(),
                "{route:?}"
            );
        }
        assert!(
            Route::OpenDm.is_write() && Route::AckMessage.is_write() && Route::Login.is_write()
        );
    }

    #[test]
    fn i7_a_secret_header_is_hidden() {
        let value = secret_header(&SecretString::from("token")).unwrap();
        assert_eq!(format!("{value:?}"), "Sensitive");
    }
}
