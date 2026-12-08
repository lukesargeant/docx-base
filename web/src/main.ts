// The editor: pages, caret and selection, keyboard and mouse, the ribbon,
// undo, open and save. Every edit goes through `run(cmd)`, which asks the
// engine for operations, records their undo, and redraws what changed.

import './style.css';

import { caretRect, nextWord, paraEls, paraRects, posFromPoint, wordAt } from './caret';
import { embedded, startEmbed, type Embed } from './embed';
import { Engine } from './engine';
import { History } from './history';
import { Layout } from './layout';
import { paraIds, paras } from './render';
import { href as safeHref, IMAGE_MIME } from './safe';
import * as store from './store';
import { Sync } from './sync';
import type { Peer } from './protocol';
import type { Block, Op, Para, Pos, RunSet, Section, TextRun, View } from './types';

const DOCX_TYPE = 'application/vnd.openxmlformats-officedocument.wordprocessingml.document';
const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

const pagesEl = $('pages');
const overlay = $('overlay');
const scroller = $('scroller');
const input = $<HTMLTextAreaElement>('input');
const statusEl = $('status');
const statsEl = $('stats');
const docnameEl = $('docname');

let engine: Engine;
let layout: Layout;
const history = new History();
const isEmbedded = embedded(location.search);
let embed: Embed | null = null;
let readOnly = false;
let docName = 'Document.docx';

// ---- Document state, as the engine last showed it ---------------------------------

let rev = 0;
const blocks = new Map<string, Block>();
let stories: View['stories'] = {};
let sections: Section[] = [];
let styleList: [string, string][] = [];
/** Paragraph id → paragraph JSON, story, and index in that story's order. */
const paraMap = new Map<string, { p: Para; story: string; i: number; cell: string | null }>();
const storyOrder = new Map<string, string[]>();

function refresh(full = false) {
  const v = engine.view(full ? 0 : rev);
  if (full) blocks.clear();
  rev = v.rev;
  for (const [id, b] of Object.entries(v.blocks)) blocks.set(id, b);
  stories = v.stories;
  sections = v.sections;
  styleList = v.styles;
  paraMap.clear();
  storyOrder.clear();
  for (const [sid, s] of Object.entries(stories)) {
    const ids: string[] = [];
    for (const [bid] of s.order) {
      const b = blocks.get(bid);
      if (!b) continue;
      const walk = (x: Block, cell: string | null) => {
        if (x.t === 'p') {
          paraMap.set(x.id, { p: x, story: sid, i: ids.length, cell });
          ids.push(x.id);
        } else if (x.t === 'tbl') for (const r of x.rows) for (const c of r.cells) for (const y of c.blocks) walk(y, c.id);
        else if (x.t === 'box') for (const y of x.blocks) walk(y, cell);
      };
      walk(b, null);
    }
    storyOrder.set(sid, ids);
  }
  layout.update(stories.body.order, blocks, sections, headersFor);
  fillStyles();
  showStats();
}

function headersFor(sect: number, _page: number, first: boolean): { hdr: Block[]; ftr: Block[] } {
  const s = sections[sect];
  const pick = (a: string | null, b: string | null) => (first && s.tp && b ? b : a);
  const storyBlocks = (id: string | null) => (id && stories[id] ? stories[id].order.map(([b]) => blocks.get(b)).filter((b): b is Block => !!b) : []);
  return { hdr: storyBlocks(pick(s.hdr, s.hdr1)), ftr: storyBlocks(pick(s.ftr, s.ftr1)) };
}

// ---- Images ---------------------------------------------------------------------

const imageUrls = new Map<string, string | null>();
function imageUrl(story: string, rid: string): string | null {
  const key = `${story}\n${rid}`;
  if (imageUrls.has(key)) return imageUrls.get(key)!;
  const img = engine.image(story, rid);
  const url = img && IMAGE_MIME.has(img.mime) ? URL.createObjectURL(new Blob([img.bytes as BlobPart], { type: img.mime })) : null;
  imageUrls.set(key, url);
  return url;
}

function forgetImages() {
  for (const u of imageUrls.values()) if (u) URL.revokeObjectURL(u);
  imageUrls.clear();
}

// ---- Selection -----------------------------------------------------------------------

let anchor: Pos = { p: '', o: 0 };
let focus: Pos = { p: '', o: 0 };
let pending: RunSet | null = null;
let goalX: number | null = null;
let pageHint: number | undefined;

const info = (p: string) => paraMap.get(p);
const cmp = (a: Pos, b: Pos) => {
  const ia = info(a.p)?.i ?? 0;
  const ib = info(b.p)?.i ?? 0;
  return ia !== ib ? ia - ib : a.o - b.o;
};
const ordered = (): [Pos, Pos] => (cmp(anchor, focus) <= 0 ? [anchor, focus] : [focus, anchor]);
const collapsed = () => anchor.p === focus.p && anchor.o === focus.o;
const paraText = (p: Para) => {
  let s = '';
  for (const r of p.runs) s = s.padEnd(r.o, '￼') + ('t' in r ? r.t : '￼');
  return s.padEnd(p.len, '￼');
};

function setSel(a: Pos, f: Pos = a, keepGoal = false) {
  const clamp = (x: Pos): Pos => {
    const i = info(x.p);
    if (!i) {
      const first = storyOrder.get('body')?.[0] ?? '';
      return { p: first, o: 0 };
    }
    return { p: x.p, o: Math.max(0, Math.min(x.o, i.p.len)) };
  };
  anchor = clamp(a);
  focus = clamp(f);
  if (!keepGoal) goalX = null;
  pending = null;
  history.seal();
  draw();
  showRibbon();
}

