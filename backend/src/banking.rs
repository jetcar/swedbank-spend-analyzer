//! Enable Banking authorization, exact-decimal import and scheduled synchronization.
use crate::{AppError, AppState, auth, contracts::*, db, domain};
use axum::{
    Extension, Json, Router,
    extract::{Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use chrono::{DateTime, Duration, Utc};
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{FromRow, Postgres, Transaction, types::Json as SqlJson};
use std::{
    collections::{BTreeSet, HashMap},
    env,
    time::Duration as StdDuration,
};
use subtle::ConstantTimeEq;

type Result<T> = std::result::Result<T, AppError>;
type Db = Transaction<'static, Postgres>;
/// Swedbank EE reports a `maximum_consent_validity` of 180 days in Enable
/// Banking's `/aspsps`. Keep one day of margin for clock skew and request
/// latency so the requested value never exceeds the bank's limit.
const BANK_CONSENT_DAYS: i64 = 179;
struct DemoPending {
    owner: String,
    binding: String,
    expires: DateTime<Utc>,
}
#[derive(Default)]
struct DemoBankMemory {
    pending: HashMap<String, DemoPending>,
    accounts: HashMap<String, Vec<BankAccount>>,
}
static DEMO_BANK: std::sync::LazyLock<tokio::sync::Mutex<DemoBankMemory>> =
    std::sync::LazyLock::new(|| tokio::sync::Mutex::new(DemoBankMemory::default()));
fn is_demo(owner: &str) -> bool {
    owner.starts_with("demo:")
}
fn bad(message: &str) -> AppError {
    AppError(StatusCode::BAD_REQUEST, message.into())
}
fn upstream() -> AppError {
    AppError(
        StatusCode::BAD_GATEWAY,
        "Bank provider returned invalid data".into(),
    )
}

#[derive(Clone)]
struct BankConfig {
    endpoint: String,
    app_id: String,
    private_key_path: String,
    redirect_url: String,
    sandbox: bool,
}
impl BankConfig {
    fn from_env(state: &AppState, owner: &str) -> Result<Self> {
        let sandbox = is_demo(owner);
        let prefix = if sandbox {
            "DEMO_ENABLE_BANKING"
        } else {
            "ENABLE_BANKING"
        };
        let app_id = env::var(format!("{prefix}_APP_ID")).map_err(|_| {
            AppError(
                StatusCode::SERVICE_UNAVAILABLE,
                "Bank credentials are not configured".into(),
            )
        })?;
        let private_key_path = env::var(format!("{prefix}_PRIVATE_KEY_PATH")).map_err(|_| {
            AppError(
                StatusCode::SERVICE_UNAVAILABLE,
                "Bank credentials are not configured".into(),
            )
        })?;
        Ok(Self {
            endpoint: env::var("ENABLE_BANKING_API_URL")
                .unwrap_or_else(|_| "https://api.enablebanking.com".into())
                .trim_end_matches('/')
                .into(),
            app_id,
            private_key_path,
            redirect_url: env::var("ENABLE_BANKING_REDIRECT_URL")
                .unwrap_or_else(|_| format!("{}/callback", state.config.public_url)),
            sandbox,
        })
    }
    async fn token(&self) -> Result<String> {
        #[derive(Serialize)]
        struct Claims {
            iss: &'static str,
            aud: &'static str,
            iat: i64,
            exp: i64,
        }
        let pem = tokio::fs::read(&self.private_key_path).await.map_err(|_| {
            AppError(
                StatusCode::SERVICE_UNAVAILABLE,
                "Bank signing key unavailable".into(),
            )
        })?;
        let key = EncodingKey::from_rsa_pem(&pem).map_err(|_| {
            AppError(
                StatusCode::SERVICE_UNAVAILABLE,
                "Invalid bank signing key".into(),
            )
        })?;
        let now = Utc::now().timestamp();
        let mut header = Header::new(Algorithm::RS256);
        header.kid = Some(self.app_id.clone());
        encode(
            &header,
            &Claims {
                iss: "enablebanking.com",
                aud: "api.enablebanking.com",
                iat: now,
                exp: now + 3600,
            },
            &key,
        )
        .map_err(|_| upstream())
    }
    async fn authorize_client(&self, state: &AppState) -> Result<String> {
        let token = self.token().await?;
        if self.sandbox {
            #[derive(Deserialize)]
            struct Application {
                environment: String,
            }
            let info = state
                .http
                .get(format!("{}/application", self.endpoint))
                .bearer_auth(&token)
                .send()
                .await?
                .error_for_status()?
                .json::<Application>()
                .await?;
            if info.environment != "SANDBOX" {
                return Err(AppError(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "Demo requires a sandbox bank application".into(),
                ));
            }
        }
        Ok(token)
    }
}

pub fn public_router() -> Router<AppState> {
    Router::new()
        .route("/connect", get(connect))
        .route("/callback", get(callback))
}
pub fn protected_router() -> Router<AppState> {
    Router::new()
        .route("/api/sync", get(sync_status).post(sync))
        .route("/api/demo/connect", post(demo_connect))
}
pub async fn initialize(state: &AppState) -> Result<()> {
    for statement in [
        "CREATE SCHEMA IF NOT EXISTS control",
        "CREATE TABLE IF NOT EXISTS control.pending_bank_authorizations(state VARCHAR(100) PRIMARY KEY,owner_id VARCHAR(320) NOT NULL,browser_binding VARCHAR(100) NOT NULL,expires_at TIMESTAMPTZ NOT NULL)",
        "CREATE TABLE IF NOT EXISTS control.bank_sync_states(owner_id VARCHAR(320) PRIMARY KEY,last_attempt_at TIMESTAMPTZ,last_success_at TIMESTAMPTZ,last_error TEXT)",
    ] {
        sqlx::query(statement).execute(&state.pool).await?;
    }
    Ok(())
}
#[derive(Serialize)]
struct AuthorizationAccess {
    balances: bool,
    transactions: bool,
    valid_until: DateTime<Utc>,
}
#[derive(Serialize)]
struct Aspsp {
    name: String,
    country: String,
}
#[derive(Serialize)]
struct AuthorizationRequest {
    access: AuthorizationAccess,
    aspsp: Aspsp,
    psu_type: &'static str,
    redirect_url: String,
    state: String,
}
pub async fn connect(State(state): State<AppState>, headers: HeaderMap) -> Result<Response> {
    let owner = auth::identity(&state, &headers).await?.0;
    if is_demo(&owner) {
        crate::demo::assert_active(&owner).await?;
    }
    let config = BankConfig::from_env(&state, &owner)?;
    let token = config.authorize_client(&state).await?;
    let nonce = if is_demo(&owner) {
        format!("demo_{}", auth::random_token())
    } else {
        auth::random_token()
    };
    let binding = auth::random_token();
    let request = AuthorizationRequest {
        access: AuthorizationAccess {
            balances: true,
            transactions: true,
            valid_until: Utc::now() + Duration::days(BANK_CONSENT_DAYS),
        },
        aspsp: Aspsp {
            name: if config.sandbox {
                env::var("DEMO_BANK_NAME").unwrap_or_else(|_| "Swedbank".into())
            } else {
                "Swedbank".into()
            },
            country: if config.sandbox {
                env::var("DEMO_BANK_COUNTRY").unwrap_or_else(|_| "EE".into())
            } else {
                "EE".into()
            },
        },
        psu_type: "personal",
        redirect_url: config.redirect_url.clone(),
        state: nonce.clone(),
    };
    let response = state
        .http
        .post(format!("{}/auth", config.endpoint))
        .bearer_auth(token)
        .json(&request)
        .send()
        .await?
        .error_for_status()?
        .json::<UrlDto>()
        .await?;
    let parsed = reqwest::Url::parse(&response.url).map_err(|_| upstream())?;
    if parsed.scheme() != "https" {
        return Err(upstream());
    }
    if is_demo(&owner) {
        let mut memory = DEMO_BANK.lock().await;
        memory
            .pending
            .retain(|_, pending| pending.expires > Utc::now());
        memory.pending.insert(
            nonce.clone(),
            DemoPending {
                owner,
                binding: binding.clone(),
                expires: Utc::now() + Duration::minutes(10),
            },
        );
    } else {
        sqlx::query("INSERT INTO control.pending_bank_authorizations(state,owner_id,browser_binding,expires_at) VALUES($1,$2,$3,now()+interval '10 minutes')").bind(&nonce).bind(owner).bind(&binding).execute(&state.pool).await?;
    }
    let secure = if state.config.public_url.starts_with("https://") {
        "; Secure"
    } else {
        ""
    };
    let cookie = format!(
        "bank_flow_{nonce}={binding}; Path=/callback; HttpOnly; SameSite=Lax; Max-Age=600{secure}"
    );
    let mut result = Redirect::to(&response.url).into_response();
    result.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&cookie).map_err(|_| bad("Invalid cookie"))?,
    );
    Ok(result)
}
async fn demo_connect(State(state): State<AppState>, headers: HeaderMap) -> Result<Response> {
    let owner = auth::identity(&state, &headers).await?.0;
    if !is_demo(&owner) {
        return Err(AppError(StatusCode::FORBIDDEN, "Start a demo first".into()));
    }
    let response = connect(State(state), headers).await?;
    let url = response
        .headers()
        .get(header::LOCATION)
        .and_then(|value| value.to_str().ok())
        .ok_or_else(upstream)?
        .to_owned();
    let mut result = Json(UrlDto { url }).into_response();
    for cookie in response.headers().get_all(header::SET_COOKIE) {
        result
            .headers_mut()
            .append(header::SET_COOKIE, cookie.clone());
    }
    Ok(result)
}
#[derive(Deserialize)]
pub struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}
#[derive(FromRow)]
struct PendingAuthorization {
    owner_id: String,
    browser_binding: String,
}
pub async fn callback(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<CallbackQuery>,
) -> Result<Response> {
    let nonce = query
        .state
        .ok_or_else(|| bad("Missing authorization state"))?;
    if nonce.len() > 100
        || !nonce
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
    {
        return Err(bad("Invalid authorization state"));
    }
    let binding = auth::cookie(&headers, &format!("bank_flow_{nonce}"))
        .ok_or_else(|| bad("Bank authorization is not bound to this browser"))?;
    let demo_pending = {
        let mut memory = DEMO_BANK.lock().await;
        if let Some(pending) = memory.pending.get(&nonce)
            && (pending.expires < Utc::now()
                || pending
                    .binding
                    .as_bytes()
                    .ct_eq(binding.as_bytes())
                    .unwrap_u8()
                    != 1)
        {
            return Err(bad("Invalid bank authorization browser binding"));
        }
        memory.pending.remove(&nonce)
    };
    let pending = if let Some(pending) = demo_pending {
        PendingAuthorization {
            owner_id: pending.owner,
            browser_binding: pending.binding,
        }
    } else {
        if nonce.starts_with("demo_") {
            return Err(bad("Demo authorization expired"));
        }
        let mut control = state.pool.begin().await?;
        let pending:PendingAuthorization=sqlx::query_as("SELECT owner_id,browser_binding FROM control.pending_bank_authorizations WHERE state=$1 AND expires_at>=now() FOR UPDATE").bind(&nonce).fetch_optional(&mut *control).await?.ok_or_else(||bad("Invalid or expired authorization callback"))?;
        if pending.browser_binding.is_empty()
            || pending
                .browser_binding
                .as_bytes()
                .ct_eq(binding.as_bytes())
                .unwrap_u8()
                != 1
        {
            return Err(bad("Bank authorization browser binding mismatch"));
        }
        sqlx::query("DELETE FROM control.pending_bank_authorizations WHERE state=$1")
            .bind(&nonce)
            .execute(&mut *control)
            .await?;
        control.commit().await?;
        pending
    };
    if query.error.is_some() {
        return Err(bad("Bank authorization failed"));
    }
    let code = query
        .code
        .ok_or_else(|| bad("Missing authorization code"))?;
    let count = connect_accounts(&state, &pending.owner_id, &code).await?;
    let owner = pending.owner_id;
    let background = state.clone();
    tokio::spawn(async move {
        if sync_owner(&background, &owner).await.is_err() {
            let _ = record_sync(&background, &owner, false).await;
            tracing::warn!("Initial bank synchronization failed");
        }
    });
    let mut result =
        Redirect::to(&format!("/?bank_connected=1&accounts={count}&sync=pending")).into_response();
    let cookie = format!("bank_flow_{nonce}=; Path=/callback; HttpOnly; SameSite=Lax; Max-Age=0");
    result.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&cookie).map_err(|_| bad("Invalid cookie"))?,
    );
    Ok(result)
}
fn account_id(account: &BankAccount) -> Option<String> {
    account
        .uid
        .clone()
        .or_else(|| match account.account_id.as_ref()? {
            BankAccountId::Reference(value) => Some(value.clone()),
            BankAccountId::Identification(value) => {
                value.iban.clone().or(value.identification.clone())
            }
        })
}
async fn connect_accounts(state: &AppState, owner: &str, code: &str) -> Result<usize> {
    if is_demo(owner) {
        crate::demo::assert_active(owner).await?;
    }
    #[derive(Serialize)]
    struct SessionRequest<'a> {
        code: &'a str,
    }
    let config = BankConfig::from_env(state, owner)?;
    let token = config.authorize_client(state).await?;
    let data = state
        .http
        .post(format!("{}/sessions", config.endpoint))
        .bearer_auth(token)
        .json(&SessionRequest { code })
        .send()
        .await?
        .error_for_status()?
        .json::<BankSessionData>()
        .await?;
    if is_demo(owner) {
        let accounts = data
            .accounts
            .into_iter()
            .map(|item| match item {
                BankSessionAccount::Account(account) => account,
                BankSessionAccount::Reference(uid) => BankAccount {
                    uid: Some(uid),
                    ..Default::default()
                },
            })
            .collect::<Vec<_>>();
        let count = accounts.len();
        DEMO_BANK
            .lock()
            .await
            .accounts
            .insert(owner.into(), accounts);
        return Ok(count);
    }
    let mut tx = db::begin(&state.pool, owner).await?;
    let session:i32=sqlx::query_scalar("INSERT INTO bank_sessions(owner_id,enable_session_id,bank_name,country,valid_until,raw_data) VALUES($1,$2,'Swedbank','EE',$3,$4) ON CONFLICT(enable_session_id) DO UPDATE SET valid_until=EXCLUDED.valid_until,raw_data=EXCLUDED.raw_data RETURNING id").bind(owner).bind(&data.session_id).bind(data.access.as_ref().and_then(|a|a.valid_until)).bind(SqlJson(&data)).fetch_one(&mut *tx).await?;
    let mut count = 0;
    for item in &data.accounts {
        let account = match item {
            BankSessionAccount::Account(account) => account.clone(),
            BankSessionAccount::Reference(uid) => BankAccount {
                uid: Some(uid.clone()),
                ..Default::default()
            },
        };
        let Some(uid) = account_id(&account) else {
            return Err(upstream());
        };
        let iban = match &account.account_id {
            Some(BankAccountId::Identification(id)) => id.iban.clone(),
            _ => None,
        };
        let existing:Option<i32>=sqlx::query_scalar("SELECT id FROM accounts WHERE ($1::text IS NOT NULL AND iban=$1) OR ($1::text IS NULL AND $2::text IS NOT NULL AND identification_hash=$2) OR bank_account_id=$3 ORDER BY id LIMIT 1 FOR UPDATE").bind(&iban).bind(&account.identification_hash).bind(&uid).fetch_optional(&mut *tx).await?;
        if let Some(id) = existing {
            sqlx::query("UPDATE accounts SET session_id=$1,bank_account_id=$2,identification_hash=$3,name=$4,currency=coalesce(currency,$5),raw_data=$6 WHERE id=$7").bind(session).bind(uid).bind(&account.identification_hash).bind(&account.name).bind(&account.currency).bind(SqlJson(&account)).bind(id).execute(&mut *tx).await?;
        } else {
            sqlx::query("INSERT INTO accounts(session_id,bank_account_id,identification_hash,iban,name,currency,raw_data) VALUES($1,$2,$3,$4,$5,$6,$7)").bind(session).bind(uid).bind(&account.identification_hash).bind(iban).bind(&account.name).bind(&account.currency).bind(SqlJson(&account)).execute(&mut *tx).await?;
        }
        count += 1;
    }
    tx.commit().await?;
    Ok(count)
}

