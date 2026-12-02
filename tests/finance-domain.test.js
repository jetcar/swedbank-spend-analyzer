import { expect, test, vi } from 'vitest';
import { buildCashflowDays, currencyTotals, filterTransactions, loadMonthTransactions, loadRecentTransactions } from '../app/static/finance-domain.ts';
import { transactionDto } from './api-fixtures.js';
import { formatMoney } from '../app/static/i18n.ts';
test('chart totals and tooltip amounts keep decimal cents without float artifacts', () => {
  const rows = ['0.10', '0.20'].map(amount_exact => transactionDto({date:'2026-11-14',direction:'DBIT',amount_exact}));
  const [day] = buildCashflowDays(rows, 1, new Date('2026-11-14T12:00:00Z'));
  expect(day.expense).toBe('0.30');
  expect(day.expenseCategories[0].amount).toBe('0.30');
  expect(formatMoney(day.expense, 'EUR')).toMatch(/0[.,]30/);
  const [large] = buildCashflowDays([...rows, transactionDto({date:'2026-11-14',direction:'DBIT',amount_exact:'99999999999999.99'})], 1, new Date('2026-11-14T12:00:00Z'));
  expect(large.expense).toBe('100000000000000.29');
  expect(large.expenseCategories[0].amount).toBe('100000000000000.29');
});
test('totals preserve cents beyond floating point precision and keep currencies separate', () => {
  expect(currencyTotals([
    {currency:'EUR',amount_exact:'9999999999999999.99'},
    {currency:'EUR',amount_exact:'0.01'},
    {currency:'USD',amount_exact:'-12.34'},
    {currency:null,amount_exact:'3.25'},
  ])).toEqual([
    {currency:'EUR',amount:'10000000000000000.00'},
    {currency:'USD',amount:'-12.34'},
    {currency:'XXX',amount:'3.25'},
  ]);
});
test('combined filters include split allocations, with distinct uncategorized results', () => {
  const rows = [
    {id:1,description:'Grocery SHOP',counterparty_name:'Transport Company',account_id:2,direction:'DBIT',category_id:null,splits:[{category_id:5}]},
    {id:2,description:'Shop',account_id:3,direction:'CRDT',category_id:5},
    {id:3,description:'Rent',account_id:2,direction:'DBIT',category_id:null},
  ];
  expect(filterTransactions(rows,{search:'shop',account:'2',category:'5',direction:'DBIT'}).map(row => row.id)).toEqual([1]);
  expect(filterTransactions(rows,{search:'transport'}).map(row => row.id)).toEqual([1]);
  expect(filterTransactions(rows,{category:'none'}).map(row => row.id)).toEqual([3]);
});
test('cashflow ranges include only the requested trailing calendar days', () => {
  const rows = [
    {date:'2026-11-14T08:00:00Z',direction:'DBIT',amount_exact:'12.50'},
    {date:'2026-11-12T08:00:00Z',direction:'CRDT',amount_exact:'20.00'},
    {date:'2026-11-10T08:00:00Z',direction:'DBIT',amount_exact:'99.00'},
  ];
  expect(buildCashflowDays(rows, 3, new Date('2026-11-14T12:00:00Z'))).toEqual([
    {date:'2026-11-12',income:'20.00',expense:'0.00',incomeCategories:[{key:'uncategorized',name:'',icon:'',amount:'20.00'}],expenseCategories:[]},
    {date:'2026-11-13',income:'0.00',expense:'0.00',incomeCategories:[],expenseCategories:[]},
    {date:'2026-11-14',income:'0.00',expense:'12.50',incomeCategories:[],expenseCategories:[{key:'uncategorized',name:'',icon:'',amount:'12.50'}]},
  ]);
});
test('cashflow stacks direct and split amounts by category', () => {
  const rows = [
    {date:'2026-11-14',direction:'DBIT',amount_exact:'12.50',category_details:{id:1,name:'Food',icon:'🍲'}},
    {date:'2026-11-14',direction:'DBIT',amount_exact:'10.00',splits:[
      {category_id:1,amount:4,category:{id:1,name:'Food',icon:'🍲'}},
      {category_id:2,amount:6,category:{id:2,name:'Travel',icon:'🚌'}},
    ]},
  ];
  const [day] = buildCashflowDays(rows, 1, new Date('2026-11-14T12:00:00Z'));
  expect(day.expense).toBe('22.50');
  expect(day.expenseCategories).toEqual([
    {key:'🍲|Food',name:'Food',icon:'🍲',amount:'16.50'},
    {key:'🚌|Travel',name:'Travel',icon:'🚌',amount:'6.00'},
  ]);
});
test('uncategorized bank labels cannot mislabel a combined chart segment', () => {
  const rows = [
    {date:'2026-11-14',direction:'DBIT',amount_exact:'3.00',category:'Bank label A'},
    {date:'2026-11-14',direction:'DBIT',amount_exact:'4.00',category:'Bank label B'},
  ];
  const [day] = buildCashflowDays(rows, 1, new Date('2026-11-14T12:00:00Z'));
  expect(day.expenseCategories).toEqual([{key:'uncategorized',name:'',icon:'',amount:'7.00'}]);
});
test('loads every page before totals and sorts by banking date, independently of insertion order', async () => {
  const first = Array.from({length:1000},(_,i) => transactionDto({id:1002-i,date:'2026-11-01',currency:'EUR',amount_exact:'0.01'}));
  const fetcher = vi.fn().mockResolvedValueOnce(first).mockResolvedValueOnce([transactionDto({id:2,date:'2026-11-02',currency:'EUR',amount_exact:'0.25'})]);
  const result = await loadMonthTransactions(fetcher,'2026-11');
  expect(fetcher.mock.calls[1][0]).toContain('before_id=3');
  expect(result).toHaveLength(1001);
  expect(result[0].id).toBe(2);
  expect(currencyTotals(result)).toEqual([{currency:'EUR',amount:'10.25'}]);
});
test('a failed page never returns a partial month as complete', async () => {
  const fetcher = vi.fn().mockResolvedValueOnce(Array.from({length:1000},(_,i) => transactionDto({id:1001-i}))).mockRejectedValueOnce(new Error('offline'));
  await expect(loadMonthTransactions(fetcher,'2026-11')).rejects.toThrow('offline');
});
test('loads every recent transaction page for the chart', async () => {
  const first = Array.from({length:1000},(_,i) => transactionDto({id:1001-i,date:'2026-11-14'}));
  const fetcher = vi.fn().mockResolvedValueOnce(first).mockResolvedValueOnce([transactionDto({id:1,date:'2026-10-16'})]);
  const result = await loadRecentTransactions(fetcher, 30);
  expect(fetcher.mock.calls[0][0]).toContain('days=30');
  expect(fetcher.mock.calls[1][0]).toContain('before_id=2');
  expect(result).toHaveLength(1001);
});
