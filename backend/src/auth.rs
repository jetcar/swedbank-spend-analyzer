use crate::{AppError, AppState};
use axum::{
    Json, Router,
    extract::{Query, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Redirect, Response},
    routing::get,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::Utc;
use hmac::{Hmac, Mac};
use jsonwebtoken::{
    Algorithm, DecodingKey, Validation, decode, decode_header,
    jwk::{JwkSet, KeyAlgorithm, KeyOperations, PublicKeyUse},
};
use rand::{RngCore, rngs::OsRng};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

#[derive(Clone, Debug)]
pub struct Owner(pub String);

pub struct PendingLogin {
    verifier: String,
    nonce: String,
    return_url: String,
    remember: bool,
    silent: bool,
    expires: Instant,
}

#[derive(Default)]
pub struct AuthState {
    pending: Mutex<HashMap<String, PendingLogin>>,
    keys: Mutex<Option<CachedKeys>>,
    refresh: Mutex<Option<Instant>>,
}
struct CachedKeys {
    jwks: JwkSet,
    expires: Instant,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Audience {
    One(String),
    Many(Vec<String>),
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Claims {
    pub sub: String,
    pub iss: String,
    pub aud: Audience,
    pub exp: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nbf: Option<i64>,
    pub iat: i64,
    pub email: String,
    pub nonce: Option<String>,
    pub scope: Option<String>,
    pub client_id: Option<String>,
    pub token_use: Option<String>,
    pub jti: Option<String>,
}

pub fn random_token() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}
pub fn safe_return(value: &str) -> &str {
    if value.starts_with('/') && !value.starts_with("//") && !value.contains(['\\', '\r', '\n']) {
        value
    } else {
        "/"
    }
}
pub fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|v| {
            let (key, value) = v.trim().split_once('=')?;
            (key == name).then(|| value.to_owned())
        })
}
fn unauthorized() -> AppError {
    AppError(StatusCode::UNAUTHORIZED, "Authentication required".into())
}
fn session_id(state: &AppState, token: &str) -> Result<String, AppError> {
    let mut mac = Hmac::<Sha256>::new_from_slice(state.config.session_secret.as_bytes())
        .map_err(|_| unauthorized())?;
    mac.update(token.as_bytes());
    Ok(URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes()))
}

