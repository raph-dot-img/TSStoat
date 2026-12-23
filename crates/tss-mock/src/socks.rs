//! SOCKS5 proxy and trap, to prove that a client sends everything through its proxy.

use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};

/// Port that nobody may reach. The simulated server announces it as its own
/// ([`crate::Options::announced_port`]); only the proxy knows where the real server is.
pub struct Trap {
    port: u16,
    visits: Arc<AtomicUsize>,
    tasks: Vec<JoinHandle<()>>,
}

impl Trap {
    /// Listens on IPv4, and on IPv6 where the system has it: `localhost` can be both.
    pub async fn start() -> io::Result<Self> {
        let first = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let port = first.local_addr()?.port();
        let second = TcpListener::bind(("::1", port)).await.ok();
        let visits = Arc::new(AtomicUsize::new(0));
        let tasks = [Some(first), second]
            .into_iter()
            .flatten()
            .map(|listener| {
                let visits = Arc::clone(&visits);
                tokio::spawn(async move {
                    while listener.accept().await.is_ok() {
                        visits.fetch_add(1, Ordering::SeqCst);
                    }
                })
            })
            .collect();
        Ok(Self {
            port,
            visits,
            tasks,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Connections that went around the proxy.
    pub fn visits(&self) -> usize {
        self.visits.load(Ordering::SeqCst)
    }
}

impl Drop for Trap {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

/// What one client asked the proxy for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Visit {
    /// Name of the user, when the client gave one.
    pub user: Option<String>,
    /// `false` when the client resolved the name itself.
    pub by_name: bool,
    pub host: String,
    pub port: u16,
}

/// A proxy that sends each connection to one server, whatever the client asks for. It stops
/// and cuts all its connections when it is dropped.
pub struct SocksProxy {
    address: SocketAddr,
    visits: Arc<Mutex<Vec<Visit>>>,
    task: JoinHandle<()>,
}

fn lock(visits: &Mutex<Vec<Visit>>) -> MutexGuard<'_, Vec<Visit>> {
    visits.lock().unwrap_or_else(PoisonError::into_inner)
}

impl SocksProxy {
    /// `port` 0 takes a free one.
    pub async fn start(port: u16, server: SocketAddr) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
        let address = listener.local_addr()?;
        let visits = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&visits);
        let task = tokio::spawn(async move {
            // The connections stop with this task.
            let mut connections = JoinSet::new();
            while let Ok((client, _)) = listener.accept().await {
                let seen = Arc::clone(&seen);
                connections.spawn(async move {
                    let _ = serve(client, server, &seen).await;
                });
            }
        });
        Ok(Self {
            address,
            visits,
            task,
        })
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    pub fn visits(&self) -> Vec<Visit> {
        lock(&self.visits).clone()
    }

    /// Cuts everything, and waits until the port is free.
    pub async fn stop(mut self) {
        self.task.abort();
        let _ = (&mut self.task).await;
    }
}

impl Drop for SocksProxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn refused() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

async fn text(client: &mut TcpStream) -> io::Result<String> {
    let mut bytes = vec![0; client.read_u8().await?.into()];
    client.read_exact(&mut bytes).await?;
    String::from_utf8(bytes).map_err(|_| refused())
}

/// RFC 1928, and RFC 1929 for the name. Like Tor, it accepts any name.
async fn serve(
    mut client: TcpStream,
    server: SocketAddr,
    visits: &Mutex<Vec<Visit>>,
) -> io::Result<()> {
    if client.read_u8().await? != 5 {
        return Err(refused());
    }
    let mut methods = vec![0; client.read_u8().await?.into()];
    client.read_exact(&mut methods).await?;
    let user = if methods.contains(&2) {
        client.write_all(&[5, 2]).await?;
        client.read_u8().await?;
        let user = text(&mut client).await?;
        text(&mut client).await?;
        client.write_all(&[1, 0]).await?;
        Some(user)
    } else {
        client.write_all(&[5, 0]).await?;
        None
    };
    let mut head = [0; 4];
    client.read_exact(&mut head).await?;
    let (by_name, host) = match head {
        [5, 1, _, 1] => (false, Ipv4Addr::from(client.read_u32().await?).to_string()),
        [5, 1, _, 3] => (true, text(&mut client).await?),
        _ => return Err(refused()),
    };
    let port = client.read_u16().await?;
    lock(visits).push(Visit {
        user,
        by_name,
        host,
        port,
    });
    let mut server = TcpStream::connect(server).await?;
    client.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
    copy_bidirectional(&mut client, &mut server).await?;
    Ok(())
}
