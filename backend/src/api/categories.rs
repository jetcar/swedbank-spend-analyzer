use super::*;
use crate::domain;
use std::collections::{BTreeMap, HashSet};
#[derive(FromRow, Clone)]
pub(crate) struct CategoryRow {
    pub id: i32,
    pub name: String,
    pub icon: String,
    pub month: String,
    pub rule_group: String,
    pub budget: Decimal,
    pub budget_period: String,
    pub currency: String,
    pub forecast_mode: String,
    pub payment_status: String,
    pub enabled: bool,
    pub name_customized: bool,
    pub use_previous_month_items: bool,
    pub excluded_previous_item_ids: Vec<i32>,
}
pub(crate) fn period(value: &str) -> Result<BudgetPeriod> {
    match value {
        "month" => Ok(BudgetPeriod::Month),
        "week" => Ok(BudgetPeriod::Week),
        "day" => Ok(BudgetPeriod::Day),
        _ => Err(bad("Invalid stored budget period")),
    }
}
pub(crate) fn mode(value: &str) -> Result<ForecastMode> {
    match value {
        "budget" => Ok(ForecastMode::Budget),
        "payment" => Ok(ForecastMode::Payment),
        _ => Err(bad("Invalid stored forecast mode")),
    }
}
pub(crate) fn status(value: &str) -> Result<PaymentStatus> {
    match value {
        "auto" => Ok(PaymentStatus::Auto),
        "open" => Ok(PaymentStatus::Open),
        "closed" => Ok(PaymentStatus::Closed),
        _ => Err(bad("Invalid stored payment status")),
    }
}
pub(crate) fn period_str(value: BudgetPeriod) -> &'static str {
    match value {
        BudgetPeriod::Month => "month",
        BudgetPeriod::Week => "week",
        BudgetPeriod::Day => "day",
    }
}
pub(crate) fn mode_str(value: ForecastMode) -> &'static str {
    match value {
        ForecastMode::Budget => "budget",
        ForecastMode::Payment => "payment",
    }
}
pub(crate) fn status_str(value: PaymentStatus) -> &'static str {
    match value {
        PaymentStatus::Auto => "auto",
        PaymentStatus::Open => "open",
        PaymentStatus::Closed => "closed",
    }
}
pub(crate) async fn rows(
    tx: &mut Db,
    owner: &str,
    month: Option<&str>,
) -> Result<Vec<CategoryRow>> {
    Ok(sqlx::query_as("SELECT id,name,icon,month,rule_group,budget,budget_period,currency,forecast_mode,payment_status,enabled,name_customized,use_previous_month_items,excluded_previous_item_ids FROM categories WHERE owner_id=$1 AND ($2::text IS NULL OR month=$2) ORDER BY name").bind(owner).bind(month).fetch_all(&mut **tx).await?)
}
pub(crate) async fn get(tx: &mut Db, owner: &str, id: i32) -> Result<CategoryRow> {
    sqlx::query_as("SELECT id,name,icon,month,rule_group,budget,budget_period,currency,forecast_mode,payment_status,enabled,name_customized,use_previous_month_items,excluded_previous_item_ids FROM categories WHERE owner_id=$1 AND id=$2 FOR UPDATE").bind(owner).bind(id).fetch_optional(&mut **tx).await?.ok_or_else(missing)
}
pub(crate) async fn ensure_month(
    tx: &mut Db,
    owner: &str,
    month: &str,
    language: &str,
) -> Result<()> {
    month_bounds(month)?;
    lock_owner(tx, owner).await?;
    if !rows(tx, owner, Some(month)).await?.is_empty() {
        localize_defaults(tx, owner, month, language).await?;
        return Ok(());
    }
    let previous: Option<String> =
        sqlx::query_scalar("SELECT max(month) FROM categories WHERE owner_id=$1 AND month<$2")
            .bind(owner)
            .bind(month)
            .fetch_one(&mut **tx)
            .await?;
    if let Some(previous) = previous {
        sqlx::query("INSERT INTO categories(owner_id,name,icon,month,rule_group,budget,budget_period,currency,forecast_mode,payment_status,enabled,name_customized,use_previous_month_items) SELECT owner_id,name,icon,$2,rule_group,budget,budget_period,currency,forecast_mode,'auto',enabled,name_customized,use_previous_month_items FROM categories WHERE owner_id=$1 AND month=$3 ON CONFLICT DO NOTHING").bind(owner).bind(month).bind(previous).execute(&mut **tx).await?;
    } else {
        let names = match language {
            "en" => ["Food", "Transport", "Home", "Subscriptions", "Other"],
            "et" => ["Toit", "Transport", "Kodu", "Tellimused", "Muu"],
            _ => ["Еда", "Транспорт", "Дом", "Подписки", "Прочее"],
        };
        for (name, icon) in names.into_iter().zip(["🍽️", "🚗", "🏠", "📱", "🧾"]) {
            sqlx::query("INSERT INTO categories(owner_id,name,icon,month,rule_group) VALUES($1,$2,$3,$4,$5) ON CONFLICT DO NOTHING").bind(owner).bind(name).bind(icon).bind(month).bind(format!("default:{icon}")).execute(&mut **tx).await?;
        }
    }
    localize_defaults(tx, owner, month, language).await?;
    Ok(())
}
pub(crate) async fn lock_owner(tx: &mut Db, owner: &str) -> Result<()> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1))")
        .bind(format!("category-rules:{owner}"))
        .execute(&mut **tx)
        .await?;
    Ok(())
}
async fn localize_defaults(tx: &mut Db, owner: &str, month: &str, language: &str) -> Result<()> {
    const ICONS: [&str; 5] = ["🍽️", "🚗", "🏠", "📱", "🧾"];
    const NAMES: [[&str; 5]; 3] = [
        ["Еда", "Транспорт", "Дом", "Подписки", "Прочее"],
        ["Food", "Transport", "Home", "Subscriptions", "Other"],
        ["Toit", "Transport", "Kodu", "Tellimused", "Muu"],
    ];
    let categories = rows(tx, owner, Some(month)).await?;
    if categories.len() != 5
        || categories.iter().any(|c| {
            c.name_customized
                || c.budget != Decimal::ZERO
                || !c.enabled
                || c.budget_period != "month"
                || c.currency != "EUR"
                || c.forecast_mode != "budget"
                || c.payment_status != "auto"
        })
    {
        return Ok(());
    }
    if !NAMES.iter().any(|names| {
        categories.iter().all(|c| {
            ICONS
                .iter()
                .position(|icon| *icon == c.icon)
                .is_some_and(|i| names[i] == c.name)
        })
    }) {
        return Ok(());
    }
    let names = &NAMES[match language {
        "en" => 1,
        "et" => 2,
        _ => 0,
    }];
    for c in categories {
        if let Some(index) = ICONS.iter().position(|icon| *icon == c.icon)
            && c.name != names[index]
        {
            sqlx::query("UPDATE categories SET name=$1 WHERE id=$2 AND owner_id=$3")
                .bind(names[index])
                .bind(c.id)
                .bind(owner)
                .execute(&mut **tx)
                .await?;
        }
    }
    Ok(())
}
pub(crate) fn normalize(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
#[derive(FromRow)]
struct Rule {
    merchant_key: String,
    category_name: String,
    category_icon: Option<String>,
    category_group: Option<String>,
}
pub(crate) async fn save_rule(tx: &mut Db, owner: &str, c: &CategoryRow, key: &str) -> Result<()> {
    sqlx::query("INSERT INTO category_rules(owner_id,merchant_key,category_name,category_icon,category_group) VALUES($1,$2,$3,$4,$5) ON CONFLICT(owner_id,merchant_key) DO UPDATE SET category_name=EXCLUDED.category_name,category_icon=EXCLUDED.category_icon,category_group=EXCLUDED.category_group").bind(owner).bind(key).bind(&c.name).bind(&c.icon).bind(&c.rule_group).execute(&mut **tx).await?;
    Ok(())
}
pub(crate) async fn apply_rules(tx: &mut Db, owner: &str, month: Option<&str>) -> Result<u32> {
    lock_owner(tx, owner).await?;
    let rules:Vec<Rule>=sqlx::query_as("SELECT merchant_key,category_name,category_icon,category_group FROM category_rules WHERE owner_id=$1 ORDER BY CASE WHEN merchant_key LIKE 'contains:%' THEN 0 ELSE 1 END,length(merchant_key) DESC,merchant_key").bind(owner).fetch_all(&mut **tx).await?;
    if rules.is_empty() {
        return Ok(0);
    }
    // Rules also apply to unmonitored accounts, matching import behavior.
    let candidates:Vec<transactions::TransactionRow>=sqlx::query_as("SELECT t.id,t.account_id,t.category_id,t.booking_date,t.value_date,t.amount,t.currency,t.direction,t.description,t.category,t.excluded_from_statistics,t.raw_data FROM transactions t JOIN accounts a ON a.id=t.account_id JOIN bank_sessions b ON b.id=a.session_id WHERE b.owner_id=$1 AND t.direction='DBIT' AND t.category_id IS NULL AND NOT EXISTS(SELECT 1 FROM expense_splits e WHERE e.transaction_id=t.id) AND ($2::text IS NULL OR to_char(coalesce(t.booking_date,t.value_date) AT TIME ZONE 'UTC','YYYY-MM')=$2)").bind(owner).bind(month).fetch_all(&mut **tx).await?;
    for t in &candidates {
        if let Some(date) = t.booking_date.or(t.value_date) {
            ensure_month(tx, owner, &date.format("%Y-%m").to_string(), "ru").await?;
        }
    }
    let categories = rows(tx, owner, None).await?;
    let mut assigned = 0;
    for t in candidates {
        let Some(date) = t.booking_date.or(t.value_date) else {
            continue;
        };
        let month = date.format("%Y-%m").to_string();
        let cp = transactions::counterparty(&t).unwrap_or_default();
        let text = normalize(&format!(
            "{} {}",
            cp,
            t.description.as_deref().unwrap_or("")
        ));
        let key = format!("counterparty:{}", normalize(&cp));
        let rule = rules.iter().find(|r| {
            if let Some(keyword) = r.merchant_key.strip_prefix("contains:") {
                text.contains(keyword)
            } else {
                !cp.is_empty() && r.merchant_key == key
            }
        });
        let Some(rule) = rule else { continue };
        let eligible: Vec<&CategoryRow> = categories
            .iter()
            .filter(|c| c.enabled && c.month == month)
            .collect();
        let target = eligible
            .iter()
            .find(|c| Some(&c.rule_group) == rule.category_group.as_ref())
            .or_else(|| eligible.iter().find(|c| c.name == rule.category_name))
            .copied()
            .or_else(|| {
                let matching: Vec<_> = eligible
                    .iter()
                    .filter(|c| Some(&c.icon) == rule.category_icon.as_ref())
                    .copied()
                    .collect();
                if matching.len() == 1 {
                    Some(matching[0])
                } else {
                    None
                }
            });
        if let Some(c) = target {
            sqlx::query(
                "UPDATE transactions SET category_id=$1 WHERE id=$2 AND category_id IS NULL",
            )
            .bind(c.id)
            .bind(t.id)
            .execute(&mut **tx)
            .await?;
            assigned += 1;
        }
    }
    Ok(assigned)
}
pub(crate) async fn dto(
    tx: &mut Db,
    owner: &str,
    c: CategoryRow,
    spent: Decimal,
    earned: Decimal,
) -> Result<CategoryDto> {
    let keywords:Vec<String>=sqlx::query_scalar("SELECT substring(merchant_key from 10) FROM category_rules WHERE owner_id=$1 AND category_group=$2 AND merchant_key LIKE 'contains:%' ORDER BY merchant_key").bind(owner).bind(&c.rule_group).fetch_all(&mut **tx).await?;
    let period = period(&c.budget_period)?;
    let monthly =
        domain::effective_monthly_budget(c.budget, period, &c.month).map_err(|e| bad(&e))?;
    let available = domain::effective_available_budget(c.budget, period, &c.month, today())
        .map_err(|e| bad(&e))?;
    Ok(CategoryDto {
        id: c.id,
        name: c.name,
        icon: c.icon,
        month: c.month,
        budget: c.budget,
        budget_period: period,
        monthly_budget: monthly,
        available_budget: available,
        enabled: c.enabled,
        spent,
        earned,
        currency: c.currency,
        forecast_mode: mode(&c.forecast_mode)?,
        payment_status: status(&c.payment_status)?,
        use_previous_month_items: c.use_previous_month_items,
        auto_keywords: keywords,
    })
}
async fn actuals(tx: &mut Db, owner: &str, c: &CategoryRow) -> Result<(Decimal, Decimal)> {
    let (start, end) = month_bounds(&c.month)?;
    Ok(sqlx::query_as("WITH monthly AS (SELECT t.id,t.category_id,t.amount,t.direction FROM transactions t JOIN accounts a ON a.id=t.account_id JOIN bank_sessions b ON b.id=a.session_id WHERE b.owner_id=$1 AND a.monitored AND NOT t.excluded_from_statistics AND coalesce(t.booking_date,t.value_date)>=$3 AND coalesce(t.booking_date,t.value_date)<$4), allocations AS (SELECT m.amount,m.direction FROM monthly m WHERE m.category_id=$2 AND NOT EXISTS(SELECT 1 FROM expense_splits s WHERE s.transaction_id=m.id) UNION ALL SELECT s.amount,m.direction FROM expense_splits s JOIN monthly m ON m.id=s.transaction_id WHERE s.category_id=$2) SELECT coalesce(sum(amount) FILTER(WHERE direction='DBIT'),0),coalesce(sum(amount) FILTER(WHERE direction='CRDT'),0) FROM allocations").bind(owner).bind(c.id).bind(start).bind(end).fetch_one(&mut **tx).await?)
}
pub(super) async fn list(
    State(s): State<AppState>,
    Extension(Owner(owner)): Extension<Owner>,
    Query(q): Query<MonthQuery>,
) -> Result<Json<Vec<CategoryDto>>> {
    let month = q.month.unwrap_or_else(current_month);
    let mut tx = db::begin(&s.pool, &owner).await?;
    ensure_month(
        &mut tx,
        &owner,
        &month,
        q.language.as_deref().unwrap_or("ru"),
    )
    .await?;
    apply_rules(&mut tx, &owner, Some(&month)).await?;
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
    let ids: Vec<i32> = transaction_rows.iter().map(|t| t.id).collect();
    let split_rows = transactions::splits(&mut tx, &ids).await?;
    let mut totals: BTreeMap<i32, (Decimal, Decimal)> = BTreeMap::new();
    for t in transaction_rows
        .iter()
        .filter(|t| !t.excluded_from_statistics)
    {
        let allocated: Vec<_> = split_rows
            .iter()
            .filter(|s| s.transaction_id == t.id)
            .map(|s| (Some(s.category_id), s.amount))
            .collect();
        let allocations = if allocated.is_empty() {
            vec![(t.category_id, t.amount.unwrap_or_default())]
        } else {
            allocated
        };
        for (id, amount) in allocations {
            if let Some(id) = id {
                let total = totals.entry(id).or_default();
                match t.direction.as_deref() {
                    Some("DBIT") => total.0 += amount,
                    Some("CRDT") => total.1 += amount,
                    _ => (),
                }
            }
        }
    }
    let mut result = Vec::new();
    for c in rows(&mut tx, &owner, Some(&month)).await? {
        let (spent, earned) = totals.get(&c.id).copied().unwrap_or_default();
        result.push(dto(&mut tx, &owner, c, spent, earned).await?);
    }
    tx.commit().await?;
    Ok(Json(result))
}
pub(super) async fn create(
    State(s): State<AppState>,
    Extension(Owner(owner)): Extension<Owner>,
    Json(input): Json<NewCategory>,
) -> Result<Json<CategoryDto>> {
    let name = validate_name(&input.name)?;
    month_bounds(&input.month)?;
    validate_money(input.budget)?;
    if input.icon.is_empty() || input.icon.chars().count() > 20 {
        return Err(bad("Invalid icon"));
    }
    let mut tx = db::begin(&s.pool, &owner).await?;
    lock_owner(&mut tx, &owner).await?;
    let id:Option<i32>=sqlx::query_scalar("INSERT INTO categories(owner_id,name,icon,month,rule_group,budget,budget_period,name_customized) VALUES($1,$2,$3,$4,$5,$6,$7,true) ON CONFLICT DO NOTHING RETURNING id").bind(&owner).bind(name).bind(input.icon).bind(input.month).bind(uuid::Uuid::new_v4().to_string()).bind(input.budget).bind(period_str(input.budget_period)).fetch_optional(&mut *tx).await?;
    let c = get(
        &mut tx,
        &owner,
        id.ok_or_else(|| conflict("Category already exists for this month"))?,
    )
    .await?;
    let (spent, earned) = actuals(&mut tx, &owner, &c).await?;
    let result = dto(&mut tx, &owner, c, spent, earned).await?;
    tx.commit().await?;
    Ok(Json(result))
}
pub(super) async fn update(
    State(s): State<AppState>,
    Extension(Owner(owner)): Extension<Owner>,
    Path(id): Path<i32>,
    Json(input): Json<CategorySettings>,
) -> Result<Json<CategoryDto>> {
    let mut tx = db::begin(&s.pool, &owner).await?;
    lock_owner(&mut tx, &owner).await?;
    let mut c = get(&mut tx, &owner, id).await?;
    if let Some(name) = input.name {
        c.name = validate_name(&name)?;
        c.name_customized = true;
        let duplicate:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM categories WHERE owner_id=$1 AND month=$2 AND name=$3 AND id<>$4)").bind(&owner).bind(&c.month).bind(&c.name).bind(id).fetch_one(&mut *tx).await?;
        if duplicate {
            return Err(conflict("Category already exists for this month"));
        }
    }
    if let Some(budget) = input.budget {
        validate_money(budget)?;
        c.budget = budget;
    }
    if let Some(p) = input.budget_period {
        c.budget_period = period_str(p).into();
    }
    if let Some(e) = input.enabled {
        c.enabled = e;
    }
    if let Some(icon) = input.icon {
        if icon.is_empty() || icon.chars().count() > 20 {
            return Err(bad("Invalid icon"));
        }
        c.icon = icon;
    }
    if let Some(currency) = input.currency {
        validate_currency(&currency)?;
        c.currency = currency;
    }
    if let Some(m) = input.forecast_mode {
        c.forecast_mode = mode_str(m).into();
    }
    if let Some(p) = input.payment_status {
        c.payment_status = status_str(p).into();
    }
    if let Some(u) = input.use_previous_month_items {
        c.use_previous_month_items = u;
    }
    if let Some(excluded) = input.excluded_previous_item_ids {
        domain::validate_transaction_ids(&excluded).map_err(|e| bad(&e))?;
        c.excluded_previous_item_ids = excluded;
    }
    sqlx::query("UPDATE categories SET name=$1,icon=$2,budget=$3,budget_period=$4,currency=$5,forecast_mode=$6,payment_status=$7,enabled=$8,name_customized=$9,use_previous_month_items=$10,excluded_previous_item_ids=$11 WHERE id=$12 AND owner_id=$13").bind(&c.name).bind(&c.icon).bind(c.budget).bind(&c.budget_period).bind(&c.currency).bind(&c.forecast_mode).bind(&c.payment_status).bind(c.enabled).bind(c.name_customized).bind(c.use_previous_month_items).bind(&c.excluded_previous_item_ids).bind(id).bind(&owner).execute(&mut *tx).await?;
    sqlx::query(
        "UPDATE category_rules SET category_name=$1 WHERE owner_id=$2 AND category_group=$3",
    )
    .bind(&c.name)
    .bind(&owner)
    .bind(&c.rule_group)
    .execute(&mut *tx)
    .await?;
    if let Some(keywords) = input.auto_keywords {
        if keywords.len() > 50 {
            return Err(bad("Maximum 50 keywords"));
        }
        let mut keys = HashSet::new();
        for keyword in keywords {
            let keyword = normalize(&keyword);
            if keyword.is_empty() || keyword.chars().count() > 100 {
                return Err(bad("Keywords must contain 1 to 100 characters"));
            }
            keys.insert(format!("contains:{keyword}"));
        }
        for key in &keys {
            let conflict_exists:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM category_rules WHERE owner_id=$1 AND merchant_key=$2 AND category_group IS DISTINCT FROM $3)").bind(&owner).bind(key).bind(&c.rule_group).fetch_one(&mut *tx).await?;
            if conflict_exists {
                return Err(conflict("Keyword already belongs to another category"));
            }
        }
        sqlx::query("DELETE FROM category_rules WHERE owner_id=$1 AND category_group=$2 AND merchant_key LIKE 'contains:%'").bind(&owner).bind(&c.rule_group).execute(&mut *tx).await?;
        for key in keys {
            save_rule(&mut tx, &owner, &c, &key).await?;
        }
        apply_rules(&mut tx, &owner, None).await?;
    }
    let (spent, earned) = actuals(&mut tx, &owner, &c).await?;
    let result = dto(&mut tx, &owner, c, spent, earned).await?;
    tx.commit().await?;
    Ok(Json(result))
}
pub(super) async fn delete(
    State(s): State<AppState>,
    Extension(Owner(owner)): Extension<Owner>,
    Path(id): Path<i32>,
) -> Result<Json<Deleted>> {
    let mut tx = db::begin(&s.pool, &owner).await?;
    lock_owner(&mut tx, &owner).await?;
    get(&mut tx, &owner, id).await?;
    sqlx::query("DELETE FROM categories WHERE id=$1 AND owner_id=$2")
        .bind(id)
        .bind(owner)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(Deleted { id, deleted: true }))
}
