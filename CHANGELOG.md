# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.4] - 2026-12-31

Tag `v0.2.4`.

### Added

- **`DRS_OBJECT_ID` names the object that the DRS checks read.** Servers that assign their own ids cannot offer the default `test-object-1`, so the checks were skipped there.

### Fixed

- **`helixtest --version` says the released version.** Every release up to v0.2.3 called itself 0.1.0, and so did every report made with it. All crates now take one version from the workspace, and a tag that does not match it stops the release.
- **An empty TRS tool list no longer ends the run.** `helixtest` crashed with "index out of bounds" when `/tools`, or the versions of the first tool, returned an empty array, and wrote no report. The descriptor check now fails with a message, and the other services are still tested. The E2E check does the same for a DRS object with an empty `access_methods`.
- **Token-only auth profiles can pass Level 0** (#55). With `mode = "token-protected-endpoints"` and no `auth_url`, no Level 0 check ran, so the auth service always scored 0 and `--fail-level 1` could never pass. Each protected endpoint now has a Level 0 check: it answers without a bearer, with a status below 500. Profiles with an `auth_url` still use its `/service-info`.

## [0.2.3] - 2026-12-17

Tag `v0.2.3`. Security release: results of v0.2.2 and earlier can come from another server than the one that was named. A target that answers API requests with a redirect to another host or port now fails; name the server that answers instead.

### Security

- **API checks stay on the target.** A redirect to another server is no longer followed. A target could send every check on to a flawless server and pass all DRS checks, or have the runner request internal addresses. The check now fails with the 3xx status. Redirects on the same server and from http to https on the same host still work. Files behind an `access_url` or a TES output URL may redirect anywhere, as object storage does; those URLs come from the target, so do not run HelixTest against a hostile one from a network that matters.
- **Response bodies are limited**, 16 MiB for API answers and 256 MiB for files in checksum checks. An endless answer could fill the memory of the runner (a test target reached 5 GB).

The sources of the DRS checker changed, so `executed_checker_id` changes.

## [0.2.2] - 2026-12-17

Tag `v0.2.2`. Edge fixture for Ferrum v0.5.0 and later, which serve object bytes only under `/api/v1/drs`. Ferrum's `profile-drs` CI job uses this tag.

### Fixed

- **Edge fixture uses Ferrum's stream path.** `seed-drs-test-object.sh` writes the access URL `…/api/v1/drs/objects/test-object-1/stream`. The byte stream is a Ferrum API path, not part of DRS; the old `/ga4gh/drs/v1/objects/{id}/stream` alias was deprecated in Ferrum v0.4.x and is removed in v0.5.0. Needs Ferrum v0.4.0 or later.

## [0.2.1] - 2026-12-15

Tag `v0.2.1`. Beacon checks use the Beacon v2 query path. Needs a Ferrum build with ADR-042 G8 (`POST /ga4gh/beacon/v2/g_variants`); older Ferrum releases fail the Beacon checks.

### Fixed

- **Beacon queries use `POST /g_variants`.** The Beacon and E2E checks posted to `{beacon}/query`, which is not a Beacon v2 framework path (Ferrum served it as an extension). Beacon v2 sends POST queries to the entry-type path. The Level 0 check is now "Beacon POST /g_variants reachable". Ferrum serves the spec path from the release that implements ADR-042 G8.

## [0.2.0] - 2026-12-15

Tag `v0.2.0`. HelixTest now checks GA4GH specifications only (see `DECISIONS.md`); the Ferrum-only checks moved to Ferrum `tools/ferrum-checks`. Minor version, not patch: `--africa-profile ont|outbreak|federation`, `HELIXTEST_FEATURE_CRYPT4GH_*` and the broker sign-in in `--mode ferrum+infra` no longer run checks, and `--mode ferrum+infra` needs `HELIXTEST_PASSPORT`. Needed for Ferrum main after ADR-042 (htsget ticket URLs).

### Changed

- **Crypt4GH re-wrap over DRS and the broker sign-in moved to Ferrum `ferrum-checks`** (see `DECISIONS.md`). The `crypt4gh` service reports one skip; `HELIXTEST_FEATURE_CRYPT4GH_REWRAP` / `_PLAIN` no longer run checks. `--mode ferrum+infra` takes the Passport from `HELIXTEST_PASSPORT` (for example `ferrum-checks passport`) and skips the Passport-on-DRS check without it; it no longer signs in at the broker itself. The `crypt4gh` dependency, its `deny.toml` git allowance and the `crypt4gh-rs-bump` workflow are removed.

- **HelixTest checks GA4GH specifications only** (see `DECISIONS.md`). `--mode ferrum-africa` keeps the offline profile (DRS and Beacon `service-info`, DRS reachable as Level 0). `--africa-profile ont|outbreak|federation` exercised Ferrum-only endpoints; they moved to Ferrum `tools/ferrum-checks` and now report one skip each. The gateway `/health` check and the reference-registry check went with them. `fixtures/africa/` is removed.

### Fixed

- **htsget ticket URLs no longer have to be Ferrum's DRS stream path.** The ticket checks required `…/ga4gh/drs/v1/objects/{id}/stream`, a Ferrum implementation detail, and failed once Ferrum moved the stream to `/api/v1/drs` (Ferrum ADR-042). They now accept any absolute `http(s)` URL or `data:` URI, as htsget 1.3 specifies, and require every URL in the ticket to be one.

## [0.1.8] - 2026-12-13

Tag `v0.1.8`, cut for suite 2026.12 (Ferrum v0.3.25 pins it). It contains the crypt4gh-rs move and the key-handling fixes below. `v0.1.7` is not retagged. v0.1.5 to v0.1.7 have no entries here; see their tags.

### Fixed

- **Profiles and golden checksums inside another checkout.** Since v0.1.7 the CLI walked up from its binary to the first directory with `profiles/`. Ferrum CI clones HelixTest into its own workspace, which has a `profiles/` directory, so HelixTest read Ferrum's tree and failed the TES and E2E checks with "missing golden checksum". A binary under `target/` now uses the tree it was compiled from; walking up only accepts a HelixTest tree (`profiles/generic.toml`). A release archive with `profiles/` beside the binary is unchanged.

### Security

- `crypt4gh` comes from [SynapticFour/crypt4gh-rs](https://github.com/SynapticFour/crypt4gh-rs), the revision Ferrum pins, instead of the vendored `third_party/crypt4gh` (libsodium fork). It is allowed in `deny.toml`. The one call site in `crypt4gh_ferrum_http.rs` takes the key path and passphrase as values. A wrong passphrase for the Ferrum client key is still an error; a unit test covers loading that key and decrypting a body for it. The executed checker digest (`checker_source_v2.txt`) does not include this file.
- `serde_json` 1.0.157 and `url` 2.5.9. Closes RUSTSEC-2026-0649, RUSTSEC-2026-0650, RUSTSEC-2026-0659, and RUSTSEC-2026-0592 (`Url::origin` stack overflow on nested `blob:` URLs).
- `age` 0.13, so `curve25519-dalek` is 5.1.0 (RUSTSEC-2026-0620, AVX-512 scalar multiplication). Passphrase decrypt uses `age::scrypt::Identity`. The vendored `third_party/crypt4gh` lock no longer pulls `serde_json` 1.0.80. That fork still depends on unmaintained `sodiumoxide` and `bincode`.

## [0.1.4] - 2026-11-20

Ferrum CI pins this tag from Ferrum v0.3.11 (`VERSIONS.lock` `HELIXTEST_REF=v0.1.4`). Ferrum v0.3.11 serves htsget region and header tickets, which tag `v0.1.3` still expects to be refused with 400. `v0.1.3` remains the previous cut.

### Changed

- htsget, Ferrum modes: `POST` with `regions` and `GET ?class=header` now expect a sliced ticket (stream URLs with `Range` headers or `data:` URLs), matching Ferrum's htsget-rs region support. A whole-object ticket fails. "No index" (404 `NotFound`) and "not in node storage" (400 `InvalidInput`) errors for the seeded object are reported as skip with the reason. The old "region slicing is not supported" 400 now fails. Other modes: `class=header` expects a 2xx ticket (it is part of htsget 1.3); before, every mode expected 400.

### Added

- Profile `ferrum-public` + `execution_allowlist`: WES/TES/E2E against host allowlist workflows (env-configured). Success runs real digest-pinned tasks; non-allowlisted WES submits expect HTTP 403. Fail closed if allowlist env is missing. Stub `trs://test-tool/…` path remains for `ferrum.toml` / CI stubs. See [helixtest/docs/ferrum.md](helixtest/docs/ferrum.md).
- Optional `TEST_BEARER`: attach `Authorization` to gateway-host requests only (`GATEWAY_BASE` / `HELIXTEST_BEARER_HOSTS`), not third-party DRS `access_url` downloads. TES create/status use the same path. Contabo demo: Passport clears Bearer; execution-gate may still 403 non-allowlisted workflows.
- Profile `edge` runs DRS, Beacon, htsget, and Crypt4GH against the Ferrum edge binary. WES, TES, TRS, and Passports are skipped with a stated reason and are not reported as passed. `helixtest/fixtures/edge/` seeds DRS `test-object-1` from a small synthetic file. See [docs/edge-profile.md](docs/edge-profile.md).
- [docs/third-party-targets.md](docs/third-party-targets.md) records the 2026-10 Sapporo, Funnel, Starter Kit DRS, and beacon2-pi-api attempts. No third-party profile was added.
- In-process mock GA4GH DRS (not Ferrum) plus CI tests so generic DRS checks run against any DRS HTTP target. Profile `ga4gh-drs` enables the same five DRS checks as Ferrum (`strict_drs_checksums`).
- `--start-compose` as alias for `--start-ferrum` (compose start is not Ferrum-specific).

### Fixed

- Profile TOML `[services]` tables (`ferrum.toml`, `ga4gh-drs.toml`, …) are loaded as endpoint URLs. `--profile ferrum` no longer built relative `/objects/…` URLs.

### Changed

- `cargo test` does not call localhost. `framework_wes_drs_trs_contract`, `framework_auth_suite`, `framework_e2e_suite`, and `framework_wes_workflows` are `#[ignore]` because they need a live target. `make test-live` runs them. CI runs that target only on `workflow_dispatch` when `run_live_tests` is true. Assertions are unchanged.
- `--mode generic` no longer switches to Ferrum when WES `/service-info` `name` contains `"Ferrum"`. Ferrum remains opt-in (`--mode ferrum*`).
- Documented that default `--start-compose` / `--start-ferrum` compose (`helixtest/docker/docker-compose.yml`) uses **unverified** `ghcr.io/example/mock-*` images. 2026-09-04, Docker 29.7.2: `docker manifest inspect` → `manifest unknown` for wes/tes/drs/trs/beacon/oidc. Not a working mock stack. Stage 0 non-Ferrum proof remains the in-process wiremock DRS (Helix D2).
- Operator pin in `docs/IDENTITY.md` / `docs/INSTALL.md` is git tag **v0.1.3** (SHA `1832c043…`), matching Ferrum `VERSIONS.lock`. `helixtest-action` default binaries are **v0.1.3** (same tag). Helix (`helix verify`) is the VERIFY brand; this git root stays HelixTest. Identity copy says **HelixTest** tests spec behavior (not “Helix tests…”).
- VERIFY brand pointer: [Helix](https://github.com/SynapticFour/Helix). This repo stays HelixTest.

## [0.1.3] - 2026-08-24

Ferrum CI should pin this tag (`VERSIONS.lock` `HELIXTEST_REF=v0.1.3`). `v0.1.2` remains the previous cut (DRS/Beacon schemas).

### Fixed

- ferrum+infra `--fail-level 2`: broker `service-info` is Level 0. All five infra checks can pass while overall level stays 0 (no L0 executed), so CI exits 1. Not a DRS 403.
- JSON reports: tracing goes to stderr so stdout is parseable JSON.
- Live GHCR **schedule** uses `--only beacon` (same as dispatch default). Empty inputs on cron used to run `--all` and fail E2E TRS on :8083, which published edge does not expose.

### Changed

- Live GHCR **auth-on** default image is GHCR `:edge` (same as demo Live GHCR). Tag `v0.3.1-edge` stays schema-behind Beacon boolean `meta`; do not use it as the ambassador default.
- Live GHCR demo default image is GHCR `:edge` (latest main), not tag `v0.3.1-edge`. That tag lacks official Beacon boolean `meta` (`beaconId`, `responseSummary`, …); HelixTest v0.1.2 fail-level 2 is a real schema miss on the frozen tag, not a bind-mount flake.
- Live GHCR auth-on runs `helixtest --only auth` (HMAC on DRS `service-info` via `HELIXTEST_AUTH_SURFACE=service-info`). Curl HS256 remains a pre-check. Not Passport/AAI.
- HMAC auth suite: `HELIXTEST_AUTH_SURFACE=service-info` for published edge (no `test-object-1`); garbage Bearer still must be 401.

## [0.1.2] - 2026-08-16

Ferrum CI should pin this tag (`VERSIONS.lock` `HELIXTEST_REF=v0.1.2`). `v0.1.1` remains the previous cut.

### Changed

- `make test` / `make prove` use the same offline crate excludes as CI (`api-tests`, `auth-tests`, `e2e-tests`, `workflow-tests` need a live target).
- CI `build-and-test` and ARM jobs run `make prove` (same command as a local clone).
- Live Ferrum GHCR default image is `ghcr.io/synapticfour/ferrum:v0.3.1-edge` (schedule uses the same fallback). GitHub Release ships linux-gnu x86_64/aarch64 and darwin aarch64 binaries.
- `--mode ferrum+infra`: unreachable broker/registry/login **fails** (no skip-as-green). Profile `ferrum-infra-pilot` matches Ferrum `make up-pilot-local` on port 8080.
- **Live Ferrum GHCR auth-on** workflow: published `v0.3.1-edge` with `require_auth=true` (HS256). Demo Live GHCR job stays auth-off.
- Third-party wrapper: [synapticfour/helixtest-action](https://github.com/SynapticFour/helixtest-action) (v0.1.1 binaries until this tag’s release assets exist). Does not start Ferrum.
- **SPDX on first-party `.rs`** — `// SPDX-License-Identifier: Apache-2.0`; CI `spdx.yml`.
- **DRS + Beacon official schemas** — Level 1 validates DRS `DrsObject` (OpenAPI 1.4.0) and Beacon v2 `beaconBooleanResponse` (bundled draft-07). Not Ferrum’s utoipa dump.
- Gitleaks allowlists example JWTs in the vendored DRS OpenAPI (spec fixtures, not credentials).

## [0.1.1] - 2026-08-15

HelixTest `v0.1.0` remains on origin for the earlier cut. This tag is what Ferrum CI pins (`VERSIONS.lock` `HELIXTEST_REF=v0.1.1`).

### Added

- `TestStatus` (Pass / Fail / Skip); skips are excluded from levels, scores, and `--fail-level`.
- `--compose-file` and WES `/service-info` health poll for `--start-ferrum`.
- Workspace `rust-version = "1.88"`; packages `helixtest-common` / `helixtest-framework`.
- Separate **Age** service vs env-gated **Crypt4GH** HTTP; `--only age`.
- CI MSRV job (`cargo check --locked` on 1.88); committed `Cargo.lock`.

### Changed

- Single Cargo workspace at repo root; nested `helixtest/Cargo.toml` workspace removed.
- HTTP: 5s connect / 30s request; GET retried twice; POST not retried.
- CLI loads profile via `TestConfig::load` instead of mutating process env.
- Local “Crypt4GH” suite is a separate **Age** service; HMAC JWT requires `HELIXTEST_SHARED_SECRET` (no `test-secret` default).
- Achieved level requires executed Level 0; L5-only suites report Level 0.
- jsonschema 0.17 still leak-once per official schema; `validate_json_against` removed.
- Conformance runner no longer sets AVX2 / `target-cpu` rustflags.

### Fixed

- Skip results no longer count as passes; `weight <= 0` omitted from scores.
- TES/E2E checksums no longer green on stale local files or missing goldens.
- WES timeout-robustness no longer fails a fast stack; scatter/gather gated on `supports_scatter_gather`.
- L0 reachability requires 2xx or 401 (not any 4xx).
- **htsget POST “no query”** sent `regions` in the JSON body (a region-slice request). Those checks now POST `{format}` only; separate tests cover `regions`.
- **htsget POST `regions` (Ferrum / FerrumAfrica / FerrumInfra)** — expect **HTTP 400** `InvalidInput`. Ferrum does not slice BAM/VCF; a silent whole-file ticket is not treated as a pass. Generic mode still accepts a 2xx whole-file ticket.
- Africa and E2E include Level 0 reachability so `--fail-level 1` can pass when every executed test passed (L2-only / L3-only suites previously scored as 0).

See [helixtest/docs/known-limitations.md](helixtest/docs/known-limitations.md) for remaining constraints (serial HTTP, live-stack cargo tests excluded from CI).

## [0.1.0] - 2026-08-01

First tagged HelixTest cut on origin (`v0.1.0`). See git history for notes prior to this file’s Keep a Changelog sections.
