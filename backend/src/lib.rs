pub mod api;
pub mod auth;
pub mod banking;
pub mod config;
pub mod contracts;
pub mod db;
pub mod demo;
pub mod domain;
pub mod error;
pub mod events;
pub mod mcp;
pub mod telemetry_shipper;
pub use error::AppError;

#[derive(Clone)]
pub struct AppState {
    pub pool: sqlx::PgPool,
    pub config: std::sync::Arc<config::Config>,
    pub http: reqwest::Client,
    pub auth: std::sync::Arc<auth::AuthState>,
}
