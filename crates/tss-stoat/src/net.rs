//! Name resolution. The instance chooses the address of its event and file servers, so a hostile
//! one could point them at the private network of the user.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use url::{Host, Url};

use crate::error::{Error, Result};
use crate::instance::ApiUrl;

/// Refuses private addresses, except when the API that the user chose is itself on a private
/// network.
#[derive(Clone)]
pub(crate) struct Resolver {
    api: Arc<str>,
    api_is_private_literal: bool,
}

#[derive(Debug, thiserror::Error)]
#[error("name resolution failed or private address refused")]
struct Refused;

impl Resolver {
    pub(crate) fn new(api: &ApiUrl) -> Self {
        let host = api.url().host();
        Self {
            api: api.url().host_str().unwrap_or_default().into(),
            api_is_private_literal: host.as_ref().and_then(literal).is_some_and(is_private),
        }
    }

    /// Checks an address that needs no name resolution. Names are checked when they are resolved.
    pub(crate) fn check(&self, url: &Url) -> Result<()> {
        match url.host().as_ref().and_then(literal) {
            Some(ip) if is_private(ip) && !self.api_is_private_literal => Err(Error::InvalidUrl(
                "the instance points at a private address",
            )),
            _ => Ok(()),
        }
    }

    pub(crate) async fn resolve(&self, host: &str, port: u16) -> std::io::Result<Vec<SocketAddr>> {
        let mut addresses: Vec<SocketAddr> = tokio::net::lookup_host((host, port)).await?.collect();
        if host != &*self.api
            && !self.api_is_private_literal
            && addresses.iter().any(|address| is_private(address.ip()))
        {
            let api_is_private = tokio::net::lookup_host((&*self.api, port))
                .await?
                .any(|address| is_private(address.ip()));
            if !api_is_private {
                addresses.retain(|address| !is_private(address.ip()));
            }
        }
        if addresses.is_empty() {
            Err(std::io::Error::other(Refused))
        } else {
            Ok(addresses)
        }
    }
}

impl Resolve for Resolver {
    fn resolve(&self, name: Name) -> Resolving {
        let resolver = self.clone();
        Box::pin(async move {
            // reqwest replaces the port with the one of the URL.
            let addresses = Resolver::resolve(&resolver, name.as_str(), 0).await?;
            Ok(Box::new(addresses.into_iter()) as Addrs)
        })
    }
}

fn literal(host: &Host<&str>) -> Option<IpAddr> {
    match host {
        Host::Domain(_) => None,
        Host::Ipv4(ip) => Some((*ip).into()),
        Host::Ipv6(ip) => Some((*ip).into()),
    }
}

/// `true` for every address that is not on the public Internet.
fn is_private(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_multicast()
                || ip.is_broadcast()
                || a == 0
                || a >= 240
                // Carrier-grade NAT and benchmark networks.
                || (a == 100 && (64..128).contains(&b))
                || (a == 198 && (b == 18 || b == 19))
        }
        IpAddr::V6(ip) => {
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_multicast()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
                // NAT64 and 6to4 carry an IPv4 address that could be private.
                || matches!(ip.segments(), [0x64, 0xff9b, ..] | [0x2002, ..])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn i6_private_addresses_are_recognised() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "::",
            "fc00::1",
            "fe80::1",
            "::ffff:192.168.1.1",
            "64:ff9b::c0a8:101",
            "2002:c0a8:101::",
        ] {
            assert!(is_private(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["1.1.1.1", "8.8.8.8", "2606:4700:4700::1111"] {
            assert!(!is_private(ip.parse().unwrap()), "{ip}");
        }
    }

    #[tokio::test]
    async fn i6_a_public_instance_cannot_point_at_the_local_network() {
        let public = Resolver::new(&ApiUrl::parse("https://93.184.215.14").unwrap());
        assert!(
            public
                .check(&Url::parse("https://192.168.1.1/x").unwrap())
                .is_err()
        );
        assert!(Resolver::resolve(&public, "localhost", 443).await.is_err());
        let private = Resolver::new(&ApiUrl::parse("https://192.168.1.2").unwrap());
        assert!(
            private
                .check(&Url::parse("https://192.168.1.1/x").unwrap())
                .is_ok()
        );
        assert!(Resolver::resolve(&private, "localhost", 443).await.is_ok());
    }
}
