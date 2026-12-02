//! MCP calls the same authenticated HTTP routes as the web client. No owner override.
use crate::{AppState, auth, contracts::*};
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, header, request::Parts},
    middleware,
};
use rmcp::handler::server::tool::Extension;
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
};
use rmcp::{
    ErrorData, ServerHandler,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{CallToolResult, ContentBlock, ServerCapabilities, ServerConfig},
    tool, tool_handler, tool_router,
};
use rust_decimal::Decimal;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tower::ServiceExt;

#[derive(Clone)]
pub struct FinanceMcp {
    api: Router,
    public_url: String,
    tool_router: ToolRouter<Self>,
}
fn failure() -> ErrorData {
    ErrorData::internal_error("Application request failed", None)
}
fn output<T: Serialize>(value: &T) -> Result<CallToolResult, ErrorData> {
    Ok(CallToolResult::success(vec![ContentBlock::text(
        serde_json::to_string(value).map_err(|_| failure())?,
    )]))
}
// Number retains the original decimal digits with serde_json/arbitrary_precision.
// https://docs.rs/serde_json/latest/serde_json/struct.Number.html
#[derive(Deserialize, JsonSchema)]
#[serde(untagged)]
enum MoneyWire {
    Text(String),
    Number(#[schemars(with = "f64")] serde_json::Number),
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(try_from = "MoneyWire")]
#[schemars(with = "MoneyWire")]
struct McpMoney(Decimal);

impl TryFrom<MoneyWire> for McpMoney {
    type Error = rust_decimal::Error;

