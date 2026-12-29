use axum::{
    Json, Router,
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Redirect, Response},
    routing::get,
};
use passi_finance::{AppError, AppState, api, auth, banking, config::Config, events, mcp};
use serde::{Deserialize, Serialize};
use sqlx::postgres::PgPoolOptions;
use std::{sync::Arc, time::Duration};
use tower_http::services::{ServeDir, ServeFile};

#[derive(Serialize, Deserialize)]
struct Health {
    status: String,
    database: String,
}
async fn health(State(state): State<AppState>) -> Result<Json<Health>, AppError> {
    sqlx::query("SELECT 1").execute(&state.pool).await?;
    Ok(Json(Health {
        status: "ok".into(),
        database: "ok".into(),
    }))
}
async fn index(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if auth::identity(&state, &headers).await.is_err() {
        if auth::cookie(&headers, "bank_demo").is_some() {
            return Redirect::to("/auth/demo").into_response();
        }
        if state.config.auth_enabled && auth::cookie(&headers, "finance_sso_skip").is_none() {
            return Redirect::to("/auth/start?return_url=/&prompt=none&remember_device=true")
                .into_response();
        }
        return Redirect::to("/auth/login?return_url=/").into_response();
    }
    match tokio::fs::read(state.config.frontend.join("index.html")).await {
        Ok(body) => (
            [
                (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            body,
        )
            .into_response(),
        Err(_) => StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
}

async fn cache_policy(mut request: Request, next: Next) -> Response {
    let path = request.uri().path().to_owned();
    if path.ends_with(".html")
        || matches!(
            path.as_str(),
            "/" | "/auth/login" | "/auth/demo" | "/privacy" | "/terms"
        )
    {
        request.headers_mut().remove(header::IF_NONE_MATCH);
        request.headers_mut().remove(header::IF_MODIFIED_SINCE);
    }
    let mut response = next.run(request).await;
    let immutable = path.strip_prefix("/static/assets/").is_some_and(|name| {
        let Some((stem, extension)) = name.rsplit_once('.') else {
            return false;
        };
        matches!(extension, "js" | "css" | "svg")
            && !stem.contains('/')
            && stem.rsplit_once('-').is_some_and(|(_, hash)| {
                hash.len() >= 8 && hash.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
            })
    });
    let html = response
        .headers()
        .get(header::CONTENT_TYPE)
        .is_some_and(|v| v.as_bytes().starts_with(b"text/html"));
    if html {
        response.headers_mut().remove(header::ETAG);
        response.headers_mut().remove(header::LAST_MODIFIED);
    }
    let cache = if immutable
        && !html
        && (response.status().is_success() || response.status() == StatusCode::NOT_MODIFIED)
    {
        "public, max-age=31536000, immutable"
    } else {
        "no-store"
    };
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    response.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version") {
        println!("passi-finance {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if args.iter().any(|a| a == "--healthcheck") {
        let response = reqwest::Client::builder()
            .timeout(Duration::from_secs(3))
            .build()?
            .get("http://127.0.0.1:8000/health")
            .send()
            .await?
            .error_for_status()?
            .json::<Health>()
            .await?;
        if response.database != "ok" {
            return Err(std::io::Error::other("Database unavailable").into());
        }
        return Ok(());
    }
    let mcp_only = args.iter().any(|a| a == "--mcp-only");
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    let config = Arc::new(Config::from_env().map_err(std::io::Error::other)?);
    let pool = PgPoolOptions::new()
        .max_connections(12)
        .connect(&config.database_url)
        .await?;
    sqlx::raw_sql("CREATE SCHEMA IF NOT EXISTS control; CREATE TABLE IF NOT EXISTS control.auth_sessions (sid VARCHAR(100) PRIMARY KEY,owner_id VARCHAR(320) NOT NULL,expires_at BIGINT NOT NULL,revoked BOOLEAN NOT NULL DEFAULT false);").execute(&pool).await?;
    let state = AppState {
        pool,
        config: config.clone(),
        http: reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .build()?,
        auth: Arc::new(auth::AuthState::default()),
    };
    banking::initialize(&state).await?;
    let api = api::router()
        .merge(banking::protected_router())
        .route("/api/events", get(events::events))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            passi_finance::demo::middleware,
        ))
        .route_layer(middleware::from_fn_with_state(state.clone(), auth::protect));
    let mcp = mcp::router(state.clone(), api.clone().with_state(state.clone())).route(
        "/.well-known/oauth-protected-resource/mcp",
        get(auth::metadata),
    );
    let app = if mcp_only {
        mcp.route("/health", get(health))
    } else {
        Router::new()
            .merge(mcp)
            .merge(api)
            .merge(banking::public_router())
            .merge(auth::router())
            .route("/", get(index))
            .route("/health", get(health))
            .route_service(
                "/auth/login",
                ServeFile::new(config.frontend.join("login.html")),
            )
            .route_service(
                "/auth/demo",
                ServeFile::new(config.frontend.join("login.html")),
            )
            .route_service(
                "/privacy",
                ServeFile::new(config.frontend.join("privacy.html")),
            )
            .route_service("/terms", ServeFile::new(config.frontend.join("terms.html")))
            .nest_service("/static", ServeDir::new(&config.frontend))
    };
    let app = app
        .layer(middleware::from_fn(cache_policy))
        .with_state(state.clone());
    let app = passi_finance::telemetry_shipper::with_telemetry_layer(
        app,
        if mcp_only { "finance-mcp" } else { "finance" },
        config.auth_enabled,
    );
    if !mcp_only {
        tokio::spawn(banking::auto_sync_loop(state));
    }
    let listener = tokio::net::TcpListener::bind(&config.bind).await?;
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown())
        .await?;
    Ok(())
}

async fn shutdown() {
    #[cfg(unix)]
    {
        if let Ok(mut terminate) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            tokio::select! { _=tokio::signal::ctrl_c()=>{}, _=terminate.recv()=>{} }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;
    #[tokio::test]
    async fn html_is_always_fresh_and_only_successful_hashed_assets_are_immutable() {
        async fn page(headers: HeaderMap) -> Response {
            if headers.contains_key(header::IF_MODIFIED_SINCE) {
                return StatusCode::NOT_MODIFIED.into_response();
            }
            (
                [(header::CONTENT_TYPE, "text/html"), (header::ETAG, "old")],
                "page",
            )
                .into_response()
        }
        let app = Router::new()
            .route("/auth/demo", get(page))
            .route(
                "/static/assets/app-ABCDEFGH.js",
                get(|| async { "const x=1;" }),
            )
            .layer(middleware::from_fn(cache_policy));
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/auth/demo")
                    .header(header::IF_MODIFIED_SINCE, "Wed, 02 Dec 2026 00:00:00 GMT")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(!response.headers().contains_key(header::ETAG));
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/static/assets/app-ABCDEFGH.js")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            "public, max-age=31536000, immutable"
        );
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/static/assets/missing-ABCDEFGH.js")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    }
}
