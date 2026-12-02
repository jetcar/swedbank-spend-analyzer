use crate::{AppError, AppState, auth::Owner, contracts::*, db};
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    routing::{get, patch, post, put},
};
use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, Postgres, Transaction};
pub(crate) type Db = Transaction<'static, Postgres>;
pub(crate) type Result<T> = std::result::Result<T, AppError>;
pub(crate) mod categories;
pub(crate) mod planning;
mod reports;
#[cfg(test)]
mod tests;
mod transactions;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/accounts", get(accounts))
        .route("/api/accounts/{id}/balance", patch(account_balance))
        .route("/api/accounts/{id}/currency", patch(account_currency))
        .route("/api/accounts/{id}/name", patch(account_name))
        .route("/api/accounts/{id}/monitor", patch(account_monitor))
        .route("/api/transactions", get(transactions::list))
        .route(
            "/api/transactions/{id}/statistics",
            patch(transactions::statistics),
        )
        .route("/api/expenses", get(transactions::expenses))
        .route("/api/expenses/{id}/category", patch(transactions::assign))
        .route("/api/expenses/{id}/splits", put(transactions::split))
        .route(
            "/api/categories",
            get(categories::list).post(categories::create),
        )
        .route(
            "/api/categories/{id}",
            patch(categories::update).delete(categories::delete),
        )
        .route("/api/plan", get(planning::list))
        .route("/api/plan/items", post(planning::create))
        .route(
            "/api/plan/items/{id}",
            patch(planning::update).delete(planning::delete),
        )
        .route("/api/summary", get(reports::summary))
        .route("/api/daily-summary", get(reports::daily_summary))
        .route("/api/daily-breakdown", get(reports::daily_breakdown))
}
pub(crate) fn bad(message: &str) -> AppError {
    AppError(axum::http::StatusCode::BAD_REQUEST, message.into())
}
pub(crate) fn missing() -> AppError {
    AppError(
        axum::http::StatusCode::NOT_FOUND,
        "Resource not found".into(),
    )
}
pub(crate) fn conflict(message: &str) -> AppError {
    AppError(axum::http::StatusCode::CONFLICT, message.into())
}
pub(crate) fn today() -> NaiveDate {
    Utc::now()
        .with_timezone(&chrono_tz::Europe::Tallinn)
        .date_naive()
}
pub(crate) fn current_month() -> String {
    today().format("%Y-%m").to_string()
}
pub(crate) fn month_bounds(month: &str) -> Result<(DateTime<Utc>, DateTime<Utc>)> {
    let (start, next) = crate::domain::month_bounds(month).map_err(|e| bad(&e))?;
    Ok((
        start
            .and_hms_opt(0, 0, 0)
            .ok_or_else(|| bad("Invalid date"))?
            .and_utc(),
        next.and_hms_opt(0, 0, 0)
            .ok_or_else(|| bad("Invalid date"))?
            .and_utc(),
    ))
}
pub(crate) fn validate_name(name: &str) -> Result<String> {
    let value = name.trim();
    if value.is_empty() || value.chars().count() > 100 {
        Err(bad("Name must contain 1 to 100 characters"))
    } else {
        Ok(value.into())
    }
}
pub(crate) fn validate_money(value: Decimal) -> Result<()> {
    if value.scale() > 2 || value.abs() >= Decimal::from(10_000_000_000_000_000_i64) {
        Err(bad(
            "Amount must have at most 18 digits and two decimal places",
        ))
    } else {
        Ok(())
    }
}
pub(crate) fn validate_currency(value: &str) -> Result<()> {
    if value.len() == 3 && value.bytes().all(|b| b.is_ascii_uppercase()) {
        Ok(())
    } else {
        Err(bad("Expected three-letter uppercase currency"))
    }
}
pub(crate) fn money(value: Decimal) -> String {
    format!("{value:.2}")
}
#[derive(Deserialize, Default)]
pub(crate) struct MonthQuery {
    pub month: Option<String>,
    pub language: Option<String>,
}
#[derive(Serialize)]
struct Deleted {
    id: i32,
    deleted: bool,
}
#[derive(FromRow)]
pub(crate) struct AccountRow {
    pub id: i32,
    pub iban: Option<String>,
    pub name: Option<String>,
    pub bank_name: Option<String>,
    pub custom_name: Option<String>,
    pub currency: Option<String>,
    pub monitored: bool,
    pub balance: Decimal,
}
const BALANCE_SQL: &str = "SELECT a.id,a.iban,coalesce(a.custom_name,a.name) AS name,a.name AS bank_name,a.custom_name,a.currency,a.monitored,a.balance_adjustment+coalesce((SELECT sum(CASE t.direction WHEN 'CRDT' THEN abs(t.amount) WHEN 'DBIT' THEN -abs(t.amount) ELSE 0 END) FROM transactions t WHERE t.account_id=a.id AND (a.currency IS NULL OR t.currency IS NULL OR t.currency=a.currency)),0) AS balance FROM accounts a JOIN bank_sessions b ON b.id=a.session_id WHERE b.owner_id=$1 ORDER BY a.id";
pub(crate) async fn account_rows(tx: &mut Db, owner: &str) -> Result<Vec<AccountRow>> {
    Ok(sqlx::query_as(BALANCE_SQL)
        .bind(owner)
        .fetch_all(&mut **tx)
        .await?)
}
async fn accounts(
    State(s): State<AppState>,
    Extension(Owner(owner)): Extension<Owner>,
) -> Result<Json<Vec<AccountDto>>> {
    let mut tx = db::begin(&s.pool, &owner).await?;
    Ok(Json(
        account_rows(&mut tx, &owner)
            .await?
            .into_iter()
            .map(|a| AccountDto {
                id: a.id,
                iban: a.iban,
                name: a.name,
                bank_name: a.bank_name,
                custom_name: a.custom_name,
                currency: a.currency,
                monitored: a.monitored,
                balance: a.balance,
            })
            .collect(),
    ))
}
async fn lock_account(tx: &mut Db, owner: &str, id: i32) -> Result<()> {
    let found:Option<i32>=sqlx::query_scalar("SELECT a.id FROM accounts a JOIN bank_sessions b ON b.id=a.session_id WHERE b.owner_id=$1 AND a.id=$2 FOR UPDATE OF a").bind(owner).bind(id).fetch_optional(&mut **tx).await?;
    found.ok_or_else(missing)?;
    Ok(())
}
#[derive(Serialize)]
struct BalanceResult {
    id: i32,
    balance: String,
}
async fn account_balance(
    State(s): State<AppState>,
    Extension(Owner(owner)): Extension<Owner>,
    Path(id): Path<i32>,
    Json(input): Json<AccountBalanceSettings>,
) -> Result<Json<BalanceResult>> {
    validate_money(input.balance)?;
    let mut tx = db::begin(&s.pool, &owner).await?;
    lock_account(&mut tx, &owner, id).await?;
    let current = account_rows(&mut tx, &owner)
        .await?
        .into_iter()
        .find(|a| a.id == id)
        .ok_or_else(missing)?
        .balance;
    sqlx::query("UPDATE accounts SET balance_adjustment=balance_adjustment+$1 WHERE id=$2")
        .bind(input.balance - current)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(BalanceResult {
        id,
        balance: money(input.balance),
    }))
}
#[derive(Serialize)]
struct CurrencyResult {
    id: i32,
    currency: String,
}
async fn account_currency(
    State(s): State<AppState>,
    Extension(Owner(owner)): Extension<Owner>,
    Path(id): Path<i32>,
    Json(input): Json<AccountCurrencySettings>,
) -> Result<Json<CurrencyResult>> {
    validate_currency(&input.currency)?;
    let mut tx = db::begin(&s.pool, &owner).await?;
    lock_account(&mut tx, &owner, id).await?;
    sqlx::query("UPDATE accounts SET currency=$1 WHERE id=$2")
        .bind(&input.currency)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(CurrencyResult {
        id,
        currency: input.currency,
    }))
}
#[derive(Serialize)]
struct NameResult {
    id: i32,
    name: String,
}
async fn account_name(
    State(s): State<AppState>,
    Extension(Owner(owner)): Extension<Owner>,
    Path(id): Path<i32>,
    Json(input): Json<AccountNameSettings>,
) -> Result<Json<NameResult>> {
    let name = validate_name(&input.name)?;
    let mut tx = db::begin(&s.pool, &owner).await?;
    lock_account(&mut tx, &owner, id).await?;
    sqlx::query("UPDATE accounts SET custom_name=$1 WHERE id=$2")
        .bind(&name)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(NameResult { id, name }))
}
#[derive(Deserialize, Serialize)]
struct Monitor {
    monitored: bool,
}
#[derive(Serialize)]
struct MonitorResult {
    id: i32,
    monitored: bool,
}
async fn account_monitor(
    State(s): State<AppState>,
    Extension(Owner(owner)): Extension<Owner>,
    Path(id): Path<i32>,
    Query(input): Query<Monitor>,
) -> Result<Json<MonitorResult>> {
    let mut tx = db::begin(&s.pool, &owner).await?;
    lock_account(&mut tx, &owner, id).await?;
    sqlx::query("UPDATE accounts SET monitored=$1 WHERE id=$2")
        .bind(input.monitored)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(MonitorResult {
        id,
        monitored: input.monitored,
    }))
}
