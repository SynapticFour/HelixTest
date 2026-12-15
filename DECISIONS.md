# Engineering Decisions (ADR-lite)

Track important architectural and operational decisions here.

## Template

### YYYY-MM-DD - Decision title

- **Context:** Why this decision was needed.
- **Decision:** What was chosen.
- **Consequences:** Trade-offs, risks, and follow-up actions.

---

### 2026-12-15 - HelixTest checks GA4GH specifications only

- **Context:** `--mode ferrum-africa` exercised Ferrum-only endpoints (`/api/v1/ingest/ont`, `/api/v1/references`, `/api/v1/outbreak/*`, `/api/v1/audit/*`, `federate=true`), and the htsget checks required ticket URLs on Ferrum's DRS stream path. A conformance tool that tests one vendor's own features cannot be read as a GA4GH verdict, and it broke when Ferrum moved those endpoints (Ferrum ADR-042).
- **Decision:** HelixTest checks only what a released GA4GH specification defines. A target-specific mode may add conditions (for example an offline edge node), never vendor endpoints. htsget ticket URLs must be absolute `http(s)` URLs or `data:` URIs, as htsget 1.3 says, on any path. Ferrum's own endpoints are checked by Ferrum `tools/ferrum-checks`.
- **Consequences:** `--africa-profile ont|outbreak|federation` still parse and report one skip each that points to `ferrum-checks`; `offline` and `all` run the GA4GH checks. The `fixtures/africa/` files are gone. Remaining Ferrum-specific opt-in checks (Crypt4GH re-wrap over DRS, `--mode ferrum+infra`) are reviewed separately.

---

### 2026-04-10 - Establish cross-repo quality and security baseline

- **Context:** Repositories had uneven governance and CI security posture.
- **Decision:** Standardize governance docs, quality gates, and security scanning workflows.
- **Consequences:** Better consistency and contributor trust; ongoing maintenance required to keep checks aligned with stack changes.
