// Blocks from the view, as DOM. Every string from the file is set as text
// (textContent, alt, title) and every style value goes through safe.ts and
// the CSSOM, never through HTML or CSS text.

import { color, fontStack, num } from './safe';
import type { Block, Border, Borders, Cell, ImageAtom, Inline, Look, OtherAtom, Para, Table, TextRun } from './types';

/** Images as blob: URLs, by story and relationship id. */
export type ImageSource = (story: string, rid: string) => string | null;

const isImage = (i: Inline): i is ImageAtom => 'img' in i;
const isOther = (i: Inline): i is OtherAtom => 'x' in i;

/** Apply a run's look to an element's style. */
export function applyLook(el: HTMLElement, l: Look) {
  const s = el.style;
  s.fontFamily = fontStack(l.f);
  const sz = num(l.sz, 1, 1638, 11);
  s.fontSize = `${l.va ? sz * 0.65 : sz}pt`;
  if (l.b) s.fontWeight = '700';
  if (l.i) s.fontStyle = 'italic';
  const deco: string[] = [];
  if (l.u) deco.push('underline');
  if (l.s) deco.push('line-through');
  if (deco.length) s.textDecorationLine = deco.join(' ');
  if (l.u === 'double') s.textDecorationStyle = 'double';
  else if (l.u === 'dotted' || l.u === 'dottedHeavy') s.textDecorationStyle = 'dotted';
  else if (l.u === 'dash' || l.u === 'dashLong' || l.u === 'dashedHeavy') s.textDecorationStyle = 'dashed';
  else if (l.u === 'wave' || l.u === 'wavyHeavy') s.textDecorationStyle = 'wavy';
  const c = color(l.c);
  if (c) s.color = c;
  const hl = color(l.hl);
  if (hl) s.backgroundColor = hl;
  if (l.va) s.verticalAlign = l.va === 'sup' ? 'super' : 'sub';
  if (l.caps) s.textTransform = 'uppercase';
  if (l.sc) s.fontVariant = 'small-caps';
  if (l.h) s.display = 'none';
}

function textSpan(r: TextRun): HTMLElement[] {
  // Page breaks get their own span so they take no room but keep their offset.
  const out: HTMLElement[] = [];
  let start = 0;
  const parts = r.t.split('\f');
  parts.forEach((part, i) => {
    if (part.length) {
      const s = document.createElement('span');
      s.dataset.o = String(r.o + start);
      s.dataset.n = String(part.length);
      applyLook(s, r);
      s.textContent = part;
      if (r.a) {
        s.classList.add('link');
        s.title = r.a;
        s.dataset.href = r.a;
      }
      if (r.fld) s.dataset.fld = r.fld;
      out.push(s);
    }
    start += part.length;
    if (i < parts.length - 1) {
      const b = document.createElement('span');
      b.className = 'brk';
      b.dataset.o = String(r.o + start);
      b.dataset.n = '1';
      b.dataset.atom = '1';
      b.title = 'Page break';
      out.push(b);
      start += 1;
    }
  });
  return out;
}

function atomSpan(a: ImageAtom | OtherAtom, images: ImageSource): HTMLElement {
  if (isImage(a)) {
    const w = num(a.w, 1, 10000, 16);
    const h = num(a.h, 1, 10000, 16);
    const src = images(a.story, a.img);
    let el: HTMLElement;
    if (src) {
      const img = document.createElement('img');
      img.src = src;
      img.alt = a.alt;
      img.draggable = false;
      el = img;
    } else {
      el = document.createElement('span');
      el.className = 'noimg';
      el.title = a.alt || 'Picture';
    }
    el.classList.add('atom', 'pic');
    if (a.float) el.classList.add('float');
    el.style.width = `${w}px`;
    el.style.height = `${h}px`;
    el.dataset.o = String(a.o);
    el.dataset.n = '1';
    el.dataset.atom = '1';
    return el;
  }
  const s = document.createElement('span');
  applyLook(s, a);
  s.className = `atom x-${/^[a-z]+$/.test(a.cls) ? a.cls : 'other'}`;
  s.textContent = a.x || '□';
  if (a.cls === 'page' || a.cls === 'pages') s.dataset.fld = a.cls === 'page' ? 'PAGE' : 'NUMPAGES';
  s.dataset.o = String(a.o);
  s.dataset.n = '1';
  s.dataset.atom = '1';
  s.contentEditable = 'false';
  return s;
}

