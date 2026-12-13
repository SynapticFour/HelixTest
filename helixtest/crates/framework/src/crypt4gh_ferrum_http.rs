// SPDX-License-Identifier: Apache-2.0
//! Optional Ferrum HTTP integration: DRS Crypt4GH **rewrap** (`X-Crypt4GH-Public-Key`) vs **decrypt_plain** (plaintext URL).

use anyhow::Result;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use common::config::TestConfig;
use common::http::HttpClient;
use common::report::{ComplianceLevel, TestCaseResult, TestCategory};
use common::util::{percent_encode_path_segment, sha256_bytes};
use crypt4gh::keys;
use crypt4gh::Keys;
use serde_json::Value;
use std::io::Cursor;
use std::path::Path;
use tracing::info;

fn env_flag(name: &str) -> bool {
    matches!(
        std::env::var(name).map(|v| v == "1" || v.eq_ignore_ascii_case("true")),
        Ok(true)
    )
}

fn skip(
    name: &str,
    level: ComplianceLevel,
    category: TestCategory,
    msg: impl Into<String>,
) -> TestCaseResult {
    let msg = msg.into();
    info!(test = name, reason = %msg, "Crypt4GH Ferrum HTTP check skipped");
    TestCaseResult::skip(name, level, category, msg)
}

fn fail(
    name: &str,
    level: ComplianceLevel,
    category: TestCategory,
    msg: impl Into<String>,
) -> TestCaseResult {
    TestCaseResult::fail(name, level, category, msg.into())
}

const MAX_TEST_OBJECT_BYTES: u64 = 8 * 1024 * 1024;

async fn read_body_capped(
    resp: reqwest::Response,
    name: &str,
    level: ComplianceLevel,
    category: TestCategory,
) -> Result<bytes::Bytes, TestCaseResult> {
    if let Some(n) = resp.content_length() {
        if n > MAX_TEST_OBJECT_BYTES {
            return Err(fail(
                name,
                level,
                category,
                format!(
                    "response Content-Length {n} exceeds test cap of {MAX_TEST_OBJECT_BYTES} bytes"
                ),
            ));
        }
    }
    match resp.bytes().await {
        Ok(b) if (b.len() as u64) > MAX_TEST_OBJECT_BYTES => Err(fail(
            name,
            level,
            category,
            format!(
                "response body {} bytes exceeds test cap of {MAX_TEST_OBJECT_BYTES}",
                b.len()
            ),
        )),
        Ok(b) => Ok(b),
        Err(e) => Err(fail(
            name,
            level,
            category,
            format!("reading response body: {e}"),
        )),
    }
}

fn drs_object_url(cfg: &TestConfig, object_id: &str) -> String {
    format!(
        "{}/objects/{}",
        cfg.services.drs_url.trim_end_matches('/'),
        url_encode_object_id(object_id)
    )
}

fn url_encode_object_id(id: &str) -> String {
    percent_encode_path_segment(id)
}

fn encrypted_object_id() -> String {
    std::env::var("CRYPT4GH_ENCRYPTED_DRS_OBJECT_ID")
        .unwrap_or_else(|_| "test-object-1".to_string())
}

fn resolve_plain_download_url() -> Option<String> {
    if let Ok(u) = std::env::var("C4_PLAIN_DOWNLOAD_URL") {
        let t = u.trim();
        if !t.is_empty() {
            return Some(t.to_string());
        }
    }
    let base = std::env::var("C4_PLAIN_URL_BASE").ok()?;
    let base = base.trim().trim_end_matches('/');
    if base.is_empty() {
        return None;
    }
    let path = std::env::var("C4_PLAIN_URL_PATH").unwrap_or_default();
    let path = path.trim();
    let combined = if path.is_empty() {
        base.to_string()
    } else if path.starts_with('/') {
        format!("{}{}", base, path)
    } else {
        format!("{}/{}", base, path)
    };
    Some(combined)
}