    fn try_from(value: MoneyWire) -> Result<Self, Self::Error> {
        let text = match value {
            MoneyWire::Text(value) => value,
            MoneyWire::Number(value) => value.to_string(),
        };
        let value = if let Some((base, _)) = text.split_once(['e', 'E']) {
            // from_scientific uses a rounding mantissa parser. Reject excess
            // precision first instead of silently rounding incoming money.
            Decimal::from_str_exact(base)?;
            Decimal::from_scientific(&text)?
        } else {
            Decimal::from_str_exact(&text)?
        };
        Ok(Self(value))
    }
}
impl FinanceMcp {
    fn new(api: Router, public_url: String) -> Self {
        Self {
            api,
            public_url,
            tool_router: Self::tool_router(),
        }
    }
    async fn call<T: Serialize + DeserializeOwned, B: Serialize>(
        &self,
        parts: &Parts,
        method: Method,
        path: &str,
        body: Option<B>,
    ) -> Result<T, ErrorData> {
        let token = parts
            .headers
            .get(header::AUTHORIZATION)
            .ok_or_else(|| ErrorData::invalid_request("Passi bearer token required", None))?;
        let bytes = body
            .map(|b| serde_json::to_vec(&b))
            .transpose()
            .map_err(|_| failure())?
            .unwrap_or_default();
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::AUTHORIZATION, token)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(bytes))
            .map_err(|_| failure())?;
        let response = self
            .api
            .clone()
            .oneshot(request)
            .await
            .map_err(|_| failure())?;
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 16 * 1024 * 1024)
            .await
            .map_err(|_| failure())?;
        if !status.is_success() {
            let detail = serde_json::from_slice::<ErrorDto>(&bytes)
                .map(|e| e.detail)
                .unwrap_or_else(|_| "Application request failed".into());
            return Err(ErrorData::invalid_request(
                format!("API {status}: {detail}"),
                None,
            ));
        }
        serde_json::from_slice(&bytes).map_err(|_| failure())
    }
    async fn get<T: Serialize + DeserializeOwned>(
        &self,
        parts: &Parts,
        path: &str,
    ) -> Result<CallToolResult, ErrorData> {
        output(&self.call::<T, ()>(parts, Method::GET, path, None).await?)
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MonthArgs {
    month: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ListArgs {
    limit: Option<u32>,
    month: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MonitorArgs {
    account_id: i32,
    monitored: bool,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CategoryIdArgs {
    category_id: i32,
}
#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Period {
    Month,
    Week,
    Day,
}
impl From<Period> for BudgetPeriod {
    fn from(value: Period) -> Self {
        match value {
            Period::Month => Self::Month,
            Period::Week => Self::Week,
            Period::Day => Self::Day,
        }
    }
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CreateArgs {
    name: String,
    month: String,
    icon: Option<String>,
    budget: Option<McpMoney>,
    budget_period: Option<Period>,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UpdateArgs {
    category_id: i32,
    budget: Option<McpMoney>,
    budget_period: Option<Period>,
    enabled: Option<bool>,
    icon: Option<String>,
    auto_keywords: Option<Vec<String>>,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AssignArgs {
    expense_id: i32,
    category_id: Option<i32>,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Allocation {
    category_id: i32,
    amount: McpMoney,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SplitArgs {
    expense_id: i32,
    splits: Vec<Allocation>,
}
#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Group {
    Description,
    Month,
    Category,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SummaryArgs {
    group_by: Option<Group>,
}
#[derive(Serialize)]
struct Connection {
    health: Health,
    connected: bool,
    accounts: usize,
}
#[derive(Serialize)]
struct Health {
    status: &'static str,
    database: &'static str,
}
#[derive(Serialize, Deserialize)]
struct Monitoring {
    id: i32,
    monitored: bool,
}
#[derive(Serialize)]
struct Authorization {
    authorization_url: String,
    next_step: &'static str,
}
fn month_path(path: &str, month: Option<String>, limit: Option<u32>) -> Result<String, ErrorData> {
    // Construct query parameters using URL encoding, never interpolate client strings.
    let mut url = reqwest::Url::parse(&format!("http://internal{path}")).map_err(|_| failure())?;
    {
        let mut query = url.query_pairs_mut();
        if let Some(month) = month {
            query.append_pair("month", &month);
        }
        if let Some(limit) = limit {
            query.append_pair("limit", &limit.to_string());
        }
    }
    Ok(format!(
        "{}{}",
        url.path(),
        url.query().map(|q| format!("?{q}")).unwrap_or_default()
    ))
}

#[tool_router]
impl FinanceMcp {
    #[tool(description = "Return application health and connected account count.")]
    async fn get_connection_status(
        &self,
        Extension(parts): Extension<Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        let accounts = self
            .call::<Vec<AccountDto>, ()>(&parts, Method::GET, "/api/accounts", None)
            .await?;
        output(&Connection {
            health: Health {
                status: "ok",
                database: "ok",
            },
            connected: !accounts.is_empty(),
            accounts: accounts.len(),
        })
    }
    #[tool(description = "Return browser-authenticated bank authorization URL.")]
    async fn start_bank_authorization(&self) -> Result<CallToolResult, ErrorData> {
        output(&Authorization {
            authorization_url: format!("{}/connect", self.public_url),
            next_step: "Open the URL, finish bank authorization, then sync transactions.",
        })
    }
    #[tool(description = "Fetch transactions for monitored accounts.")]
    async fn sync_transactions(
        &self,
        Extension(parts): Extension<Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        output(
            &self
                .call::<SyncResultDto, ()>(&parts, Method::POST, "/api/sync", None)
                .await?,
        )
    }
    #[tool(description = "List bank accounts and monitoring settings.")]
    async fn get_accounts(
        &self,
        Extension(parts): Extension<Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        self.get::<Vec<AccountDto>>(&parts, "/api/accounts").await
    }
    #[tool(description = "Enable or disable account monitoring.")]
    async fn set_account_monitoring(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<MonitorArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        output(
            &self
                .call::<Monitoring, ()>(
                    &parts,
                    Method::PATCH,
                    &format!(
                        "/api/accounts/{}/monitor?monitored={}",
                        args.account_id, args.monitored
                    ),
                    None,
                )
                .await?,
        )
    }
    #[tool(description = "List transactions, optionally filtered by YYYY-MM month.")]
    async fn get_transactions(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<ListArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        self.get::<Vec<TransactionDto>>(
            &parts,
            &month_path(
                "/api/transactions",
                args.month,
                Some(args.limit.unwrap_or(1000)),
            )?,
        )
        .await
    }
    #[tool(description = "List budget categories for a month.")]
    async fn get_categories(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<MonthArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        self.get::<Vec<CategoryDto>>(&parts, &month_path("/api/categories", args.month, None)?)
            .await
    }
    #[tool(
        description = "Create a category. Budget is a decimal string or number; negative values mean income."
    )]
    async fn create_category(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<CreateArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let body = NewCategory {
            name: args.name,
            month: args.month,
            icon: args.icon.unwrap_or_else(|| "🏷️".into()),
            budget: args.budget.map(|value| value.0).unwrap_or_default(),
            budget_period: args.budget_period.map(Into::into).unwrap_or_default(),
        };
        output(
            &self
                .call::<CategoryDto, _>(&parts, Method::POST, "/api/categories", Some(body))
                .await?,
        )
    }
    #[tool(
        description = "Update category budget, icon, enabled flag or automatic assignment phrases."
    )]
    async fn update_category(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<UpdateArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let body = CategorySettings {
            budget: args.budget.map(|value| value.0),
            budget_period: args.budget_period.map(Into::into),
            enabled: args.enabled,
            icon: args.icon,
            auto_keywords: args.auto_keywords,
            ..Default::default()
        };
        output(
            &self
                .call::<CategoryDto, _>(
                    &parts,
                    Method::PATCH,
                    &format!("/api/categories/{}", args.category_id),
                    Some(body),
                )
                .await?,
        )
    }
    #[tool(description = "Delete category and move its operations to uncategorized.")]
    async fn delete_category(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<CategoryIdArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        output(
            &self
                .call::<DeletedDto, ()>(
                    &parts,
                    Method::DELETE,
                    &format!("/api/categories/{}", args.category_id),
                    None,
                )
                .await?,
        )
    }
    #[tool(description = "List debit operations with their categories and splits.")]
    async fn get_expenses(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<ListArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        self.get::<Vec<ExpenseDto>>(
            &parts,
            &month_path(
                "/api/expenses",
                args.month,
                Some(args.limit.unwrap_or(5000)),
            )?,
        )
        .await
    }
    #[tool(description = "Assign an expense; null category means uncategorized.")]
    async fn assign_expense(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<AssignArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        output(
            &self
                .call::<AssignmentDto, _>(
                    &parts,
                    Method::PATCH,
                    &format!("/api/expenses/{}/category", args.expense_id),
                    Some(CategoryAssignment {
                        category_id: args.category_id,
                    }),
                )
                .await?,
        )
    }
    #[tool(
        description = "Split expense into categories. Decimal-string or numeric amounts must sum to original amount."
    )]
    async fn split_expense(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<SplitArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let splits = args
            .splits
            .into_iter()
            .map(|s| SplitLine {
                category_id: s.category_id,
                amount: s.amount.0,
            })
            .collect();
        output(
            &self
                .call::<SplitAssignmentDto, _>(
                    &parts,
                    Method::PUT,
                    &format!("/api/expenses/{}/splits", args.expense_id),
                    Some(ExpenseSplitAssignment { splits }),
                )
                .await?,
        )
    }
    #[tool(description = "Summarize monitored expenses by description, month or category.")]
    async fn get_summary(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<SummaryArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let group = match args.group_by.unwrap_or(Group::Description) {
            Group::Description => "description",
            Group::Month => "month",
            Group::Category => "category",
        };
        self.get::<Vec<SummaryDto>>(&parts, &format!("/api/summary?group_by={group}"))
            .await
    }
    #[tool(description = "Return expense totals grouped by date.")]
    async fn get_daily_summary(
        &self,
        Extension(parts): Extension<Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        self.get::<Vec<DailySummaryDto>>(&parts, "/api/daily-summary")
            .await
    }
    #[tool(description = "Return daily category totals and operations.")]
    async fn get_daily_breakdown(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(args): Parameters<MonthArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        self.get::<Vec<DailyBreakdownDto>>(
            &parts,
            &month_path("/api/daily-breakdown", args.month, None)?,
        )
        .await
    }
}
#[tool_handler(router = self.tool_router)]
impl ServerHandler for FinanceMcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }
}

