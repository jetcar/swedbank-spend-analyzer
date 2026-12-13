//! Every data query runs in an owner-specific PostgreSQL transaction.
use crate::AppError;
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Transaction};
use std::{collections::HashSet, sync::LazyLock};
static READY: LazyLock<tokio::sync::Mutex<HashSet<String>>> =
    LazyLock::new(|| tokio::sync::Mutex::new(HashSet::new()));

pub fn tenant_schema_name(owner: &str) -> Result<String, AppError> {
    let owner = owner.trim().to_lowercase();
    if owner.is_empty() {
        return Err(AppError(
            axum::http::StatusCode::UNAUTHORIZED,
            "Owner required".into(),
        ));
    }
    let hash = format!("{:x}", Sha256::digest(owner.as_bytes()));
    Ok(format!("tenant_{}", &hash[..24]))
}

pub async fn ensure_tenant(pool: &PgPool, owner: &str) -> Result<(), AppError> {
    if owner.starts_with("demo:") {
        return Err(AppError(
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            "Demo data must remain in memory".into(),
        ));
    }
    let schema = tenant_schema_name(owner)?;
    let options = pool.connect_options();
    let key = format!(
        "{}:{}:{}:{schema}",
        options.get_host(),
        options.get_port(),
        options.get_database().unwrap_or("")
    );
    let mut ready = READY.lock().await;
    if ready.contains(&key) {
        return Ok(());
    }
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1))")
        .bind(&schema)
        .execute(&mut *tx)
        .await?;
    // Schema name contains only a fixed prefix and hexadecimal SHA-256 characters.
    sqlx::query(&format!("CREATE SCHEMA IF NOT EXISTS \"{schema}\""))
        .execute(&mut *tx)
        .await?;
    sqlx::query("SELECT set_config('search_path',$1,true)")
        .bind(format!("\"{schema}\", pg_catalog"))
        .execute(&mut *tx)
        .await?;
    for statement in SCHEMA.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        sqlx::query(statement).execute(&mut *tx).await?;
    }
    install_triggers(&mut tx, &schema, owner).await?;
    tx.commit().await?;
    ready.insert(key);
    Ok(())
}