function draw() {
  overlay.replaceChildren();
  const base = $('canvas').getBoundingClientRect();
  const put = (r: DOMRect, cls: string) => {
    const d = document.createElement('div');
    d.className = cls;
    d.style.left = `${r.left - base.left}px`;
    d.style.top = `${r.top - base.top}px`;
    d.style.width = `${Math.max(cls === 'caret' ? 0 : 1, r.width)}px`;
    d.style.height = `${r.height}px`;
    overlay.append(d);
  };
  if (!collapsed()) {
    const [a, b] = ordered();
    const story = info(a.p)?.story ?? 'body';
    const ids = storyOrder.get(story) ?? [];
    const i0 = info(a.p)?.i ?? 0;
    const i1 = info(b.p)?.i ?? 0;
    for (let i = i0; i <= i1; i++) {
      const id = ids[i];
      const p = info(id)?.p;
      if (!p) continue;
      const from = i === i0 ? a.o : 0;
      const to = i === i1 ? b.o : p.len;
      for (const r of paraRects(pagesEl, id, from, to, i !== i1)) put(r, 'sel');
    }
  }
  const r = caretRect(pagesEl, focus, pageHint);
  if (r) {
    put(new DOMRect(r.left, r.top, 0, r.height), 'caret');
    // The hidden input follows the caret, so input method windows appear there.
    input.style.left = `${r.left - base.left}px`;
    input.style.top = `${r.top - base.top}px`;
  }
  overlay.classList.toggle('blink', collapsed());
  peers.forEach((p, i) => {
    if (!p.sel || !info(p.sel.p)) return;
    const pr = caretRect(pagesEl, p.sel);
    if (!pr) return;
    const d = document.createElement('div');
    d.className = 'peer';
    d.style.setProperty('--peer', `hsl(${(i * 137 + 20) % 360} 70% 45%)`);
    d.style.left = `${pr.left - base.left}px`;
    d.style.top = `${pr.top - base.top}px`;
    d.style.height = `${pr.height}px`;
    d.dataset.name = p.name || 'Guest';
    overlay.append(d);
  });
  if (sync && (lastSent?.p !== focus.p || lastSent.o !== focus.o)) {
    lastSent = { ...focus };
    sync.select(focus);
  }
}

function scrollToCaret() {
  const r = caretRect(pagesEl, focus, pageHint);
  if (!r) return;
  const s = scroller.getBoundingClientRect();
  if (r.top < s.top + 8) scroller.scrollTop -= s.top + 8 - r.top;
  else if (r.bottom > s.bottom - 8) scroller.scrollTop += r.bottom - (s.bottom - 8);
  draw();
}

// ---- Running commands -------------------------------------------------------------------

function status(msg: string, error = false) {
  statusEl.textContent = msg;
  statusEl.classList.toggle('err', error);
}

function changed() {
  embed?.dirty(history.dirty());
  $<HTMLButtonElement>('undo').disabled = !history.canUndo();
  $<HTMLButtonElement>('redo').disabled = !history.canRedo();
  if (!isEmbedded) persistSoon();
}

/** Run an editor command; returns false if the engine refused it. */
function run(cmd: Record<string, unknown>, kind: 'typing' | 'other' = 'other'): boolean {
  if (readOnly) return false;
  const before = { ...focus };
  let done;
  try {
    done = engine.command(cmd);
  } catch (e) {
    status(e instanceof Error ? e.message : String(e), true);
    return false;
  }
  if (!done.ops.length) {
    if (done.caret) setSel(done.caret);
    return true;
  }
  refresh();
  void sync?.sent(done.ops);
  const caret = done.caret ?? focus;
  history.push(done.undo, before, caret, kind);
  const keepPending = pending;
  setSel(caret);
  if (kind === 'typing') pending = keepPending;
  scrollToCaret();
  changed();
  status('');
  return true;
}

function undo(redo = false) {
  if (readOnly) return;
  const apply = (ops: Op[]) => {
    const back = engine.apply(ops);
    void sync?.sent(ops);
    return back;
  };
  try {
    const caret = redo ? history.redo(apply) : history.undo(apply);
    if (caret === undefined) return;
    refresh();
    if (caret) setSel(caret);
    else setSel(focus);
    scrollToCaret();
    changed();
  } catch (e) {
    status(e instanceof Error ? e.message : String(e), true);
  }
}

function insertText(text: string) {
  const [a, b] = ordered();
  run({ cmd: 'insert', from: a, to: b, text, ...(pending ? { set: pending } : {}) }, text.includes(' ') ? 'other' : 'typing');
}

function deleteSel() {
  const [a, b] = ordered();
  run({ cmd: 'delete', from: a, to: b });
}

// ---- Moving ---------------------------------------------------------------------------

function prevPara(id: string): string | null {
  const i = info(id);
  if (!i) return null;
  return storyOrder.get(i.story)?.[i.i - 1] ?? null;
}
function nextPara(id: string): string | null {
  const i = info(id);
  if (!i) return null;
  return storyOrder.get(i.story)?.[i.i + 1] ?? null;
}

