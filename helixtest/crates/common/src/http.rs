// SPDX-License-Identifier: Apache-2.0
use crate::logging::init_logging;
use anyhow::Result;
use reqwest::header::{HeaderValue, AUTHORIZATION};
use reqwest::redirect::Policy;
use reqwest::{Client, RequestBuilder, Response, Url};
use std::sync::OnceLock;
use std::time::Duration;
use tokio_retry::strategy::{jitter, ExponentialBackoff};
use tokio_retry::Retry;
use tracing::{debug, info, instrument};

const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const GET_RETRY_ATTEMPTS: usize = 2;
const BODY_LOG_CHARS: usize = 256;
const MAX_REDIRECTS: usize = 5;

/// Largest body read from an API endpoint. The target is not trusted: without a limit it can
/// fill the memory of the machine that runs the checks.
pub const MAX_API_BODY_BYTES: usize = 16 * 1024 * 1024;
/// Largest file read from an `access_url` or output URL to compare a checksum.
pub const MAX_DOWNLOAD_BYTES: usize = 256 * 1024 * 1024;

/// Same scheme, host and port, or the usual step from http to https on one host.
fn stays_on_target(from: &Url, to: &Url) -> bool {
    let port = |u: &Url| u.port_or_known_default();
    let upgrade = from.scheme() == "http"
        && to.scheme() == "https"
        && port(from) == Some(80)
        && port(to) == Some(443);
    from.host_str() == to.host_str()
        && (upgrade || (from.scheme() == to.scheme() && port(from) == port(to)))
}

/// An answer from another server says nothing about the target. A redirect that leaves it is
/// returned as the 3xx response that it is, so the check fails on the status.
fn same_target_redirects() -> Policy {
    Policy::custom(|attempt| {
        let stays = attempt
            .previous()
            .last()
            .is_some_and(|from| stays_on_target(from, attempt.url()));
        if attempt.previous().len() > MAX_REDIRECTS {
            attempt.error("too many redirects")
        } else if stays {
            attempt.follow()
        } else {
            attempt.stop()
        }
    })
}

