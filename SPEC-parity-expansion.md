# Expanded migration verification

## Objective and capability map

Verify the Python-to-Rust migration using the same externally observable
assertions and synthetic data, not separate implementation-specific expectations.

| Module | Responsibility | Depends on |
| --- | --- | --- |
| persistence | Concurrent writes/snapshots and legacy schema preservation | parity runner |
| scheduler | Durable claims, competing workers, failure/retry/restart | local bank fixture |
| mcp-network | Signed OAuth access, gateway routing, tool calls and isolation | local identity fixture |
| browser | Same user workflows against both real backends | API fixtures |

## Commands and structure

Shared tests live in `tests/parity`, orchestration in `scripts/run-backend-parity.py`.
Run each module with `--backend python|rust --pattern test_<module>.py` and an
explicit local PostgreSQL URL; Rust requires a compiled `--rust-binary`.
The documented baseline commands remain in `docs/backend-parity-tests.md`.
Use Python unittest/httpx and existing browser tooling; no application imports
in shared behavior tests. Fixtures may use SQL to arrange/barrier/inspect state.

## Acceptance criteria

- Persistence: competing writes cannot duplicate/lose links or import records;
  a forecast sees a consistent snapshot; upgrading a legacy schema preserves
  balances, categories, splits and planning links and remains restart-safe.
- Scheduler: competing server processes claim a due tenant once; failures do
  not stop another tenant; retry and restart respect durable scheduling state.
- MCP: real local ingress and protocol calls require valid signed credentials;
  expired/invalid/missing tokens fail; two identities cannot read each other's data.
- Browser: the same login/category/planning/account/transaction flows operate
  against either real backend without mocking API responses.
- A capability matrix records executable evidence and explicitly lists remaining
  limitations. Failed comparisons stay failures, not xfails/backend exceptions.

## Safety and implementation

Only newly provisioned local databases, generated keys, fake providers and
loopback-published disposable containers. Retain databases/artifacts; never use
real accounts or production credentials. Keep existing tests and user changes.
Implement and run each group incrementally, review tests independently, then
wire verified commands into CI. Do not deploy or claim 100% functional coverage.
