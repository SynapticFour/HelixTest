# Engineering Decisions (ADR-lite)

Track important architectural and operational decisions here.

## Template

### YYYY-MM-DD - Decision title

- **Context:** Why this decision was needed.
- **Decision:** What was chosen.
- **Consequences:** Trade-offs, risks, and follow-up actions.

---

### 2026-12-15 - Crypt4GH re-wrap and broker sign-in leave HelixTest

- **Context:** Two opt-in parts still tested one vendor's features: `crypt4gh_ferrum_http.rs` (DRS delivery re-wrapped for `X-Crypt4GH-Public-Key`, node-side decrypt) and the ga4gh-infra broker sign-in in `--mode ferrum+infra` (`/login`, session cookie, mock IdP). Crypt4GH is a GA4GH file format, but re-wrap on DRS delivery is not in a released GA4GH specification; the sign-in flow is ga4gh-infra's own.
- **Decision:** Both move to Ferrum `ferrum-checks` (`--suite crypt4gh`, `--suite infra`, `ferrum-checks passport`). `--mode ferrum+infra` keeps the GA4GH checks (broker and registry `service-info`, DRS in the registry, Passport accepted on DRS) and takes the Passport from `HELIXTEST_PASSPORT`. The `crypt4gh` service reports one skip that points to `ferrum-checks`. HelixTest no longer depends on the `crypt4gh` crate.
- **Consequences:** `HELIXTEST_FEATURE_CRYPT4GH_REWRAP` / `_PLAIN` do nothing; callers run `ferrum-checks --suite crypt4gh` instead (s4-showcase conformance runs). Without `HELIXTEST_PASSPORT` the Passport check skips, so a co-deploy run that must not skip passes one. The `crypt4gh-rs-bump` workflow, the `crypt4gh` dependency and its `deny.toml` git allowance are removed; crypt4gh-rs can drop HelixTest from its consumer list.

---

### 2026-12-15 - HelixTest checks GA4GH specifications only

- **Context:** `--mode ferrum-africa` exercised Ferrum-only endpoints (`/api/v1/ingest/ont`, `/api/v1/references`, `/api/v1/outbreak/*`, `/api/v1/audit/*`, `federate=true`), and the htsget checks required ticket URLs on Ferrum's DRS stream path. A conformance tool that tests one vendor's own features cannot be read as a GA4GH verdict, and it broke when Ferrum moved those endpoints (Ferrum ADR-042).
- **Decision:** HelixTest checks only what a released GA4GH specification defines. A target-specific mode may add conditions (for example an offline edge node), never vendor endpoints. htsget ticket URLs must be absolute `http(s)` URLs or `data:` URIs, as htsget 1.3 says, on any path. Ferrum's own endpoints are checked by Ferrum `tools/ferrum-checks`.
- **Consequences:** `--africa-profile ont|outbreak|federation` still parse and report one skip each that points to `ferrum-checks`; `offline` and `all` run the GA4GH checks. The `fixtures/africa/` files are gone. The Crypt4GH re-wrap over DRS and the ga4gh-infra broker sign-in followed (2026-12-15, see below).

---

### 2026-04-10 - Establish cross-repo quality and security baseline

- **Context:** Repositories had uneven governance and CI security posture.
- **Decision:** Standardize governance docs, quality gates, and security scanning workflows.
- **Consequences:** Better consistency and contributor trust; ongoing maintenance required to keep checks aligned with stack changes.
