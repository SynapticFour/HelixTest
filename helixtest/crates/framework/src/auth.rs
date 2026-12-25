// SPDX-License-Identifier: Apache-2.0
//! Level 4 security: HMAC-SHA256 JWT fixture against DRS (shared secret), plus optional
//! token-protected endpoints. This is **not** GA4GH Passports/OIDC; Passport checks live in
//! `--mode ferrum+infra` (`infra.rs`).
//!
//! `HELIXTEST_AUTH_SURFACE=service-info` targets DRS `/service-info` (published edge SQLite
//! has no `test-object-1`). Garbage/expired JWT still 401; missing Bearer on service-info is
//! public metadata and is skipped.

use crate::{level0_http, Features, Mode};
use anyhow::Result;
use chrono::Duration;
use common::auth::build_jwt;
use common::config::TestConfig;
use common::http::HttpClient;
use common::report::{ComplianceLevel, ServiceKind, ServiceReport, TestCaseResult, TestCategory};

fn hmac_secret() -> Option<String> {
    std::env::var("HELIXTEST_SHARED_SECRET")
        .ok()
        .filter(|s| !s.is_empty())
}

fn skip_hmac_fixture(name: &str) -> TestCaseResult {
    TestCaseResult::skip(
        name,
        ComplianceLevel::Level4,
        TestCategory::Security,
        "HELIXTEST_SHARED_SECRET unset; HMAC JWT fixture not run (not Passports)",
    )
}

fn auth_test_object_id() -> String {
    std::env::var("HELIXTEST_AUTH_OBJECT_ID").unwrap_or_else(|_| "test-object-1".to_owned())
}

/// `HELIXTEST_AUTH_SURFACE=service-info`: HMAC checks hit DRS `/service-info` (published
/// edge SQLite has no `test-object-1`; service-info is public without a Bearer but rejects
/// a garbage/expired JWT). Default remains object GET (demo/pilot with seeded DRS).
fn service_info_surface() -> bool {
    std::env::var("HELIXTEST_AUTH_SURFACE")
        .map(|v| v.eq_ignore_ascii_case("service-info"))
        .unwrap_or(false)
}

fn hmac_target_url(cfg: &TestConfig) -> String {
    let drs = cfg.services.drs_url.trim_end_matches('/');
    if service_info_surface() {
        format!("{drs}/service-info")
    } else {
        format!("{drs}/objects/{}", auth_test_object_id())
    }
}

fn skip_service_info_object_only(name: &str, reason: &str) -> Option<TestCaseResult> {
    if service_info_surface() {
        Some(TestCaseResult::skip(
            name,
            ComplianceLevel::Level4,
            TestCategory::Security,
            reason,
        ))
    } else {
        None
    }
}

fn token_only_mode(cfg: &TestConfig) -> bool {
    cfg.auth_checks
        .mode
        .as_deref()
        .map(|m| m.eq_ignore_ascii_case("token-protected-endpoints"))
        .unwrap_or(false)
}

fn has_auth_url(cfg: &TestConfig) -> bool {
    !cfg.services.auth_url.trim_end_matches('/').is_empty()
}

pub async fn run_auth_checks(
    _mode: Mode,
    _features: &Features,
    cfg: &TestConfig,
    client: &HttpClient,
) -> Result<ServiceReport> {
    if token_only_mode(cfg) {
        let mut tests = Vec::new();
        // Without an auth service, the protected endpoints are the API under test and the
        // Level 0 check comes from them (see `run_token_protected_endpoint_checks`).
        if has_auth_url(cfg) {
            tests.push(level0_auth_url(cfg, client).await);
        }
        tests.extend(run_token_protected_endpoint_checks(cfg, client).await);
        return Ok(ServiceReport {
            service: ServiceKind::Auth,
            tests,
        });
    }
    let mut tests = Vec::new();
    tests.push(level0_auth_url(cfg, client).await);
    tests.push(level4_valid_token_grants_access(cfg, client).await);
    tests.push(level4_expired_token_rejected(cfg, client).await);
    tests.push(level4_garbage_bearer_rejected(cfg, client).await);
    tests.push(level4_wrong_scope_denied(cfg, client).await);
    tests.push(level4_missing_token_returns_401(cfg, client).await);

    Ok(ServiceReport {
        service: ServiceKind::Auth,
        tests,
    })
}