#[derive(FromRow)]
struct SyncAccount {
    id: i32,
    bank_account_id: String,
    currency: Option<String>,
    raw_data: SqlJson<BankAccount>,
}
#[derive(FromRow)]
struct ImportedTransaction {
    id: i32,
    external_id: String,
    booking_date: Option<DateTime<Utc>>,
    value_date: Option<DateTime<Utc>>,
    amount: Option<Decimal>,
    currency: Option<String>,
    direction: Option<String>,
    category_id: Option<i32>,
    category: Option<String>,
    excluded_from_statistics: bool,
    raw_data: SqlJson<BankTransaction>,
}
fn external_id(raw: &BankTransaction) -> Result<String> {
    if let Some(id) = raw.entry_reference.as_ref().or(raw.transaction_id.as_ref()) {
        return Ok(id.clone());
    }
    let bytes = serde_json::to_vec(raw).map_err(|_| upstream())?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}
fn direction_str(direction: Option<Direction>) -> Option<&'static str> {
    direction.map(|value| match value {
        Direction::Debit => "DBIT",
        Direction::Credit => "CRDT",
    })
}
fn contribution(account: &SyncAccount, row: &ImportedTransaction) -> Decimal {
    if account.currency.is_some() && row.currency.is_some() && account.currency != row.currency {
        return Decimal::ZERO;
    }
    match row.direction.as_deref() {
        Some("DBIT") => -row.amount.unwrap_or_default().abs(),
        Some("CRDT") => row.amount.unwrap_or_default().abs(),
        _ => Decimal::ZERO,
    }
}
async fn merge_annotations(
    tx: &mut Db,
    account: &SyncAccount,
    survivor: &ImportedTransaction,
    duplicate: &ImportedTransaction,
) -> Result<()> {
    sqlx::query("UPDATE transactions SET category_id=coalesce(category_id,$1),excluded_from_statistics=excluded_from_statistics OR $2,category=coalesce(category,$4) WHERE id=$3").bind(duplicate.category_id).bind(duplicate.excluded_from_statistics).bind(survivor.id).bind(&duplicate.category).execute(&mut **tx).await?;
    let existing_plan: Option<i32> =
        sqlx::query_scalar("SELECT item_id FROM plan_item_transactions WHERE transaction_id=$1")
            .bind(survivor.id)
            .fetch_optional(&mut **tx)
            .await?;
    if existing_plan.is_none() {
        sqlx::query("UPDATE plan_item_transactions SET transaction_id=$1 WHERE transaction_id=$2")
            .bind(survivor.id)
            .bind(duplicate.id)
            .execute(&mut **tx)
            .await?;
    }
    let existing_split: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM expense_splits WHERE transaction_id=$1)")
            .bind(survivor.id)
            .fetch_one(&mut **tx)
            .await?;
    if !existing_split {
        sqlx::query("UPDATE expense_splits SET transaction_id=$1 WHERE transaction_id=$2")
            .bind(survivor.id)
            .bind(duplicate.id)
            .execute(&mut **tx)
            .await?;
    }
    let statuses = (survivor.raw_data.status, duplicate.raw_data.status);
    let duplicate_balance = matches!(
        statuses,
        (Some(BankStatus::Pending), Some(BankStatus::Booked))
            | (Some(BankStatus::Booked), Some(BankStatus::Pending))
    ) || (statuses
        == (Some(BankStatus::Pending), Some(BankStatus::Pending))
        && domain::bank_text(&survivor.raw_data) == domain::bank_text(&duplicate.raw_data));
    if !duplicate_balance {
        sqlx::query("UPDATE accounts SET balance_adjustment=balance_adjustment+$1 WHERE id=$2")
            .bind(contribution(account, duplicate))
            .bind(account.id)
            .execute(&mut **tx)
            .await?;
    }
    sqlx::query("DELETE FROM transactions WHERE id=$1")
        .bind(duplicate.id)
        .execute(&mut **tx)
        .await?;
    Ok(())
}
async fn upsert(tx: &mut Db, account: &SyncAccount, raw: BankTransaction) -> Result<bool> {
    let id = external_id(&raw)?;
    let amount = domain::bank_amount(&raw).and_then(|a| a.amount);
    let currency = domain::bank_amount(&raw).and_then(|a| a.currency.clone());
    let direction = direction_str(raw.credit_debit_indicator);
    let rows:Vec<ImportedTransaction>=sqlx::query_as("SELECT id,external_id,booking_date,value_date,amount,currency,direction,category_id,category,excluded_from_statistics,raw_data FROM transactions WHERE account_id=$1 AND (external_id=$2 OR (amount IS NOT DISTINCT FROM $3 AND currency IS NOT DISTINCT FROM $4 AND direction IS NOT DISTINCT FROM $5)) ORDER BY id FOR UPDATE").bind(account.id).bind(&id).bind(amount).bind(&currency).bind(direction).fetch_all(&mut **tx).await?;
    let existing = rows.iter().find(|row| {
        row.external_id == id
            || !domain::provider_ids(&row.raw_data).is_disjoint(&domain::provider_ids(&raw))
    });
    let mut matching: Vec<&ImportedTransaction> = if let Some(row) = existing {
        vec![row]
    } else {
        Vec::new()
    };
    if existing.is_none_or(|row| {
        !row.raw_data.card_authorization_merged
            && (row.raw_data.provider_transaction_ids.is_empty()
                || domain::provider_ids(&row.raw_data).is_disjoint(&domain::provider_ids(&raw)))
    }) {
        // Consume one authorization, including all of its repeated provider
        // variants. Equal purchases with distinct authorizations do not form a
        // mutually compatible group and must remain separate contributions.
        for row in rows.iter().filter(|row| {
            existing.is_none_or(|old| old.id != row.id)
                && domain::can_merge_bank_transactions(&row.raw_data, &raw)
        }) {
            if matching.is_empty()
                || (domain::bank_card(&row.raw_data).is_some()
                    && matching.iter().all(|other| {
                        domain::can_merge_bank_transactions(&other.raw_data, &row.raw_data)
                    }))
            {
                matching.push(row);
            }
        }
    }
    let first_date = raw
        .booking_date
        .as_deref()
        .or(raw.transaction_date.as_deref())
        .and_then(domain::parse_bank_date)
        .or_else(|| raw.value_date.as_deref().and_then(domain::parse_bank_date));
    let value_date = raw
        .value_date
        .as_deref()
        .and_then(domain::parse_bank_date)
        .or(first_date);
    let Some(survivor) = matching.iter().min_by_key(|row| row.id).copied() else {
        sqlx::query("INSERT INTO transactions(account_id,external_id,booking_date,value_date,amount,currency,direction,description,raw_data) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)").bind(account.id).bind(id).bind(first_date).bind(value_date).bind(amount).bind(currency).bind(direction).bind(domain::bank_text(&raw)).bind(SqlJson(raw)).execute(&mut **tx).await?;
        return Ok(true);
    };
    let booked_authority = (raw.status == Some(BankStatus::Pending))
        .then(|| {
            matching
                .iter()
                .find(|row| row.raw_data.status == Some(BankStatus::Booked))
                .copied()
        })
        .flatten();
    let mut merged = booked_authority.map_or_else(|| raw.clone(), |row| row.raw_data.0.clone());
    let cross_match = matching
        .iter()
        .any(|row| existing.is_none_or(|old| old.id != row.id));
    let sources: Vec<&BankTransaction> = matching
        .iter()
        .map(|row| &row.raw_data.0)
        .chain([&raw])
        .collect();
    let repeated_booked = cross_match
        && sources.iter().enumerate().any(|(i, a)| {
            sources[i + 1..].iter().any(|b| {
                a.status == Some(BankStatus::Booked)
                    && b.status == Some(BankStatus::Booked)
                    && a.transaction_date.is_some()
                    && a.transaction_date == b.transaction_date
                    && domain::provider_ids(a).is_disjoint(&domain::provider_ids(b))
                    && domain::can_merge_bank_transactions(a, b)
            })
        });
    let (booking_date, value_date) = if cross_match {
        let first = matching
            .iter()
            .flat_map(|row| [row.booking_date, row.value_date])
            .flatten()
            .chain([first_date, value_date].into_iter().flatten())
            .chain(
                sources
                    .iter()
                    .filter(|_| repeated_booked)
                    .filter_map(|source| {
                        source
                            .transaction_date
                            .as_deref()
                            .and_then(domain::parse_bank_date)
                    }),
            )
            .min();
        (first, first)
    } else {
        // An ordinary replay must not move booking to an earlier value date.
        (
            survivor
                .booking_date
                .or(survivor.value_date)
                .or(first_date)
                .or(value_date),
            survivor
                .value_date
                .or(value_date)
                .or(first_date)
                .or(survivor.booking_date),
        )
    };
    if cross_match {
        merged.booking_date = booking_date
            .map(|date| date.date_naive().to_string())
            .into();
        merged.value_date = value_date.map(|date| date.date_naive().to_string());
    } else {
        if survivor.raw_data.booking_date.as_deref().is_some() {
            merged.booking_date = survivor.raw_data.booking_date.clone();
        }
        if survivor.raw_data.value_date.is_some() {
            merged.value_date = survivor.raw_data.value_date.clone();
        }
    }
    if survivor.raw_data.transaction_date.is_some() {
        merged.transaction_date = survivor.raw_data.transaction_date.clone();
    }
    merged.card_authorization_merged = sources
        .iter()
        .any(|source| source.card_authorization_merged)
        || sources.iter().any(|a| {
            sources.iter().any(|b| {
                domain::is_card_authorization(a)
                    && domain::is_card_settlement(b)
                    && domain::can_merge_bank_transactions(a, b)
            })
        });
    merged.provider_booking_dates = sources
        .iter()
        .flat_map(|source| {
            source
                .provider_booking_dates
                .iter()
                .chain(source.booking_date.iter())
        })
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut provider_ids = domain::provider_ids(&merged)
        .into_iter()
        .map(str::to_owned)
        .collect::<BTreeSet<_>>();
    for row in &matching {
        provider_ids.extend(
            domain::provider_ids(&row.raw_data)
                .into_iter()
                .map(str::to_owned),
        );
    }
    provider_ids.extend(domain::provider_ids(&raw).into_iter().map(str::to_owned));
    merged.provider_transaction_ids = provider_ids.into_iter().collect();
    for duplicate in matching.iter().filter(|row| row.id != survivor.id) {
        merge_annotations(tx, account, survivor, duplicate).await?;
    }
    let authoritative_id = booked_authority.map_or(id, |row| row.external_id.clone());
    sqlx::query("UPDATE transactions SET external_id=$1,booking_date=$2,value_date=$3,amount=$4,currency=$5,direction=$6,description=$7,raw_data=$8 WHERE id=$9").bind(authoritative_id).bind(booking_date).bind(value_date).bind(domain::bank_amount(&merged).and_then(|a|a.amount)).bind(domain::bank_amount(&merged).and_then(|a|a.currency.as_deref())).bind(direction_str(merged.credit_debit_indicator)).bind(domain::bank_text(&merged)).bind(SqlJson(&merged)).bind(survivor.id).execute(&mut **tx).await?;
    Ok(false)
}

