use super::*;
use crate::domain;
use axum::{extract::rejection::JsonRejection, http::StatusCode};
use std::collections::{BTreeMap, HashSet};

pub(crate) fn invalid_input(message: &str) -> AppError {
    AppError(StatusCode::UNPROCESSABLE_ENTITY, message.into())
}

fn json_error(error: JsonRejection) -> AppError {
    let status = match &error {
        JsonRejection::JsonDataError(_) | JsonRejection::JsonSyntaxError(_) => {
            StatusCode::UNPROCESSABLE_ENTITY
        }
        _ => error.status(),
    };
    AppError(status, error.body_text())
}

fn plan_name(name: &str) -> Result<String> {
    // Pydantic checks the original length before stripping surrounding whitespace.
    if name.chars().count() > 100 || name.trim().is_empty() {
        return Err(invalid_input("Name must contain 1 to 100 characters"));
    }
    Ok(name.trim().into())
}

fn plan_amount(amount: Decimal) -> Result<()> {
    domain::validate_money(amount.normalize()).map_err(|e| invalid_input(&e))?;
    if amount <= Decimal::ZERO {
        return Err(invalid_input("Amount must be positive"));
    }
    Ok(())
}

pub(crate) fn validate_new(input: &NewPlanItem) -> Result<String> {
    let name = plan_name(&input.name)?;
    let month_bytes = input.month.as_bytes();
    if month_bytes.len() != 7
        || month_bytes[4] != b'-'
        || !month_bytes[..4].iter().all(u8::is_ascii_digit)
        || !month_bytes[5..].iter().all(u8::is_ascii_digit)
    {
        return Err(invalid_input("Month must use YYYY-MM format"));
    }
    plan_amount(input.amount)?;
    domain::validate_currency(&input.currency).map_err(|e| invalid_input(&e))?;
    domain::validate_transaction_ids(&input.transaction_ids).map_err(|e| invalid_input(&e))?;
    month_bounds(&input.month)?;
    Ok(name)
}

