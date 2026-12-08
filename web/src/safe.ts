// The last check before file values reach CSS or the browser: the engine
// already limits them (view.rs), and these limit them again, so a bug in
// one layer doesn't become markup or style injection.

const HEX = /^[0-9A-Fa-f]{6}$/;
const FONT = /^[A-Za-z0-9 ._-]{1,64}$/;

export function color(v: string | undefined): string | null {
  return v && HEX.test(v) ? `#${v}` : null;
}

const SERIF = /times|cambria|georgia|garamond|book|palatino|minion|serif|baskerville|didot|constantia/i;
const MONO = /courier|consol|mono|menlo|code/i;

/** A CSS font stack for a font name from the file: the name, if it's plain, then look-alikes. */
export function fontStack(name: string | undefined): string {
  const generic = name && MONO.test(name) ? 'ui-monospace, Menlo, monospace' : name && SERIF.test(name) ? 'Georgia, "Times New Roman", serif' : 'system-ui, -apple-system, "Segoe UI", Helvetica, Arial, sans-serif';
  const metric = name === 'Calibri' ? '"Carlito", ' : name === 'Cambria' ? '"Caladea", ' : '';
  return name && FONT.test(name) ? `"${name}", ${metric}${generic}` : generic;
}

/** A link the editor may open: http(s) or mailto, as an absolute URL. */
export function href(v: string | undefined): string | null {
  if (!v || !/^(https?:|mailto:)/i.test(v.trim())) return null;
  try {
    const u = new URL(v.trim());
    return u.protocol === 'http:' || u.protocol === 'https:' || u.protocol === 'mailto:' ? u.href : null;
  } catch {
    return null;
  }
}

/** A finite number within bounds, else the fallback. */
export function num(v: unknown, lo: number, hi: number, fallback: number): number {
  return typeof v === 'number' && Number.isFinite(v) && v >= lo && v <= hi ? v : fallback;
}

/** MIME types an image may be shown as. */
export const IMAGE_MIME = new Set(['image/png', 'image/jpeg', 'image/gif', 'image/bmp', 'image/webp']);