pub async fn record_sync(state: &AppState, owner: &str, success: bool) -> Result<()> {
    if is_demo(owner) {
        return Ok(());
    }
    sqlx::query("INSERT INTO control.bank_sync_states(owner_id,last_success_at,last_error) VALUES($1,CASE WHEN $2 THEN now() END,CASE WHEN $2 THEN NULL ELSE 'Bank sync failed' END) ON CONFLICT(owner_id) DO UPDATE SET last_success_at=CASE WHEN $2 THEN now() ELSE control.bank_sync_states.last_success_at END,last_error=EXCLUDED.last_error").bind(owner).bind(success).execute(&state.pool).await?;
    if success {
        sqlx::query("SELECT pg_notify('data_changed',$1)")
            .bind(owner)
            .execute(&state.pool)
            .await?;
    }
    Ok(())
}
pub async fn sync_owner(state: &AppState, owner: &str) -> Result<SyncResultDto> {
    if is_demo(owner) {
        return sync_demo(state, owner).await;
    }
    let config = BankConfig::from_env(state, owner)?;
    let token = config.authorize_client(state).await?;
    // Do not wait while holding a pool connection: concurrent callers must not
    // consume every connection while one synchronization owns the lock.
    let mut lock = state.pool.begin().await?;
    let acquired: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(hashtext($1))")
        .bind(format!("bank-sync:{owner}"))
        .fetch_one(&mut *lock)
        .await?;
    if !acquired {
        return Err(AppError(
            StatusCode::CONFLICT,
            "Synchronization already in progress".into(),
        ));
    }
    let mut tx = db::begin(&state.pool, owner).await?;
    let accounts:Vec<SyncAccount>=sqlx::query_as("SELECT a.id,a.bank_account_id,a.currency,a.raw_data FROM accounts a JOIN bank_sessions b ON b.id=a.session_id WHERE b.owner_id=$1 AND a.monitored ORDER BY a.id").bind(owner).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    let mut imported = 0;
    let account_count = accounts.len() as u32;
    for account in accounts {
        if account.raw_data.test_data {
            continue;
        }
        // Swedbank EE can return an empty `strategy=longest` page with a
        // continuation key that never advances. Retry the first page with the
        // default strategy so ongoing synchronization still works.
        let mut strategy = Some("longest");
        let mut first_page = true;
        let mut continuation: Option<String> = None;
        let mut seen = BTreeSet::new();
        loop {
            let mut url = reqwest::Url::parse(&format!("{}/accounts/", config.endpoint))
                .map_err(|_| upstream())?;
            url.path_segments_mut()
                .map_err(|_| upstream())?
                .pop_if_empty()
                .push(&account.bank_account_id)
                .push("transactions");
            if let Some(strategy) = strategy {
                url.query_pairs_mut().append_pair("strategy", strategy);
            }
            if let Some(key) = &continuation {
                url.query_pairs_mut().append_pair("continuation_key", key);
            }
            let page = state
                .http
                .get(url)
                .bearer_auth(&token)
                .timeout(StdDuration::from_secs(60))
                .send()
                .await?
                .error_for_status()?
                .json::<BankTransactionPage>()
                .await?;
            if first_page && page.transactions.is_empty() && strategy.is_some() {
                strategy = None;
                continuation = None;
                seen.clear();
                first_page = false;
                continue;
            }
            first_page = false;
            let mut tx = db::begin(&state.pool, owner).await?;
            for raw in page.transactions {
                imported += u32::from(upsert(&mut tx, &account, raw).await?);
            }
            tx.commit().await?;
            continuation = page.continuation_key;
            let Some(key) = continuation.as_ref() else {
                break;
            };
            if !seen.insert(key.clone()) {
                break;
            }
        }
    }
    let mut tx = db::begin(&state.pool, owner).await?;
    crate::api::categories::apply_rules(&mut tx, owner, None).await?;
    tx.commit().await?;
    lock.commit().await?;
    record_sync(state, owner, true).await?;
    Ok(SyncResultDto {
        accounts: account_count,
        transactions_imported: imported,
    })
}
async fn sync_demo(state: &AppState, owner: &str) -> Result<SyncResultDto> {
    crate::demo::assert_active(owner).await?;
    let config = BankConfig::from_env(state, owner)?;
    let token = config.authorize_client(state).await?;
    let accounts = DEMO_BANK
        .lock()
        .await
        .accounts
        .get(owner)
        .cloned()
        .unwrap_or_default();
    let mut result = Vec::new();
    for account in accounts {
        let uid = account_id(&account).ok_or_else(upstream)?;
        let mut transactions = Vec::new();
        let mut strategy = Some("longest");
        let mut first_page = true;
        let mut continuation: Option<String> = None;
        let mut seen = BTreeSet::new();
        loop {
            let mut url = reqwest::Url::parse(&format!("{}/accounts/", config.endpoint))
                .map_err(|_| upstream())?;
            url.path_segments_mut()
                .map_err(|_| upstream())?
                .pop_if_empty()
                .push(&uid)
                .push("transactions");
            if let Some(strategy) = strategy {
                url.query_pairs_mut().append_pair("strategy", strategy);
            }
            if let Some(key) = &continuation {
                url.query_pairs_mut().append_pair("continuation_key", key);
            }
            let page = state
                .http
                .get(url)
                .bearer_auth(&token)
                .send()
                .await?
                .error_for_status()?
                .json::<BankTransactionPage>()
                .await?;
            if first_page && page.transactions.is_empty() && strategy.is_some() {
                strategy = None;
                continuation = None;
                seen.clear();
                first_page = false;
                continue;
            }
            first_page = false;
            transactions.extend(page.transactions);
            continuation = page.continuation_key;
            let Some(key) = continuation.as_ref() else {
                break;
            };
            if !seen.insert(key.clone()) {
                break;
            }
        }
        let iban = match &account.account_id {
            Some(BankAccountId::Identification(id)) => id.iban.clone(),
            _ => None,
        };
        result.push(crate::demo::DemoBankAccount {
            bank_account_id: uid,
            iban,
            name: account.name,
            currency: account.currency,
            transactions,
        });
    }
    crate::demo::import_bank_data(owner, result).await
}
async fn sync(
    State(state): State<AppState>,
    Extension(auth::Owner(owner)): Extension<auth::Owner>,
) -> Result<Json<SyncResultDto>> {
    let result = sync_owner(&state, &owner).await;
    if result.is_err() {
        record_sync(&state, &owner, false).await?;
    }
    result.map(Json)
}
async fn sync_status(
    State(state): State<AppState>,
    Extension(auth::Owner(owner)): Extension<auth::Owner>,
) -> Result<Json<SyncStatusDto>> {
    let last_success_at: Option<DateTime<Utc>> = sqlx::query_scalar(
        "SELECT last_success_at FROM control.bank_sync_states WHERE owner_id=$1",
    )
    .bind(owner)
    .fetch_optional(&state.pool)
    .await?
    .flatten();
    Ok(Json(SyncStatusDto { last_success_at }))
}

