import { describe, expect, it } from 'vitest';
import { History } from './history';
import type { Op } from './types';

const op = (n: number): Op => ({ v: 1, op: 'del', p: 'p1', at: n, n: 1 });

describe('history', () => {
  it('merges typing at the caret and undoes newest first', () => {
    const h = new History();
    h.push([op(0)], { p: 'p1', o: 0 }, { p: 'p1', o: 1 }, 'typing', 0);
    h.push([op(1)], { p: 'p1', o: 1 }, { p: 'p1', o: 2 }, 'typing', 100);
    let applied: Op[] = [];
    const caret = h.undo((ops) => ((applied = ops), [op(9)]));
    expect(applied).toEqual([op(1), op(0)]);
    expect(caret).toEqual({ p: 'p1', o: 0 });
    expect(h.canUndo()).toBe(false);
  });

  it('starts a new entry after a pause, a jump or a seal', () => {
    const h = new History();
    h.push([op(0)], { p: 'p1', o: 0 }, { p: 'p1', o: 1 }, 'typing', 0);
    h.push([op(1)], { p: 'p1', o: 1 }, { p: 'p1', o: 2 }, 'typing', 5000);
    h.push([op(2)], { p: 'p1', o: 9 }, { p: 'p1', o: 10 }, 'typing', 5100);
    h.seal();
    h.push([op(3)], { p: 'p1', o: 10 }, { p: 'p1', o: 11 }, 'typing', 5200);
    let n = 0;
    while (h.undo(() => [])) n++;
    expect(n).toBe(4);
  });

  it('tracks dirtiness through undo and redo', () => {
    const h = new History();
    expect(h.dirty()).toBe(false);
    h.push([op(0)], null, null, 'other');
    expect(h.dirty()).toBe(true);
    h.undo(() => [op(5)]);
    expect(h.dirty()).toBe(false);
    h.redo(() => [op(0)]);
    expect(h.dirty()).toBe(true);
    h.markSaved();
    expect(h.dirty()).toBe(false);
    h.undo(() => []);
    expect(h.dirty()).toBe(true);
  });

  it('redo hands back what undo returned', () => {
    const h = new History();
    h.push([op(0)], null, null, 'other');
    h.undo(() => [op(7)]);
    let got: Op[] = [];
    h.redo((ops) => ((got = ops), []));
    expect(got).toEqual([op(7)]);
    h.push([op(1)], null, null, 'other');
    expect(h.canRedo()).toBe(false);
  });

  it('moves undo past others\' edits, and drops what can\'t move with everything older', () => {
    const h = new History();
    const op = (n: number) => ({ v: 2, op: 'del', p: 'p1', at: n, n: 1 });
    h.push([op(0)], null, null, 'other', 0);
    h.push([op(1)], null, null, 'other', 10_000);
    h.push([op(2)], null, null, 'other', 20_000);
    h.rebase((u) => u.map((o) => ({ ...o, at: (o.at as number) + 5 })));
    const seen: number[] = [];
    h.undo((ops) => (seen.push(ops[0].at as number), []));
    expect(seen).toEqual([7]);
    expect(h.canRedo()).toBe(true);
    h.rebase((u) => ((u[0].at as number) === 5 ? null : u));
    expect(h.canRedo()).toBe(false);
    h.undo((ops) => (seen.push(ops[0].at as number), []));
    expect(seen).toEqual([7, 6]);
    expect(h.canUndo()).toBe(false);
  });
});
