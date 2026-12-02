use passi_finance::contracts::*;
use ts_rs::{Config, TS};
fn main() -> Result<(), ts_rs::ExportError> {
    let config = Config::default();
    macro_rules! export { ($($ty:ty),* $(,)?) => { $(<$ty>::export_all(&config)?;)* }; }
    export!(
        AccountDto,
        TransactionDto,
        ExpenseDto,
        CategoryDto,
        PlanDto,
        NewCategory,
        CategorySettings,
        CategoryAssignment,
        TransactionStatisticsSettings,
        AccountBalanceSettings,
        AccountCurrencySettings,
        AccountNameSettings,
        ExpenseSplitAssignment,
        NewPlanItem,
        PlanItemSettings,
        DeletedDto,
        AssignmentDto,
        SplitAssignmentDto,
        StatisticsDto,
        SyncStatusDto,
        SyncResultDto,
        UrlDto,
        ErrorDto,
        SummaryDto,
        DailySummaryDto,
        DailyBreakdownDto
    );
    Ok(())
}
