// Copies the parts of the component library that the page uses, unchanged:
//
//   npm run sync -- /path/to/aster-relay
//
// It reads which names our own files import from `@aster/ui` and `@aster/kit`, follows the imports of the files that
// have them, and writes a shorter `index.ts` for both. Do not edit what it writes.

import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const root = process.argv[2] && resolve(process.argv[2]);
const packages = root && join(root, 'web/backoffice/packages');
if (!packages || !existsSync(packages)) {
  console.error('Say where the repository of the library is: npm run sync -- /path/to/aster-relay');
  process.exit(1);
}
const target = join(here, 'aster');
const wanted = { ui: new Set(), kit: new Set() };
const files = new Set();

const withoutComments = (code) => code.replace(/\/\*[\s\S]*?\*\//g, '').replace(/^\s*\/\/.*$/gm, '');
const names = (list) =>
  list
    .split(',')
    .map((name) => name.trim().replace(/^type\s+/, '').split(/\s+as\s+/)[0])
    .filter(Boolean);
/** The names that a file takes from the two packages. */
function readNames(code) {
  for (const [, list, name] of code.matchAll(/import\s+(?:type\s+)?\{([^}]*)\}\s*from\s*'@aster\/(ui|kit)'/g)) {
    names(list).forEach((one) => wanted[name].add(one));
  }
}
function find(path) {
  const all = [path, `${path}.ts`, `${path}.tsx`, join(path, 'index.ts')];
  const found = all.find((one) => /\.\w+$/.test(one) && existsSync(one));
  if (!found) throw new Error(`there is no file for ${path}`);
  return found;
}
/** Takes a file, and all that it imports. */
function take(path) {
  if (files.has(path)) return;
  files.add(path);
  const code = withoutComments(readFileSync(path, 'utf8'));
  readNames(code);
  const imports = path.endsWith('.css')
    ? code.matchAll(/(?:from|@import)\s+['"]([^'"]+)['"]/g)
    : code.matchAll(/(?:from|import)\s*\(?\s*'([^']+)'/g);
  for (const [, name] of imports) {
    if (name.startsWith('.')) take(find(resolve(dirname(path), name)));
    else if (name.startsWith('@aster/ui/')) take(find(join(packages, 'ui/src', name.slice(10))));
  }
}
/** The exports of a package, in the order of its own `index.ts`, which is also the order of its styles. */
function exportsOf(name) {
  const code = withoutComments(readFileSync(join(packages, name, 'src/index.ts'), 'utf8'));
  return [...code.matchAll(/export\s+(type\s+)?\{([^}]*)\}\s*from\s*'([^']+)'/g)].map(([, type, list, from]) => ({
    type: type ?? '',
    from,
    list: list.split(',').map((one) => one.trim()).filter(Boolean),
  }));
}
const exported = (one) => one.replace(/^type\s+/, '').split(/\s+as\s+/).pop();
function sources(folder) {
  return readdirSync(folder, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile() && /\.tsx?$/.test(entry.name))
    .map((entry) => join(entry.parentPath, entry.name));
}

for (const path of sources(join(here, '../src'))) readNames(withoutComments(readFileSync(path, 'utf8')));
take(join(packages, 'ui/src/styles/index.ts'));
// Files of the kit use parts of the library, so it comes first.
const barrels = {};
for (const name of ['kit', 'ui']) {
  const all = exportsOf(name);
  const known = new Set(all.flatMap(({ list }) => list.map(exported)));
  for (const one of wanted[name]) {
    if (!known.has(one)) throw new Error(`@aster/${name} has no ${one}`);
  }
  const lines = [];
  for (const { type, from, list } of all) {
    const used = list.filter((one) => wanted[name].has(exported(one)));
    if (used.length === 0) continue;
    take(find(join(packages, name, 'src', from)));
    lines.push(`export ${type}{ ${used.join(', ')} } from '${from}';`);
  }
  barrels[name] = `// Written by vendor/sync.mjs: only what the page uses.\n${lines.join('\n')}\n`;
}

// Refresh the component trees while keeping the local third-party notice.
for (const name of Object.keys(barrels)) rmSync(join(target, name), { recursive: true, force: true });
for (const path of files) {
  const to = join(target, relative(packages, path));
  mkdirSync(dirname(to), { recursive: true });
  copyFileSync(path, to);
}
for (const [name, code] of Object.entries(barrels)) writeFileSync(join(target, name, 'src/index.ts'), code);
copyFileSync(join(root, 'LICENSE'), join(target, 'LICENSE'));
console.log(`${files.size} files`);
