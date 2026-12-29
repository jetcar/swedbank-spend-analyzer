import { z } from 'zod';
import type { AccountDto as Account } from '../../backend/bindings/AccountDto';
import type { CategoryDto as Category } from '../../backend/bindings/CategoryDto';
import type { CategoryRef as CategoryDetails } from '../../backend/bindings/CategoryRef';
import type { TransactionDto as Transaction } from '../../backend/bindings/TransactionDto';
import type { PlanDto as Plan } from '../../backend/bindings/PlanDto';
import type { PlanItemDto as PlanItem } from '../../backend/bindings/PlanItemDto';
import type { PlanCategoryDto as PlanCategory } from '../../backend/bindings/PlanCategoryDto';
import type { SyncStatusDto as SyncStatus } from '../../backend/bindings/SyncStatusDto';
import type { NewPlanItem } from '../../backend/bindings/NewPlanItem';
export type { Account, Category, CategoryDetails, Transaction, Plan, PlanItem, PlanCategory, SyncStatus };
export type { CategorySettings } from '../../backend/bindings/CategorySettings';
export type { NewCategory } from '../../backend/bindings/NewCategory';
export type { NewPlanItem } from '../../backend/bindings/NewPlanItem';
export type { PlanItemSettings } from '../../backend/bindings/PlanItemSettings';
export type { AccountNameSettings } from '../../backend/bindings/AccountNameSettings';
export type { AccountCurrencySettings } from '../../backend/bindings/AccountCurrencySettings';
export type { AccountBalanceSettings } from '../../backend/bindings/AccountBalanceSettings';
export type { CategoryAssignment } from '../../backend/bindings/CategoryAssignment';
export type { ExpenseSplitAssignment } from '../../backend/bindings/ExpenseSplitAssignment';
export type { TransactionStatisticsSettings } from '../../backend/bindings/TransactionStatisticsSettings';

export const moneySchema = z.string().regex(/^-?\d+(?:\.\d{1,2})?$/);
export const directionSchema = z.enum(['CRDT', 'DBIT']);
export const budgetPeriodSchema = z.enum(['month', 'week', 'day']);
export const paymentStatusSchema = z.enum(['auto', 'open', 'closed']);
export const forecastModeSchema = z.enum(['budget', 'payment']);
export const categoryDetailsSchema = z.object({ id: z.number().int(), name: z.string(), icon: z.string() });
export const accountSchema = z.object({
  id: z.number().int(), iban: z.string().nullable(), name: z.string().nullable(),
  bank_name: z.string().nullable(), custom_name: z.string().nullable(),
  currency: z.string().nullable(), monitored: z.boolean(), balance: moneySchema,
});
export const categorySchema = categoryDetailsSchema.extend({
  month: z.string(), budget: moneySchema, budget_period: budgetPeriodSchema,
  monthly_budget: moneySchema, available_budget: moneySchema, enabled: z.boolean(),
  spent: moneySchema, earned: moneySchema, currency: z.string(),
  forecast_mode: forecastModeSchema, payment_status: paymentStatusSchema,
  use_previous_month_items: z.boolean().default(false),
  auto_keywords: z.array(z.string()),
});
export const previousMonthItemSchema = z.object({
  id: z.number().int(), title: z.string(), amount: moneySchema,
  currency: z.string(), date: z.string().nullable(), matched: z.boolean(),
  included: z.boolean().default(true),
});
export const splitSchema = z.object({ category_id: z.number().int(), amount: moneySchema, category: categoryDetailsSchema.nullable() });
export const transactionSchema = z.object({
  id: z.number().int(), account_id: z.number().int(), category_id: z.number().int().nullable(),
  category_details: categoryDetailsSchema.nullable(), splits: z.array(splitSchema),
  date: z.string().nullable(), date_kind: z.enum(['booking', 'transaction', 'value']).nullable(),
  booking_date: z.string().nullable(), transaction_date: z.string().nullable(), value_date: z.string().nullable(),
  // Legacy Python emits a numeric display amount; normalize it at the boundary.
  // Calculations use amount_exact, which remains a validated decimal string.
  planning_month: z.string().nullable(), amount: z.union([moneySchema, z.number().finite().transform(String).pipe(moneySchema)]).nullable(), amount_exact: moneySchema.nullable(),
  currency: z.string().nullable(), direction: directionSchema.nullable(),
  counterparty_name: z.string().nullable(), description: z.string().nullable(),
  category: z.string().nullable(), excluded_from_statistics: z.boolean(),
});
export const planItemSchema = z.object({
  id: z.number().int(), name: z.string(), month: z.string(), direction: directionSchema,
  amount: moneySchema, currency: z.string(), payment_status: paymentStatusSchema,
  transaction_ids: z.array(z.number().int()), actual: moneySchema, remaining: moneySchema,
});
export const planCategorySchema = categoryDetailsSchema.extend({
  budget: moneySchema, budget_period: budgetPeriodSchema, monthly_budget: moneySchema,
  available_budget: moneySchema, forecast_budget: moneySchema, currency: z.string(),
  forecast_mode: forecastModeSchema, payment_status: paymentStatusSchema,
  use_previous_month_items: z.boolean().default(false),
  excluded_previous_item_ids: z.array(z.number().int()).default([]),
  enabled: z.boolean(), actual: moneySchema, remaining: moneySchema,
  previous_month_items: z.array(previousMonthItemSchema).default([]),
});
export const planSchema = z.object({
  month: z.string(), is_current_month: z.boolean(), categories: z.array(planCategorySchema), items: z.array(planItemSchema),
  totals: z.array(z.object({ currency: z.string().nullable(), balance: moneySchema, expected_income: moneySchema,
    expected_expense: moneySchema, closing_balance: moneySchema.nullable() })),
});
export const syncStatusSchema = z.object({ last_success_at: z.string().nullable() });
export const authStatusSchema = z.object({
  enabled: z.boolean(),
  authenticated: z.boolean(),
  demo: z.boolean(),
  email: z.string().nullable().optional(),
  is_admin: z.boolean().optional(),
});
export const demoConnectSchema = z.object({ url: z.string() });
export const accountNameSchema = z.object({ id: z.number().int(), name: z.string() });
export const accountBalanceSchema = z.object({ id: z.number().int(), balance: moneySchema });
export const categoryUpdateSchema = categorySchema;

