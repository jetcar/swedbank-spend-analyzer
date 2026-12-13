//! Pure financial rules; no I/O and no floating point arithmetic.
use crate::contracts::*;
use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, NaiveDateTime, Utc};
use rust_decimal::{Decimal, RoundingStrategy};
use std::collections::BTreeSet;

pub fn money(value: Decimal) -> Decimal {
    value.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}
pub fn month_bounds(month: &str) -> Result<(NaiveDate, NaiveDate), String> {
    let bytes = month.as_bytes();
    if bytes.len() != 7
        || bytes[4] != b'-'
        || !bytes[..4]
            .iter()
            .chain(bytes[5..].iter())
            .all(u8::is_ascii_digit)
    {
        return Err("Invalid month; expected YYYY-MM".into());
    }
    let year: i32 = month[..4].parse().map_err(|_| "Invalid year")?;
    let number: u32 = month[5..].parse().map_err(|_| "Invalid month")?;
    if !(1..=9999).contains(&year) || (year == 9999 && number == 12) {
        return Err("Invalid month".into());
    }
    let start = NaiveDate::from_ymd_opt(year, number, 1).ok_or("Invalid month")?;
    let end = if number == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(year, number + 1, 1)
    }
    .ok_or("Invalid month")?;
    Ok((start, end))
}
pub fn effective_monthly_budget(
    amount: Decimal,
    period: BudgetPeriod,
    month: &str,
) -> Result<Decimal, String> {
    let (start, end) = month_bounds(month)?;
    let days = Decimal::from((end - start).num_days());
    Ok(money(match period {
        BudgetPeriod::Month => amount,
        BudgetPeriod::Week => amount * days / Decimal::from(7),
        BudgetPeriod::Day => amount * days,
    }))
}
pub fn effective_available_budget(
    amount: Decimal,
    period: BudgetPeriod,
    month: &str,
    today: NaiveDate,
) -> Result<Decimal, String> {
    let monthly = effective_monthly_budget(amount, period, month)?;
    let (start, end) = month_bounds(month)?;
    if period == BudgetPeriod::Month || today >= end {
        return Ok(monthly);
    }
    if today < start {
        return Ok(Decimal::ZERO);
    }
    let elapsed = Decimal::from(today.day());
    Ok(money(match period {
        BudgetPeriod::Day => amount * elapsed,
        BudgetPeriod::Week => amount * elapsed / Decimal::from(7),
        BudgetPeriod::Month => amount,
    }))
}
pub fn remaining(
    amount: Decimal,
    actual: Decimal,
    status: PaymentStatus,
    mode: ForecastMode,
) -> Decimal {
    if mode == ForecastMode::Payment
        && (status == PaymentStatus::Closed
            || (status == PaymentStatus::Auto && actual > Decimal::ZERO))
    {
        return Decimal::ZERO;
    }
    (amount.abs() - actual).max(Decimal::ZERO)
}
#[derive(Debug, Clone)]
pub struct PreviousExpenseCandidate {
    pub id: i32,
    pub title: String,
    pub match_key: String,
    pub amount: Decimal,
    pub currency: String,
    pub date: Option<String>,
}
#[derive(Debug, Clone)]
pub struct CurrentExpenseCandidate {
    pub match_key: String,
    pub amount: Decimal,
}
pub fn expense_match_key(counterparty: Option<&str>, description: Option<&str>) -> String {
    static CARD_PREFIX: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"(?i)^(?:intressivaba kuni \d{2}\.\d{2}\.\d{4};\s*)?(?:ost\s+|sularaha\s+)?[0-9]{6}\*{4,}[0-9]{4}\s+\d{2}\.\d{2}\.\d{2}\s+(?:\d{2}:\d{2}\s+(?:[0-9.]+\s+[A-Z]{3}\s+(?:\([^)]+\)\s+)?)?)?",
        )
        .expect("constant card prefix pattern")
    });
    static INVOICE_NUM: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)\b(arve|invoice)(?:\s+(?:nr\.?|number))?\s*#?\s*\d+\b")
            .expect("constant invoice number pattern")
    });
    let raw = counterparty
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| description.map(str::trim).filter(|s| !s.is_empty()))
        .unwrap_or_default();
    let stripped = CARD_PREFIX.replace(raw, "");
    let normalized = INVOICE_NUM.replace_all(&stripped, "$1");
    normalized
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
pub fn match_previous_month_items(
    previous: Vec<PreviousExpenseCandidate>,
    current: &[CurrentExpenseCandidate],
    excluded_ids: &[i32],
) -> Vec<PreviousMonthItemDto> {
    let excluded: BTreeSet<i32> = excluded_ids.iter().copied().collect();
    let mut used = vec![false; current.len()];
    let mut matched = vec![false; previous.len()];
    for (idx, prev) in previous.iter().enumerate() {
        if excluded.contains(&prev.id) || prev.match_key.is_empty() {
            continue;
        }
        if let Some((c_idx, _)) = current
            .iter()
            .enumerate()
            .filter(|(c_idx, cur)| !used[*c_idx] && cur.match_key == prev.match_key)
            .min_by_key(|(_, cur)| (cur.amount != prev.amount, (cur.amount - prev.amount).abs()))
        {
            used[c_idx] = true;
            matched[idx] = true;
        }
    }
    for (idx, prev) in previous.iter().enumerate() {
        if excluded.contains(&prev.id) || matched[idx] {
            continue;
        }
        if let Some((c_idx, _)) = current
            .iter()
            .enumerate()
            .find(|(c_idx, cur)| !used[*c_idx] && cur.amount == prev.amount)
        {
            used[c_idx] = true;
            matched[idx] = true;
        }
    }
    previous
        .into_iter()
        .zip(matched)
        .map(|(prev, is_matched)| {
            let included = !excluded.contains(&prev.id);
            PreviousMonthItemDto {
                id: prev.id,
                title: prev.title,
                amount: prev.amount,
                currency: prev.currency,
                date: prev.date,
                matched: is_matched,
                included,
            }
        })
        .collect()
}
pub fn recurring_forecast_target(
    monthly: Decimal,
    available: Decimal,
    actual: Decimal,
    period: BudgetPeriod,
) -> Decimal {
    match period {
        BudgetPeriod::Month => monthly,
        BudgetPeriod::Day | BudgetPeriod::Week => {
            monthly.abs() + (actual - available.abs()).max(Decimal::ZERO)
        }
    }
}
pub fn signed_amount(amount: Decimal, direction: Direction) -> Decimal {
    match direction {
        Direction::Credit => amount.abs(),
        Direction::Debit => -amount.abs(),
    }
}
pub fn validate_money(amount: Decimal) -> Result<(), String> {
    if amount.scale() > 2 || amount.abs() >= Decimal::from(10_000_000_000_000_000_i64) {
        return Err("Money must have at most 18 digits and two decimal places".into());
    }
    Ok(())
}
pub fn validate_currency(currency: &str) -> Result<(), String> {
    if currency.len() == 3 && currency.bytes().all(|c| c.is_ascii_uppercase()) {
        Ok(())
    } else {
        Err("Currency must contain three uppercase letters".into())
    }
}
pub fn validate_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() || name.trim().chars().count() > 100 {
        Err("Name must contain 1 to 100 characters".into())
    } else {
        Ok(())
    }
}
pub fn validate_transaction_ids(ids: &[i32]) -> Result<(), String> {
    if ids.iter().any(|id| *id <= 0) || ids.iter().collect::<BTreeSet<_>>().len() != ids.len() {
        Err("Transaction IDs must be positive and unique".into())
    } else {
        Ok(())
    }
}
pub fn normalize_keywords(keywords: &[String]) -> Result<Vec<String>, String> {
    if keywords.len() > 50 {
        return Err("At most 50 keywords are allowed".into());
    }
    let mut result = Vec::new();
    let mut seen = BTreeSet::new();
    for keyword in keywords {
        let value = keyword.split_whitespace().collect::<Vec<_>>().join(" ");
        validate_name(&value)?;
        if seen.insert(value.to_lowercase()) {
            result.push(value);
        }
    }
    Ok(result)
}
pub fn validate_splits(total: Decimal, splits: &[SplitLine]) -> Result<(), String> {
    if splits.len() < 2 {
        return Err("At least two splits are required".into());
    }
    let mut ids = BTreeSet::new();
    let mut sum = Decimal::ZERO;
    for split in splits {
        validate_money(split.amount)?;
        if split.amount <= Decimal::ZERO || split.category_id <= 0 || !ids.insert(split.category_id)
        {
            return Err("Split amounts must be positive and categories unique".into());
        }
        sum += split.amount;
    }
    if sum != total {
        return Err("Split amounts must exactly equal the transaction amount".into());
    }
    Ok(())
}

