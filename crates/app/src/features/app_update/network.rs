//! GitHub requests: the `releases/latest` lookup (or a version's own
//! release), `SHA256SUMS`, and the archive download, hashed while it
//! streams to disk.

use std::fs;
use std::io::{Read as _, Write as _};
use std::path::Path;
use std::time::Duration;

use super::release::{Release, hex, parse_release, release_tagged};
use super::{Phase, Problem, REPO, Words, fail};
use crate::shared::http::{GITHUB, latest_release_page, release_tag};

const API: &str = "https://api.github.com";
const USER_AGENT: &str = concat!("gentle-shell-gpui/", env!("CARGO_PKG_VERSION"));
const CHECK_TIMEOUT: Duration = Duration::from_secs(15);

fn agent(download: bool) -> ureq::Agent {
    let config = crate::shared::http::config().http_status_as_error(false);
    let config = if download {
        config
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_per_read(Some(Duration::from_secs(60)))
    } else {
        config.timeout_global(Some(CHECK_TIMEOUT))
    };
    config.build().into()
}

fn get(
    agent: &ureq::Agent,
    url: &str,
    words: &Words,
) -> Result<ureq::http::Response<ureq::Body>, Problem> {
    let response = agent
        .get(url)
        .header("User-Agent", USER_AGENT)
        .call()
        .map_err(|e| Problem::new(format!("{} {e}", words.reach_github)))?;
    let status = response.status().as_u16();
    if (200..300).contains(&status) {
        Ok(response)
    } else {
        Err(Problem::new(format!(
            "{} {status} {} {url}",
            words.http, words.for_url
        )))
    }
}

/// The latest published release; `None` when there is none yet.
///
/// A release GitHub's API won't tell about is read from its public page.
pub(super) fn fetch_release(words: &Words) -> Result<Option<Release>, Problem> {
    latest_release(API, GITHUB, words)
}

fn latest_release(api: &str, github: &str, words: &Words) -> Result<Option<Release>, Problem> {
    match fetch_release_at(api, "latest", words)? {
        Answer::Published(release) => Ok(Some(release)),
        Answer::Missing => Ok(None),
        Answer::RateLimited => {
            let page = latest_release_page(github, REPO).unwrap_or_default();
            if page.ends_with("/releases") {
                return Ok(None);
            }
            release_tag(&page)
                .and_then(|tag| release_tagged(&format!("{github}/{REPO}"), &tag))
                .map(Some)
                .ok_or_else(|| Problem::new(words.rate_limit.clone()))
        }
    }
}

/// The release tagged `v<version>`, read as the latest one is.
pub(super) fn fetch_tagged_release(version: &str, words: &Words) -> Result<Release, Problem> {
    let tag = format!("v{version}");
    match fetch_release_at(API, &format!("tags/{tag}"), words)? {
        Answer::Published(release) => Ok(release),
        Answer::Missing => Err(Problem::new(words.no_release.clone())),
        Answer::RateLimited => release_tagged(&format!("{GITHUB}/{REPO}"), &tag)
            .ok_or_else(|| Problem::new(words.rate_limit.clone())),
    }
}

/// What GitHub's API says of a release.
enum Answer {
    Published(Release),
    /// There is no such release (for `latest`, none published yet).
    Missing,
    /// It takes no more requests from this network for now.
    RateLimited,
}

/// `which` release as GitHub's API tells it.
fn fetch_release_at(api: &str, which: &str, words: &Words) -> Result<Answer, Problem> {
    let mut response = agent(false)
        .get(format!("{api}/repos/{REPO}/releases/{which}"))
        .header("User-Agent", USER_AGENT)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .call()
        .map_err(|e| Problem::new(format!("{} {e}", words.reach_github)))?;
    match response.status().as_u16() {
        200..=299 => {}
        404 => return Ok(Answer::Missing),
        403 | 429 => return Ok(Answer::RateLimited),
        status => return Err(Problem::new(format!("{} {status}.", words.http))),
    }
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|e| Problem::new(format!("{} {e}", words.read_answer)))?;
    parse_release(&body)
        .map(Answer::Published)
        .ok_or_else(|| Problem::new(words.not_stable.clone()))
}

