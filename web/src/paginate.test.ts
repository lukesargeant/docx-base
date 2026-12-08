import { describe, expect, it } from 'vitest';
import { paginate, type Item } from './paginate';

const H = () => 100;
const p = (h: number, extra: Partial<Item> = {}): Item => ({ h, sect: 0, lines: Array.from({ length: Math.floor(h / 10) }, (_, i) => (i + 1) * 10), ...extra });

describe('paginate', () => {
  it('fills pages and splits a paragraph between lines', () => {
    const pages = paginate([p(60), p(60)], H);
    expect(pages.length).toBe(2);
    expect(pages[0].pieces).toEqual([{ item: 0, from: 0, to: 60 }, { item: 1, from: 0, to: 40 }]);
    expect(pages[1].pieces).toEqual([{ item: 1, from: 40, to: 60 }]);
  });

  it('splits a long paragraph over several pages', () => {
    const pages = paginate([p(250)], H);
    expect(pages.map((pg) => pg.pieces[0])).toEqual([
      { item: 0, from: 0, to: 100 },
      { item: 0, from: 100, to: 200 },
      { item: 0, from: 200, to: 250 },
    ]);
  });

  it('honours page breaks, sections and keep-with-next', () => {
    expect(paginate([p(10), p(10, { pb: true })], H).length).toBe(2);
    expect(paginate([p(10, { brk: true }), p(10)], H).length).toBe(2);
    expect(paginate([p(10), p(10, { sect: 1 })], H).map((x) => x.sect)).toEqual([0, 1]);
    // A heading at the foot of a page moves down with its paragraph.
    const pages = paginate([p(85, { lines: [85] }), p(10, { kn: true }), p(30)], H);
    expect(pages[0].pieces.map((x) => x.item)).toEqual([0]);
    expect(pages[1].pieces.map((x) => x.item)).toEqual([1, 2]);
  });

  it('splits tables between rows', () => {
    const pages = paginate([p(50), { h: 120, rows: [30, 30, 30, 30], sect: 0 }], H);
    expect(pages[0].pieces[1]).toEqual({ item: 1, from: 0, to: 1 });
    expect(pages[1].pieces[0]).toEqual({ item: 1, from: 1, to: 4 });
  });

  it('lets what can never fit overflow instead of looping', () => {
    const pages = paginate([{ h: 500, sect: 0 }, { h: 300, rows: [300], sect: 0 }], H);
    expect(pages.length).toBe(2);
  });

  it('always has a page', () => {
    expect(paginate([], H)).toEqual([{ sect: 0, pieces: [] }]);
  });
});