fn pick_drs_access_url(drs_object: &Value) -> Result<String> {
    let methods = drs_object
        .get("access_methods")
        .and_then(|x| x.as_array())
        .ok_or_else(|| {
            anyhow::anyhow!(
                "DRS object JSON missing access_methods[] — cannot locate stream URL for Crypt4GH rewrap test"
            )
        })?;
    let mut fallback: Option<String> = None;
    for m in methods {
        let url = m
            .get("access_url")
            .and_then(|a| a.get("url"))
            .and_then(|u| u.as_str());
        let Some(url) = url else { continue };
        let typ = m.get("type").and_then(|t| t.as_str()).unwrap_or("");
        if typ.to_lowercase().contains("crypt4gh") {
            return Ok(url.to_string());
        }
        if fallback.is_none() {
            fallback = Some(url.to_string());
        }
    }
    fallback.ok_or_else(|| {
        anyhow::anyhow!(
            "No access_methods[].access_url.url in DRS object — register a download URL for Crypt4GH rewrap"
        )
    })
}

fn drs_sha256_plaintext_checksum(drs_object: &Value) -> Option<String> {
    let checksums = drs_object.get("checksums")?.as_array()?;
    for c in checksums {
        let typ = c.get("type")?.as_str()?;
        // Ferrum writes the GA4GH hyphenated type `sha-256`.
        if typ.eq_ignore_ascii_case("sha256") || typ.eq_ignore_ascii_case("sha-256") {
            return c.get("checksum")?.as_str().map(|s| s.to_string());
        }
    }
    None
}

fn load_client_private_key() -> Result<Vec<u8>> {
    let path_str = std::env::var("CRYPT4GH_CLIENT_SECRET_KEY_PATH")
        .map_err(|_| anyhow::anyhow!("CRYPT4GH_CLIENT_SECRET_KEY_PATH is not set"))?;
    let path = Path::new(&path_str);
    if !path.is_file() {
        anyhow::bail!(
            "Crypt4GH client secret key file not found at {} — export CRYPT4GH_CLIENT_SECRET_KEY_PATH",
            path.display()
        );
    }
    let pass = std::env::var("CRYPT4GH_CLIENT_KEY_PASSPHRASE").unwrap_or_default();
    keys::get_private_key(path.to_path_buf(), Ok(pass))
        .map_err(|e| anyhow::anyhow!("Crypt4GH load client key: {}", e))
}

fn public_key_b64_for_header(priv_blob: &[u8]) -> Result<String> {
    if let Ok(b64) = std::env::var("CRYPT4GH_CLIENT_PUBLIC_KEY_B64") {
        let t = b64.trim();
        if !t.is_empty() {
            return Ok(t.to_string());
        }
    }
    let pk = if priv_blob.len() >= 64 {
        priv_blob[32..64].to_vec()
    } else if priv_blob.len() >= 32 {
        keys::get_public_key_from_private_key(&priv_blob[..32])
            .map_err(|e| anyhow::anyhow!("derive public key from secret: {}", e))?
    } else {
        anyhow::bail!("client private key blob too short after load");
    };
    Ok(STANDARD.encode(pk))
}

/// DRS `GET .../access/{id}` returns JSON `{ "url": "..." }`, not the file.
/// One follow reaches the byte URL. A second JSON body is left as-is.
fn drs_access_json_url(body: &[u8]) -> Option<String> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let url = value.get("url")?.as_str()?.trim();
    if url.starts_with("https://") || url.starts_with("http://") {
        Some(url.to_string())
    } else {
        None
    }
}

fn not_crypt4gh_body(body: &[u8]) -> Option<String> {
    const MAGIC: &[u8] = b"crypt4gh";
    if body.len() >= MAGIC.len() && &body[..MAGIC.len()] == MAGIC {
        return None;
    }
    let n = body.len().min(8);
    let prefix: String = body[..n]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join("");
    Some(format!(
        "HTTP body is not a Crypt4GH file ({len} bytes, first {n} bytes {prefix})",
        len = body.len()
    ))
}

