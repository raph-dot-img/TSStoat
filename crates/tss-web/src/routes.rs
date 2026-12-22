use crate::access::Access;
use crate::assets;
use crate::backend::{Backend, Upload};
use crate::guard::{Expected, guard};
use crate::throttle::Throttle;
use axum::body::Body;
use axum::extract::rejection::JsonRejection;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{
    DefaultBodyLimit, FromRef, FromRequest as _, FromRequestParts, Request, State,
};
use axum::http::{HeaderMap, StatusCode, Uri, header, request::Parts};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router, middleware};
use futures_util::{SinkExt as _, StreamExt as _};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Semaphore, watch};
use tss_ipc::{
    ApiError, Command, ErrorCode, MediaRef, Reply, SessionGrant, SessionRequest, StreamHello,
    StreamWelcome, close_codes, paths,
};

const COMMAND_LIMIT: usize = 256 * 1024;
const HELLO_LIMIT: usize = 1024;
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_NAME_LEN: usize = 255;
/// Holds one token. No session is needed to send it, so it stays small.
const SESSION_LIMIT: usize = 1024;
/// Event streams, with those that have not shown their token yet.
const MAX_STREAMS: usize = 64;

/// Types that a browser shows without running anything. SVG, HTML and PDF are
/// absent on purpose.
const INLINE_TYPES: [&str; 13] = [
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/webp",
    "image/avif",
    "audio/mpeg",
    "audio/ogg",
    "audio/wav",
    "audio/flac",
    "audio/mp4",
    "video/mp4",
    "video/webm",
    "video/ogg",
];

struct Shared<B> {
    backend: Arc<B>,
    access: Arc<Access>,
    unlock: Arc<Throttle>,
    streams: Arc<Semaphore>,
    stopping: watch::Receiver<bool>,
}

impl<B> Clone for Shared<B> {
    fn clone(&self) -> Self {
        Self {
            backend: Arc::clone(&self.backend),
            access: Arc::clone(&self.access),
            unlock: Arc::clone(&self.unlock),
            streams: Arc::clone(&self.streams),
            stopping: self.stopping.clone(),
        }
    }
}

impl<B> FromRef<Shared<B>> for Arc<Access> {
    fn from_ref(shared: &Shared<B>) -> Self {
        Arc::clone(&shared.access)
    }
}

pub fn router<B: Backend>(
    backend: Arc<B>,
    access: Arc<Access>,
    address: SocketAddr,
    stopping: watch::Receiver<bool>,
) -> Router {
    let shared = Shared {
        backend,
        access,
        unlock: Arc::new(Throttle::default()),
        streams: Arc::new(Semaphore::new(MAX_STREAMS)),
        stopping,
    };
    Router::new()
        .route(
            paths::SESSION,
            post(session::<B>).layer(DefaultBodyLimit::max(SESSION_LIMIT)),
        )
        .route(paths::COMMAND, post(command::<B>))
        .route(paths::MEDIA, post(media::<B>))
        .route(
            paths::UPLOAD,
            // The handler applies the limit of the instance.
            post(upload::<B>).layer(DefaultBodyLimit::disable()),
        )
        .route(paths::EVENTS, get(events::<B>))
        .fallback(get(asset))
        .layer(DefaultBodyLimit::max(COMMAND_LIMIT))
        .layer(middleware::from_fn_with_state(
            Arc::new(Expected::new(address)),
            guard,
        ))
        .with_state(shared)
}

struct Failure(ApiError);

impl From<ErrorCode> for Failure {
    fn from(code: ErrorCode) -> Self {
        Self(code.into())
    }
}

impl From<ApiError> for Failure {
    fn from(error: ApiError) -> Self {
        Self(error)
    }
}

impl From<JsonRejection> for Failure {
    /// The text of the rejection can quote the body, so it is dropped.
    fn from(rejection: JsonRejection) -> Self {
        if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
            ErrorCode::TooLarge.into()
        } else {
            ErrorCode::BadRequest.into()
        }
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let status = match self.0.code {
            ErrorCode::Unauthorized => StatusCode::UNAUTHORIZED,
            ErrorCode::BadRequest => StatusCode::BAD_REQUEST,
            ErrorCode::NotFound => StatusCode::NOT_FOUND,
            ErrorCode::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            ErrorCode::RateLimited => StatusCode::TOO_MANY_REQUESTS,
            ErrorCode::Internal => StatusCode::INTERNAL_SERVER_ERROR,
            _ => StatusCode::CONFLICT,
        };
        (status, Json(self.0)).into_response()
    }
}