pub fn parse_bank_date(value: &str) -> Option<DateTime<Utc>> {
    parse_display_date(value).map(|value| value.with_timezone(&Utc))
}
// Display preserves the provider's offset; storage and planning still use UTC.
// https://docs.rs/chrono/0.4.45/chrono/struct.DateTime.html#method.fixed_offset
pub fn parse_display_date(value: &str) -> Option<DateTime<FixedOffset>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .or_else(|| {
            NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S%.f")
                .ok()
                .map(|value| value.and_utc().fixed_offset())
        })
        .or_else(|| {
            NaiveDate::parse_from_str(value, "%Y-%m-%d")
                .ok()
                .and_then(|date| date.and_hms_opt(0, 0, 0))
                .map(|date| date.and_utc().fixed_offset())
        })
}
pub fn bank_amount(transaction: &BankTransaction) -> Option<&BankAmount> {
    transaction
        .transaction_amount
        .as_ref()
        .or(transaction.amount.as_ref())
}
pub fn bank_text(transaction: &BankTransaction) -> String {
    transaction
        .remittance_information
        .as_ref()
        .or(transaction.additional_information.as_ref())
        .map(Remittance::text)
        .unwrap_or_default()
}
pub fn bank_card(transaction: &BankTransaction) -> Option<String> {
    static CARD: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?:^|[^0-9])([0-9]{6}\*{4,}[0-9]{4})(?:$|[^0-9])")
            .expect("constant card pattern")
    });
    CARD.captures(&bank_text(transaction))
        .map(|capture| capture[1].to_owned())
}
pub fn bank_record_date(transaction: &BankTransaction) -> Option<NaiveDate> {
    for value in [
        transaction.booking_date.as_deref(),
        transaction.value_date.as_deref(),
        transaction.transaction_date.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        if let Some(date) = parse_bank_date(value) {
            return Some(date.date_naive());
        }
    }
    static DATE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?:^|[^0-9])([0-9]{2}\.[0-9]{2}\.[0-9]{2})(?:$|[^0-9])")
            .expect("constant date pattern")
    });
    DATE.captures(&bank_text(transaction))
        .and_then(|capture| NaiveDate::parse_from_str(&capture[1], "%d.%m.%y").ok())
}
pub fn bank_counterparty(transaction: &BankTransaction) -> Option<String> {
    let party = match transaction.credit_debit_indicator? {
        Direction::Debit => transaction.creditor.as_ref(),
        Direction::Credit => transaction.debtor.as_ref(),
    }?;
    party
        .name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}
