use super::*;
use sqlx::QueryBuilder;
use std::collections::{BTreeMap, HashSet};

#[derive(Deserialize, Default)]
pub(crate) struct TransactionQuery {
    pub limit: Option<i64>,
    pub month: Option<String>,
    pub days: Option<i64>,
    pub before_id: Option<i32>,
    #[serde(default)]
    pub page_by_id: bool,
}
#[derive(FromRow)]
pub(crate) struct TransactionRow {
    pub id: i32,
    pub account_id: i32,
    pub category_id: Option<i32>,
    pub booking_date: Option<DateTime<Utc>>,
    pub value_date: Option<DateTime<Utc>>,
    pub amount: Option<Decimal>,
    pub currency: Option<String>,
    pub direction: Option<String>,
    pub description: Option<String>,
    pub category: Option<String>,
    pub excluded_from_statistics: bool,
    pub raw_data: sqlx::types::Json<BankTransaction>,
    #[sqlx(default)]
    pub raw_has_booking_date: bool,
}
#[derive(FromRow)]
pub(crate) struct SplitRow {
    pub transaction_id: i32,
    pub category_id: i32,
    pub amount: Decimal,
}
pub(crate) async fn rows(
    tx: &mut Db,
    owner: &str,
    q: &TransactionQuery,
    expenses: bool,
    unlimited: bool,
) -> Result<Vec<TransactionRow>> {
    let limit = q.limit.unwrap_or(if expenses { 1000 } else { 100 });
    if !unlimited && !(1..=if expenses { 5000 } else { 1000 }).contains(&limit) {
        return Err(bad("Invalid limit"));
    }
    if q.days.is_some_and(|days| !(1..=30).contains(&days)) {
        return Err(bad("Invalid days"));
    }
    let mut sql = QueryBuilder::<Postgres>::new(
        "SELECT t.id,t.account_id,t.category_id,t.booking_date,t.value_date,t.amount,t.currency,t.direction,t.description,t.category,t.excluded_from_statistics,t.raw_data,t.raw_data::jsonb ? 'booking_date' AS raw_has_booking_date FROM transactions t JOIN accounts a ON a.id=t.account_id JOIN bank_sessions b ON b.id=a.session_id WHERE a.monitored AND b.owner_id=",
    );
    sql.push_bind(owner);
    if expenses {
        sql.push(" AND t.direction='DBIT'");
    }
    if let Some(month) = &q.month {
        let (start, end) = month_bounds(month)?;
        sql.push(" AND coalesce(t.booking_date,t.value_date)>=")
            .push_bind(start)
            .push(" AND coalesce(t.booking_date,t.value_date)<")
            .push_bind(end);
    }
    if let Some(days) = q.days {
        sql.push(" AND coalesce(t.booking_date,t.value_date)>=")
            .push_bind(
                Utc::now()
                    .date_naive()
                    .and_hms_opt(0, 0, 0)
                    .ok_or_else(|| bad("Invalid date"))?
                    .and_utc()
                    - chrono::Duration::days(days - 1),
            );
    }
    if let Some(id) = q.before_id {
        sql.push(" AND t.id<").push_bind(id);
    }
    sql.push(if q.page_by_id {
        " ORDER BY t.id DESC"
    } else {
        " ORDER BY coalesce(t.booking_date,t.value_date) DESC,t.id DESC"
    });
    if !unlimited {
        sql.push(" LIMIT ").push_bind(limit);
    }
    Ok(sql.build_query_as().fetch_all(&mut **tx).await?)
}
pub(crate) async fn splits(tx: &mut Db, ids: &[i32]) -> Result<Vec<SplitRow>> {
    Ok(sqlx::query_as(
        "SELECT transaction_id,category_id,amount FROM expense_splits WHERE transaction_id=ANY($1)",
    )
    .bind(ids)
    .fetch_all(&mut **tx)
    .await?)
}
fn parse_date(value: Option<&str>) -> Option<DateTime<Utc>> {
    value.and_then(|v| {
        DateTime::parse_from_rfc3339(v)
            .map(|d| d.with_timezone(&Utc))
            .ok()
            .or_else(|| {
                NaiveDate::parse_from_str(v, "%Y-%m-%d")
                    .ok()
                    .and_then(|d| d.and_hms_opt(0, 0, 0))
                    .map(|d| d.and_utc())
            })
    })
}
pub(crate) fn counterparty(t: &TransactionRow) -> Option<String> {
    let party = match t.direction.as_deref() {
        Some("CRDT") => t.raw_data.debtor.as_ref(),
        Some("DBIT") => t.raw_data.creditor.as_ref(),
        _ => None,
    };
    party
        .and_then(|p| p.name.as_deref())
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}
pub(crate) fn direction(value: Option<&str>) -> Result<Option<Direction>> {
    match value {
        Some("CRDT") => Ok(Some(Direction::Credit)),
        Some("DBIT") => Ok(Some(Direction::Debit)),
        None => Ok(None),
        _ => Err(bad("Stored transaction has invalid direction")),
    }
}
pub(crate) async fn dtos(
    tx: &mut Db,
    owner: &str,
    rows: Vec<TransactionRow>,
) -> Result<Vec<TransactionDto>> {
    let ids: Vec<i32> = rows.iter().map(|t| t.id).collect();
    let split_rows = splits(tx, &ids).await?;
    let categories = categories::rows(tx, owner, None).await?;
    let refs: BTreeMap<i32, CategoryRef> = categories
        .into_iter()
        .map(|c| {
            (
                c.id,
                CategoryRef {
                    id: c.id,
                    name: c.name,
                    icon: c.icon,
                },
            )
        })
        .collect();
    rows.into_iter()
        .map(|t| {
            let booking_date = if t.raw_has_booking_date {
                parse_date(t.raw_data.booking_date.as_deref())
            } else {
                t.booking_date
            };
            let transaction_date = parse_date(t.raw_data.transaction_date.as_deref());
            let value_date = t
                .value_date
                .or(parse_date(t.raw_data.value_date.as_deref()));
            let (date, date_kind) = if booking_date.is_some() {
                (booking_date, Some(DateKind::Booking))
            } else if transaction_date.is_some() {
                (transaction_date, Some(DateKind::Transaction))
            } else if value_date.is_some() {
                (value_date, Some(DateKind::Value))
            } else {
                (None, None)
            };
            let counterparty_name = counterparty(&t);
            Ok(TransactionDto {
                id: t.id,
                account_id: t.account_id,
                category_id: t.category_id,
                category_details: t.category_id.and_then(|id| refs.get(&id).cloned()),
                splits: split_rows
                    .iter()
                    .filter(|s| s.transaction_id == t.id)
                    .map(|s| SplitDto {
                        category_id: s.category_id,
                        amount: s.amount,
                        category: refs.get(&s.category_id).cloned(),
                    })
                    .collect(),
                date,
                date_kind,
                booking_date,
                transaction_date,
                value_date,
                planning_month: t
                    .booking_date
                    .or(t.value_date)
                    .map(|d| d.format("%Y-%m").to_string()),
                amount: t.amount,
                amount_exact: t.amount.map(money),
                currency: t.currency,
                direction: direction(t.direction.as_deref())?,
                counterparty_name,
                description: t.description,
                category: t.category,
                excluded_from_statistics: t.excluded_from_statistics,
            })
        })
        .collect()
}
pub(super) async fn list(
    State(s): State<AppState>,
    Extension(Owner(owner)): Extension<Owner>,
    Query(q): Query<TransactionQuery>,
) -> Result<Json<Vec<TransactionDto>>> {
    let mut tx = db::begin(&s.pool, &owner).await?;
    let rows = rows(&mut tx, &owner, &q, false, false).await?;
    Ok(Json(dtos(&mut tx, &owner, rows).await?))
}
pub(super) async fn expenses(
    State(s): State<AppState>,
    Extension(Owner(owner)): Extension<Owner>,
    Query(q): Query<TransactionQuery>,
) -> Result<Json<Vec<ExpenseDto>>> {
    let mut tx = db::begin(&s.pool, &owner).await?;
    let rows = rows(&mut tx, &owner, &q, true, false).await?;
    Ok(Json(
        dtos(&mut tx, &owner, rows)
            .await?
            .into_iter()
            .map(|t| ExpenseDto {
                id: t.id,
                account_id: t.account_id,
                excluded_from_statistics: t.excluded_from_statistics,
                date: t.date,
                date_kind: t.date_kind,
                booking_date: t.booking_date,
                transaction_date: t.transaction_date,
                value_date: t.value_date,
                amount: t.amount,
                currency: t.currency,
                counterparty_name: t.counterparty_name,
                description: t.description,
                category_id: t.category_id,
                splits: t
                    .splits
                    .into_iter()
                    .map(|s| SplitLine {
                        category_id: s.category_id,
                        amount: s.amount,
                    })
                    .collect(),
                category: t.category_details,
            })
            .collect(),
    ))
}
pub(crate) async fn lock(tx: &mut Db, owner: &str, id: i32) -> Result<TransactionRow> {
    sqlx::query_as("SELECT t.id,t.account_id,t.category_id,t.booking_date,t.value_date,t.amount,t.currency,t.direction,t.description,t.category,t.excluded_from_statistics,t.raw_data FROM transactions t JOIN accounts a ON a.id=t.account_id JOIN bank_sessions b ON b.id=a.session_id WHERE b.owner_id=$1 AND t.id=$2 FOR UPDATE OF t").bind(owner).bind(id).fetch_optional(&mut **tx).await?.ok_or_else(missing)
}
pub(super) async fn statistics(
    State(s): State<AppState>,
    Extension(Owner(owner)): Extension<Owner>,
    Path(id): Path<i32>,
    Json(input): Json<TransactionStatisticsSettings>,
) -> Result<Json<StatisticsDto>> {
    let mut tx = db::begin(&s.pool, &owner).await?;
    lock(&mut tx, &owner, id).await?;
    sqlx::query("UPDATE transactions SET excluded_from_statistics=$1 WHERE id=$2")
        .bind(input.excluded_from_statistics)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(StatisticsDto {
        id,
        excluded_from_statistics: input.excluded_from_statistics,
    }))
}
pub(super) async fn assign(
    State(s): State<AppState>,
    Extension(Owner(owner)): Extension<Owner>,
    Path(id): Path<i32>,
    Json(input): Json<CategoryAssignment>,
) -> Result<Json<AssignmentDto>> {
    let mut tx = db::begin(&s.pool, &owner).await?;
    categories::lock_owner(&mut tx, &owner).await?;
    let transaction = lock(&mut tx, &owner, id).await?;
    let category = if let Some(cid) = input.category_id {
        let c = categories::get(&mut tx, &owner, cid).await?;
        if transaction
            .booking_date
            .is_some_and(|d| d.format("%Y-%m").to_string() != c.month)
        {
            return Err(bad("Category belongs to another month"));
        }
        Some(c)
    } else {
        None
    };
    sqlx::query("DELETE FROM expense_splits WHERE transaction_id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE transactions SET category_id=$1 WHERE id=$2")
        .bind(input.category_id)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let mut auto_assigned = 0;
    if let Some(name) = counterparty(&transaction) {
        let key = format!("counterparty:{}", categories::normalize(&name));
        if let Some(c) = category {
            if transaction.direction.as_deref() == Some("DBIT") {
                categories::save_rule(&mut tx, &owner, &c, &key).await?;
                auto_assigned = categories::apply_rules(&mut tx, &owner, None).await?;
            }
        } else {
            sqlx::query("DELETE FROM category_rules WHERE owner_id=$1 AND merchant_key=$2")
                .bind(&owner)
                .bind(key)
                .execute(&mut *tx)
                .await?;
        }
    }
    tx.commit().await?;
    Ok(Json(AssignmentDto {
        id,
        category_id: input.category_id,
        auto_assigned,
    }))
}
pub(super) async fn split(
    State(s): State<AppState>,
    Extension(Owner(owner)): Extension<Owner>,
    Path(id): Path<i32>,
    Json(input): Json<ExpenseSplitAssignment>,
) -> Result<Json<SplitAssignmentDto>> {
    let mut tx = db::begin(&s.pool, &owner).await?;
    categories::lock_owner(&mut tx, &owner).await?;
    let transaction = lock(&mut tx, &owner, id).await?;
    let date = transaction
        .booking_date
        .ok_or_else(|| bad("Expense cannot be split"))?;
    let amount = transaction
        .amount
        .ok_or_else(|| bad("Expense cannot be split"))?;
    if input.splits.len() < 2 {
        return Err(bad("At least two splits required"));
    }
    let mut seen = HashSet::new();
    let mut total = Decimal::ZERO;
    for line in &input.splits {
        validate_money(line.amount)?;
        if line.amount <= Decimal::ZERO || !seen.insert(line.category_id) {
            return Err(bad("Split amounts must be positive and categories unique"));
        }
        let category = categories::get(&mut tx, &owner, line.category_id).await?;
        if category.month != date.format("%Y-%m").to_string() {
            return Err(bad("Categories must belong to expense month"));
        }
        total += line.amount;
    }
    if total != amount {
        return Err(bad("Split total must equal transaction amount"));
    }
    sqlx::query("DELETE FROM expense_splits WHERE transaction_id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    for line in &input.splits {
        sqlx::query(
            "INSERT INTO expense_splits(transaction_id,category_id,amount) VALUES($1,$2,$3)",
        )
        .bind(id)
        .bind(line.category_id)
        .bind(line.amount)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("UPDATE transactions SET category_id=NULL WHERE id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(SplitAssignmentDto {
        id,
        splits: input.splits,
    }))
}
