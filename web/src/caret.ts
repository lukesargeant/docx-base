// Between the DOM and positions in the document: which paragraph offset a
// point or DOM node is at, and where on screen an offset is. Paragraph
// elements carry `data-p`; inside them, spans carry `data-o` (their first
// offset) and `data-n` (how many units they hold).

import type { Pos } from './types';

const units = (el: HTMLElement) => Number(el.dataset.n ?? 0);
const start = (el: HTMLElement) => Number(el.dataset.o ?? 0);

function spans(p: HTMLElement): HTMLElement[] {
  return Array.from(p.querySelectorAll<HTMLElement>('[data-o]'));
}

/** The DOM point for offset `o` in paragraph element `p`. */
export function domPoint(p: HTMLElement, o: number, preferNext = false): { node: Node; offset: number } {
  const list = spans(p);
  let best: { node: Node; offset: number } | null = null;
  for (const s of list) {
    const a = start(s);
    const n = units(s);
    if (s.dataset.atom) {
      const parent = s.parentNode!;
      const idx = Array.prototype.indexOf.call(parent.childNodes, s);
      if (o === a && (preferNext || !best)) return { node: parent, offset: idx };
      if (o === a + n) best = { node: parent, offset: idx + 1 };
      continue;
    }
    const text = s.firstChild;
    if (!text) continue;
    if (s.classList.contains('eol')) {
      if (o >= a) return best && !preferNext ? best : { node: text, offset: 0 };
      continue;
    }
    if (o >= a && o < a + n) return { node: text, offset: o - a };
    if (o === a + n) {
      best = { node: text, offset: n };
      if (!preferNext) return best;
    }
  }
  return best ?? { node: p, offset: 0 };
}

/** The position of a DOM point inside a paragraph, or null. */
export function posFromDom(node: Node, offset: number, x?: number): Pos | null {
  const el = node instanceof HTMLElement ? node : node.parentElement;
  const p = el?.closest<HTMLElement>('[data-p]');
  if (!p || !el) return null;
  const id = p.dataset.p!;
  if (el.closest('.lbl')) return { p: id, o: 0 };
  const span = el.closest<HTMLElement>('[data-o]');
  if (span && p.contains(span)) {
    if (span.dataset.atom) {
      const r = span.getBoundingClientRect();
      return { p: id, o: start(span) + (x !== undefined && x > r.left + r.width / 2 ? 1 : 0) };
    }
    if (span.classList.contains('eol')) return { p: id, o: start(span) };
    return { p: id, o: start(span) + Math.min(offset, units(span)) };
  }
  // A point between children: take the child it's before.
  if (node === p || p.contains(node)) {
    const kids = Array.from((node as HTMLElement).childNodes ?? []);
    for (let i = offset; i < kids.length; i++) {
      const k = kids[i];
      if (k instanceof HTMLElement && k.dataset.o !== undefined) return { p: id, o: start(k) };
    }
    const eol = p.querySelector<HTMLElement>('.eol');
    return { p: id, o: eol ? start(eol) : 0 };
  }
  return null;
}

/** The position under a screen point. */
export function posFromPoint(x: number, y: number): Pos | null {
  const doc = document as Document & { caretPositionFromPoint?(x: number, y: number): { offsetNode: Node; offset: number } | null };
  if (doc.caretPositionFromPoint) {
    const c = doc.caretPositionFromPoint(x, y);
    if (c) return posFromDom(c.offsetNode, c.offset, x);
  } else if (document.caretRangeFromPoint) {
    const r = document.caretRangeFromPoint(x, y);
    if (r) return posFromDom(r.startContainer, r.startOffset, x);
  }
  return null;
}

/** Elements showing a paragraph: the real one first, then clones and copies. */
export function paraEls(root: ParentNode, id: string): HTMLElement[] {
  const all = Array.from(root.querySelectorAll<HTMLElement>(`[data-p="${CSS.escape(id)}"]`));
  return all.sort((a, b) => Number(!!a.dataset.clone || !!a.dataset.copy) - Number(!!b.dataset.clone || !!b.dataset.copy));
}

