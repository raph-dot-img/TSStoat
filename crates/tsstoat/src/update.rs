//! `tsstoat update check`: manual search for a new version.
//!
//! This is the only code of the program that contacts something else than the chosen instance
//! (I10), and only because the user typed the command.

use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};

use reqwest::header::LOCATION;
use reqwest::{Client, Response, Url};

use crate::cli::Route;
use crate::release::{self, Release, Version};
use crate::texts::{Texts, texts};
use tss_stoat::Proxy;

/// Page of the releases. The only address of this module.
const RELEASES: &str = "https://github.com/raph-dot-img/TSStoat/releases";
/// Hosts of the redirects of GitHub.
const HOSTS: [&str; 3] = [
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];
const MAX_PROGRAM: u64 = 256 * 1024 * 1024;
const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(600);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("no version is published yet, or the page of the releases is not public")]
    NoRelease,
    #[error("the download failed")]
    Download,
    #[error("the proxy needs an IP address and a port, for example 127.0.0.1:9050")]
    ProxyAddress,
    #[error("the server redirects to an unexpected address")]
    Redirect,
    #[error("the file is too large")]
    TooLarge,
    #[error(transparent)]
    Release(#[from] release::Error),
    #[error("the server announces version {announced}, but the signed files are version {signed}")]
    OtherVersion { announced: Version, signed: Version },
    #[error("the server announces version {0}, which is older than this one. Refused")]
    Rollback(Version),
    #[error("version {0} has no file for this platform")]
    NoProgram(Version),
    #[error("this platform has no published program")]
    UnsupportedPlatform,
    #[error("the program could not be replaced: {0}. Nothing changed")]
    Install(#[source] std::io::Error),
    #[error("secure connections are not available on this system")]
    Tls,
}

/// Name of the platform in the files of a release, if there is one.
pub const fn platform() -> Option<&'static str> {
    if cfg!(all(
        target_os = "linux",
        target_env = "gnu",
        target_arch = "x86_64"
    )) {
        Some("x86_64-unknown-linux-gnu")
    } else if cfg!(all(
        target_os = "linux",
        target_env = "gnu",
        target_arch = "aarch64"
    )) {
        Some("aarch64-unknown-linux-gnu")
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("aarch64-apple-darwin")
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Some("x86_64-apple-darwin")
    } else if cfg!(all(
        target_os = "windows",
        target_env = "msvc",
        target_arch = "x86_64"
    )) {
        Some("x86_64-pc-windows-msvc")
    } else {
        None
    }
}

/// Where the releases come from. The tests replace it.
trait Source {
    /// Version that the server calls the latest one. It is not proven.
    async fn latest(&self) -> Result<Version, Error>;
    async fn file(&self, version: Version, name: &str, limit: u64) -> Result<Vec<u8>, Error>;
}

struct GitHub(Client);

impl GitHub {
    fn new(proxy: Option<&Proxy>) -> Result<Self, Error> {
        tss_stoat::client_builder(proxy)
            .map_err(|_| Error::Tls)?
            .https_only(true)
            .user_agent("tsstoat")
            .timeout(TIMEOUT)
            .build()
            .map(Self)
            .map_err(|_| Error::Tls)
    }

    async fn get(&self, url: Url) -> Result<Response, Error> {
        self.0.get(url).send().await.map_err(|_| Error::Download)
    }
}

fn parse_url(url: &str) -> Result<Url, Error> {
    Url::parse(url).map_err(|_| Error::Redirect)
}

/// Address of a redirect, if it stays at GitHub.
fn next_address(from: &Url, location: &str) -> Result<Url, Error> {
    let url = from.join(location).map_err(|_| Error::Redirect)?;
    let known = url.host_str().is_some_and(|host| HOSTS.contains(&host));
    if known && url.scheme() == "https" && url.port().is_none() {
        Ok(url)
    } else {
        Err(Error::Redirect)
    }
}

fn location(response: &Response) -> Option<&str> {
    let is_redirect = response.status().is_redirection();
    response
        .headers()
        .get(LOCATION)
        .filter(|_| is_redirect)?
        .to_str()
        .ok()
}

/// `https://github.com/<owner>/<name>/releases/tag/v1.2.3` gives `1.2.3`.
fn version_of(location: &str) -> Option<Version> {
    Version::parse(location.rsplit_once("/releases/tag/v")?.1)
}

impl Source for GitHub {
    async fn latest(&self) -> Result<Version, Error> {
        let answer = self.get(parse_url(&format!("{RELEASES}/latest"))?).await?;
        if answer.status().is_server_error() {
            return Err(Error::Download);
        }
        location(&answer)
            .and_then(version_of)
            .ok_or(Error::NoRelease)
    }

