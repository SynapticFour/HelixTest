// SPDX-License-Identifier: Apache-2.0
//! Africa mode: GA4GH conformance of an offline edge node (opt-in; does not affect
//! `--mode ferrum`).
//!
//! HelixTest checks GA4GH specifications only. The earlier `ont`, `outbreak` and
//! `federation` profiles exercised Ferrum-only endpoints (`/api/v1/...`); they moved to
//! Ferrum's `tools/ferrum-checks` (Ferrum ADR-042) and are reported here as skipped.

use common::config::TestConfig;
use common::http::HttpClient;
use common::report::{
    ComplianceLevel, OverallReport, ServiceKind, ServiceReport, TestCaseResult, TestCategory,
};
use tracing::info;

use crate::level0_http;

/// Where the checks of Ferrum-only endpoints live now.
pub const MOVED_TO_FERRUM_CHECKS: &str = "moved to Ferrum tools/ferrum-checks: it checks Ferrum-only endpoints, HelixTest checks GA4GH specifications only (Ferrum ADR-042)";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfricaProfile {
    Offline,
    /// Moved to Ferrum `tools/ferrum-checks --suite ont`.
    Ont,
    /// Moved to Ferrum `tools/ferrum-checks --suite outbreak`.
    Outbreak,
    /// Moved to Ferrum `tools/ferrum-checks --suite federation`.
    Federation,
    All,
}

impl AfricaProfile {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "offline" => Some(Self::Offline),
            "ont" => Some(Self::Ont),
            "outbreak" => Some(Self::Outbreak),
            "federation" => Some(Self::Federation),
            "all" => Some(Self::All),
            _ => None,
        }
    }
}

fn pass(name: &str, category: TestCategory) -> TestCaseResult {
    TestCaseResult::pass(name, ComplianceLevel::Level2, category)
}

fn fail(name: &str, category: TestCategory, err: impl std::fmt::Display) -> TestCaseResult {
    TestCaseResult::fail(name, ComplianceLevel::Level2, category, err)
}

fn skip(name: &str, reason: &str) -> TestCaseResult {
    TestCaseResult::skip(name, ComplianceLevel::Level1, TestCategory::Other, reason)
}

pub async fn run_africa(
    profile: AfricaProfile,
    config_profile: Option<&str>,
) -> anyhow::Result<OverallReport> {
    let cfg = TestConfig::load(config_profile)?;
    let client = HttpClient::new();
    info!(?profile, drs = %cfg.services.drs_url, "Running HelixTest Africa mode (offline GA4GH checks)");

    let mut tests = Vec::new();
    let drs = cfg.services.drs_url.trim_end_matches('/');
    tests.push(level0_http(
        "africa: DRS reachable",
        client
            .inner()
            .get(format!("{drs}/service-info"))
            .send()
            .await,
    ));
    if matches!(profile, AfricaProfile::Offline | AfricaProfile::All) {
        tests.extend(run_offline_profile(&client, &cfg).await);
    }
    for (moved, name) in [
        (AfricaProfile::Ont, "ont"),
        (AfricaProfile::Outbreak, "outbreak"),
        (AfricaProfile::Federation, "federation"),
    ] {
        if profile == moved {
            tests.push(skip(
                &format!("{name}: Ferrum-only checks"),
                MOVED_TO_FERRUM_CHECKS,
            ));
        }
    }

    Ok(OverallReport {
        services: vec![ServiceReport {
            service: ServiceKind::Africa,
            tests,
        }],
        skipped_services: vec![],
        executed_test_modules: vec![ServiceKind::Africa],
        enabled_services: vec![ServiceKind::Africa],
        diagnostics: None,
    })
}

/// GA4GH `service-info` of DRS and Beacon on a node that runs without network.
async fn run_offline_profile(client: &HttpClient, cfg: &TestConfig) -> Vec<TestCaseResult> {
    let mut tests = Vec::new();

    for (name, url) in [
        ("DRS", cfg.services.drs_url.trim_end_matches('/')),
        ("Beacon", cfg.services.beacon_url.trim_end_matches('/')),
    ] {
        let si = format!("{}/service-info", url);
        match client.get_json(&si).await {
            Ok(v) if v.get("id").is_some() => {
                tests.push(pass(
                    &format!("offline: {name} service-info"),
                    TestCategory::Schema,
                ));
            }
            Ok(_) => tests.push(fail(
                &format!("offline: {name} service-info"),
                TestCategory::Schema,
                "missing id field",
            )),
            Err(e) => tests.push(fail(
                &format!("offline: {name} service-info"),
                TestCategory::Schema,
                e,
            )),
        }
    }

    tests
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moved_profiles_still_parse() {
        for p in ["offline", "ont", "outbreak", "federation", "all"] {
            assert!(AfricaProfile::parse(p).is_some(), "{p}");
        }
        assert!(MOVED_TO_FERRUM_CHECKS.contains("ferrum-checks"));
    }
}
