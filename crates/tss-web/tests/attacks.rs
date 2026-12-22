//! Attacks on the local interface, over real sockets (SPEC sections 9 and 12).
#![allow(clippy::unwrap_used, clippy::expect_used)]
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tss_ipc::*;
use tss_web::*;

const PASSPHRASE: &str = "correct horse battery staple";

#[derive(Default)]
struct TestBackend {
    unlocked: AtomicBool,
    calls: AtomicUsize,
    finished: AtomicUsize,
    /// Time that a command takes.
    slow_ms: AtomicU64,
}

fn status(phase: Phase) -> AppStatus {
    AppStatus {
        phase,
        profile: "test".into(),
        version: "0".into(),
        default_instance: String::new(),
        features: Default::default(),
        unlock_wait_ms: 0,
    }
}

impl Backend for TestBackend {
    async fn dispatch(&self, command: Command) -> Result<Reply, ApiError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(self.slow_ms.load(Ordering::SeqCst))).await;
        self.finished.fetch_add(1, Ordering::SeqCst);
        match command {
            Command::Status => Ok(Reply::Status(status(Phase::Locked))),
            Command::Unlock { passphrase } if passphrase.expose() == PASSPHRASE => {
                self.unlocked.store(true, Ordering::SeqCst);
                Ok(Reply::Done)
            }
            Command::Unlock { .. } => Err(ErrorCode::WrongPassphrase.into()),
            _ => Ok(Reply::Done),
        }
    }
    fn is_unlocked(&self) -> bool {
        self.unlocked.load(Ordering::SeqCst)
    }
    fn events(&self) -> std::pin::Pin<Box<dyn tokio_stream::Stream<Item = Event> + Send>> {
        use tokio_stream::StreamExt as _;
        Box::pin(
            tokio_stream::iter([Event::Status(status(Phase::Locked))])
                .chain(tokio_stream::pending()),
        )
    }
    fn upload_limit(&self) -> usize {
        1000
    }
    async fn upload(&self, upload: Upload) -> Result<UploadReceipt, ApiError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        assert!(!upload.name.contains('/'));
        Ok(UploadReceipt {
            id: UploadId::new("u1").unwrap(),
            metadata: FileMetadata::NotApplicable,
        })
    }
    async fn media(&self, media: MediaRef) -> Result<MediaBody, ApiError> {
        let (mime, bytes): (&str, &[u8]) = match media.as_str() {
            "svg" => ("image/svg+xml", b"<svg onload='alert(1)'/>"),
            "html" => ("text/html", b"<script>alert(1)</script>"),
            "pdf" => ("application/pdf", b"%PDF"),
            "crlf" => ("image/png\r\nx-bad: 1", b""),
            "png" => ("image/png", b"\x89PNG"),
            _ => return Err(ErrorCode::NotFound.into()),
        };
        Ok(MediaBody {
            mime: mime.into(),
            bytes: bytes.to_vec().into(),
        })
    }
}

struct Lab {
    address: SocketAddr,
    launcher: Launcher,
    backend: Arc<TestBackend>,
    stop: Arc<tokio::sync::Notify>,
    server: tokio::task::JoinHandle<std::io::Result<()>>,
}

struct Answer {
    status: u16,
    head: String,
    body: String,
}

impl Lab {
    async fn start() -> Self {
        let server = LocalServer::bind(0).await.unwrap();
        let backend = Arc::new(TestBackend::default());
        let stop = Arc::new(tokio::sync::Notify::new());
        let stopped = Arc::clone(&stop);
        Self {
            address: server.address(),
            launcher: server.launcher(),
            backend: Arc::clone(&backend),
            stop,
            server: tokio::spawn(server.serve(backend, async move { stopped.notified().await })),
        }
    }

    fn origin(&self) -> String {
        format!("http://{}", self.address)
    }