// Every runtime decoder must match the generated Rust response contract.
// Required-field or field-type drift fails the frontend build.
export const responseContracts = {
  account: accountSchema, category: categorySchema, categoryDetails: categoryDetailsSchema,
  transaction: transactionSchema, plan: planSchema, planItem: planItemSchema,
  planCategory: planCategorySchema, syncStatus: syncStatusSchema,
} satisfies {
  account: z.ZodType<Account>; category: z.ZodType<Category>; categoryDetails: z.ZodType<CategoryDetails>;
  transaction: z.ZodType<Transaction>; plan: z.ZodType<Plan>; planItem: z.ZodType<PlanItem>;
  planCategory: z.ZodType<PlanCategory>; syncStatus: z.ZodType<SyncStatus>;
};
export type Direction = z.infer<typeof directionSchema>;
export type BudgetPeriod = z.infer<typeof budgetPeriodSchema>;
export type PaymentStatus = z.infer<typeof paymentStatusSchema>;
export type ForecastMode = z.infer<typeof forecastModeSchema>;
export type Amount = string | number | null | undefined;
export interface SplitRow { category_id: number; amount: string }
export type PlanItemInput = Omit<NewPlanItem, 'month'>;
export interface DashboardState {
  accounts: Account[]; categories: Category[]; transactions: Transaction[];
  chartTransactions: Transaction[]; plan: Plan | null; syncStatus: SyncStatus; selectedMonth: string;
}
export type FetchJson = (url: string, options?: RequestInit) => Promise<unknown>;
export interface ViewDependencies { state: DashboardState; fetchJson: FetchJson; reload: () => Promise<boolean> }
export interface ChartCategory { key: string; name: string; icon: string; amount: string }
export interface ChartDay { date: string; income: string; expense: string; incomeCategories: ChartCategory[]; expenseCategories: ChartCategory[] }
export type ChartDirection = 'income' | 'expense';