pub fn router(state: AppState, api: Router) -> Router<AppState> {
    let mut config = StreamableHttpServerConfig::default();
    config.legacy_session_mode = false;
    config.json_response = true;
    let public = reqwest::Url::parse(&state.config.public_url).expect("validated public URL");
    config.allowed_hosts = vec![public.authority().to_string()];
    config.allowed_origins = vec![public.origin().ascii_serialization()];
    let public_url = state.config.public_url.clone();
    let service = StreamableHttpService::new(
        move || Ok(FinanceMcp::new(api.clone(), public_url.clone())),
        LocalSessionManager::default().into(),
        config,
    );
    Router::new()
        .nest_service("/mcp", service)
        .route_layer(middleware::from_fn_with_state(state, auth::protect_mcp))
}

#[cfg(test)]
mod money_tests {
    use super::*;
    use std::str::FromStr;

    #[test]
    fn numeric_and_string_money_keep_decimal_precision() {
        for (input, expected) in [
            ("42.5", "42.5"),
            ("42", "42"),
            ("\"19.25\"", "19.25"),
            ("-1.25e2", "-125"),
            ("9007199254740991.23", "9007199254740991.23"),
            (
                "0.1234567890123456789012345678",
                "0.1234567890123456789012345678",
            ),
        ] {
            let amount: McpMoney = serde_json::from_str(input).unwrap();
            assert_eq!(amount.0, Decimal::from_str(expected).unwrap());
        }
        for input in [
            "true",
            "null",
            "{}",
            "[]",
            "\"NaN\"",
            "\"Infinity\"",
            "1e100",
            "0.12345678901234567890123456789",
            "0.12345678901234567890123456789e0",
        ] {
            assert!(serde_json::from_str::<McpMoney>(input).is_err(), "{input}");
        }
    }

