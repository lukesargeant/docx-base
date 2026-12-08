// Pages on screen. Blocks are rendered once per revision, measured in a
// hidden column as wide as the page's text, and placed on pages by
// paginate.ts. A paragraph split across pages shows in clipped slices; the
// first slice holds the real element and later ones a clone.

import { paginate, type Item } from './paginate';
import { renderFlow, type ImageSource } from './render';
import { num } from './safe';
import type { Block, Section } from './types';

interface Cached {
  rev: number;
  els: HTMLElement[];
  /** Measurements per element, for the width they were taken at. */
  width: number;
  items: Omit<Item, 'sect'>[] | null;
  /** Tables' rows, so split tables can be put back together. */
  rows: Map<HTMLTableElement, HTMLTableRowElement[]>;
}

export interface PageInfo {
  el: HTMLElement;
  sect: number;
}

export class Layout {
  private cache = new Map<string, Cached>();
  private measure: HTMLElement;
  pages: PageInfo[] = [];

  constructor(
    private root: HTMLElement,
    private images: ImageSource,
  ) {
    this.measure = document.createElement('div');
    this.measure.className = 'measure';
    this.measure.setAttribute('aria-hidden', 'true');
    document.body.append(this.measure);
  }

  /** Forget rendered blocks: a new document reuses ids. */
  reset() {
    this.cache.clear();
  }

  /** Lay out the body; `blocks` holds every block's latest JSON. */
  update(order: [string, number][], blocks: Map<string, Block>, sections: Section[], headers: (sect: number, page: number, first: boolean) => { hdr: Block[]; ftr: Block[] }) {
    const live = new Set(order.map(([id]) => id));
    for (const id of this.cache.keys()) if (!live.has(id)) this.cache.delete(id);
    // Which section each block is in: a section ends at its `end` block.
    const sectOf: number[] = [];
    let s = 0;
    for (const [id] of order) {
      sectOf.push(Math.min(s, sections.length - 1));
      if (sections[s] && sections[s].end === id) s++;
    }
    const contentWidth = (k: number) => {
      const sec = sections[k] ?? sections[sections.length - 1];
      return Math.max(48, sec.w - sec.ml - sec.mr);
    };
    // Render and measure what changed.
    const toMeasure: { c: Cached; width: number }[] = [];
    order.forEach(([id, rev], i) => {
      let c = this.cache.get(id);
      const block = blocks.get(id);
      if (!block) return;
      if (!c || c.rev !== rev) {
        c = { rev, els: renderFlow(block, this.images), width: -1, items: null, rows: new Map() };
        for (const el of c.els) if (el instanceof HTMLTableElement) c.rows.set(el, Array.from(el.tBodies[0]?.rows ?? []));
        this.cache.set(id, c);
      }
      const w = contentWidth(sectOf[i]);
      if (c.width !== w || !c.items) toMeasure.push({ c, width: w });
    });
    this.restoreTables();
    this.measureAll(toMeasure);
    // Paginate.
    const items: Item[] = [];
    const owners: { el: HTMLElement; c: Cached }[] = [];
    order.forEach(([id], i) => {
      const c = this.cache.get(id);
      if (!c?.items) return;
      c.els.forEach((el, k) => {
        items.push({ ...c.items![k], sect: sectOf[i] });
        owners.push({ el, c });
      });
    });
    const bodyH = (k: number) => {
      const sec = sections[k] ?? sections[sections.length - 1];
      return sec.h - sec.mt - sec.mb;
    };
    const pages = paginate(items, bodyH);
    // Place.
    const out: HTMLElement[] = [];
    this.pages = [];
    const placedOnce = new Set<HTMLElement>();
    pages.forEach((pg, n) => {
      const sec = sections[pg.sect] ?? sections[sections.length - 1];
      const firstOfSection = n === 0 || pages[n - 1].sect !== pg.sect;
      const page = document.createElement('div');
      page.className = 'page';
      page.dataset.page = String(n + 1);
      page.style.width = `${num(sec.w, 96, 20000, 816)}px`;
      page.style.height = `${num(sec.h, 96, 20000, 1056)}px`;
      const body = document.createElement('div');
      body.className = 'body';
      body.style.left = `${sec.ml}px`;
      body.style.top = `${sec.mt}px`;
      body.style.width = `${Math.max(48, sec.w - sec.ml - sec.mr)}px`;
      body.style.height = `${Math.max(48, sec.h - sec.mt - sec.mb)}px`;
      for (const piece of pg.pieces) {
        const { el, c } = owners[piece.item];
        const it = items[piece.item];
        if (el instanceof HTMLTableElement && it.rows) {
          const rows = c.rows.get(el) ?? [];
          let table = el;
          if (placedOnce.has(el)) {
            table = el.cloneNode(false) as HTMLTableElement;
            const cg = el.querySelector('colgroup');
            if (cg) table.append(cg.cloneNode(true));
            table.append(document.createElement('tbody'));
            table.classList.add('cont');
          }
          placedOnce.add(el);
          const tb = table.tBodies[0] ?? table.appendChild(document.createElement('tbody'));
          tb.replaceChildren(...rows.slice(piece.from, piece.to));
          body.append(table);
        } else if (piece.from === 0 && piece.to >= it.h) {
          body.append(el);
          placedOnce.add(el);
        } else {
          const slice = document.createElement('div');
          slice.className = 'slice';
          slice.style.height = `${piece.to - piece.from}px`;
          const inner = document.createElement('div');
          inner.style.marginTop = `${-piece.from}px`;
          const first = !placedOnce.has(el);
          const node = first ? el : (el.cloneNode(true) as HTMLElement);
          if (!first) node.dataset.clone = '1';
          placedOnce.add(el);
          inner.append(node);
          slice.append(inner);
          body.append(slice);
        }
      }
      const hf = headers(pg.sect, n + 1, firstOfSection);
      const hdr = document.createElement('div');
      hdr.className = 'hdr';
      hdr.style.left = `${sec.ml}px`;
      hdr.style.width = `${Math.max(48, sec.w - sec.ml - sec.mr)}px`;
      hdr.style.top = `${num(sec.hd, 0, sec.h, 48)}px`;
      for (const b of hf.hdr) hdr.append(...renderFlow(b, this.images));
      const ftr = document.createElement('div');
      ftr.className = 'ftr';
      ftr.style.left = `${sec.ml}px`;
      ftr.style.width = `${Math.max(48, sec.w - sec.ml - sec.mr)}px`;
      ftr.style.bottom = `${num(sec.fd, 0, sec.h, 48)}px`;
      for (const b of hf.ftr) ftr.append(...renderFlow(b, this.images));
      for (const f of [hdr, ftr]) {
        f.querySelectorAll<HTMLElement>('[data-fld]').forEach((x) => {
          x.textContent = x.dataset.fld === 'PAGE' ? String(n + 1) : String(pages.length);
        });
        // Copies on later pages are drawn but edited through the first one.
        if (n > 0) f.querySelectorAll<HTMLElement>('.p').forEach((x) => (x.dataset.copy = String(n + 1)));
      }
      page.append(hdr, body, ftr);
      out.push(page);
      this.pages.push({ el: page, sect: pg.sect });
    });
    this.root.replaceChildren(...out);
  }