async fn level0_auth_url(cfg: &TestConfig, client: &HttpClient) -> TestCaseResult {
    let base = cfg.services.auth_url.trim_end_matches('/');
    if base.is_empty() {
        return TestCaseResult::skip(
            "Auth service URL reachable",
            ComplianceLevel::Level0,
            TestCategory::Other,
            "auth_url is empty",
        );
    }
    let url = format!("{}/service-info", base);
    level0_http(
        "Auth /service-info reachable (auth_url)",
        client.inner().get(&url).send().await,
    )
}

async fn level4_valid_token_grants_access(cfg: &TestConfig, client: &HttpClient) -> TestCaseResult {
    const NAME: &str = "Auth (HMAC JWT fixture): valid token grants DRS access";
    let Some(secret) = hmac_secret() else {
        return skip_hmac_fixture(NAME);
    };
    let result = async {
        let token = build_jwt(
            "https://auth.ga4gh.test",
            "test-user",
            "drs",
            "drs.read",
            Duration::minutes(5),
            &secret,
        )?;
        let url = hmac_target_url(cfg);
        let resp = client.inner().get(&url).bearer_auth(&token).send().await?;
        anyhow::ensure!(
            resp.status().is_success(),
            "Valid HMAC JWT should be accepted, got {}",
            resp.status()
        );
        Ok::<(), anyhow::Error>(())
    }
    .await;

    TestCaseResult::from_outcome(
        NAME,
        ComplianceLevel::Level4,
        TestCategory::Security,
        result,
    )
}

