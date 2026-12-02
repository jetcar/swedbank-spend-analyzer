# Rust / TypeScript migration

## Runtime and contracts

The container builds `backend/` into `passi-finance` and `app/static/*.ts` into
hashed browser JavaScript. Python files under `app/` and their unittest suites are
historical references, not the deployed implementation.

The distroless image defaults to unprivileged UID/GID `65532:65532`. Both Compose
configurations explicitly retain the legacy `0:0` user for app and MCP because
existing banking PEM mounts are root-owned mode `0600`. This does not change host
key permissions or expand the prior deployment's privileges. Read-only filesystems,
dropped capabilities and `no-new-privileges` remain enabled. A future nonroot
Compose migration requires deliberately provisioning key ownership for UID 65532;
do not make private keys world-readable.

All financial amounts on the API are decimal strings (`"55.14"`, not `55.14`).
Rust DTOs define concrete fields; generated declarations live in
`backend/bindings/`. Frontend response decoders validate JSON before use.

```sh
npm ci
npm run typecheck
npm test
npm run build
npm run test:browser
cd backend
cargo fmt --check
cargo test --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
cargo run --locked --bin export-types
git diff --exit-code -- bindings
```

PostgreSQL integration tests are explicit and use synthetic records only. Set
`TEST_DATABASE_URL` to a disposable local PostgreSQL database and
`PASSI_AUTH_ENABLED=0`, then run:

```sh
cargo test --locked --all-targets -- --include-ignored
```

CI supplies its own PostgreSQL service and executes these tests. Never point tests
at the production database. Ignored-by-default tests are not evidence of a
successful database test unless the integration command was actually run.

Local verification on 2026-12-02 passed 36 Rust tests (including PostgreSQL,
OIDC/session/MCP and bank replay regressions), strict Clippy, 84 frontend tests,
strict TypeScript and the 70-layout browser suite. The final static runtime
passed web/MCP/authorization/cache smoke checks and Trivy HIGH/CRITICAL scanning
without exclusions. GitHub checks remain the authoritative check for each PR
revision; these results do not describe the currently deployed Python service.

## Native development

Build the frontend first. From `backend/`, provide `DATABASE_URL`,
`PASSI_AUTH_ENABLED=0` and `APP_PUBLIC_URL=http://localhost:8000` for local synthetic
development, then `cargo run --bin passi-finance`. Do not expose auth-disabled
development outside loopback. `FRONTEND_DIR` defaults to `../frontend-dist`.

Production requires the existing Passi settings and `PASSI_SESSION_SECRET`.
Use a long random secret (at least 32 bytes recommended), retain it on routine
deployments, and rotate it deliberately when invalidating all browser sessions.
`--mcp-only` exposes MCP/metadata/health, not public REST routes. Its internal REST
router still verifies the same caller bearer token.

## Compatibility and rollout

- Existing tenant names, IDs, financial rows, categories, rules, splits and plan
  links remain in place. Migration adds missing defaults needed because the Python
  ORM previously supplied them in application code.
- Existing Python browser cookies require a new login. No user password is stored.
- First observation dates and annotations must survive pending-to-booked merging;
  re-fetching either representation must not change balance or duplicate spend.
- Excluded operations remain in account balances, but not category/report/forecast
  statistics. Monitored-account filtering is unchanged.
- Demo data never enters PostgreSQL. Expired demo credentials must fail rather than
  fall back to a real session cookie.
- Container image includes both web and MCP modes. Existing gateway and bank-egress
  restrictions, read-only filesystems, private networks and key mounts remain.

The PR does not deploy itself. The existing master workflow deploys after merge
only once test/build/security jobs succeed. Before merge, verify the checks, retain
the deployment's database backup, and confirm the existing Passi environment.
Rollback restores the previous image/config; database backups are retained and are
not automatically restored over newer user data.
