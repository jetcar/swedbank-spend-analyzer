//! Browser-owned, memory-only sandbox. No database or filesystem access.
use crate::{AppError, AppState, auth::Owner, contracts::*, domain};
use axum::{
    Json,
    body::to_bytes,
    extract::{Query, Request, State},
    middleware::Next,
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::LazyLock,
};
use tokio::sync::Mutex;
type Result<T> = std::result::Result<T, AppError>;
#[cfg(test)]
mod tests;
static STORE: LazyLock<Mutex<HashMap<String, Tenant>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
#[derive(Clone)]
struct Category {
    dto: CategoryDto,
    group: String,
    customized: bool,
    excluded_previous_item_ids: Vec<i32>,
}
#[derive(Clone)]
struct Account {
    dto: AccountDto,
    adjustment: Decimal,
    provider_id: String,
}
#[derive(Clone)]
struct Transaction {
    dto: TransactionDto,
    raw: BankTransaction,
}
#[derive(Clone)]
struct Tenant {
    expires: DateTime<Utc>,
    revision: u64,
    next_id: i32,
    accounts: Vec<Account>,
    transactions: Vec<Transaction>,
    categories: Vec<Category>,
    items: Vec<PlanItemDto>,
    last_sync: Option<DateTime<Utc>>,
    merchant_rules: HashMap<String, String>,
}
impl Tenant {
    fn new() -> Result<Self> {
        let tomorrow = Utc::now()
            .date_naive()
            .succ_opt()
            .ok_or_else(|| bad("Invalid date"))?;
        Ok(Self {
            expires: tomorrow
                .and_hms_opt(0, 0, 0)
                .ok_or_else(|| bad("Invalid date"))?
                .and_utc(),
            revision: 0,
            next_id: 1,
            accounts: Vec::new(),
            transactions: Vec::new(),
            categories: Vec::new(),
            items: Vec::new(),
            last_sync: None,
            merchant_rules: HashMap::new(),
        })
    }
    fn id(&mut self) -> i32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }
    fn changed(&mut self) {
        self.revision += 1;
    }
    fn account_balance(&self, a: &Account) -> Decimal {
        a.adjustment
            + self
                .transactions
                .iter()
                .filter(|t| {
                    t.dto.account_id == a.dto.id
                        && (a.dto.currency.is_none()
                            || t.dto.currency.is_none()
                            || a.dto.currency == t.dto.currency)
                })
                .map(|t| match (t.dto.amount, t.dto.direction) {
                    (Some(amount), Some(direction)) => domain::signed_amount(amount, direction),
                    _ => Decimal::ZERO,
                })
                .sum::<Decimal>()
    }
    fn account_dtos(&self) -> Vec<AccountDto> {
        self.accounts
            .iter()
            .map(|a| {
                let mut dto = a.dto.clone();
                dto.balance = self.account_balance(a);
                dto
            })
            .collect()
    }
    fn tracked(&self, id: i32) -> bool {
        self.accounts
            .iter()
            .any(|a| a.dto.id == id && a.dto.monitored)
    }
    fn current_month() -> String {
        Utc::now()
            .with_timezone(&chrono_tz::Europe::Tallinn)
            .format("%Y-%m")
            .to_string()
    }
    fn category_ref(&self, id: i32) -> Option<CategoryRef> {
        self.categories
            .iter()
            .find(|c| c.dto.id == id)
            .map(|c| CategoryRef {
                id,
                name: c.dto.name.clone(),
                icon: c.dto.icon.clone(),
            })
    }
    fn transaction_dto(&self, t: &Transaction) -> TransactionDto {
        let mut dto = t.dto.clone();
        dto.category_details = dto.category_id.and_then(|id| self.category_ref(id));
        for s in &mut dto.splits {
            s.category = self.category_ref(s.category_id);
        }
        dto
    }
    fn ensure_month(&mut self, month: &str, language: &str) -> Result<()> {
        domain::month_bounds(month).map_err(|e| bad(&e))?;
        if self.categories.iter().any(|c| c.dto.month == month) {
            self.localize_defaults(month, language);
            return Ok(());
        }
        let previous = self
            .categories
            .iter()
            .filter(|c| c.dto.month.as_str() < month)
            .map(|c| c.dto.month.clone())
            .max();
        let source: Vec<_> = self
            .categories
            .iter()
            .filter(|c| Some(&c.dto.month) == previous.as_ref())
            .cloned()
            .collect();
        if source.is_empty() {
            let names = match language {
                "en" => ["Food", "Transport", "Home", "Subscriptions", "Other"],
                "et" => ["Toit", "Transport", "Kodu", "Tellimused", "Muu"],
                _ => ["Еда", "Транспорт", "Дом", "Подписки", "Прочее"],
            };
            for (name, icon) in names.into_iter().zip(["🍽️", "🚗", "🏠", "📱", "🧾"]) {
                let id = self.id();
                self.categories.push(Category {
                    dto: CategoryDto {
                        id,
                        name: name.into(),
                        icon: icon.into(),
                        month: month.into(),
                        budget: Decimal::ZERO,
                        budget_period: BudgetPeriod::Month,
                        monthly_budget: Decimal::ZERO,
                        available_budget: Decimal::ZERO,
                        enabled: true,
                        spent: Decimal::ZERO,
                        earned: Decimal::ZERO,
                        currency: "EUR".into(),
                        forecast_mode: ForecastMode::Budget,
                        payment_status: PaymentStatus::Auto,
                        use_previous_month_items: false,
                        auto_keywords: Vec::new(),
                    },
                    group: format!("default:{icon}"),
                    customized: false,
                    excluded_previous_item_ids: Vec::new(),
                });
            }
        } else {
            for mut c in source {
                c.dto.id = self.id();
                c.dto.month = month.into();
                c.dto.payment_status = PaymentStatus::Auto;
                c.excluded_previous_item_ids.clear();
                self.categories.push(c);
            }
        }
        self.changed();
        self.localize_defaults(month, language);
        Ok(())
    }
    fn localize_defaults(&mut self, month: &str, language: &str) {
        const ICONS: [&str; 5] = ["🍽️", "🚗", "🏠", "📱", "🧾"];
        const NAMES: [[&str; 5]; 3] = [
            ["Еда", "Транспорт", "Дом", "Подписки", "Прочее"],
            ["Food", "Transport", "Home", "Subscriptions", "Other"],
            ["Toit", "Transport", "Kodu", "Tellimused", "Muu"],
        ];
        let current: Vec<_> = self
            .categories
            .iter()
            .filter(|c| c.dto.month == month)
            .collect();
        if current.len() != 5
            || current.iter().any(|c| {
                c.customized
                    || c.dto.budget != Decimal::ZERO
                    || !c.dto.enabled
                    || c.dto.budget_period != BudgetPeriod::Month
                    || c.dto.currency != "EUR"
                    || c.dto.forecast_mode != ForecastMode::Budget
                    || c.dto.payment_status != PaymentStatus::Auto
            })
        {
            return;
        }
        if !NAMES.iter().any(|names| {
            current.iter().all(|c| {
                ICONS
                    .iter()
                    .position(|icon| *icon == c.dto.icon)
                    .is_some_and(|i| names[i] == c.dto.name)
            })
        }) {
            return;
        }
        let names = &NAMES[match language {
            "en" => 1,
            "et" => 2,
            _ => 0,
        }];
        let mut changed = false;
        for c in self.categories.iter_mut().filter(|c| c.dto.month == month) {
            if let Some(index) = ICONS.iter().position(|icon| *icon == c.dto.icon)
                && c.dto.name != names[index]
            {
                c.dto.name = names[index].into();
                changed = true;
            }
        }
        if changed {
            self.changed();
        }
    }
    fn category_dto(&self, c: &Category) -> Result<CategoryDto> {
        let mut dto = c.dto.clone();
        dto.monthly_budget =
            domain::effective_monthly_budget(dto.budget, dto.budget_period, &dto.month)
                .map_err(|e| bad(&e))?;
        dto.available_budget = domain::effective_available_budget(
            dto.budget,
            dto.budget_period,
            &dto.month,
            Utc::now()
                .with_timezone(&chrono_tz::Europe::Tallinn)
                .date_naive(),
        )
        .map_err(|e| bad(&e))?;
        dto.spent = Decimal::ZERO;
        dto.earned = Decimal::ZERO;
        for t in self.transactions.iter().filter(|t| {
            self.tracked(t.dto.account_id)
                && !t.dto.excluded_from_statistics
                && t.dto.planning_month.as_deref() == Some(&dto.month)
        }) {
            for (id, amount) in allocations(&t.dto) {
                if id == Some(dto.id) {
                    match t.dto.direction {
                        Some(Direction::Debit) => dto.spent += amount,
                        Some(Direction::Credit) => dto.earned += amount,
                        _ => (),
                    }
                }
            }
        }
        Ok(dto)
    }
    fn apply_rules(&mut self) -> Result<u32> {
        let months: HashSet<_> = self
            .transactions
            .iter()
            .filter_map(|t| t.dto.planning_month.clone())
            .collect();
        for m in months {
            self.ensure_month(&m, "ru")?;
        }
        let mut rules: Vec<_> = self
            .categories
            .iter()
            .filter(|c| c.dto.enabled)
            .flat_map(|c| {
                c.dto
                    .auto_keywords
                    .iter()
                    .map(move |k| (k.to_lowercase(), c.dto.month.clone(), c.dto.id))
            })
            .collect();
        rules.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then(a.0.cmp(&b.0)));
        let mut count = 0;
        for t in &mut self.transactions {
            if t.dto.direction != Some(Direction::Debit)
                || t.dto.category_id.is_some()
                || !t.dto.splits.is_empty()
            {
                continue;
            }
            let text = normalize(&format!(
                "{} {}",
                t.dto.counterparty_name.as_deref().unwrap_or(""),
                t.dto.description.as_deref().unwrap_or("")
            ));
            if let Some((_, _, id)) = rules
                .iter()
                .find(|(k, m, _)| t.dto.planning_month.as_deref() == Some(m) && text.contains(k))
            {
                t.dto.category_id = Some(*id);
                count += 1;
            } else if let Some(group) = t
                .dto
                .counterparty_name
                .as_deref()
                .and_then(|name| self.merchant_rules.get(&normalize(name)))
                && let Some(category) = self.categories.iter().find(|c| {
                    c.dto.enabled
                        && c.group == *group
                        && t.dto.planning_month.as_deref() == Some(&c.dto.month)
                })
            {
                t.dto.category_id = Some(category.dto.id);
                count += 1;
            }
        }
        if count > 0 {
            self.changed();
        }
        Ok(count)
    }
    fn eligible_for_item(&self, t: &TransactionDto, item: &PlanItemDto) -> bool {
        let currency = t.currency.as_ref().or_else(|| {
            self.accounts
                .iter()
                .find(|a| a.dto.id == t.account_id)
                .and_then(|a| a.dto.currency.as_ref())
        });
        self.tracked(t.account_id)
            && !t.excluded_from_statistics
            && t.amount.unwrap_or_default() > Decimal::ZERO
            && t.planning_month.as_deref() == Some(&item.month)
            && t.direction == Some(item.direction)
            && currency == Some(&item.currency)
    }
    fn validate_item(&self, item: &PlanItemDto) -> Result<Decimal> {
        let mut actual = Decimal::ZERO;
        for id in &item.transaction_ids {
            let t = self
                .transactions
                .iter()
                .find(|t| t.dto.id == *id)
                .ok_or_else(|| bad("Invalid transaction link"))?;
            if !self.eligible_for_item(&t.dto, item) {
                return Err(bad("Transactions must match month, currency and direction"));
            }
            if self
                .items
                .iter()
                .any(|i| i.id != item.id && i.transaction_ids.contains(id))
            {
                return Err(conflict(
                    "Transaction is already linked to another plan item",
                ));
            }
            actual += t.dto.amount.unwrap_or_default();
        }
        Ok(actual)
    }
    fn item_dto(&self, item: &PlanItemDto) -> PlanItemDto {
        let mut item = item.clone();
        item.transaction_ids.sort_unstable();
        item.actual = self
            .transactions
            .iter()
            .filter(|t| {
                item.transaction_ids.contains(&t.dto.id) && self.eligible_for_item(&t.dto, &item)
            })
            .map(|t| t.dto.amount.unwrap_or_default())
            .sum();
        item.remaining = domain::remaining(
            item.amount,
            item.actual,
            item.payment_status,
            ForecastMode::Payment,
        );
        item
    }
    fn plan(&self, month: &str) -> Result<PlanDto> {
        let mut totals: BTreeMap<Option<String>, PlanTotalsDto> = BTreeMap::new();
        for a in self.account_dtos().into_iter().filter(|a| a.monitored) {
            total(&mut totals, a.currency).balance += a.balance;
        }
        let items: Vec<_> = self
            .items
            .iter()
            .filter(|i| i.month == month)
            .map(|i| self.item_dto(i))
            .collect();
        let reserved: HashSet<i32> = items
            .iter()
            .flat_map(|i| {
                i.transaction_ids.iter().copied().filter(|id| {
                    self.transactions
                        .iter()
                        .any(|t| t.dto.id == *id && self.eligible_for_item(&t.dto, i))
                })
            })
            .collect();
        let mut categories = Vec::new();
        for c in self.categories.iter().filter(|c| c.dto.month == month) {
            let excluded_ids = c.excluded_previous_item_ids.clone();
            let c = self.category_dto(c)?;
            let direction = if c.monthly_budget < Decimal::ZERO {
                Direction::Credit
            } else {
                Direction::Debit
            };
            let actual = self
                .transactions
                .iter()
                .filter(|t| {
                    !reserved.contains(&t.dto.id)
                        && self.tracked(t.dto.account_id)
                        && !t.dto.excluded_from_statistics
                        && t.dto.planning_month.as_deref() == Some(month)
                        && t.dto.direction == Some(direction)
                        && t.dto.currency.as_ref().or_else(|| {
                            self.accounts
                                .iter()
                                .find(|a| a.dto.id == t.dto.account_id)
                                .and_then(|a| a.dto.currency.as_ref())
                        }) == Some(&c.currency)
                })
                .flat_map(|t| allocations(&t.dto))
                .filter(|(id, _)| *id == Some(c.id))
                .map(|(_, a)| a)
                .sum();
            let forecast = domain::recurring_forecast_target(
                c.monthly_budget,
                c.available_budget,
                actual,
                c.budget_period,
            );
            let previous_month_items = if c.use_previous_month_items {
                let prev_month = {
                    let parts: Vec<&str> = month.split('-').collect();
                    if parts.len() == 2
                        && let (Ok(y), Ok(m)) = (parts[0].parse::<i32>(), parts[1].parse::<u32>())
                    {
                        if m == 1 {
                            format!("{:04}-12", y - 1)
                        } else {
                            format!("{:04}-{:02}", y, m - 1)
                        }
                    } else {
                        String::new()
                    }
                };
                let prev_group = self
                    .categories
                    .iter()
                    .find(|row| row.dto.id == c.id)
                    .map(|row| row.group.clone());
                let prev_cat_id = prev_group.and_then(|group| {
                    self.categories
                        .iter()
                        .find(|row| row.dto.month == prev_month && row.group == group)
                        .map(|row| row.dto.id)
                });
                let prev = if let Some(prev_cid) = prev_cat_id {
                    self.transactions
                        .iter()
                        .filter(|t| {
                            self.tracked(t.dto.account_id)
                                && !t.dto.excluded_from_statistics
                                && t.dto.planning_month.as_deref() == Some(prev_month.as_str())
                                && t.dto.direction == Some(direction)
                                && t.dto.currency.as_ref().or_else(|| {
                                    self.accounts
                                        .iter()
                                        .find(|a| a.dto.id == t.dto.account_id)
                                        .and_then(|a| a.dto.currency.as_ref())
                                }) == Some(&c.currency)
                        })
                        .flat_map(|t| {
                            let match_key = domain::expense_match_key(
                                t.dto.counterparty_name.as_deref(),
                                t.dto.description.as_deref(),
                            );
                            let title = t
                                .dto
                                .counterparty_name
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .or_else(|| {
                                    t.dto
                                        .description
                                        .as_deref()
                                        .map(str::trim)
                                        .filter(|s| !s.is_empty())
                                })
                                .unwrap_or("—")
                                .to_owned();
                            let currency = c.currency.clone();
                            allocations(&t.dto)
                                .into_iter()
                                .filter(move |(id, _)| *id == Some(prev_cid))
                                .map(move |(_, amount)| domain::PreviousExpenseCandidate {
                                    id: t.dto.id,
                                    title: title.clone(),
                                    match_key: match_key.clone(),
                                    amount,
                                    currency: currency.clone(),
                                    date: t.dto.date.map(|d| d.date_naive().to_string()),
                                })
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                let cur: Vec<domain::CurrentExpenseCandidate> = self
                    .transactions
                    .iter()
                    .filter(|t| {
                        !reserved.contains(&t.dto.id)
                            && self.tracked(t.dto.account_id)
                            && !t.dto.excluded_from_statistics
                            && t.dto.planning_month.as_deref() == Some(month)
                            && t.dto.direction == Some(direction)
                            && t.dto.currency.as_ref().or_else(|| {
                                self.accounts
                                    .iter()
                                    .find(|a| a.dto.id == t.dto.account_id)
                                    .and_then(|a| a.dto.currency.as_ref())
                            }) == Some(&c.currency)
                    })
                    .flat_map(|t| {
                        let match_key = domain::expense_match_key(
                            t.dto.counterparty_name.as_deref(),
                            t.dto.description.as_deref(),
                        );
                        allocations(&t.dto)
                            .into_iter()
                            .filter(move |(id, _)| *id == Some(c.id))
                            .map(move |(_, amount)| domain::CurrentExpenseCandidate {
                                match_key: match_key.clone(),
                                amount,
                            })
                    })
                    .collect();
                domain::match_previous_month_items(prev, &cur, &excluded_ids)
            } else {
                Vec::new()
            };
            let remaining = if !c.enabled {
                Decimal::ZERO
            } else if c.use_previous_month_items {
                if c.payment_status == PaymentStatus::Closed {
                    Decimal::ZERO
                } else {
                    previous_month_items
                        .iter()
                        .filter(|item| item.included && !item.matched)
                        .map(|item| item.amount)
                        .sum()
                }
            } else {
                domain::remaining(forecast, actual, c.payment_status, c.forecast_mode)
            };
            let t = total(&mut totals, Some(c.currency.clone()));
            if direction == Direction::Credit {
                t.expected_income += remaining;
            } else {
                t.expected_expense += remaining;
            }
            categories.push(PlanCategoryDto {
                id: c.id,
                name: c.name,
                icon: c.icon,
                budget: c.budget,
                budget_period: c.budget_period,
                monthly_budget: c.monthly_budget,
                available_budget: c.available_budget,
                forecast_budget: forecast,
                currency: c.currency,
                forecast_mode: c.forecast_mode,
                payment_status: c.payment_status,
                use_previous_month_items: c.use_previous_month_items,
                excluded_previous_item_ids: excluded_ids,
                enabled: c.enabled,
                actual,
                remaining,
                previous_month_items,
            });
        }
        for item in &items {
            let t = total(&mut totals, Some(item.currency.clone()));
            if item.direction == Direction::Credit {
                t.expected_income += item.remaining;
            } else {
                t.expected_expense += item.remaining;
            }
        }
        let current = month == Self::current_month();
        let totals = totals
            .into_values()
            .map(|mut t| {
                if current {
                    t.closing_balance = Some(t.balance + t.expected_income - t.expected_expense);
                }
                t
            })
            .collect();
        Ok(PlanDto {
            month: month.into(),
            is_current_month: current,
            totals,
            categories,
            items,
        })
    }
}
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
fn allocations(t: &TransactionDto) -> Vec<(Option<i32>, Decimal)> {
    if t.splits.is_empty() {
        vec![(t.category_id, t.amount.unwrap_or_default())]
    } else {
        t.splits
            .iter()
            .map(|s| (Some(s.category_id), s.amount))
            .collect()
    }
}
fn normalize(v: &str) -> String {
    v.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
fn bad(s: &str) -> AppError {
    AppError(axum::http::StatusCode::BAD_REQUEST, s.into())
}
fn missing() -> AppError {
    AppError(
        axum::http::StatusCode::NOT_FOUND,
        "Resource not found".into(),
    )
}
fn conflict(s: &str) -> AppError {
    AppError(axum::http::StatusCode::CONFLICT, s.into())
}
fn inactive() -> AppError {
    AppError(
        axum::http::StatusCode::UNAUTHORIZED,
        "Demo session expired".into(),
    )
}
fn read<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    serde_json::from_slice(bytes).map_err(|_| bad("Invalid request body"))
}
fn json<T: Serialize>(value: T) -> Response {
    Json(value).into_response()
}
pub async fn create(owner: String) -> Result<()> {
    if !owner.starts_with("demo:") {
        return Err(bad("Invalid demo owner"));
    }
    let mut store = STORE.lock().await;
    store.retain(|_, tenant| tenant.expires > Utc::now());
    if store.len() >= 100 {
        return Err(AppError(
            axum::http::StatusCode::SERVICE_UNAVAILABLE,
            "Demo capacity reached".into(),
        ));
    }
    store.insert(owner, Tenant::new()?);
    Ok(())
}
pub async fn remove(owner: &str) {
    STORE.lock().await.remove(owner);
}
pub async fn is_active(owner: &str) -> bool {
    STORE
        .lock()
        .await
        .get(owner)
        .is_some_and(|t| t.expires > Utc::now())
}
pub async fn assert_active(owner: &str) -> Result<()> {
    if is_active(owner).await {
        Ok(())
    } else {
        Err(inactive())
    }
}
pub async fn revision(owner: &str) -> Option<u64> {
    STORE
        .lock()
        .await
        .get(owner)
        .filter(|t| t.expires > Utc::now())
        .map(|t| t.revision)
}
#[derive(Deserialize, Default)]
struct DemoQuery {
    month: Option<String>,
    language: Option<String>,
    limit: Option<usize>,
    days: Option<i64>,
    before_id: Option<i32>,
    #[serde(default)]
    page_by_id: bool,
    monitored: Option<bool>,
    group_by: Option<String>,
}
pub async fn middleware(State(_): State<AppState>, request: Request, next: Next) -> Response {
    let Some(Owner(owner)) = request.extensions().get::<Owner>().cloned() else {
        return next.run(request).await;
    };
    if !owner.starts_with("demo:") {
        return next.run(request).await;
    }
    let path = request.uri().path().to_owned();
    if path == "/api/sync" && request.method() == axum::http::Method::POST {
        return next.run(request).await;
    }
    if !matches!(
        path.split('/').nth(2),
        Some(
            "accounts"
                | "categories"
                | "transactions"
                | "expenses"
                | "plan"
                | "summary"
                | "daily-summary"
                | "daily-breakdown"
                | "sync-status"
                | "sync"
        )
    ) {
        return next.run(request).await;
    }
    let query = match Query::<DemoQuery>::try_from_uri(request.uri()) {
        Ok(Query(q)) => q,
        Err(_) => return bad("Invalid query").into_response(),
    };
    let method = request.method().to_string();
    let bytes = match to_bytes(request.into_body(), 65536).await {
        Ok(b) => b,
        Err(_) => return bad("Request too large").into_response(),
    };
    let mut store = STORE.lock().await;
    let Some(tenant) = store.get_mut(&owner).filter(|t| t.expires > Utc::now()) else {
        return inactive().into_response();
    };
    let mut staged = tenant.clone();
    match dispatch(&mut staged, &method, &path, query, &bytes) {
        Ok(response) => {
            *tenant = staged;
            response
        }
        Err(error) => error.into_response(),
    }
}
fn dispatch(
    t: &mut Tenant,
    method: &str,
    path: &str,
    q: DemoQuery,
    body: &[u8],
) -> Result<Response> {
    let segments: Vec<_> = path.trim_matches('/').split('/').collect();
    let resource = segments.get(1).copied().unwrap_or("");
    let id = segments.get(2).and_then(|s| s.parse::<i32>().ok());
    let sub = segments.get(3).copied();
    match (resource, method, id, sub) {
        ("accounts", "GET", None, None) => Ok(json(t.account_dtos())),
        ("accounts", "PATCH", Some(id), Some(action)) => {
            let index = t
                .accounts
                .iter()
                .position(|a| a.dto.id == id)
                .ok_or_else(missing)?;
            let balance = t.account_balance(&t.accounts[index]);
            let a = &mut t.accounts[index];
            match action {
                "balance" => {
                    let input: AccountBalanceSettings = read(body)?;
                    domain::validate_money(input.balance).map_err(|e| bad(&e))?;
                    a.adjustment += input.balance - balance;
                }
                "currency" => {
                    let input: AccountCurrencySettings = read(body)?;
                    domain::validate_currency(&input.currency).map_err(|e| bad(&e))?;
                    a.dto.currency = Some(input.currency);
                }
                "name" => {
                    let input: AccountNameSettings = read(body)?;
                    domain::validate_name(&input.name).map_err(|e| bad(&e))?;
                    let name = input.name.trim().to_owned();
                    a.dto.name = Some(name.clone());
                    a.dto.custom_name = Some(name);
                }
                "monitor" => {
                    a.dto.monitored = q.monitored.ok_or_else(|| bad("monitored required"))?
                }
                _ => return Err(missing()),
            }
            let mut dto = a.dto.clone();
            dto.balance = t.account_balance(&t.accounts[index]);
            t.changed();
            Ok(json(dto))
        }
        ("transactions" | "expenses", "GET", None, None) => {
            let expenses = resource == "expenses";
            let limit = q.limit.unwrap_or(if expenses { 1000 } else { 100 });
            if limit == 0 || limit > if expenses { 5000 } else { 1000 } {
                return Err(bad("Invalid limit"));
            }
            if q.days.is_some_and(|d| !(1..=30).contains(&d)) {
                return Err(bad("Invalid days"));
            }
            let bounds = q
                .month
                .as_deref()
                .map(domain::month_bounds)
                .transpose()
                .map_err(|e| bad(&e))?;
            let cutoff = q
                .days
                .map(|d| Utc::now().date_naive() - chrono::Duration::days(d - 1));
            let mut rows: Vec<_> = t
                .transactions
                .iter()
                .filter(|row| {
                    let x = &row.dto;
                    let date = x
                        .booking_date
                        .or(x.value_date)
                        .map(|d| d.with_timezone(&Utc).date_naive());
                    t.tracked(x.account_id)
                        && (!expenses || x.direction == Some(Direction::Debit))
                        && q.before_id.is_none_or(|id| x.id < id)
                        && bounds
                            .is_none_or(|(start, end)| date.is_some_and(|d| d >= start && d < end))
                        && cutoff.is_none_or(|cutoff| date.is_some_and(|d| d >= cutoff))
                })
                .map(|row| t.transaction_dto(row))
                .collect();
            rows.sort_by(|a, b| {
                if q.page_by_id {
                    b.id.cmp(&a.id)
                } else {
                    b.booking_date
                        .or(b.value_date)
                        .cmp(&a.booking_date.or(a.value_date))
                        .then(b.id.cmp(&a.id))
                }
            });
            rows.truncate(limit);
            if expenses {
                Ok(json(
                    rows.into_iter()
                        .map(|x| ExpenseDto {
                            id: x.id,
                            account_id: x.account_id,
                            excluded_from_statistics: x.excluded_from_statistics,
                            date: x.date,
                            date_kind: x.date_kind,
                            booking_date: x.booking_date,
                            transaction_date: x.transaction_date,
                            value_date: x.value_date,
                            amount: x.amount,
                            currency: x.currency,
                            counterparty_name: x.counterparty_name,
                            description: x.description,
                            category_id: x.category_id,
                            splits: x
                                .splits
                                .into_iter()
                                .map(|s| SplitLine {
                                    category_id: s.category_id,
                                    amount: s.amount,
                                })
                                .collect(),
                            category: x.category_details,
                        })
                        .collect::<Vec<_>>(),
                ))
            } else {
                Ok(json(rows))
            }
        }
        ("transactions", "PATCH", Some(id), Some("statistics")) => {
            let input: TransactionStatisticsSettings = read(body)?;
            let x = &mut t
                .transactions
                .iter_mut()
                .find(|x| x.dto.id == id)
                .ok_or_else(missing)?
                .dto;
            x.excluded_from_statistics = input.excluded_from_statistics;
            t.changed();
            Ok(json(StatisticsDto {
                id,
                excluded_from_statistics: input.excluded_from_statistics,
            }))
        }
        ("expenses", "PATCH", Some(id), Some("category")) => {
            let input: CategoryAssignment = read(body)?;
            let index = t
                .transactions
                .iter()
                .position(|x| x.dto.id == id)
                .ok_or_else(missing)?;
            if let Some(cid) = input.category_id {
                let c = t
                    .categories
                    .iter()
                    .find(|c| c.dto.id == cid)
                    .ok_or_else(missing)?;
                if t.transactions[index].dto.booking_date.is_some_and(|d| {
                    d.with_timezone(&Utc).format("%Y-%m").to_string() != c.dto.month
                }) {
                    return Err(bad("Category belongs to another month"));
                }
            }
            let x = &mut t.transactions[index].dto;
            x.category_id = input.category_id;
            x.splits.clear();
            if let Some(name) = x.counterparty_name.clone() {
                let key = normalize(&name);
                if let Some(cid) = input.category_id {
                    if x.direction == Some(Direction::Debit)
                        && let Some(c) = t.categories.iter().find(|c| c.dto.id == cid)
                    {
                        t.merchant_rules.insert(key, c.group.clone());
                    }
                } else {
                    t.merchant_rules.remove(&key);
                }
            }
            let auto_assigned = t.apply_rules()?;
            t.changed();
            Ok(json(AssignmentDto {
                id,
                category_id: input.category_id,
                auto_assigned,
            }))
        }
        ("expenses", "PUT", Some(id), Some("splits")) => {
            let input: ExpenseSplitAssignment = read(body)?;
            let index = t
                .transactions
                .iter()
                .position(|x| x.dto.id == id)
                .ok_or_else(missing)?;
            let x = &t.transactions[index].dto;
            let amount = x.amount.ok_or_else(|| bad("Expense cannot be split"))?;
            let month = x
                .booking_date
                .ok_or_else(|| bad("Expense cannot be split"))?
                .with_timezone(&Utc)
                .format("%Y-%m")
                .to_string();
            domain::validate_splits(amount, &input.splits).map_err(|e| bad(&e))?;
            for s in &input.splits {
                let c = t
                    .categories
                    .iter()
                    .find(|c| c.dto.id == s.category_id)
                    .ok_or_else(missing)?;
                if c.dto.month != month {
                    return Err(bad("Categories must belong to expense month"));
                }
            }
            let x = &mut t.transactions[index].dto;
            x.category_id = None;
            x.splits = input
                .splits
                .iter()
                .map(|s| SplitDto {
                    category_id: s.category_id,
                    amount: s.amount,
                    category: None,
                })
                .collect();
            t.changed();
            Ok(json(SplitAssignmentDto {
                id,
                splits: input.splits,
            }))
        }
        ("categories", "GET", None, None) => {
            let month = q.month.unwrap_or_else(Tenant::current_month);
            t.ensure_month(&month, q.language.as_deref().unwrap_or("ru"))?;
            t.apply_rules()?;
            let mut result = t
                .categories
                .iter()
                .filter(|c| c.dto.month == month)
                .map(|c| t.category_dto(c))
                .collect::<Result<Vec<_>>>()?;
            result.sort_by(|a, b| a.name.cmp(&b.name));
            Ok(json(result))
        }
        ("categories", "POST", None, None) => {
            let input: NewCategory = read(body)?;
            domain::validate_name(&input.name).map_err(|e| bad(&e))?;
            domain::validate_money(input.budget).map_err(|e| bad(&e))?;
            domain::month_bounds(&input.month).map_err(|e| bad(&e))?;
            validate_icon(&input.icon)?;
            let name = input.name.trim().to_owned();
            if t.categories
                .iter()
                .any(|c| c.dto.month == input.month && c.dto.name == name)
            {
                return Err(conflict("Category already exists for this month"));
            }
            let id = t.id();
            let c = Category {
                dto: CategoryDto {
                    id,
                    name,
                    icon: input.icon,
                    month: input.month,
                    budget: input.budget,
                    budget_period: input.budget_period,
                    monthly_budget: Decimal::ZERO,
                    available_budget: Decimal::ZERO,
                    enabled: true,
                    spent: Decimal::ZERO,
                    earned: Decimal::ZERO,
                    currency: "EUR".into(),
                    forecast_mode: ForecastMode::Budget,
                    payment_status: PaymentStatus::Auto,
                    use_previous_month_items: false,
                    auto_keywords: Vec::new(),
                },
                group: uuid::Uuid::new_v4().to_string(),
                customized: true,
                excluded_previous_item_ids: Vec::new(),
            };
            let dto = t.category_dto(&c)?;
            t.categories.push(c);
            t.changed();
            Ok(json(dto))
        }
        ("categories", "PATCH", Some(id), None) => update_category(t, id, read(body)?),
        ("categories", "DELETE", Some(id), None) => {
            let index = t
                .categories
                .iter()
                .position(|c| c.dto.id == id)
                .ok_or_else(missing)?;
            t.categories.remove(index);
            for x in &mut t.transactions {
                if x.dto.category_id == Some(id) {
                    x.dto.category_id = None;
                }
                x.dto.splits.retain(|s| s.category_id != id);
            }
            t.changed();
            Ok(json(DeletedDto { id, deleted: true }))
        }
        ("plan", "GET", None, None) => {
            let month = q.month.unwrap_or_else(Tenant::current_month);
            t.ensure_month(&month, q.language.as_deref().unwrap_or("ru"))?;
            Ok(json(t.plan(&month)?))
        }
        ("plan", "POST", None, None) if segments.get(2) == Some(&"items") => {
            let input: NewPlanItem = serde_json::from_slice(body)
                .map_err(|e| crate::api::planning::invalid_input(&e.to_string()))?;
            let name = crate::api::planning::validate_new(&input)?;
            let item = PlanItemDto {
                id: t.next_id,
                name,
                month: input.month,
                direction: input.direction,
                amount: input.amount,
                currency: input.currency,
                payment_status: input.payment_status,
                transaction_ids: input.transaction_ids,
                actual: Decimal::ZERO,
                remaining: Decimal::ZERO,
            };
            t.validate_item(&item)?;
            t.id();
            let result = t.item_dto(&item);
            t.items.push(item);
            t.changed();
            Ok(json(result))
        }
        ("plan", "PATCH", None, Some(id)) if segments.get(2) == Some(&"items") => {
            let id = id.parse::<i32>().map_err(|_| missing())?;
            let input: PlanItemSettings = serde_json::from_slice(body)
                .map_err(|e| crate::api::planning::invalid_input(&e.to_string()))?;
            let name = crate::api::planning::validate_patch(&input)?;
            let index = t
                .items
                .iter()
                .position(|i| i.id == id)
                .ok_or_else(missing)?;
            let mut item = t.items[index].clone();
            if let Some(v) = name {
                item.name = v;
            }
            if let Some(v) = input.amount {
                item.amount = v;
            }
            if let Some(v) = input.currency {
                item.currency = v;
            }
            if let Some(v) = input.direction {
                item.direction = v;
            }
            if let Some(v) = input.payment_status {
                item.payment_status = v;
            }
            if let Some(v) = input.transaction_ids {
                item.transaction_ids = v;
            }
            t.validate_item(&item)?;
            let result = t.item_dto(&item);
            t.items[index] = item;
            t.changed();
            Ok(json(result))
        }
        ("plan", "DELETE", None, Some(id)) if segments.get(2) == Some(&"items") => {
            let id = id.parse::<i32>().map_err(|_| missing())?;
            let index = t
                .items
                .iter()
                .position(|i| i.id == id)
                .ok_or_else(missing)?;
            t.items.remove(index);
            t.changed();
            Ok(json(DeletedDto { id, deleted: true }))
        }
        ("summary" | "daily-summary" | "daily-breakdown", "GET", None, None) => {
            reports(t, resource, q)
        }
        ("sync-status" | "sync", "GET", None, None) => Ok(json(SyncStatusDto {
            last_success_at: t.last_sync,
        })),
        _ => Err(missing()),
    }
}
fn validate_icon(icon: &str) -> Result<()> {
    if icon.is_empty() || icon.chars().count() > 20 {
        Err(bad("Invalid icon"))
    } else {
        Ok(())
    }
}
fn update_category(t: &mut Tenant, id: i32, input: CategorySettings) -> Result<Response> {
    let index = t
        .categories
        .iter()
        .position(|c| c.dto.id == id)
        .ok_or_else(missing)?;
    let mut c = t.categories[index].clone();
    if let Some(v) = input.name {
        domain::validate_name(&v).map_err(|e| bad(&e))?;
        c.dto.name = v.trim().into();
        c.customized = true;
        if t.categories.iter().any(|other| {
            other.dto.id != id && other.dto.month == c.dto.month && other.dto.name == c.dto.name
        }) {
            return Err(conflict("Category already exists for this month"));
        }
    }
    if let Some(v) = input.budget {
        domain::validate_money(v).map_err(|e| bad(&e))?;
        c.dto.budget = v;
    }
    if let Some(v) = input.icon {
        validate_icon(&v)?;
        c.dto.icon = v;
    }
    if let Some(v) = input.budget_period {
        c.dto.budget_period = v;
    }
    if let Some(v) = input.currency {
        domain::validate_currency(&v).map_err(|e| bad(&e))?;
        c.dto.currency = v;
    }
    if let Some(v) = input.enabled {
        c.dto.enabled = v;
    }
    if let Some(v) = input.forecast_mode {
        c.dto.forecast_mode = v;
    }
    if let Some(v) = input.payment_status {
        c.dto.payment_status = v;
    }
    if let Some(v) = input.use_previous_month_items {
        c.dto.use_previous_month_items = v;
    }
    if let Some(v) = input.excluded_previous_item_ids {
        domain::validate_transaction_ids(&v).map_err(|e| bad(&e))?;
        c.excluded_previous_item_ids = v;
    }
    if let Some(keywords) = input.auto_keywords {
        let keywords = domain::normalize_keywords(&keywords)
            .map_err(|e| bad(&e))?
            .into_iter()
            .map(|k| normalize(&k))
            .collect::<Vec<_>>();
        if t.categories.iter().any(|other| {
            other.group != c.group
                && other
                    .dto
                    .auto_keywords
                    .iter()
                    .any(|k| keywords.contains(&normalize(k)))
        }) {
            return Err(conflict("Keyword already belongs to another category"));
        }
        c.dto.auto_keywords = keywords;
        for other in &mut t.categories {
            if other.group == c.group {
                other.dto.auto_keywords = c.dto.auto_keywords.clone();
            }
        }
    }
    t.categories[index] = c.clone();
    t.apply_rules()?;
    t.changed();
    Ok(json(t.category_dto(&c)?))
}
fn reports(t: &Tenant, resource: &str, q: DemoQuery) -> Result<Response> {
    let mut rows: Vec<_> = t
        .transactions
        .iter()
        .filter(|x| {
            t.tracked(x.dto.account_id)
                && x.dto.direction == Some(Direction::Debit)
                && !x.dto.excluded_from_statistics
        })
        .map(|x| t.transaction_dto(x))
        .collect();
    if resource == "summary" {
        let group = q.group_by.as_deref().unwrap_or("description");
        if !matches!(group, "description" | "month" | "category") {
            return Err(bad("Invalid grouping"));
        }
        let mut groups: BTreeMap<(String, String), SummaryDto> = BTreeMap::new();
        for x in rows {
            let name = match group {
                "month" => x
                    .booking_date
                    .map(|d| d.with_timezone(&Utc).format("%Y-%m").to_string())
                    .unwrap_or_else(|| "Без даты".into()),
                "category" => x.category.unwrap_or_else(|| "Без категории".into()),
                _ => x.description.unwrap_or_else(|| "Без описания".into()),
            };
            let currency = x.currency.unwrap_or_else(|| "EUR".into());
            let item = groups
                .entry((name.clone(), currency.clone()))
                .or_insert(SummaryDto {
                    name,
                    currency,
                    total: Decimal::ZERO,
                    count: 0,
                });
            item.total += x.amount.unwrap_or_default();
            item.count += 1;
        }
        let mut result: Vec<_> = groups.into_values().collect();
        result.sort_by_key(|a| std::cmp::Reverse(a.total));
        return Ok(json(result));
    }
    if resource == "daily-summary" {
        let mut groups: BTreeMap<(String, String), DailySummaryDto> = BTreeMap::new();
        for x in rows {
            let Some(date) = x.date else { continue };
            let date = date.date_naive().to_string();
            let currency = x.currency.unwrap_or_else(|| "EUR".into());
            let item = groups
                .entry((date.clone(), currency.clone()))
                .or_insert(DailySummaryDto {
                    date,
                    currency,
                    total: Decimal::ZERO,
                    count: 0,
                });
            item.total += x.amount.unwrap_or_default();
            item.count += 1;
        }
        return Ok(json(groups.into_values().rev().collect::<Vec<_>>()));
    }
    if let Some(month) = q.month {
        domain::month_bounds(&month).map_err(|e| bad(&e))?;
        rows.retain(|x| x.planning_month.as_deref() == Some(&month));
    }
    let mut days: BTreeMap<String, DailyBreakdownDto> = BTreeMap::new();
    for x in rows {
        let Some(date) = x.date else { continue };
        let day = date.date_naive().to_string();
        let entry = days
            .entry(day.clone())
            .or_insert_with(|| DailyBreakdownDto {
                date: day.clone(),
                total: Decimal::ZERO,
                count: 0,
                assignable_categories: t
                    .categories
                    .iter()
                    .filter(|c| c.dto.enabled && c.dto.month == day[..7])
                    .map(|c| CategoryRef {
                        id: c.dto.id,
                        name: c.dto.name.clone(),
                        icon: c.dto.icon.clone(),
                    })
                    .collect(),
                categories: Vec::new(),
            });
        entry.total += x.amount.unwrap_or_default();
        entry.count += 1;
        for (id, amount) in allocations(&x) {
            let category = id.and_then(|id| t.category_ref(id));
            let id = category.as_ref().map(|c| c.id);
            let index = entry
                .categories
                .iter()
                .position(|c| c.id == id)
                .unwrap_or_else(|| {
                    entry.categories.push(DailyCategoryDto {
                        id,
                        name: category
                            .as_ref()
                            .map(|c| c.name.clone())
                            .unwrap_or_else(|| "Без категории".into()),
                        icon: category
                            .as_ref()
                            .map(|c| c.icon.clone())
                            .unwrap_or_else(|| "📋".into()),
                        total: Decimal::ZERO,
                        count: 0,
                        transactions: Vec::new(),
                    });
                    entry.categories.len() - 1
                });
            let c = &mut entry.categories[index];
            c.total += amount;
            c.count += 1;
            c.transactions.push(DailyTransactionDto {
                id: x.id,
                date: x.date,
                date_kind: x.date_kind,
                booking_date: x.booking_date,
                transaction_date: x.transaction_date,
                value_date: x.value_date,
                counterparty_name: x.counterparty_name.clone(),
                description: x.description.clone(),
                amount,
                currency: x.currency.clone().unwrap_or_else(|| "EUR".into()),
                split: !x.splits.is_empty(),
            });
        }
    }
    let mut result: Vec<_> = days.into_values().rev().collect();
    for day in &mut result {
        day.categories.sort_by(|a, b| {
            a.id.is_some()
                .cmp(&b.id.is_some())
                .then(b.total.cmp(&a.total))
        });
    }
    Ok(json(result))
}

pub struct DemoBankAccount {
    pub bank_account_id: String,
    pub iban: Option<String>,
    pub name: Option<String>,
    pub currency: Option<String>,
    pub transactions: Vec<BankTransaction>,
}
pub async fn import_bank_data(
    owner: &str,
    accounts: Vec<DemoBankAccount>,
) -> Result<SyncResultDto> {
    let mut store = STORE.lock().await;
    let existing = store
        .get_mut(owner)
        .filter(|t| t.expires > Utc::now())
        .ok_or_else(inactive)?;
    let mut staged = existing.clone();
    let t = &mut staged;
    let count = accounts.len() as u32;
    let mut imported = 0;
    for incoming in accounts {
        let index = match t.accounts.iter().position(|a| {
            a.provider_id == incoming.bank_account_id
                || incoming.iban.is_some() && a.dto.iban == incoming.iban
        }) {
            Some(index) => index,
            None => {
                let id = t.id();
                t.accounts.push(Account {
                    dto: AccountDto {
                        id,
                        iban: incoming.iban.clone(),
                        name: incoming.name.clone(),
                        bank_name: incoming.name.clone(),
                        custom_name: None,
                        currency: incoming.currency.clone(),
                        monitored: true,
                        balance: Decimal::ZERO,
                    },
                    adjustment: Decimal::ZERO,
                    provider_id: incoming.bank_account_id,
                });
                t.accounts.len() - 1
            }
        };
        let account_id = t.accounts[index].dto.id;
        for raw in incoming.transactions {
            let currency = domain::bank_amount(&raw)
                .and_then(|amount| amount.currency.clone())
                .or_else(|| incoming.currency.clone());
            let matched = t.transactions.iter().position(|x| {
                x.dto.account_id == account_id
                    && (!domain::provider_ids(&x.raw).is_disjoint(&domain::provider_ids(&raw))
                        || domain::can_merge_bank_transactions(&x.raw, &raw))
            });
            if let Some(index) = matched {
                let old = t.transactions[index].dto.clone();
                let previous = &t.transactions[index].raw;
                let mut merged = if domain::can_merge_bank_transactions(previous, &raw) {
                    domain::merge_bank_transaction(previous, &raw).map_err(|e| bad(&e))?
                } else if previous.status == Some(BankStatus::Booked)
                    && raw.status == Some(BankStatus::Pending)
                {
                    previous.clone()
                } else {
                    raw.clone()
                };
                let first = old
                    .date
                    .into_iter()
                    .chain(
                        merged
                            .booking_date
                            .as_deref()
                            .and_then(domain::parse_display_date),
                    )
                    .min();
                if let Some(first) = first {
                    merged.booking_date = Some(first.to_rfc3339()).into();
                }
                let mut ids = domain::provider_ids(previous)
                    .into_iter()
                    .chain(domain::provider_ids(&raw))
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                ids.sort();
                ids.dedup();
                merged.provider_transaction_ids = ids;
                let currency = domain::bank_amount(&merged)
                    .and_then(|a| a.currency.clone())
                    .or_else(|| incoming.currency.clone());
                let mut dto = bank_dto(old.id, account_id, &merged, currency);
                dto.category_id = old.category_id;
                dto.splits = old.splits;
                dto.excluded_from_statistics = old.excluded_from_statistics;
                t.transactions[index] = Transaction { dto, raw: merged };
            } else {
                let id = t.id();
                let dto = bank_dto(id, account_id, &raw, currency);
                t.transactions.push(Transaction { dto, raw });
                imported += 1;
            }
        }
    }
    t.apply_rules()?;
    t.last_sync = Some(Utc::now());
    t.changed();
    *existing = staged;
    Ok(SyncResultDto {
        accounts: count,
        transactions_imported: imported,
    })
}
fn bank_dto(
    id: i32,
    account_id: i32,
    raw: &BankTransaction,
    currency: Option<String>,
) -> TransactionDto {
    let stored_date = raw
        .booking_date
        .as_deref()
        .and_then(domain::parse_bank_date)
        .or_else(|| {
            domain::bank_record_date(raw)
                .and_then(|d| d.and_hms_opt(0, 0, 0))
                .map(|d| d.and_utc())
        });
    let booking_date = if raw.booking_date.is_missing() {
        stored_date.map(|d| d.fixed_offset())
    } else {
        raw.booking_date
            .as_deref()
            .and_then(domain::parse_display_date)
    };
    let transaction_date = raw
        .transaction_date
        .as_deref()
        .and_then(domain::parse_display_date);
    // Match the database-backed API's stored UTC value-date preference.
    let value_date = raw
        .value_date
        .as_deref()
        .and_then(domain::parse_bank_date)
        .map(|date| date.fixed_offset());
    let (date, date_kind) = if booking_date.is_some() {
        (booking_date, Some(DateKind::Booking))
    } else if transaction_date.is_some() {
        (transaction_date, Some(DateKind::Transaction))
    } else if value_date.is_some() {
        (value_date, Some(DateKind::Value))
    } else {
        (None, None)
    };
    let amount = domain::bank_amount(raw).and_then(|a| a.amount);
    TransactionDto {
        id,
        account_id,
        category_id: None,
        category_details: None,
        splits: Vec::new(),
        date,
        date_kind,
        booking_date,
        transaction_date,
        value_date,
        planning_month: stored_date
            .or(value_date.map(|d| d.with_timezone(&Utc)))
            .map(|d| d.format("%Y-%m").to_string()),
        amount,
        amount_exact: amount.map(|v| format!("{v:.2}")),
        currency,
        direction: raw.credit_debit_indicator,
        counterparty_name: domain::bank_counterparty(raw),
        description: Some(domain::bank_text(raw)),
        category: None,
        excluded_from_statistics: false,
    }
}