pub async fn auto_sync_loop(state: AppState) {
    if !matches!(
        env::var("AUTO_SYNC_ENABLED")
            .unwrap_or_default()
            .to_lowercase()
            .as_str(),
        "1" | "true" | "yes" | "on"
    ) {
        return;
    }
    let interval = env::var("AUTO_SYNC_INTERVAL_SECONDS")
        .ok()
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(21600)
        .max(21600);
    let mut timer = tokio::time::interval(StdDuration::from_secs(60));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        timer.tick().await;
        if auto_sync_cycle(&state, interval).await.is_err() {
            tracing::warn!("Automatic bank synchronization cycle failed");
        }
    }
}
async fn auto_sync_cycle(state: &AppState, interval: i64) -> Result<()> {
    let schemas: Vec<String> = sqlx::query_scalar(
        "SELECT nspname FROM pg_namespace WHERE nspname ~ '^tenant_[0-9a-f]{24}$' ORDER BY nspname",
    )
    .fetch_all(&state.pool)
    .await?;
    let mut owners = BTreeSet::new();
    for schema in schemas {
        let candidates: Vec<String> = sqlx::query_scalar(&format!(
            "SELECT DISTINCT owner_id FROM \"{schema}\".bank_sessions"
        ))
        .fetch_all(&state.pool)
        .await?;
        for owner in candidates {
            if db::tenant_schema_name(&owner)? == schema {
                owners.insert(owner);
            }
        }
    }
    for owner in owners {
        let claim:Option<String>=sqlx::query_scalar("INSERT INTO control.bank_sync_states(owner_id,last_attempt_at) VALUES($1,now()) ON CONFLICT(owner_id) DO UPDATE SET last_attempt_at=now() WHERE control.bank_sync_states.last_attempt_at IS NULL OR control.bank_sync_states.last_attempt_at < now()-make_interval(secs=>$2::double precision) RETURNING owner_id").bind(&owner).bind(interval as f64).fetch_optional(&state.pool).await?;
        if claim.is_some() && sync_owner(state, &owner).await.is_err() {
            record_sync(state, &owner, false).await?;
            tracing::warn!("Automatic bank synchronization failed");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    #[test]
    fn bank_consent_uses_the_longest_safe_swedbank_validity() {
        // Enable Banking reports maximum_consent_validity = 15_552_000 s (180 days).
        assert!((31..=179).contains(&BANK_CONSENT_DAYS));
    }
    fn raw(id: &str, status: BankStatus, date: &str) -> BankTransaction {
        BankTransaction {
            entry_reference: Some(id.into()),
            status: Some(status),
            booking_date: Some(date.into()).into(),
            transaction_amount: Some(BankAmount {
                amount: Some(Decimal::new(5514, 2)),
                currency: Some("EUR".into()),
            }),
            credit_debit_indicator: Some(Direction::Debit),
            remittance_information: Some(Remittance::Text(
                "547025******6630 06.11.26 RAPINA KONSUM".into(),
            )),
            ..Default::default()
        }
    }
    async fn setup() -> (AppState, String, SyncAccount) {
        let url = env::var("TEST_DATABASE_URL")
            .expect("TEST_DATABASE_URL must point to a dedicated test database");
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(3)
            .connect(&url)
            .await
            .unwrap();
        let config = crate::config::Config::from_env().unwrap();
        let state = AppState {
            pool,
            config: Arc::new(config),
            http: reqwest::Client::new(),
            auth: Arc::new(auth::AuthState::default()),
        };
        let owner = format!("banking-test-{}@example.test", uuid::Uuid::new_v4());
        let mut tx = db::begin(&state.pool, &owner).await.unwrap();
        let session:i32=sqlx::query_scalar("INSERT INTO bank_sessions(owner_id,enable_session_id,bank_name,country,raw_data) VALUES($1,$2,'test','EE','{}') RETURNING id").bind(&owner).bind(uuid::Uuid::new_v4().to_string()).fetch_one(&mut *tx).await.unwrap();
        let id:i32=sqlx::query_scalar("INSERT INTO accounts(session_id,bank_account_id,currency,balance_adjustment,raw_data) VALUES($1,'test','EUR',1000,'{}') RETURNING id").bind(session).fetch_one(&mut *tx).await.unwrap();
        tx.commit().await.unwrap();
        (
            state,
            owner,
            SyncAccount {
                id,
                bank_account_id: "test".into(),
                currency: Some("EUR".into()),
                raw_data: SqlJson(BankAccount::default()),
            },
        )
    }
    async fn balance(tx: &mut Db, account: i32) -> Decimal {
        sqlx::query_scalar("SELECT balance_adjustment+coalesce((SELECT sum(CASE direction WHEN 'DBIT' THEN -abs(amount) WHEN 'CRDT' THEN abs(amount) ELSE 0 END) FROM transactions WHERE account_id=$1),0) FROM accounts WHERE id=$1").bind(account).fetch_one(&mut **tx).await.unwrap()
    }
    async fn stored(tx: &mut Db, account: i32) -> Vec<ImportedTransaction> {
        sqlx::query_as("SELECT id,external_id,booking_date,value_date,amount,currency,direction,category_id,category,excluded_from_statistics,raw_data FROM transactions WHERE account_id=$1 ORDER BY id").bind(account).fetch_all(&mut **tx).await.unwrap()
    }
    async fn seed(
        tx: &mut Db,
        account: i32,
        raw: &BankTransaction,
        booking: &str,
        value: &str,
    ) -> i32 {
        sqlx::query_scalar("INSERT INTO transactions(account_id,external_id,booking_date,value_date,amount,currency,direction,raw_data) VALUES($1,$2,$3,$4,55.14,'EUR','DBIT',$5) RETURNING id")
            .bind(account).bind(external_id(raw).unwrap()).bind(domain::parse_bank_date(booking)).bind(domain::parse_bank_date(value)).bind(SqlJson(raw)).fetch_one(&mut **tx).await.unwrap()
    }
    #[tokio::test]
    #[ignore = "requires isolated TEST_DATABASE_URL PostgreSQL"]
    async fn replay_preserves_separate_booking_and_value_dates() {
        let (state, owner, account) = setup().await;
        let mut tx = db::begin(&state.pool, &owner).await.unwrap();
        let mut booked = raw("ordinary", BankStatus::Booked, "2026-12-01");
        booked.transaction_date = Some("2026-11-30".into());
        booked.value_date = Some("2026-11-30".into());
        assert!(upsert(&mut tx, &account, booked.clone()).await.unwrap());
        assert!(!upsert(&mut tx, &account, booked).await.unwrap());
        let rows = stored(&mut tx, account.id).await;
        assert_eq!(rows[0].booking_date, domain::parse_bank_date("2026-12-01"));
        assert_eq!(rows[0].value_date, domain::parse_bank_date("2026-11-30"));
    }
    #[tokio::test]
    #[ignore = "requires isolated TEST_DATABASE_URL PostgreSQL"]
    async fn pending_replay_keeps_newer_booked_authority_and_first_observation() {
        let (state, owner, account) = setup().await;
        let mut tx = db::begin(&state.pool, &owner).await.unwrap();
        let mut pending = raw("pending", BankStatus::Pending, "2026-11-08");
        pending.transaction_date = Some("2026-11-06".into());
        let mut booked = raw("booked", BankStatus::Booked, "2026-11-10");
        booked.transaction_date = pending.transaction_date.clone();
        let first = seed(&mut tx, account.id, &pending, "2026-11-08", "2026-11-08").await;
        seed(&mut tx, account.id, &booked, "2026-11-10", "2026-11-10").await;
        assert!(!upsert(&mut tx, &account, pending).await.unwrap());
        let rows = stored(&mut tx, account.id).await;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, first);
        assert_eq!(rows[0].external_id, "booked");
        assert_eq!(rows[0].raw_data.status, Some(BankStatus::Booked));
        assert_eq!(rows[0].booking_date, domain::parse_bank_date("2026-11-08"));
        assert_eq!(balance(&mut tx, account.id).await, Decimal::new(94486, 2));
    }
    #[tokio::test]
    #[ignore = "requires isolated TEST_DATABASE_URL PostgreSQL"]
    async fn all_repeated_pending_variants_collapse_for_pending_or_booked_incoming() {
        for status in [BankStatus::Pending, BankStatus::Booked] {
            let (state, owner, account) = setup().await;
            let mut tx = db::begin(&state.pool, &owner).await.unwrap();
            let early = raw("early", BankStatus::Pending, "2026-11-08");
            let late = raw("late", BankStatus::Pending, "2026-11-10");
            let first = seed(&mut tx, account.id, &early, "2026-11-08", "2026-11-08").await;
            seed(&mut tx, account.id, &late, "2026-11-10", "2026-11-10").await;
            let newest = raw("newest", status, "2026-11-11");
            for incoming in [newest.clone(), early, late, newest] {
                assert!(!upsert(&mut tx, &account, incoming).await.unwrap());
                let rows = stored(&mut tx, account.id).await;
                assert_eq!(rows.len(), 1);
                assert_eq!(rows[0].id, first);
                assert_eq!(rows[0].booking_date, domain::parse_bank_date("2026-11-08"));
                assert_eq!(balance(&mut tx, account.id).await, Decimal::new(94486, 2));
            }
        }
    }
    #[tokio::test]
    #[ignore = "requires isolated TEST_DATABASE_URL PostgreSQL"]
    async fn repeated_booked_repair_restores_transaction_date_and_preserves_balance() {
        let (state, owner, account) = setup().await;
        let mut tx = db::begin(&state.pool, &owner).await.unwrap();
        let mut early = raw("early", BankStatus::Booked, "2026-10-28");
        early.transaction_date = Some("2026-10-26".into());
        let mut late = early.clone();
        late.entry_reference = Some("late".into());
        late.booking_date = Some("2026-11-11".into()).into();
        let first = seed(&mut tx, account.id, &early, "2026-10-28", "2026-10-28").await;
        seed(&mut tx, account.id, &late, "2026-11-11", "2026-11-11").await;
        let before = balance(&mut tx, account.id).await;
        for incoming in [late.clone(), early.clone(), late, early] {
            assert!(!upsert(&mut tx, &account, incoming).await.unwrap());
            let rows = stored(&mut tx, account.id).await;
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].id, first);
            assert_eq!(rows[0].booking_date, domain::parse_bank_date("2026-10-26"));
            assert_eq!(rows[0].value_date, domain::parse_bank_date("2026-10-26"));
            assert_eq!(balance(&mut tx, account.id).await, before);
        }
    }
    #[tokio::test]
    #[ignore = "requires isolated TEST_DATABASE_URL PostgreSQL"]
    async fn repeated_authorization_group_does_not_consume_distinct_equal_purchase() {
        let (state, owner, account) = setup().await;
        let mut tx = db::begin(&state.pool, &owner).await.unwrap();
        let mut first = raw("first", BankStatus::Pending, "2026-11-06");
        first.remittance_information = Some(Remittance::Text(
            "OST 547025******6630 06.11.26 12:01 55.14 EUR (111111) SHOP".into(),
        ));
        let mut repeated = first.clone();
        repeated.entry_reference = Some("repeated".into());
        repeated.booking_date = Some("2026-11-07".into()).into();
        let mut distinct = first.clone();
        distinct.entry_reference = Some("distinct".into());
        distinct.remittance_information = Some(Remittance::Text(
            "OST 547025******6630 06.11.26 12:02 55.14 EUR (222222) SHOP".into(),
        ));
        let first_id = seed(&mut tx, account.id, &first, "2026-11-06", "2026-11-06").await;
        seed(&mut tx, account.id, &repeated, "2026-11-07", "2026-11-07").await;
        let distinct_id = seed(&mut tx, account.id, &distinct, "2026-11-06", "2026-11-06").await;
        let booked = raw("booked-first", BankStatus::Booked, "2026-11-09");
        for incoming in [booked.clone(), first, repeated, booked] {
            assert!(!upsert(&mut tx, &account, incoming).await.unwrap());
            let rows = stored(&mut tx, account.id).await;
            assert_eq!(
                rows.iter().map(|r| r.id).collect::<Vec<_>>(),
                vec![first_id, distinct_id]
            );
            assert_eq!(rows[1].raw_data.status, Some(BankStatus::Pending));
            assert_eq!(balance(&mut tx, account.id).await, Decimal::new(88972, 2));
        }
        assert!(
            !upsert(
                &mut tx,
                &account,
                raw("booked-distinct", BankStatus::Booked, "2026-11-10")
            )
            .await
            .unwrap()
        );
        let rows = stored(&mut tx, account.id).await;
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].raw_data.status, Some(BankStatus::Booked));
        assert_eq!(balance(&mut tx, account.id).await, Decimal::new(88972, 2));
    }
    #[tokio::test]
    #[ignore = "requires isolated TEST_DATABASE_URL PostgreSQL"]
    async fn settlement_keeps_first_row_category_plan_splits_and_balance() {
        let (state, owner, account) = setup().await;
        let mut tx = db::begin(&state.pool, &owner).await.unwrap();
        assert!(
            upsert(
                &mut tx,
                &account,
                raw("pending", BankStatus::Pending, "2026-11-06")
            )
            .await
            .unwrap()
        );
        let id: i32 = sqlx::query_scalar("SELECT id FROM transactions WHERE account_id=$1")
            .bind(account.id)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        let category:i32=sqlx::query_scalar("INSERT INTO categories(owner_id,name,rule_group,month) VALUES($1,'Food','test','2026-11') RETURNING id").bind(&owner).fetch_one(&mut *tx).await.unwrap();
        sqlx::query(
            "UPDATE transactions SET category_id=$1,excluded_from_statistics=true WHERE id=$2",
        )
        .bind(category)
        .bind(id)
        .execute(&mut *tx)
        .await
        .unwrap();
        let plan:i32=sqlx::query_scalar("INSERT INTO plan_items(owner_id,month,name,direction,amount,currency) VALUES($1,'2026-11','Food','DBIT',55.14,'EUR') RETURNING id").bind(&owner).fetch_one(&mut *tx).await.unwrap();
        sqlx::query("INSERT INTO plan_item_transactions(transaction_id,item_id) VALUES($1,$2)")
            .bind(id)
            .bind(plan)
            .execute(&mut *tx)
            .await
            .unwrap();
        let before = balance(&mut tx, account.id).await;
        assert!(
            !upsert(
                &mut tx,
                &account,
                raw("booked", BankStatus::Booked, "2026-11-09")
            )
            .await
            .unwrap()
        );
        assert_eq!(balance(&mut tx, account.id).await, before);
        let row:ImportedTransaction=sqlx::query_as("SELECT id,external_id,booking_date,value_date,amount,currency,direction,category_id,category,excluded_from_statistics,raw_data FROM transactions WHERE account_id=$1").bind(account.id).fetch_one(&mut *tx).await.unwrap();
        assert_eq!(row.id, id);
        assert_eq!(row.category_id, Some(category));
        assert!(row.excluded_from_statistics);
        assert_eq!(
            row.booking_date.unwrap().date_naive().to_string(),
            "2026-11-06"
        );
        assert_eq!(
            sqlx::query_scalar::<_, i32>(
                "SELECT item_id FROM plan_item_transactions WHERE transaction_id=$1"
            )
            .bind(id)
            .fetch_one(&mut *tx)
            .await
            .unwrap(),
            plan
        );
        // Re-fetching either provider representation remains idempotent.
        assert!(
            !upsert(
                &mut tx,
                &account,
                raw("pending", BankStatus::Pending, "2026-11-06")
            )
            .await
            .unwrap()
        );
        assert!(
            !upsert(
                &mut tx,
                &account,
                raw("booked", BankStatus::Booked, "2026-11-09")
            )
            .await
            .unwrap()
        );
        assert_eq!(balance(&mut tx, account.id).await, before);
        tx.commit().await.unwrap();
    }
    #[tokio::test]
    #[ignore = "requires isolated TEST_DATABASE_URL PostgreSQL"]
    async fn duplicate_repair_preserves_annotations_and_adjustment() {
        let (state, owner, account) = setup().await;
        let mut tx = db::begin(&state.pool, &owner).await.unwrap();
        let pending = raw("pending", BankStatus::Pending, "2026-11-06");
        assert!(upsert(&mut tx, &account, pending.clone()).await.unwrap());
        let survivor: i32 = sqlx::query_scalar("SELECT id FROM transactions WHERE account_id=$1")
            .bind(account.id)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        let booked = raw("booked", BankStatus::Booked, "2026-11-09");
        let duplicate:i32=sqlx::query_scalar("INSERT INTO transactions(account_id,external_id,booking_date,value_date,amount,currency,direction,raw_data) VALUES($1,'booked','2026-11-09','2026-11-09',55.14,'EUR','DBIT',$2) RETURNING id").bind(account.id).bind(SqlJson(&booked)).fetch_one(&mut *tx).await.unwrap();
        let category:i32=sqlx::query_scalar("INSERT INTO categories(owner_id,name,rule_group,month) VALUES($1,'Food','test','2026-11') RETURNING id").bind(&owner).fetch_one(&mut *tx).await.unwrap();
        sqlx::query(
            "INSERT INTO expense_splits(transaction_id,category_id,amount) VALUES($1,$2,55.14)",
        )
        .bind(duplicate)
        .bind(category)
        .execute(&mut *tx)
        .await
        .unwrap();
        assert!(!upsert(&mut tx, &account, booked).await.unwrap());
        assert_eq!(
            sqlx::query_scalar::<_, i32>(
                "SELECT transaction_id FROM expense_splits WHERE category_id=$1"
            )
            .bind(category)
            .fetch_one(&mut *tx)
            .await
            .unwrap(),
            survivor
        );
        assert_eq!(balance(&mut tx, account.id).await, Decimal::new(94486, 2));
        let count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM transactions WHERE account_id=$1")
                .bind(account.id)
                .fetch_one(&mut *tx)
                .await
                .unwrap();
        assert_eq!(count, 1);
        tx.commit().await.unwrap();
    }

    #[tokio::test]
    #[ignore = "requires isolated TEST_DATABASE_URL PostgreSQL"]
    async fn legacy_identifier_free_fee_does_not_duplicate_on_first_rust_sync() {
        let (state, owner, account) = setup().await;
        let mut tx = db::begin(&state.pool, &owner).await.unwrap();
        // Actual old JSON shape: absent optional fields, not new DTO null members.
        let legacy = r#"{"booking_date":"2026-11-06","credit_debit_indicator":"DBIT","remittance_information":["Monthly account fee"],"status":"BOOK","transaction_amount":{"amount":"2.50","currency":"EUR"}}"#;
        let legacy_id = format!("{:x}", Sha256::digest(legacy.as_bytes()));
        let id:i32=sqlx::query_scalar("INSERT INTO transactions(account_id,external_id,booking_date,amount,currency,direction,raw_data) VALUES($1,$2,'2026-11-06',2.50,'EUR','DBIT',$3::json) RETURNING id")
            .bind(account.id).bind(&legacy_id).bind(legacy).fetch_one(&mut *tx).await.unwrap();
        let before = balance(&mut tx, account.id).await;
        let incoming: BankTransaction = serde_json::from_str(legacy).unwrap();
        assert_ne!(external_id(&incoming).unwrap(), legacy_id);
        assert!(!upsert(&mut tx, &account, incoming.clone()).await.unwrap());
        assert!(!upsert(&mut tx, &account, incoming).await.unwrap());
        let ids: Vec<i32> = sqlx::query_scalar("SELECT id FROM transactions WHERE account_id=$1")
            .bind(account.id)
            .fetch_all(&mut *tx)
            .await
            .unwrap();
        assert_eq!(ids, vec![id]);
        assert_eq!(balance(&mut tx, account.id).await, before);
        tx.commit().await.unwrap();
    }
    #[tokio::test]
    #[ignore = "requires isolated TEST_DATABASE_URL PostgreSQL"]
    async fn legacy_nullable_provider_amount_can_be_read_and_reimported() {
        let (state, owner, account) = setup().await;
        let mut tx = db::begin(&state.pool, &owner).await.unwrap();
        for (reference, amount_json) in [
            ("empty-amount", "{}"),
            ("null-amount", r#"{"amount":null,"currency":"EUR"}"#),
        ] {
            let json = format!(
                r#"{{"entry_reference":"{reference}","booking_date":"2026-11-06","transaction_amount":{amount_json},"status":"BOOK","credit_debit_indicator":"DBIT"}}"#
            );
            sqlx::query("INSERT INTO transactions(account_id,external_id,booking_date,raw_data) VALUES($1,$2,'2026-11-06',$3::json)").bind(account.id).bind(reference).bind(&json).execute(&mut *tx).await.unwrap();
            assert!(
                !upsert(&mut tx, &account, serde_json::from_str(&json).unwrap())
                    .await
                    .unwrap()
            );
        }
        assert_eq!(stored(&mut tx, account.id).await.len(), 2);
        assert_eq!(balance(&mut tx, account.id).await, Decimal::new(1000, 0));
    }
}
