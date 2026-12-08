import { readFileSync, writeFileSync } from 'node:fs';
import { basename, resolve } from 'node:path';
import { defineConfig, loadEnv, type Plugin } from 'vite';

/**
 * Origins allowed to embed the editor (docs/embedding.md): VITE_EMBED_ORIGINS,
 * comma-separated. Development defaults to the hub's dev origin; a build with
 * none set can't be framed at all.
 */
function embedOrigins(mode: string): string[] {
  const env = loadEnv(mode, process.cwd(), 'VITE_');
  const raw = env.VITE_EMBED_ORIGINS ?? process.env.VITE_EMBED_ORIGINS ?? (mode === 'development' ? 'http://127.0.0.1:5300,http://localhost:5300' : '');
  const list = raw.split(',').map((s) => s.trim()).filter(Boolean);
  for (const o of list) {
    const u = new URL(o);
    if ((u.protocol !== 'https:' && u.protocol !== 'http:') || u.origin !== o) throw new Error(`VITE_EMBED_ORIGINS: "${o}" isn't an origin like https://hub.example`);
  }
  return list;
}

/** Make the deployed CSP's frame-ancestors match the embedding allow-list. */
function frameAncestors(origins: string[]): Plugin {
  return {
    name: 'frame-ancestors',
    apply: 'build',
    closeBundle() {
      const file = resolve(__dirname, 'dist/_headers');
      const text = readFileSync(file, 'utf8');
      const value = origins.length ? origins.join(' ') : "'none'";
      const out = text.replace(/^(\s*Content-Security-Policy:.*\bframe-ancestors )[^;\n]*/m, `$1${value}`);
      if (out === text && !text.includes(`frame-ancestors ${value}`)) throw new Error('_headers has no frame-ancestors in its Content-Security-Policy');
      writeFileSync(file, out);
    },
  };
}

/**
 * Dev server only: the engine's test fixtures at /__fixtures/<name>.docx, so
 * browser checks can open them without a file picker.
 */
function fixtures(): Plugin {
  return {
    name: 'fixtures',
    apply: 'serve',
    configureServer(server) {
      server.middlewares.use('/__fixtures/', (req, res, next) => {
        const name = basename(decodeURIComponent((req.url ?? '').split('?')[0]));
        if (!/^[\w-]+\.docx$/.test(name)) return next();
        try {
          const bytes = readFileSync(resolve(__dirname, '../engine/tests/fixtures', name));
          res.setHeader('Content-Type', 'application/vnd.openxmlformats-officedocument.wordprocessingml.document');
          res.end(bytes);
        } catch {
          next();
        }
      });
    },
  };
}

export default defineConfig(({ mode }) => {
  const origins = embedOrigins(mode);
  return {
    define: { __EMBED_ORIGINS__: JSON.stringify(origins) },
    // Localhost only.
    server: {
      host: '127.0.0.1',
      port: 5210,
      strictPort: true,
      headers: { 'Content-Security-Policy': `frame-ancestors ${origins.length ? origins.join(' ') : "'none'"}` },
    },
    build: { target: 'es2022' },
    plugins: [frameAncestors(origins), fixtures()],
    test: { environment: 'node' },
  };
});