async fn run_token_protected_endpoint_checks(
    cfg: &TestConfig,
    client: &HttpClient,
) -> Vec<TestCaseResult> {
    if cfg.auth_checks.protected_endpoints.is_empty() {
        return vec![TestCaseResult::skip(
            "Auth token-only mode configured but no protected endpoints set",
            ComplianceLevel::Level4,
            TestCategory::Security,
            "set [auth_checks].protected_endpoints in profile/config",
        )];
    }
    let token_env = cfg
        .auth_checks
        .valid_token_env
        .clone()
        .unwrap_or_else(|| "TEST_BEARER".to_string());
    let valid_token = std::env::var(&token_env)
        .ok()
        .filter(|s| !s.trim().is_empty());
    let invalid_token = cfg
        .auth_checks
        .invalid_token
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "helixtest-invalid-token".to_string());

    let mut tests = Vec::new();
    for endpoint in &cfg.auth_checks.protected_endpoints {
        let method = endpoint
            .method
            .as_deref()
            .unwrap_or("GET")
            .to_ascii_uppercase();
        let req = |bearer: Option<&str>| {
            let builder = match method.as_str() {
                "POST" => client.inner().post(&endpoint.url),
                "PUT" => client.inner().put(&endpoint.url),
                "DELETE" => client.inner().delete(&endpoint.url),
                _ => client.inner().get(&endpoint.url),
            };
            match bearer {
                Some(token) => builder.bearer_auth(token),
                None => builder,
            }
        };

        let no_token = req(None).send().await;
        if !has_auth_url(cfg) {
            tests.push(level0_protected_endpoint(&endpoint.name, &no_token));
        }
        tests.push(match no_token {
            Ok(resp) if resp.status().as_u16() == 401 => TestCaseResult::pass(
                format!("Auth token-only: {} without bearer -> 401", endpoint.name),
                ComplianceLevel::Level4,
                TestCategory::Security,
            ),
            Ok(resp) => TestCaseResult::fail(
                format!("Auth token-only: {} without bearer -> 401", endpoint.name),
                ComplianceLevel::Level4,
                TestCategory::Security,
                format!("expected 401, got {}", resp.status()),
            ),
            Err(e) => TestCaseResult::fail(
                format!("Auth token-only: {} without bearer -> 401", endpoint.name),
                ComplianceLevel::Level4,
                TestCategory::Security,
                e,
            ),
        });

        if endpoint.check_invalid_token.unwrap_or(true) {
            let invalid = req(Some(&invalid_token)).send().await;
            tests.push(match invalid {
                Ok(resp) if resp.status().as_u16() == 401 => TestCaseResult::pass(
                    format!("Auth token-only: {} invalid bearer -> 401", endpoint.name),
                    ComplianceLevel::Level4,
                    TestCategory::Security,
                ),
                Ok(resp) => TestCaseResult::fail(
                    format!("Auth token-only: {} invalid bearer -> 401", endpoint.name),
                    ComplianceLevel::Level4,
                    TestCategory::Security,
                    format!("expected 401, got {}", resp.status()),
                ),
                Err(e) => TestCaseResult::fail(
                    format!("Auth token-only: {} invalid bearer -> 401", endpoint.name),
                    ComplianceLevel::Level4,
                    TestCategory::Security,
                    e,
                ),
            });
        }

        let valid_name = format!("Auth token-only: {} valid bearer -> 2xx", endpoint.name);
        let Some(token) = valid_token.as_deref() else {
            tests.push(TestCaseResult::skip(
                valid_name,
                ComplianceLevel::Level4,
                TestCategory::Security,
                format!("set {} env var", token_env),
            ));
            continue;
        };
        let valid = req(Some(token)).send().await;
        tests.push(match valid {
            Ok(resp) if resp.status().is_success() => {
                TestCaseResult::pass(valid_name, ComplianceLevel::Level4, TestCategory::Security)
            }
            Ok(resp) => TestCaseResult::fail(
                valid_name,
                ComplianceLevel::Level4,
                TestCategory::Security,
                format!("expected 2xx, got {}", resp.status()),
            ),
            Err(e) => TestCaseResult::fail(
                valid_name,
                ComplianceLevel::Level4,
                TestCategory::Security,
                e,
            ),
        });
    }
    tests
}

/// Level 0 in token-only mode without `auth_url`: the endpoint answered the request without a
/// bearer. Any status below 500 counts, since 401 is the expected answer; whether it is 401 is
/// the Level 4 check.
fn level0_protected_endpoint(
    endpoint: &str,
    res: &Result<reqwest::Response, reqwest::Error>,
) -> TestCaseResult {
    let name = format!("Auth token-only: {endpoint} reachable");
    match res {
        Ok(resp) if !resp.status().is_server_error() => {
            TestCaseResult::pass(name, ComplianceLevel::Level0, TestCategory::Other)
        }
        Ok(resp) => TestCaseResult::fail(
            name,
            ComplianceLevel::Level0,
            TestCategory::Other,
            format!("Unexpected HTTP status: {}", resp.status()),
        ),
        Err(e) => TestCaseResult::fail(name, ComplianceLevel::Level0, TestCategory::Other, e),
    }
}

async fn level4_expired_token_rejected(cfg: &TestConfig, client: &HttpClient) -> TestCaseResult {
    const NAME: &str = "Auth (HMAC JWT fixture): expired token rejected";
    let Some(secret) = hmac_secret() else {
        return skip_hmac_fixture(NAME);
    };
    let result = async {
        let token = build_jwt(
            "https://auth.ga4gh.test",
            "test-user",
            "drs",
            "drs.read",
            Duration::minutes(-5),
            &secret,
        )?;
        let url = hmac_target_url(cfg);
        let resp = client.inner().get(&url).bearer_auth(&token).send().await?;
        anyhow::ensure!(
            resp.status().is_client_error(),
            "Expired token must be rejected with 4xx, got {}",
            resp.status()
        );
        Ok::<(), anyhow::Error>(())
    }
    .await;

    TestCaseResult::from_outcome(
        NAME,
        ComplianceLevel::Level4,
        TestCategory::Security,
        result,
    )
}

