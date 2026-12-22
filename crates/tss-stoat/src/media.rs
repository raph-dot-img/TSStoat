//! Files: avatars, images, attachments and link previews.
//!
//! Reads go without the session token: the file server does not need it. An answer is raw data
//! from a hostile source, and its announced type is only a claim.

use std::time::SystemTime;

use bytes::Bytes;
use futures_util::stream;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use reqwest::multipart::{Form, Part};
use serde::Deserialize;
use tokio::sync::watch;
use url::Url;

use crate::action::HumanAction;
use crate::api::Client;
use crate::error::{Error, Result};
use crate::http::{Http, Policy, secret_header};
use crate::ids::{FileId, Id};
use crate::instance::Instance;
use crate::model::{File, FileTag};
use crate::routes::Route;
use std::sync::Arc;

/// A downloaded file.
#[derive(Clone, PartialEq, Eq)]
pub struct Media {
    /// Type that the server announces. Never give it to a browser without a check.
    pub content_type: Option<String>,
    pub bytes: Bytes,
}

impl std::fmt::Debug for Media {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Media({} bytes)", self.bytes.len())
    }
}

/// A file to publish. The server reads the name and the bytes.
#[derive(Clone)]
pub struct Upload {
    pub name: String,
    pub bytes: Bytes,
}

/// Bytes of a form around the file: headers, name and boundaries.
const FORM_MARGIN: u64 = 4096;
const CHUNK: usize = 64 * 1024;
const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

#[derive(Clone)]
pub struct MediaClient {
    http: Http,
    instance: Arc<Instance>,
}

fn join(base: &Url, segments: &[&str]) -> Url {
    let mut url = base.clone();
    let mut path = base.path().trim_end_matches('/').to_owned();
    for segment in segments {
        path.push('/');
        path.extend(utf8_percent_encode(segment, SEGMENT));
    }
    url.set_path(&path);
    url
}

/// Last part of the address in a redirect. The rest of the address is not used.
fn redirect_name(location: &[u8]) -> Option<String> {
    let location = std::str::from_utf8(location).ok()?;
    let path = location.split(['?', '#']).next()?;
    let name = percent_decode_str(path.rsplit('/').next()?)
        .decode_utf8()
        .ok()?
        .into_owned();
    let valid = !matches!(&*name, "" | "." | "..")
        && !name.contains(['/', '\\'])
        && !name.contains(char::is_control);
    valid.then_some(name)
}

impl MediaClient {
    pub(crate) fn new(http: Http, instance: Arc<Instance>) -> Self {
        Self { http, instance }
    }

    fn files(&self) -> Result<&Url> {
        self.instance
            .files
            .as_ref()
            .ok_or(Error::Unsupported("files"))
    }

    async fn get(&self, url: &Url, limit: u64) -> Result<Media> {
        let policy = Policy {
            bucket: "files",
            is_write: false,
            max_bytes: limit,
            redirects: false,
        };
        let answer = self.http.send(policy, || self.request(url)).await?;
        Ok(Media {
            content_type: answer.content_type,
            bytes: answer.body,
        })
    }

    fn request(&self, url: &Url) -> reqwest::RequestBuilder {
        self.http
            .client()
            .get(url.clone())
            .timeout(self.http.config.transfer_timeout)
    }

    /// Reads a small version of an image, or the original when no small version exists.
    pub async fn preview(&self, tag: &FileTag, id: &FileId, limit: u64) -> Result<Media> {
        let url = join(self.files()?, &[tag.as_str(), id.as_str()]);
        let policy = Policy {
            bucket: "files",
            is_write: false,
            max_bytes: limit,
            redirects: true,
        };
        let answer = self.http.send(policy, || self.request(&url)).await?;
        let Some(location) = answer.location else {
            return Ok(Media {
                content_type: answer.content_type,
                bytes: answer.body,
            });
        };
        // The address is built again here, so the redirect cannot leave the file server.
        let name = redirect_name(&location).ok_or(Error::InvalidResponse("redirect"))?;
        self.get(
            &join(self.files()?, &[tag.as_str(), id.as_str(), &name]),
            limit,
        )
        .await
    }

    /// Reads a file as it was published.
    pub async fn original(&self, file: &File, limit: u64) -> Result<Media> {
        let url = join(
            self.files()?,
            &[file.tag.as_str(), file.id.as_str(), file.filename.as_str()],
        );
        self.get(&url, limit).await
    }

