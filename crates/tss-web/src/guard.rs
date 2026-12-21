//! Checks and headers that apply to every route.
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use std::net::SocketAddr;
use std::sync::Arc;

/// `blob:` is for media that the page fetched with its token (ADR 0103).
pub const CONTENT_SECURITY_POLICY: &str = "default-src 'none'; \
    script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; connect-src 'self'; \
    img-src 'self' blob:; media-src blob:; base-uri 'none'; form-action 'none'; \
    frame-ancestors 'none'; require-trusted-types-for 'script'; trusted-types 'none'";

const HEADERS: [(HeaderName, HeaderValue); 9] = [
    (
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CONTENT_SECURITY_POLICY),
    ),
    (
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    ),
    (header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY")),
    (
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    ),
    (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
    (
        HeaderName::from_static("cross-origin-opener-policy"),
        HeaderValue::from_static("same-origin"),
    ),
    (
        HeaderName::from_static("cross-origin-embedder-policy"),
        HeaderValue::from_static("require-corp"),
    ),
    (
        HeaderName::from_static("cross-origin-resource-policy"),
        HeaderValue::from_static("same-origin"),
    ),
    (
        HeaderName::from_static("permissions-policy"),
        HeaderValue::from_static(
            "accelerometer=(), autoplay=(), browsing-topics=(), camera=(), \
             clipboard-read=(), clipboard-write=(self), display-capture=(), \
             encrypted-media=(), fullscreen=(self), geolocation=(), gyroscope=(), hid=(), \
             magnetometer=(), microphone=(), midi=(), payment=(), \
             publickey-credentials-get=(), serial=(), usb=(), xr-spatial-tracking=()",
        ),
    ),
];

pub struct Expected {
    host: String,
    origin: String,
}

impl Expected {
    pub fn new(address: SocketAddr) -> Self {
        Self {
            host: address.to_string(),
            origin: format!("http://{address}"),
        }
    }

    fn accepts(&self, method: &Method, headers: &HeaderMap) -> bool {
        if single(headers, &header::HOST) != Value::One(self.host.as_bytes()) {
            return false;
        }
        let origin = single(headers, &header::ORIGIN);
        let ours = origin == Value::One(self.origin.as_bytes());
        // The WebSocket handshake is a GET, so `upgrade` counts as a write.
        let read =
            matches!(*method, Method::GET | Method::HEAD) && !headers.contains_key(header::UPGRADE);
        if read {
            ours || origin == Value::Absent
        } else {
            let site = single(headers, &HeaderName::from_static("sec-fetch-site"));
            ours && matches!(site, Value::Absent | Value::One(b"same-origin"))
        }
    }
}

#[derive(PartialEq)]
enum Value<'a> {
    Absent,
    One(&'a [u8]),
    Several,
}

fn single<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Value<'a> {
    let mut values = headers.get_all(name).iter();
    match (values.next(), values.next()) {
        (None, _) => Value::Absent,
        (Some(value), None) => Value::One(value.as_bytes()),
        _ => Value::Several,
    }
}

pub async fn guard(
    State(expected): State<Arc<Expected>>,
    request: Request,
    next: Next,
) -> Response {
    // HTTP/1.1 also allows an absolute address in the request line. It would
    // carry a second host name, so we refuse it.
    let absolute = request.uri().authority().is_some();
    let mut response = if !absolute && expected.accepts(request.method(), request.headers()) {
        next.run(request).await
    } else {
        StatusCode::FORBIDDEN.into_response()
    };
    for (name, value) in HEADERS {
        response.headers_mut().insert(name, value);
    }
    response
}