/// Proof that the request has a valid session token.
struct Authorized;

impl<S> FromRequestParts<S> for Authorized
where
    Arc<Access>: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Failure> {
        let access = Arc::<Access>::from_ref(state);
        parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .is_some_and(|token| access.is_valid(token))
            .then_some(Self)
            .ok_or_else(|| ErrorCode::Unauthorized.into())
    }
}

async fn asset(uri: Uri) -> Response {
    if let Some(asset) = assets::find(uri.path()) {
        return ([(header::CONTENT_TYPE, asset.mime)], asset.bytes).into_response();
    }
    if uri.path() == "/" {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "The interface is not in this build. Run `cargo xtask ui`, then build again.\n",
        )
            .into_response();
    }
    StatusCode::NOT_FOUND.into_response()
}

async fn session<B: Backend>(
    State(shared): State<Shared<B>>,
    request: Request,
) -> Result<Json<SessionGrant>, Failure> {
    // The only body that is read before the token is known.
    let body = tokio::time::timeout(
        HELLO_TIMEOUT,
        Json::<SessionRequest>::from_request(request, &()),
    )
    .await
    .map_err(|_| ErrorCode::BadRequest)?;
    let Json(request) = body?;
    let grant = shared
        .access
        .exchange(request.bootstrap.expose())
        .map_err(|_| ErrorCode::Internal)?
        .ok_or(ErrorCode::Unauthorized)?;
    Ok(Json(grant))
}

async fn command<B: Backend>(
    State(shared): State<Shared<B>>,
    _: Authorized,
    body: Result<Json<Command>, JsonRejection>,
) -> Result<Json<Reply>, Failure> {
    let Json(command) = body?;
    if !command.allowed_while_locked() && !shared.backend.is_unlocked() {
        return Err(ErrorCode::Locked.into());
    }
    // `ChangePassphrase` also tells whether a passphrase is right.
    if matches!(
        command,
        Command::Unlock { .. } | Command::ChangePassphrase { .. }
    ) {
        return passphrase_command(&shared, command).await;
    }
    let backend = Arc::clone(&shared.backend);
    let mut reply = finish(async move { backend.dispatch(command).await }).await?;
    if let Reply::Status(status) = &mut reply {
        status.unlock_wait_ms = millis(shared.unlock.remaining());
    }
    Ok(Json(reply))
}

/// Runs work to its end, even if the page closes the connection. Stopping a
/// command between two steps could lose a message, or hide a wrong passphrase
/// from the throttle.
async fn finish<T: Send + 'static>(
    work: impl Future<Output = Result<T, ApiError>> + Send + 'static,
) -> Result<T, Failure> {
    match tokio::spawn(work).await {
        Ok(result) => result.map_err(Failure),
        Err(_) => Err(ErrorCode::Internal.into()),
    }
}