/** One unit left or right, across paragraph ends; a surrogate pair is one step. */
function step(pos: Pos, dir: 1 | -1, word: boolean): Pos {
  const p = info(pos.p)?.p;
  if (!p) return pos;
  const text = paraText(p);
  if (dir < 0) {
    if (pos.o === 0) {
      const prev = prevPara(pos.p);
      return prev ? { p: prev, o: info(prev)!.p.len } : pos;
    }
    if (word) return { p: pos.p, o: nextWord(text, pos.o, -1) };
    const pair = pos.o >= 2 && /[\udc00-\udfff]/.test(text[pos.o - 1]) && /[\ud800-\udbff]/.test(text[pos.o - 2]);
    return { p: pos.p, o: pos.o - (pair ? 2 : 1) };
  }
  if (pos.o >= p.len) {
    const next = nextPara(pos.p);
    return next ? { p: next, o: 0 } : pos;
  }
  if (word) return { p: pos.p, o: nextWord(text, pos.o, 1) };
  const pair = /[\ud800-\udbff]/.test(text[pos.o]) && /[\udc00-\udfff]/.test(text[pos.o + 1] ?? '');
  return { p: pos.p, o: pos.o + (pair ? 2 : 1) };
}

/** Up or down a line, keeping the caret's column. */
function vertical(pos: Pos, dir: 1 | -1): Pos {
  const r = caretRect(pagesEl, pos, pageHint);
  if (!r) return pos;
  if (goalX === null) goalX = r.left;
  for (let dy = 2; dy < r.height * 3; dy += r.height / 2) {
    const hit = posFromPoint(goalX, dir < 0 ? r.top - dy : r.bottom + dy);
    if (hit && info(hit.p) && info(hit.p)!.story === info(pos.p)!.story && (hit.p !== pos.p || hit.o !== pos.o)) {
      const c = cmp(hit, pos);
      // It must be on another line, not the same line's padding.
      const hr = caretRect(pagesEl, hit, pageHint);
      const otherLine = !!hr && (dir > 0 ? hr.top >= r.bottom - 2 : hr.bottom <= r.top + 2);
      if (otherLine && ((dir < 0 && c < 0) || (dir > 0 && c > 0))) return hit;
    }
  }
  // Past a gap (between pages, around a table): go to the next paragraph's nearest line.
  const other = dir < 0 ? prevPara(pos.p) : nextPara(pos.p);
  if (!other) return dir < 0 ? { p: pos.p, o: 0 } : { p: pos.p, o: info(pos.p)!.p.len };
  const el = paraEls(pagesEl, other)[0];
  if (el) {
    el.scrollIntoView({ block: 'nearest' });
    const b = el.getBoundingClientRect();
    const hit = posFromPoint(goalX, dir < 0 ? b.bottom - 4 : b.top + 4);
    if (hit && hit.p === other) return hit;
  }
  return { p: other, o: dir < 0 ? info(other)!.p.len : 0 };
}

/** The start or end of the caret's line. */
function lineEdge(pos: Pos, end: boolean): Pos {
  const r = caretRect(pagesEl, pos, pageHint);
  const el = paraEls(pagesEl, pos.p)[0];
  if (!r || !el) return pos;
  const b = el.getBoundingClientRect();
  const hit = posFromPoint(end ? b.right - 1 : b.left + 1, r.top + r.height / 2);
  if (hit && hit.p === pos.p) {
    // At a wrap, the end of a line is just before the next line's first character.
    return hit;
  }
  return { p: pos.p, o: end ? info(pos.p)!.p.len : 0 };
}

// ---- Keyboard -----------------------------------------------------------------------

const mod = (e: KeyboardEvent) => (navigator.platform.startsWith('Mac') ? e.metaKey : e.ctrlKey);