async fn install_triggers(
    tx: &mut Transaction<'_, Postgres>,
    schema: &str,
    owner: &str,
) -> Result<(), AppError> {
    // Both identifier and literal quoting are independent of session SQL settings.
    let owner_literal = format!("E'{}'", owner.replace('\\', "\\\\").replace('\'', "''"));
    let notification = format!(
        r#"CREATE OR REPLACE FUNCTION "{schema}".notify_data_changed() RETURNS trigger AS $$ BEGIN PERFORM pg_notify('data_changed', TG_ARGV[0]); RETURN NULL; END; $$ LANGUAGE plpgsql SET search_path = pg_catalog"#
    );
    sqlx::query(&notification).execute(&mut **tx).await?;
    for table in [
        "accounts",
        "transactions",
        "categories",
        "category_rules",
        "expense_splits",
        "plan_items",
        "plan_item_transactions",
    ] {
        sqlx::query(&format!(r#"CREATE OR REPLACE TRIGGER data_changed AFTER INSERT OR UPDATE OR DELETE ON "{schema}"."{table}" FOR EACH ROW EXECUTE FUNCTION "{schema}".notify_data_changed({owner_literal})"#)).execute(&mut **tx).await?;
    }
    let checks = [
        (
            "enforce_transaction_category_owner",
            "transactions",
            "enforce_category_owner",
            "account_id, category_id",
            format!(
                r#"IF NEW.category_id IS NULL THEN RETURN NEW; END IF; SELECT b.owner_id INTO transaction_owner FROM "{schema}".accounts a JOIN "{schema}".bank_sessions b ON b.id=a.session_id WHERE a.id=NEW.account_id; SELECT owner_id INTO target_owner FROM "{schema}".categories WHERE id=NEW.category_id;"#
            ),
        ),
        (
            "enforce_split_category_owner",
            "expense_splits",
            "enforce_category_owner",
            "transaction_id, category_id",
            format!(
                r#"SELECT b.owner_id INTO transaction_owner FROM "{schema}".transactions t JOIN "{schema}".accounts a ON a.id=t.account_id JOIN "{schema}".bank_sessions b ON b.id=a.session_id WHERE t.id=NEW.transaction_id; SELECT owner_id INTO target_owner FROM "{schema}".categories WHERE id=NEW.category_id;"#
            ),
        ),
        (
            "enforce_plan_transaction_owner",
            "plan_item_transactions",
            "enforce_plan_owner",
            "transaction_id, item_id",
            format!(
                r#"SELECT b.owner_id INTO transaction_owner FROM "{schema}".transactions t JOIN "{schema}".accounts a ON a.id=t.account_id JOIN "{schema}".bank_sessions b ON b.id=a.session_id WHERE t.id=NEW.transaction_id; SELECT owner_id INTO target_owner FROM "{schema}".plan_items WHERE id=NEW.item_id;"#
            ),
        ),
    ];
    for (function, table, trigger, columns, body) in checks {
        sqlx::query(&format!(r#"CREATE OR REPLACE FUNCTION "{schema}".{function}() RETURNS trigger AS $$ DECLARE transaction_owner VARCHAR(320); target_owner VARCHAR(320); BEGIN {body} IF transaction_owner IS DISTINCT FROM target_owner THEN RAISE EXCEPTION 'Resource owners must match'; END IF; RETURN NEW; END; $$ LANGUAGE plpgsql SET search_path=pg_catalog"#)).execute(&mut **tx).await?;
        sqlx::query(&format!(r#"CREATE OR REPLACE TRIGGER {trigger} BEFORE INSERT OR UPDATE OF {columns} ON "{schema}".{table} FOR EACH ROW EXECUTE FUNCTION "{schema}".{function}()"#)).execute(&mut **tx).await?;
    }
    Ok(())
}

pub async fn begin(pool: &PgPool, owner: &str) -> Result<Transaction<'static, Postgres>, AppError> {
    ensure_tenant(pool, owner).await?;
    let schema = tenant_schema_name(owner)?;
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT set_config('search_path',$1,true)")
        .bind(format!("\"{schema}\", pg_catalog"))
        .execute(&mut *tx)
        .await?;
    Ok(tx)
}

pub async fn begin_snapshot(
    pool: &PgPool,
    owner: &str,
) -> Result<Transaction<'static, Postgres>, AppError> {
    ensure_tenant(pool, owner).await?;
    let schema = tenant_schema_name(owner)?;
    let mut tx = pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ")
        .execute(&mut *tx)
        .await?;
    sqlx::query("SELECT set_config('search_path',$1,true)")
        .bind(format!("\"{schema}\", pg_catalog"))
        .execute(&mut *tx)
        .await?;
    Ok(tx)
}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS bank_sessions (id SERIAL PRIMARY KEY, owner_id VARCHAR(320) NOT NULL, enable_session_id VARCHAR(100) UNIQUE NOT NULL, bank_name VARCHAR(100) NOT NULL, country VARCHAR(2) NOT NULL, valid_until TIMESTAMPTZ, raw_data JSON NOT NULL, created_at TIMESTAMPTZ DEFAULT now());
CREATE TABLE IF NOT EXISTS accounts (id SERIAL PRIMARY KEY, session_id INTEGER NOT NULL REFERENCES bank_sessions(id) ON DELETE CASCADE, bank_account_id VARCHAR(200) NOT NULL, identification_hash VARCHAR(500), iban VARCHAR(50), name VARCHAR(300), custom_name VARCHAR(100), currency VARCHAR(3), monitored BOOLEAN NOT NULL DEFAULT true, balance_adjustment NUMERIC(24,2) NOT NULL DEFAULT 0, raw_data JSON NOT NULL);
CREATE TABLE IF NOT EXISTS categories (id SERIAL PRIMARY KEY, owner_id VARCHAR(320) NOT NULL, name VARCHAR(100) NOT NULL, rule_group VARCHAR(36) NOT NULL, icon VARCHAR(20) NOT NULL DEFAULT '🏷️', month VARCHAR(7) NOT NULL, budget NUMERIC(18,2) NOT NULL DEFAULT 0, budget_period VARCHAR(10) NOT NULL DEFAULT 'month', currency VARCHAR(3) NOT NULL DEFAULT 'EUR', forecast_mode VARCHAR(10) NOT NULL DEFAULT 'budget', payment_status VARCHAR(10) NOT NULL DEFAULT 'auto', enabled BOOLEAN NOT NULL DEFAULT true, name_customized BOOLEAN NOT NULL DEFAULT false, use_previous_month_items BOOLEAN NOT NULL DEFAULT false, excluded_previous_item_ids INTEGER[] NOT NULL DEFAULT '{}', created_at TIMESTAMPTZ DEFAULT now(), CONSTRAINT uq_category_owner_name_month UNIQUE(owner_id,name,month));
CREATE TABLE IF NOT EXISTS category_rules (id SERIAL PRIMARY KEY, owner_id VARCHAR(320) NOT NULL, merchant_key VARCHAR(500) NOT NULL, category_name VARCHAR(100) NOT NULL, category_icon VARCHAR(20), category_group VARCHAR(36), created_at TIMESTAMPTZ DEFAULT now(), CONSTRAINT uq_category_rule_owner_merchant UNIQUE(owner_id,merchant_key));
CREATE TABLE IF NOT EXISTS transactions (id SERIAL PRIMARY KEY, account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE, external_id VARCHAR(500) NOT NULL, booking_date TIMESTAMPTZ, value_date TIMESTAMPTZ, amount NUMERIC(18,2), currency VARCHAR(3), direction VARCHAR(4), description TEXT, category VARCHAR(100), excluded_from_statistics BOOLEAN NOT NULL DEFAULT false, category_id INTEGER REFERENCES categories(id) ON DELETE SET NULL, raw_data JSON NOT NULL, CONSTRAINT uq_transaction_account_external UNIQUE(account_id,external_id));
CREATE TABLE IF NOT EXISTS expense_splits (id SERIAL PRIMARY KEY, transaction_id INTEGER NOT NULL REFERENCES transactions(id) ON DELETE CASCADE, category_id INTEGER NOT NULL REFERENCES categories(id) ON DELETE CASCADE, amount NUMERIC(18,2) NOT NULL, CONSTRAINT uq_expense_split_category UNIQUE(transaction_id,category_id));
CREATE TABLE IF NOT EXISTS plan_items (id SERIAL PRIMARY KEY, owner_id VARCHAR(320) NOT NULL, month VARCHAR(7) NOT NULL, name VARCHAR(100) NOT NULL, direction VARCHAR(4) NOT NULL, amount NUMERIC(18,2) NOT NULL, currency VARCHAR(3) NOT NULL, payment_status VARCHAR(10) NOT NULL DEFAULT 'auto');
CREATE TABLE IF NOT EXISTS plan_item_transactions (transaction_id INTEGER PRIMARY KEY REFERENCES transactions(id) ON DELETE CASCADE, item_id INTEGER NOT NULL REFERENCES plan_items(id) ON DELETE CASCADE);
ALTER TABLE accounts ADD COLUMN IF NOT EXISTS custom_name VARCHAR(100);
ALTER TABLE categories ADD COLUMN IF NOT EXISTS budget_period VARCHAR(10) NOT NULL DEFAULT 'month';
ALTER TABLE categories ADD COLUMN IF NOT EXISTS currency VARCHAR(3) NOT NULL DEFAULT 'EUR';
ALTER TABLE categories ADD COLUMN IF NOT EXISTS forecast_mode VARCHAR(10) NOT NULL DEFAULT 'budget';
ALTER TABLE categories ADD COLUMN IF NOT EXISTS payment_status VARCHAR(10) NOT NULL DEFAULT 'auto';
ALTER TABLE categories ADD COLUMN IF NOT EXISTS name_customized BOOLEAN NOT NULL DEFAULT false;
ALTER TABLE categories ADD COLUMN IF NOT EXISTS use_previous_month_items BOOLEAN NOT NULL DEFAULT false;
ALTER TABLE categories ADD COLUMN IF NOT EXISTS excluded_previous_item_ids INTEGER[] NOT NULL DEFAULT '{}';
ALTER TABLE bank_sessions ALTER COLUMN created_at SET DEFAULT now();
ALTER TABLE accounts ALTER COLUMN monitored SET DEFAULT true;
ALTER TABLE accounts ALTER COLUMN balance_adjustment SET DEFAULT 0;
ALTER TABLE categories ALTER COLUMN icon SET DEFAULT '🏷️';
ALTER TABLE categories ALTER COLUMN month SET DEFAULT to_char(CURRENT_TIMESTAMP AT TIME ZONE 'UTC','YYYY-MM');
ALTER TABLE categories ALTER COLUMN budget SET DEFAULT 0;
ALTER TABLE categories ALTER COLUMN budget_period SET DEFAULT 'month';
ALTER TABLE categories ALTER COLUMN currency SET DEFAULT 'EUR';
ALTER TABLE categories ALTER COLUMN forecast_mode SET DEFAULT 'budget';
ALTER TABLE categories ALTER COLUMN payment_status SET DEFAULT 'auto';
ALTER TABLE categories ALTER COLUMN enabled SET DEFAULT true;
ALTER TABLE categories ALTER COLUMN name_customized SET DEFAULT false;
ALTER TABLE categories ALTER COLUMN use_previous_month_items SET DEFAULT false;
ALTER TABLE categories ALTER COLUMN excluded_previous_item_ids SET DEFAULT '{}';
ALTER TABLE categories ALTER COLUMN created_at SET DEFAULT now();
ALTER TABLE category_rules ALTER COLUMN created_at SET DEFAULT now();
ALTER TABLE transactions ALTER COLUMN excluded_from_statistics SET DEFAULT false;
ALTER TABLE plan_items ALTER COLUMN payment_status SET DEFAULT 'auto';
CREATE INDEX IF NOT EXISTS ix_transactions_account_id ON transactions(account_id);
CREATE INDEX IF NOT EXISTS ix_transactions_booking_date ON transactions(booking_date);
"#;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn schema_is_normalized_and_cannot_inject_identifiers() {
        assert_eq!(
            tenant_schema_name(" ADMIN@passi.cloud ").unwrap(),
            tenant_schema_name("admin@passi.cloud").unwrap()
        );
        let schema = tenant_schema_name("\"; DROP SCHEMA public;--").unwrap();
        assert_eq!(schema.len(), 31);
        assert!(schema[7..].bytes().all(|b| b.is_ascii_hexdigit()));
        assert!(tenant_schema_name(" ").is_err());
    }
}
