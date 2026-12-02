import { readdirSync, readFileSync } from 'node:fs';
import { describe, expect, test } from 'vitest';
import ts from 'typescript';

const directory = new URL('../app/static/', import.meta.url);
const sources = new Map(readdirSync(directory).filter(name => name.endsWith('.ts'))
  .map(name => [name, readFileSync(new URL(name, directory), 'utf8')]));
const dependencies = new Map([...sources].map(([name, source]) => [name,
  [...source.matchAll(/\b(?:from|import)\s+['"](?:\.\/|\/static\/)([^'"]+)['"]/g)].map(match => match[1].replace(/\.js$/, '.ts')),
]));

describe('frontend module boundaries', () => {
  test('all frontend code is strict TypeScript without escape hatches', () => {
    expect(readdirSync(directory).filter(name => name.endsWith('.js'))).toEqual([]);
    const config = JSON.parse(readFileSync(new URL('../tsconfig.json', import.meta.url), 'utf8'));
    expect(config.compilerOptions.strict).toBe(true);
    expect(config.compilerOptions.noImplicitAny).toBe(true);
    for (const [name, source] of sources) {
      expect(source, name).not.toMatch(/@ts-(?:ignore|nocheck)/);
      const file = ts.createSourceFile(name, source, ts.ScriptTarget.Latest, true);
      function visit(node) {
        expect(node.kind, `Explicit any in ${name} at ${node.pos}`).not.toBe(ts.SyntaxKind.AnyKeyword);
        ts.forEachChild(node, visit);
      }
      visit(file);
    }
  });
  test('all local imports resolve without cycles or dependencies on the entry point', () => {
    const complete = new Set();
    function visit(name, path = []) {
      expect(path, `Import cycle: ${[...path, name].join(' -> ')}`).not.toContain(name);
      if (complete.has(name)) return;
      for (const dependency of dependencies.get(name)) {
        expect(sources.has(dependency), `${name} imports missing ${dependency}`).toBe(true);
        expect(dependency).not.toBe('app.ts');
        visit(dependency, [...path, name]);
      }
      complete.add(name);
    }
    for (const name of sources.keys()) visit(name);
  });

  test('domain, HTTP client and loader are independent of views and the DOM', () => {
    for (const name of ['expense-domain.ts', 'finance-domain.ts', 'api-client.ts', 'dashboard-state.ts']) {
      expect(sources.get(name), name).not.toMatch(/\b(document|window)\b/);
      expect(dependencies.get(name).every(dependency => (dependency.endsWith('-domain.ts') || dependency === 'api-types.ts')), name).toBe(true);
    }
  });

  test('feature views do not import each other', () => {
    for (const [name, imports] of dependencies) {
      if (!name.endsWith('-view.ts') && name !== 'split-editor.ts') continue;
      expect(imports.filter(dependency => dependency.endsWith('-view.ts') || dependency === 'split-editor.ts'), name).toEqual([]);
    }
  });
});