input.addEventListener('keydown', (e) => {
  if (e.isComposing) return;
  const m = mod(e);
  const k = e.key;
  const move = (to: Pos, keepGoal = false) => {
    setSel(e.shiftKey ? anchor : to, to, keepGoal);
    scrollToCaret();
  };
  if (k === 'ArrowLeft' || k === 'ArrowRight') {
    e.preventDefault();
    const dir = k === 'ArrowLeft' ? -1 : 1;
    if (!e.shiftKey && !collapsed()) return move(ordered()[dir < 0 ? 0 : 1]);
    if (m && navigator.platform.startsWith('Mac')) return move(lineEdge(focus, dir > 0));
    return move(step(focus, dir, e.altKey || (m && !navigator.platform.startsWith('Mac'))));
  }
  if (k === 'ArrowUp' || k === 'ArrowDown') {
    e.preventDefault();
    if (m) {
      const ids = storyOrder.get(info(focus.p)?.story ?? 'body') ?? [];
      return move(k === 'ArrowUp' ? { p: ids[0], o: 0 } : { p: ids[ids.length - 1], o: info(ids[ids.length - 1])!.p.len });
    }
    return move(vertical(focus, k === 'ArrowUp' ? -1 : 1), true);
  }
  if (k === 'Home' || k === 'End') {
    e.preventDefault();
    return move(lineEdge(focus, k === 'End'));
  }
  if (m && k.toLowerCase() === 'a') {
    e.preventDefault();
    const ids = storyOrder.get(info(focus.p)?.story ?? 'body') ?? [];
    const last = ids[ids.length - 1];
    setSel({ p: ids[0], o: 0 }, { p: last, o: info(last)!.p.len });
    return;
  }
  if (m && k.toLowerCase() === 'z') {
    e.preventDefault();
    return undo(e.shiftKey);
  }
  if (m && k.toLowerCase() === 'y') {
    e.preventDefault();
    return undo(true);
  }
  if (m && k.toLowerCase() === 's') {
    e.preventDefault();
    return save();
  }
  if (m && k.toLowerCase() === 'o' && !isEmbedded) {
    e.preventDefault();
    return $('picker').click();
  }
  if (m && !e.altKey && ['b', 'i', 'u'].includes(k.toLowerCase())) {
    e.preventDefault();
    return toggle(k.toLowerCase() as 'b' | 'i' | 'u');
  }
  if (m && e.shiftKey && k.toLowerCase() === 'x') {
    e.preventDefault();
    return toggle('s');
  }
  if (m && ['e', 'l', 'r', 'j'].includes(k.toLowerCase())) {
    e.preventDefault();
    const jc = ({ e: 'center', l: 'left', r: 'right', j: 'both' } as const)[k.toLowerCase() as 'e' | 'l' | 'r' | 'j'];
    return paraSet({ jc });
  }
  if (readOnly) return;
  if (k === 'Backspace' || k === 'Delete') {
    e.preventDefault();
    if (!collapsed()) return deleteSel();
    const p = info(focus.p)?.p;
    if (k === 'Backspace' && focus.o === 0 && p?.lbl) return paraSet({ list: null });
    const other = step(focus, k === 'Backspace' ? -1 : 1, e.altKey);
    if (other.p === focus.p && other.o === focus.o) return;
    const [a, b] = cmp(other, focus) < 0 ? [other, focus] : [focus, other];
    return void run({ cmd: 'delete', from: a, to: b }, 'other');
  }
  if (k === 'Enter') {
    e.preventDefault();
    if (m) return insertText('\f ');
    return insertText(e.shiftKey ? '\n' : ' ');
  }
  if (k === 'Tab') {
    e.preventDefault();
    const i = info(focus.p);
    if (i?.cell) {
      // Next or previous cell.
      const ids = storyOrder.get(i.story) ?? [];
      const dir = e.shiftKey ? -1 : 1;
      for (let j = i.i + dir; j >= 0 && j < ids.length; j += dir) {
        const c = info(ids[j])!.cell;
        if (c !== i.cell) {
          const target = dir > 0 ? ids[j] : ids.slice(0, j + 1).reverse().find((x) => info(x)!.cell === c)!;
          setSel({ p: target, o: 0 }, { p: target, o: info(target)!.p.len });
          return scrollToCaret();
        }
      }
      return;
    }
    if (i?.p.lbl && focus.o === 0 && collapsed()) return paraSet({ indent: e.shiftKey ? -1 : 1 });
    return insertText('\t');
  }
});

input.addEventListener('input', (e) => {
  if ((e as InputEvent).isComposing) return;
  const text = input.value;
  input.value = '';
  if (text && !readOnly) insertText(text.replace(/\r\n?|\n/g, ' '));
});

input.addEventListener('compositionend', (e) => {
  input.value = '';
  if (e.data && !readOnly) insertText(e.data);
});

input.addEventListener('copy', (e) => {
  e.preventDefault();
  if (!collapsed()) e.clipboardData?.setData('text/plain', engine.textOf(...ordered()));
});

input.addEventListener('cut', (e) => {
  e.preventDefault();
  if (collapsed()) return;
  e.clipboardData?.setData('text/plain', engine.textOf(...ordered()));
  deleteSel();
});

input.addEventListener('paste', (e) => {
  e.preventDefault();
  const t = e.clipboardData?.getData('text/plain');
  if (t) insertText(t.replace(/\r\n?|\n/g, ' '));
});

// ---- Mouse --------------------------------------------------------------------------

let dragging = false;
let clicks = 0;
let lastClick = 0;

pagesEl.addEventListener('mousedown', (e) => {
  if (e.button !== 0) return;
  e.preventDefault();
  input.focus({ preventScroll: true });
  const target = e.target as HTMLElement;
  const link = target.closest<HTMLElement>('.link');
  if (link && (e.metaKey || e.ctrlKey)) {
    const h = safeHref(link.dataset.href);
    if (h) window.open(h, '_blank', 'noopener,noreferrer');
    return;
  }
  const page = target.closest<HTMLElement>('.page');
  pageHint = page ? Number(page.dataset.page) : undefined;
  const pos = hitTest(e.clientX, e.clientY, page);
  if (!pos) return;
  const now = Date.now();
  clicks = now - lastClick < 400 ? clicks + 1 : 1;
  lastClick = now;
  const p = info(pos.p)?.p;
  if (target.classList.contains('pic') && p) return setSel({ p: pos.p, o: Number(target.dataset.o) }, { p: pos.p, o: Number(target.dataset.o) + 1 });
  if (clicks === 2 && p) {
    const [a, b] = wordAt(paraText(p), pos.o);
    return setSel({ p: pos.p, o: a }, { p: pos.p, o: b });
  }
  if (clicks >= 3 && p) return setSel({ p: pos.p, o: 0 }, { p: pos.p, o: p.len });
  if (e.shiftKey && info(anchor.p)?.story === info(pos.p)?.story) setSel(anchor, pos);
  else setSel(pos);
  dragging = true;
});

window.addEventListener('mousemove', (e) => {
  if (!dragging) return;
  const pos = hitTest(e.clientX, e.clientY, null);
  if (pos && info(pos.p)?.story === info(anchor.p)?.story) setSel(anchor, pos);
});
window.addEventListener('mouseup', () => (dragging = false));