async fn passphrase_command<B: Backend>(
    shared: &Shared<B>,
    command: Command,
) -> Result<Json<Reply>, Failure> {
    let attempt = shared
        .unlock
        .begin()
        .map_err(|wait| ApiError::retry_after(ErrorCode::RateLimited, millis(wait)))?;
    let backend = Arc::clone(&shared.backend);
    let throttle = Arc::clone(&shared.unlock);
    finish(async move {
        match backend.dispatch(command).await {
            Ok(reply) => {
                attempt.succeeded();
                Ok(Json(reply))
            }
            Err(mut error) => {
                if error.code == ErrorCode::WrongPassphrase {
                    attempt.failed();
                    let wait = millis(throttle.remaining());
                    error.retry_after_ms = (wait > 0).then_some(wait);
                }
                Err(error)
            }
        }
    })
    .await
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

async fn media<B: Backend>(
    State(shared): State<Shared<B>>,
    _: Authorized,
    body: Result<Json<MediaRef>, JsonRejection>,
) -> Result<Response, Failure> {
    let Json(media) = body?;
    require_unlocked(&shared)?;
    let body = shared.backend.media(media).await?;
    // The vault can lock while the file is read.
    require_unlocked(&shared)?;
    let inline = INLINE_TYPES.iter().find(|mime| **mime == body.mime);
    Ok((
        [
            (
                header::CONTENT_TYPE,
                *inline.unwrap_or(&"application/octet-stream"),
            ),
            (header::CONTENT_DISPOSITION, "attachment"),
        ],
        body.bytes,
    )
        .into_response())
}

async fn upload<B: Backend>(
    State(shared): State<Shared<B>>,
    _: Authorized,
    request: Request,
) -> Result<Response, Failure> {
    require_unlocked(&shared)?;
    let name = file_name(request.headers()).ok_or(ErrorCode::BadRequest)?;
    let keep_metadata = request
        .headers()
        .get(paths::UPLOAD_METADATA_HEADER)
        .is_some_and(|value| value == "keep");
    let bytes = read_body(request.into_body(), shared.backend.upload_limit()).await?;
    // The vault can lock while the file arrives.
    require_unlocked(&shared)?;
    let backend = Arc::clone(&shared.backend);
    let file = Upload {
        name,
        keep_metadata,
        bytes,
    };
    let receipt = finish(async move { backend.upload(file).await }).await?;
    Ok(Json(receipt).into_response())
}

async fn read_body(body: Body, limit: usize) -> Result<bytes::Bytes, Failure> {
    axum::body::to_bytes(body, limit)
        .await
        .map_err(|_| ErrorCode::TooLarge.into())
}

fn file_name(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(paths::UPLOAD_NAME_HEADER)?.to_str().ok()?;
    let name = percent_encoding::percent_decode_str(raw)
        .decode_utf8()
        .ok()?;
    let ok = !name.is_empty()
        && name.len() <= MAX_NAME_LEN
        && !name.contains(['/', '\\'])
        && !name.contains(char::is_control);
    ok.then(|| name.into_owned())
}

fn require_unlocked<B: Backend>(shared: &Shared<B>) -> Result<(), Failure> {
    if shared.backend.is_unlocked() {
        Ok(())
    } else {
        Err(ErrorCode::Locked.into())
    }
}

async fn events<B: Backend>(
    State(shared): State<Shared<B>>,
    upgrade: WebSocketUpgrade,
) -> Response {
    let Ok(place) = Arc::clone(&shared.streams).try_acquire_owned() else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    upgrade
        .max_message_size(HELLO_LIMIT)
        .max_frame_size(HELLO_LIMIT)
        .on_upgrade(move |socket| async move {
            stream(shared, socket).await;
            drop(place);
        })
}

fn close_frame(code: u16) -> Message {
    Message::Close(Some(CloseFrame {
        code,
        reason: "".into(),
    }))
}

async fn stream<B: Backend>(mut shared: Shared<B>, mut socket: WebSocket) {
    let hello = tokio::time::timeout(HELLO_TIMEOUT, socket.recv()).await;
    let proof = match hello {
        Ok(Some(Ok(Message::Text(text)))) => serde_json::from_str::<StreamHello>(&text)
            .ok()
            .and_then(|hello| shared.access.proof(hello.session.expose())),
        _ => None,
    };
    let Some(proof) = proof else {
        // The other side may be gone already.
        let _ = socket.send(close_frame(close_codes::UNAUTHORIZED)).await;
        return;
    };
    let Ok(welcome) = serde_json::to_string(&StreamWelcome { proof }) else {
        return;
    };
    if socket.send(Message::Text(welcome.into())).await.is_err() {
        return;
    }
    let (mut sink, mut source) = socket.split();
    let mut events = shared.backend.events();
    loop {
        tokio::select! {
            event = events.next() => {
                let Some(event) = event else { break };
                let Ok(text) = serde_json::to_string(&event) else {
                    tracing::error!("event not serialised");
                    continue;
                };
                if sink.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
            // The page has nothing to say after the first frame. Reading also
            // answers the pings of the browser.
            incoming = source.next() => match incoming {
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                _ => break,
            },
            () = async { drop(shared.stopping.wait_for(|stopping| *stopping).await) } => {
                let _ = sink.send(close_frame(close_codes::STOPPED)).await;
                break;
            }
        }
    }
    let _ = sink.close().await;
}