async fn level4_garbage_bearer_rejected(cfg: &TestConfig, client: &HttpClient) -> TestCaseResult {
    const NAME: &str = "Auth (HMAC JWT fixture): garbage bearer rejected";
    if hmac_secret().is_none() {
        return skip_hmac_fixture(NAME);
    }
    let result = async {
        let url = hmac_target_url(cfg);
        let resp = client
            .inner()
            .get(&url)
            .bearer_auth("not-a-jwt")
            .send()
            .await?;
        anyhow::ensure!(
            resp.status() == 401,
            "Garbage Bearer must return 401, got {}",
            resp.status()
        );
        Ok::<(), anyhow::Error>(())
    }
    .await;
    TestCaseResult::from_outcome(
        NAME,
        ComplianceLevel::Level4,
        TestCategory::Security,
        result,
    )
}

async fn level4_wrong_scope_denied(cfg: &TestConfig, client: &HttpClient) -> TestCaseResult {
    const NAME: &str = "Auth (HMAC JWT fixture): wrong scope denied";
    if let Some(skip) = skip_service_info_object_only(
        NAME,
        "HELIXTEST_AUTH_SURFACE=service-info: DRS service-info does not enforce OAuth scopes",
    ) {
        return skip;
    }
    let Some(secret) = hmac_secret() else {
        return skip_hmac_fixture(NAME);
    };
    let result = async {
        let token = build_jwt(
            "https://auth.ga4gh.test",
            "test-user",
            "drs",
            "wes.run",
            Duration::minutes(5),
            &secret,
        )?;
        let url = hmac_target_url(cfg);
        let resp = client.inner().get(&url).bearer_auth(&token).send().await?;
        anyhow::ensure!(
            resp.status() == 403 || resp.status() == 401,
            "Wrong scope must deny access (403/401), got {}",
            resp.status()
        );
        Ok::<(), anyhow::Error>(())
    }
    .await;

    TestCaseResult::from_outcome(
        NAME,
        ComplianceLevel::Level4,
        TestCategory::Security,
        result,
    )
}

