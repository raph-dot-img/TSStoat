//! Raw bytes to the real local server, as any program of the machine can send
//! them. A panic in a task of the server stops the run too.
#![no_main]

use libfuzzer_sys::fuzz_target;
use socket2::{Domain, Socket, Type};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tss_ipc::{
    ApiError, Command, ErrorCode, Event, FileMetadata, MediaRef, Reply, UploadId, UploadReceipt,
};
use tss_web::{Backend, EventStream, LocalServer, MediaBody, Upload};

/// The server gives up before this time, whatever it receives.
const PATIENCE: Duration = Duration::from_secs(15);

#[derive(Default)]
struct Counter(AtomicUsize);

impl Counter {
    fn count(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

impl Backend for Counter {
    async fn dispatch(&self, _: Command) -> Result<Reply, ApiError> {
        self.count();
        Ok(Reply::Done)
    }

    fn is_unlocked(&self) -> bool {
        true
    }

    fn events(&self) -> EventStream {
        self.count();
        Box::pin(tokio_stream::iter([Event::Resync]))
    }

    fn upload_limit(&self) -> usize {
        1_000
    }

    async fn upload(&self, upload: Upload) -> Result<UploadReceipt, ApiError> {
        self.count();
        assert!(upload.bytes.len() <= 1_000);
        assert!(!upload.name.contains(['/', '\\', '\0']));
        Ok(UploadReceipt {
            id: UploadId::new("u1").expect("valid"),
            metadata: FileMetadata::NotApplicable,
        })
    }

    async fn media(&self, media: MediaRef) -> Result<MediaBody, ApiError> {
        self.count();
        if media.as_str().len() > 40 {
            return Err(ErrorCode::NotFound.into());
        }
        Ok(MediaBody {
            mime: media.as_str().to_owned(),
            bytes: b"<script>"[..].into(),
        })
    }
}

struct Lab {
    _runtime: tokio::runtime::Runtime,
    address: SocketAddr,
    backend: Arc<Counter>,
    token: String,
}

fn lab() -> &'static Lab {
    static LAB: OnceLock<Lab> = OnceLock::new();
    LAB.get_or_init(|| {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("runtime");
        let server = runtime.block_on(LocalServer::bind(0)).expect("bind");
        let backend = Arc::new(Counter::default());
        let address = server.address();
        let url = server.launcher().one_time_url().expect("url");
        runtime.spawn(server.serve(Arc::clone(&backend), std::future::pending()));
        let body = format!(
            "{{\"bootstrap\":\"{}\"}}",
            url.rsplit(['#', '=']).next().expect("token")
        );
        let request = format!(
            "POST /api/session HTTP/1.1\r\nHost: {address}\r\nOrigin: http://{address}\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let answer = talk(address, request.as_bytes());
        let answer = String::from_utf8(answer).expect("text");
        let token = answer
            .split("\"session\":\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .unwrap_or_else(|| panic!("no session: {answer}"));
        Lab {
            _runtime: runtime,
            address,
            backend,
            token: token.to_owned(),
        }
    })
}

fn connect(server: SocketAddr) -> TcpStream {
    // Another source address each time: closed connections keep their port busy.
    static TURN: AtomicU32 = AtomicU32::new(0);
    loop {
        let turn = TURN.fetch_add(1, Ordering::Relaxed).to_be_bytes();
        let source = Ipv4Addr::new(127, 1 + turn[1] % 250, turn[2], 1 + turn[3] % 250);
        let socket = Socket::new(Domain::IPV4, Type::STREAM, None).expect("socket");
        socket
            .bind(&SocketAddr::from((source, 0)).into())
            .expect("source");
        match socket.connect(&server.into()) {
            Ok(()) => return socket.into(),
            // The timer of libFuzzer sends a signal each second.
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => panic!("connect: {error}"),
        }
    }
}

/// Sends everything, closes this side, and reads up to the end.
fn talk(server: SocketAddr, bytes: &[u8]) -> Vec<u8> {
    let mut stream = connect(server);
    stream.set_read_timeout(Some(PATIENCE)).expect("timeout");
    // The server can close before it has read everything.
    let _ = stream.write_all(bytes);
    let _ = stream.shutdown(Shutdown::Write);
    let mut answer = Vec::new();
    if let Err(error) = stream.read_to_end(&mut answer) {
        assert!(
            error.kind() == std::io::ErrorKind::ConnectionReset,
            "the server holds the connection: {error}"
        );
    }
    answer
}

fn replace(text: &[u8], name: &[u8], value: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text;
    while let Some(first) = rest.first() {
        if rest.starts_with(name) {
            out.extend_from_slice(value);
            rest = &rest[name.len()..];
        } else {
            out.push(*first);
            rest = &rest[1..];
        }
    }
    out
}

fuzz_target!(|data: &[u8]| {
    let lab = lab();
    let Some((mode, data)) = data.split_first() else {
        return;
    };
    let host = lab.address.to_string();
    // `@H` is the real address, and `@T` the session token.
    let mut bytes = replace(data, b"@H", host.as_bytes());
    let has_token = mode & 1 == 1;
    if has_token {
        bytes = replace(&bytes, b"@T", lab.token.as_bytes());
    }
    if mode & 2 == 2 {
        // Frames of an event stream, after a correct opening.
        let mut opening = format!(
            "GET /api/events HTTP/1.1\r\nHost: {host}\r\nOrigin: http://{host}\r\n\
             Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
        )
        .into_bytes();
        if has_token {
            // A mask of zeros leaves the text as it is.
            let hello = format!("{{\"session\":\"{}\"}}", lab.token);
            opening.extend([0x81, 0x80 | hello.len() as u8, 0, 0, 0, 0]);
            opening.extend(hello.bytes());
        }
        opening.extend(bytes);
        bytes = opening;
    }
    let before = lab.backend.0.load(Ordering::SeqCst);
    let answer = talk(lab.address, &bytes);
    if !has_token {
        let after = lab.backend.0.load(Ordering::SeqCst);
        assert_eq!(before, after, "the program worked without a token");
    }
    let text = String::from_utf8_lossy(&answer).to_ascii_lowercase();
    assert!(!text.contains("access-control-allow"));
    // hyper refuses broken requests before our code: this answer has no body.
    if let Some((head, _)) = text.split_once("\r\n\r\n") {
        assert!(
            head.contains("content-security-policy") || head.contains("content-length: 0"),
            "{head}"
        );
    }
});