export function renderPara(p: Para, images: ImageSource): HTMLElement {
  const el = document.createElement('div');
  el.className = 'p';
  el.dataset.p = p.id;
  if (p.s && /^[A-Za-z0-9_-]{1,64}$/.test(p.s)) el.dataset.style = p.s;
  if (p.kn) el.dataset.kn = '1';
  if (p.pb) el.dataset.pb = '1';
  const s = el.style;
  s.paddingTop = `${num(p.sb, 0, 2000, 0)}px`;
  s.paddingBottom = `${num(p.sa, 0, 2000, 0)}px`;
  s.paddingLeft = `${Math.max(0, num(p.l, -2000, 4000, 0))}px`;
  s.paddingRight = `${Math.max(0, num(p.r, -2000, 4000, 0))}px`;
  s.textIndent = `${num(p.fi, -4000, 4000, 0)}px`;
  if (p.jc) s.textAlign = p.jc === 'both' ? 'justify' : p.jc;
  const size = num(p.m.sz, 1, 1638, 11);
  // Word's single line is about 1.17 of the font size for common fonts.
  if (p.lx) s.lineHeight = `${num(p.lx, 1, 2000, 16)}px`;
  else if (p.lh) s.lineHeight = String(num(p.lh, 0.1, 20, 1) * 1.17);
  else if (p.ll) s.lineHeight = `max(${num(p.ll, 1, 2000, 16)}px, ${(size * 1.17 * 4) / 3}px)`;
  else s.lineHeight = '1.17';
  const bg = color(p.bg);
  if (bg) s.backgroundColor = bg;
  applyLook(el, { ...p.m, b: undefined, i: undefined, u: undefined, s: undefined, hl: undefined, h: undefined });
  if (p.lbl) {
    const l = document.createElement('span');
    l.className = 'lbl';
    applyLook(l, p.lbl);
    l.textContent = p.lbl.t;
    // The label hangs in the indent; text starts at the next tab stop.
    if (p.lbl.suff === 'tab' && p.fi < 0) l.style.minWidth = `${-p.fi}px`;
    else if (p.lbl.suff === 'space') l.textContent += ' ';
    l.style.textIndent = '0';
    el.append(l);
  }
  for (const r of p.runs) {
    if (isImage(r) || isOther(r)) el.append(atomSpan(r, images));
    else el.append(...textSpan(r));
  }
  const eol = document.createElement('span');
  eol.className = 'eol';
  eol.dataset.o = String(p.len);
  eol.dataset.n = '0';
  applyLook(eol, p.m);
  eol.textContent = '​';
  el.append(eol);
  return el;
}

function borderCss(b: Border | undefined): string | null {
  if (!b) return null;
  const w = num(b[0], 0.5, 20, 1);
  const c = color(b[1]) ?? '#000000';
  return `${w}px solid ${c}`;
}

/** The cells of a row with the grid column each starts at. */
function placed(t: Table) {
  return t.rows.map((row) => {
    let g = 0;
    return row.cells.map((c) => {
      const at = g;
      g += num(c.span, 1, 63, 1);
      return { c, at };
    });
  });
}