    /// Avatar of a user who has none.
    pub async fn default_avatar(&self, user: &Id, limit: u64) -> Result<Media> {
        let path = Route::DefaultAvatar.path(&[user.as_str()])?;
        let base = self.instance.api.as_str().trim_end_matches('/');
        let url = Url::parse(&format!("{base}{path}")).map_err(|_| Error::InvalidUrl("avatar"))?;
        self.get(&url, limit).await
    }

    /// Reads an image of a link preview through the proxy of the instance, so that the site of
    /// the link never sees the address of the user.
    pub async fn proxied(&self, address: &str, limit: u64) -> Result<Media> {
        let proxy = self
            .instance
            .proxy
            .as_ref()
            .ok_or(Error::Unsupported("link previews"))?;
        let mut url = join(proxy, &["proxy"]);
        url.query_pairs_mut().append_pair("url", address);
        self.get(&url, limit).await
    }
}

impl Client {
    /// Publishes a file and returns its identifier, for one later call such as `send_message`.
    ///
    /// `progress` receives the number of bytes given to the network. To cancel, drop the future.
    pub async fn upload_file(
        &self,
        tag: &FileTag,
        upload: &Upload,
        progress: Option<&watch::Sender<u64>>,
        _action: &HumanAction,
    ) -> Result<FileId> {
        #[derive(Deserialize)]
        struct Uploaded {
            id: FileId,
        }
        let instance = self.instance();
        let files = instance.files.as_ref().ok_or(Error::Unsupported("files"))?;
        let size = upload.bytes.len() as u64;
        if size == 0 {
            return Err(Error::InvalidRequest("empty file"));
        }
        let account = instance
            .limits
            .for_account(self.user_id(), SystemTime::now());
        let limit = account
            .file_sizes
            .get(tag.as_str())
            .copied()
            .unwrap_or(u64::MAX)
            .min(instance.limits.body_size.saturating_sub(FORM_MARGIN));
        if size > limit {
            return Err(Error::FileTooLarge { size, limit });
        }
        let url = join(files, &[tag.as_str()]);
        let token = secret_header(self.token())?;
        let http = self.http();
        let policy = Policy {
            bucket: "files/upload",
            is_write: true,
            max_bytes: http.config.max_response_bytes,
            redirects: false,
        };
        let answer = http
            .send(policy, || {
                let part =
                    Part::stream_with_length(body(upload.bytes.clone(), progress.cloned()), size)
                        .file_name(upload.name.clone());
                http.client()
                    .post(url.clone())
                    .header("x-session-token", token.clone())
                    .timeout(http.config.transfer_timeout)
                    .multipart(Form::new().part("file", part))
            })
            .await?;
        let uploaded: Uploaded =
            serde_json::from_slice(&answer.body).map_err(|_| Error::InvalidResponse("upload"))?;
        Ok(uploaded.id)
    }
}

/// Cuts the file into pieces and reports each piece when the network takes it.
fn body(bytes: Bytes, progress: Option<watch::Sender<u64>>) -> reqwest::Body {
    let pieces = stream::unfold(
        (bytes, 0u64, progress),
        |(mut rest, sent, progress)| async move {
            if rest.is_empty() {
                return None;
            }
            let piece = rest.split_to(CHUNK.min(rest.len()));
            let sent = sent + piece.len() as u64;
            if let Some(progress) = &progress {
                progress.send_replace(sent);
            }
            Some((
                Ok::<_, std::convert::Infallible>(piece),
                (rest, sent, progress),
            ))
        },
    );
    reqwest::Body::wrap_stream(pieces)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn i6_a_redirect_cannot_leave_the_file_server() {
        let base = Url::parse("https://files.example/autumn/").unwrap();
        for (location, expected) in [
            (
                "/avatars/x/a%20b.gif",
                "https://files.example/autumn/avatars/x/a%20b.gif",
            ),
            (
                "https://evil.example/c.gif?d",
                "https://files.example/autumn/avatars/x/c.gif",
            ),
            (
                "//evil.example/é",
                "https://files.example/autumn/avatars/x/%C3%A9",
            ),
        ] {
            let name = redirect_name(location.as_bytes()).unwrap();
            assert_eq!(join(&base, &["avatars", "x", &name]).as_str(), expected);
        }
        for bad in ["", "/", "/a/..", "/a/%2e%2e", "/a/b%2Fc", "/a/b%0Ac"] {
            assert_eq!(redirect_name(bad.as_bytes()), None, "{bad}");
        }
    }
}