/** The position at a point; in a page's margins, the nearest paragraph's. */
function hitTest(x: number, y: number, page: HTMLElement | null): Pos | null {
  const hit = posFromPoint(x, y);
  if (hit && info(hit.p)) return hit;
  const scope = page ?? (document.elementFromPoint(x, y) as HTMLElement | null)?.closest<HTMLElement>('.page');
  if (!scope) return null;
  let best: { el: HTMLElement; d: number } | null = null;
  for (const el of Array.from(scope.querySelectorAll<HTMLElement>('.body [data-p]'))) {
    const r = el.getBoundingClientRect();
    const d = y < r.top ? r.top - y : y > r.bottom ? y - r.bottom : 0;
    if (!best || d < best.d) best = { el, d };
  }
  if (!best) return null;
  const r = best.el.getBoundingClientRect();
  const yy = Math.min(Math.max(y, r.top + 2), r.bottom - 2);
  const xx = Math.min(Math.max(x, r.left + 1), r.right - 1);
  const inner = posFromPoint(xx, yy);
  return inner && info(inner.p) ? inner : { p: best.el.dataset.p!, o: y > r.bottom ? info(best.el.dataset.p!)?.p.len ?? 0 : 0 };
}

// ---- Formatting and the ribbon ---------------------------------------------------------

/** The run the caret's formatting comes from: the character before it. */
function lookAt(pos: Pos): TextRun | null {
  const p = info(pos.p)?.p;
  if (!p) return null;
  let best: TextRun | null = null;
  for (const r of p.runs) {
    if (!('t' in r)) continue;
    if (r.o < pos.o || (r.o === pos.o && !best)) best = r;
    if (r.o >= pos.o && best) break;
  }
  return best ?? ({ ...p.m, o: 0, t: '' } as TextRun);
}

function format(set: RunSet) {
  if (collapsed()) {
    pending = { ...(pending ?? {}), ...set };
    showRibbon();
    return;
  }
  const [a, b] = ordered();
  const keep = { a: { ...anchor }, f: { ...focus } };
  if (run({ cmd: 'format', from: a, to: b, set })) setSel(keep.a, keep.f);
}

function toggle(k: 'b' | 'i' | 'u' | 's') {
  const l = lookAt(ordered()[0]);
  const on = pending && k in pending ? !!pending[k] : !!l?.[k];
  format({ [k]: !on });
}

function paraSet(set: Record<string, unknown>) {
  const [a, b] = ordered();
  const keep = { a: { ...anchor }, f: { ...focus } };
  if (run({ cmd: 'para', from: a, to: b, set })) setSel(keep.a, keep.f);
}

const fontSel = $<HTMLSelectElement>('font');
const sizeSel = $<HTMLSelectElement>('size');
const styleSel = $<HTMLSelectElement>('pstyle');

function fillStyles() {
  const current = Array.from(styleSel.options).map((o) => o.value).join('\n');
  const next = styleList.map(([id]) => id).join('\n');
  if (current === next) return;
  styleSel.replaceChildren(
    ...styleList.map(([id, name]) => {
      const o = document.createElement('option');
      o.value = id;
      o.textContent = name;
      return o;
    }),
  );
}

function showRibbon() {
  const l = { ...(lookAt(focus) ?? {}), ...(pending ?? {}) } as Record<string, unknown>;
  const p = info(focus.p)?.p;
  for (const k of ['b', 'i', 'u', 's']) document.querySelector(`[data-flag="${k}"]`)?.setAttribute('aria-pressed', String(!!l[k]));
  const font = typeof l.font === 'string' ? l.font : typeof l.f === 'string' ? l.f : '';
  if (font && !Array.from(fontSel.options).some((o) => o.value === font)) {
    const o = document.createElement('option');
    o.value = font;
    o.textContent = font;
    fontSel.append(o);
  }
  fontSel.value = font;
  const sz = typeof l.sz === 'number' ? (pending?.sz ? pending.sz / 2 : l.sz) : 11;
  const szText = String(Math.round(sz * 2) / 2);
  if (!Array.from(sizeSel.options).some((o) => o.value === szText)) {
    const o = document.createElement('option');
    o.value = o.textContent = szText;
    sizeSel.append(o);
  }
  sizeSel.value = szText;
  const jc = p?.jc ?? 'left';
  document.querySelectorAll<HTMLElement>('[data-jc]').forEach((b) => b.setAttribute('aria-pressed', String(b.dataset.jc === jc)));
  styleSel.value = p?.s ?? '';
  const lbl = p?.lbl?.t ?? '';
  const isNum = /[0-9A-Za-z]/.test(lbl);
  $('bullets').setAttribute('aria-pressed', String(!!p?.lbl && !isNum));
  $('numbers').setAttribute('aria-pressed', String(!!p?.lbl && isNum));
  const inTable = !!info(focus.p)?.cell;
  document.querySelectorAll<HTMLElement>('.tblonly').forEach((b) => ((b as HTMLButtonElement).disabled = !inTable));
}

// The ribbon's controls act on the selection; they never take focus from the page.
document.getElementById('tools')!.addEventListener('mousedown', (e) => {
  const t = e.target as HTMLElement;
  if (!t.closest('select, input')) e.preventDefault();
});