pub(crate) fn validate_patch(input: &PlanItemSettings) -> Result<Option<String>> {
    let name = input.name.as_deref().map(plan_name).transpose()?;
    if let Some(amount) = input.amount {
        plan_amount(amount)?;
    }
    if let Some(currency) = &input.currency {
        domain::validate_currency(currency).map_err(|e| invalid_input(&e))?;
    }
    if let Some(ids) = &input.transaction_ids {
        domain::validate_transaction_ids(ids).map_err(|e| invalid_input(&e))?;
    }
    Ok(name)
}
#[derive(FromRow)]
struct Item {
    id: i32,
    name: String,
    month: String,
    direction: String,
    amount: Decimal,
    currency: String,
    payment_status: String,
}
#[derive(FromRow)]
struct Link {
    item_id: i32,
    transaction_id: i32,
}
fn direction_str(d: Direction) -> &'static str {
    match d {
        Direction::Debit => "DBIT",
        Direction::Credit => "CRDT",
    }
}
fn item_dto(item: Item, mut transaction_ids: Vec<i32>, actual: Decimal) -> Result<PlanItemDto> {
    transaction_ids.sort_unstable();
    let status = categories::status(&item.payment_status)?;
    Ok(PlanItemDto {
        id: item.id,
        name: item.name,
        month: item.month,
        direction: transactions::direction(Some(&item.direction))?
            .ok_or_else(|| bad("Direction required"))?,
        amount: item.amount,
        currency: item.currency,
        payment_status: status,
        transaction_ids,
        actual,
        remaining: domain::remaining(item.amount, actual, status, ForecastMode::Payment),
    })
}
async fn item(tx: &mut Db, owner: &str, id: i32) -> Result<Item> {
    sqlx::query_as("SELECT id,name,month,direction,amount,currency,payment_status FROM plan_items WHERE owner_id=$1 AND id=$2 FOR UPDATE").bind(owner).bind(id).fetch_optional(&mut **tx).await?.ok_or_else(missing)
}
pub(super) async fn list(
    State(s): State<AppState>,
    Extension(Owner(owner)): Extension<Owner>,
    Query(q): Query<MonthQuery>,
) -> Result<Json<PlanDto>> {
    let month = q.month.unwrap_or_else(current_month);
    let mut tx = db::begin(&s.pool, &owner).await?;
    categories::ensure_month(
        &mut tx,
        &owner,
        &month,
        q.language.as_deref().unwrap_or("ru"),
    )
    .await?;
    tx.commit().await?;
    let mut tx = db::begin_snapshot(&s.pool, &owner).await?;
    let categories = categories::rows(&mut tx, &owner, Some(&month)).await?;
    let transaction_rows = transactions::rows(
        &mut tx,
        &owner,
        &transactions::TransactionQuery {
            month: Some(month.clone()),
            ..Default::default()
        },
        false,
        true,
    )
    .await?;
    let accounts = account_rows(&mut tx, &owner).await?;
    let account_currency: BTreeMap<i32, Option<String>> = accounts
        .iter()
        .map(|a| (a.id, a.currency.clone()))
        .collect();
    let eligible: BTreeMap<i32, &transactions::TransactionRow> = transaction_rows
        .iter()
        .filter(|t| {
            !t.excluded_from_statistics
                && t.amount.unwrap_or_default() > Decimal::ZERO
                && matches!(t.direction.as_deref(), Some("DBIT" | "CRDT"))
        })
        .map(|t| (t.id, t))
        .collect();
    let items:Vec<Item>=sqlx::query_as("SELECT id,name,month,direction,amount,currency,payment_status FROM plan_items WHERE owner_id=$1 AND month=$2 ORDER BY id").bind(&owner).bind(&month).fetch_all(&mut *tx).await?;
    let links:Vec<Link>=sqlx::query_as("SELECT l.item_id,l.transaction_id FROM plan_item_transactions l JOIN plan_items p ON p.id=l.item_id WHERE p.owner_id=$1 AND p.month=$2 ORDER BY l.transaction_id").bind(&owner).bind(&month).fetch_all(&mut *tx).await?;
    let mut reserved = HashSet::new();
    let mut item_actuals: BTreeMap<i32, Decimal> = BTreeMap::new();
    for link in &links {
        if let (Some(t), Some(i)) = (
            eligible.get(&link.transaction_id),
            items.iter().find(|i| i.id == link.item_id),
        ) {
            let currency = t
                .currency
                .as_ref()
                .or_else(|| account_currency.get(&t.account_id).and_then(|c| c.as_ref()));
            if t.direction.as_deref() == Some(&i.direction) && currency == Some(&i.currency) {
                *item_actuals.entry(i.id).or_default() += t.amount.unwrap_or_default();
                reserved.insert(t.id);
            }
        }
    }
    let ids: Vec<i32> = eligible.keys().copied().collect();
    let splits = transactions::splits(&mut tx, &ids).await?;
    let mut actuals: BTreeMap<(Option<i32>, String, Option<String>), Decimal> = BTreeMap::new();
    let mut current_candidates: BTreeMap<
        (i32, String, Option<String>),
        Vec<domain::CurrentExpenseCandidate>,
    > = BTreeMap::new();
    for t in eligible.values().filter(|t| !reserved.contains(&t.id)) {
        let currency = t
            .currency
            .clone()
            .or_else(|| account_currency.get(&t.account_id).cloned().flatten());
        let direction = t.direction.clone().unwrap_or_default();
        let allocations: Vec<_> = splits
            .iter()
            .filter(|s| s.transaction_id == t.id)
            .map(|s| (Some(s.category_id), s.amount))
            .collect();
        let allocations = if allocations.is_empty() {
            vec![(t.category_id, t.amount.unwrap_or_default())]
        } else {
            allocations
        };
        let counterparty = domain::bank_counterparty(&t.raw_data.0);
        let match_key =
            domain::expense_match_key(counterparty.as_deref(), t.description.as_deref());
        for (cid, amount) in allocations {
            *actuals
                .entry((cid, direction.clone(), currency.clone()))
                .or_default() += amount;
            if let Some(cid) = cid {
                current_candidates
                    .entry((cid, direction.clone(), currency.clone()))
                    .or_default()
                    .push(domain::CurrentExpenseCandidate {
                        match_key: match_key.clone(),
                        amount,
                    });
            }
        }
    }
    let mut prev_candidates: BTreeMap<
        (String, String, Option<String>),
        Vec<domain::PreviousExpenseCandidate>,
    > = BTreeMap::new();
    if categories.iter().any(|c| c.use_previous_month_items) {
        let (year, m) = month.split_once('-').ok_or_else(|| bad("Invalid month"))?;
        let (y, m): (i32, u32) = (
            year.parse().map_err(|_| bad("Invalid month"))?,
            m.parse().map_err(|_| bad("Invalid month"))?,
        );
        let prev_month = if m == 1 {
            format!("{:04}-12", y - 1)
        } else {
            format!("{:04}-{:02}", y, m - 1)
        };
        let prev_categories = categories::rows(&mut tx, &owner, Some(&prev_month)).await?;
        let prev_groups: BTreeMap<i32, String> = prev_categories
            .into_iter()
            .map(|c| (c.id, c.rule_group))
            .collect();
        let prev_txs = transactions::rows(
            &mut tx,
            &owner,
            &transactions::TransactionQuery {
                month: Some(prev_month),
                ..Default::default()
            },
            false,
            true,
        )
        .await?;
        let prev_eligible: Vec<_> = prev_txs
            .into_iter()
            .filter(|t| {
                !t.excluded_from_statistics
                    && t.amount.unwrap_or_default() > Decimal::ZERO
                    && matches!(t.direction.as_deref(), Some("DBIT" | "CRDT"))
            })
            .collect();
        let prev_ids: Vec<i32> = prev_eligible.iter().map(|t| t.id).collect();
        let prev_splits = transactions::splits(&mut tx, &prev_ids).await?;
        for t in prev_eligible {
            let currency = t
                .currency
                .clone()
                .or_else(|| account_currency.get(&t.account_id).cloned().flatten());
            let direction = t.direction.clone().unwrap_or_default();
            let allocations: Vec<_> = prev_splits
                .iter()
                .filter(|s| s.transaction_id == t.id)
                .map(|s| (Some(s.category_id), s.amount))
                .collect();
            let allocations = if allocations.is_empty() {
                vec![(t.category_id, t.amount.unwrap_or_default())]
            } else {
                allocations
            };
            let counterparty = domain::bank_counterparty(&t.raw_data.0);
            let title = counterparty
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    t.description
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                })
                .unwrap_or("—")
                .to_owned();
            let match_key =
                domain::expense_match_key(counterparty.as_deref(), t.description.as_deref());
            let date = t
                .booking_date
                .or(t.value_date)
                .map(|d| d.date_naive().to_string());
            for (cid, amount) in allocations {
                if let Some(group) = cid.and_then(|id| prev_groups.get(&id)) {
                    prev_candidates
                        .entry((group.clone(), direction.clone(), currency.clone()))
                        .or_default()
                        .push(domain::PreviousExpenseCandidate {
                            id: t.id,
                            title: title.clone(),
                            match_key: match_key.clone(),
                            amount,
                            currency: currency.clone().unwrap_or_default(),
                            date: date.clone(),
                        });
                }
            }
        }
    }
    let mut totals: BTreeMap<Option<String>, PlanTotalsDto> = BTreeMap::new();
    fn total(
        totals: &mut BTreeMap<Option<String>, PlanTotalsDto>,
        currency: Option<String>,
    ) -> &mut PlanTotalsDto {
        totals.entry(currency.clone()).or_insert(PlanTotalsDto {
            currency,
            balance: Decimal::ZERO,
            expected_income: Decimal::ZERO,
            expected_expense: Decimal::ZERO,
            closing_balance: None,
        })
    }
    for a in accounts.into_iter().filter(|a| a.monitored) {
        total(&mut totals, a.currency).balance += a.balance;
    }
    let mut category_rows = Vec::new();
    for c in categories {
        let p = categories::period(&c.budget_period)?;
        let mode = categories::mode(&c.forecast_mode)?;
        let status = categories::status(&c.payment_status)?;
        let monthly =
            domain::effective_monthly_budget(c.budget, p, &c.month).map_err(|e| bad(&e))?;
        let available = domain::effective_available_budget(c.budget, p, &c.month, today())
            .map_err(|e| bad(&e))?;
        let direction = if monthly < Decimal::ZERO {
            "CRDT"
        } else {
            "DBIT"
        };
        let actual = actuals
            .get(&(Some(c.id), direction.into(), Some(c.currency.clone())))
            .copied()
            .unwrap_or_default();
        let forecast = domain::recurring_forecast_target(monthly, available, actual, p);
        let previous_month_items = if c.use_previous_month_items {
            let prev = prev_candidates
                .remove(&(
                    c.rule_group.clone(),
                    direction.into(),
                    Some(c.currency.clone()),
                ))
                .unwrap_or_default();
            let cur = current_candidates
                .get(&(c.id, direction.into(), Some(c.currency.clone())))
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            domain::match_previous_month_items(prev, cur, &c.excluded_previous_item_ids)
        } else {
            Vec::new()
        };
        let pending = if !c.enabled {
            Decimal::ZERO
        } else if c.use_previous_month_items {
            if status == PaymentStatus::Closed {
                Decimal::ZERO
            } else {
                previous_month_items
                    .iter()
                    .filter(|item| item.included && !item.matched)
                    .map(|item| item.amount)
                    .sum()
            }
        } else {
            domain::remaining(forecast, actual, status, mode)
        };
        let t = total(&mut totals, Some(c.currency.clone()));
        if direction == "CRDT" {
            t.expected_income += pending;
        } else {
            t.expected_expense += pending;
        }
        category_rows.push(PlanCategoryDto {
            id: c.id,
            name: c.name,
            icon: c.icon,
            budget: c.budget,
            budget_period: p,
            monthly_budget: monthly,
            available_budget: available,
            forecast_budget: forecast,
            currency: c.currency,
            forecast_mode: mode,
            payment_status: status,
            use_previous_month_items: c.use_previous_month_items,
            excluded_previous_item_ids: c.excluded_previous_item_ids,
            enabled: c.enabled,
            actual,
            remaining: pending,
            previous_month_items,
        });
    }
    let mut item_rows = Vec::new();
    for i in items {
        let ids = links
            .iter()
            .filter(|l| l.item_id == i.id)
            .map(|l| l.transaction_id)
            .collect();
        let actual = item_actuals.get(&i.id).copied().unwrap_or_default();
        let dto = item_dto(i, ids, actual)?;
        let t = total(&mut totals, Some(dto.currency.clone()));
        if dto.direction == Direction::Credit {
            t.expected_income += dto.remaining;
        } else {
            t.expected_expense += dto.remaining;
        }
        item_rows.push(dto);
    }
    let is_current_month = month == current_month();
    let totals = totals
        .into_values()
        .map(|mut t| {
            if is_current_month {
                t.closing_balance = Some(t.balance + t.expected_income - t.expected_expense);
            }
            t
        })
        .collect();
    Ok(Json(PlanDto {
        month,
        is_current_month,
        totals,
        categories: category_rows,
        items: item_rows,
    }))
}
async fn save_links(tx: &mut Db, owner: &str, item: &Item, ids: &[i32]) -> Result<Decimal> {
    domain::validate_transaction_ids(ids).map_err(|e| invalid_input(&e))?;
    let (start, end) = month_bounds(&item.month)?;
    let mut actual = Decimal::ZERO;
    for id in ids {
        let t = transactions::lock(tx, owner, *id).await.map_err(|error| {
            if error.0 == StatusCode::NOT_FOUND {
                bad("Transactions must match the month, direction and currency, and belong to tracked, non-excluded positive transactions")
            } else {
                error
            }
        })?;
        let eligible:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM accounts WHERE id=$1 AND monitored AND coalesce($2::text,currency)=$3)").bind(t.account_id).bind(&t.currency).bind(&item.currency).fetch_one(&mut **tx).await?;
        let date = t.booking_date.or(t.value_date);
        if !eligible
            || t.excluded_from_statistics
            || t.amount.unwrap_or_default() <= Decimal::ZERO
            || t.direction.as_deref() != Some(&item.direction)
            || !date.is_some_and(|d| d >= start && d < end)
        {
            return Err(bad(
                "Transactions must match month, direction and currency and be tracked, non-excluded positive transactions",
            ));
        }
        let conflict_exists:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM plan_item_transactions WHERE transaction_id=$1 AND item_id<>$2)").bind(id).bind(item.id).fetch_one(&mut **tx).await?;
        if conflict_exists {
            return Err(conflict(
                "Transaction is already linked to another plan item",
            ));
        }
        actual += t.amount.unwrap_or_default();
    }
    sqlx::query("DELETE FROM plan_item_transactions WHERE item_id=$1")
        .bind(item.id)
        .execute(&mut **tx)
        .await?;
    for id in ids {
        sqlx::query("INSERT INTO plan_item_transactions(transaction_id,item_id) VALUES($1,$2)")
            .bind(id)
            .bind(item.id)
            .execute(&mut **tx)
            .await?;
    }
    Ok(actual)
}
pub(super) async fn create(
    State(s): State<AppState>,
    Extension(Owner(owner)): Extension<Owner>,
    input: std::result::Result<Json<NewPlanItem>, JsonRejection>,
) -> Result<Json<PlanItemDto>> {
    let Json(input) = input.map_err(json_error)?;
    let name = validate_new(&input)?;
    let mut tx = db::begin(&s.pool, &owner).await?;
    let id:i32=sqlx::query_scalar("INSERT INTO plan_items(owner_id,name,month,direction,amount,currency,payment_status) VALUES($1,$2,$3,$4,$5,$6,$7) RETURNING id").bind(&owner).bind(name).bind(&input.month).bind(direction_str(input.direction)).bind(input.amount).bind(&input.currency).bind(categories::status_str(input.payment_status)).fetch_one(&mut *tx).await?;
    let item = item(&mut tx, &owner, id).await?;
    let actual = save_links(&mut tx, &owner, &item, &input.transaction_ids).await?;
    let dto = item_dto(item, input.transaction_ids, actual)?;
    tx.commit().await?;
    Ok(Json(dto))
}
pub(super) async fn update(
    State(s): State<AppState>,
    Extension(Owner(owner)): Extension<Owner>,
    Path(id): Path<i32>,
    input: std::result::Result<Json<PlanItemSettings>, JsonRejection>,
) -> Result<Json<PlanItemDto>> {
    let Json(input) = input.map_err(json_error)?;
    // Validate the request before looking up the item, as the Python schema does.
    let name = validate_patch(&input)?;
    let mut tx = db::begin(&s.pool, &owner).await?;
    let mut item = item(&mut tx, &owner, id).await?;
    if let Some(name) = name {
        item.name = name;
    }
    if let Some(d) = input.direction {
        item.direction = direction_str(d).into();
    }
    if let Some(amount) = input.amount {
        item.amount = amount;
    }
    if let Some(c) = input.currency {
        item.currency = c;
    }
    if let Some(p) = input.payment_status {
        item.payment_status = categories::status_str(p).into();
    }
    let ids=match input.transaction_ids{Some(ids)=>ids,None=>sqlx::query_scalar("SELECT transaction_id FROM plan_item_transactions WHERE item_id=$1 ORDER BY transaction_id").bind(id).fetch_all(&mut *tx).await?};
    let actual = save_links(&mut tx, &owner, &item, &ids).await?;
    sqlx::query("UPDATE plan_items SET name=$1,direction=$2,amount=$3,currency=$4,payment_status=$5 WHERE id=$6 AND owner_id=$7").bind(&item.name).bind(&item.direction).bind(item.amount).bind(&item.currency).bind(&item.payment_status).bind(id).bind(&owner).execute(&mut *tx).await?;
    let dto = item_dto(item, ids, actual)?;
    tx.commit().await?;
    Ok(Json(dto))
}
pub(super) async fn delete(
    State(s): State<AppState>,
    Extension(Owner(owner)): Extension<Owner>,
    Path(id): Path<i32>,
) -> Result<Json<Deleted>> {
    let mut tx = db::begin(&s.pool, &owner).await?;
    item(&mut tx, &owner, id).await?;
    sqlx::query("DELETE FROM plan_items WHERE id=$1 AND owner_id=$2")
        .bind(id)
        .bind(owner)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(Deleted { id, deleted: true }))
}

