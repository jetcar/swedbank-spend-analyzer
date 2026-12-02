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

Use Python 3.12+, Node.js 24+, and a **local disposable PostgreSQL server** whose
test role can create databases. Install `requirements.txt` in an isolated virtual
environment. Build frontend assets once with `npm ci` and `npm run build`.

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

The runner creates a new `bank_parity_<random UUID>` database and a unique owner
for each test. It retains synthetic databases after completion; it never clears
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
They do not yet replace the legacy concurrent-snapshot, scheduler lease, schema
migration, complete gateway/MCP network, and full browser suites. Code coverage
and scenario parity are distinct measures.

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