/// Stream `url` into `dest`, hashing on the way; returns the sha256 hex.
pub(super) fn download(
    url: &str,
    dest: &Path,
    size: u64,
    progress: &mut dyn FnMut(Phase),
    words: &Words,
) -> Result<String, Problem> {
    use sha2::{Digest as _, Sha256};
    let mut response = get(&agent(true), url, words)?;
    let total = response
        .body()
        .content_length()
        .or((size > 0).then_some(size));
    let mut reader = response.body_mut().as_reader();
    let mut file = fs::File::create(dest).map_err(fail(words.create_download.clone()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let (mut done, mut reported) = (0u64, 0u64);
    progress(Phase::Downloading(0, total));
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| Problem::new(format!("{} {e}", words.interrupted)))?;
        if n == 0 {
            break;
        }
        done += n as u64;
        if total.is_some_and(|t| done > t) {
            return Err(Problem::new(words.too_large.clone()));
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n])
            .map_err(fail(words.write_download.clone()))?;
        if done - reported >= 256 * 1024 {
            reported = done;
            progress(Phase::Downloading(done, total));
        }
    }
    file.sync_all()
        .map_err(fail(words.write_download.clone()))?;
    progress(Phase::Downloading(done, total));
    Ok(hex(&hasher.finalize()))
}

pub(super) fn fetch_text(url: &str, words: &Words) -> Result<String, Problem> {
    get(&agent(false), url, words)?
        .body_mut()
        .read_to_string()
        .map_err(|e| Problem::new(format!("{} {e}", words.read_sums)))
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader};

    use super::super::RELEASES_URL;
    use super::*;

    const FORK: &str = "aocsa/gentle-shell-gpui";

    /// Answers one request per `(status line and headers, body)`, in order;
    /// the request lines it got.
    fn serve(
        answers: Vec<(&'static str, String)>,
    ) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            answers
                .into_iter()
                .map(|(head, body)| {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                    let request = lines.next().unwrap().unwrap();
                    while lines.next().is_some_and(|l| !l.unwrap().is_empty()) {}
                    write!(
                        stream,
                        "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .unwrap();
                    request
                })
                .collect()
        });
        (url, server)
    }

    fn latest(url: &str) -> Result<Option<Release>, Problem> {
        latest_release(url, url, &Words::english())
    }

    /// GitHub answers 404 for a repository with no published release.
    #[test]
    fn no_published_release_is_not_an_error() {
        let (url, server) = serve(vec![("404 Not Found", "{}".into())]);
        assert_eq!(latest(&url), Ok(None));
        assert_eq!(
            server.join().unwrap(),
            [format!("GET /repos/{FORK}/releases/latest HTTP/1.1")]
        );
    }

    /// With the API's requests spent, the public page says it: it goes to the
    /// list of releases. Any other answer is still an error.
    #[test]
    fn rate_limited_with_no_release_is_not_an_error() {
        for (location, none) in [
            ("https://github.com/o/r/releases", true),
            ("https://github.com/login", false),
        ] {
            let head = format!("302 Found\r\nLocation: {location}").leak();
            let (url, server) = serve(vec![
                ("403 Forbidden", String::new()),
                (head, String::new()),
            ]);
            assert_eq!(latest(&url).is_ok_and(|r| r.is_none()), none, "{location}");
            server.join().unwrap();
        }
    }

    #[test]
    fn a_release_and_its_downloads_come_from_the_fork() {
        let (url, server) = serve(vec![
            ("403 Forbidden", String::new()),
            (
                "302 Found\r\nLocation: https://github.com/o/r/releases/tag/v9.0.0",
                String::new(),
            ),
        ]);
        let release = latest(&url).unwrap().unwrap();
        assert_eq!(
            server.join().unwrap(),
            [
                format!("GET /repos/{FORK}/releases/latest HTTP/1.1"),
                format!("HEAD /{FORK}/releases/latest HTTP/1.1"),
            ]
        );
        assert_eq!(release.version, "9.0.0");
        assert_eq!(
            release.notes_url,
            format!("{url}/{FORK}/releases/tag/v9.0.0")
        );
        for asset in &release.assets {
            assert_eq!(
                asset.url,
                format!("{url}/{FORK}/releases/download/v9.0.0/{}", asset.name)
            );
        }
        assert_eq!(RELEASES_URL, format!("https://github.com/{FORK}/releases"));
    }

    #[test]
    fn a_server_error_is_still_an_error() {
        let (url, server) = serve(vec![("500 Internal Server Error", String::new())]);
        assert_eq!(latest(&url), Err(Problem::new("GitHub answered HTTP 500.")));
        server.join().unwrap();
    }
}
