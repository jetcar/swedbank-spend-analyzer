# Swedbank Spend Analyzer

Personal finance dashboard for importing bank transactions through Enable Banking,
categorizing expenses, planning monthly budgets, and exposing the same data through
an OAuth-protected MCP endpoint.

Production service: [finance.passi.cloud](https://finance.passi.cloud/)

## Development

Runtime: Rust backend (Axum/SQLx), strict TypeScript frontend. API DTOs live in
`backend/src/contracts.rs`; checked-in TypeScript declarations are generated from
them. Monetary JSON fields are decimal strings, never floating-point amounts.

Requirements: Docker Compose and Node.js 24 or newer. Native backend development
also needs Rust 1.100.1 and PostgreSQL.

```bash
cp .env.example .env
docker compose up --build
npm ci
npm run typecheck
npm test
cd backend
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

Never commit `.env`, bank certificates, private keys, access tokens, production
exports, or generated `graphify-out` data. See [SECURITY.md](SECURITY.md) for
vulnerability reporting.

## Documentation

- [Deployment](DEPLOYMENT.md)
- [MCP integration](MCP.md)
- [Network security](SECURITY-NETWORK.md)
- [Container security](SECURITY-IMAGES.md)
- [Rust / TypeScript migration and verification](docs/rust-typescript-migration.md)
- [Shared Python behavior tests for both backends](docs/backend-parity-tests.md)

## License

No license has been selected yet. Public availability does not grant permission to
copy, modify, or redistribute the code.
