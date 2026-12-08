// Pagination as arithmetic: given each block's measured height (and where
// its lines or rows end), decide what goes on each page. The DOM side
// (layout.ts) measures and then places what this decides.

export interface Item {
  /** Height in pixels. */
  h: number;
  /** Paragraphs: the bottom of each line, from the block's top, ascending. */
  lines?: number[];
  /** Tables: each row's height. */
  rows?: number[];
  /** Keep with the next block. */
  kn?: boolean;
  /** Page break before. */
  pb?: boolean;
  /** Page break after (the paragraph ends with one). */
  brk?: boolean;
  /** Section index; a new section starts a new page. */
  sect: number;
}

/** Part of an item on a page: a y range of a paragraph, or rows [from, to) of a table. */
export interface Piece {
  item: number;
  from: number;
  to: number;
}

export interface Page {
  sect: number;
  pieces: Piece[];
}

export function paginate(items: Item[], bodyHeight: (sect: number) => number): Page[] {
  const pages: Page[] = [];
  let page = null as Page | null;
  let used = 0;
  const open = (sect: number) => {
    page = { sect, pieces: [] };
    pages.push(page);
    used = 0;
  };
  for (let i = 0; i < items.length; i++) {
    const it = items[i];
    if (!page || page.sect !== it.sect) open(it.sect);
    if (it.pb && page!.pieces.length) open(it.sect);
    const H = Math.max(1, bodyHeight(it.sect));
    if (it.rows) {
      let r = 0;
      while (r < it.rows.length) {
        let k = r;
        let h = 0;
        while (k < it.rows.length && used + h + it.rows[k] <= H) h += it.rows[k++];
        if (k === r) {
          if (page!.pieces.length) {
            open(it.sect);
            continue;
          }
          // A row taller than a page goes on a page of its own.
          h = it.rows[k++];
        }
        page!.pieces.push({ item: i, from: r, to: k });
        used += h;
        r = k;
      }
    } else {
      // Keep with next: move this paragraph if it and the next one's first line don't fit.
      const next = items[i + 1];
      if (it.kn && next && next.sect === it.sect && page!.pieces.length) {
        const nextFirst = next.lines?.[0] ?? next.rows?.[0] ?? next.h;
        if (used + it.h + nextFirst > H && it.h + nextFirst <= H) open(it.sect);
      }
      let from = 0;
      for (;;) {
        const rest = it.h - from;
        if (used + rest <= H) {
          page!.pieces.push({ item: i, from, to: it.h });
          used += rest;
          break;
        }
        // Break after the last line that fits.
        const avail = H - used;
        const fits = (it.lines ?? []).filter((b) => b > from && b - from <= avail && b < it.h);
        if (fits.length) {
          const cut = fits[fits.length - 1];
          page!.pieces.push({ item: i, from, to: cut });
          open(it.sect);
          from = cut;
          continue;
        }
        if (page!.pieces.length) {
          open(it.sect);
          continue;
        }
        // Not even one line fits on an empty page: let it overflow.
        page!.pieces.push({ item: i, from, to: it.h });
        used += rest;
        break;
      }
    }
    if (it.brk) {
      page = null;
      if (i === items.length - 1) open(it.sect);
    }
  }
  if (!pages.length) pages.push({ sect: 0, pieces: [] });
  return pages;
}