fn decrypt_crypt4gh_body(ciphertext: &[u8], priv_blob: &[u8]) -> Result<Vec<u8>> {
    let keys_vec = vec![Keys {
        method: 0,
        privkey: priv_blob.to_vec(),
        recipient_pubkey: vec![],
    }];
    let mut input = Cursor::new(ciphertext);
    let mut plaintext = Vec::new();
    crypt4gh::decrypt(&keys_vec, &mut input, &mut plaintext, 0, None, &None)
        .map_err(|e| anyhow::anyhow!("Crypt4GH decrypt (rewrapped stream): {}", e))?;
    Ok(plaintext)
}

/// DRS download with `X-Crypt4GH-Public-Key`, local decrypt, optional checksum match.
pub async fn ferrum_crypt4gh_drs_rewrap(cfg: &TestConfig, client: &HttpClient) -> TestCaseResult {
    const NAME: &str = "Crypt4GH DRS rewrap download (X-Crypt4GH-Public-Key)";
    if !env_flag("HELIXTEST_FEATURE_CRYPT4GH_REWRAP") {
        return skip(
            NAME,
            ComplianceLevel::Level3,
            TestCategory::Interoperability,
            "skipped: set HELIXTEST_FEATURE_CRYPT4GH_REWRAP=1 and CRYPT4GH_CLIENT_SECRET_KEY_PATH to run Ferrum rewrap integration",
        );
    }

    let priv_blob = match load_client_private_key() {
        Ok(b) => b,
        Err(e) => {
            return fail(
                NAME,
                ComplianceLevel::Level3,
                TestCategory::Interoperability,
                format!(
                    "{} — Ferrum must return a Crypt4GH stream when the client sends X-Crypt4GH-Public-Key",
                    e
                ),
            );
        }
    };

    let object_id = encrypted_object_id();
    let drs_url = drs_object_url(cfg, &object_id);
    let drs_json = match client.get_json(&drs_url).await {
        Ok(v) => v,
        Err(e) => {
            return fail(
                NAME,
                ComplianceLevel::Level3,
                TestCategory::Interoperability,
                format!(
                    "DRS GET {} failed: {} — check CRYPT4GH_ENCRYPTED_DRS_OBJECT_ID and DRS_URL",
                    drs_url, e
                ),
            );
        }
    };

    let access_url = match pick_drs_access_url(&drs_json) {
        Ok(u) => u,
        Err(e) => {
            return fail(
                NAME,
                ComplianceLevel::Level3,
                TestCategory::Interoperability,
                e.to_string(),
            );
        }
    };

    let pub_b64 = match public_key_b64_for_header(&priv_blob) {
        Ok(b) => b,
        Err(e) => {
            return fail(
                NAME,
                ComplianceLevel::Level3,
                TestCategory::Interoperability,
                e.to_string(),
            );
        }
    };

    let resp = match client
        .get_builder(&access_url)
        .header("X-Crypt4GH-Public-Key", pub_b64.clone())
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            return fail(
                NAME,
                ComplianceLevel::Level3,
                TestCategory::Interoperability,
                format!(
                    "GET DRS access URL failed (with X-Crypt4GH-Public-Key): {} — URL={}",
                    e, access_url
                ),
            );
        }
    };

    if !resp.status().is_success() {
        return fail(
            NAME,
            ComplianceLevel::Level3,
            TestCategory::Interoperability,
            format!(
                "DRS stream returned HTTP {} for {} — expected 2xx Crypt4GH body when rewrap is enabled",
                resp.status(),
                access_url
            ),
        );
    }

    let ciphertext = match read_body_capped(
        resp,
        NAME,
        ComplianceLevel::Level3,
        TestCategory::Interoperability,
    )
    .await
    {
        Ok(b) => b,
        Err(t) => return t,
    };

    let ciphertext = if let Some(next) = drs_access_json_url(&ciphertext) {
        let followed = match client
            .get_builder(&next)
            .header("X-Crypt4GH-Public-Key", &pub_b64)
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                return fail(
                    NAME,
                    ComplianceLevel::Level3,
                    TestCategory::Interoperability,
                    format!("GET byte URL from access JSON failed: {e} — URL={next}"),
                );
            }
        };
        if !followed.status().is_success() {
            return fail(
                NAME,
                ComplianceLevel::Level3,
                TestCategory::Interoperability,
                format!(
                    "byte URL returned HTTP {} for {} — expected 2xx Crypt4GH body",
                    followed.status(),
                    next
                ),
            );
        }
        match read_body_capped(
            followed,
            NAME,
            ComplianceLevel::Level3,
            TestCategory::Interoperability,
        )
        .await
        {
            Ok(b) => b,
            Err(t) => return t,
        }
    } else {
        ciphertext
    };

    if let Some(reason) = not_crypt4gh_body(&ciphertext) {
        return fail(
            NAME,
            ComplianceLevel::Level3,
            TestCategory::Interoperability,
            reason,
        );
    }

    let plaintext = match decrypt_crypt4gh_body(&ciphertext, &priv_blob) {
        Ok(p) => p,
        Err(e) => {
            return fail(
                NAME,
                ComplianceLevel::Level3,
                TestCategory::Interoperability,
                format!(
                    "{} — response may be plaintext, wrong key, or not Crypt4GH (Ferrum Crypt4GHLayer rewrap)",
                    e
                ),
            );
        }
    };

    if let Some(expected) = drs_sha256_plaintext_checksum(&drs_json) {
        let actual = sha256_bytes(&plaintext);
        if !actual.eq_ignore_ascii_case(&expected) {
            return fail(
                NAME,
                ComplianceLevel::Level3,
                TestCategory::Checksum,
                format!(
                    "Decrypted plaintext SHA256 {} does not match DRS checksums sha256 {} — rewrap/plaintext mismatch or wrong object",
                    actual, expected
                ),
            );
        }
    }

    if drs_sha256_plaintext_checksum(&drs_json).is_none() {
        info!("DRS object had no sha256 checksum to verify against");
    }
    TestCaseResult::pass(
        NAME,
        ComplianceLevel::Level3,
        TestCategory::Interoperability,
    )
}

