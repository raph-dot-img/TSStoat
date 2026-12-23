//! Route of the traffic through Tor or another SOCKS5 proxy (ADR 0101).
//!
//! With a proxy, the program itself never looks up a name and never connects to anything but the
//! proxy. No code path goes back to a direct connection.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::client::legacy::connect::proxy::SocksV5;
use reqwest::Url;
use tokio::net::TcpStream;
use tower_service::Service as _;

use crate::error::{Error, Result};

/// Where the program finds the proxy, and how Tor separates its connections.
#[derive(Clone, PartialEq, Eq)]
pub struct Proxy {
    address: SocketAddr,
    /// Tor puts connections with different names on different circuits. This is not a secret of
    /// the user: Tor accepts any value.
    isolation: Option<Arc<str>>,
}

impl fmt::Debug for Proxy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Proxy")
            .field("address", &self.address)
            .finish_non_exhaustive()
    }
}

impl Proxy {
    /// Address of the Tor service. Tor Browser uses the port 9150.
    pub const TOR: &'static str = "127.0.0.1:9050";

    /// Each call gives a new name, so another profile or another sign-in uses other circuits.
    pub fn tor(address: &str) -> Result<Self> {
        let mut name = [0u8; 16];
        getrandom::fill(&mut name).map_err(|_| Error::InvalidRequest("random number"))?;
        let name: String = name.iter().map(|byte| format!("{byte:02x}")).collect();
        Ok(Self {
            address: parse(address)?,
            isolation: Some(name.into()),
        })
    }

    /// A SOCKS5 proxy without authentication.
    pub fn socks5(address: &str) -> Result<Self> {
        Ok(Self {
            address: parse(address)?,
            isolation: None,
        })
    }

    pub(crate) fn is_tor(&self) -> bool {
        self.isolation.is_some()
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// `h` means that the proxy resolves the names.
    pub(crate) fn for_http(&self) -> Result<reqwest::Proxy> {
        let proxy =
            reqwest::Proxy::all(format!("socks5h://{}", self.address)).map_err(|_| Error::Proxy)?;
        Ok(match &self.isolation {
            Some(name) => proxy.basic_auth(name, name),
            None => proxy,
        })
    }

    /// Opens a connection to the host of `url`, through the proxy.
    pub(crate) async fn connect(&self, url: &Url) -> Result<TcpStream> {
        let host = url.host_str().ok_or(Error::Proxy)?;
        let port = url.port_or_known_default().ok_or(Error::Proxy)?;
        let target = format!("https://{host}:{port}")
            .parse()
            .map_err(|_| Error::Proxy)?;
        let proxy = format!("socks5h://{}", self.address)
            .parse()
            .map_err(|_| Error::Proxy)?;
        let mut tcp = HttpConnector::new();
        tcp.enforce_http(false);
        let mut socks = SocksV5::new(proxy, tcp);
        if let Some(name) = &self.isolation {
            socks = socks.with_auth(name.to_string(), name.to_string());
        }
        let stream = socks.call(target).await.map_err(|_| Error::Proxy)?;
        Ok(stream.into_inner())
    }
}

/// Accepts an IP address and a port only. The name of a proxy would need a DNS question outside
/// of the proxy. `localhost` is known without a question.
fn parse(text: &str) -> Result<SocketAddr> {
    let refused = Error::InvalidUrl("the proxy needs an IP address and a port");
    let text = text.trim();
    let address = match text.strip_prefix("localhost:") {
        Some(port) => port
            .parse()
            .ok()
            .map(|port| SocketAddr::new(Ipv4Addr::LOCALHOST.into(), port)),
        None => text.parse().ok(),
    };
    match address {
        Some(address) if address.port() != 0 && is_usable(address) => Ok(address),
        _ => Err(refused),
    }
}

fn is_usable(address: SocketAddr) -> bool {
    let ip = address.ip();
    // A scope such as `%3` has no place in the address of a proxy.
    let has_scope = matches!(address, SocketAddr::V6(v6) if v6.scope_id() != 0);
    !has_scope
        && !ip.is_unspecified()
        && !ip.is_multicast()
        && ip != IpAddr::V4(Ipv4Addr::BROADCAST)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_ip_address_and_a_port_are_accepted() {
        for good in [
            Proxy::TOR,
            " 127.0.0.1:9150 ",
            "localhost:9050",
            "[::1]:9050",
        ] {
            assert!(Proxy::tor(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "127.0.0.1",
            "127.0.0.1:0",
            "0.0.0.0:9050",
            "[fe80::1%3]:9050",
            "proxy.example.org:9050",
            "localhost.example.org:9050",
            "socks5://127.0.0.1:9050",
            "user:password@127.0.0.1:9050",
        ] {
            assert!(Proxy::tor(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn each_route_through_tor_has_its_own_name() {
        let [one, two] = [(), ()].map(|()| Proxy::tor(Proxy::TOR).unwrap());
        assert_ne!(one, two);
        assert!(!format!("{one:?}").contains(&*one.isolation.unwrap()));
    }
}
