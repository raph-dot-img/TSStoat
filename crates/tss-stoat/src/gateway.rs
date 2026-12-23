//! Event connection: sign-in, keep-alive and reconnection.

use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use secrecy::{ExposeSecret, SecretString};
use serde::Serialize;
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, timeout};
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream, client_async_tls_with_config};
use url::Url;

use crate::action::HumanAction;
use crate::error::{ApiErrorKind, Error, Result};
use crate::events::{Frame, Ready, ServerEvent, parse};
use crate::http::{PROXY_PATIENCE, random_below};
use crate::ids::Id;
use crate::net::Resolver;
use crate::proxy::Proxy;
use crate::tls;

/// Largest frame. The `Ready` event of a large account takes several megabytes.
const MAX_FRAME: usize = 64 * 1024 * 1024;

/// Every list of the `Ready` event that this client reads. Once one is named, the others are off.
const QUERY: &str = "version=1&format=json&ready=users&ready=servers&ready=channels&ready=members\
    &ready=emojis&ready=channel_unreads&ready=policy_changes";

#[derive(Debug, Clone)]
pub struct GatewayConfig {
    /// Limit for the connection, the sign-in and the first state together.
    pub connect_timeout: Duration,
    pub ping_interval: Duration,
    /// Longest silence after a ping.
    pub pong_timeout: Duration,
    pub min_backoff: Duration,
    pub max_backoff: Duration,
    /// Events that wait for the application. When the queue is full, the client stops reading.
    pub queue: usize,
}

impl Default for GatewayConfig {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(30),
            ping_interval: Duration::from_secs(20),
            pong_timeout: Duration::from_secs(10),
            min_backoff: Duration::from_secs(1),
            max_backoff: Duration::from_secs(60),
            queue: 256,
        }
    }
}

/// Why the connection will not come back by itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopReason {
    /// The session is over: the user must sign in again.
    SessionEnded,
    /// The account has no user name yet. The official client must finish the sign-up.
    OnboardingNotFinished,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GatewayEvent {
    /// The connection is open. This state replaces the previous one. Messages published while
    /// the client was away are not here: read them with `Client::catch_up`.
    Ready(Box<Ready>),
    Event(ServerEvent),
    /// The connection broke. The client tries again after the delay.
    Disconnected {
        retry_in: Duration,
    },
    /// The client gives up. No event follows.
    Stopped(StopReason),
}