async fn cached_key(state: &AppState, kid: &str) -> Option<jsonwebtoken::jwk::Jwk> {
    cached_key_with_grace(state, kid, Duration::ZERO).await
}
async fn cached_key_with_grace(
    state: &AppState,
    kid: &str,
    grace: Duration,
) -> Option<jsonwebtoken::jwk::Jwk> {
    state
        .auth
        .keys
        .lock()
        .await
        .as_ref()
        .filter(|c| c.expires + grace > Instant::now())
        .and_then(|c| c.jwks.find(kid))
        .cloned()
}
async fn signing_key(state: &AppState, kid: &str) -> Result<jsonwebtoken::jwk::Jwk, AppError> {
    if let Some(key) = cached_key(state, kid).await {
        return Ok(key);
    }
    // Cached valid keys never wait for a network refresh triggered by another kid.
    let mut refresh = state.auth.refresh.lock().await;
    if let Some(key) = cached_key(state, kid).await {
        return Ok(key);
    }
    if refresh.is_some_and(|last| last.elapsed() < Duration::from_secs(30)) {
        return cached_key_with_grace(state, kid, Duration::from_secs(3600))
            .await
            .ok_or_else(unauthorized);
    }
    *refresh = Some(Instant::now());
    let fetched = async {
        state
            .http
            .get(&state.config.jwks_endpoint)
            .timeout(Duration::from_secs(15))
            .send()
            .await?
            .error_for_status()?
            .json::<JwkSet>()
            .await
    }
    .await;
    let jwks = match fetched {
        Ok(jwks) => jwks,
        Err(error) => {
            return cached_key_with_grace(state, kid, Duration::from_secs(3600))
                .await
                .ok_or_else(|| error.into());
        }
    };
    let key = jwks.find(kid).cloned();
    *state.auth.keys.lock().await = Some(CachedKeys {
        jwks,
        expires: Instant::now() + Duration::from_secs(300),
    });
    key.ok_or_else(unauthorized)
}
pub async fn verify(state: &AppState, token: &str, access: bool) -> Result<Claims, AppError> {
    if token.len() > 16384 {
        return Err(unauthorized());
    }
    let header = decode_header(token).map_err(|_| unauthorized())?;
    if header.alg != Algorithm::RS256 {
        return Err(unauthorized());
    }
    let kid = header.kid.ok_or_else(unauthorized)?;
    if kid.is_empty() || kid.len() > 200 {
        return Err(unauthorized());
    }
    let jwk = signing_key(state, &kid).await?;
    if jwk
        .common
        .public_key_use
        .as_ref()
        .is_some_and(|u| *u != PublicKeyUse::Signature)
        || jwk
            .common
            .key_algorithm
            .is_some_and(|a| a != KeyAlgorithm::RS256)
        || jwk
            .common
            .key_operations
            .as_ref()
            .is_some_and(|ops| !ops.contains(&KeyOperations::Verify))
    {
        return Err(unauthorized());
    }
    let key = DecodingKey::from_jwk(&jwk).map_err(|_| unauthorized())?;
    let mut validation = Validation::new(Algorithm::RS256);
    validation.validate_nbf = true;
    validation.leeway = 0;
    validation.set_issuer(&[&state.config.issuer]);
    validation.set_audience(&[if access {
        &state.config.resource
    } else {
        &state.config.client_id
    }]);
    validation.set_required_spec_claims(&["sub", "iss", "aud", "exp", "iat"]);
    let mut claims = decode::<Claims>(token, &key, &validation)
        .map_err(|_| unauthorized())?
        .claims;
    claims.email = claims.email.trim().to_lowercase();
    if claims.sub.is_empty() || claims.iat > Utc::now().timestamp() {
        return Err(unauthorized());
    }
    if !state.config.allowed_emails.contains(&claims.email) {
        return Err(if access {
            unauthorized()
        } else {
            AppError(
                StatusCode::FORBIDDEN,
                "This Passi account is not allowed".into(),
            )
        });
    }
    if access
        && (!claims
            .scope
            .as_deref()
            .is_some_and(|s| s.split_whitespace().any(|v| v == "email"))
            || claims.client_id.as_deref().is_none_or(str::is_empty)
            || claims.jti.as_deref().is_none_or(str::is_empty)
            || !matches!(&claims.aud, Audience::One(aud) if aud == &state.config.resource))
    {
        return Err(unauthorized());
    }
    Ok(claims)
}

pub async fn identity(state: &AppState, headers: &HeaderMap) -> Result<Owner, AppError> {
    if !headers.contains_key(header::AUTHORIZATION)
        && let Some(token) = cookie(headers, "bank_demo")
    {
        let owner = format!("demo:{token}");
        crate::demo::assert_active(&owner).await?;
        return Ok(Owner(owner));
    }
    if !state.config.auth_enabled {
        return Ok(Owner(state.config.local_owner.clone()));
    }
    if headers.contains_key(header::AUTHORIZATION) {
        if headers.get_all(header::AUTHORIZATION).iter().count() != 1 {
            return Err(unauthorized());
        }
        let authorization = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(unauthorized)?;
        let (scheme, token) = authorization.split_once(' ').ok_or_else(unauthorized)?;
        if !scheme.eq_ignore_ascii_case("bearer") || token.trim().is_empty() {
            return Err(unauthorized());
        }
        return Ok(Owner(verify(state, token.trim(), true).await?.email));
    }
    let sid = cookie(headers, "finance_session").ok_or_else(unauthorized)?;
    let owner = sqlx::query_scalar::<_, String>("SELECT owner_id FROM control.auth_sessions WHERE sid=$1 AND revoked=false AND expires_at>$2")
        .bind(session_id(state,&sid)?).bind(Utc::now().timestamp()).fetch_optional(&state.pool).await?.ok_or_else(unauthorized)?;
    if !state.config.allowed_emails.contains(&owner) {
        return Err(unauthorized());
    }
    Ok(Owner(owner))
}