/// Read a body up to `max` bytes. More is an error, and the rest is not read.
pub async fn read_capped(mut resp: Response, max: usize) -> Result<Vec<u8>> {
    let too_large = || anyhow::anyhow!("response body is larger than {max} bytes");
    if resp.content_length().is_some_and(|len| len > max as u64) {
        return Err(too_large());
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        if body.len() + chunk.len() > max {
            return Err(too_large());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// Text of an API response, up to [`MAX_API_BODY_BYTES`]. Invalid UTF-8 is replaced.
pub async fn read_text(resp: Response) -> Result<String> {
    let body = read_capped(resp, MAX_API_BODY_BYTES).await?;
    Ok(String::from_utf8_lossy(&body).into_owned())
}

/// JSON of an API response, up to [`MAX_API_BODY_BYTES`].
pub async fn read_json(resp: Response) -> Result<serde_json::Value> {
    let body = read_capped(resp, MAX_API_BODY_BYTES).await?;
    Ok(serde_json::from_slice(&body)?)
}

/// Optional Bearer for gateway-host requests only (not third-party access_url downloads).
/// Set `TEST_BEARER` when Contabo/execution-gate requires Passport on WES/TES.
/// Host allowlist: `GATEWAY_BASE` host, plus comma-separated `HELIXTEST_BEARER_HOSTS`.
fn test_bearer() -> Option<&'static str> {
    static TOKEN: OnceLock<Option<String>> = OnceLock::new();
    TOKEN
        .get_or_init(|| {
            let raw = std::env::var("TEST_BEARER").ok()?;
            let t = raw.trim().to_string();
            if t.is_empty() {
                None
            } else {
                info!("TEST_BEARER set; Authorization attached only for gateway hosts");
                Some(t)
            }
        })
        .as_deref()
}

fn host_allows_bearer(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let mut allowed = Vec::new();
    if let Ok(base) = std::env::var("GATEWAY_BASE") {
        if let Ok(u) = reqwest::Url::parse(&base) {
            if let Some(h) = u.host_str() {
                allowed.push(h.to_string());
            }
        }
    }
    if let Ok(extra) = std::env::var("HELIXTEST_BEARER_HOSTS") {
        for h in extra.split(',') {
            let h = h.trim();
            if !h.is_empty() {
                allowed.push(h.to_string());
            }
        }
    }
    if allowed.is_empty() {
        return false;
    }
    allowed.iter().any(|h| host.eq_ignore_ascii_case(h))
}

fn maybe_bearer(builder: RequestBuilder, url: &str) -> RequestBuilder {
    match test_bearer() {
        Some(token) if host_allows_bearer(url) => {
            match HeaderValue::from_str(&format!("Bearer {token}")) {
                Ok(value) => builder.header(AUTHORIZATION, value),
                Err(_) => builder,
            }
        }
        _ => builder,
    }
}

#[derive(Clone)]
pub struct HttpClient {
    inner: Client,
    downloads: Client,
}

impl Default for HttpClient {
    fn default() -> Self {
        Self::new()
    }
}

impl HttpClient {
    pub fn new() -> Self {
        init_logging();
        Self::with_timeout(DEFAULT_REQUEST_TIMEOUT)
    }

    /// Build an HTTP client with a custom request timeout (for tests or strict timeouts).
    pub fn with_timeout(timeout: Duration) -> Self {
        let _ = test_bearer();
        let build = |redirects: Policy| {
            Client::builder()
                .connect_timeout(DEFAULT_CONNECT_TIMEOUT.min(timeout))
                .timeout(timeout)
                .redirect(redirects)
                .build()
                .expect("failed to build reqwest client")
        };
        Self {
            inner: build(same_target_redirects()),
            downloads: build(Policy::limited(MAX_REDIRECTS)),
        }
    }

    /// For requests to the API under test. Does not follow a redirect to another server.
    /// Read bodies with [`read_text`], [`read_json`] or [`read_capped`].
    pub fn inner(&self) -> &Client {
        &self.inner
    }

    /// For `access_url`s and output files. Object storage is often on another host and redirects
    /// there, so redirects are followed. The URL comes from the target: a hostile one can make
    /// this machine request any address it can reach.
    pub fn downloads(&self) -> &Client {
        &self.downloads
    }

    /// GET builder with optional `TEST_BEARER` for gateway hosts only.
    pub fn get_builder(&self, url: &str) -> RequestBuilder {
        maybe_bearer(self.inner.get(url), url)
    }

    /// Like [`Self::downloads`], with optional `TEST_BEARER` for gateway hosts only.
    pub fn download_builder(&self, url: &str) -> RequestBuilder {
        maybe_bearer(self.downloads.get(url), url)
    }

    /// POST builder with optional `TEST_BEARER` for gateway hosts only.
    pub fn post_builder(&self, url: &str) -> RequestBuilder {
        maybe_bearer(self.inner.post(url), url)
    }

    #[instrument(skip(self))]
    pub async fn get_json(&self, url: &str) -> Result<serde_json::Value> {
        let resp = self.get_with_retry(url).await?;
        let status = resp.status();
        let text = read_text(resp).await?;
        debug!(%url, %status, bytes = text.len(), body_prefix = %truncate_for_log(&text), "GET response");
        if !status.is_success() {
            anyhow::bail!(
                "GET {} failed with HTTP {}: {}",
                url,
                status,
                truncate_for_log(&text)
            );
        }
        let value: serde_json::Value = serde_json::from_str(&text)?;
        Ok(value)
    }

    /// POST once (not retried). WES/TES create are not idempotent.
    #[instrument(skip(self, body))]
    pub async fn post_json(
        &self,
        url: &str,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let (status, text) = self.post_raw(url, body).await?;
        if !status.is_success() {
            anyhow::bail!(
                "POST {} failed with HTTP {}: {}",
                url,
                status,
                truncate_for_log(&text)
            );
        }
        let value: serde_json::Value = serde_json::from_str(&text)?;
        Ok(value)
    }

    /// POST once; return status + body text (success or error). For allowlist deny checks.
    #[instrument(skip(self, body))]
    pub async fn post_raw(
        &self,
        url: &str,
        body: &serde_json::Value,
    ) -> Result<(reqwest::StatusCode, String)> {
        let body_str = body.to_string();
        debug!(
            %url,
            bytes = body_str.len(),
            body_prefix = %truncate_for_log(&body_str),
            "POST request"
        );
        let resp = maybe_bearer(self.inner.post(url), url)
            .header("Content-Type", "application/json")
            .body(body_str)
            .send()
            .await?;
        let status = resp.status();
        let text = read_text(resp).await?;
        debug!(
            %url,
            %status,
            bytes = text.len(),
            body_prefix = %truncate_for_log(&text),
            "POST response"
        );
        Ok((status, text))
    }

    #[instrument(skip(self))]
    async fn get_with_retry(&self, url: &str) -> Result<Response> {
        info!(%url, "GET with retry");
        let strategy = ExponentialBackoff::from_millis(200)
            .map(jitter)
            .take(GET_RETRY_ATTEMPTS);
        let url = url.to_string();
        let client = self.inner.clone();
        let resp = Retry::spawn(strategy, || {
            let client = client.clone();
            let url = url.clone();
            async move { maybe_bearer(client.get(&url), &url).send().await }
        })
        .await?;
        Ok(resp)
    }
}

/// The first characters of a body, for logs and error texts.
pub fn truncate_for_log(s: &str) -> String {
    let mut it = s.chars();
    let prefix: String = it.by_ref().take(BODY_LOG_CHARS).collect();
    if it.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    #[ignore = "slow when client timeout does not fire; run with cargo test -p common -- --ignored"]
    async fn robustness_timeout_fails_fast() {
        let server = MockServer::start().await;
        let delay = Duration::from_millis(500);
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(delay)
                    .set_body_json(serde_json::json!({"ok": true})),
            )
            .mount(&server)
            .await;

        let client = HttpClient::with_timeout(Duration::from_millis(100));
        let url = format!("{}/", server.uri());
        let res = client.get_json(&url).await;
        assert!(
            res.is_err(),
            "expected error (timeout or retries exhausted), got {:?}",
            res
        );
        let err = res.unwrap_err().to_string();
        let is_timeout = err.to_lowercase().contains("timeout")
            || err.contains("Timed out")
            || err.to_lowercase().contains("deadline");
        assert!(
            is_timeout || err.contains("error") || err.contains("failed"),
            "error should indicate timeout or failure: {}",
            err
        );
    }

    async fn redirecting_to(location: &str) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/start"))
            .respond_with(ResponseTemplate::new(302).insert_header("Location", location))
            .mount(&server)
            .await;
        server
    }

    #[tokio::test]
    async fn api_requests_do_not_leave_the_target() {
        let other = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"ok": 1})))
            .expect(1) // only the download below
            .mount(&other)
            .await;
        let target = redirecting_to(&format!("{}/elsewhere", other.uri())).await;
        let url = format!("{}/start", target.uri());

        let client = HttpClient::with_timeout(Duration::from_secs(2));
        let err = client.get_json(&url).await.unwrap_err().to_string();
        assert!(err.contains("HTTP 302"), "{err}");
        let file = client.downloads().get(&url).send().await.unwrap();
        assert!(file.status().is_success());
    }

    #[tokio::test]
    async fn redirects_on_the_target_are_followed_but_not_forever() {
        let server = redirecting_to("/end").await;
        Mock::given(method("GET"))
            .and(path("/end"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"ok": 1})))
            .mount(&server)
            .await;
        let client = HttpClient::with_timeout(Duration::from_secs(2));
        client
            .get_json(&format!("{}/start", server.uri()))
            .await
            .unwrap();

        let circle = redirecting_to("/start").await;
        let sent = client.inner().get(format!("{}/start", circle.uri()));
        assert!(sent.send().await.unwrap_err().is_redirect());
    }

    #[test]
    fn what_counts_as_the_same_target() {
        let same =
            |a: &str, b: &str| stays_on_target(&Url::parse(a).unwrap(), &Url::parse(b).unwrap());
        assert!(same("http://a.org/x", "http://a.org/y"));
        assert!(same("http://a.org/x", "https://a.org/x"));
        assert!(same("https://a.org/x", "https://a.org:443/x"));
        assert!(!same("https://a.org/x", "http://a.org/x"));
        assert!(!same("http://a.org/x", "http://b.org/x"));
        assert!(!same("http://a.org/x", "http://a.org:8080/x"));
        assert!(!same("http://a.org:8080/x", "https://a.org/x"));
    }

    #[tokio::test]
    async fn an_endless_body_is_cut_off() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        // Chunked, without a length, and without an end.
        let sender = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0; 1024]);
            let head = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n";
            stream.write_all(head.as_bytes()).unwrap();
            let chunk = [b"10000\r\n".as_slice(), &[b'a'; 65536], b"\r\n"].concat();
            let mut sent = 0_usize;
            while stream.write_all(&chunk).is_ok() {
                sent += 65536;
            }
            sent
        });
        let client = HttpClient::with_timeout(Duration::from_secs(10));
        let resp = client.inner().get(url).send().await.unwrap();
        let err = read_text(resp).await.unwrap_err().to_string();
        assert!(err.contains("larger than"), "{err}");
        // The runtime closes the connection, so do not block it.
        let sent = tokio::task::spawn_blocking(|| sender.join().unwrap())
            .await
            .unwrap();
        assert!(sent < 4 * MAX_API_BODY_BYTES, "{sent}");
    }

    /// Responds with delay for the first N requests, then 200 immediately (for retry testing).
    struct DelayedThenOk {
        count: AtomicUsize,
        delay_threshold: usize,
        delay: Duration,
    }

    impl DelayedThenOk {
        fn new(delay_threshold: usize, delay: Duration) -> Self {
            Self {
                count: AtomicUsize::new(0),
                delay_threshold,
                delay,
            }
        }
    }

    impl wiremock::Respond for DelayedThenOk {
        fn respond(&self, _request: &wiremock::Request) -> ResponseTemplate {
            let n = self.count.fetch_add(1, Ordering::SeqCst);
            if n < self.delay_threshold {
                ResponseTemplate::new(200)
                    .set_delay(self.delay)
                    .set_body_json(serde_json::json!({"attempt": n}))
            } else {
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"ok": true, "attempt": n}))
            }
        }
    }

    #[tokio::test]
    async fn robustness_retry_after_timeout_succeeds() {
        let server = MockServer::start().await;
        let responder = DelayedThenOk::new(1, Duration::from_millis(400));
        Mock::given(method("GET"))
            .respond_with(responder)
            .mount(&server)
            .await;

        let client = HttpClient::with_timeout(Duration::from_millis(200));
        let url = format!("{}/", server.uri());
        let res = client.get_json(&url).await;
        assert!(res.is_ok(), "expected success after retries: {:?}", res);
        let v = res.unwrap();
        assert_eq!(v.get("ok").and_then(|x| x.as_bool()), Some(true));
    }

    #[tokio::test]
    async fn get_json_non_success_is_error() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/boom"))
            .respond_with(ResponseTemplate::new(500).set_body_string("nope"))
            .mount(&server)
            .await;

        let client = HttpClient::with_timeout(Duration::from_secs(1));
        let url = format!("{}/boom", server.uri());
        let err = client.get_json(&url).await.unwrap_err().to_string();
        assert!(err.contains("HTTP 500"), "unexpected error: {}", err);
    }

    #[tokio::test]
    async fn get_json_invalid_json_is_error() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/badjson"))
            .respond_with(ResponseTemplate::new(200).set_body_string("{not json"))
            .mount(&server)
            .await;

        let client = HttpClient::with_timeout(Duration::from_secs(1));
        let url = format!("{}/badjson", server.uri());
        let err = client.get_json(&url).await.unwrap_err().to_string();
        assert!(
            err.to_lowercase().contains("expected") || err.to_lowercase().contains("at line"),
            "unexpected error: {}",
            err
        );
    }

    #[tokio::test]
    async fn post_json_non_success_is_error() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/boom"))
            .respond_with(ResponseTemplate::new(400).set_body_string("bad request"))
            .mount(&server)
            .await;

        let client = HttpClient::with_timeout(Duration::from_secs(1));
        let url = format!("{}/boom", server.uri());
        let body = serde_json::json!({"x": 1});
        let err = client.post_json(&url, &body).await.unwrap_err().to_string();
        assert!(err.contains("HTTP 400"), "unexpected error: {}", err);
    }

    #[tokio::test]
    async fn post_json_is_not_retried() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/once"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"ok": true})))
            .expect(1)
            .mount(&server)
            .await;

        let client = HttpClient::with_timeout(Duration::from_secs(2));
        let url = format!("{}/once", server.uri());
        let v = client
            .post_json(&url, &serde_json::json!({}))
            .await
            .unwrap();
        assert_eq!(v.get("ok").and_then(|x| x.as_bool()), Some(true));
    }

    #[test]
    fn host_allows_bearer_matches_gateway_base_only() {
        std::env::set_var("GATEWAY_BASE", "https://ferrum.demo.synapticfour.tech");
        std::env::remove_var("HELIXTEST_BEARER_HOSTS");
        assert!(host_allows_bearer(
            "https://ferrum.demo.synapticfour.tech/ga4gh/wes/v1/runs"
        ));
        assert!(!host_allows_bearer(
            "https://raw.githubusercontent.com/ga4gh/data-repository-service-schemas/master/README.md"
        ));
    }
}