  /** Put split tables' rows back in their own table before measuring or placing again. */
  private restoreTables() {
    for (const c of this.cache.values()) {
      for (const [table, rows] of c.rows) {
        const tb = table.tBodies[0];
        if (tb && (tb.rows.length !== rows.length || rows.some((r, i) => tb.rows[i] !== r))) tb.replaceChildren(...rows);
      }
    }
  }

  private measureAll(list: { c: Cached; width: number }[]) {
    if (!list.length) return;
    const byWidth = new Map<number, Cached[]>();
    for (const { c, width } of list) {
      const arr = byWidth.get(width) ?? [];
      arr.push(c);
      byWidth.set(width, arr);
    }
    for (const [width, cs] of byWidth) {
      const col = document.createElement('div');
      col.className = 'body';
      col.style.width = `${width}px`;
      this.measure.replaceChildren(col);
      for (const c of cs) col.append(...c.els);
      // One layout pass for the whole batch, then read.
      for (const c of cs) {
        c.items = c.els.map((el) => measureEl(el, c.rows.get(el as HTMLTableElement)));
        c.width = width;
      }
      col.replaceChildren();
    }
    this.measure.replaceChildren();
  }
}

function measureEl(el: HTMLElement, rows?: HTMLTableRowElement[]): Omit<Item, 'sect'> {
  const box = el.getBoundingClientRect();
  const h = Math.max(1, box.height);
  if (el instanceof HTMLTableElement) {
    return { h, rows: (rows ?? []).map((r) => Math.max(1, r.getBoundingClientRect().height)) };
  }
  const range = document.createRange();
  range.selectNodeContents(el);
  const bottoms = new Set<number>();
  for (const r of Array.from(range.getClientRects())) {
    if (r.height > 0) bottoms.add(Math.round((r.bottom - box.top) * 10) / 10);
  }
  const lines = [...bottoms].sort((a, b) => a - b).filter((b, i, a) => i === a.length - 1 || a[i + 1] - b > 2);
  const text = el.textContent ?? '';
  return {
    h,
    lines,
    kn: el.dataset.kn === '1',
    pb: el.dataset.pb === '1',
    brk: el.querySelector('.brk') !== null && text.length > 0,
  };
}