document.querySelectorAll<HTMLElement>('[data-flag]').forEach((b) => b.addEventListener('click', () => toggle(b.dataset.flag as 'b' | 'i' | 'u' | 's')));
document.querySelectorAll<HTMLElement>('[data-jc]').forEach((b) => b.addEventListener('click', () => paraSet({ jc: b.dataset.jc })));
$('bullets').addEventListener('click', () => paraSet({ list: 'bullet' }));
$('numbers').addEventListener('click', () => paraSet({ list: 'number' }));
$('outdent').addEventListener('click', () => paraSet({ indent: -1 }));
$('indent').addEventListener('click', () => paraSet({ indent: 1 }));
fontSel.addEventListener('change', () => {
  format({ font: fontSel.value });
  input.focus();
});
sizeSel.addEventListener('change', () => {
  format({ sz: Math.round(Number(sizeSel.value) * 2) });
  input.focus();
});
styleSel.addEventListener('change', () => {
  paraSet({ style: styleSel.value });
  input.focus();
});
const colorIn = $<HTMLInputElement>('color');
colorIn.addEventListener('input', () => {
  $('color-sw').style.backgroundColor = colorIn.value;
});
colorIn.addEventListener('change', () => {
  format({ color: colorIn.value.slice(1).toUpperCase() });
  input.focus();
});
$('highlight').addEventListener('click', () => {
  const l = lookAt(ordered()[0]);
  format({ hl: l?.hl ? null : 'yellow' });
});
$('clearfmt').addEventListener('click', () => format({ b: false, i: false, u: false, s: false, color: null, hl: null, font: null, sz: null, va: 'baseline' }));
$('undo').addEventListener('click', () => undo());
$('redo').addEventListener('click', () => undo(true));

// Ribbon tabs.
document.querySelectorAll<HTMLButtonElement>('#rtabs [data-tab]').forEach((t) =>
  t.addEventListener('click', () => {
    document.querySelectorAll<HTMLButtonElement>('#rtabs [data-tab]').forEach((x) => x.setAttribute('aria-selected', String(x === t)));
    document.querySelectorAll<HTMLElement>('#tools .rgroup').forEach((g) => (g.hidden = g.dataset.tab !== t.dataset.tab));
    input.focus();
  }),
);

// Insert: table, picture, page break.
const grid = $('tgrid');
const gridLabel = $('tgrid-label');
for (let r = 1; r <= 8; r++)
  for (let c = 1; c <= 10; c++) {
    const cell = document.createElement('button');
    cell.type = 'button';
    cell.dataset.r = String(r);
    cell.dataset.c = String(c);
    cell.setAttribute('aria-label', `${r} by ${c} table`);
    grid.append(cell);
  }
grid.addEventListener('mouseover', (e) => {
  const t = (e.target as HTMLElement).closest<HTMLElement>('[data-r]');
  if (!t) return;
  const R = Number(t.dataset.r);
  const C = Number(t.dataset.c);
  grid.querySelectorAll<HTMLElement>('[data-r]').forEach((x) => x.classList.toggle('on', Number(x.dataset.r) <= R && Number(x.dataset.c) <= C));
  gridLabel.textContent = `${C} × ${R} table`;
});
grid.addEventListener('click', (e) => {
  const t = (e.target as HTMLElement).closest<HTMLElement>('[data-r]');
  if (!t) return;
  $('tmenu').hidden = true;
  run({ cmd: 'table', at: ordered()[0], rows: Number(t.dataset.r), cols: Number(t.dataset.c) });
});
$('addtable').addEventListener('click', () => {
  const m = $('tmenu');
  // Fixed to the window, so the ribbon's scrolling doesn't clip it.
  const r = $('addtable').getBoundingClientRect();
  m.style.left = `${r.left}px`;
  m.style.top = `${r.bottom + 4}px`;
  m.hidden = !m.hidden;
});
document.addEventListener('mousedown', (e) => {
  if (!(e.target as HTMLElement).closest('#tmenu, #addtable')) $('tmenu').hidden = true;
});
$('addimage').addEventListener('click', () => $('imgpicker').click());
$<HTMLInputElement>('imgpicker').addEventListener('change', async (e) => {
  const f = (e.target as HTMLInputElement).files?.[0];
  (e.target as HTMLInputElement).value = '';
  if (f) await insertImage(f);
});
$('pagebreak').addEventListener('click', () => insertText('\f '));
document.querySelectorAll<HTMLElement>('[data-tact]').forEach((b) => b.addEventListener('click', () => run({ cmd: 'table_edit', at: focus, act: b.dataset.tact })));

async function insertImage(f: File) {
  // Pictures' bytes don't travel in operations yet, so others couldn't see one.
  if (sync) return status("Pictures can't be added to a shared document yet.", true);
  const ext = ({ 'image/png': 'png', 'image/jpeg': 'jpeg', 'image/gif': 'gif', 'image/bmp': 'bmp', 'image/webp': 'webp' } as Record<string, string>)[f.type];
  if (!ext) return status('Pictures can be PNG, JPEG, GIF, BMP or WebP.', true);
  const bytes = new Uint8Array(await f.arrayBuffer());
  let w = 0;
  let h = 0;
  try {
    const bmp = await createImageBitmap(f);
    w = bmp.width;
    h = bmp.height;
    bmp.close();
  } catch {
    return status("That picture couldn't be read.", true);
  }
  const story = info(focus.p)?.story ?? 'body';
  let key: string;
  try {
    key = engine.addMedia(story, ext, bytes);
  } catch (e) {
    return status(e instanceof Error ? e.message : String(e), true);
  }
  // Fit the text width, at 96 pixels to the inch.
  const sec = sectionAt(focus);
  const max = sec ? sec.w - sec.ml - sec.mr : 624;
  const scale = Math.min(1, max / w);
  run({ cmd: 'image', at: ordered()[0], media: key, cx: Math.round(w * scale * 9525), cy: Math.round(h * scale * 9525), alt: f.name.slice(0, 200) });
}

/** The section the caret is in, from the page it's drawn on. */
function sectionAt(pos: Pos): Section | undefined {
  const page = paraEls(pagesEl, pos.p)[0]?.closest<HTMLElement>('.page');
  const n = page ? Number(page.dataset.page) - 1 : -1;
  return sections[layout.pages[n]?.sect ?? sections.length - 1];
}

