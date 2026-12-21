use std::collections::HashMap;
use std::fmt;
use std::time::{Duration, SystemTime};

use serde::Deserialize;
use url::{Host, Url};

use crate::error::{Error, Result};
use crate::ids::Id;

/// `true` for `localhost` and the loopback addresses.
#[cfg(feature = "insecure-loopback")]
fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(name)) => name == "localhost",
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// Accepts `secure` (https or wss). A test build also accepts `plain`, on loopback only.
fn check_url(text: &str, secure: &str, plain: &str) -> Result<Url> {
    let url = Url::parse(text).map_err(|_| Error::InvalidUrl("not a URL"))?;
    let allowed = url.scheme() == secure || {
        #[cfg(feature = "insecure-loopback")]
        {
            url.scheme() == plain && is_loopback(&url)
        }
        #[cfg(not(feature = "insecure-loopback"))]
        {
            let _ = plain;
            false
        }
    };
    if !allowed {
        return Err(Error::InvalidUrl(
            "an encrypted connection (HTTPS) is required",
        ));
    }
    if !matches!(url.host(), Some(Host::Domain(name)) if !name.is_empty())
        && !matches!(url.host(), Some(Host::Ipv4(_) | Host::Ipv6(_)))
    {
        return Err(Error::InvalidUrl("no host"));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Error::InvalidUrl("credentials in the address"));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(Error::InvalidUrl("unexpected query or fragment"));
    }
    Ok(url)
}

/// Checked address of the API of an instance.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiUrl(Url);

impl ApiUrl {
    /// The official instance. It is the only address in the code.
    pub const OFFICIAL: &'static str = "https://api.stoat.chat";

    pub fn parse(text: &str) -> Result<Self> {
        check_url(text.trim(), "https", "http").map(Self)
    }

    /// Host and port. It identifies the instance in signed data.
    pub fn authority(&self) -> &str {
        self.0.authority()
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    pub(crate) fn url(&self) -> &Url {
        &self.0
    }
}

impl fmt::Debug for ApiUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ApiUrl({})", self.0)
    }
}

#[derive(Deserialize)]
struct RawConfig {
    /// Recent servers send both names. Older ones send `revolt` only.
    stoat: Option<String>,
    revolt: Option<String>,
    features: RawFeatures,
    ws: String,
}

#[derive(Deserialize)]
struct RawFeatures {
    autumn: RawService,
    january: RawService,
    limits: RawLimits,
}

#[derive(Deserialize)]
struct RawService {
    enabled: bool,
    url: String,
}

#[derive(Deserialize)]
struct RawLimits {
    global: RawGlobal,
    new_user: RawUserLimits,
    default: RawUserLimits,
}

#[derive(Deserialize)]
struct RawGlobal {
    group_size: i64,
    message_replies: i64,
    message_reactions: i64,
    body_limit_size: i64,
    #[serde(default)]
    new_user_hours: i64,
}

#[derive(Deserialize)]
struct RawUserLimits {
    message_length: i64,
    message_attachments: i64,
    file_upload_size_limits: HashMap<String, u64>,
}

/// Limits of one class of accounts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserLimits {
    /// Maximum size of a message, in **bytes of UTF-8**, not in characters.
    pub message_length: usize,
    pub message_attachments: usize,
    /// Maximum file size in bytes, for each file category.
    pub file_sizes: HashMap<String, u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    pub group_size: usize,
    pub message_replies: usize,
    pub message_reactions: usize,
    /// Maximum size of a whole upload request, form included.
    pub body_size: u64,
    new_user_age: Duration,
    new_user: UserLimits,
    default: UserLimits,
}

fn positive(value: i64) -> usize {
    usize::try_from(value).unwrap_or(0)
}

impl From<RawUserLimits> for UserLimits {
    fn from(raw: RawUserLimits) -> Self {
        Self {
            message_length: positive(raw.message_length),
            message_attachments: positive(raw.message_attachments),
            file_sizes: raw.file_upload_size_limits,
        }
    }
}

impl Limits {
    /// Limits of an account. A recent account has the lower ones.
    pub fn for_account(&self, account: &Id, now: SystemTime) -> &UserLimits {
        let age = now.duration_since(account.created_at()).unwrap_or_default();
        if age <= self.new_user_age {
            &self.new_user
        } else {
            &self.default
        }
    }
}

/// What an instance announces about itself.
#[derive(Debug, Clone)]
pub struct Instance {
    pub api: ApiUrl,
    /// Version of the server, letters, digits, dots and dashes only.
    pub version: String,
    pub limits: Limits,
    pub(crate) events: Url,
    pub(crate) files: Option<Url>,
    pub(crate) proxy: Option<Url>,
}

impl Instance {
    pub(crate) fn from_json(api: ApiUrl, body: &[u8]) -> Result<Self> {
        let raw: RawConfig = serde_json::from_slice(body)
            .map_err(|_| Error::InvalidResponse("instance configuration"))?;
        let service = |service: RawService| -> Result<Option<Url>> {
            if service.enabled {
                check_url(&service.url, "https", "http").map(Some)
            } else {
                Ok(None)
            }
        };
        Ok(Self {
            api,
            version: raw
                .stoat
                .or(raw.revolt)
                .unwrap_or_default()
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
                .take(32)
                .collect(),
            events: check_url(&raw.ws, "wss", "ws")?,
            files: service(raw.features.autumn)?,
            proxy: service(raw.features.january)?,
            limits: Limits {
                group_size: positive(raw.features.limits.global.group_size),
                message_replies: positive(raw.features.limits.global.message_replies),
                message_reactions: positive(raw.features.limits.global.message_reactions),
                body_size: positive(raw.features.limits.global.body_limit_size) as u64,
                new_user_age: Duration::from_secs(
                    positive(raw.features.limits.global.new_user_hours).min(24 * 365) as u64 * 3600,
                ),
                new_user: raw.features.limits.new_user.into(),
                default: raw.features.limits.default.into(),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_encrypted_addresses_are_accepted() {
        assert!(ApiUrl::parse(ApiUrl::OFFICIAL).is_ok());
        assert!(ApiUrl::parse("https://chat.example.org/api").is_ok());
        for bad in [
            "http://chat.example.org",
            "http://192.168.1.2",
            "http://localhost.example.org",
            "ftp://example.org",
            "https://user:pass@example.org",
            "https://example.org/?a=b",
            "https://example.org/#x",
            "javascript:alert(1)",
            "example.org",
        ] {
            assert!(ApiUrl::parse(bad).is_err(), "{bad}");
        }
    }
}
