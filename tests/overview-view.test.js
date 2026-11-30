import { expect, test } from 'vitest';
import { categoryColor } from '../app/static/overview-view.js';

test('uncategorized income is green instead of neutral gray', () => {
  expect(categoryColor('uncategorized', 'income')).toBe('#397f5d');
  expect(categoryColor('uncategorized', 'expense')).toBe('#8a918c');
});
