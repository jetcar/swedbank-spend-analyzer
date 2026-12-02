use super::*;
use std::collections::BTreeMap;
#[derive(Deserialize)]
pub(super) struct SummaryQuery {
    group_by: Option<String>,
}
pub(super) async fn summary(
    State(s): State<AppState>,
    Extension(Owner(owner)): Extension<Owner>,
    Query(q): Query<SummaryQuery>,
) -> Result<Json<Vec<SummaryDto>>> {
    let group = q.group_by.as_deref().unwrap_or("description");
    if !matches!(group, "description" | "month" | "category") {
        return Err(bad("Invalid grouping"));
    }
    let mut tx = db::begin(&s.pool, &owner).await?;
    let rows = transactions::rows(&mut tx, &owner, &Default::default(), true, true).await?;
    let mut groups: BTreeMap<(String, String), SummaryDto> = BTreeMap::new();
    for t in rows.into_iter().filter(|t| !t.excluded_from_statistics) {
        let name = match group {
            "month" => t
                .booking_date
                .map(|d| d.format("%Y-%m").to_string())
                .unwrap_or_else(|| "Без даты".into()),
            "category" => t.category.unwrap_or_else(|| "Без категории".into()),
            _ => t.description.unwrap_or_else(|| "Без описания".into()),
        };
        let currency = t.currency.unwrap_or_else(|| "EUR".into());
        let item = groups
            .entry((name.clone(), currency.clone()))
            .or_insert(SummaryDto {
                name,
                currency,
                total: Decimal::ZERO,
                count: 0,
            });
        item.total += t.amount.unwrap_or_default();
        item.count += 1;
    }
    let mut result: Vec<_> = groups.into_values().collect();
    result.sort_by_key(|a| std::cmp::Reverse(a.total));
    Ok(Json(result))
}
pub(super) async fn daily_summary(
    State(s): State<AppState>,
    Extension(Owner(owner)): Extension<Owner>,
) -> Result<Json<Vec<DailySummaryDto>>> {
    let mut tx = db::begin(&s.pool, &owner).await?;
    let rows = transactions::rows(&mut tx, &owner, &Default::default(), true, true).await?;
    let dtos = transactions::dtos(&mut tx, &owner, rows).await?;
    let mut groups: BTreeMap<(String, String), DailySummaryDto> = BTreeMap::new();
    for t in dtos.into_iter().filter(|t| !t.excluded_from_statistics) {
        let Some(date) = t.date else { continue };
        let date = date.date_naive().to_string();
        let currency = t.currency.unwrap_or_else(|| "EUR".into());
        let item = groups
            .entry((date.clone(), currency.clone()))
            .or_insert(DailySummaryDto {
                date,
                currency,
                total: Decimal::ZERO,
                count: 0,
            });
        item.total += t.amount.unwrap_or_default();
        item.count += 1;
    }
    Ok(Json(groups.into_values().rev().collect()))
}
pub(super) async fn daily_breakdown(
    State(s): State<AppState>,
    Extension(Owner(owner)): Extension<Owner>,
    Query(q): Query<MonthQuery>,
) -> Result<Json<Vec<DailyBreakdownDto>>> {
    let mut tx = db::begin(&s.pool, &owner).await?;
    let rows = transactions::rows(
        &mut tx,
        &owner,
        &transactions::TransactionQuery {
            month: q.month,
            ..Default::default()
        },
        true,
        true,
    )
    .await?;
    let dtos = transactions::dtos(&mut tx, &owner, rows).await?;
    let categories = categories::rows(&mut tx, &owner, None).await?;
    let mut days: BTreeMap<String, DailyBreakdownDto> = BTreeMap::new();
    for t in dtos.into_iter().filter(|t| !t.excluded_from_statistics) {
        let Some(date) = t.date else { continue };
        let day = date.date_naive().to_string();
        let amount = t.amount.unwrap_or_default();
        let entry = days
            .entry(day.clone())
            .or_insert_with(|| DailyBreakdownDto {
                date: day.clone(),
                total: Decimal::ZERO,
                count: 0,
                assignable_categories: categories
                    .iter()
                    .filter(|c| c.enabled && c.month == day[..7])
                    .map(|c| CategoryRef {
                        id: c.id,
                        name: c.name.clone(),
                        icon: c.icon.clone(),
                    })
                    .collect(),
                categories: Vec::new(),
            });
        entry.total += amount;
        entry.count += 1;
        let is_split = !t.splits.is_empty();
        let allocations = if is_split {
            t.splits
                .iter()
                .map(|s| (s.category.clone(), s.amount))
                .collect::<Vec<_>>()
        } else {
            vec![(t.category_details.clone(), amount)]
        };
        for (category, amount) in allocations {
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
            let group = &mut entry.categories[index];
            group.total += amount;
            group.count += 1;
            group.transactions.push(DailyTransactionDto {
                id: t.id,
                date: t.date,
                date_kind: t.date_kind,
                booking_date: t.booking_date,
                transaction_date: t.transaction_date,
                value_date: t.value_date,
                counterparty_name: t.counterparty_name.clone(),
                description: t.description.clone(),
                amount,
                currency: t.currency.clone().unwrap_or_else(|| "EUR".into()),
                split: is_split,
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
    Ok(Json(result))
}