pub async fn protect(State(state): State<AppState>, mut request: Request, next: Next) -> Response {
    if !matches!(
        *request.method(),
        axum::http::Method::GET | axum::http::Method::HEAD | axum::http::Method::OPTIONS
    ) {
        if request
            .headers()
            .get("sec-fetch-site")
            .is_some_and(|v| v == "cross-site")
        {
            return StatusCode::FORBIDDEN.into_response();
        }
        if let Some(origin) = request.headers().get(header::ORIGIN)
            && origin.to_str().ok() != Some(state.config.public_url.as_str())
        {
            return StatusCode::FORBIDDEN.into_response();
        }
    }
    match identity(&state, request.headers()).await {
        Ok(owner) => {
            request.extensions_mut().insert(owner);
            next.run(request).await
        }
        Err(error) => {
            let mut response = error.into_response();
            challenge(&state, &mut response);
            response
        }
    }
}

fn challenge(state: &AppState, response: &mut Response) {
    if let Ok(value) = HeaderValue::from_str(&format!(
        "Bearer resource_metadata=\"{}/.well-known/oauth-protected-resource/mcp\", error=\"invalid_token\"",
        state.config.public_url
    )) {
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, value);
    }
}
pub async fn protect_mcp(State(state): State<AppState>, request: Request, next: Next) -> Response {
    // A browser session is not an MCP credential; no trusted-owner shortcut exists.
    if !state.config.auth_enabled || !request.headers().contains_key(header::AUTHORIZATION) {
        let mut response = unauthorized().into_response();
        challenge(&state, &mut response);
        return response;
    }
    protect(State(state), request, next).await
}
#[derive(Serialize)]
pub struct ResourceMetadata {
    resource: String,
    authorization_servers: Vec<String>,
    scopes_supported: Vec<&'static str>,
    bearer_methods_supported: Vec<&'static str>,
}
pub async fn metadata(State(state): State<AppState>) -> Json<ResourceMetadata> {
    Json(ResourceMetadata {
        resource: state.config.resource.clone(),
        authorization_servers: vec![state.config.issuer.clone()],
        scopes_supported: vec!["email"],
        bearer_methods_supported: vec!["header"],
    })
}

#[derive(Default, Deserialize)]
pub struct LoginQuery {
    #[serde(default)]
    return_url: String,
    #[serde(default)]
    remember_device: bool,
    #[serde(default)]
    prompt: Option<String>,
}
#[derive(Default, Deserialize)]
pub struct SloQuery {
    #[serde(default)]
    return_url: String,
}
#[derive(Deserialize)]
pub struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}
#[derive(Serialize)]
struct AuthorizationQuery<'a> {
    client_id: &'a str,
    redirect_uri: &'a str,
    response_type: &'a str,
    scope: &'a str,
    state: &'a str,
    nonce: &'a str,
    code_challenge: String,
    code_challenge_method: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    prompt: Option<&'a str>,
}
#[derive(Serialize)]
struct TokenRequest<'a> {
    grant_type: &'a str,
    client_id: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    client_secret: &'a str,
    code: &'a str,
    redirect_uri: &'a str,
    code_verifier: &'a str,
}
#[derive(Deserialize)]
struct TokenResponse {
    id_token: String,
}
#[derive(Serialize)]
struct AuthStatus {
    enabled: bool,
    authenticated: bool,
    demo: bool,
    email: Option<String>,
    is_admin: bool,
}

