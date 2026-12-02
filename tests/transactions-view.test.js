import { expect, test } from 'vitest';
import { highlightKeywords } from '../app/static/transactions-view.ts';

test('highlights category triggers without changing case and escapes transaction text', () => {
  expect(highlightKeywords('Payment CUBE cafe <x>', ['cube cafe'])).toBe(
    'Payment <mark class="category-trigger-match">CUBE cafe</mark> &lt;x&gt;',
  );
});

test('prefers the longest trigger when rules overlap', () => {
  expect(highlightKeywords('CUBE CAFE', ['CUBE', 'CUBE CAFE'])).toBe(
    '<mark class="category-trigger-match">CUBE CAFE</mark>',
  );
});
