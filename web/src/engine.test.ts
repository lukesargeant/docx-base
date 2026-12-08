// The WebAssembly build through the wrapper the editor uses (npm run test:web
// builds it first).
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { beforeAll, describe, expect, it } from 'vitest';
import { Engine, EngineError } from './engine';
import type { Para } from './types';

const fixture = (name: string) => new Uint8Array(readFileSync(resolve(__dirname, '../../engine/tests/fixtures', name)));
let engine: Engine;

beforeAll(() => {
  engine = Engine.fromModule(new WebAssembly.Module(readFileSync(resolve(__dirname, '../public/docx_base_engine.wasm'))));
});

describe('engine over WebAssembly', () => {
  it('opens, shows and exports an unedited file unchanged', () => {
    const src = fixture('rich.docx');
    engine.open(src);
    const v = engine.view();
    expect(v.sections.length).toBe(2);
    expect(Object.keys(v.stories)).toContain('word/footer1.xml');
    expect(engine.export()).toEqual(src);
  });

  it('runs commands, undoes them, and keeps the file intact', () => {
    const src = fixture('rich.docx');
    engine.open(src);
    const v = engine.view();
    const first = v.blocks[v.stories.body.order[1][0]] as Para;
    const done = engine.command({ cmd: 'insert', from: { p: first.id, o: 0 }, to: { p: first.id, o: 0 }, text: 'New: ' });
    expect(done.caret).toEqual({ p: first.id, o: 5 });
    const v2 = engine.view(v.rev);
    expect((v2.blocks[first.id] as Para).runs[0]).toMatchObject({ t: 'New: Introduction' });
    expect(engine.export()).not.toEqual(src);
    const redo = engine.apply(done.undo);
    expect(engine.export()).toEqual(src);
    engine.apply(redo);
    expect(engine.textOf({ p: first.id, o: 0 }, { p: first.id, o: 9 })).toBe('New: Intr');
  });

  it('serves images and refuses bad input with reasons', () => {
    engine.open(fixture('rich.docx'));
    const img = engine.image('body', 'rId21');
    expect(img?.mime).toBe('image/png');
    expect(engine.image('body', 'nope')).toBeNull();
    expect(() => engine.open(new Uint8Array([1, 2, 3]))).toThrow(EngineError);
    expect(() => engine.command({ cmd: 'nope' })).toThrow(/unknown command/);
    expect(() => engine.addMedia('body', 'exe', new Uint8Array([1]))).toThrow(/isn't supported/);
    // The document is still the one that was open.
    expect(engine.view().sections.length).toBe(2);
  });

  it('starts blank documents', () => {
    engine.newDoc();
    const v = engine.view();
    expect(v.stories.body.order.length).toBe(1);
    expect(v.styles.map(([id]) => id)).toContain('Heading1');
  });
});
