// SPDX-License-Identifier: Apache-2.0
pub mod africa;
pub mod allowlist;
pub mod auth;
pub mod beacon;
pub mod checker_identity;
pub mod crypt4gh;
pub mod drs;
pub mod e2e;
pub mod htsget;
pub mod infra;
mod level0;
pub mod tes;
pub mod trs;
pub mod wes;

pub(crate) use level0::level0_http;

use anyhow::Context;
use common::config::TestConfig;
use common::http::HttpClient;
use common::report::{
    ComplianceLevel, OverallReport, ServiceKind, ServiceReport, SkippedService, TestCaseResult,
    TestCategory,
};
use common::util::profiles_dir;
use serde::Deserialize;
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use tracing::warn;

#[derive(Debug, Clone, Copy)]
pub enum Mode {
    Generic,
    Ferrum,
    FerrumAfrica,
    FerrumInfra,
}

impl Mode {
    pub fn parse(s: &str) -> Self {
        match s {
            "ferrum" | "Ferrum" => Mode::Ferrum,
            "ferrum-africa" | "FerrumAfrica" => Mode::FerrumAfrica,
            "ferrum+infra" | "ferrum-infra" | "FerrumInfra" => Mode::FerrumInfra,
            "generic" | "Generic" | "" => Mode::Generic,
            other => {
                warn!(mode = other, "unknown mode; using generic");
                Mode::Generic
            }
        }
    }
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct Features {
    #[serde(default)]
    pub supports_scatter_gather: bool,
    #[serde(default)]
    pub supports_beacon_v2: bool,
    #[serde(default)]
    pub strict_drs_checksums: bool,
    /// When true, WES/TES/E2E use host execution-allowlist workflows (env-configured).
    /// Synthetic `trs://test-tool/…` / free `alpine` echo paths stay for stub hosts only.
    #[serde(default)]
    pub execution_allowlist: bool,
}

fn parse_features_file(path: &Path) -> anyhow::Result<Features> {
    let data = fs::read_to_string(path)
        .with_context(|| format!("Failed to read features from {}", path.display()))?;
    let v: toml::Value = toml::from_str(&data)
        .with_context(|| format!("Failed to parse TOML {}", path.display()))?;
    match v.get("features") {
        Some(feat) => feat
            .clone()
            .try_into::<Features>()
            .with_context(|| format!("Failed to parse [features] in {}", path.display())),
        None => {
            warn!(path = %path.display(), "profile has no [features]; using defaults");
            Ok(Features::default())
        }
    }
}

fn load_features(mode: Mode, profile: Option<&str>) -> anyhow::Result<Features> {
    if let Some(profile) = profile.filter(|s| !s.is_empty()) {
        let path = profiles_dir()?.join(format!("{}.toml", profile));
        if !path.exists() {
            anyhow::bail!("HELIXTEST profile not found: {}", path.display());
        }
        return parse_features_file(&path);
    }

    if let Mode::Ferrum = mode {
        let path = profiles_dir()?.join("ferrum.toml");
        if path.exists() {
            return parse_features_file(&path);
        }
        warn!("Ferrum mode but profiles/ferrum.toml missing; using default features");
    }

    Ok(Features::default())
}

fn parse_service_name(name: &str) -> Option<ServiceKind> {
    match name.trim().to_ascii_lowercase().as_str() {
        "wes" => Some(ServiceKind::Wes),
        "tes" => Some(ServiceKind::Tes),
        "drs" => Some(ServiceKind::Drs),
        "trs" => Some(ServiceKind::Trs),
        "beacon" => Some(ServiceKind::Beacon),
        "htsget" => Some(ServiceKind::Htsget),
        "auth" => Some(ServiceKind::Auth),
        "age" => Some(ServiceKind::Age),
        "crypt4gh" => Some(ServiceKind::Crypt4gh),
        "e2e" => Some(ServiceKind::E2e),
        "africa" => Some(ServiceKind::Africa),
        "infra" => Some(ServiceKind::Infra),
        _ => None,
    }
}

fn all_services() -> Vec<ServiceKind> {
    vec![
        ServiceKind::Wes,
        ServiceKind::Tes,
        ServiceKind::Drs,
        ServiceKind::Trs,
        ServiceKind::Beacon,
        ServiceKind::Htsget,
        ServiceKind::Auth,
        ServiceKind::Age,
        ServiceKind::Crypt4gh,
        ServiceKind::E2e,
    ]
}

fn enabled_services_from_config(cfg: &TestConfig) -> HashSet<ServiceKind> {
    let mut set: HashSet<ServiceKind> = if cfg.subset.enabled_services.is_empty() {
        all_services().into_iter().collect()
    } else {
        cfg.subset
            .enabled_services
            .iter()
            .filter_map(|s| parse_service_name(s))
            .collect()
    };
    for disabled in &cfg.subset.disabled_services {
        if let Some(kind) = parse_service_name(disabled) {
            set.remove(&kind);
        }
    }
    set
}

pub async fn run_all(
    mode: Mode,
    only: Option<HashSet<ServiceKind>>,
    profile: Option<String>,
) -> anyhow::Result<OverallReport> {
    let profile_ref = profile.as_deref();
    let cfg = TestConfig::load(profile_ref)?;
    let client = HttpClient::new();
    // Generic stays generic. Ferrum is opt-in (`--mode ferrum` / ferrum-africa / ferrum+infra).
    // Inferring Ferrum from WES service-info `name` made generic runs look like a Ferrum self-test.
    let features = load_features(mode, profile_ref)?;

    let mut enabled = enabled_services_from_config(&cfg);
    if let Some(only_set) = only {
        enabled = enabled
            .intersection(&only_set)
            .copied()
            .collect::<HashSet<ServiceKind>>();
    }
    let all = all_services();
    let mut services: Vec<ServiceReport> = Vec::new();
    let mut executed_test_modules = Vec::new();
    let mut skipped_services = Vec::new();
    for kind in [ServiceKind::Africa, ServiceKind::Infra] {
        if enabled.remove(&kind) {
            skipped_services.push(SkippedService {
                service: kind,
                reason: "use --mode ferrum-africa or --mode ferrum+infra".to_string(),
            });
        }
    }
    let skip_auth = std::env::var("HELIXTEST_SKIP_AUTH")
        .map(|v| v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    for service in all {
        if !enabled.contains(&service) {
            skipped_services.push(SkippedService {
                service,
                reason: "skipped by profile or --only filter".to_string(),
            });
            continue;
        }
        let report = match service {
            ServiceKind::Wes => wes::run_wes_checks(mode, &features, &cfg, &client).await?,
            ServiceKind::Tes => tes::run_tes_checks(mode, &features, &cfg, &client).await?,
            ServiceKind::Drs => {
                let fixture = drs_fixture(std::env::var("DRS_OBJECT_ID").ok());
                drs::run_drs_checks_with_fixture(mode, &features, &cfg, &client, &fixture).await?
            }
            ServiceKind::Trs => trs::run_trs_checks(mode, &features, &cfg, &client).await?,
            ServiceKind::Beacon => {
                beacon::run_beacon_checks(mode, &features, &cfg, &client).await?
            }
            ServiceKind::Htsget => {
                htsget::run_htsget_checks(mode, &features, &cfg, &client).await?
            }
            ServiceKind::Auth => {
                if matches!(mode, Mode::Ferrum) && skip_auth {
                    ServiceReport {
                        service: ServiceKind::Auth,
                        tests: vec![TestCaseResult::skip(
                            "Auth suite skipped (HELIXTEST_SKIP_AUTH=true)",
                            ComplianceLevel::Level4,
                            TestCategory::Security,
                            "HELIXTEST_SKIP_AUTH=true in Ferrum mode",
                        )],
                    }
                } else {
                    auth::run_auth_checks(mode, &features, &cfg, &client).await?
                }
            }
            ServiceKind::Age => crypt4gh::run_age_checks(mode, &features, &cfg, &client).await?,
            ServiceKind::Crypt4gh => {
                crypt4gh::run_crypt4gh_checks(mode, &features, &cfg, &client).await?
            }
            ServiceKind::E2e => e2e::run_e2e_checks(mode, &features, &cfg, &client).await?,
            ServiceKind::Africa | ServiceKind::Infra => {
                unreachable!("stripped from enabled before the loop")
            }
        };
        executed_test_modules.push(service);
        services.push(report);
    }
    let mut enabled_services: Vec<ServiceKind> = enabled.into_iter().collect();
    enabled_services.sort_by_key(|s| s.canonical_order());
    Ok(OverallReport {
        services,
        enabled_services,
        skipped_services,
        executed_test_modules,
        diagnostics: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use common::config::{AuthChecksConfig, ServiceConfig, SubsetConfig};

    fn cfg_with_subset(enabled: &[&str], disabled: &[&str]) -> TestConfig {
        TestConfig {
            services: ServiceConfig {
                wes_url: String::new(),
                tes_url: String::new(),
                drs_url: String::new(),
                trs_url: String::new(),
                beacon_url: String::new(),
                auth_url: String::new(),
                htsget_url: None,
            },
            subset: SubsetConfig {
                enabled_services: enabled.iter().map(|s| s.to_string()).collect(),
                disabled_services: disabled.iter().map(|s| s.to_string()).collect(),
            },
            auth_checks: AuthChecksConfig::default(),
        }
    }

    #[test]
    fn subset_enabled_services_limits_execution_set() {
        let cfg = cfg_with_subset(&["wes", "drs", "auth"], &[]);
        let enabled = enabled_services_from_config(&cfg);
        assert!(enabled.contains(&ServiceKind::Wes));
        assert!(enabled.contains(&ServiceKind::Drs));
        assert!(enabled.contains(&ServiceKind::Auth));
        assert!(!enabled.contains(&ServiceKind::Tes));
        assert!(!enabled.contains(&ServiceKind::Trs));
    }

    #[test]
    fn africa_in_enabled_services_is_parsed() {
        let cfg = cfg_with_subset(&["wes", "africa"], &[]);
        let enabled = enabled_services_from_config(&cfg);
        assert!(enabled.contains(&ServiceKind::Africa));
        assert!(enabled.contains(&ServiceKind::Wes));
    }

    #[test]
    fn disabled_services_override_enabled_services() {
        let cfg = cfg_with_subset(&["wes", "drs", "auth"], &["auth"]);
        let enabled = enabled_services_from_config(&cfg);
        assert!(enabled.contains(&ServiceKind::Wes));
        assert!(!enabled.contains(&ServiceKind::Auth));
    }

    #[test]
    fn edge_profile_runs_only_edge_services() {
        let cfg = TestConfig::load(Some("edge")).expect("profiles/edge.toml");
        let enabled = enabled_services_from_config(&cfg);
        for kind in [
            ServiceKind::Drs,
            ServiceKind::Beacon,
            ServiceKind::Htsget,
            ServiceKind::Crypt4gh,
        ] {
            assert!(enabled.contains(&kind), "{kind:?} must run");
        }
        for kind in [
            ServiceKind::Wes,
            ServiceKind::Tes,
            ServiceKind::Trs,
            ServiceKind::Auth,
            ServiceKind::Age,
            ServiceKind::E2e,
        ] {
            assert!(!enabled.contains(&kind), "{kind:?} must be skipped");
        }
        assert_eq!(enabled.len(), 4);
        assert_eq!(cfg.services.wes_url, "http://127.0.0.1:9");
        assert_eq!(cfg.services.drs_url, "http://127.0.0.1:8080/ga4gh/drs/v1");

        let path = common::util::profiles_dir().unwrap().join("edge.toml");
        let text = std::fs::read_to_string(&path).unwrap();
        let value: toml::Value = toml::from_str(&text).unwrap();
        let features = value.get("features").expect("[features]");
        assert_eq!(
            features
                .get("supports_scatter_gather")
                .and_then(|v| v.as_bool()),
            Some(false)
        );
        assert_eq!(
            features.get("supports_beacon_v2").and_then(|v| v.as_bool()),
            Some(true)
        );
        assert_eq!(
            features
                .get("strict_drs_checksums")
                .and_then(|v| v.as_bool()),
            Some(true)
        );
    }
}

/// The object the DRS checks read. Servers that assign their own ids cannot offer the default
/// `test-object-1`, so `DRS_OBJECT_ID` names one that exists there.
fn drs_fixture(object_id: Option<String>) -> drs::DrsTestFixture {
    let mut fixture = drs::DrsTestFixture::default();
    if let Some(id) = object_id.filter(|id| !id.trim().is_empty()) {
        fixture.object_id = id.trim().to_string();
    }
    fixture
}

#[cfg(test)]
mod drs_fixture_tests {
    use super::*;

    #[test]
    fn the_object_id_can_be_named_and_defaults_otherwise() {
        assert_eq!(drs_fixture(Some(" 01ABC ".into())).object_id, "01ABC");
        for unset in [None, Some(String::new())] {
            assert_eq!(drs_fixture(unset).object_id, drs::DEFAULT_DRS_OBJECT_ID);
        }
    }
}
