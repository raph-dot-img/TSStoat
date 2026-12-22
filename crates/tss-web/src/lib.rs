//! Local HTTP server of TSStoat.
//!
//! One layer ([`guard`]) checks `Host`, `Origin` and `Sec-Fetch-Site` and adds
//! the security headers for every route. The handlers then check the token.
#![forbid(unsafe_code)]

mod access;
mod assets;
mod backend;
mod guard;
mod launch;
mod routes;
mod serve;
mod throttle;

pub use access::BOOTSTRAP_LIFETIME;
pub use backend::{Backend, EventStream, MediaBody, Upload};
pub use guard::CONTENT_SECURITY_POLICY;
pub use launch::LaunchFile;
pub use throttle::Throttle;

use access::Access;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use tokio::net::TcpListener;
use zeroize::Zeroizing;

/// A server that listens on `127.0.0.1`. There is no way to choose another
/// address.
pub struct LocalServer {
    listener: TcpListener,
    address: SocketAddr,
    access: Arc<Access>,
}

impl LocalServer {
    /// `port` 0 asks the system for a free port.
    pub async fn bind(port: u16) -> std::io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
        let address = listener.local_addr()?;
        Ok(Self {
            listener,
            address,
            access: Arc::new(Access::default()),
        })
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Handle that creates launch addresses while the server runs.
    pub fn launcher(&self) -> Launcher {
        Launcher {
            origin: format!("http://{}", self.address),
            access: Arc::clone(&self.access),
        }
    }

    /// Serves until `stop` ends. It then returns within a few seconds, whatever
    /// the other sides do.
    pub async fn serve<B: Backend>(
        self,
        backend: Arc<B>,
        stop: impl Future<Output = ()> + Send + 'static,
    ) -> std::io::Result<()> {
        let (stopping, stopped) = tokio::sync::watch::channel(false);
        let app = routes::router(backend, self.access, self.address, stopped);
        serve::serve(self.listener, app, stop, stopping).await;
        Ok(())
    }
}

#[derive(Clone)]
pub struct Launcher {
    origin: String,
    access: Arc<Access>,
}

impl Launcher {
    /// `true` while the last one-time address can still be used. The launch file
    /// has no more use after that.
    pub fn is_waiting(&self) -> bool {
        self.access.is_waiting()
    }

    /// Creates a new one-time address, valid for [`BOOTSTRAP_LIFETIME`]. It
    /// replaces the previous one. Never put it in process arguments.
    pub fn one_time_url(&self) -> Result<Zeroizing<String>, getrandom::Error> {
        let token = self.access.new_bootstrap()?;
        Ok(Zeroizing::new(format!("{}/#{}", self.origin, *token)))
    }
}
