//! HTTP side: API, file server, media proxy and control routes on one port.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::{
    DefaultBodyLimit, FromRequest, Multipart, Path, Query, Request as HttpRequest, State,
};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use futures_util::stream;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::handlers::Request;
use crate::spec::SPEC;
use crate::world::{Fault, Hostility, Record, Stored, World, fail};

pub(crate) type Shared = Arc<Mutex<World>>;

/// One transparent pixel, for the default avatar and the media proxy.
const PIXEL: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\rIDATx\x9cc\0\x01\0\0\x05\0\x01\r\n-\xb4\0\0\0\0IEND\xaeB`\x82";

pub(crate) fn lock(world: &Shared) -> MutexGuard<'_, World> {
    world.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn router(world: Shared) -> Router {
    Router::new()
        .route("/ws", any(crate::ws::upgrade))
        .route("/autumn/{tag}", post(upload))
        .route("/autumn/{tag}/{id}", get(preview))
        .route("/autumn/{tag}/{id}/{name}", get(original))
        .route("/january/proxy", get(proxy))
        .route("/_mock/user", post(control_user))
        .route("/_mock/friends", post(control_friends))
        .route("/_mock/hostility", post(control_hostility))
        .route("/_mock/fault", post(control_fault))
        .route("/_mock/event", post(control_event))
        .route("/_mock/cut", post(control_cut))
        .route("/_mock/records", get(control_records))
        .route("/_mock/violations", get(control_violations))
        .fallback(api)
        .layer(DefaultBodyLimit::max(20_000_000))
        .with_state(world)
}

fn error((status, body): (u16, Value)) -> Response {
    (
        StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        Json(body),
    )
        .into_response()
}

/// A success answer whose body breaks at once.
fn broken() -> Response {
    let body = stream::iter([Err::<Bytes, _>(std::io::Error::other("cut on purpose"))]);
    (StatusCode::OK, Body::from_stream(body)).into_response()
}

fn giant(size: usize) -> Response {
    const PIECE: usize = 64 * 1024;
    let pieces = (0..size.div_ceil(PIECE))
        .map(|_| Ok::<_, std::convert::Infallible>(Bytes::from(vec![b' '; PIECE])));
    (StatusCode::OK, Body::from_stream(stream::iter(pieces))).into_response()
}

/// Decodes `%XX` in one segment.
fn decode(segment: &str) -> String {
    let mut bytes = Vec::with_capacity(segment.len());
    let mut rest = segment.as_bytes();
    while let Some((first, tail)) = rest.split_first() {
        let code = tail
            .get(..2)
            .and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        match (first, code) {
            (b'%', Some(code)) => {
                bytes.push(code);
                rest = &tail[2..];
            }
            _ => {
                bytes.push(*first);
                rest = tail;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Bucket and limit of a call, as in `crates/delta/src/util/ratelimits.rs` of version 0.16.6.
fn bucket(method: &str, path: &[String]) -> (String, u32) {
    let part = |index: usize| path.get(index).map_or("", String::as_str);
    match (part(0), part(2), method) {
        ("users", _, "PATCH") => (format!("users/patch/{}", part(1)), 2),
        ("users", "default_avatar", _) => ("users/avatar".into(), 255),
        ("users", ..) => ("users".into(), 20),
        ("channels", "messages", "POST") => (format!("channels/{}/post", part(1)), 10),
        ("channels", ..) => (format!("channels/{}", part(1)), 15),
        ("servers", ..) => (format!("servers/{}", part(1)), 5),
        ("auth", _, "DELETE") => ("auth/delete".into(), 255),
        ("auth", ..) => ("auth".into(), 15),
        ("safety", "", _) if part(1) == "report" => ("safety/report".into(), 3),
        ("safety", ..) => ("safety".into(), 15),
        _ => ("fallback".into(), 20),
    }
}

fn session_of(world: &World, headers: &HeaderMap) -> (String, String) {
    headers
        .get("x-session-token")
        .and_then(|token| token.to_str().ok())
        .and_then(|token| world.sessions.iter().find(|session| session.token == token))
        .map(|session| (session.user.clone(), session.id.clone()))
        .unwrap_or_default()
}

/// Counts the call. Adds the headers to the answer, or refuses the call.
fn limit(world: &mut World, bucket: &str, limit: u32) -> (HeaderMap, Option<Response>) {
    let mut headers = HeaderMap::new();
    if !world.rate_limits {
        return (headers, None);
    }
    let (limit, remaining, reset, refused) = world.take(bucket, limit);
    let reset = u64::try_from(reset.as_millis()).unwrap_or(u64::MAX);
    for (name, value) in [
        ("x-ratelimit-limit", u64::from(limit)),
        ("x-ratelimit-remaining", u64::from(remaining)),
        ("x-ratelimit-reset-after", reset),
    ] {
        headers.insert(name, value.into());
    }
    let refusal = refused.then(|| {
        (
            headers.clone(),
            error((429, json!({ "retry_after": reset }))),
        )
            .into_response()
    });
    (headers, refusal)
}

async fn api(State(shared): State<Shared>, request: HttpRequest) -> Response {
    let (parts, body) = request.into_parts();
    let Ok(body) = axum::body::to_bytes(body, 20_000_000).await else {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    };
    let method = parts.method.as_str();
    let path = parts.uri.path().to_owned();
    let segments: Vec<String> = path.split('/').skip(1).map(decode).collect();
    let query: Vec<(String, String)> = Query::try_from_uri(&parts.uri)
        .map(|Query(query)| query)
        .unwrap_or_default();

    let Some(matched) = SPEC.find(method, &segments) else {
        lock(&shared)
            .violations
            .push(format!("{method} {path}: not in the specification"));
        return StatusCode::NOT_FOUND.into_response();
    };
    let (reply, delay) = {
        let mut world = lock(&shared);
        let world = &mut *world;
        let (user, session) = session_of(world, &parts.headers);
        world.records.push(Record {
            operation: matched.name.into(),
            path: parts.uri.to_string(),
            user: user.clone(),
            body: body.to_vec(),
        });
        let (name, amount) = bucket(method, &segments);
        let (headers, refusal) = limit(world, &format!("{user} {name}"), amount);
        if let Some(refusal) = refusal {
            return refusal;
        }

        let fault = world.fault(matched.name);
        match &fault {
            Some(Fault::Status(status)) => {
                return error((
                    *status,
                    json!({ "type": "InternalError", "location": "fault" }),
                ));
            }
            Some(Fault::Limited(millis)) => {
                let answer = json!({ "retry_after": millis });
                return (StatusCode::TOO_MANY_REQUESTS, Json(answer)).into_response();
            }
            Some(Fault::LostRequest) => return broken(),
            Some(Fault::Redirect(address)) => {
                return (StatusCode::FOUND, [(header::LOCATION, address.clone())]).into_response();
            }
            Some(Fault::Body(body)) => {
                return ([(header::CONTENT_TYPE, "application/json")], body.clone())
                    .into_response();
            }
            Some(Fault::LostAnswer | Fault::Delay(_)) | None => {}
        }
        if let Some(size) = world.hostility.giant_answers {
            return giant(size);
        }

        let json: Option<Value> = if body.is_empty() {
            None
        } else {
            Some(serde_json::from_slice(&body).unwrap_or_default())
        };
        if let Err(violation) = SPEC.check_request(matched.name, &query, json.as_ref()) {
            world.violations.push(violation);
            return error((
                422,
                json!({ "type": "FailedValidation", "error": "schema", "location": "tss-mock" }),
            ));
        }
        if matched.name == "GET /users/{target}/default_avatar" {
            return ([(header::CONTENT_TYPE, "image/png")], PIXEL).into_response();
        }
        let header = |name: &str| {
            parts
                .headers
                .get(name)
                .and_then(|value| std::str::from_utf8(value.as_bytes()).ok())
        };
        let query: HashMap<String, String> = query.into_iter().collect();
        let outcome = world.handle(&Request {
            operation: matched.name,
            params: &matched.params,
            query: &query,
            body: json.as_ref().unwrap_or(&Value::Null),
            user: &user,
            session: &session,
            mfa_ticket: header("x-mfa-ticket"),
            reason: header("x-audit-log-reason"),
        });
        let reply = match outcome {
            Ok(mut answer) => {
                if let Err(violation) = SPEC.check_response(
                    matched.name,
                    Some(&answer).filter(|answer| !answer.is_null()),
                ) {
                    world.violations.push(violation);
                }
                world.hostility.corrupt(&mut answer);
                let status = StatusCode::from_u16(matched.status).unwrap_or(StatusCode::OK);
                if answer.is_null() {
                    status.into_response()
                } else {
                    (status, Json(answer)).into_response()
                }
            }
            Err(failure) => {
                if let Err(violation) = SPEC.check_object("Error", &failure.1) {
                    world.violations.push(violation);
                }
                error(failure)
            }
        };
        match fault {
            Some(Fault::LostAnswer) => return broken(),
            Some(Fault::Delay(millis)) => ((headers, reply).into_response(), Some(millis)),
            _ => ((headers, reply).into_response(), None),
        }
    };
    if let Some(millis) = delay {
        tokio::time::sleep(Duration::from_millis(millis)).await;
    }
    reply
}

const TAGS: &[&str] = &[
    "attachments",
    "avatars",
    "backgrounds",
    "icons",
    "banners",
    "emojis",
];

/// Type and metadata of a file, from its first bytes.
fn inspect(bytes: &[u8]) -> (&'static str, Value) {
    let number = |range: std::ops::Range<usize>| {
        bytes.get(range).map_or(0, |bytes| {
            bytes
                .iter()
                .fold(0u32, |acc, byte| (acc << 8) | u32::from(*byte))
        })
    };
    let little = |at: usize| {
        bytes
            .get(at..at + 2)
            .map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
    };
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return (
            "image/png",
            json!({ "type": "Image", "width": number(16..20), "height": number(20..24) }),
        );
    }
    if bytes.starts_with(b"GIF8") {
        return (
            "image/gif",
            json!({ "type": "Image", "width": little(6), "height": little(8), "animated": true }),
        );
    }
    match std::str::from_utf8(bytes) {
        Ok(text) if !text.contains('\0') => ("text/plain", json!({ "type": "Text" })),
        _ => ("application/octet-stream", json!({ "type": "File" })),
    }
}

async fn upload(
    State(shared): State<Shared>,
    Path(tag): Path<String>,
    request: HttpRequest,
) -> Response {
    let path = request.uri().path().to_owned();
    let headers = request.headers().clone();
    let (user, refusal, fault) = {
        let mut world = lock(&shared);
        let (user, _) = session_of(&world, &headers);
        let (_, refusal) = limit(&mut world, &format!("{user} upload"), 10);
        (user, refusal, world.fault("UPLOAD"))
    };
    if let Some(refusal) = refusal {
        return refusal;
    }
    if user.is_empty() {
        return fail("InvalidSession").map_or_else(error, |()| StatusCode::OK.into_response());
    }
    if !TAGS.contains(&tag.as_str()) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let read = async {
        let mut form = Multipart::from_request(request, &()).await.ok()?;
        let field = form.next_field().await.ok()??;
        if field.name() != Some("file") {
            return None;
        }
        let name = field.file_name().unwrap_or("unnamed-file").to_owned();
        let bytes = field.bytes().await.ok()?;
        form.next_field()
            .await
            .ok()?
            .is_none()
            .then_some((name, bytes))
    };
    let Some((name, bytes)) = read.await else {
        lock(&shared)
            .violations
            .push("UPLOAD: malformed or interrupted form".into());
        return StatusCode::BAD_REQUEST.into_response();
    };
    let mut world = lock(&shared);
    world.records.push(Record {
        operation: "UPLOAD /{tag}".into(),
        path,
        user: user.clone(),
        body: bytes.to_vec(),
    });
    match fault {
        Some(Fault::Status(status)) => {
            return error((
                status,
                json!({ "type": "InternalError", "location": "fault" }),
            ));
        }
        Some(Fault::LostRequest) => return broken(),
        _ => {}
    }
    let maximum = match tag.as_str() {
        "attachments" => 20_000_000,
        "emojis" => 500_000,
        "icons" => 2_500_000,
        "avatars" => 4_000_000,
        _ => 6_000_000,
    };
    let (content_type, metadata) = inspect(&bytes);
    if bytes.len() > maximum {
        return error((
            422,
            json!({ "type": "FileTooLarge", "max": maximum, "location": "tss-mock" }),
        ));
    }
    if tag != "attachments" && metadata["type"] != "Image" {
        return error((
            400,
            json!({ "type": "FileTypeNotAllowed", "location": "tss-mock" }),
        ));
    }
    let id = if tag == "emojis" {
        world.ids.next()
    } else {
        crate::id::token()[..42].to_owned()
    };
    let object = json!({
        "_id": id, "tag": tag, "filename": name, "metadata": metadata, "content_type": content_type, "size": bytes.len()
    });
    world.files.insert(
        id.clone(),
        Stored {
            object,
            bytes: bytes.to_vec(),
            uploader: user,
            used: false,
        },
    );
    if matches!(fault, Some(Fault::LostAnswer)) {
        broken()
    } else {
        Json(json!({ "id": id })).into_response()
    }
}

/// Finds a published file. A file that no object uses is not visible.
fn file(world: &mut World, tag: &str, id: &str, path: String) -> Option<(Value, Vec<u8>)> {
    world.records.push(Record {
        operation: "DOWNLOAD".into(),
        path,
        user: String::new(),
        body: Vec::new(),
    });
    let stored = world
        .files
        .get(id)
        .filter(|stored| stored.used && stored.object["tag"] == tag)?;
    Some((stored.object.clone(), stored.bytes.clone()))
}

fn serve(object: &Value, bytes: Vec<u8>) -> Response {
    let headers = [
        (
            header::CONTENT_TYPE,
            object["content_type"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
        ),
        (header::CONTENT_DISPOSITION, "attachment".to_owned()),
    ];
    (headers, bytes).into_response()
}

fn no_token(world: &mut World, headers: &HeaderMap) {
    if headers.contains_key("x-session-token") {
        world
            .violations
            .push("a download carries the session token".into());
    }
}

async fn preview(
    State(shared): State<Shared>,
    Path((tag, id)): Path<(String, String)>,
    headers: HeaderMap,
    uri: axum::http::Uri,
) -> Response {
    let mut world = lock(&shared);
    no_token(&mut world, &headers);
    let fault = world.fault("DOWNLOAD");
    if let Some(Fault::Status(status)) = fault {
        return StatusCode::from_u16(status)
            .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR)
            .into_response();
    }
    if let Some(Fault::Redirect(address)) = fault {
        return (
            StatusCode::PERMANENT_REDIRECT,
            [(header::LOCATION, address)],
        )
            .into_response();
    }
    let Some((object, bytes)) = file(&mut world, &tag, &id, uri.to_string()) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if object["metadata"]["type"] == "Image" && object["metadata"]["animated"] != true {
        return serve(&object, bytes);
    }
    let name: String = object["filename"]
        .as_str()
        .unwrap_or_default()
        .bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || byte == b'.' {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect();
    // The real server forgets the prefix of a proxy, so the client must build the address again.
    (
        StatusCode::PERMANENT_REDIRECT,
        [(header::LOCATION, format!("/{tag}/{id}/{name}"))],
    )
        .into_response()
}

async fn original(
    State(shared): State<Shared>,
    Path((tag, id, name)): Path<(String, String, String)>,
    headers: HeaderMap,
    uri: axum::http::Uri,
) -> Response {
    let mut world = lock(&shared);
    no_token(&mut world, &headers);
    if let Some(Fault::Status(status)) = world.fault("DOWNLOAD") {
        return StatusCode::from_u16(status)
            .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR)
            .into_response();
    }
    match file(&mut world, &tag, &id, uri.to_string()) {
        Some((object, bytes)) if object["filename"] == name => serve(&object, bytes),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

#[derive(Deserialize)]
struct ProxyQuery {
    url: String,
}

async fn proxy(
    State(shared): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<ProxyQuery>,
) -> Response {
    let mut world = lock(&shared);
    no_token(&mut world, &headers);
    world.records.push(Record {
        operation: "PROXY".into(),
        path: query.url,
        user: String::new(),
        body: Vec::new(),
    });
    ([(header::CONTENT_TYPE, "image/png")], PIXEL).into_response()
}

// Control routes, for tests that run the real program in another process.

#[derive(Deserialize)]
struct NewUser {
    username: String,
    email: String,
    password: String,
    #[serde(default)]
    totp: bool,
}

async fn control_user(State(shared): State<Shared>, Json(user): Json<NewUser>) -> Json<Value> {
    let mut world = lock(&shared);
    let id = world.create_user(&user.username, &user.email, &user.password);
    let secret = user.totp.then(|| crate::enable_totp(&mut world, &id));
    Json(json!({ "id": id, "totp_secret": secret }))
}

async fn control_friends(State(shared): State<Shared>, Json((a, b)): Json<(String, String)>) {
    lock(&shared).relate(&a, &b, ("Friend", "Friend"));
}

async fn control_hostility(State(shared): State<Shared>, Json(hostility): Json<Hostility>) {
    lock(&shared).hostility = hostility;
}

#[derive(Deserialize)]
struct NewFault {
    operation: String,
    fault: Fault,
}

async fn control_fault(
    State(shared): State<Shared>,
    Json(NewFault { operation, fault }): Json<NewFault>,
) {
    lock(&shared).faults.push((operation, fault));
}

#[derive(Deserialize)]
struct NewEvent {
    users: Vec<String>,
    event: Value,
}

async fn control_event(
    State(shared): State<Shared>,
    Json(NewEvent { users, event }): Json<NewEvent>,
) {
    crate::inject(&mut lock(&shared), &users, &event);
}

async fn control_cut(State(shared): State<Shared>) {
    lock(&shared).disconnect(None, None);
}

async fn control_records(State(shared): State<Shared>) -> Json<Vec<Record>> {
    Json(lock(&shared).records.clone())
}

async fn control_violations(State(shared): State<Shared>) -> Json<Vec<String>> {
    Json(lock(&shared).violations.clone())
}