    /// Writes the request by hand, so that nothing corrects the headers.
    async fn raw(&self, line: &str, headers: &[(&str, &str)], body: &str) -> Answer {
        let mut request = format!("{line} HTTP/1.1\r\nConnection: close\r\n");
        for (name, value) in headers {
            request.push_str(&format!("{name}: {value}\r\n"));
        }
        request.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
        let mut stream = TcpStream::connect(self.address).await.unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();
        // The server can refuse a large body from its declared size. If the body leaves
        // anyway, the system can cut the connection before we read the answer.
        let is_large = body.len() > 100_000;
        let patience = std::time::Duration::from_millis(if is_large { 2_000 } else { 0 });
        let is_answered = tokio::time::timeout(patience, stream.readable()).await;
        if !is_large || is_answered.is_err() {
            stream.write_all(body.as_bytes()).await.unwrap();
        }
        let mut bytes = Vec::new();
        stream.read_to_end(&mut bytes).await.unwrap();
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let (head, body) = text.split_once("\r\n\r\n").unwrap();
        Answer {
            status: head.split(' ').nth(1).unwrap().parse().unwrap(),
            head: head.to_ascii_lowercase(),
            body: body.to_owned(),
        }
    }

    /// A well-formed request from our own page.
    async fn post(&self, path: &str, session: Option<&str>, body: &str) -> Answer {
        let (host, origin) = (self.address.to_string(), self.origin());
        let bearer = format!("Bearer {}", session.unwrap_or_default());
        let mut headers = vec![
            ("Host", host.as_str()),
            ("Origin", origin.as_str()),
            ("Content-Type", "application/json"),
            ("x-tss-file-name", "a.txt"),
        ];
        if session.is_some() {
            headers.push(("Authorization", &bearer));
        }
        self.raw(&format!("POST {path}"), &headers, body).await
    }

    fn bootstrap(&self) -> String {
        let url = self.launcher.one_time_url().unwrap();
        url.split_once("/#").unwrap().1.to_owned()
    }

    async fn session(&self) -> String {
        self.grant().await.session.expose().to_owned()
    }

