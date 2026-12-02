use super::*;

async fn decode<T: DeserializeOwned>(response: Result<Response>) -> T {
    let response = response.unwrap();
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    serde_json::from_slice(&bytes).unwrap()
}
fn request(t: &mut Tenant, method: &str, path: &str, body: &str) -> Result<Response> {
    dispatch(t, method, path, DemoQuery::default(), body.as_bytes())
}
fn bank_transaction(id: &str, status: BankStatus, amount: &str) -> BankTransaction {
    BankTransaction {
        transaction_id: Some(id.into()),
        status: Some(status),
        booking_date: Some(Utc::now().date_naive().to_string()).into(),
        transaction_amount: Some(BankAmount {
            amount: Some(amount.parse().unwrap()),
            currency: Some("EUR".into()),
        }),
        credit_debit_indicator: Some(Direction::Debit),
        creditor: Some(BankParty {
            name: Some("CUBE CAFE".into()),
        }),
        remittance_information: Some(Remittance::Text(
            if status == BankStatus::Pending {
                "OST 547025******6630 12:30 CUBE CAFE"
            } else {
                "Intressivaba kuni 11.12.2026; 547025******6630 CUBE CAFE"
            }
            .into(),
        )),
        ..Default::default()
    }
}
fn bank_account(transactions: Vec<BankTransaction>) -> DemoBankAccount {
    DemoBankAccount {
        bank_account_id: "sandbox-account".into(),
        iban: Some("EEDEMO".into()),
        name: Some("Sandbox account".into()),
        currency: Some("EUR".into()),
        transactions,
    }
}