#[derive(Debug, Serialize)]
#[serde(tag = "type")]
enum ClientFrame<'a> {
    Authenticate { token: &'a str },
    Ping { data: u32 },
    BeginTyping { channel: &'a Id },
    EndTyping { channel: &'a Id },
    Subscribe { server_id: &'a Id },
}

#[derive(Debug)]
enum Command {
    BeginTyping(Id),
    EndTyping(Id),
    Subscribe(Id),
}

/// A connection that keeps itself open. It closes when this value is dropped.
#[derive(Debug)]
pub struct Gateway {
    events: mpsc::Receiver<GatewayEvent>,
    commands: GatewayCommands,
    task: JoinHandle<()>,
}

/// Sends commands on the connection. While the connection is down, a command is dropped.
#[derive(Debug, Clone)]
pub struct GatewayCommands(mpsc::Sender<Command>);

impl GatewayCommands {
    /// Shows that the user is typing. The server hides it after a few seconds.
    pub fn begin_typing(&self, channel: &Id, _action: &HumanAction) {
        self.send(Command::BeginTyping(channel.clone()));
    }

    pub fn end_typing(&self, channel: &Id, _action: &HumanAction) {
        self.send(Command::EndTyping(channel.clone()));
    }

    /// Asks for the presence changes of a server. The server forgets it after 15 minutes, and
    /// it accepts 5 servers at most. This changes nothing that another person can see.
    pub fn subscribe(&self, server: &Id) {
        self.send(Command::Subscribe(server.clone()));
    }

    fn send(&self, command: Command) {
        // These commands have no value later, so a full queue loses them.
        let _ = self.0.try_send(command);
    }
}

impl Gateway {
    pub(crate) fn connect(
        mut url: Url,
        resolver: Resolver,
        proxy: Option<Proxy>,
        token: Arc<SecretString>,
        mut config: GatewayConfig,
    ) -> Result<Self> {
        url.set_query(Some(QUERY));
        if proxy.is_some() {
            config.connect_timeout *= PROXY_PATIENCE;
            config.pong_timeout *= PROXY_PATIENCE;
        }
        let connector = match url.scheme() {
            "wss" => Connector::Rustls(Arc::new(tls::client_config(&[], proxy.is_some())?)),
            _ => Connector::Plain,
        };
        let (events_sender, events) = mpsc::channel(config.queue.max(1));
        let (commands_sender, commands) = mpsc::channel(16);
        let task = Task {
            url,
            resolver,
            proxy,
            token,
            config,
            connector,
            events: events_sender,
            commands,
        };
        Ok(Self {
            events,
            commands: GatewayCommands(commands_sender),
            task: tokio::spawn(task.run()),
        })
    }

    /// Next event. `None` after `Stopped`.
    pub async fn next(&mut self) -> Option<GatewayEvent> {
        self.events.recv().await
    }

    pub fn commands(&self) -> GatewayCommands {
        self.commands.clone()
    }
}

impl Drop for Gateway {
    fn drop(&mut self) {
        self.task.abort();
    }
}

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// End of one connection.
enum End {
    Retry,
    Stop(StopReason),
    /// The application no longer listens.
    Closed,
}

impl From<Error> for End {
    fn from(error: Error) -> Self {
        tracing::debug!(%error, "event connection");
        Self::Retry
    }
}

struct Task {
    url: Url,
    resolver: Resolver,
    proxy: Option<Proxy>,
    token: Arc<SecretString>,
    config: GatewayConfig,
    connector: Connector,
    events: mpsc::Sender<GatewayEvent>,
    commands: mpsc::Receiver<Command>,
}

impl Task {
    async fn run(mut self) {
        let mut failures = 0u32;
        loop {
            let started = Instant::now();
            let Err(end) = self.session().await;
            match end {
                End::Closed => return,
                End::Stop(reason) => {
                    let _ = self.events.send(GatewayEvent::Stopped(reason)).await;
                    return;
                }
                End::Retry => {}
            }
            // A connection that broke at once counts as a failure, so a server that accepts and
            // cuts does not cause a fast loop.
            failures = if started.elapsed() > self.config.max_backoff {
                0
            } else {
                failures.saturating_add(1)
            };
            let retry_in = self.backoff(failures);
            if self
                .events
                .send(GatewayEvent::Disconnected { retry_in })
                .await
                .is_err()
            {
                return;
            }
            sleep(retry_in).await;
        }
    }

    fn backoff(&self, failures: u32) -> Duration {
        let ceiling = self
            .config
            .min_backoff
            .saturating_mul(1 << failures.min(16))
            .min(self.config.max_backoff);
        let spread = ceiling.saturating_sub(self.config.min_backoff);
        let random = random_below(
            u64::try_from(spread.as_millis())
                .unwrap_or(u64::MAX)
                .saturating_add(1),
        );
        self.config.min_backoff + Duration::from_millis(random)
    }

    async fn session(&mut self) -> Result<std::convert::Infallible, End> {
        let (mut socket, ready) = timeout(self.config.connect_timeout, self.open())
            .await
            .map_err(|_| End::Retry)??;
        // Commands from the time without a connection are out of date.
        while self.commands.try_recv().is_ok() {}
        self.emit(GatewayEvent::Ready(ready.0)).await?;
        for frame in ready.1 {
            self.handle(frame).await?;
        }

        let mut next_ping = Instant::now() + self.config.ping_interval;
        let mut deadline = None;
        loop {
            // The socket comes first: an answer that waits in the buffer cancels the deadline.
            tokio::select! {
                biased;
                message = socket.next() => {
                    deadline = None;
                    for frame in read(message)? {
                        self.handle(frame).await?;
                    }
                }
                () = tokio::time::sleep_until(deadline.unwrap_or(next_ping)) => {
                    if deadline.is_some() {
                        tracing::debug!("no answer to the ping");
                        return Err(End::Retry);
                    }
                    self.write(&mut socket, &ClientFrame::Ping { data: 0 }).await?;
                    let now = Instant::now();
                    next_ping = now + self.config.ping_interval;
                    deadline = Some(now + self.config.pong_timeout);
                }
                Some(command) = self.commands.recv() => {
                    let frame = match &command {
                        Command::BeginTyping(channel) => ClientFrame::BeginTyping { channel },
                        Command::EndTyping(channel) => ClientFrame::EndTyping { channel },
                        Command::Subscribe(server_id) => ClientFrame::Subscribe { server_id },
                    };
                    self.write(&mut socket, &frame).await?;
                }
            }
        }
    }

    async fn connect_directly(&self) -> Result<TcpStream> {
        let host = self
            .url
            .host_str()
            .ok_or(Error::Connect)?
            .trim_start_matches('[')
            .trim_end_matches(']');
        let port = self.url.port_or_known_default().ok_or(Error::Connect)?;
        let addresses = self
            .resolver
            .resolve(host, port)
            .await
            .map_err(|_| Error::Connect)?;
        TcpStream::connect(&*addresses)
            .await
            .map_err(|_| Error::Connect)
    }

    /// Connects, signs in and waits for the first state.
    async fn open(&self) -> Result<(Socket, (Box<Ready>, Vec<Frame>)), End> {
        let stream = match &self.proxy {
            Some(proxy) => proxy.connect(&self.url).await?,
            None => self.connect_directly().await?,
        };
        let _ = stream.set_nodelay(true);
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_FRAME))
            .max_frame_size(Some(MAX_FRAME));
        let (mut socket, _) = client_async_tls_with_config(
            self.url.as_str(),
            stream,
            Some(config),
            Some(self.connector.clone()),
        )
        .await
        .map_err(|_| Error::Connect)?;
        // The token goes into a frame and never into the address: proxies log addresses.
        self.write(
            &mut socket,
            &ClientFrame::Authenticate {
                token: self.token.expose_secret(),
            },
        )
        .await?;
        loop {
            let mut frames = read(socket.next().await)?.into_iter();
            while let Some(frame) = frames.next() {
                match frame {
                    Frame::Ready(ready) => return Ok((socket, (ready, frames.collect()))),
                    Frame::Error(error) => return Err(stop(&error)),
                    Frame::Logout => return Err(End::Stop(StopReason::SessionEnded)),
                    Frame::Authenticated | Frame::Pong | Frame::Event(_) => {}
                }
            }
        }
    }

    async fn write(&self, socket: &mut Socket, frame: &ClientFrame<'_>) -> Result<(), End> {
        let text = serde_json::to_string(frame).map_err(|_| End::Retry)?;
        match timeout(self.config.pong_timeout, socket.send(WsMessage::text(text))).await {
            Ok(Ok(())) => Ok(()),
            _ => Err(End::Retry),
        }
    }

    async fn emit(&self, event: GatewayEvent) -> Result<(), End> {
        self.events.send(event).await.map_err(|_| End::Closed)
    }

    async fn handle(&self, frame: Frame) -> Result<(), End> {
        match frame {
            Frame::Event(event) => self.emit(GatewayEvent::Event(event)).await,
            Frame::Ready(ready) => self.emit(GatewayEvent::Ready(ready)).await,
            Frame::Error(error) => Err(stop(&error)),
            Frame::Logout => Err(End::Stop(StopReason::SessionEnded)),
            Frame::Authenticated | Frame::Pong => Ok(()),
        }
    }
}

fn stop(error: &ApiErrorKind) -> End {
    match error {
        ApiErrorKind::InvalidSession | ApiErrorKind::NotAuthenticated => {
            End::Stop(StopReason::SessionEnded)
        }
        ApiErrorKind::OnboardingNotFinished => End::Stop(StopReason::OnboardingNotFinished),
        _ => End::Retry,
    }
}

fn read(
    message: Option<Result<WsMessage, tokio_tungstenite::tungstenite::Error>>,
) -> Result<Vec<Frame>, End> {
    match message {
        Some(Ok(WsMessage::Text(text))) => Ok(parse(&text)),
        Some(Ok(WsMessage::Close(_)) | Err(_)) | None => Err(End::Retry),
        Some(Ok(_)) => Ok(Vec::new()),
    }
}