async fn start(
    State(state): State<AppState>,
    Query(query): Query<LoginQuery>,
) -> Result<Response, AppError> {
    if !state.config.auth_enabled {
        return Ok(Redirect::to(safe_return(&query.return_url)).into_response());
    }
    let id = random_token();
    let verifier = random_token();
    let nonce = random_token();
    let prompt = match query.prompt.as_deref().map(str::trim) {
        Some("none") => Some("none"),
        Some("login") => Some("login"),
        _ => None,
    };
    let request = state
        .http
        .get(&state.config.authorization_endpoint)
        .query(&AuthorizationQuery {
            client_id: &state.config.client_id,
            redirect_uri: &state.config.redirect_uri,
            response_type: "code",
            scope: "openid profile email",
            state: &id,
            nonce: &nonce,
            code_challenge: URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())),
            code_challenge_method: "S256",
            prompt,
        })
        .build()?;
    let mut pending = state.auth.pending.lock().await;
    pending.retain(|_, v| v.expires > Instant::now());
    if pending.len() >= 1024
        && let Some(oldest) = pending
            .iter()
            .min_by_key(|(_, p)| p.expires)
            .map(|(key, _)| key.clone())
    {
        pending.remove(&oldest);
    }
    pending.insert(
        id,
        PendingLogin {
            verifier,
            nonce,
            return_url: safe_return(&query.return_url).to_owned(),
            remember: query.remember_device,
            silent: prompt == Some("none"),
            expires: Instant::now() + Duration::from_secs(600),
        },
    );
    Ok(Redirect::to(request.url().as_str()).into_response())
}

fn sso_skip_cookie(state: &AppState, max_age: u32) -> HeaderValue {
    let secure = if state.config.public_url.starts_with("https://") {
        "; Secure"
    } else {
        ""
    };
    let val = if max_age == 0 {
        format!("finance_sso_skip=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0{secure}")
    } else {
        format!("finance_sso_skip=1; HttpOnly; SameSite=Lax; Path=/; Max-Age={max_age}{secure}")
    };
    HeaderValue::from_str(&val).unwrap_or_else(|_| {
        HeaderValue::from_static("finance_sso_skip=1; HttpOnly; SameSite=Lax; Path=/; Max-Age=15")
    })
}