#[cfg(test)]
mod validation_tests {
    use super::*;

    #[test]
    fn names_validate_before_trimming() {
        assert_eq!(plan_name("  Repair  ").unwrap(), "Repair");
        for name in [" ".to_owned(), format!(" {} ", "x".repeat(99))] {
            assert_eq!(
                plan_name(&name).unwrap_err().0,
                StatusCode::UNPROCESSABLE_ENTITY
            );
        }
    }

    #[test]
    fn money_allows_insignificant_zeroes_but_rejects_fractional_cents() {
        assert!(plan_amount("1.2300".parse().unwrap()).is_ok());
        for amount in ["0", "-1", "0.001", "10000000000000000"] {
            assert_eq!(
                plan_amount(amount.parse().unwrap()).unwrap_err().0,
                StatusCode::UNPROCESSABLE_ENTITY
            );
        }
    }

    #[tokio::test]
    async fn malformed_and_invalid_json_use_typed_api_errors() {
        use axum::{body::Body, extract::FromRequest, http::Request};

        for body in ["{", r#"{"amount":null}"#, r#"{"month":"2098-07"}"#] {
            let request = Request::builder()
                .header("content-type", "application/json")
                .body(Body::from(body))
                .unwrap();
            let error = Json::<PlanItemSettings>::from_request(request, &())
                .await
                .unwrap_err();
            assert_eq!(json_error(error).0, StatusCode::UNPROCESSABLE_ENTITY);
        }
    }
}