async fn level4_missing_token_returns_401(cfg: &TestConfig, client: &HttpClient) -> TestCaseResult {
    const NAME: &str = "Auth (HMAC JWT fixture): missing token returns 401";
    if let Some(skip) = skip_service_info_object_only(
        NAME,
        "HELIXTEST_AUTH_SURFACE=service-info: DRS service-info is public metadata (no Bearer → 200); garbage Bearer is still 401",
    ) {
        return skip;
    }
    let result = async {
        let url = hmac_target_url(cfg);
        let resp = client.inner().get(&url).send().await?;
        anyhow::ensure!(
            resp.status() == 401,
            "Missing token must return 401 Unauthorized, got {}",
            resp.status()
        );
        Ok::<(), anyhow::Error>(())
    }
    .await;

    TestCaseResult::from_outcome(
        NAME,
        ComplianceLevel::Level4,
        TestCategory::Security,
        result,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use common::config::AuthChecksConfig;

    #[test]
    fn hmac_target_defaults_to_seeded_object() {
        let cfg = TestConfig {
            services: common::config::ServiceConfig {
                wes_url: String::new(),
                tes_url: String::new(),
                drs_url: "http://localhost:8080/ga4gh/drs/v1".into(),
                trs_url: String::new(),
                beacon_url: String::new(),
                auth_url: String::new(),
                htsget_url: None,
            },
            subset: common::config::SubsetConfig::default(),
            auth_checks: AuthChecksConfig::default(),
        };
        if service_info_surface() {
            assert!(hmac_target_url(&cfg).ends_with("/service-info"));
        } else {
            assert!(hmac_target_url(&cfg).ends_with("/objects/test-object-1"));
        }
    }

    #[test]
    fn token_only_mode_detection_works() {
        let cfg = TestConfig {
            services: common::config::ServiceConfig {
                wes_url: String::new(),
                tes_url: String::new(),
                drs_url: String::new(),
                trs_url: String::new(),
                beacon_url: String::new(),
                auth_url: String::new(),
                htsget_url: None,
            },
            subset: common::config::SubsetConfig::default(),
            auth_checks: AuthChecksConfig {
                mode: Some("token-protected-endpoints".into()),
                ..Default::default()
            },
        };
        assert!(token_only_mode(&cfg));
    }

    #[tokio::test]
    async fn token_only_mode_without_endpoints_yields_skip() {
        let cfg = TestConfig {
            services: common::config::ServiceConfig {
                wes_url: String::new(),
                tes_url: String::new(),
                drs_url: String::new(),
                trs_url: String::new(),
                beacon_url: String::new(),
                auth_url: String::new(),
                htsget_url: None,
            },
            subset: common::config::SubsetConfig::default(),
            auth_checks: AuthChecksConfig {
                mode: Some("token-protected-endpoints".into()),
                protected_endpoints: Vec::new(),
                valid_token_env: None,
                invalid_token: None,
            },
        };
        let tests = run_token_protected_endpoint_checks(&cfg, &HttpClient::new()).await;
        assert_eq!(tests.len(), 1);
        assert_eq!(tests[0].status, common::report::TestStatus::Skip);
        assert!(tests[0].error.as_deref().unwrap_or("").contains("skipped"));
    }

    fn token_only_cfg(url: String) -> TestConfig {
        TestConfig {
            services: common::config::ServiceConfig {
                wes_url: String::new(),
                tes_url: String::new(),
                drs_url: String::new(),
                trs_url: String::new(),
                beacon_url: String::new(),
                auth_url: String::new(),
                htsget_url: None,
            },
            subset: common::config::SubsetConfig::default(),
            auth_checks: AuthChecksConfig {
                mode: Some("token-protected-endpoints".into()),
                protected_endpoints: vec![common::config::ProtectedEndpointConfig {
                    name: "DRS object".into(),
                    url,
                    method: None,
                    check_invalid_token: None,
                }],
                valid_token_env: Some("HELIXTEST_UNSET_BEARER_FOR_TEST".into()),
                invalid_token: None,
            },
        }
    }

    async fn token_only_report(status: u16) -> ServiceReport {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::any())
            .respond_with(wiremock::ResponseTemplate::new(status))
            .mount(&server)
            .await;
        run_auth_checks(
            Mode::Generic,
            &Features::default(),
            &token_only_cfg(format!("{}/objects/x", server.uri())),
            &HttpClient::new(),
        )
        .await
        .unwrap()
    }

    /// Issue #55: all executed checks pass, so the service must not stay at Level 0.
    #[tokio::test]
    async fn token_only_mode_without_auth_url_can_pass_level_0() {
        let report = token_only_report(401).await;
        assert_eq!(report.achieved_level(), ComplianceLevel::Level4);
    }

    #[tokio::test]
    async fn token_only_mode_unprotected_endpoint_is_not_level_4() {
        let report = token_only_report(200).await;
        assert!(report.achieved_level() < ComplianceLevel::Level4);
    }

    #[tokio::test]
    async fn token_only_mode_server_error_stays_level_0() {
        let report = token_only_report(503).await;
        assert_eq!(report.achieved_level(), ComplianceLevel::Level0);
        assert!(report
            .tests
            .iter()
            .any(|t| t.level == ComplianceLevel::Level0
                && t.status == common::report::TestStatus::Fail));
    }
}