    #[test]
    fn all_money_tool_fields_accept_numbers_and_strings() {
        for amount in ["19.25", "\"19.25\""] {
            let created: CreateArgs = serde_json::from_str(&format!(
                r#"{{"name":"Food","month":"2098-06","budget":{amount}}}"#
            ))
            .unwrap();
            let updated: UpdateArgs =
                serde_json::from_str(&format!(r#"{{"category_id":1,"budget":{amount}}}"#)).unwrap();
            let split: SplitArgs = serde_json::from_str(&format!(
                r#"{{"expense_id":1,"splits":[{{"category_id":1,"amount":{amount}}}]}}"#
            ))
            .unwrap();
            let expected = Decimal::from_str("19.25").unwrap();
            assert_eq!(created.budget.unwrap().0, expected);
            assert_eq!(updated.budget.unwrap().0, expected);
            assert_eq!(split.splits[0].amount.0, expected);
        }
    }

    #[test]
    fn rmcp_argument_value_roundtrip_keeps_large_numeric_cents() {
        // rmcp first decodes tool arguments into its JSON object, then Parameters
        // deserializes that object into the concrete tool DTO.
        let call: rmcp::model::CallToolRequestParams = serde_json::from_str(
            r#"{"name":"create_category","arguments":{"name":"Exact","month":"2098-06","budget":9007199254740991.23}}"#,
        ).unwrap();
        let args: CreateArgs =
            serde_json::from_value(serde_json::Value::Object(call.arguments.unwrap())).unwrap();
        assert_eq!(args.budget.unwrap().0.to_string(), "9007199254740991.23");
    }
}
