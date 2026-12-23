use std::sync::Arc;

use rustls_platform_verifier::BuilderVerifierExt;

use crate::error::{Error, Result};

/// TLS settings shared by HTTP and WebSocket: certificate store of the system, and hybrid
/// post-quantum key exchange first.
///
/// On Windows and macOS, the verifier of the system can ask the network if a certificate is
/// revoked, or for a missing one. These questions do not use our proxy and they name the site.
/// `behind_proxy` therefore checks the certificates in the program, without any question.
pub fn client_config(alpn: &[&[u8]], behind_proxy: bool) -> Result<rustls::ClientConfig> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let builder = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|_| Error::Tls)?;
    let mut config = if behind_proxy {
        builder.with_root_certificates(offline_roots())
    } else {
        builder.with_platform_verifier().map_err(|_| Error::Tls)?
    }
    .with_no_client_auth();
    config.alpn_protocols = alpn.iter().map(|name| name.to_vec()).collect();
    Ok(config)
}

/// Authorities of the system and of Mozilla. Windows downloads its own list little by little, so
/// the list of the system alone can miss the authority of an instance.
fn offline_roots() -> rustls::RootCertStore {
    let mut roots = rustls::RootCertStore::empty();
    roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    roots.add_parsable_certificates(webpki_root_certs::TLS_SERVER_ROOT_CERTS.iter().cloned());
    roots
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn post_quantum_key_exchange_comes_first() {
        for behind_proxy in [false, true] {
            let config = client_config(&[], behind_proxy).unwrap();
            assert_eq!(
                config.crypto_provider().kx_groups[0].name(),
                rustls::NamedGroup::X25519MLKEM768
            );
        }
    }
}
