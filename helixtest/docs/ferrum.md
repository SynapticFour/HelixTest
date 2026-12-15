# Testing Ferrum with HelixTest

This guide describes how to run the HelixTest conformance suite against **Ferrum**, a Rust-based GA4GH platform. HelixTest tests behavior against the GA4GH spec, independent of implementation. The CLI binary is **`helixtest`**. The VERIFY brand around this suite is [Helix](https://github.com/SynapticFour/Helix) (binary `helix`). Not HELIOS. Not GA4GH certification. Ferrum is used as a reference target, not a dependency.

**HelixTest** (this repo) is the **automated conformance suite**; it does not choose Ferrum’s TES backend. Synaptic Four **CI** typically runs Ferrum with **noop TES** for speed; **GA4GH demos** and serious self-hosts often need **Docker TES** with extra env and compose wiring. See **[ADR 0001: Ferrum TES & DB init](adr/0001-ferrum-tes-ci-vs-docker-stack-and-db-init.md)** for the split, env reference, and **`ferrum-init` / Postgres volume** expectations (including when `docker compose down -v` is required).

## Quick start

1. **Use the Ferrum profile** (endpoints + feature flags):
   ```bash
   export HELIXTEST_PROFILE=ferrum
   ```

2. **Optional: start Ferrum with Docker** (from the suite or project root):
   ```bash
   cd docker   # or your Ferrum docker-compose location
   docker compose up -d
   ```
   Or let the CLI start it:
   ```bash
   helixtest --all --mode ferrum --start-compose
   ```

3. **Run the suite**:
   ```bash
   cargo run --bin helixtest -- --all --mode ferrum
   ```
   Or, with profile set, the same run will use `profiles/ferrum.toml` for both endpoints and features.

## Edge binary

The Ferrum edge binary does not serve WES, TES, TRS, or Passports. Use `profiles/edge.toml` and [../../docs/edge-profile.md](../../docs/edge-profile.md). That run skips those services with a stated reason. It does not report them as passed. Seed DRS `test-object-1` from the synthetic file before expecting the DRS object cases to pass.

## Profile: `profiles/ferrum.toml`

The Ferrum profile sets:

- **[services]** – **single-gateway** layout matching [Ferrum’s HelixTest integration](https://github.com/SynapticFour/Ferrum/blob/main/docs/HELIXTEST-INTEGRATION.md): `http://localhost:8080/ga4gh/{wes|drs|tes|trs|…}/v…` and `passports/v1` on the same origin.
- **[features]** – `supports_scatter_gather`, `supports_beacon_v2`, `strict_drs_checksums` (all true for Ferrum).

Override endpoints via `HELIXTEST_CONFIG` or environment variables (`WES_URL`, etc.) if your deployment uses different hosts or paths.

## Profile: `profiles/ferrum-public.toml` (execution allowlist)

For hosts that enforce a **server-side WES/TES allowlist** (e.g. public demos with HelixTest stubs **off**), use this profile instead of synthetic `trs://test-tool/…` / free `alpine` echo.

- **[features]** – `execution_allowlist = true`, `supports_scatter_gather = false`, Beacon/DRS strict flags on.
- **Success:** WES `workflow_url` = allowlist id; TES body = pinned image + command + input DRS. Poll to `COMPLETE`; assert DRS output.
- **Deny:** Non-allowlisted WES URLs must return **HTTP 403** (not stub `EXECUTOR_ERROR`).
- **Fail closed:** every env below is required when `execution_allowlist` is true.

| Env | Example |
|-----|---------|
| `HELIXTEST_WES_ALLOWLIST_ID` | `checksum-synthetic-variants` |
| `HELIXTEST_TES_ALLOWLIST_ID` | `checksum-synthetic-variants` |
| `HELIXTEST_TES_ALLOWLIST_IMAGE` | `docker.io/library/alpine:3.20.3@sha256:…` (full digest) |
| `HELIXTEST_TES_ALLOWLIST_COMMAND` | `["/work/in/variants.vcf"]` (JSON array) |
| `HELIXTEST_ALLOWLIST_INPUT_DRS` | `drs://synthetic-variants` |

Auth HMAC and Crypt4GH HTTP stay skipped/off unless you configure them separately. **Not GA4GH certification.**

### htsget 1.3.0 (Ferrum `ferrum-htsget`)

Ferrum mounts GA4GH **htsget 1.3.0** at **`/ga4gh/htsget/v1`** (see [Ferrum](https://github.com/SynapticFour/Ferrum)). HelixTest resolves the htsget base automatically when:

- **`WES_URL` / `DRS_URL` / …** use a `/ga4gh/…` path (gateway prefix stripped → `{origin}/ga4gh/htsget/v1`), or
- **`--mode ferrum`** and a service URL is a bare `http://host:port` (treated as unified gateway), or
- **`GATEWAY_BASE`**, **`HTSGET_URL`**, or **`[services] htsget`** is set explicitly.

With **`HELIXTEST_PROFILE=ferrum`** (or matching env URLs), **no extra htsget env vars are required** for the default suite.

**Conformance checks** (aligned with Ferrum handlers):

| Area | What is tested |
|------|----------------|
| Service-info | `GET …/reads/service-info` and `…/variants/service-info` — `type` (`org.ga4gh` / `htsget` / **1.3.0**), `htsget.datatype`, `formats` (reads: **BAM** + CRAM; variants: **VCF**/BCF), `fieldsParameterEffective` / `tagsParametersEffective` **false**. |
| Tickets | `GET`/`POST` reads & variants (`POST` JSON with no query string); `Content-Type` `application/vnd.ga4gh.htsget…` or JSON; ticket `urls[0].url` path **…/ga4gh/drs/v1/objects/{id}/stream**. |
| Errors | Variants URL with a **reads-only** id → **404** `NotFound`; `POST` with **query string** → **400** `InvalidInput`; `GET ?format=CRAM` on a **BAM** object → **400** `UnsupportedFormat`; `GET ?class=header` and **`POST` JSON with `regions`** → a **sliced ticket** (stream URLs with `Range` headers or `data:` URLs; Ferrum computes them with htsget-rs from the object's index). A whole-object ticket for these requests fails. If the seeded object has no index (**404** `NotFound`, message about the index) or is a URL-backed placeholder (**400** `InvalidInput`, message about node storage), the check is **skipped**, not passed. Seed a stored BAM + `.bai` / VCF.gz + `.tbi` and set `HTSGET_READS_OBJECT_ID` / `HTSGET_VARIANTS_OBJECT_ID` to exercise it. |

**Object IDs** (Ferrum demo / HelixTest DRS):

- **Reads (BAM):** `HTSGET_READS_OBJECT_ID` or legacy `HTSGET_READS_ID` — default **`test-object-1`**.
- **Variants (VCF):** `HTSGET_VARIANTS_OBJECT_ID` — default **`demo-sample-vcf`** (E2E seed in Ferrum docs).

**Dataset auth (optional):** When an object has `dataset_id` and `FERRUM_AUTH__REQUIRE_AUTH=true`, set **`HELIXTEST_HTSGET_DATASET_OBJECT_ID`** — expect **403** `PermissionDenied` without `Authorization`. For the success path, set **`HELIXTEST_HTSGET_DATASET_BEARER`** to a GA4GH Passport / token with **ControlledAccessGrants** for that dataset (plain HelixTest JWT scope is not enough). If only the object id is set, the test passes after asserting 403 and notes that Bearer was not supplied.

**Generic / split-port mocks:** With `profiles/generic.toml` (no `/ga4gh/` paths) and **`--mode generic`**, htsget is **skipped** unless you set `HTSGET_URL` or `GATEWAY_BASE` explicitly — so split mock stacks are not broken by htsget.

### Crypt4GH: rewrap vs decrypt_plain

Optional **Level 3** checks (see main [README](../README.md#crypt4gh-ferrum-rewrap-vs-decrypt-plain-optional)):

- **`HELIXTEST_FEATURE_CRYPT4GH_REWRAP=1`** – DRS download with `X-Crypt4GH-Public-Key`, local Crypt4GH decrypt; needs `CRYPT4GH_CLIENT_SECRET_KEY_PATH`.
- **`HELIXTEST_FEATURE_CRYPT4GH_PLAIN=1`** – compares plaintext SHA256 from a dedicated plain URL vs rewrap-decrypted bytes; requires rewrap enabled and **`C4_PLAIN_DOWNLOAD_URL`** or **`C4_PLAIN_URL_BASE`** (+ optional **`C4_PLAIN_URL_PATH`**).

Ferrum must serve **decrypt_plain** on the URL you configure (server-side `stream_decrypt` while data stays Crypt4GH at rest).

## ferrum+infra co-deploy mode

When Ferrum and **ga4gh-infra** run together (e.g. Ferrum-GA4GH-Demo `./run --with-infra`),
use the dedicated co-deploy profile and mode:

```bash
export HELIXTEST_PROFILE=ferrum-infra
cargo run --bin helixtest -- --all --mode ferrum+infra
```

Or in one line:

```bash
helixtest --all --mode ferrum+infra --profile ferrum-infra
```

**Checks (Level 2 / Security):**

| Test | Meaning |
|------|---------|
| Broker `service-info` | ga4gh-infra AAI broker reachable on **8180** |
| Service registry entries | `GET /services` on **8183** returns registered GA4GH services |
| Ferrum DRS in registry | At least one registry entry with artifact `drs` (from Ferrum `auto_register`) |
| Broker login → Passport | mock-idp OIDC flow via broker `/login` |
| Passport on DRS | `Authorization: Bearer <Passport>` accepted on Ferrum DRS `GET /objects/{id}` |

If the broker, registry, or login flow is down, these checks **fail** (they do not skip). A green `--mode ferrum+infra` run means the identity join was actually there.

**GitHub-hosted proof:** Ferrum workflow [`helixtest-ferrum-infra.yml`](https://github.com/SynapticFour/Ferrum/blob/main/.github/workflows/helixtest-ferrum-infra.yml) (`make up-pilot-local`, gateway **8080**). Demo co-deploy uses profile `ferrum-infra` (port **18080**). Ferrum laptop path uses `ferrum-infra-pilot` (port **8080**).

**URLs** (override via env): `GA4GH_BROKER_URL`, `GA4GH_SERVICE_REGISTRY_URL`,
`GATEWAY_BASE`, `HELIXTEST_AUTH_OBJECT_ID` (default `test-object-1`).

## Mode: generic vs ferrum

- **`--mode ferrum`** – Loads features from `profiles/ferrum.toml` (if no `HELIXTEST_PROFILE` is set) and skips Ferrum auto-detection.
- **`--mode generic`** (default) – If WES `/service-info` reports a name containing "Ferrum", the framework switches to Ferrum mode automatically so the right feature flags are used.

Using `HELIXTEST_PROFILE=ferrum` is equivalent for feature/endpoint loading and works with either mode.

## What is exercised

- WES lifecycle, TRS-based workflows, DRS access and checksums, **htsget 1.3.0** (service-info, GET/POST tickets, fetchable ticket URLs, error codes) on the gateway profile.
- TES task lifecycle and output checksums (against whatever TES backend Ferrum exposes — **noop** in light CI, **Docker TES** for real execution; see ADR 0001).
- Beacon v2 (if enabled by profile).
- Auth (Level 4) and Crypt4GH (Level 5) when endpoints are configured.
- E2E (framework): TRS → DRS → WES (polled to terminal) → DRS output → Beacon — see `framework/src/e2e.rs` (TES polling is mock-specific in the `e2e-tests` crate).
  - E2E is **DRS-first by default**: workflow input is passed as `input_drs_uri`, preferring `drs://...` references.
  - Other WES test groups are intentionally not forced to DRS input references; they keep API/lifecycle focus where that is the primary intent.

See the main [README](../README.md) and [architecture](architecture.md) for full scope.

## Optional JSON diagnostics (not scored)

Set `HELIXTEST_REPORT_DIAGNOSTICS=true` (or `1`) when running `--report json` to include e.g. `suite_duration_ms` under `diagnostics`. This is **troubleshooting only**; `--fail-level` and scores still use only test pass/fail and levels. See [conformance-philosophy.md](conformance-philosophy.md).

## Rough resources (single-host Ferrum-style stack)

Typical order of magnitude when running **full** `--all` against a local gateway with WES/Cromwell, TES, DRS, etc.:

- **RAM:** ~8–16 GiB available for services + HelixTest client (more if Cromwell + multiple workers).
- **Disk:** ~20+ GiB for container layers, workflow outputs, and test data (varies with workflows).

Use [subset-profiles.md](subset-profiles.md) for **narrower** `--only` combinations in PR CI — still **conformance**, not a “fast benchmark” mode.

---

*HelixTest by Synaptic Four — built for the open science community. © 2025 Synaptic Four · Apache-2.0.*