// Layout: page size, orientation, margins.
const PAGE_SIZES: Record<string, [number, number]> = { letter: [12240, 15840], a4: [11906, 16838], legal: [12240, 20160], a5: [8391, 11906] };
$<HTMLSelectElement>('pagesize').addEventListener('change', (e) => {
  const v = (e.target as HTMLSelectElement).value;
  const size = PAGE_SIZES[v];
  if (!size) return;
  const sec = sectionAt(focus);
  const landscape = sec && sec.w > sec.h;
  const [w, h] = landscape ? [size[1], size[0]] : size;
  run({ cmd: 'page', set: { w, h } });
  input.focus();
});
document.querySelectorAll<HTMLElement>('[data-orient]').forEach((b) =>
  b.addEventListener('click', () => {
    const sec = sectionAt(focus);
    if (!sec) return;
    const [w, h] = [Math.round(sec.w * 15), Math.round(sec.h * 15)];
    const want = b.dataset.orient === 'landscape';
    if (want === w > h) return;
    run({ cmd: 'page', set: { w: h, h: w } });
  }),
);
const MARGINS: Record<string, [number, number, number, number]> = { normal: [1440, 1440, 1440, 1440], narrow: [720, 720, 720, 720], moderate: [1440, 1080, 1440, 1080], wide: [1440, 2880, 1440, 2880] };
$<HTMLSelectElement>('margins').addEventListener('change', (e) => {
  const m = MARGINS[(e.target as HTMLSelectElement).value];
  if (!m) return;
  run({ cmd: 'page', set: { top: m[0], right: m[1], bottom: m[2], left: m[3] } });
  input.focus();
});

