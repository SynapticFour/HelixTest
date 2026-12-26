// SPDX-License-Identifier: Apache-2.0
use anyhow::Result;
use common::config::TestConfig;
use common::http::{read_text, HttpClient};
use common::report::{ComplianceLevel, ServiceKind, ServiceReport, TestCaseResult, TestCategory};

use crate::{level0_http, Features, Mode};

pub async fn run_trs_checks(
    _mode: Mode,
    _features: &Features,
    cfg: &TestConfig,
    client: &HttpClient,
) -> Result<ServiceReport> {
    let mut tests = Vec::new();
    tests.push(level0_reachable(cfg, client).await);
    tests.push(level1_schema_and_fields(cfg, client).await);
    tests.push(level2_descriptor_retrieval(cfg, client).await);

    Ok(ServiceReport {
        service: ServiceKind::Trs,
        tests,
    })
}

async fn level0_reachable(cfg: &TestConfig, client: &HttpClient) -> TestCaseResult {
    let url = format!("{}/tools", cfg.services.trs_url.trim_end_matches('/'));
    level0_http(
        "TRS /tools reachable",
        client.inner().get(&url).send().await,
    )
}

async fn level1_schema_and_fields(cfg: &TestConfig, client: &HttpClient) -> TestCaseResult {
    let res = async {
        let tools_url = format!("{}/tools", cfg.services.trs_url.trim_end_matches('/'));
        let tools_val = client.get_json(&tools_url).await?;
        let tools = tools_val
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("TRS /tools must return array"))?;
        if tools.is_empty() {
            anyhow::bail!("TRS must expose at least one tool");
        }
        common::ga4gh_schemas::validate_trs_tool(&tools[0])?;

        let tool_id = tools[0]
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Tool missing id: {}", tools[0]))?;

        let versions_url = format!(
            "{}/tools/{}/versions",
            cfg.services.trs_url.trim_end_matches('/'),
            tool_id
        );
        let versions_val = client.get_json(&versions_url).await?;
        let versions = versions_val
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("TRS /tools/{{id}}/versions must return array"))?;
        if versions.is_empty() {
            anyhow::bail!("TRS tool must expose at least one version");
        }
        common::ga4gh_schemas::validate_trs_tool_version(&versions[0])?;
        Ok::<(), anyhow::Error>(())
    }
    .await;

    TestCaseResult::from_outcome(
        "TRS tools and versions schema",
        ComplianceLevel::Level1,
        TestCategory::Schema,
        res,
    )
}

async fn level2_descriptor_retrieval(cfg: &TestConfig, client: &HttpClient) -> TestCaseResult {
    let res = async {
        let tools_url = format!("{}/tools", cfg.services.trs_url.trim_end_matches('/'));
        let tools_val = client.get_json(&tools_url).await?;
        let tools = tools_val
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("TRS /tools must return array"))?;
        let first_tool = tools
            .first()
            .ok_or_else(|| anyhow::anyhow!("TRS must expose at least one tool"))?;
        let tool_id = first_tool
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Tool missing id: {}", first_tool))?;

        let versions_url = format!(
            "{}/tools/{}/versions",
            cfg.services.trs_url.trim_end_matches('/'),
            tool_id
        );
        let versions_val = client.get_json(&versions_url).await?;
        let versions = versions_val
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("TRS /tools/{{id}}/versions must return array"))?;
        let first_version = versions
            .first()
            .ok_or_else(|| anyhow::anyhow!("TRS tool must expose at least one version"))?;
        let version_id = first_version
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("ToolVersion missing id: {}", first_version))?;

        let desc_url = format!(
            "{}/tools/{}/versions/{}/PLAIN_CWL/descriptor",
            cfg.services.trs_url.trim_end_matches('/'),
            tool_id,
            version_id
        );
        let resp = client.inner().get(&desc_url).send().await?;
        if !resp.status().is_success() {
            anyhow::bail!(
                "Descriptor retrieval failed for tool {} version {}: {}",
                tool_id,
                version_id,
                resp.status()
            );
        }
        let text = read_text(resp).await?;
        if text.trim().is_empty() {
            anyhow::bail!(
                "Descriptor for tool {} version {} is empty",
                tool_id,
                version_id
            );
        }
        Ok::<(), anyhow::Error>(())
    }
    .await;

    TestCaseResult::from_outcome(
        "TRS descriptor retrieval",
        ComplianceLevel::Level2,
        TestCategory::Interoperability,
        res,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use common::report::TestStatus;
    use wiremock::matchers::path;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    async fn report(tools: serde_json::Value) -> ServiceReport {
        let server = MockServer::start().await;
        Mock::given(path("/tools"))
            .respond_with(ResponseTemplate::new(200).set_body_json(tools))
            .mount(&server)
            .await;
        Mock::given(path("/tools/t1/versions"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([])))
            .mount(&server)
            .await;
        let cfg = TestConfig {
            services: common::config::ServiceConfig {
                wes_url: String::new(),
                tes_url: String::new(),
                drs_url: String::new(),
                trs_url: server.uri(),
                beacon_url: String::new(),
                auth_url: String::new(),
                htsget_url: None,
            },
            subset: common::config::SubsetConfig::default(),
            auth_checks: common::config::AuthChecksConfig::default(),
        };
        run_trs_checks(
            Mode::Generic,
            &Features::default(),
            &cfg,
            &HttpClient::new(),
        )
        .await
        .unwrap()
    }

    fn descriptor_error(report: &ServiceReport) -> String {
        let test = report
            .tests
            .iter()
            .find(|t| t.name == "TRS descriptor retrieval")
            .unwrap();
        assert_eq!(test.status, TestStatus::Fail);
        test.error.clone().unwrap_or_default()
    }

    /// Used to panic, which ended the whole run without a report.
    #[tokio::test]
    async fn an_empty_tool_list_is_a_failed_check() {
        let report = report(serde_json::json!([])).await;
        assert!(descriptor_error(&report).contains("at least one tool"));
        assert_eq!(report.tests[0].status, TestStatus::Pass);
    }

    #[tokio::test]
    async fn a_tool_without_versions_is_a_failed_check() {
        let report = report(serde_json::json!([{ "id": "t1" }])).await;
        assert!(descriptor_error(&report).contains("at least one version"));
    }
}
