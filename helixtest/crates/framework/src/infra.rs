// SPDX-License-Identifier: Apache-2.0
//! GA4GH checks of a Ferrum + ga4gh-infra co-deploy (opt-in; use `--mode ferrum+infra`).
//!
//! Broker and service registry `service-info` (GA4GH service-info, Service Registry), the
//! DRS entry in the registry, and DRS accepting a GA4GH Passport. The Passport comes in
//! through `HELIXTEST_PASSPORT`: how a broker signs a user in (ga4gh-infra `/login`, mock
//! IdP) is not a GA4GH specification, so that flow moved to Ferrum `ferrum-checks`
//! (`ferrum-checks passport`).

use common::config::TestConfig;
use common::http::HttpClient;
use common::report::{
    ComplianceLevel, OverallReport, ServiceKind, ServiceReport, TestCaseResult, TestCategory,
};
use tracing::info;

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_string())
}

fn broker_url() -> String {
    env_or("GA4GH_BROKER_URL", "http://127.0.0.1:8180")
        .trim_end_matches('/')
        .to_string()
}

fn service_registry_url() -> String {
    env_or("GA4GH_SERVICE_REGISTRY_URL", "http://localhost:8183")
        .trim_end_matches('/')
        .to_string()
}

fn gateway_base(cfg: &TestConfig) -> String {
    if let Ok(v) = std::env::var("GATEWAY_BASE") {
        return v.trim_end_matches('/').to_string();
    }
    let drs = cfg.services.drs_url.trim_end_matches('/');
    if let Some(idx) = drs.find("/ga4gh/drs") {
        return drs[..idx].to_string();
    }
    "http://localhost:18080".into()
}

fn pass(name: &str, category: TestCategory) -> TestCaseResult {
    TestCaseResult::pass(name, ComplianceLevel::Level2, category)
}

fn fail(name: &str, category: TestCategory, err: impl std::fmt::Display) -> TestCaseResult {
    TestCaseResult::fail(name, ComplianceLevel::Level2, category, err)
}

/// Where the Passport comes from: the caller (for a Ferrum co-deploy, Ferrum
/// `ferrum-checks passport`).
pub const PASSPORT_ENV: &str = "HELIXTEST_PASSPORT";

fn passport_from_env() -> Option<String> {
    std::env::var(PASSPORT_ENV)
        .ok()
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
}

pub async fn run_infra(config_profile: Option<&str>) -> anyhow::Result<OverallReport> {
    let cfg = TestConfig::load(config_profile)?;
    let client = HttpClient::new();
    let base = gateway_base(&cfg);
    info!(%base, broker = %broker_url(), registry = %service_registry_url(), "Running HelixTest ferrum+infra mode");

    let mut tests = Vec::new();

    match client
        .get_json(&format!("{}/service-info", broker_url()))
        .await
    {
        Ok(v) if v.get("id").is_some() => {
            tests.push(TestCaseResult::pass(
                "infra: broker service-info",
                ComplianceLevel::Level0,
                TestCategory::Schema,
            ));
        }
        Ok(_) => tests.push(TestCaseResult::fail(
            "infra: broker service-info",
            ComplianceLevel::Level0,
            TestCategory::Schema,
            "missing id field",
        )),
        Err(e) => tests.push(TestCaseResult::fail(
            "infra: broker service-info",
            ComplianceLevel::Level0,
            TestCategory::Schema,
            format!("ga4gh-infra broker not reachable: {e}"),
        )),
    }

    match client
        .get_json(&format!("{}/services", service_registry_url()))
        .await
    {
        Ok(v) if v.as_array().map(|a| !a.is_empty()).unwrap_or(false) => {
            tests.push(pass(
                "infra: service registry lists entries",
                TestCategory::Interoperability,
            ));
            let has_drs = v.as_array().map(|entries| {
                entries.iter().any(|entry| {
                    let info = entry.get("info").unwrap_or(entry);
                    info.get("type")
                        .and_then(|t| t.get("artifact"))
                        .and_then(|a| a.as_str())
                        .map(|a| {
                            a.eq_ignore_ascii_case("drs") || a.eq_ignore_ascii_case("drsservice")
                        })
                        .unwrap_or(false)
                })
            });
            if has_drs == Some(true) {
                tests.push(pass(
                    "infra: Ferrum DRS registered in service registry",
                    TestCategory::Interoperability,
                ));
            } else {
                tests.push(fail(
                    "infra: Ferrum DRS registered in service registry",
                    TestCategory::Interoperability,
                    format!("no drs artifact in registry: {v}"),
                ));
            }
        }
        Ok(v) => tests.push(fail(
            "infra: service registry lists entries",
            TestCategory::Interoperability,
            format!("expected non-empty registry, got {v}"),
        )),
        Err(e) => tests.push(fail(
            "infra: service registry lists entries",
            TestCategory::Interoperability,
            format!("service registry not reachable: {e}"),
        )),
    }

    let object_id =
        std::env::var("HELIXTEST_AUTH_OBJECT_ID").unwrap_or_else(|_| "test-object-1".to_string());
    const ACCEPTED: &str = "infra: Passport accepted on Ferrum DRS";
    match passport_from_env() {
        Some(passport) => {
            let url = format!(
                "{}/ga4gh/drs/v1/objects/{}",
                base.trim_end_matches('/'),
                object_id
            );
            let resp = client.inner().get(&url).bearer_auth(&passport).send().await;
            match resp {
                Ok(r) if r.status().is_success() => {
                    tests.push(pass(ACCEPTED, TestCategory::Security))
                }
                Ok(r) => tests.push(fail(
                    ACCEPTED,
                    TestCategory::Security,
                    format!("HTTP {} for DRS with the Passport", r.status()),
                )),
                Err(e) => tests.push(fail(ACCEPTED, TestCategory::Security, e)),
            }
        }
        None => tests.push(TestCaseResult::skip(
            ACCEPTED,
            ComplianceLevel::Level2,
            TestCategory::Security,
            "set HELIXTEST_PASSPORT to a Passport from the broker (for Ferrum + ga4gh-infra: ferrum-checks passport)",
        )),
    }

    Ok(OverallReport {
        services: vec![ServiceReport {
            service: ServiceKind::Infra,
            tests,
        }],
        skipped_services: vec![],
        executed_test_modules: vec![ServiceKind::Infra],
        enabled_services: vec![ServiceKind::Infra],
        diagnostics: None,
    })
}
