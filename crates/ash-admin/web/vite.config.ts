import { writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

import react from '@vitejs/plugin-react';
import { type Plugin, type Rolldown } from 'vite';
import { defineConfig } from 'vitest/config';

const path = (name: string) => fileURLToPath(new URL(name, import.meta.url));
const TYPES: Record<string, string> = {
  js: 'text/javascript; charset=utf-8',
  css: 'text/css; charset=utf-8',
  woff2: 'font/woff2',
  svg: 'image/svg+xml',
};

type Bundle = Rolldown.OutputBundle;
/** The names of all files that the page needs from its beginning, with the styles and fonts of its scripts. */
function neededAtOnce(bundle: Bundle): Set<string> {
  const needed = new Set<string>();
  const take = (name: string) => {
    const file = bundle[name];
    if (!file || needed.has(name)) return;
    needed.add(name);
    if (file.type === 'chunk') {
      const { importedCss, importedAssets } = file.viteMetadata!;
      [...file.imports, ...importedCss, ...importedAssets].forEach(take);
    } else {
      // The fonts of a style are named in it.
      const text = String(file.source);
      Object.keys(bundle).forEach((other) => other !== name && name.endsWith('.css') && text.includes(other.split('/').pop()!) && take(other));
    }
  };
  for (const file of Object.values(bundle)) if (file.type === 'chunk' && file.isEntry) take(file.fileName);
  return needed;
}

/**
 * Lists the files for `src/page.rs`, which has them in the program. What is only loaded later belongs to Ash Studio, and is
 * left out of a program without the feature.
 */
function listForRust(): Plugin {
  return {
    name: 'list-for-rust',
    apply: 'build',
    writeBundle(_, bundle) {
      const needed = neededAtOnce(bundle);
      const files = Object.keys(bundle).filter((name) => name.startsWith('files/')).sort();
      const lines = files.map((name) => {
        const type = TYPES[name.split('.').pop() ?? ''];
        if (!type) throw new Error(`say in vite.config.ts what type ${name} has`);
        const only = needed.has(name) ? '' : '    #[cfg(feature = "studio")]\n';
        return `${only}    ("${name.slice(6)}", "${type}", include_bytes!("${name}")),\n`;
      });
      writeFileSync(path('../assets/files.rs'), `// Written by \`npm run build\`.\n&[\n${lines.join('')}]\n`);
    },
  };
}

export default defineConfig({
  // The page is mounted at any path.
  base: './',
  plugins: [react(), listForRust()],
  resolve: {
    // The parts of Ash Studio come from its own folder, and take their packages from here. So there is one React.
    dedupe: ['react', 'react-dom', '@xyflow/react', '@dagrejs/dagre'],
    alias: [
      { find: '@ash/studio', replacement: path('../../ash-studio/web/src/embed.tsx') },
      { find: '@aster/ui/styles/glass.module.css', replacement: path('vendor/aster/ui/src/styles/glass.module.css') },
      { find: '@aster/ui/styles', replacement: path('vendor/aster/ui/src/styles/index.ts') },
      { find: '@aster/ui', replacement: path('vendor/aster/ui/src/index.ts') },
      { find: '@aster/kit', replacement: path('vendor/aster/kit/src/index.ts') },
      { find: '@', replacement: path('src') },
    ],
  },
  build: {
    outDir: '../assets',
    emptyOutDir: true,
    assetsDir: 'files',
    target: 'es2022',
    chunkSizeWarningLimit: 900,
    assetsInlineLimit: 0,
    license: { fileName: 'licenses.md' },
  },
  server: { proxy: { '/data': { target: 'http://127.0.0.1:5190/admin', changeOrigin: true } } },
  test: { globals: true, environment: 'jsdom', css: { modules: { classNameStrategy: 'non-scoped' } } },
});
