# Backend behavioral parity

## Decision

The acceptance tests stay in Python. `tests/parity` calls the public HTTP API of a
real server process and uses PostgreSQL only to arrange synthetic input data or
inspect persisted invariants. It imports neither `app` nor Rust internals.
Only server startup differs between implementations. Expected responses do not.

The existing Python unit/in-process tests remain unchanged: they still verify the
legacy implementation, but direct Python function calls cannot execute Rust code.
Rust's internal tests remain useful too; neither suite replaces the other.

## Run

Use Python 3.12+, Node.js 24+, Docker on the same host, and a **local disposable PostgreSQL server** whose
test role can create databases. Install `tests/parity/requirements.txt` in an isolated virtual
environment. Build frontend assets once with `npm ci` and `npm run build`.
Install the matching browser with `npx playwright install --with-deps chromium`
and build the local gateway with
`docker build -f deploy/Dockerfile.nginx -t bank-parity-nginx:local .`.
On Windows an installed Edge can instead be selected with `PLAYWRIGHT_CHANNEL=msedge`.
Run the runner on the Docker host, not inside another container: Linux gateway
fixtures use host networking with loopback listeners; Docker Desktop publishes
only loopback ports. Remote Docker contexts are rejected.

```bash
python scripts/run-backend-parity.py --backend python \
  --database-url postgresql://finance:test-only-password@localhost:5432/postgres \
  --report .security-reports/parity-python.json

cargo build --locked --manifest-path backend/Cargo.toml --bin passi-finance
python scripts/run-backend-parity.py --backend rust \
  --rust-binary backend/target/debug/passi-finance \
  --database-url postgresql://finance:test-only-password@localhost:5432/postgres \
  --report .security-reports/parity-rust.json
```

On Windows the Rust executable has an `.exe` suffix. `--pattern test_banking.py`
selects one module. The runner exits nonzero for failures, errors, skipped tests,
or an empty suite. Ordinary legacy test discovery skips these process tests;
the explicit parity runner is required to provision their isolated environment.

The runner creates a new `bank_parity_<random UUID>` database per invocation and a
unique owner for each test. Scheduler cases each provision a separate database
because automatic synchronization discovers all tenants, not only the active
HTTP owner. It retains synthetic databases after completion; it never clears
an existing database. Only loopback/local Docker database targets are accepted;
URL query overrides are rejected. Bank requests use a loopback fake provider and
generated test keys, not bank accounts or production credentials. Child processes
cannot inherit external HTTP proxies; the provider checks the exact fixture account ID.

## What this checks

- Account balances, currency mismatch, custom names, statistics exclusions.
- Planning: remaining budgets/income, daily/weekly budgets, month copying,
  split allocations, link uniqueness/release, excluded/untracked/wrong-month/
  wrong-currency/foreign-owner transactions, validation and date boundaries.
- Bank import: pending/settled and replay merging, original dates/categories/
  splits/balances, different cards/amounts, pagination, failed-page partial commits
  and preservation of the last successful synchronization timestamp.
- Authorization: actual RS256 ID token/JWKS exchange and PKCE, absent email-verified
  claim, incorrect nonce, replayed state, allowlist rejection, Secure cookies,
  remembered sessions across restarts, persisted logout revocation, browser-bound
  bank callbacks and single-use denial state. A generated loopback HTTPS proxy
  allows real Secure-cookie handling without changing either server.

These are behavior/contract tests, **not a percentage of all functionality**.
The expanded checks below cover selected concurrency, migration, scheduler,
gateway/MCP and real-browser scenarios. They do not replace the complete legacy
or frontend regression suites. Code coverage and scenario parity are distinct measures.

## Migration gate

CI runs the identical files against both backends. Both jobs must pass before
the image publication job can run. Reports are retained even on failure. No
backend-specific exceptions, expected-failure markers or relaxed expectations
should be used to make the Rust job green.

The initial run against migration commit `bc797e8` found differences in Rust's
money string scale (`0` versus `0.00`), date offset/display preservation, linked
transaction ordering, validation HTTP status codes and JSON error format, plus
different rejection status codes for disallowed logins and replayed login state.
These are recorded failures, not approved contract changes. This test addition
does not modify either application's behavior to resolve them.

Initial verification on 2026-12-02: Python passed all 26 tests; Rust passed 14 and
failed 12 test methods (21 failed assertions including subtests, no errors or skips).
The suite comprises 23 behavioral cases and three runner-isolation checks. All
five banking-import cases pass on both implementations. Monetary formatting
differences alone do not demonstrate incorrect arithmetic, and an early failed
assertion means later assertions in that test have not yet been verified on Rust.

## Resolving the baseline differences

The Rust follow-up fixes the recorded differences without changing the shared
Python test expectations:

- Planning DTOs serialize monetary amounts with two decimal places. They retain
  concrete `Decimal` fields and exact arithmetic; this is wire formatting only.
- Display dates retain provider offsets in typed `DateTime<FixedOffset>` fields.
  Stored dates, monthly eligibility and grouping remain UTC. Value dates retain
  the legacy preference for the stored UTC value over raw provider input.
