# ADR-007: Rust backend and strict TypeScript contracts

## Status

Accepted — implemented on `codex/rust-typescript`; production rollout is separate.

## Date

2026-12-02

## Context

The user selected Rust and TypeScript to replace the Python/JavaScript runtime.
Application data must have explicit fields instead of arbitrary dictionaries,
`Any`, `any`, or unchecked casts. A language change alone does not validate JSON
or protect financial invariants.

## Decision

- Rust/Axum handles browser API, Passi OIDC, Enable Banking synchronization,
  reporting, planning, memory-only demos and MCP. SQLx uses the existing
  owner-specific PostgreSQL schemas; no data is exported to a replacement store.
- `contracts.rs` defines concrete request/response/provider structs and enums.
  Unknown request fields are rejected. Optional bank booking dates distinguish
  missing from explicit null, because those states affect display date selection.
- `rust_decimal::Decimal` represents money. JSON encodes money as decimal strings;
  the frontend uses exact integer minor units for financial arithmetic. Chart
  coordinates may use floating point, but are not stored monetary values.
- `ts-rs` generates TypeScript declarations. Strict TypeScript checks requests;
  Zod checks network responses at runtime, with compile-time compatibility checks
  against generated declarations. CI detects stale generated contracts.
- MCP uses the official Rust SDK. Every tool forwards the caller's bearer token
  through the same authenticated API router, with no privileged owner override.
- Browser cookies contain random opaque tokens. PostgreSQL stores an HMAC-derived
  lookup ID using `PASSI_SESSION_SECRET`. Rotation invalidates lookups; logout and
  expiry are checked against the persistent store. Existing Python signed cookies
  are not accepted: migration requires signing in again.
- Preserve the explicit ADR-003 decision not to require the initiating browser
  cookie for Passi login. Single-use state, nonce, PKCE and signature validation
  remain mandatory. Bank authorization still has its own browser binding.
- Known signing keys stay usable during a temporary JWKS outage for at most one
  hour beyond their five-minute cache lifetime. Unknown keys never use this
  fallback; a successful refresh immediately replaces the key set. Refresh
  failures are rate-limited without blocking validation against fresh keys.
- Live event streams revalidate authorization before notifications and every
  fifteen seconds, so revocation also terminates an already open connection.
- Demo state remains memory-only, browser-scoped and expires at UTC midnight.
  PostgreSQL tenant initialization explicitly rejects demo owners.
- The application image contains a statically linked musl Rust executable and
  built frontend assets on a pinned distroless static base, with CA certificates
  and timezone data but no shell or package manager. Existing key-mount ownership
  and Compose sandbox restrictions remain unchanged.

## Consequences

The active runtime has no Python dependency. Historical Python implementation and
tests remain in the repository as migration references, not shipped in the image.
The deployment keeps its database backup and image/config rollback procedure.
New server defaults are added to existing tables without changing their rows.
Old clients expecting numeric money values must use the generated string contracts.
Compilation cannot prove bank matching, authorization or calculation correctness;
regression, PostgreSQL, browser and independent review checks remain required.

## Sources

- [Axum state-aware middleware](https://docs.rs/axum/0.8.9/axum/middleware/fn.from_fn_with_state.html)
- [SQLx PostgreSQL transactions](https://docs.rs/sqlx/0.8.6/sqlx/struct.Transaction.html)
- [JWT validation settings](https://docs.rs/jsonwebtoken/9.3.1/jsonwebtoken/struct.Validation.html)
- [Official MCP Rust SDK](https://github.com/modelcontextprotocol/rust-sdk)
- [Streamable HTTP transport](https://docs.rs/rmcp/3.12.0/rmcp/transport/streamable_http_server/tower/struct.StreamableHttpService.html)
- [TypeScript exports](https://docs.rs/ts-rs/12.0.1/ts_rs/trait.TS.html)