function showStats() {
  let words = 0;
  for (const id of storyOrder.get('body') ?? []) {
    const p = info(id)?.p;
    if (!p) continue;
    for (const r of p.runs) if ('t' in r) words += (r.t.match(/[\p{L}\p{N}]+(?:['’-][\p{L}\p{N}]+)*/gu) ?? []).length;
  }
  const page = paraEls(pagesEl, focus.p)[0]?.closest<HTMLElement>('.page')?.dataset.page ?? '1';
  statsEl.textContent = `Page ${page} of ${layout.pages.length} · ${words.toLocaleString()} ${words === 1 ? 'word' : 'words'}`;
}

// ---- Opening and saving -----------------------------------------------------------------

function showDoc(name: string) {
  docName = name || 'Document.docx';
  docnameEl.textContent = docName.replace(/\.docx$/i, '');
  document.title = `${docnameEl.textContent} · docx-base`;
}

function loaded(name: string) {
  forgetImages();
  layout.reset();
  history.clear();
  rev = 0;
  refresh(true);
  showDoc(name);
  const first = storyOrder.get('body')?.[0];
  setSel({ p: first ?? '', o: 0 });
  scroller.scrollTop = 0;
  changed();
  input.focus({ preventScroll: true });
}

function openBytes(bytes: Uint8Array | null, name: string) {
  if (bytes) engine.open(bytes);
  else engine.newDoc();
  loaded(name);
}

async function openFile(f: File) {
  if (!isEmbedded && history.dirty() && !confirm('Open another document? Changes since you last saved this one will be lost.')) return;
  if (f.size > 25 * 1024 * 1024) return status('That file is larger than 25 MB.', true);
  try {
    openBytes(new Uint8Array(await f.arrayBuffer()), f.name);
    status(`Opened ${f.name}`);
  } catch (e) {
    status(`Couldn't open ${f.name}: ${e instanceof Error ? e.message : String(e)}`, true);
  }
}

function save() {
  if (embed) return embed.saveRequest();
  let bytes: Uint8Array;
  try {
    bytes = engine.export();
  } catch (e) {
    return status(e instanceof Error ? e.message : String(e), true);
  }
  const url = URL.createObjectURL(new Blob([bytes as BlobPart], { type: DOCX_TYPE }));
  const a = document.createElement('a');
  a.href = url;
  a.download = /\.docx$/i.test(docName) ? docName : `${docName}.docx`;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 10_000);
  history.markSaved();
  changed();
}

$('open').addEventListener('click', () => $('picker').click());
$<HTMLInputElement>('picker').addEventListener('change', async (e) => {
  const f = (e.target as HTMLInputElement).files?.[0];
  (e.target as HTMLInputElement).value = '';
  if (f) await openFile(f);
});
$('save').addEventListener('click', () => save());
$('new').addEventListener('click', () => {
  if (history.dirty() && !confirm('Start a new document? Changes since you last saved this one will be lost.')) return;
  openBytes(null, 'Document.docx');
});
window.addEventListener('dragover', (e) => e.preventDefault());
window.addEventListener('drop', (e) => {
  e.preventDefault();
  if (isEmbedded) return;
  const f = e.dataTransfer?.files?.[0];
  if (!f) return;
  if (/\.docx$/i.test(f.name)) void openFile(f);
  else if (IMAGE_MIME.has(f.type)) void insertImage(f);
});

let persistTimer = 0;
function persistSoon() {
  clearTimeout(persistTimer);
  persistTimer = window.setTimeout(() => {
    try {
      void store.save({ name: docName, bytes: engine.export() });
    } catch {
      // Keep editing; the next change tries again.
    }
  }, 1200);
}

window.addEventListener('resize', () => draw());
scroller.addEventListener('scroll', () => showStats(), { passive: true });
document.addEventListener('visibilitychange', () => {
  if (document.visibilityState === 'hidden' && !isEmbedded && history.dirty()) void store.save({ name: docName, bytes: engine.export() });
});

// ---- Editing together ------------------------------------------------------------------
//
// Sharing belongs to the host that embeds the editor (docs/embedding.md,
// "Sync tunnel"): when it says the open document is shared, every local
// edit goes to the document's session (`run` and `undo` hand the operations
// to `sync.sent`), everyone else's come back through `applyRemote`, and
// others' carets show in their colours. The session is the host's.

let sync: Sync | null = null;
let peers: Peer[] = [];
let lastSent: Pos | null = null;
let syncState = 'connecting';
/** The host's signed-in name for this person, shown to others ("Guest" if it gave none). */
let hostName: string | null = null;
const myName = () => hostName ?? 'Guest';
const shareEl = document.createElement('span');
shareEl.id = 'sharestate';
shareEl.title = 'Others see your account name.';
$('top').append(shareEl);

/** A random site for this copy's new block ids (1 to 2^31 - 1). */
const newSite = () => (crypto.getRandomValues(new Uint32Array(1))[0] % 0x7fff_fffe) + 1;

/** Where a position is after someone else's operations, or null if its paragraph went. */
function movedPos(pos: Pos, ops: Op[]): Pos | null {
  const probe: Op = { v: 2, op: 'text', p: pos.p, at: pos.o, ins: '' };
  const r = engine.rebaseOps([probe], ops);
  const m = r.ok ? r.mine[0] : undefined;
  return m ? { p: m.p as string, o: m.at as number } : null;
}

/** Play operations the session ordered (someone else's, rebased over ours). */
function applyRemote(ops: Op[]): boolean {
  const a = movedPos(anchor, ops);
  const f = movedPos(focus, ops);
  history.rebase((undo) => {
    const r = engine.rebaseOps(undo, ops);
    return r.ok && r.mine.length ? r.mine : null;
  });
  const res = engine.applyChecked(ops);
  if (!res.ok) return false;
  refresh();
  const keepGoal = goalX;
  if (a && f) setSel(a, f);
  else setSel(f ?? a ?? focus);
  goalX = keepGoal;
  changed();
  embed?.dirty(true);
  return true;
}

/**
 * Embedded in a host that says this document is shared: sync through its
 * tunnel. The host supplied the file (the shared baseline) and keeps the
 * document, so nothing is stored here.
 */
async function startEmbeddedSync() {
  if (sync || !embed) return;
  const doc = embed.current();
  engine.setSite(newSite());
  const s = await Sync.open({ engine, apply: applyRemote, connect: embed.tunnel(), name: myName() });
  if (!embed || embed.current() !== doc || sync) return s.close();
  sync = s;
  document.body.classList.add('shared');
  s.on('reset', () => {
    // The session's copy replaced this one.
    engine.setSite(newSite());
    history.clear();
    refresh(true);
    setSel(focus);
    changed();
  });
  s.on('presence', (p) => {
    peers = p;
    draw();
    showShareState();
  });
  s.on('status', (st) => {
    syncState = st.state;
    if (st.state === 'online') lastSent = null;
    showShareState();
  });
  s.on('gone', (reason) => status(`${reason}. Your copy stays here.`, true));
  s.on('rejected', (reason) => status(`Your latest edits couldn't be applied (${reason}); showing the shared copy`, true));
  showShareState();
}

function stopSync() {
  sync?.close();
  sync = null;
  peers = [];
  document.body.classList.remove('shared');
  showShareState();
  if (engine) draw();
}

function showShareState() {
  if (!sync) return void (shareEl.textContent = '');
  if (syncState !== 'online') {
    shareEl.textContent = syncState === 'offline' ? 'Shared · offline, edits will send when back' : 'Shared · connecting…';
    return;
  }
  const others = peers.length ? ` · ${peers.length} other${peers.length === 1 ? '' : 's'} here` : '';
  shareEl.textContent = `Shared as ${myName()}${others}`;
}

// ---- Start ---------------------------------------------------------------------------------

async function start() {
  engine = await Engine.load(`${import.meta.env.BASE_URL}docx_base_engine.wasm`);
  layout = new Layout(pagesEl, imageUrl);
  if (isEmbedded) {
    document.body.classList.add('embedded');
    engine.newDoc();
    loaded('Document.docx');
    embed = startEmbed(window as unknown as Parameters<typeof startEmbed>[0], __EMBED_ORIGINS__, {
      open(bytes, name, ro) {
        stopSync();
        openBytes(bytes, name);
        readOnly = ro;
        document.body.classList.toggle('readonly', ro);
      },
      save: () => engine.export(),
      saved() {
        history.markSaved();
        changed();
      },
      close() {
        stopSync();
        engine.newDoc();
        loaded('Document.docx');
      },
      share(shared, name) {
        if (!shared) {
          hostName = null;
          return stopSync();
        }
        const renamed = (name ?? null) !== hostName;
        hostName = name ?? null;
        if (!sync) {
          void startEmbeddedSync().catch((e) => status(`Couldn't open the shared document: ${e instanceof Error ? e.message : String(e)}`, true));
          return;
        }
        if (renamed) sync.rename(myName());
        showShareState();
      },
    }, { name: 'docx-base', version: '0.1.0', formats: ['docx'] });
  } else {
    const saved = await store.load();
    try {
      openBytes(saved?.bytes ?? null, saved?.name ?? 'Document.docx');
    } catch {
      openBytes(null, 'Document.docx');
    }
  }
  if (import.meta.env.DEV) Object.assign(window, { docxBase: { engine, view: () => ({ blocks, stories, sections }), selection: () => ({ anchor, focus }) } });
}

void start();