    async fn file(&self, version: Version, name: &str, limit: u64) -> Result<Vec<u8>, Error> {
        let mut url = parse_url(&format!("{RELEASES}/download/v{version}/{name}"))?;
        for _ in 0..4 {
            let mut answer = self.get(url.clone()).await?;
            if let Some(location) = location(&answer) {
                url = next_address(&url, location)?;
                continue;
            }
            if !answer.status().is_success() {
                return Err(Error::Download);
            }
            let mut content = Vec::new();
            while let Some(chunk) = answer.chunk().await.map_err(|_| Error::Download)? {
                if (content.len() + chunk.len()) as u64 > limit {
                    return Err(Error::TooLarge);
                }
                content.extend_from_slice(&chunk);
            }
            return Ok(content);
        }
        Err(Error::Redirect)
    }
}

/// A newer version whose list of files is signed.
struct Update {
    release: Release,
    program: String,
}

/// Looks for a newer version. `None` means that this one is the latest.
async fn find(
    source: &impl Source,
    key: &str,
    current: Version,
    platform: &str,
) -> Result<Option<Update>, Error> {
    let announced = source.latest().await?;
    if announced < current {
        return Err(Error::Rollback(announced));
    }
    let sums = source
        .file(announced, release::SUMS, release::MAX_LIST)
        .await?;
    let signature = source
        .file(announced, release::SIGNATURE, release::MAX_LIST)
        .await?;
    let release = Release::verify(key, &sums, &String::from_utf8_lossy(&signature))?;
    if release.version != announced {
        return Err(Error::OtherVersion {
            announced,
            signed: release.version,
        });
    }
    if announced == current {
        return Ok(None);
    }
    let program = release
        .program(platform)
        .ok_or(Error::NoProgram(announced))?
        .to_owned();
    Ok(Some(Update { release, program }))
}

async fn download(source: &impl Source, update: &Update) -> Result<Vec<u8>, Error> {
    let content = source
        .file(update.release.version, &update.program, MAX_PROGRAM)
        .await?;
    update.release.check(&update.program, &*content)?;
    Ok(content)
}

fn sibling(program: &Path, end: &str) -> PathBuf {
    let mut name = program.file_name().unwrap_or_default().to_owned();
    name.push(end);
    program.with_file_name(name)
}

/// Puts the new program in place of the old one, or changes nothing.
///
/// The old program stays next to it with the end `.old`: Windows cannot remove a program that
/// runs, and the user can go back if the new one does not start.
fn install(program: &Path, content: &[u8]) -> std::io::Result<PathBuf> {
    let (new, old) = (sibling(program, ".new"), sibling(program, ".old"));
    let written = (|| {
        let mut file = std::fs::File::create(&new)?;
        file.write_all(content)?;
        file.sync_all()?;
        std::fs::set_permissions(&new, std::fs::metadata(program)?.permissions())?;
        match std::fs::remove_file(&old) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            // Elsewhere, a copy lets the last step replace the program in one atomic operation.
            _ if cfg!(windows) => std::fs::rename(program, &old),
            _ => std::fs::copy(program, &old).map(drop),
        }
    })();
    if let Err(error) = written {
        let _ = std::fs::remove_file(&new);
        return Err(error);
    }
    if let Err(error) = std::fs::rename(&new, program) {
        if cfg!(windows) {
            std::fs::rename(&old, program)?;
        }
        let _ = std::fs::remove_file(&new);
        return Err(error);
    }
    Ok(old)
}

/// Only the full word counts. A script cannot answer: there is no option to skip the question.
fn confirmed(texts: &Texts, without_terminal: &str, question: &str) -> bool {
    let input = std::io::stdin();
    if !input.is_terminal() {
        println!("{without_terminal}");
        return false;
    }
    print!("{question}");
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    input.lock().read_line(&mut answer).is_ok() && answer.trim() == texts.yes
}

