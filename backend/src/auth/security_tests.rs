use super::*;
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use jsonwebtoken::{
    EncodingKey, Header, encode,
    jwk::{AlgorithmParameters, CommonParameters, Jwk, RSAKeyParameters, RSAKeyType},
};
use rsa::{PrivateKey, pkcs8::EncodePrivateKey, traits::PublicKeyParts};
use std::{
    collections::BTreeSet,
    sync::{Arc, OnceLock},
};
use tower::ServiceExt;

fn keys() -> &'static (String, Jwk) {
    static KEYS: OnceLock<(String, Jwk)> = OnceLock::new();
    KEYS.get_or_init(|| {
        // Generated only in tests; no persistent private-key fixture or production key.
        let key = PrivateKey::new(&mut getrandom::SysRng, 2048).unwrap();
        let pem = key
            .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
            .unwrap()
            .to_string();
        let jwk = Jwk {
            common: CommonParameters {
                key_id: Some("test-key".into()),
                public_key_use: Some(PublicKeyUse::Signature),
                key_algorithm: Some(KeyAlgorithm::RS256),
                ..Default::default()
            },
            algorithm: AlgorithmParameters::RSA(RSAKeyParameters {
                key_type: RSAKeyType::RSA,
                n: URL_SAFE_NO_PAD.encode(key.n().to_be_bytes_trimmed_vartime()),
                e: URL_SAFE_NO_PAD.encode(key.e().to_be_bytes_trimmed_vartime()),
            }),
        };
        (pem, jwk)
    })
}
fn claims() -> Claims {
    Claims {
        sub: "subject".into(),
        iss: "https://passi.example/openidc".into(),
        aud: Audience::One("https://finance.example/mcp".into()),
        exp: Utc::now().timestamp() + 3600,
        nbf: None,
        iat: Utc::now().timestamp(),
        email: "Owner@Example.test".into(),
        scope: Some("email profile".into()),
        client_id: Some("registered-client".into()),
        jti: Some("unique".into()),
        nonce: None,
        token_use: None,
    }
}
fn sign(claims: &Claims) -> String {
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some("test-key".into());
    encode(
        &header,
        claims,
        &EncodingKey::from_rsa_pem(keys().0.as_bytes()).unwrap(),
    )
    .unwrap()
}
async fn state() -> AppState {
    let config = crate::config::Config {
        database_url: "postgresql://test:test@127.0.0.1:1/test".into(),
        bind: "127.0.0.1:0".into(),
        frontend: "unused".into(),
        auth_enabled: true,
        local_owner: "local".into(),
        issuer: "https://passi.example/openidc".into(),
        authorization_endpoint: "https://passi.example/login".into(),
        token_endpoint: "https://passi.example/token".into(),
        jwks_endpoint: "http://127.0.0.1:1/never-requested".into(),
        resource: "https://finance.example/mcp".into(),
        client_id: "web-client".into(),
        client_secret: String::new(),
        redirect_uri: "https://finance.example/auth/callback".into(),
        public_url: "https://finance.example".into(),
        allowed_emails: BTreeSet::from(["owner@example.test".into()]),
        admin_emails: BTreeSet::from(["owner@example.test".into()]),
        session_seconds: 3600,
        session_secret: "test-session-secret-not-for-production-123".into(),
    };
    let state = AppState {
        pool: sqlx::postgres::PgPoolOptions::new()
            .connect_lazy(&config.database_url)
            .unwrap(),
        config: Arc::new(config),
        http: reqwest::Client::new(),
        auth: Arc::new(AuthState::default()),
    };
    *state.auth.keys.lock().await = Some(CachedKeys {
        jwks: JwkSet {
            keys: vec![keys().1.clone()],
        },
        expires: Instant::now() + Duration::from_secs(300),
    });
    state
}
#[tokio::test]
async fn validates_signature_issuer_resource_scope_expiry_and_allowlist() {
    let state = state().await;
    assert_eq!(
        verify(&state, &sign(&claims()), true).await.unwrap().email,
        "owner@example.test"
    );
    let cases: Vec<fn(&mut Claims)> = vec![
        |c| c.iss = "https://attacker.example".into(),
        |c| c.aud = Audience::One("web-client".into()),
        |c| c.aud = Audience::Many(vec!["https://finance.example/mcp".into()]),
        |c| c.email = "other@example.test".into(),
        |c| c.scope = Some("profile".into()),
        |c| c.jti = None,
        |c| c.client_id = None,
        |c| c.exp = Utc::now().timestamp() - 1,
        |c| c.nbf = Some(Utc::now().timestamp() + 3600),
        |c| c.iat = Utc::now().timestamp() + 3600,
        |c| c.sub = String::new(),
    ];
    for edit in cases {
        let mut c = claims();
        edit(&mut c);
        assert!(verify(&state, &sign(&c), true).await.is_err());
    }
    let mut token = sign(&claims()).into_bytes();
    let i = token.len() - 10;
    token[i] = if token[i] == b'A' { b'B' } else { b'A' };
    assert!(
        verify(&state, &String::from_utf8(token).unwrap(), true)
            .await
            .is_err()
    );
    let mut c = claims();
    c.aud = Audience::One("web-client".into());
    c.scope = None;
    c.jti = None;
    c.client_id = None;
    assert!(verify(&state, &sign(&c), false).await.is_ok());
}
#[tokio::test]
async fn signed_disallowed_identity_is_forbidden_but_bearer_remains_unauthorized() {
    let state = state().await;
    let mut c = claims();
    c.email = "other@example.test".into();
    assert_eq!(
        verify(&state, &sign(&c), true).await.err().unwrap().0,
        StatusCode::UNAUTHORIZED
    );
    c.aud = Audience::One(state.config.client_id.clone());
    assert_eq!(
        verify(&state, &sign(&c), false).await.err().unwrap().0,
        StatusCode::FORBIDDEN
    );
    c.iss = "https://attacker.example".into();
    assert_eq!(
        verify(&state, &sign(&c), false).await.err().unwrap().0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn callback_rejects_missing_expired_and_consumed_state_without_exchange() {
    let state = state().await;
    for (id, expires) in [
        ("expired", Instant::now() - Duration::from_secs(1)),
        ("cancelled", Instant::now() + Duration::from_secs(600)),
    ] {
        state.auth.pending.lock().await.insert(
            id.into(),
            PendingLogin {
                verifier: random_token(),
                nonce: random_token(),
                return_url: "/".into(),
                remember: false,
                silent: false,
                expires,
            },
        );
    }
    let error = callback(
        State(state.clone()),
        Query(CallbackQuery {
            code: None,
            state: Some("cancelled".into()),
            error: Some("access_denied".into()),
        }),
        HeaderMap::new(),
    )
    .await
    .unwrap_err();
    assert_eq!(error.0, StatusCode::UNAUTHORIZED);
    assert!(!state.auth.pending.lock().await.contains_key("cancelled"));
    for id in [
        None,
        Some(""),
        Some("unknown"),
        Some("expired"),
        Some("expired"),
        Some("cancelled"),
    ] {
        let error = callback(
            State(state.clone()),
            Query(CallbackQuery {
                code: Some("code-must-not-be-exchanged".into()),
                state: id.map(str::to_owned),
                error: None,
            }),
            HeaderMap::new(),
        )
        .await
        .unwrap_err();
        assert_eq!(error.0, StatusCode::BAD_REQUEST);
    }
    assert!(!state.auth.pending.lock().await.contains_key("expired"));
}

#[tokio::test]
async fn bearer_never_falls_back_to_cookie_and_duplicate_headers_are_rejected() {
    let state = state().await;
    let mut headers = HeaderMap::new();
    headers.insert(
        header::COOKIE,
        HeaderValue::from_static("finance_session=valid-looking-cookie"),
    );
    headers.insert(
        header::AUTHORIZATION,
        HeaderValue::from_static("Bearer invalid"),
    );
    assert_eq!(
        identity(&state, &headers).await.unwrap_err().0,
        StatusCode::UNAUTHORIZED
    );
    headers.insert(
        header::AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {}", sign(&claims()))).unwrap(),
    );
    assert!(identity(&state, &headers).await.is_ok());
    headers.append(
        header::AUTHORIZATION,
        HeaderValue::from_static("Bearer second"),
    );
    assert_eq!(
        identity(&state, &headers).await.unwrap_err().0,
        StatusCode::UNAUTHORIZED
    );
}
#[tokio::test]
async fn key_use_and_algorithm_are_enforced() {
    let state = state().await;
    state.auth.keys.lock().await.as_mut().unwrap().jwks.keys[0]
        .common
        .public_key_use = Some(PublicKeyUse::Encryption);
    assert!(verify(&state, &sign(&claims()), true).await.is_err());
    let mut cache = state.auth.keys.lock().await;
    let key = &mut cache.as_mut().unwrap().jwks.keys[0];
    key.common.public_key_use = Some(PublicKeyUse::Signature);
    key.common.key_algorithm = Some(KeyAlgorithm::RS512);
    drop(cache);
    assert!(verify(&state, &sign(&claims()), true).await.is_err());
}

#[tokio::test]
async fn jwks_failure_is_backed_off_without_blocking_cached_keys() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let mut state = state().await;
    let count = Arc::new(AtomicUsize::new(0));
    let requests = count.clone();
    let app = Router::new().route(
        "/jwks",
        get(move || {
            let requests = requests.clone();
            async move {
                requests.fetch_add(1, Ordering::SeqCst);
                StatusCode::SERVICE_UNAVAILABLE
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    Arc::make_mut(&mut state.config).jwks_endpoint = format!("http://{address}/jwks");
    assert!(signing_key(&state, "unknown").await.is_err());
    assert!(signing_key(&state, "another").await.is_err());
    assert!(verify(&state, &sign(&claims()), true).await.is_ok());
    assert_eq!(count.load(Ordering::SeqCst), 1);
    state.auth.keys.lock().await.as_mut().unwrap().expires =
        Instant::now() - Duration::from_secs(1);
    assert!(verify(&state, &sign(&claims()), true).await.is_ok());
    *state.auth.refresh.lock().await = None;
    assert!(verify(&state, &sign(&claims()), true).await.is_ok());
    assert_eq!(count.load(Ordering::SeqCst), 2);
    state.auth.keys.lock().await.as_mut().unwrap().expires =
        Instant::now() - Duration::from_secs(3601);
    assert!(verify(&state, &sign(&claims()), true).await.is_err());
    server.abort();
}

#[tokio::test]
async fn pending_login_capacity_evicts_oldest_instead_of_locking_out_new_logins() {
    let state = state().await;
    for i in 0..1024 {
        state.auth.pending.lock().await.insert(
            i.to_string(),
            PendingLogin {
                verifier: random_token(),
                nonce: random_token(),
                return_url: "/".into(),
                remember: false,
                silent: false,
                expires: Instant::now() + Duration::from_secs(60 + i),
            },
        );
    }
    let response = start(
        State(state.clone()),
        Query(LoginQuery {
            return_url: "/".into(),
            remember_device: false,
            prompt: None,
        }),
    )
    .await
    .unwrap();
    assert!(response.status().is_redirection());
    let pending = state.auth.pending.lock().await;
    assert_eq!(pending.len(), 1024);
    assert!(!pending.contains_key("0"));
}

#[tokio::test]
#[ignore = "requires isolated TEST_DATABASE_URL PostgreSQL"]
async fn oidc_callback_session_remember_logout_and_replay() {
    let mut state = state().await;
    let url = std::env::var("TEST_DATABASE_URL").unwrap();
    assert!(url.contains("localhost") || url.contains("127.0.0.1"));
    state.pool = sqlx::postgres::PgPoolOptions::new()
        .connect(&url)
        .await
        .unwrap();
    Arc::make_mut(&mut state.config).database_url = url;
    sqlx::raw_sql("CREATE SCHEMA IF NOT EXISTS control; CREATE TABLE IF NOT EXISTS control.auth_sessions(sid VARCHAR(100) PRIMARY KEY,owner_id VARCHAR(320) NOT NULL,expires_at BIGINT NOT NULL,revoked BOOLEAN NOT NULL DEFAULT false)").execute(&state.pool).await.unwrap();
    let nonce = random_token();
    let flow = random_token();
    let mut id = claims();
    id.aud = Audience::One(state.config.client_id.clone());
    id.nonce = Some(nonce.clone());
    let id_token = sign(&id);
    #[derive(Serialize)]
    struct Tokens {
        id_token: String,
    }
    let app = Router::new().route(
        "/token",
        axum::routing::post(move || {
            let id_token = id_token.clone();
            async move { Json(Tokens { id_token }) }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    Arc::make_mut(&mut state.config).token_endpoint = format!("http://{address}/token");
    state.auth.pending.lock().await.insert(
        flow.clone(),
        PendingLogin {
            verifier: random_token(),
            nonce,
            return_url: "/#accounts".into(),
            remember: true,
            silent: false,
            expires: Instant::now() + Duration::from_secs(600),
        },
    );
    let response = callback(
        State(state.clone()),
        Query(CallbackQuery {
            code: Some("one-use-code".into()),
            state: Some(flow.clone()),
            error: None,
        }),
        HeaderMap::new(),
    )
    .await
    .unwrap();
    assert_eq!(
        response.headers().get(header::LOCATION).unwrap(),
        "/#accounts"
    );
    let set_cookie = response
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(set_cookie.contains("Max-Age=2592000"));
    assert!(set_cookie.contains("HttpOnly; Secure; SameSite=Lax"));
    let mut headers = HeaderMap::new();
    headers.insert(
        header::COOKIE,
        HeaderValue::from_str(set_cookie.split(';').next().unwrap()).unwrap(),
    );
    assert_eq!(
        identity(&state, &headers).await.unwrap().0,
        "owner@example.test"
    );
    assert!(
        callback(
            State(state.clone()),
            Query(CallbackQuery {
                code: Some("one-use-code".into()),
                state: Some(flow),
                error: None,
            }),
            HeaderMap::new(),
        )
        .await
        .is_err()
    );
    use futures_util::StreamExt;
    let response = crate::events::events(
        State(state.clone()),
        axum::Extension(Owner("owner@example.test".into())),
        headers.clone(),
    )
    .await
    .unwrap();
    assert_eq!(response.headers().get("x-accel-buffering").unwrap(), "no");
    let mut stream = response.into_body().into_data_stream();
    let first = tokio::time::timeout(Duration::from_secs(2), stream.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(String::from_utf8_lossy(&first).contains("event: changed"));
    logout(State(state.clone()), headers.clone()).await.unwrap();
    sqlx::query("SELECT pg_notify('data_changed','owner@example.test')")
        .execute(&state.pool)
        .await
        .unwrap();
    let expired = tokio::time::timeout(Duration::from_secs(2), stream.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(String::from_utf8_lossy(&expired).contains("event: expired"));
    assert_eq!(
        identity(&state, &headers).await.unwrap_err().0,
        StatusCode::UNAUTHORIZED
    );
    server.abort();
}

#[tokio::test]
async fn demo_expiry_never_falls_back_and_session_secret_rotation_changes_lookup() {
    let mut state = state().await;
    let token = random_token();
    let owner = format!("demo:{token}");
    crate::demo::create(owner.clone()).await.unwrap();
    let mut headers = HeaderMap::new();
    headers.insert(
        header::COOKIE,
        HeaderValue::from_str(&format!(
            "bank_demo={token}; finance_session=some-real-session"
        ))
        .unwrap(),
    );
    assert_eq!(identity(&state, &headers).await.unwrap().0, owner);
    crate::demo::remove(&owner).await;
    assert_eq!(
        identity(&state, &headers).await.unwrap_err().0,
        StatusCode::UNAUTHORIZED
    );
    let first = session_id(&state, "random-cookie-token").unwrap();
    assert_ne!(first, "random-cookie-token");
    Arc::make_mut(&mut state.config).session_secret = "another-test-secret-123456789012345".into();
    assert_ne!(first, session_id(&state, "random-cookie-token").unwrap());
}
#[tokio::test]
async fn mcp_requires_passi_and_exposes_concrete_tools() {
    let state = state().await;
    let api = crate::api::router()
        .route_layer(axum::middleware::from_fn_with_state(state.clone(), protect))
        .with_state(state.clone());
    let app = crate::mcp::router(state.clone(), api).with_state(state);
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#;
    let request = || {
        Request::builder()
            .method("POST")
            .uri("/mcp")
            .header("host", "finance.example")
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2025-03-26")
    };
    let response = app
        .clone()
        .oneshot(request().body(Body::from(body)).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert!(response.headers().contains_key(header::WWW_AUTHENTICATE));
    let response = app
        .clone()
        .oneshot(
            request()
                .header("authorization", format!("Bearer {}", sign(&claims())))
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    assert_eq!(
        status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    #[derive(Deserialize)]
    struct Tool {
        name: String,
    }
    #[derive(Deserialize)]
    struct ResultTools {
        tools: Vec<Tool>,
    }
    #[derive(Deserialize)]
    struct Rpc {
        result: ResultTools,
    }
    let result: Rpc = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(result.result.tools.len(), 16);
    assert!(
        result
            .result
            .tools
            .iter()
            .any(|t| t.name == "get_transactions")
    );
    let response = app
        .oneshot(
            request()
                .header("authorization", format!("Bearer {}", sign(&claims())))
                .header("origin", "https://evil.example")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn slo_rejects_cross_site_and_validates_return_url() {
    let st = state().await;
    let app = router().with_state(st.clone());

    let cross = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/auth/slo?return_url=https://passi.example/")
                .header("sec-fetch-site", "cross-site")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cross.status(), StatusCode::FORBIDDEN);

    let ok = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/auth/slo?return_url=https://passi.example/mailler/")
                .header("sec-fetch-site", "same-site")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        ok.headers().get(header::LOCATION).unwrap(),
        "https://passi.example/mailler/"
    );

    let evil = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/auth/slo?return_url=https://evil.test/phish")
                .header("sec-fetch-site", "same-site")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(evil.status(), StatusCode::SEE_OTHER);
    assert_eq!(evil.headers().get(header::LOCATION).unwrap(), "/auth/login");

    let silent_start = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/auth/start?return_url=/&prompt=none")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(silent_start.status(), StatusCode::SEE_OTHER);
    let loc = silent_start
        .headers()
        .get(header::LOCATION)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(loc.contains("prompt=none"), "{loc}");
    let parsed = reqwest::Url::parse(loc).unwrap();
    let state_param = parsed
        .query_pairs()
        .find(|(k, _)| k == "state")
        .unwrap()
        .1
        .into_owned();
    let silent_cb = app
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/auth/callback?error=login_required&state={state_param}"
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(silent_cb.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        silent_cb.headers().get(header::LOCATION).unwrap(),
        "/auth/login?return_url=%2F&sso=none"
    );
    let cookies: Vec<&str> = silent_cb
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .collect();
    assert!(cookies.iter().any(|c| c.starts_with("finance_sso_skip=1;")));
}