/// Plain HTTP download vs rewrap-decrypt SHA256 (decrypt_plain mode on Ferrum).
pub async fn ferrum_crypt4gh_plain_matches_rewrap(
    cfg: &TestConfig,
    client: &HttpClient,
) -> TestCaseResult {
    const NAME: &str = "Crypt4GH plain download matches rewrap plaintext (decrypt_plain)";
    if !env_flag("HELIXTEST_FEATURE_CRYPT4GH_PLAIN") {
        return skip(
            NAME,
            ComplianceLevel::Level3,
            TestCategory::Checksum,
            "skipped: set HELIXTEST_FEATURE_CRYPT4GH_PLAIN=1 with C4_PLAIN_DOWNLOAD_URL or C4_PLAIN_URL_BASE (+ optional C4_PLAIN_URL_PATH) when Ferrum decrypt_plain is enabled",
        );
    }

    let plain_url = match resolve_plain_download_url() {
        Some(u) => u,
        None => {
            return fail(
                NAME,
                ComplianceLevel::Level3,
                TestCategory::Checksum,
                "HELIXTEST_FEATURE_CRYPT4GH_PLAIN=1 but neither C4_PLAIN_DOWNLOAD_URL nor C4_PLAIN_URL_BASE is set — provide a full GET URL for server-side-decrypted bytes",
            );
        }
    };

    if !env_flag("HELIXTEST_FEATURE_CRYPT4GH_REWRAP") {
        return fail(
            NAME,
            ComplianceLevel::Level3,
            TestCategory::Checksum,
            "HELIXTEST_FEATURE_CRYPT4GH_PLAIN requires HELIXTEST_FEATURE_CRYPT4GH_REWRAP=1 and the same client key material to compare hashes",
        );
    }

    let priv_blob = match load_client_private_key() {
        Ok(b) => b,
        Err(e) => {
            return fail(
                NAME,
                ComplianceLevel::Level3,
                TestCategory::Checksum,
                e.to_string(),
            );
        }
    };

    let object_id = encrypted_object_id();
    let drs_url = drs_object_url(cfg, &object_id);
    let drs_json = match client.get_json(&drs_url).await {
        Ok(v) => v,
        Err(e) => {
            return fail(
                NAME,
                ComplianceLevel::Level3,
                TestCategory::Checksum,
                format!("DRS GET {} failed: {}", drs_url, e),
            );
        }
    };

    let access_url = match pick_drs_access_url(&drs_json) {
        Ok(u) => u,
        Err(e) => {
            return fail(
                NAME,
                ComplianceLevel::Level3,
                TestCategory::Checksum,
                e.to_string(),
            );
        }
    };

    let pub_b64 = match public_key_b64_for_header(&priv_blob) {
        Ok(b) => b,
        Err(e) => {
            return fail(
                NAME,
                ComplianceLevel::Level3,
                TestCategory::Checksum,
                e.to_string(),
            );
        }
    };

    let rewrap_resp = match client
        .get_builder(&access_url)
        .header("X-Crypt4GH-Public-Key", pub_b64.clone())
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            return fail(
                NAME,
                ComplianceLevel::Level3,
                TestCategory::Checksum,
                format!("rewrap GET failed: {}", e),
            );
        }
    };
    if !rewrap_resp.status().is_success() {
        return fail(
            NAME,
            ComplianceLevel::Level3,
            TestCategory::Checksum,
            format!(
                "rewrap stream HTTP {} — cannot compare to plain download",
                rewrap_resp.status()
            ),
        );
    }
    let rewrap_ct = match read_body_capped(
        rewrap_resp,
        NAME,
        ComplianceLevel::Level3,
        TestCategory::Checksum,
    )
    .await
    {
        Ok(b) => b,
        Err(t) => return t,
    };
    // The DRS access method URL is often the access JSON (`{"url":...}`),
    // not the bytes. Follow once, the same way the rewrap test does.
    let rewrap_ct = if let Some(next) = drs_access_json_url(&rewrap_ct) {
        let followed = match client
            .get_builder(&next)
            .header("X-Crypt4GH-Public-Key", &pub_b64)
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                return fail(
                    NAME,
                    ComplianceLevel::Level3,
                    TestCategory::Checksum,
                    format!("GET byte URL from access JSON failed: {e} — URL={next}"),
                );
            }
        };
        if !followed.status().is_success() {
            return fail(
                NAME,
                ComplianceLevel::Level3,
                TestCategory::Checksum,
                format!(
                    "byte URL returned HTTP {} for {} — expected 2xx Crypt4GH body",
                    followed.status(),
                    next
                ),
            );
        }
        match read_body_capped(
            followed,
            NAME,
            ComplianceLevel::Level3,
            TestCategory::Checksum,
        )
        .await
        {
            Ok(b) => b,
            Err(t) => return t,
        }
    } else {
        rewrap_ct
    };
    if let Some(reason) = not_crypt4gh_body(&rewrap_ct) {
        return fail(
            NAME,
            ComplianceLevel::Level3,
            TestCategory::Checksum,
            reason,
        );
    }
    let rewrap_plain = match decrypt_crypt4gh_body(&rewrap_ct, &priv_blob) {
        Ok(p) => p,
        Err(e) => {
            return fail(
                NAME,
                ComplianceLevel::Level3,
                TestCategory::Checksum,
                format!("rewrap decrypt: {}", e),
            );
        }
    };
    let hash_rewrap = sha256_bytes(&rewrap_plain);

    let plain_resp = match client.get_builder(&plain_url).send().await {
        Ok(r) => r,
        Err(e) => {
            return fail(
                NAME,
                ComplianceLevel::Level3,
                TestCategory::Checksum,
                format!(
                    "plain GET {} failed: {} — check C4_PLAIN_* URL (Ferrum decrypt_plain / stream_decrypt path)",
                    plain_url, e
                ),
            );
        }
    };
    if !plain_resp.status().is_success() {
        return fail(
            NAME,
            ComplianceLevel::Level3,
            TestCategory::Checksum,
            format!(
                "plain download HTTP {} for {} — decrypt_plain endpoint missing or policy denied",
                plain_resp.status(),
                plain_url
            ),
        );
    }
    let plain_bytes = match read_body_capped(
        plain_resp,
        NAME,
        ComplianceLevel::Level3,
        TestCategory::Checksum,
    )
    .await
    {
        Ok(b) => b,
        Err(t) => return t,
    };
    let hash_plain = sha256_bytes(&plain_bytes);

    if hash_plain != hash_rewrap {
        return fail(
            NAME,
            ComplianceLevel::Level3,
            TestCategory::Checksum,
            format!(
                "SHA256 mismatch: plain={} rewrap_decrypted={} — plain URL must return same logical object as DRS rewrap after local decrypt (check server decrypt_plain vs Crypt4GHLayer)",
                hash_plain, hash_rewrap
            ),
        );
    }

    TestCaseResult::pass(NAME, ComplianceLevel::Level3, TestCategory::Checksum)
}

