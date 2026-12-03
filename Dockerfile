FROM node:24-alpine@sha256:da569d43a16b0fb87cfd57abdbf55e8bf7175a19683ebca4328bbddb68061a4c AS frontend
WORKDIR /build
COPY package.json package-lock.json ./
RUN npm ci
COPY scripts/build-frontend.mjs ./scripts/build-frontend.mjs
COPY tsconfig.json ./tsconfig.json
COPY backend/bindings ./backend/bindings
COPY app/static ./app/static
RUN npm run build

# The Alpine Rust toolchain links musl statically; no shared OS libraries are needed.
FROM rust:1.100.0-alpine@sha256:8d0e82abfdf9a38071e07cabc5afba4ddbe077631a80e4e742a760c38beadc33 AS backend
RUN apk add --no-cache musl-dev
WORKDIR /build/backend
COPY backend/Cargo.toml backend/Cargo.lock ./
COPY backend/src ./src
RUN cargo build --locked --release --bin passi-finance

# Includes CA certificates and timezone data, but no shell/package manager.
# Standalone containers run unprivileged; Compose documents legacy key-mount overrides.
FROM gcr.io/distroless/static-debian13:latest@sha256:4c2cd1dee442c9a99924a378c7c126fac8fef14771579ef567c3f2bdd7a5122a
WORKDIR /app
ENV BIND_ADDRESS=0.0.0.0:8000 FRONTEND_DIR=/app/frontend-dist RUST_LOG=info
COPY --from=backend /build/backend/target/release/passi-finance /usr/local/bin/passi-finance
COPY --from=frontend /build/frontend-dist ./frontend-dist
USER 65532:65532
CMD ["passi-finance"]