/// Runs the command.
pub async fn check(route: Route) -> Result<(), Error> {
    let texts = texts();
    let proxy = match route {
        Route::Direct => None,
        Route::Tor(address) => Some(Proxy::tor(&address)),
        Route::Socks5(address) => Some(Proxy::socks5(&address)),
        Route::Ask => {
            println!("{}", texts.direct_warning);
            if !confirmed(texts, texts.direct_no_terminal, texts.type_yes_direct) {
                println!("{}", texts.nothing_sent);
                return Ok(());
            }
            None
        }
    };
    let proxy = proxy.transpose().map_err(|_| Error::ProxyAddress)?;
    let platform = platform().ok_or(Error::UnsupportedPlatform)?;
    let current = Version::parse(env!("CARGO_PKG_VERSION")).ok_or(release::Error::Malformed)?;
    let source = GitHub::new(proxy.as_ref())?;
    println!("{} {RELEASES}", texts.contacting);
    if let Some(proxy) = &proxy {
        println!("{} {}", texts.through, proxy.address());
    }
    let Some(update) = find(&source, release::KEY, current, platform).await? else {
        println!("{} {current}", texts.latest);
        return Ok(());
    };
    println!("{} {}", texts.available, update.release.version);
    let program = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .map_err(Error::Install)?;
    println!("{} {}", texts.replace, program.display());
    if !confirmed(texts, texts.no_terminal, texts.type_yes) {
        println!("{}", texts.unchanged);
        return Ok(());
    }
    let content = download(&source, &update).await?;
    let old = install(&program, &content).map_err(Error::Install)?;
    println!("{} {}", texts.installed, old.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::release::tests::{TEST_KEY, TEST_SIGNATURE, TEST_SUMS};

    const LINUX: &str = "x86_64-unknown-linux-gnu";

    struct Fake {
        latest: &'static str,
        program: &'static [u8],
    }

    impl Source for Fake {
        async fn latest(&self) -> Result<Version, Error> {
            Version::parse(self.latest).ok_or(Error::NoRelease)
        }

        async fn file(&self, _: Version, name: &str, _: u64) -> Result<Vec<u8>, Error> {
            Ok(match name {
                release::SUMS => TEST_SUMS.to_vec(),
                release::SIGNATURE => TEST_SIGNATURE.into(),
                _ => self.program.to_vec(),
            })
        }
    }

    fn server(latest: &'static str) -> Fake {
        Fake {
            latest,
            program: include_bytes!(
                "../fixtures/release-sha512/good/tsstoat-9.8.7-x86_64-unknown-linux-gnu"
            ),
        }
    }

    async fn look(latest: &'static str, current: &str) -> Result<Option<Update>, Error> {
        let current = Version::parse(current).unwrap();
        find(&server(latest), TEST_KEY, current, LINUX).await
    }

    #[tokio::test]
    async fn a_new_version_is_found_and_checked() {
        let update = look("9.8.7", "1.0.0").await.unwrap().unwrap();
        assert!(download(&server("9.8.7"), &update).await.is_ok());
        let forged = Fake {
            latest: "9.8.7",
            program: b"evil",
        };
        assert!(matches!(
            download(&forged, &update).await,
            Err(Error::Release(release::Error::Different(_)))
        ));
        assert!(look("9.8.7", "9.8.7").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn an_older_version_is_refused() {
        assert!(matches!(
            look("9.8.7", "9.9.0").await,
            Err(Error::Rollback(_))
        ));
        // The files of an old version, under the name of a new one.
        assert!(matches!(
            look("9.10.0", "9.9.0").await,
            Err(Error::OtherVersion { .. })
        ));
    }

    #[tokio::test]
    async fn another_key_or_platform_is_refused() {
        let current = Version::parse("1.0.0").unwrap();
        assert!(matches!(
            find(&server("9.8.7"), release::KEY, current, LINUX).await,
            Err(Error::Release(release::Error::Signature(_)))
        ));
        assert!(matches!(
            find(&server("9.8.7"), TEST_KEY, current, "riscv64").await,
            Err(Error::NoProgram(_))
        ));
    }

    #[tokio::test]
    async fn i10_the_search_goes_through_the_proxy_or_fails() {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        // The proxy leads to a server that is not GitHub: the certificate check must fail.
        let proxy = tss_mock::SocksProxy::start(0, server.local_addr().unwrap())
            .await
            .unwrap();
        tokio::spawn(async move { while server.accept().await.is_ok() {} });
        let route = Proxy::tor(&proxy.address().to_string()).unwrap();
        let source = GitHub::new(Some(&route)).unwrap();
        assert!(matches!(source.latest().await, Err(Error::Download)));
        let visits = proxy.visits();
        assert_eq!(visits.len(), 1);
        assert_eq!(
            (visits[0].by_name, &*visits[0].host, visits[0].port),
            (true, "github.com", 443)
        );
    }

    #[test]
    fn i10_redirects_stay_at_github() {
        let from = Url::parse(RELEASES).unwrap();
        for good in [
            "/raph-dot-img/x",
            "https://release-assets.githubusercontent.com/x?y=z",
        ] {
            assert!(next_address(&from, good).is_ok(), "{good}");
        }
        for bad in [
            "http://github.com/x",
            "https://github.com.evil.example/x",
            "https://github.com:8443/x",
            "https://user@evil.example/x",
            "file:///etc/passwd",
        ] {
            assert!(next_address(&from, bad).is_err(), "{bad}");
        }
        let tag = format!("{RELEASES}/tag/v1.2.3");
        assert_eq!(version_of(&tag), Version::parse("1.2.3"));
        assert_eq!(version_of(RELEASES), None);
    }

    #[test]
    fn the_program_is_replaced_and_the_old_one_stays() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("tsstoat");
        assert!(install(&program, b"new").is_err());
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
        for (before, after) in [("one", "two"), ("two", "three")] {
            if before == "one" {
                std::fs::write(&program, before).unwrap();
            }
            let old = install(&program, after.as_bytes()).unwrap();
            assert_eq!(std::fs::read_to_string(&program).unwrap(), after);
            assert_eq!(std::fs::read_to_string(old).unwrap(), before);
        }
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 2);
    }
}
