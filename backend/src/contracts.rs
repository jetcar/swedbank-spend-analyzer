//! Explicit wire contracts. Decimal values cross JSON boundaries as strings.
use chrono::{DateTime, FixedOffset, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

// Match the Python planning wire contract without changing Decimal arithmetic.
// https://serde.rs/field-attrs.html#serialize_with
fn serialize_money<S: serde::Serializer>(
    value: &Decimal,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&format!("{value:.2}"))
}
fn serialize_optional_money<S: serde::Serializer>(
    value: &Option<Decimal>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match value {
        Some(amount) => serializer.serialize_some(&format!("{amount:.2}")),
        None => serializer.serialize_none(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum BudgetPeriod {
    #[default]
    Month,
    Week,
    Day,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum Direction {
    #[serde(rename = "DBIT")]
    Debit,
    #[serde(rename = "CRDT")]
    Credit,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum ForecastMode {
    #[default]
    Budget,
    Payment,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum PaymentStatus {
    #[default]
    Auto,
    Open,
    Closed,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum DateKind {
    Booking,
    Transaction,
    Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct AccountDto {
    pub id: i32,
    pub iban: Option<String>,
    pub name: Option<String>,
    pub bank_name: Option<String>,
    pub custom_name: Option<String>,
    pub currency: Option<String>,
    pub monitored: bool,
    #[ts(type = "string")]
    pub balance: Decimal,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct CategoryRef {
    pub id: i32,
    pub name: String,
    pub icon: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SplitDto {
    pub category_id: i32,
    #[ts(type = "string")]
    pub amount: Decimal,
    pub category: Option<CategoryRef>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct TransactionDto {
    pub id: i32,
    pub account_id: i32,
    pub category_id: Option<i32>,
    pub category_details: Option<CategoryRef>,
    pub splits: Vec<SplitDto>,
    pub date: Option<DateTime<FixedOffset>>,
    pub date_kind: Option<DateKind>,
    pub booking_date: Option<DateTime<FixedOffset>>,
    pub transaction_date: Option<DateTime<FixedOffset>>,
    pub value_date: Option<DateTime<FixedOffset>>,
    pub planning_month: Option<String>,
    #[ts(type = "string | null")]
    pub amount: Option<Decimal>,
    pub amount_exact: Option<String>,
    pub currency: Option<String>,
    pub direction: Option<Direction>,
    pub counterparty_name: Option<String>,
    pub description: Option<String>,
    pub category: Option<String>,
    pub excluded_from_statistics: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ExpenseDto {
    pub id: i32,
    pub account_id: i32,
    pub excluded_from_statistics: bool,
    pub date: Option<DateTime<FixedOffset>>,
    pub date_kind: Option<DateKind>,
    pub booking_date: Option<DateTime<FixedOffset>>,
    pub transaction_date: Option<DateTime<FixedOffset>>,
    pub value_date: Option<DateTime<FixedOffset>>,
    #[ts(type = "string | null")]
    pub amount: Option<Decimal>,
    pub currency: Option<String>,
    pub counterparty_name: Option<String>,
    pub description: Option<String>,
    pub category_id: Option<i32>,
    pub splits: Vec<SplitLine>,
    pub category: Option<CategoryRef>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct CategoryDto {
    pub id: i32,
    pub name: String,
    pub icon: String,
    pub month: String,
    #[ts(type = "string")]
    pub budget: Decimal,
    pub budget_period: BudgetPeriod,
    #[ts(type = "string")]
    pub monthly_budget: Decimal,
    #[ts(type = "string")]
    pub available_budget: Decimal,
    pub enabled: bool,
    #[ts(type = "string")]
    pub spent: Decimal,
    #[ts(type = "string")]
    pub earned: Decimal,
    pub currency: String,
    pub forecast_mode: ForecastMode,
    pub payment_status: PaymentStatus,
    pub use_previous_month_items: bool,
    pub auto_keywords: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PreviousMonthItemDto {
    pub id: i32,
    pub title: String,
    #[ts(type = "string")]
    #[serde(serialize_with = "serialize_money")]
    pub amount: Decimal,
    pub currency: String,
    pub date: Option<String>,
    pub matched: bool,
    pub included: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PlanCategoryDto {
    pub id: i32,
    pub name: String,
    pub icon: String,
    #[ts(type = "string")]
    #[serde(serialize_with = "serialize_money")]
    pub budget: Decimal,
    pub budget_period: BudgetPeriod,
    #[ts(type = "string")]
    #[serde(serialize_with = "serialize_money")]
    pub monthly_budget: Decimal,
    #[ts(type = "string")]
    #[serde(serialize_with = "serialize_money")]
    pub available_budget: Decimal,
    #[ts(type = "string")]
    #[serde(serialize_with = "serialize_money")]
    pub forecast_budget: Decimal,
    pub currency: String,
    pub forecast_mode: ForecastMode,
    pub payment_status: PaymentStatus,
    pub use_previous_month_items: bool,
    pub excluded_previous_item_ids: Vec<i32>,
    pub enabled: bool,
    #[ts(type = "string")]
    #[serde(serialize_with = "serialize_money")]
    pub actual: Decimal,
    #[ts(type = "string")]
    #[serde(serialize_with = "serialize_money")]
    pub remaining: Decimal,
    pub previous_month_items: Vec<PreviousMonthItemDto>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PlanItemDto {
    pub id: i32,
    pub name: String,
    pub month: String,
    pub direction: Direction,
    #[ts(type = "string")]
    #[serde(serialize_with = "serialize_money")]
    pub amount: Decimal,
    pub currency: String,
    pub payment_status: PaymentStatus,
    pub transaction_ids: Vec<i32>,
    #[ts(type = "string")]
    #[serde(serialize_with = "serialize_money")]
    pub actual: Decimal,
    #[ts(type = "string")]
    #[serde(serialize_with = "serialize_money")]
    pub remaining: Decimal,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PlanTotalsDto {
    pub currency: Option<String>,
    #[ts(type = "string")]
    #[serde(serialize_with = "serialize_money")]
    pub balance: Decimal,
    #[ts(type = "string")]
    #[serde(serialize_with = "serialize_money")]
    pub expected_income: Decimal,
    #[ts(type = "string")]
    #[serde(serialize_with = "serialize_money")]
    pub expected_expense: Decimal,
    #[ts(type = "string | null")]
    #[serde(serialize_with = "serialize_optional_money")]
    pub closing_balance: Option<Decimal>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PlanDto {
    pub month: String,
    pub is_current_month: bool,
    pub totals: Vec<PlanTotalsDto>,
    pub categories: Vec<PlanCategoryDto>,
    pub items: Vec<PlanItemDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct NewCategory {
    pub name: String,
    #[serde(default = "default_icon")]
    pub icon: String,
    pub month: String,
    #[serde(default)]
    #[ts(type = "string")]
    pub budget: Decimal,
    #[serde(default)]
    pub budget_period: BudgetPeriod,
}
fn default_icon() -> String {
    "🏷️".into()
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct CategorySettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[ts(as = "Option<String>")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget: Option<Decimal>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget_period: Option<BudgetPeriod>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forecast_mode: Option<ForecastMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payment_status: Option<PaymentStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub use_previous_month_items: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub excluded_previous_item_ids: Option<Vec<i32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_keywords: Option<Vec<String>>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct CategoryAssignment {
    pub category_id: Option<i32>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct TransactionStatisticsSettings {
    pub excluded_from_statistics: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct AccountBalanceSettings {
    #[ts(type = "string")]
    pub balance: Decimal,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct AccountCurrencySettings {
    pub currency: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct AccountNameSettings {
    pub name: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SplitLine {
    pub category_id: i32,
    #[ts(type = "string")]
    pub amount: Decimal,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ExpenseSplitAssignment {
    pub splits: Vec<SplitLine>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct NewPlanItem {
    pub name: String,
    pub month: String,
    pub direction: Direction,
    #[ts(type = "string")]
    pub amount: Decimal,
    pub currency: String,
    #[serde(default)]
    pub payment_status: PaymentStatus,
    #[serde(default)]
    pub transaction_ids: Vec<i32>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct PlanItemSettings {
    #[serde(
        default,
        deserialize_with = "non_null_patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub name: Option<String>,
    #[serde(
        default,
        deserialize_with = "non_null_patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub direction: Option<Direction>,
    #[ts(as = "Option<String>")]
    #[serde(
        default,
        deserialize_with = "non_null_patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub amount: Option<Decimal>,
    #[serde(
        default,
        deserialize_with = "non_null_patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub currency: Option<String>,
    #[serde(
        default,
        deserialize_with = "non_null_patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub payment_status: Option<PaymentStatus>,
    #[serde(
        default,
        deserialize_with = "non_null_patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub transaction_ids: Option<Vec<i32>>,
}

fn non_null_patch<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct DeletedDto {
    pub id: i32,
    pub deleted: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct AssignmentDto {
    pub id: i32,
    pub category_id: Option<i32>,
    pub auto_assigned: u32,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SplitAssignmentDto {
    pub id: i32,
    pub splits: Vec<SplitLine>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct StatisticsDto {
    pub id: i32,
    pub excluded_from_statistics: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SyncStatusDto {
    pub last_success_at: Option<DateTime<Utc>>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SyncResultDto {
    pub accounts: u32,
    pub transactions_imported: u32,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct UrlDto {
    pub url: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ErrorDto {
    pub detail: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SummaryDto {
    pub name: String,
    pub currency: String,
    #[ts(type = "string")]
    pub total: Decimal,
    pub count: u32,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct DailySummaryDto {
    pub date: String,
    pub currency: String,
    #[ts(type = "string")]
    pub total: Decimal,
    pub count: u32,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct DailyTransactionDto {
    pub id: i32,
    pub date: Option<DateTime<FixedOffset>>,
    pub date_kind: Option<DateKind>,
    pub booking_date: Option<DateTime<FixedOffset>>,
    pub transaction_date: Option<DateTime<FixedOffset>>,
    pub value_date: Option<DateTime<FixedOffset>>,
    pub counterparty_name: Option<String>,
    pub description: Option<String>,
    #[ts(type = "string")]
    pub amount: Decimal,
    pub currency: String,
    pub split: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct DailyCategoryDto {
    pub id: Option<i32>,
    pub name: String,
    pub icon: String,
    #[ts(type = "string")]
    pub total: Decimal,
    pub count: u32,
    pub transactions: Vec<DailyTransactionDto>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct DailyBreakdownDto {
    pub date: String,
    #[ts(type = "string")]
    pub total: Decimal,
    pub count: u32,
    pub assignable_categories: Vec<CategoryRef>,
    pub categories: Vec<DailyCategoryDto>,
}

// Provider schemas deliberately ignore additional provider fields, never retaining
// an untyped JSON object. Unknown status variants fail explicitly at the boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BankStatus {
    #[serde(rename = "PDNG")]
    Pending,
    #[serde(rename = "BOOK", alias = "BOOKED")]
    Booked,
    #[serde(rename = "INFO")]
    Information,
    #[serde(rename = "RJCT")]
    Rejected,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BankParty {
    pub name: Option<String>,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BankAccountIdentification {
    pub iban: Option<String>,
    pub identification: Option<String>,
    pub scheme_name: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum BankAccountId {
    Identification(BankAccountIdentification),
    Reference(String),
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BankAmount {
    pub amount: Option<Decimal>,
    pub currency: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Remittance {
    Lines(Vec<String>),
    Text(String),
}
impl Remittance {
    pub fn text(&self) -> String {
        match self {
            Self::Lines(lines) => lines.join(" "),
            Self::Text(text) => text.clone(),
        }
    }
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ProviderDate {
    #[default]
    #[serde(skip)]
    Missing,
    Present(Option<String>),
}
impl ProviderDate {
    pub fn is_missing(&self) -> bool {
        matches!(self, Self::Missing)
    }
    pub fn as_deref(&self) -> Option<&str> {
        match self {
            Self::Present(Some(value)) => Some(value),
            _ => None,
        }
    }
    pub fn iter(&self) -> std::option::IntoIter<&String> {
        match self {
            Self::Present(Some(value)) => Some(value),
            _ => None,
        }
        .into_iter()
    }
}
impl From<Option<String>> for ProviderDate {
    fn from(value: Option<String>) -> Self {
        Self::Present(value)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BankTransaction {
    pub additional_information: Option<Remittance>,
    #[serde(default, rename = "_card_authorization_merged")]
    pub card_authorization_merged: bool,
    pub entry_reference: Option<String>,
    pub transaction_id: Option<String>,
    pub transaction_amount: Option<BankAmount>,
    pub amount: Option<BankAmount>,
    pub credit_debit_indicator: Option<Direction>,
    pub status: Option<BankStatus>,
    #[serde(default, skip_serializing_if = "ProviderDate::is_missing")]
    pub booking_date: ProviderDate,
    pub transaction_date: Option<String>,
    pub value_date: Option<String>,
    pub remittance_information: Option<Remittance>,
    pub creditor: Option<BankParty>,
    pub debtor: Option<BankParty>,
    pub creditor_account: Option<BankAccountIdentification>,
    pub debtor_account: Option<BankAccountIdentification>,
    #[serde(default, rename = "_provider_transaction_ids")]
    pub provider_transaction_ids: Vec<String>,
    #[serde(default, rename = "_provider_booking_dates")]
    pub provider_booking_dates: Vec<String>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BankAccount {
    pub uid: Option<String>,
    #[serde(alias = "accountId")]
    pub account_id: Option<BankAccountId>,
    pub identification_hash: Option<String>,
    pub name: Option<String>,
    pub currency: Option<String>,
    #[serde(default, deserialize_with = "nullable_test_data")]
    pub test_data: bool,
}
fn nullable_test_data<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    Ok(Option::<bool>::deserialize(deserializer)?.unwrap_or(false))
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum BankSessionAccount {
    Account(BankAccount),
    Reference(String),
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BankAccess {
    pub valid_until: Option<DateTime<Utc>>,
    pub balances: Option<bool>,
    pub transactions: Option<bool>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BankSessionData {
    pub session_id: String,
    pub access: Option<BankAccess>,
    #[serde(default)]
    pub accounts: Vec<BankSessionAccount>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BankTransactionPage {
    pub transactions: Vec<BankTransaction>,
    pub continuation_key: Option<String>,
}