pub fn provider_ids(transaction: &BankTransaction) -> BTreeSet<&str> {
    transaction
        .provider_transaction_ids
        .iter()
        .map(String::as_str)
        .chain(transaction.entry_reference.as_deref())
        .chain(transaction.transaction_id.as_deref())
        .filter(|id| !id.is_empty())
        .collect()
}
pub fn is_card_authorization(transaction: &BankTransaction) -> bool {
    static TIME: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"[0-9]{2}:[0-9]{2}").expect("constant time pattern")
    });
    transaction.status == Some(BankStatus::Pending)
        && TIME.is_match(&bank_text(transaction))
        && !bank_text(transaction)
            .to_lowercase()
            .contains("intressivaba kuni")
}
pub fn is_card_settlement(transaction: &BankTransaction) -> bool {
    transaction.status == Some(BankStatus::Booked)
        || bank_text(transaction)
            .to_lowercase()
            .contains("intressivaba kuni")
        || (transaction.status == Some(BankStatus::Pending) && !is_card_authorization(transaction))
}
/// Same provider ID is idempotent. Otherwise only a pending/settled pair with
/// equal card, amount, currency and direction inside 21 days can match.
pub fn can_merge_bank_transactions(first: &BankTransaction, second: &BankTransaction) -> bool {
    // Legacy rows may carry a hash of the old provider JSON shape. Typed equality
    // keeps an identical identifier-free record idempotent across that migration.
    if provider_ids(first).is_empty() && provider_ids(second).is_empty() && first == second {
        return true;
    }
    let Some(a) = bank_amount(first) else {
        return false;
    };
    let Some(b) = bank_amount(second) else {
        return false;
    };
    if a.amount.is_none()
        || a.amount != b.amount
        || a.currency != b.currency
        || first.credit_debit_indicator != second.credit_debit_indicator
    {
        return false;
    }
    if !provider_ids(first).is_disjoint(&provider_ids(second)) {
        return true;
    }
    if (first.card_authorization_merged && is_card_authorization(second))
        || (second.card_authorization_merged && is_card_authorization(first))
    {
        return false;
    }
    let same_text = bank_text(first)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        == bank_text(second)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
    if bank_card(first).is_some() && bank_card(first) == bank_card(second) && same_text {
        if first.status == Some(BankStatus::Pending) && second.status == Some(BankStatus::Pending) {
            return true;
        }
        if first.status == Some(BankStatus::Booked)
            && second.status == Some(BankStatus::Booked)
            && first.transaction_date.is_some()
            && first.transaction_date == second.transaction_date
            && first.provider_transaction_ids.is_empty()
            && second.provider_transaction_ids.is_empty()
            && let (Some(a), Some(b), Some(t)) = (
                first.booking_date.as_deref().and_then(parse_bank_date),
                second.booking_date.as_deref().and_then(parse_bank_date),
                first.transaction_date.as_deref().and_then(parse_bank_date),
            )
        {
            return a > t && b > t && a != b;
        }
    }
    let (pending, booked) = if is_card_authorization(first) && is_card_settlement(second) {
        (first, second)
    } else if is_card_authorization(second) && is_card_settlement(first) {
        (second, first)
    } else {
        match (first.status, second.status) {
            (Some(BankStatus::Pending), Some(BankStatus::Booked)) => (first, second),
            (Some(BankStatus::Booked), Some(BankStatus::Pending)) => (second, first),
            _ => return false,
        }
    };
    if let (Some(a), Some(b)) = (bank_card(pending), bank_card(booked))
        && a != b
    {
        return false;
    }
    let (Some(early), Some(late)) = (bank_record_date(pending), bank_record_date(booked)) else {
        return false;
    };
    let max_days = if bank_text(pending)
        .to_lowercase()
        .contains("intressivaba kuni")
    {
        45
    } else {
        21
    };
    (0..=max_days).contains(&(late - early).num_days())
}
/// Keep first observation date while enriching its provider identity and status.
/// Account/category/split linkage lives on the unchanged database row.
pub fn merge_bank_transaction(
    first: &BankTransaction,
    incoming: &BankTransaction,
) -> Result<BankTransaction, String> {
    if !can_merge_bank_transactions(first, incoming) {
        return Err("Transactions do not form a matching authorization/settlement pair".into());
    }
    let mut merged = if first.status == Some(BankStatus::Booked)
        && incoming.status == Some(BankStatus::Pending)
    {
        first.clone()
    } else {
        incoming.clone()
    };
    merged.card_authorization_merged = first.card_authorization_merged
        || incoming.card_authorization_merged
        || (is_card_authorization(first) && is_card_settlement(incoming))
        || (is_card_authorization(incoming) && is_card_settlement(first));
    if !provider_ids(first).is_disjoint(&provider_ids(incoming)) {
        // Same provider event: booking and value are independent dates.
        merged.booking_date = first.booking_date.clone();
        merged.value_date = first.value_date.clone();
    } else {
        let repeated_booked =
            first.status == Some(BankStatus::Booked) && incoming.status == Some(BankStatus::Booked);
        let earliest = [
            first
                .booking_date
                .as_deref()
                .or(first.value_date.as_deref())
                .or(first.transaction_date.as_deref()),
            first.value_date.as_deref(),
            incoming
                .booking_date
                .as_deref()
                .or(incoming.transaction_date.as_deref()),
            incoming.value_date.as_deref(),
            first
                .transaction_date
                .as_deref()
                .filter(|_| repeated_booked),
            incoming
                .transaction_date
                .as_deref()
                .filter(|_| repeated_booked),
        ]
        .into_iter()
        .flatten()
        .filter_map(parse_bank_date)
        .min();
        if let Some(earliest) = earliest {
            merged.booking_date = Some(earliest.date_naive().to_string()).into();
            merged.value_date = Some(earliest.date_naive().to_string());
        }
    }
    if first.transaction_date.is_some() {
        merged.transaction_date = first.transaction_date.clone();
    }
    merged.provider_transaction_ids = provider_ids(first)
        .union(&provider_ids(incoming))
        .map(|id| (*id).to_owned())
        .collect();
    merged.provider_booking_dates = first
        .provider_booking_dates
        .iter()
        .chain(incoming.provider_booking_dates.iter())
        .chain(first.booking_date.iter())
        .chain(incoming.booking_date.iter())
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    Ok(merged)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn d(value: &str) -> Decimal {
        value.parse().unwrap()
    }
    #[test]
    fn provider_dates_preserve_missing_versus_explicit_null() {
        let missing: BankTransaction = serde_json::from_str("{}").unwrap();
        let null: BankTransaction = serde_json::from_str(r#"{"booking_date":null}"#).unwrap();
        assert!(missing.booking_date.is_missing());
        assert!(!null.booking_date.is_missing());
        let absent = serde_json::to_string(&missing).unwrap();
        assert!(!absent.contains("\"booking_date\":"));
        assert!(
            serde_json::to_string(&null)
                .unwrap()
                .contains("\"booking_date\":null")
        );
    }
    #[test]
    fn plan_patches_allow_omission_but_reject_null() {
        assert!(serde_json::from_str::<PlanItemSettings>("{}").is_ok());
        assert!(serde_json::from_str::<PlanItemSettings>(r#"{"amount":null}"#).is_err());
        assert_eq!(
            serde_json::to_string(&PlanItemSettings::default()).unwrap(),
            "{}"
        );
    }
    #[test]
    fn budgets_follow_leap_year_and_round_half_up() {
        assert_eq!(
            effective_monthly_budget(d("40"), BudgetPeriod::Day, "2024-02").unwrap(),
            d("1160")
        );
        assert_eq!(
            effective_monthly_budget(d("10"), BudgetPeriod::Week, "2026-02").unwrap(),
            d("40")
        );
        assert_eq!(
            effective_monthly_budget(d("1"), BudgetPeriod::Week, "2026-01").unwrap(),
            d("4.43")
        );
        assert!(month_bounds("2026-13").is_err());
        assert!(month_bounds("2026-1").is_err());
    }
    #[test]
    fn display_dates_preserve_offset_while_stored_dates_use_utc() {
        let value = "2098-06-01T00:30:00+02:00";
        assert_eq!(parse_display_date(value).unwrap().to_rfc3339(), value);
        assert_eq!(
            parse_bank_date(value)
                .unwrap()
                .format("%Y-%m-%d")
                .to_string(),
            "2098-05-31"
        );
        for value in ["2098-06-01", "2098-06-01T00:30:00", "2098-06-01T00:30:00Z"] {
            assert_eq!(
                parse_display_date(value)
                    .unwrap()
                    .offset()
                    .local_minus_utc(),
                0
            );
        }
        assert!(parse_display_date("not-a-date").is_none());
    }
    #[test]
    fn allowance_uses_current_day_past_and_future() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 17).unwrap();
        assert_eq!(
            effective_available_budget(d("40"), BudgetPeriod::Day, "2026-11", today).unwrap(),
            d("680")
        );
        assert_eq!(
            effective_available_budget(d("70"), BudgetPeriod::Week, "2026-11", today).unwrap(),
            d("170")
        );
        assert_eq!(
            effective_available_budget(d("40"), BudgetPeriod::Day, "2026-12", today).unwrap(),
            d("0")
        );
        assert_eq!(
            effective_available_budget(d("40"), BudgetPeriod::Day, "2026-10", today).unwrap(),
            d("1240")
        );
    }
    #[test]
    fn overspending_increases_forecast_but_savings_do_not_reduce_allowance() {
        let target = recurring_forecast_target(d("1260"), d("714"), d("933"), BudgetPeriod::Day);
        assert_eq!(target, d("1479"));
        assert_eq!(
            remaining(target, d("933"), PaymentStatus::Auto, ForecastMode::Budget),
            d("546")
        );
        assert_eq!(
            recurring_forecast_target(d("1260"), d("714"), d("600"), BudgetPeriod::Week),
            d("1260")
        );
        assert_eq!(
            remaining(d("100"), d("1"), PaymentStatus::Auto, ForecastMode::Payment),
            d("0")
        );
    }
    #[test]
    fn exact_split_and_validation() {
        let lines = vec![
            SplitLine {
                category_id: 1,
                amount: d("0.10"),
            },
            SplitLine {
                category_id: 2,
                amount: d("0.20"),
            },
        ];
        assert!(validate_splits(d("0.30"), &lines).is_ok());
        assert!(validate_splits(d("0.31"), &lines).is_err());
        assert!(validate_money(d("0.001")).is_err());
        assert!(validate_currency("eur").is_err());
        assert!(
            serde_json::from_str::<TransactionStatisticsSettings>(
                r#"{"excluded_from_statistics":"false"}"#
            )
            .is_err()
        );
    }
    fn transaction(status: BankStatus, date: &str, id: &str) -> BankTransaction {
        BankTransaction {
            transaction_id: Some(id.into()),
            status: Some(status),
            booking_date: Some(date.into()).into(),
            transaction_amount: Some(BankAmount {
                amount: Some(d("12.34")),
                currency: Some("EUR".into()),
            }),
            credit_debit_indicator: Some(Direction::Debit),
            remittance_information: Some(Remittance::Text("547025******6630 SHOP".into())),
            ..Default::default()
        }
    }
    #[test]
    fn provider_nullable_amounts_and_test_flag_remain_typed() {
        for json in [
            r#"{"transaction_amount":{}}"#,
            r#"{"transaction_amount":{"amount":null,"currency":"EUR"}}"#,
        ] {
            let raw: BankTransaction = serde_json::from_str(json).unwrap();
            assert_eq!(bank_amount(&raw).unwrap().amount, None);
        }
        let account: crate::contracts::BankAccount =
            serde_json::from_str(r#"{"test_data":null}"#).unwrap();
        assert!(!account.test_data);
        assert!(
            serde_json::from_str::<crate::contracts::BankAccount>(r#"{"test_data":"false"}"#)
                .is_err()
        );
        assert!(
            serde_json::from_str::<BankTransaction>(
                r#"{"transaction_amount":{"amount":"not-money"}}"#
            )
            .is_err()
        );
    }
    #[test]
    fn settlement_preserves_first_date_and_does_not_double_balance() {
        let first = transaction(BankStatus::Pending, "2026-11-08", "pending");
        let booked = transaction(BankStatus::Booked, "2026-11-29", "booked");
        let merged = merge_bank_transaction(&first, &booked).unwrap();
        assert_eq!(bank_record_date(&merged), bank_record_date(&first));
        assert_eq!(merged.status, Some(BankStatus::Booked));
        assert_eq!(
            signed_amount(
                bank_amount(&merged).unwrap().amount.unwrap(),
                Direction::Debit
            ),
            signed_amount(
                bank_amount(&first).unwrap().amount.unwrap(),
                Direction::Debit
            )
        );
        assert!(can_merge_bank_transactions(&merged, &booked));
    }
    #[test]
    fn raw_merge_preserves_independent_dates_and_pending_observation() {
        let mut booked = transaction(BankStatus::Booked, "2026-12-01", "ordinary");
        booked.value_date = Some("2026-11-30".into());
        booked.transaction_date = Some("2026-11-30".into());
        let replay = merge_bank_transaction(&booked, &booked).unwrap();
        assert_eq!(replay.booking_date, booked.booking_date);
        assert_eq!(replay.value_date, booked.value_date);
        let mut pending = transaction(BankStatus::Pending, "2026-11-08", "pending");
        pending.transaction_date = Some("2026-11-06".into());
        let mut booked = transaction(BankStatus::Booked, "2026-11-10", "booked");
        booked.transaction_date = pending.transaction_date.clone();
        let merged = merge_bank_transaction(&pending, &booked).unwrap();
        assert_eq!(merged.booking_date.as_deref(), Some("2026-11-08"));
        assert_eq!(merged.value_date.as_deref(), Some("2026-11-08"));
    }
    #[test]
    fn never_merge_two_settlements_wrong_currency_or_outside_window() {
        let first = transaction(BankStatus::Pending, "2026-11-08", "pending");
        let mut booked = transaction(BankStatus::Booked, "2026-11-30", "booked");
        assert!(!can_merge_bank_transactions(&first, &booked));
        booked.booking_date = Some("2026-11-09".into()).into();
        booked.transaction_amount.as_mut().unwrap().currency = Some("USD".into());
        assert!(!can_merge_bank_transactions(&first, &booked));
        let a = transaction(BankStatus::Booked, "2026-11-08", "a");
        let b = transaction(BankStatus::Booked, "2026-11-09", "b");
        assert!(!can_merge_bank_transactions(&a, &b));
    }
    #[test]
    fn decimal_json_is_exact_string() {
        let account = AccountBalanceSettings {
            balance: d("99999999999999.99"),
        };
        assert_eq!(
            serde_json::to_string(&account).unwrap(),
            r#"{"balance":"99999999999999.99"}"#
        );
    }
    #[test]
    fn swedbank_pending_installment_is_a_settlement() {
        let mut first = transaction(BankStatus::Pending, "2026-11-06", "pending");
        let mut later = transaction(BankStatus::Pending, "2026-11-09", "later");
        first.remittance_information = Some(Remittance::Text(
            "OST 547025******6630 06.11.26 19:25 RAPINA KONSUM".into(),
        ));
        later.remittance_information = Some(Remittance::Text(
            "Intressivaba kuni 11.12.2026; 547025******6630 06.11.26 RAPINA KONSUM".into(),
        ));
        assert!(can_merge_bank_transactions(&first, &later));
        let merged = merge_bank_transaction(&first, &later).unwrap();
        assert!(merged.card_authorization_merged);
        let other = transaction(BankStatus::Pending, "2026-11-07", "different");
        assert!(!can_merge_bank_transactions(&merged, &other));
        let mut booked = transaction(BankStatus::Booked, "2026-12-10", "booked-monthly");
        booked.transaction_date = Some("2026-11-06".into());
        booked.remittance_information = Some(Remittance::Text(
            "547025******6630 06.11.26 RAPINA KONSUM".into(),
        ));
        assert!(can_merge_bank_transactions(&merged, &booked));
        let final_merged = merge_bank_transaction(&merged, &booked).unwrap();
        assert_eq!(final_merged.status, Some(BankStatus::Booked));
        assert_eq!(
            bank_record_date(&final_merged),
            NaiveDate::from_ymd_opt(2026, 11, 6)
        );
    }
    #[test]
    fn pending_and_booked_merge_without_same_text_and_respect_card_and_cycle() {
        let mut pending = transaction(BankStatus::Pending, "2026-11-02", "");
        pending.transaction_id = None;
        pending.remittance_information = Some(Remittance::Text(
            "Intressivaba kuni 10.12.2026; 547025******4492 31.10.26 AIRNL".into(),
        ));
        let mut booked = transaction(BankStatus::Booked, "2026-12-10", "2026121002057271-1");
        booked.transaction_date = Some("2026-10-31".into());
        booked.remittance_information = Some(Remittance::Text(
            "547025******4492 31.10.26 11.50 USD AIRNL".into(),
        ));
        assert!(can_merge_bank_transactions(&pending, &booked));
        // Different cards on the same account never merge.
        booked.remittance_information = Some(Remittance::Text(
            "547025******6630 31.10.26 11.50 USD AIRNL".into(),
        ));
        assert!(!can_merge_bank_transactions(&pending, &booked));
        // Non-card pending and booked on the same account merge by amount/currency/direction.
        pending.remittance_information = Some(Remittance::Text("Pending transfer".into()));
        booked.remittance_information = Some(Remittance::Text("Settled transfer".into()));
        booked.booking_date = Some("2026-11-05".into()).into();
        assert!(can_merge_bank_transactions(&pending, &booked));
    }
    #[test]
    fn previous_month_items_match_by_merchant_then_amount() {
        assert_eq!(
            expense_match_key(
                None,
                Some("Intressivaba kuni 10.12.2026; 547025******4492 28.11.26 Wolt Eesti Oue")
            ),
            "wolt eesti oue"
        );
        let prev = vec![
            PreviousExpenseCandidate {
                id: 1,
                title: "Elisa".into(),
                match_key: "elisa".into(),
                amount: d("20.00"),
                currency: "EUR".into(),
                date: Some("2026-11-05".into()),
            },
            PreviousExpenseCandidate {
                id: 2,
                title: "Elekter".into(),
                match_key: "elekter".into(),
                amount: d("55.00"),
                currency: "EUR".into(),
                date: Some("2026-11-10".into()),
            },
        ];
        let cur = vec![CurrentExpenseCandidate {
            match_key: "elisa".into(),
            amount: d("21.50"),
        }];
        let items = match_previous_month_items(prev, &cur, &[2]);
        assert!(items[0].matched);
        assert!(items[0].included);
        assert!(!items[1].matched);
        assert!(!items[1].included);
    }
}