#[tokio::test]
async fn memory_demo_crud_rules_splits_planning_and_settlement() {
    let owner = format!("demo:{}", uuid::Uuid::new_v4());
    create(owner.clone()).await.unwrap();
    assert!(is_active(&owner).await);
    import_bank_data(
        &owner,
        vec![bank_account(vec![bank_transaction(
            "pending",
            BankStatus::Pending,
            "30.00",
        )])],
    )
    .await
    .unwrap();
    let mut t = STORE.lock().await.get(&owner).unwrap().clone();
    let month = Tenant::current_month();
    let account = t.accounts[0].dto.id;
    let tid = t.transactions[0].dto.id;
    let accounts: Vec<AccountDto> = decode(request(&mut t, "GET", "/api/accounts", "")).await;
    assert_eq!(accounts[0].balance, Decimal::from(-30));
    let _: AccountDto = decode(request(
        &mut t,
        "PATCH",
        &format!("/api/accounts/{account}/balance"),
        r#"{"balance":"970.00"}"#,
    ))
    .await;
    let renamed: AccountDto = decode(request(
        &mut t,
        "PATCH",
        &format!("/api/accounts/{account}/name"),
        r#"{"name":"Everyday"}"#,
    ))
    .await;
    assert_eq!(renamed.name.as_deref(), Some("Everyday"));
    let c1: CategoryDto = decode(request(
        &mut t,
        "POST",
        "/api/categories",
        &format!(
            r#"{{"name":"Work food","month":"{month}","budget":"40.00","budget_period":"day"}}"#
        ),
    ))
    .await;
    let c2: CategoryDto = decode(request(
        &mut t,
        "POST",
        "/api/categories",
        &format!(r#"{{"name":"Home food","month":"{month}"}}"#),
    ))
    .await;
    let _: CategoryDto = decode(request(
        &mut t,
        "PATCH",
        &format!("/api/categories/{}", c1.id),
        r#"{"auto_keywords":["CUBE CAFE"]}"#,
    ))
    .await;
    assert_eq!(t.transactions[0].dto.category_id, Some(c1.id));
    let invalid = request(
        &mut t,
        "PATCH",
        &format!("/api/categories/{}", c2.id),
        r#"{"auto_keywords":["cube cafe"]}"#,
    );
    assert_eq!(invalid.unwrap_err().0, axum::http::StatusCode::CONFLICT);
    let split = format!(
        r#"{{"splits":[{{"category_id":{},"amount":"10.00"}},{{"category_id":{},"amount":"20.00"}}]}}"#,
        c1.id, c2.id
    );
    let _: SplitAssignmentDto = decode(request(
        &mut t,
        "PUT",
        &format!("/api/expenses/{tid}/splits"),
        &split,
    ))
    .await;
    let categories: Vec<CategoryDto> = decode(request(&mut t, "GET", "/api/categories", "")).await;
    assert_eq!(
        categories.iter().find(|c| c.id == c1.id).unwrap().spent,
        Decimal::from(10)
    );
    assert_eq!(
        categories.iter().find(|c| c.id == c2.id).unwrap().spent,
        Decimal::from(20)
    );
    let item:PlanItemDto=decode(request(&mut t,"POST","/api/plan/items",&format!(r#"{{"name":"Trip","month":"{month}","direction":"DBIT","amount":"30.00","currency":"EUR","transaction_ids":[{tid}]}}"#))).await;
    assert_eq!(item.actual, Decimal::from(30));
    let plan: PlanDto = decode(request(&mut t, "GET", "/api/plan", "")).await;
    assert!(plan.categories.iter().all(|c| c.actual == Decimal::ZERO));
    assert_eq!(plan.totals[0].balance, Decimal::from(970));
    let _: StatisticsDto = decode(request(
        &mut t,
        "PATCH",
        &format!("/api/transactions/{tid}/statistics"),
        r#"{"excluded_from_statistics":true}"#,
    ))
    .await;
    let expenses: Vec<DailySummaryDto> =
        decode(request(&mut t, "GET", "/api/daily-summary", "")).await;
    assert!(expenses.is_empty());
    assert_eq!(t.account_dtos()[0].balance, Decimal::from(970));
    STORE.lock().await.insert(owner.clone(), t);
    let result = import_bank_data(
        &owner,
        vec![bank_account(vec![bank_transaction(
            "booked",
            BankStatus::Booked,
            "30.00",
        )])],
    )
    .await
    .unwrap();
    assert_eq!(result.transactions_imported, 0);
    let t = STORE.lock().await.get(&owner).unwrap().clone();
    assert_eq!(t.transactions.len(), 1);
    assert_eq!(t.transactions[0].dto.id, tid);
    assert_eq!(t.transactions[0].dto.splits.len(), 2);
    assert!(t.transactions[0].dto.excluded_from_statistics);
    assert_eq!(t.account_dtos()[0].balance, Decimal::from(970));
    assert_eq!(t.account_dtos()[0].custom_name.as_deref(), Some("Everyday"));
    remove(&owner).await;
    assert!(!is_active(&owner).await);
    assert!(assert_active(&owner).await.is_err());
}

#[tokio::test]
async fn expired_demo_never_accepts_import_or_reuses_other_owner() {
    let owner = format!("demo:{}", uuid::Uuid::new_v4());
    create(owner.clone()).await.unwrap();
    STORE.lock().await.get_mut(&owner).unwrap().expires = Utc::now() - chrono::Duration::seconds(1);
    assert!(!is_active(&owner).await);
    assert!(import_bank_data(&owner, vec![]).await.is_err());
    assert!(import_bank_data("real@example.test", vec![]).await.is_err());
    remove(&owner).await;
}

#[tokio::test]
async fn provider_correction_updates_existing_demo_row_without_double_counting() {
    let owner = format!("demo:{}", uuid::Uuid::new_v4());
    create(owner.clone()).await.unwrap();
    import_bank_data(
        &owner,
        vec![bank_account(vec![bank_transaction(
            "same-id",
            BankStatus::Booked,
            "30.00",
        )])],
    )
    .await
    .unwrap();
    let result = import_bank_data(
        &owner,
        vec![bank_account(vec![bank_transaction(
            "same-id",
            BankStatus::Booked,
            "31.00",
        )])],
    )
    .await
    .unwrap();
    assert_eq!(result.transactions_imported, 0);
    let tenant = STORE.lock().await.get(&owner).unwrap().clone();
    assert_eq!(tenant.transactions.len(), 1);
    assert_eq!(tenant.account_dtos()[0].balance, Decimal::from(-31));
    let result = import_bank_data(
        &owner,
        vec![bank_account(vec![BankTransaction {
            transaction_id: Some("amount-unavailable".into()),
            ..Default::default()
        }])],
    )
    .await
    .unwrap();
    assert_eq!(result.transactions_imported, 1);
    let tenant = STORE.lock().await.get(&owner).unwrap().clone();
    assert_eq!(tenant.transactions.len(), 2);
    assert_eq!(tenant.account_dtos()[0].balance, Decimal::from(-31));
    remove(&owner).await;
}
