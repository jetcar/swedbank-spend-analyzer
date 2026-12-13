use super::*;
use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use std::sync::Arc;
use tower::ServiceExt;

async fn request(app: Router, method: &str, url: &str, body: &str) -> (StatusCode, Vec<u8>) {
    let response = app
        .oneshot(
            Request::builder()
                .method(method)
                .uri(url)
                .header("content-type", "application/json")
                .body(Body::from(body.to_owned()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (status, bytes.to_vec())
}
fn decode<T: serde::de::DeserializeOwned>(result: (StatusCode, Vec<u8>)) -> T {
    assert_eq!(
        result.0,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&result.1)
    );
    serde_json::from_slice(&result.1).unwrap()
}

/// Runs only against an explicitly supplied local synthetic database.
#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL and PASSI_AUTH_ENABLED=0"]
async fn postgres_accounts_splits_exclusion_forecast_and_owner_isolation() {
    let url = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL required");
    assert!(
        url.contains("localhost") || url.contains("127.0.0.1"),
        "Integration tests require a local database"
    );
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(5)
        .connect(&url)
        .await
        .unwrap();
    let owner = format!("test-{}@example.test", uuid::Uuid::new_v4());
    let mut config = crate::config::Config::from_env().unwrap();
    config.database_url = url;
    let state = AppState {
        pool: pool.clone(),
        config: Arc::new(config),
        http: reqwest::Client::new(),
        auth: Arc::new(crate::auth::AuthState::default()),
    };
    let app = router()
        .layer(Extension(Owner(owner.clone())))
        .with_state(state.clone());
    let month = current_month();
    let (start, _) = month_bounds(&month).unwrap();
    // Simulate the legacy SQLAlchemy schema: Python supplied these defaults,
    // so the PostgreSQL columns themselves have no server-side defaults.
    let schema = db::tenant_schema_name(&owner).unwrap();
    let mut legacy = pool.begin().await.unwrap();
    sqlx::query(&format!("CREATE SCHEMA \"{schema}\""))
        .execute(&mut *legacy)
        .await
        .unwrap();
    sqlx::query("SELECT set_config('search_path',$1,true)")
        .bind(format!("\"{schema}\",pg_catalog"))
        .execute(&mut *legacy)
        .await
        .unwrap();
    for statement in [
        "CREATE TABLE bank_sessions(id SERIAL PRIMARY KEY,owner_id VARCHAR(320) NOT NULL,enable_session_id VARCHAR(100) UNIQUE NOT NULL,bank_name VARCHAR(100) NOT NULL,country VARCHAR(2) NOT NULL,valid_until TIMESTAMPTZ,raw_data JSON NOT NULL,created_at TIMESTAMPTZ NOT NULL)",
        "CREATE TABLE accounts(id SERIAL PRIMARY KEY,session_id INTEGER NOT NULL REFERENCES bank_sessions(id) ON DELETE CASCADE,bank_account_id VARCHAR(200) NOT NULL,identification_hash VARCHAR(500),iban VARCHAR(50),name VARCHAR(300),currency VARCHAR(3),monitored BOOLEAN NOT NULL,balance_adjustment NUMERIC(24,2) NOT NULL DEFAULT 0,raw_data JSON NOT NULL)",
        "CREATE TABLE categories(id SERIAL PRIMARY KEY,owner_id VARCHAR(320) NOT NULL,name VARCHAR(100) NOT NULL,rule_group VARCHAR(36) NOT NULL,icon VARCHAR(20) NOT NULL,month VARCHAR(7) NOT NULL,budget NUMERIC(18,2) NOT NULL,budget_period VARCHAR(10) NOT NULL DEFAULT 'month',currency VARCHAR(3) NOT NULL DEFAULT 'EUR',forecast_mode VARCHAR(10) NOT NULL DEFAULT 'budget',payment_status VARCHAR(10) NOT NULL DEFAULT 'auto',enabled BOOLEAN NOT NULL,name_customized BOOLEAN NOT NULL DEFAULT false,use_previous_month_items BOOLEAN NOT NULL DEFAULT false,excluded_previous_item_ids INTEGER[] NOT NULL DEFAULT '{}',created_at TIMESTAMPTZ NOT NULL,CONSTRAINT uq_category_owner_name_month UNIQUE(owner_id,name,month))",
        "CREATE TABLE category_rules(id SERIAL PRIMARY KEY,owner_id VARCHAR(320) NOT NULL,merchant_key VARCHAR(500) NOT NULL,category_name VARCHAR(100) NOT NULL,category_icon VARCHAR(20),category_group VARCHAR(36),created_at TIMESTAMPTZ NOT NULL,CONSTRAINT uq_category_rule_owner_merchant UNIQUE(owner_id,merchant_key))",
    ] {
        sqlx::query(statement).execute(&mut *legacy).await.unwrap();
    }
    legacy.commit().await.unwrap();
    let mut tx = db::begin(&pool, &owner).await.unwrap();
    let session:i32=sqlx::query_scalar("INSERT INTO bank_sessions(owner_id,enable_session_id,bank_name,country,raw_data) VALUES($1,$2,'test','EE','{}') RETURNING id").bind(&owner).bind(uuid::Uuid::new_v4().to_string()).fetch_one(&mut *tx).await.unwrap();
    let account:i32=sqlx::query_scalar("INSERT INTO accounts(session_id,bank_account_id,iban,name,currency,balance_adjustment,raw_data) VALUES($1,'test','EE123','Bank name','EUR',1000,'{}') RETURNING id").bind(session).fetch_one(&mut *tx).await.unwrap();
    let tid:i32=sqlx::query_scalar("INSERT INTO transactions(account_id,external_id,booking_date,amount,currency,direction,description,raw_data) VALUES($1,'t1',$2,30.00,'EUR','DBIT','Coffee','{}') RETURNING id").bind(account).bind(start).fetch_one(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    let accounts: Vec<AccountDto> = decode(request(app.clone(), "GET", "/api/accounts", "").await);
    assert_eq!(accounts[0].balance, Decimal::from(970));
    assert_eq!(
        request(
            app.clone(),
            "PATCH",
            &format!("/api/accounts/{account}/name"),
            r#"{"name":"Everyday"}"#
        )
        .await
        .0,
        StatusCode::OK
    );
    let accounts: Vec<AccountDto> = decode(request(app.clone(), "GET", "/api/accounts", "").await);
    assert_eq!(accounts[0].name.as_deref(), Some("Everyday"));
    assert_eq!(accounts[0].bank_name.as_deref(), Some("Bank name"));
    let c1: CategoryDto = decode(
        request(
            app.clone(),
            "POST",
            "/api/categories",
            &format!(
                r#"{{"name":"Food","month":"{month}","budget":"40.00","budget_period":"day"}}"#
            ),
        )
        .await,
    );
    let c2: CategoryDto = decode(
        request(
            app.clone(),
            "POST",
            "/api/categories",
            &format!(r#"{{"name":"Work","month":"{month}"}}"#),
        )
        .await,
    );
    let invalid = format!(
        r#"{{"splits":[{{"category_id":{},"amount":"10.00"}},{{"category_id":{},"amount":"21.00"}}]}}"#,
        c1.id, c2.id
    );
    assert_eq!(
        request(
            app.clone(),
            "PUT",
            &format!("/api/expenses/{tid}/splits"),
            &invalid
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let valid = format!(
        r#"{{"splits":[{{"category_id":{},"amount":"10.00"}},{{"category_id":{},"amount":"20.00"}}]}}"#,
        c1.id, c2.id
    );
    let split: SplitAssignmentDto = decode(
        request(
            app.clone(),
            "PUT",
            &format!("/api/expenses/{tid}/splits"),
            &valid,
        )
        .await,
    );
    assert_eq!(split.splits.len(), 2);
    let categories: Vec<CategoryDto> = decode(
        request(
            app.clone(),
            "GET",
            &format!("/api/categories?month={month}"),
            "",
        )
        .await,
    );
    assert_eq!(
        categories.iter().find(|c| c.id == c1.id).unwrap().spent,
        Decimal::from(10)
    );
    assert_eq!(
        categories.iter().find(|c| c.id == c2.id).unwrap().spent,
        Decimal::from(20)
    );
    let updated: CategoryDto = decode(
        request(
            app.clone(),
            "PATCH",
            &format!("/api/categories/{}", c1.id),
            r#"{"icon":"☕"}"#,
        )
        .await,
    );
    assert_eq!(
        updated.spent,
        Decimal::from(10),
        "PATCH must preserve actual split totals"
    );
    let _: StatisticsDto = decode(
        request(
            app.clone(),
            "PATCH",
            &format!("/api/transactions/{tid}/statistics"),
            r#"{"excluded_from_statistics":true}"#,
        )
        .await,
    );
    let accounts: Vec<AccountDto> = decode(request(app.clone(), "GET", "/api/accounts", "").await);
    assert_eq!(accounts[0].balance, Decimal::from(970));
    let categories: Vec<CategoryDto> = decode(
        request(
            app.clone(),
            "GET",
            &format!("/api/categories?month={month}"),
            "",
        )
        .await,
    );
    assert!(categories.iter().all(|c| c.spent == Decimal::ZERO));
    let plan: PlanDto =
        decode(request(app.clone(), "GET", &format!("/api/plan?month={month}"), "").await);
    assert_eq!(plan.totals[0].balance, Decimal::from(970));
    assert_eq!(
        plan.categories
            .iter()
            .find(|c| c.id == c1.id)
            .unwrap()
            .actual,
        Decimal::ZERO
    );
    let _: StatisticsDto = decode(
        request(
            app.clone(),
            "PATCH",
            &format!("/api/transactions/{tid}/statistics"),
            r#"{"excluded_from_statistics":false}"#,
        )
        .await,
    );
    let _: AssignmentDto = decode(
        request(
            app.clone(),
            "PATCH",
            &format!("/api/expenses/{tid}/category"),
            &format!(r#"{{"category_id":{}}}"#, c1.id),
        )
        .await,
    );
    let item: PlanItemDto = decode(request(app.clone(), "POST", "/api/plan/items", &format!(r#"{{"name":"One off","month":"{month}","direction":"DBIT","amount":"30.00","currency":"EUR","transaction_ids":[{tid}]}}"#)).await);
    assert_eq!(item.actual, Decimal::from(30));
    assert_eq!(item.remaining, Decimal::ZERO);
    assert_eq!(request(app.clone(), "POST", "/api/plan/items", &format!(r#"{{"name":"Duplicate","month":"{month}","direction":"DBIT","amount":"30.00","currency":"EUR","transaction_ids":[{tid}]}}"#)).await.0,StatusCode::CONFLICT);
    let plan: PlanDto =
        decode(request(app.clone(), "GET", &format!("/api/plan?month={month}"), "").await);
    assert_eq!(
        plan.categories
            .iter()
            .find(|c| c.id == c1.id)
            .unwrap()
            .actual,
        Decimal::ZERO,
        "one-off reservation must not double count category actual"
    );
    let mut tx = db::begin(&pool, &owner).await.unwrap();
    let second:i32=sqlx::query_scalar("INSERT INTO transactions(account_id,external_id,booking_date,amount,currency,direction,description,raw_data) VALUES($1,'t2',$2,50.00,'EUR','DBIT','Paid at CUBE CAFE','{}') RETURNING id").bind(account).bind(start).fetch_one(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    let _: CategoryDto = decode(
        request(
            app.clone(),
            "PATCH",
            &format!("/api/categories/{}", c2.id),
            r#"{"auto_keywords":["CUBE CAFE"]}"#,
        )
        .await,
    );
    let transactions: Vec<TransactionDto> =
        decode(request(app.clone(), "GET", "/api/transactions", "").await);
    assert_eq!(
        transactions
            .iter()
            .find(|t| t.id == second)
            .unwrap()
            .category_id,
        Some(c2.id)
    );
    assert_eq!(
        request(
            app.clone(),
            "PATCH",
            &format!("/api/categories/{}", c1.id),
            r#"{"auto_keywords":["cube cafe"]}"#
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    let breakdown: Vec<DailyBreakdownDto> = decode(
        request(
            app.clone(),
            "GET",
            &format!("/api/daily-breakdown?month={month}"),
            "",
        )
        .await,
    );
    assert_eq!(breakdown[0].total, Decimal::from(80));
    assert_eq!(breakdown[0].count, 2);
    let mut tx = db::begin(&pool, &owner).await.unwrap();
    sqlx::query("INSERT INTO transactions(account_id,external_id,booking_date,amount,currency,direction,description,category_id,raw_data) VALUES($1,'income',$2,7.00,'EUR','CRDT','Refund',$3,'{}')").bind(account).bind(start).bind(c2.id).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    let updated: CategoryDto = decode(
        request(
            app.clone(),
            "PATCH",
            &format!("/api/categories/{}", c2.id),
            r#"{"icon":"🍽️"}"#,
        )
        .await,
    );
    assert_eq!(updated.spent, Decimal::from(50));
    assert_eq!(updated.earned, Decimal::from(7));
    let a = app.clone();
    let b = app.clone();
    let (a, b) = tokio::time::timeout(std::time::Duration::from_secs(10), async move {
        tokio::join!(
            request(a, "GET", "/api/categories?month=2098-01", ""),
            request(b, "GET", "/api/categories?month=2098-02", "")
        )
    })
    .await
    .expect("Concurrent category initialization must not deadlock");
    let a: Vec<CategoryDto> = decode(a);
    let b: Vec<CategoryDto> = decode(b);
    assert_eq!(a.len(), 2);
    assert_eq!(b.len(), 2);
    let other = router()
        .layer(Extension(Owner(format!(
            "other-{}@example.test",
            uuid::Uuid::new_v4()
        ))))
        .with_state(state);
    assert_eq!(
        request(
            other,
            "PATCH",
            &format!("/api/accounts/{account}/balance"),
            r#"{"balance":"0.00"}"#
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
}