export function renderTable(t: Table, images: ImageSource): HTMLTableElement {
  const table = document.createElement('table');
  table.className = 'tbl';
  table.dataset.t = t.id;
  const cols = t.cols.map((c) => num(c, 0, 5000, 48));
  const colgroup = document.createElement('colgroup');
  for (const c of cols) {
    const col = document.createElement('col');
    col.style.width = `${c}px`;
    colgroup.append(col);
  }
  table.append(colgroup);
  const width = cols.reduce((a, b) => a + b, 0);
  if (width > 0) table.style.width = `${width}px`;
  const pad = num(t.pad, 0, 200, 7.2);
  if (t.jc === 'center') table.style.marginLeft = table.style.marginRight = 'auto';
  else if (t.jc === 'right') table.style.marginLeft = 'auto';
  else table.style.marginLeft = `${num(t.ind ?? 0, -2000, 2000, 0) - pad}px`;
  const grid = placed(t);
  const ncols = Math.max(cols.length, ...grid.map((r) => (r.length ? r[r.length - 1].at + num(r[r.length - 1].c.span, 1, 63, 1) : 0)));
  const tb = document.createElement('tbody');
  grid.forEach((row, ri) => {
    const tr = document.createElement('tr');
    for (const { c, at } of row) {
      if (c.vm === 'c') continue;
      const td = document.createElement('td');
      td.dataset.c = c.id;
      const span = num(c.span, 1, 63, 1);
      if (span > 1) td.colSpan = span;
      if (c.vm === 'r') {
        let n = 1;
        for (let k = ri + 1; k < grid.length; k++) {
          const below = grid[k].find((x) => x.at === at);
          if (below?.c.vm === 'c') n++;
          else break;
        }
        if (n > 1) td.rowSpan = n;
      }
      cellBorders(td, t.bd, c.bd, ri === 0, ri + (td.rowSpan || 1) >= grid.length, at === 0, at + span >= ncols);
      td.style.padding = `0 ${pad}px`;
      const bg = color(c.bg);
      if (bg) td.style.backgroundColor = bg;
      td.style.verticalAlign = c.va === 'center' ? 'middle' : c.va === 'bottom' ? 'bottom' : 'top';
      for (const b of c.blocks) td.append(...renderFlow(b, images));
      tr.append(td);
    }
    tb.append(tr);
  });
  table.append(tb);
  return table;
}

function cellBorders(td: HTMLElement, tb: Borders | undefined, cb: Borders | undefined, top: boolean, bottom: boolean, left: boolean, right: boolean) {
  const pick = (own: Border | undefined, outer: Border | undefined, inner: Border | undefined, edge: boolean) => (own !== undefined ? own : edge ? outer : inner);
  const sides: [keyof CSSStyleDeclaration & string, Border | undefined][] = [
    ['borderTop', pick(cb?.t, tb?.t, tb?.h, top)],
    ['borderBottom', pick(cb?.b, tb?.b, tb?.h, bottom)],
    ['borderLeft', pick(cb?.l, tb?.l, tb?.v, left)],
    ['borderRight', pick(cb?.r, tb?.r, tb?.v, right)],
  ];
  let any = false;
  for (const [prop, b] of sides) {
    const css = borderCss(b);
    if (css) {
      (td.style as unknown as Record<string, string>)[prop] = css;
      any = true;
    }
  }
  // No borders at all: show light gridlines while editing, as word processors do.
  if (!any) td.classList.add('gridline');
}

/** A block as the elements that flow down a page (content controls open up into their children). */
export function renderFlow(b: Block, images: ImageSource): HTMLElement[] {
  switch (b.t) {
    case 'p':
      return [renderPara(b, images)];
    case 'tbl':
      return [renderTable(b, images)];
    case 'box':
      return b.blocks.flatMap((x) => renderFlow(x, images));
    default:
      return [];
  }
}

/** Every paragraph id in a block, in order. */
export function paraIds(b: Block, out: string[] = []): string[] {
  if (b.t === 'p') out.push(b.id);
  else if (b.t === 'tbl') for (const r of b.rows) for (const c of r.cells) for (const x of c.blocks) paraIds(x, out);
  else if (b.t === 'box') for (const x of b.blocks) paraIds(x, out);
  return out;
}

/** Every paragraph in a block, in order. */
export function paras(b: Block, out: Para[] = []): Para[] {
  if (b.t === 'p') out.push(b);
  else if (b.t === 'tbl') for (const r of b.rows) for (const c of r.cells) for (const x of c.blocks) paras(x, out);
  else if (b.t === 'box') for (const x of b.blocks) paras(x, out);
  return out;
}

export type { Cell };