fn url_encode(value: &str) -> String {
    value
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

pub fn safe_slo_return(state: &AppState, raw: &str) -> String {
    let raw = raw.trim();
    if raw.is_empty() || raw.chars().any(char::is_control) {
        return "/auth/login".into();
    }
    if raw.starts_with('/') && !raw.starts_with("//") && !raw.contains(['\\', '\r', '\n']) {
        return raw.to_owned();
    }
    if let Ok(parsed) = reqwest::Url::parse(raw)
        && parsed.scheme() == "https"
        && parsed.username().is_empty()
        && parsed.password().is_none()
    {
        let origin = parsed.origin();
        let allowed_public = reqwest::Url::parse(&state.config.public_url)
            .ok()
            .is_some_and(|u| u.origin() == origin);
        let allowed_issuer = reqwest::Url::parse(&state.config.issuer)
            .ok()
            .is_some_and(|u| u.origin() == origin);
        if allowed_public || allowed_issuer {
            return parsed.into();
        }
    }
    "/auth/login".into()
}

async fn callback(
    State(state): State<AppState>,
    Query(query): Query<CallbackQuery>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    if let Some(error) = query.error.filter(|error| !error.is_empty()) {
        let removed = match query.state {
            Some(id) => state.auth.pending.lock().await.remove(&id),
            None => None,
        };
        if let Some(pending) = removed.filter(|p| p.silent) {
            let target = format!(
                "/auth/login?return_url={}&sso=none",
                url_encode(&pending.return_url)
            );
            let mut response = Redirect::to(&target).into_response();
            response
                .headers_mut()
                .append(header::SET_COOKIE, sso_skip_cookie(&state, 15));
            return Ok(response);
        }
        return Err(AppError(
            StatusCode::UNAUTHORIZED,
            format!("Passi authorization failed: {error}"),
        ));
    }
    let incomplete = || {
        AppError(
            StatusCode::BAD_REQUEST,
            "Passi authorization callback is incomplete".into(),
        )
    };
    let id = query
        .state
        .filter(|id| !id.is_empty())
        .ok_or_else(incomplete)?;
    let code = query
        .code
        .filter(|code| !code.is_empty())
        .ok_or_else(incomplete)?;
    let invalid_state = || {
        AppError(
            StatusCode::BAD_REQUEST,
            "Invalid or expired Passi authorization state".into(),
        )
    };
    let pending = state
        .auth
        .pending
        .lock()
        .await
        .remove(&id)
        .ok_or_else(invalid_state)?;
    // ADR-003 deliberately permits completing Passi login in another browser.
    // Single-use state, nonce, code exchange and PKCE still bind the OIDC flow.
    if pending.expires < Instant::now() {
        return Err(invalid_state());
    }
    let tokens = state
        .http
        .post(&state.config.token_endpoint)
        .form(&TokenRequest {
            grant_type: "authorization_code",
            client_id: &state.config.client_id,
            client_secret: &state.config.client_secret,
            code: &code,
            redirect_uri: &state.config.redirect_uri,
            code_verifier: &pending.verifier,
        })
        .send()
        .await?
        .error_for_status()?
        .json::<TokenResponse>()
        .await?;
    let claims = verify(&state, &tokens.id_token, false).await?;
    if claims.nonce.as_deref() != Some(&pending.nonce) {
        return Err(unauthorized());
    }
    let sid = random_token();
    let lifetime = if pending.remember {
        30 * 24 * 3600
    } else {
        state.config.session_seconds
    };
    sqlx::query("INSERT INTO control.auth_sessions(sid,owner_id,expires_at,revoked) VALUES ($1,$2,$3,false)")
        .bind(session_id(&state,&sid)?).bind(&claims.email).bind(Utc::now().timestamp()+lifetime).execute(&state.pool).await?;
    let mut response = Redirect::to(&pending.return_url).into_response();
    let max_age = if pending.remember {
        format!("; Max-Age={lifetime}")
    } else {
        String::new()
    };
    response.headers_mut().append(
        header::SET_COOKIE,
        HeaderValue::from_str(&format!(
            "finance_session={sid}; HttpOnly; Secure; SameSite=Lax; Path=/{max_age}"
        ))
        .map_err(|_| unauthorized())?,
    );
    if cookie(&headers, "finance_sso_skip").is_some() {
        response
            .headers_mut()
            .append(header::SET_COOKIE, sso_skip_cookie(&state, 0));
    }
    Ok(response)
}
async fn revoke_local_sessions(state: &AppState, headers: &HeaderMap) -> Result<(), AppError> {
    if let Some(sid) = cookie(headers, "finance_session") {
        let _ = sqlx::query("UPDATE control.auth_sessions SET revoked=true WHERE sid=$1")
            .bind(session_id(state, &sid)?)
            .execute(&state.pool)
            .await;
    }
    if let Some(token) = cookie(headers, "bank_demo") {
        crate::demo::remove(&format!("demo:{token}")).await;
    }
    Ok(())
}
fn append_logout_cookies(state: &AppState, response: &mut Response) {
    let secure = if state.config.public_url.starts_with("https://") {
        "; Secure"
    } else {
        ""
    };
    if let Ok(v) = HeaderValue::from_str(&format!(
        "finance_session=; HttpOnly{secure}; SameSite=Lax; Path=/; Max-Age=0"
    )) {
        response.headers_mut().append(header::SET_COOKIE, v);
    }
    if let Ok(v) = HeaderValue::from_str(&format!(
        "bank_demo=; HttpOnly{secure}; SameSite=Lax; Path=/; Max-Age=0"
    )) {
        response.headers_mut().append(header::SET_COOKIE, v);
    }
    response
        .headers_mut()
        .append(header::SET_COOKIE, sso_skip_cookie(state, 15));
}
async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Result<Response, AppError> {
    revoke_local_sessions(&state, &headers).await?;
    let target = if state.config.auth_enabled && state.config.issuer.starts_with("https://") {
        let return_to = format!("{}/auth/login", state.config.public_url);
        format!(
            "{}/slo?from=finance&return_url={}",
            state.config.issuer.trim_end_matches('/'),
            url_encode(&return_to)
        )
    } else {
        "/".to_owned()
    };
    let mut response = Redirect::to(&target).into_response();
    append_logout_cookies(&state, &mut response);
    Ok(response)
}
async fn slo(
    State(state): State<AppState>,
    Query(query): Query<SloQuery>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    if headers
        .get("sec-fetch-site")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("cross-site"))
    {
        return Err(AppError(
            StatusCode::FORBIDDEN,
            "Cross-site logout not allowed".into(),
        ));
    }
    revoke_local_sessions(&state, &headers).await?;
    let target = safe_slo_return(&state, &query.return_url);
    let mut response = Redirect::to(&target).into_response();
    append_logout_cookies(&state, &mut response);
    Ok(response)
}
async fn status(State(state): State<AppState>, headers: HeaderMap) -> Json<AuthStatus> {
    let owner = identity(&state, &headers).await.ok();
    let demo = owner.as_ref().is_some_and(|o| o.0.starts_with("demo:"));
    let authenticated = state.config.auth_enabled && owner.is_some() && !demo;
    let email = authenticated
        .then(|| owner.as_ref().map(|o| o.0.clone()))
        .flatten();
    let is_admin = email
        .as_deref()
        .is_some_and(|e| state.config.admin_emails.contains(&e.to_ascii_lowercase()));
    Json(AuthStatus {
        enabled: state.config.auth_enabled,
        authenticated,
        demo,
        email,
        is_admin,
    })
}
async fn demo_start(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    validate_browser_post(&state, &headers)?;
    if let Some(token) = cookie(&headers, "bank_demo") {
        crate::demo::remove(&format!("demo:{token}")).await;
    }
    let token = random_token();
    crate::demo::create(format!("demo:{token}")).await?;
    let mut response = Redirect::to("/").into_response();
    let secure = if state.config.public_url.starts_with("https://") {
        "; Secure"
    } else {
        ""
    };
    response.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&format!(
            "bank_demo={token}; HttpOnly; SameSite=Lax; Path=/{secure}"
        ))
        .map_err(|_| unauthorized())?,
    );
    Ok(response)
}
async fn demo_exit(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    validate_browser_post(&state, &headers)?;
    if let Some(token) = cookie(&headers, "bank_demo") {
        crate::demo::remove(&format!("demo:{token}")).await;
    }
    let mut response = Redirect::to("/").into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_static("bank_demo=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0"),
    );
    Ok(response)
}
fn validate_browser_post(state: &AppState, headers: &HeaderMap) -> Result<(), AppError> {
    if headers
        .get("sec-fetch-site")
        .is_some_and(|v| v == "cross-site")
        || headers
            .get(header::ORIGIN)
            .is_some_and(|v| v.to_str().ok() != Some(state.config.public_url.as_str()))
    {
        return Err(AppError(StatusCode::FORBIDDEN, "Origin not allowed".into()));
    }
    Ok(())
}
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/auth/demo/start", axum::routing::post(demo_start))
        .route("/auth/demo/exit", axum::routing::post(demo_exit))
        .route("/auth/start", get(start))
        .route("/auth/callback", get(callback))
        .route("/auth/logout", get(logout))
        .route("/auth/slo", get(slo))
        .route("/auth/status", get(status))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn redirects_are_local() {
        for url in [
            "//evil.test",
            "https://evil.test",
            "/\\evil",
            "/\r\nLocation: x",
        ] {
            assert_eq!(safe_return(url), "/");
        }
        assert_eq!(safe_return("/#accounts"), "/#accounts");
    }
}
#[cfg(test)]
mod security_tests;