    async fn grant(&self) -> SessionGrant {
        let body = format!(r#"{{"bootstrap":"{}"}}"#, self.bootstrap());
        let answer = self.post(paths::SESSION, None, &body).await;
        assert_eq!(answer.status, 200, "{}", answer.body);
        serde_json::from_str(&answer.body).unwrap()
    }

    async fn unlock(&self, session: &str) {
        let body = format!(r#"{{"unlock":{{"passphrase":"{PASSPHRASE}"}}}}"#);
        assert_eq!(
            self.post(paths::COMMAND, Some(session), &body).await.status,
            200
        );
    }

    fn calls(&self) -> usize {
        self.backend.calls.load(Ordering::SeqCst)
    }
}

const STATUS: &str = r#""status""#;

#[tokio::test]
async fn listens_on_loopback_only() {
    assert!(Lab::start().await.address.ip().is_loopback());
}

#[tokio::test]
async fn wrong_host_is_refused() {
    let lab = Lab::start().await;
    let port = lab.address.port();
    let good = lab.address.to_string();
    assert_ne!(lab.raw("GET /", &[("Host", &good)], "").await.status, 403);
    for host in [
        "evil.example".to_owned(),
        format!("evil.example:{port}"),
        format!("localhost:{port}"),
        format!("127.0.0.1.evil.example:{port}"),
        "127.0.0.1".to_owned(),
        format!("127.0.0.1:{}", port ^ 1),
        format!("[::1]:{port}"),
        String::new(),
    ] {
        let answer = lab.raw("GET /", &[("Host", &host)], "").await;
        assert!(matches!(answer.status, 400 | 403), "{host}");
    }
    let twice = [("Host", good.as_str()), ("Host", "evil.example")];
    assert!(matches!(
        lab.raw("GET /", &twice, "").await.status,
        400 | 403
    ));
    let absolute = lab
        .raw("GET http://evil.example/", &[("Host", &good)], "")
        .await;
    assert!(matches!(absolute.status, 400 | 403));
}

#[tokio::test]
async fn wrong_origin_is_refused_even_with_a_valid_token() {
    let lab = Lab::start().await;
    let session = lab.session().await;
    let host = lab.address.to_string();
    let bearer = format!("Bearer {session}");
    let good = lab.origin();
    let base = [
        ("Host", host.as_str()),
        ("Authorization", bearer.as_str()),
        ("Content-Type", "application/json"),
    ];
    for origin in [
        None,
        Some("null"),
        Some("http://evil.example"),
        Some("http://127.0.0.1"),
        Some("http://127.0.0.1:1"),
    ] {
        let mut headers = base.to_vec();
        headers.extend(origin.map(|o| ("Origin", o)));
        let answer = lab.raw("POST /api/command", &headers, STATUS).await;
        assert_eq!(answer.status, 403, "{origin:?}");
        assert!(!answer.head.contains("access-control-allow"));
    }
    let mut cross = base.to_vec();
    cross.extend([("Origin", good.as_str()), ("Sec-Fetch-Site", "cross-site")]);
    assert_eq!(
        lab.raw("POST /api/command", &cross, STATUS).await.status,
        403
    );
    assert_eq!(lab.calls(), 0);

    let mut same = base.to_vec();
    same.extend([("Origin", good.as_str()), ("Sec-Fetch-Site", "same-origin")]);
    assert_eq!(
        lab.raw("POST /api/command", &same, STATUS).await.status,
        200
    );
}

#[tokio::test]
async fn preflight_gives_no_permission() {
    let lab = Lab::start().await;
    let host = lab.address.to_string();
    let headers = [
        ("Host", host.as_str()),
        ("Origin", "http://evil.example"),
        ("Access-Control-Request-Method", "POST"),
        ("Access-Control-Request-Private-Network", "true"),
    ];
    let answer = lab.raw("OPTIONS /api/command", &headers, "").await;
    assert_eq!(answer.status, 403);
    assert!(!answer.head.contains("access-control-"));
}

#[tokio::test]
async fn every_api_route_needs_a_token() {
    let lab = Lab::start().await;
    let one_time = lab.bootstrap();
    for path in [paths::COMMAND, paths::MEDIA, paths::UPLOAD] {
        for session in [None, Some(""), Some("0"), Some(one_time.as_str())] {
            let answer = lab.post(path, session, STATUS).await;
            assert_eq!(answer.status, 401, "{path}");
        }
    }
    assert_eq!(lab.calls(), 0);
}

#[tokio::test]
async fn one_time_token_is_refused_the_second_time() {
    let lab = Lab::start().await;
    let body = format!(r#"{{"bootstrap":"{}"}}"#, lab.bootstrap());
    assert_eq!(lab.post(paths::SESSION, None, &body).await.status, 200);
    assert_eq!(lab.post(paths::SESSION, None, &body).await.status, 401);
}

#[tokio::test]
async fn a_token_without_the_passphrase_gives_no_data() {
    let lab = Lab::start().await;
    let session = lab.session().await;
    for (path, body) in [
        (paths::COMMAND, r#""snapshot""#),
        (paths::COMMAND, r#""get_settings""#),
        (paths::MEDIA, r#""png""#),
        (paths::UPLOAD, "x"),
    ] {
        let answer = lab.post(path, Some(&session), body).await;
        assert_eq!(answer.status, 409, "{path}");
        assert!(answer.body.contains("locked"), "{}", answer.body);
    }
    assert_eq!(lab.calls(), 0);
}

#[tokio::test]
async fn passphrase_tries_are_slowed_down() {
    let lab = Lab::start().await;
    let session = lab.session().await;
    let wrong = r#"{"unlock":{"passphrase":"nope"}}"#;
    for _ in 0..3 {
        let answer = lab.post(paths::COMMAND, Some(&session), wrong).await;
        assert!(answer.body.contains("wrong_passphrase"));
    }
    // Another session and the right passphrase must wait too.
    let other = lab.session().await;
    let right = format!(r#"{{"unlock":{{"passphrase":"{PASSPHRASE}"}}}}"#);
    let answer = lab.post(paths::COMMAND, Some(&other), &right).await;
    assert_eq!(answer.status, 429);
    assert!(answer.body.contains("retry_after_ms"));
    assert_eq!(lab.calls(), 3);
}

/// Waits for a state of the backend, at most 5 seconds.
async fn eventually(what: &str, check: impl Fn() -> bool) {
    for _ in 0..500 {
        if check() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never: {what}");
}

/// Sends a request, then leaves without reading the answer.
async fn send_and_leave(lab: &Lab, session: &str, body: &str) {
    let calls = lab.calls();
    let request = format!(
        "POST {} HTTP/1.1\r\nHost: {}\r\nOrigin: {}\r\nAuthorization: Bearer {session}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        paths::COMMAND,
        lab.address,
        lab.origin(),
        body.len()
    );
    let mut stream = TcpStream::connect(lab.address).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    eventually("the command starts", || lab.calls() > calls).await;
}

#[tokio::test]
async fn i8_a_command_finishes_when_the_page_leaves() {
    let lab = Lab::start().await;
    let session = lab.session().await;
    lab.unlock(&session).await;
    lab.backend.slow_ms.store(200, Ordering::SeqCst);
    let before = lab.backend.finished.load(Ordering::SeqCst);
    send_and_leave(&lab, &session, r#""get_settings""#).await;
    eventually("the command ends", || {
        lab.backend.finished.load(Ordering::SeqCst) > before
    })
    .await;
}

#[tokio::test]
async fn leaving_does_not_avoid_the_delay_between_tries() {
    let lab = Lab::start().await;
    let session = lab.session().await;
    let wrong = r#"{"unlock":{"passphrase":"nope"}}"#;
    lab.backend.slow_ms.store(200, Ordering::SeqCst);
    for done in 1..=3 {
        send_and_leave(&lab, &session, wrong).await;
        // The first try still runs, so a second one is refused.
        let answer = lab.post(paths::COMMAND, Some(&session), wrong).await;
        assert_eq!(answer.status, 429);
        eventually("the try ends", || {
            lab.backend.finished.load(Ordering::SeqCst) == done
        })
        .await;
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // All three failures count: the delay of the third one is running.
    let answer = lab.post(paths::COMMAND, Some(&session), wrong).await;
    assert_eq!(answer.status, 429);
    assert_eq!(lab.calls(), 3);
}

#[tokio::test]
async fn an_upload_that_ends_after_the_lock_is_refused() {
    let lab = Lab::start().await;
    let session = lab.session().await;
    lab.unlock(&session).await;
    let calls = lab.calls();
    let head = format!(
        "POST {} HTTP/1.1\r\nConnection: close\r\nHost: {}\r\nOrigin: {}\r\n\
         Authorization: Bearer {session}\r\nx-tss-file-name: a\r\nContent-Length: 2\r\n\r\nx",
        paths::UPLOAD,
        lab.address,
        lab.origin(),
    );
    let mut stream = TcpStream::connect(lab.address).await.unwrap();
    stream.write_all(head.as_bytes()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    lab.backend.unlocked.store(false, Ordering::SeqCst);
    stream.write_all(b"x").await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    assert!(answer.contains("locked"), "{answer}");
    assert_eq!(lab.calls(), calls);
}

#[tokio::test]
async fn a_stalled_connection_does_not_stop_the_program_from_closing() {
    let lab = Lab::start().await;
    let mut stream = TcpStream::connect(lab.address).await.unwrap();
    stream.write_all(b"GET / HTTP/1.1\r\n").await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    lab.stop.notify_one();
    let end = tokio::time::timeout(Duration::from_secs(5), lab.server).await;
    end.expect("still open").unwrap().unwrap();
}

#[tokio::test]
async fn the_number_of_connections_is_bounded() {
    let lab = Lab::start().await;
    let mut held = Vec::new();
    for _ in 0..64 {
        let mut stream = TcpStream::connect(lab.address).await.unwrap();
        stream.write_all(b"GET / HTTP/1.1\r\n").await.unwrap();
        held.push(stream);
    }
    let mut extra = TcpStream::connect(lab.address).await.unwrap();
    let mut byte = [0];
    let read = tokio::time::timeout(Duration::from_secs(2), extra.read(&mut byte)).await;
    // Closed at once: end of stream, or a reset.
    assert!(matches!(read.expect("still open"), Ok(0) | Err(_)));
    // A free place works again.
    drop(held);
    tokio::time::sleep(Duration::from_millis(100)).await;
    lab.session().await;
}

#[tokio::test]
async fn every_answer_has_the_security_headers() {
    let lab = Lab::start().await;
    let host = lab.address.to_string();
    let answers = [
        lab.raw("GET /", &[("Host", &host)], "").await,
        lab.raw("GET /none", &[("Host", &host)], "").await,
        lab.raw("GET /", &[("Host", "evil.example")], "").await,
        lab.post(paths::COMMAND, None, "").await,
    ];
    for answer in answers {
        for header in [
            "content-security-policy: default-src 'none';",
            "frame-ancestors 'none'",
            "trusted-types 'none'",
            "x-content-type-options: nosniff",
            "x-frame-options: deny",
            "referrer-policy: no-referrer",
            "cache-control: no-store",
            "cross-origin-opener-policy: same-origin",
            "cross-origin-resource-policy: same-origin",
            "permissions-policy: ",
        ] {
            assert!(answer.head.contains(header), "{header}\n{}", answer.head);
        }
        assert!(!answer.head.contains("set-cookie"));
        for word in ["unsafe-inline", "'unsafe-eval'", "access-control-"] {
            assert!(!answer.head.contains(word), "{word}");
        }
    }
}

#[tokio::test]
async fn active_content_is_only_a_download() {
    let lab = Lab::start().await;
    let session = lab.session().await;
    lab.unlock(&session).await;
    for media in ["svg", "html", "pdf", "crlf"] {
        let answer = lab
            .post(paths::MEDIA, Some(&session), &format!("{media:?}"))
            .await;
        assert_eq!(answer.status, 200);
        assert!(
            answer
                .head
                .contains("content-type: application/octet-stream")
        );
        assert!(answer.head.contains("content-disposition: attachment"));
        assert!(!answer.head.contains("x-bad"));
    }
    let png = lab.post(paths::MEDIA, Some(&session), r#""png""#).await;
    assert!(png.head.contains("content-type: image/png"));
}

#[tokio::test]
async fn sizes_and_names_are_bounded() {
    let lab = Lab::start().await;
    let session = lab.session().await;
    lab.unlock(&session).await;
    let upload = |size| {
        let session = session.clone();
        let lab = &lab;
        async move {
            lab.post(paths::UPLOAD, Some(&session), &"x".repeat(size))
                .await
        }
    };
    assert_eq!(upload(1000).await.status, 200);
    assert_eq!(upload(1001).await.status, 413);
    let big = format!(
        r#"{{"add_friend_by_name":{{"username":"{}"}}}}"#,
        "x".repeat(300_000)
    );
    assert_eq!(
        lab.post(paths::COMMAND, Some(&session), &big).await.status,
        413
    );
    let (host, origin, bearer) = (
        lab.address.to_string(),
        lab.origin(),
        format!("Bearer {session}"),
    );
    for name in ["..%2Fx", "a%5Cb", "%00", "%0A", "%FF", ""] {
        let headers = [
            ("Host", host.as_str()),
            ("Origin", origin.as_str()),
            ("Authorization", bearer.as_str()),
            ("x-tss-file-name", name),
        ];
        let answer = lab.raw("POST /api/upload", &headers, "x").await;
        assert_eq!(answer.status, 400, "{name}");
    }
}

#[tokio::test]
async fn errors_do_not_quote_the_request() {
    let lab = Lab::start().await;
    let session = lab.session().await;
    let answer = lab
        .post(
            paths::COMMAND,
            Some(&session),
            r#"{"unlock":{"passphrase":["my secret"]}}"#,
        )
        .await;
    assert_eq!(answer.status, 400);
    assert_eq!(answer.body, r#"{"code":"bad_request"}"#);
}

mod websocket {
    use super::*;
    use futures_util::{SinkExt as _, StreamExt as _};
    use tokio_tungstenite::connect_async;
    use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest as _};

    type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>;

    async fn connect(lab: &Lab, origin: Option<&str>) -> Option<Socket> {
        let mut request = format!("ws://{}{}", lab.address, paths::EVENTS)
            .into_client_request()
            .unwrap();
        if let Some(origin) = origin {
            request
                .headers_mut()
                .insert("origin", origin.parse().unwrap());
        }
        connect_async(request).await.ok().map(|(socket, _)| socket)
    }

    #[tokio::test]
    async fn websocket_checks_origin() {
        let lab = Lab::start().await;
        for origin in [None, Some("null"), Some("http://evil.example")] {
            assert!(connect(&lab, origin).await.is_none(), "{origin:?}");
        }
    }

    #[tokio::test]
    async fn websocket_checks_the_first_frame() {
        let lab = Lab::start().await;
        let origin = lab.origin();
        for hello in ["", "{}", r#"{"session":"0"}"#] {
            let mut socket = connect(&lab, Some(&origin)).await.unwrap();
            socket.send(Message::text(hello)).await.unwrap();
            let Some(Ok(Message::Close(Some(frame)))) = socket.next().await else {
                panic!("not closed: {hello}");
            };
            assert_eq!(u16::from(frame.code), 4401);
        }
        let mut socket = follow(&lab, &lab.grant().await).await;
        let first = socket.next().await.unwrap().unwrap();
        assert!(first.to_text().unwrap().starts_with(r#"{"status""#));
    }

    /// Opens the stream and checks the proof of the program.
    async fn follow(lab: &Lab, grant: &SessionGrant) -> Socket {
        let mut socket = connect(lab, Some(&lab.origin())).await.unwrap();
        let hello = format!(r#"{{"session":"{}"}}"#, grant.session.expose());
        socket.send(Message::text(hello)).await.unwrap();
        let first = socket.next().await.unwrap().unwrap();
        let welcome: StreamWelcome = serde_json::from_str(first.to_text().unwrap()).unwrap();
        assert_eq!(welcome.proof.expose(), grant.proof.expose());
        socket
    }

    #[tokio::test]
    async fn the_page_learns_that_the_program_stops() {
        let lab = Lab::start().await;
        let mut socket = follow(&lab, &lab.grant().await).await;
        let _status = socket.next().await;
        lab.stop.notify_one();
        let Some(Ok(Message::Close(Some(frame)))) = socket.next().await else {
            panic!("not closed");
        };
        assert_eq!(u16::from(frame.code), close_codes::STOPPED);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn launch_file_is_private_and_deleted() {
    use std::os::unix::fs::PermissionsExt as _;
    let lab = Lab::start().await;
    let dir = tempfile::tempdir().unwrap();
    let file = LaunchFile::create(&lab.launcher, dir.path()).unwrap();
    let path = file.path().to_owned();
    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    // The token is in the fragment, so no request carries it.
    let page = std::fs::read_to_string(&path).unwrap();
    assert!(page.contains(&format!("url={}/#", lab.origin())));
    drop(file);
    assert!(!path.exists());

    // A link left at the same place must not redirect our write.
    let target = dir.path().join("target");
    std::fs::write(&target, "untouched").unwrap();
    std::os::unix::fs::symlink(&target, &path).unwrap();
    let file = LaunchFile::create(&lab.launcher, dir.path()).unwrap();
    assert_eq!(read(&target), "untouched");
    drop(file);
}

#[cfg(unix)]
fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}