/** The visible region of an element that may sit in a clipped slice. */
function clip(el: HTMLElement): DOMRect | null {
  const s = el.closest<HTMLElement>('.slice');
  return s ? s.getBoundingClientRect() : null;
}

function visibleIn(r: DOMRect, c: DOMRect | null) {
  if (!c) return true;
  const mid = r.top + r.height / 2;
  return mid >= c.top - 0.5 && mid <= c.bottom + 0.5;
}

/** Where the caret for `pos` is drawn, in screen coordinates. `page` prefers a copy on that page. */
export function caretRect(root: ParentNode, pos: Pos, page?: number): DOMRect | null {
  const els = paraEls(root, pos.p);
  if (page !== undefined) els.sort((a, b) => Number(pageOf(b) === page) - Number(pageOf(a) === page));
  for (const el of els) {
    const pt = domPoint(el, pos.o);
    const range = document.createRange();
    try {
      range.setStart(pt.node, pt.offset);
    } catch {
      continue;
    }
    range.collapse(true);
    let r = Array.from(range.getClientRects())[0] ?? null;
    if (!r || (r.width === 0 && r.height === 0)) {
      const target = pt.node instanceof HTMLElement ? (pt.node.childNodes[pt.offset] as HTMLElement | undefined) ?? (pt.node.childNodes[pt.offset - 1] as HTMLElement | undefined) : pt.node.parentElement;
      const b = target instanceof HTMLElement ? target.getBoundingClientRect() : null;
      if (!b) continue;
      const after = pt.node instanceof HTMLElement && !pt.node.childNodes[pt.offset];
      r = new DOMRect(after ? b.right : b.left, b.top, 0, b.height);
    }
    if (visibleIn(r, clip(el))) return r;
  }
  return null;
}

function pageOf(el: HTMLElement): number {
  return Number(el.closest<HTMLElement>('.page')?.dataset.page ?? 0);
}

/** Screen rectangles covering [from, to) of one paragraph, in each place it's shown. */
export function paraRects(root: ParentNode, id: string, from: number, to: number, wholeLine: boolean): DOMRect[] {
  const out: DOMRect[] = [];
  for (const el of paraEls(root, id)) {
    const a = domPoint(el, from, true);
    const b = domPoint(el, to);
    const range = document.createRange();
    try {
      range.setStart(a.node, a.offset);
      range.setEnd(b.node, b.offset);
    } catch {
      continue;
    }
    const c = clip(el);
    for (const r of Array.from(range.getClientRects())) {
      if (r.width < 0.5 && !wholeLine) continue;
      if (visibleIn(r, c)) out.push(r);
    }
    if (wholeLine) {
      // The paragraph mark is selected too: show a sliver after the text.
      const eol = el.querySelector<HTMLElement>('.eol');
      const e = eol?.getBoundingClientRect();
      if (e && visibleIn(e, c)) out.push(new DOMRect(e.left, e.top, 6, e.height));
    }
  }
  return out;
}

/** Word boundaries in a paragraph's text, for Alt+arrows and double-click. */
export function wordAt(text: string, o: number): [number, number] {
  const isWord = (ch: string) => /[\p{L}\p{N}_'’]/u.test(ch);
  let a = o;
  let b = o;
  if (o < text.length && isWord(text[o])) {
    while (a > 0 && isWord(text[a - 1])) a--;
    while (b < text.length && isWord(text[b])) b++;
  } else if (o > 0 && isWord(text[o - 1])) {
    while (a > 0 && isWord(text[a - 1])) a--;
  } else if (o < text.length) {
    b = o + 1;
  }
  return [a, b];
}

export function nextWord(text: string, o: number, dir: 1 | -1): number {
  const isWord = (ch: string) => /[\p{L}\p{N}_'’]/u.test(ch);
  let i = o;
  if (dir > 0) {
    while (i < text.length && !isWord(text[i])) i++;
    while (i < text.length && isWord(text[i])) i++;
  } else {
    while (i > 0 && !isWord(text[i - 1])) i--;
    while (i > 0 && isWord(text[i - 1])) i--;
  }
  return i;
}
