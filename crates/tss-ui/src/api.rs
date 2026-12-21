//! Calls to the local program. Nothing else is ever contacted.
use crate::state::{Link, Ui};
use futures_util::{SinkExt as _, StreamExt as _};
use gloo_net::http::{Request, Response};
use gloo_net::websocket::{Message, WebSocketError, futures::WebSocket};
use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;
use leptos::task::spawn_local;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use tss_ipc::*;
use wasm_bindgen::JsValue;

const SESSION_KEY: &str = "tss-session";
const CLOSE_UNAUTHORIZED: u16 = 4401;

fn storage() -> Option<web_sys::Storage> {
    window().session_storage().ok().flatten()
}

fn session() -> Option<String> {
    storage()?.get_item(SESSION_KEY).ok().flatten()
}

fn forget_session() {
    if let Some(storage) = storage() {
        let _ = storage.remove_item(SESSION_KEY);
    }
}

/// Takes the one-time token out of the address, then exchanges it.
pub async fn open_session() -> bool {
    let location = window().location();
    let fragment = location.hash().unwrap_or_default();
    let token = fragment.trim_start_matches('#').to_owned();
    if !token.is_empty() {
        // The token leaves the address bar and the history before any request.
        if let Ok(history) = window().history() {
            let _ = history.replace_state_with_url(&JsValue::NULL, "", Some("/"));
        }
        let request = SessionRequest {
            bootstrap: token.into(),
        };
        if let Ok(request) = Request::post(paths::SESSION).json(&request)
            && let Ok(response) = request.send().await
            && response.ok()
            && let Ok(grant) = response.json::<SessionGrant>().await
            && let Some(storage) = storage()
        {
            let _ = storage.set_item(SESSION_KEY, grant.session.expose());
        }
    }
    session().is_some()
}

fn post(path: &str) -> gloo_net::http::RequestBuilder {
    Request::post(path).header(
        "Authorization",
        &format!("Bearer {}", session().unwrap_or_default()),
    )
}

async fn check(ui: Ui, sent: Result<Response, gloo_net::Error>) -> Result<Response, ApiError> {
    let Ok(response) = sent else {
        ui.link_lost();
        return Err(ErrorCode::Offline.into());
    };
    if response.ok() {
        return Ok(response);
    }
    let error = response
        .json::<ApiError>()
        .await
        .unwrap_or(ApiError::new(ErrorCode::Internal));
    if error.code == ErrorCode::Unauthorized {
        forget_session();
        ui.clear();
        ui.link.set(Link::NoSession);
    }
    Err(error)
}

pub async fn send(ui: Ui, command: Command) -> Result<Reply, ApiError> {
    let request = post(paths::COMMAND)
        .json(&command)
        .map_err(|_| ErrorCode::BadRequest)?;
    check(ui, request.send().await)
        .await?
        .json()
        .await
        .map_err(|_| ErrorCode::Internal.into())
}

pub async fn upload(
    ui: Ui,
    file: web_sys::File,
    keep_metadata: bool,
) -> Result<UploadId, ApiError> {
    let name = utf8_percent_encode(&file.name(), NON_ALPHANUMERIC).to_string();
    let request = post(paths::UPLOAD)
        .header(paths::UPLOAD_NAME_HEADER, &name)
        .header(
            paths::UPLOAD_METADATA_HEADER,
            if keep_metadata { "keep" } else { "remove" },
        )
        .header("Content-Type", "application/octet-stream")
        .body(file)
        .map_err(|_| ErrorCode::BadRequest)?;
    check(ui, request.send().await)
        .await?
        .json()
        .await
        .map_err(|_| ErrorCode::Internal.into())
}

/// A `blob:` address. It uses memory until it is dropped.
pub struct BlobUrl(String);

impl BlobUrl {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Drop for BlobUrl {
    fn drop(&mut self) {
        let _ = web_sys::Url::revoke_object_url(&self.0);
    }
}

pub async fn media(ui: Ui, media: &MediaRef) -> Result<BlobUrl, ApiError> {
    let request = post(paths::MEDIA)
        .json(media)
        .map_err(|_| ErrorCode::BadRequest)?;
    let response = check(ui, request.send().await).await?;
    let mime = response.headers().get("content-type").unwrap_or_default();
    let bytes = response.binary().await.map_err(|_| ErrorCode::Internal)?;
    let options = web_sys::BlobPropertyBag::new();
    // The server allows only types that a browser shows without running them.
    options.set_type(&mime);
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes.as_slice()));
    web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &options)
        .and_then(|blob| web_sys::Url::create_object_url_with_blob(&blob))
        .map(BlobUrl)
        .map_err(|_| ErrorCode::Internal.into())
}

/// Follows the events for the life of the page.
pub fn follow_events(ui: Ui) {
    spawn_local(async move {
        let mut delay_ms = 500;
        loop {
            match follow_once(ui, &mut delay_ms).await {
                End::Unauthorized => {
                    forget_session();
                    ui.clear();
                    ui.link.set(Link::NoSession);
                    return;
                }
                End::Lost => ui.link_lost(),
            }
            TimeoutFuture::new(delay_ms).await;
            delay_ms = (delay_ms * 2).min(10_000);
        }
    });
}

enum End {
    Unauthorized,
    Lost,
}

async fn follow_once(ui: Ui, delay_ms: &mut u32) -> End {
    let Some(session) = session() else {
        return End::Unauthorized;
    };
    let host = window().location().host().unwrap_or_default();
    let Ok(socket) = WebSocket::open(&format!("ws://{host}{}", paths::EVENTS)) else {
        return End::Lost;
    };
    let (mut sink, mut source) = socket.split();
    let hello = StreamHello {
        session: session.into(),
    };
    let Ok(hello) = serde_json::to_string(&hello) else {
        return End::Lost;
    };
    if sink.send(Message::Text(hello)).await.is_err() {
        return End::Lost;
    }
    while let Some(message) = source.next().await {
        match message {
            Ok(Message::Text(text)) => {
                *delay_ms = 500;
                match serde_json::from_str(&text) {
                    Ok(event) => ui.apply(event),
                    Err(_) => leptos::logging::error!("event not understood"),
                }
            }
            Err(WebSocketError::ConnectionClose(close)) if close.code == CLOSE_UNAUTHORIZED => {
                return End::Unauthorized;
            }
            _ => return End::Lost,
        }
    }
    End::Lost
}