- Planning payload validation returns JSON with HTTP 422; missing/ineligible
  transaction links return 400, conflicts remain 409. Returned links are sorted.
  Production and memory-demo planning share the same validators.
- Disallowed signed login identities return 403; missing/consumed login state
  returns 400. Signature, issuer, audience, nonce and token checks remain intact;
  invalid bearer access tokens still return 401.

Validation response **status and JSON content type** are tested; the Rust typed
`ErrorDto { detail: String }` does not reproduce Pydantic's full error-list schema.
This suite is not evidence that every API field and edge case is identical.

The date conversion and serializer mechanisms follow the
[Chrono DateTime documentation](https://docs.rs/chrono/0.4.45/chrono/struct.DateTime.html#method.fixed_offset)
and [Serde field serialization documentation](https://serde.rs/field-attrs.html#serialize_with).
Review additionally caught demo-only UTC boundary regressions, now guarded by
focused Rust tests for filters, summary grouping, category assignment and splits.

Final verification on 2026-12-02: **26/26 shared tests pass on Python and 26/26 on
the rebuilt Rust server**, with no errors or skips. Rust's 46 tests pass including
the PostgreSQL cases; clippy and rustfmt pass. Generated frontend bindings are
unchanged; TypeScript checking and all 161 frontend tests pass. These are local
results, not a production deployment or a claim of complete functional coverage.

## Expanded capability evidence

The following are shared executable contracts, not separately rewritten Rust
tests. The browser case invokes the same Playwright workflow for either backend;
its Python fixture owns the isolated database, server and synthetic issuer.

| Legacy capability | Shared executable evidence | Explicit boundary |
| --- | --- | --- |
| Consistent forecast during writes | `test_persistence.py`: lock-observed snapshot while splits and balance change | Does not cover every report/query |
| Unique planning links and month initialization | `test_persistence.py`: competing requests held at SQL barriers | Not all concurrent manual imports |
| Additive schema upgrade and restart | `test_persistence.py`: five absent legacy columns, preserved balances/splits/links, two restarts | Not a complete historical database migration |
| Durable scheduler claim | `test_scheduler.py`: two workers observed waiting on one SQL claim barrier, one provider call | Not process death halfway through an import |
| Cooldown, retry and tenant failure isolation | `test_scheduler.py`: restart and due timestamp fixtures, later-tenant witness | Startup cycles; not the live 60-second polling timer |
| OAuth-protected MCP and web API | `test_mcp_network.py`: production nginx configuration, initialize/list/call, same signed token for web and MCP | Synthetic local issuer, not real Passi certificate UI |
| Invalid access and tenant isolation | `test_mcp_network.py`: missing/expired/bad signature/issuer/audience/scope/allowlist; two owners' reads and writes | Does not exhaust all MCP session attacks |
| Existing numeric MCP money arguments | `test_mcp_network.py`: category create/update and split numeric/string inputs | Exact numeric precision also guarded by Rust tests |
| Real browser workflow | `test_browser.py` + `browser-flow.mjs`: login, account rename, daily category/rule, transaction search, linked plan, reload/chart preference | One workflow; not every dialog, date or visual state |

Review strengthened the concurrency tests from merely overlapping client calls
to observed PostgreSQL waiters. The expanded tests found and guard three
compatibility defects: absent category columns during Rust upgrades, numeric MCP
money inputs rejected by Rust, and the TypeScript decoder rejecting Python's
numeric display amount. The decoder normalizes that explicitly typed old wire
format; exact monetary strings remain validated and are used for arithmetic.
Gateway verification also found duplicate `X-Content-Type-Options`; the gateway
now owns this header once.

All fixtures remain local. Generated databases, gateway containers/configs and
keys are retained after tests; only owned test processes/containers are stopped.
CI installs the browser and builds the gateway fixture before running both
backend jobs. The existing mock-based browser regression remains a separate gate.

One separately probed wire-format edge remains: with `serde_json` arbitrary
precision enabled, Rust's JSON parser canonicalizes
`{"$serde_json::private::Number":"42.5"}` into a number before the MCP DTO is
decoded. A local gateway probe confirmed it becomes budget `42.50`, while an
ordinary object is rejected. This is an extra accepted representation, not an
authorization bypass; strict rejection would require validation before the
parser canonicalizes the input. It is not covered by the passing parity cases
and must not be described as exact request-schema parity.

Final expanded local verification, 2026-12-02: **39/39 shared tests pass on Python
and 39/39 on Rust**, no failures/errors/skips (13 new cases beyond the baseline).
Reports: `.security-reports/parity-expanded-python.json` and
`.security-reports/parity-expanded-rust.json`. Both include the isolated scheduler
fixture; the first combined Python run exposed its earlier shared-database leak.
Also passed: 49 Rust tests including PostgreSQL, clippy, rustfmt, unchanged
generated bindings, TypeScript checking, 162 frontend tests and the existing
browser regression (70 layouts). CI configuration is updated; this is local
evidence, not a completed GitHub Actions run or production deployment.