#[cfg(test)]
mod access_json_tests {
    use super::drs_access_json_url;

    #[test]
    fn follows_one_https_url_field() {
        let body =
            br#"{"url":" https://demo.example/ga4gh/drs/v1/objects/x/stream ","headers":[]}"#;
        assert_eq!(
            drs_access_json_url(body).as_deref(),
            Some("https://demo.example/ga4gh/drs/v1/objects/x/stream")
        );
    }

    #[test]
    fn leaves_a_crypt4gh_body_alone() {
        assert!(drs_access_json_url(b"crypt4gh\x01\x00").is_none());
    }

    #[test]
    fn rejects_a_non_http_url() {
        assert!(drs_access_json_url(br#"{"url":"file:///tmp/x"}"#).is_none());
    }
}

#[cfg(test)]
mod crypt4gh_roundtrip_tests {
    use super::{decrypt_crypt4gh_body, keys, not_crypt4gh_body, Keys};

    /// The two crypt4gh calls this module makes: load a passphrase-protected
    /// client key and decrypt a Crypt4GH body encrypted for it.
    #[test]
    fn loads_a_passphrase_key_and_decrypts_a_body_for_it() {
        let dir = std::env::temp_dir().join(format!("helixtest-c4gh-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (sk_path, pk_path) = (dir.join("client.sec"), dir.join("client.pub"));
        crypt4gh::keys::generate_keys(sk_path.clone(), pk_path.clone(), Ok("pass".into()), None)
            .expect("generate key pair");

        let priv_blob =
            keys::get_private_key(sk_path.clone(), Ok("pass".into())).expect("load key");
        assert!(
            keys::get_private_key(sk_path, Ok("wrong".into())).is_err(),
            "wrong passphrase must fail"
        );
        let pk = keys::get_public_key(pk_path).expect("read public key");

        let plaintext = b"helixtest crypt4gh body".to_vec();
        let ephemeral = keys::generate_private_key().expect("ephemeral key");
        let recipients = std::collections::HashSet::from([Keys {
            method: 0,
            privkey: ephemeral[..32].to_vec(),
            recipient_pubkey: pk,
        }]);
        let mut ciphertext = Vec::new();
        crypt4gh::encrypt(&recipients, &mut &plaintext[..], &mut ciphertext, 0, None)
            .expect("encrypt");

        assert!(not_crypt4gh_body(&ciphertext).is_none());
        assert_eq!(
            decrypt_crypt4gh_body(&ciphertext, &priv_blob).unwrap(),
            plaintext
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
