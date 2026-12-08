// The engine's view (engine/src/view.rs) and command shapes.

/** A run's effective formatting. Sizes are points; colours six hex digits. */
export interface Look {
  b?: 1;
  i?: 1;
  u?: string;
  s?: 1;
  c?: string;
  hl?: string;
  sz?: number;
  f?: string;
  va?: 'sup' | 'sub';
  caps?: 1;
  sc?: 1;
  h?: 1;
}

export interface TextRun extends Look {
  /** Offset of the run in its paragraph (UTF-16 units). */
  o: number;
  t: string;
  /** A live field: the page number or page count. */
  fld?: 'PAGE' | 'NUMPAGES';
  /** A link target, already checked to be http(s), mailto or #anchor. */
  a?: string;
}

export interface ImageAtom {
  o: number;
  img: string;
  story: string;
  w: number;
  h: number;
  alt: string;
  float?: 1;
  a?: string;
}

export interface OtherAtom extends Look {
  o: number;
  x: string;
  cls: string;
  a?: string;
}

export type Inline = TextRun | ImageAtom | OtherAtom;

export interface Para {
  t: 'p';
  id: string;
  s?: string;
  jc?: 'left' | 'center' | 'right' | 'both';
  /** Indents and spacing in CSS pixels; fi is negative for a hanging indent. */
  l: number;
  r: number;
  fi: number;
  sb: number;
  sa: number;
  /** Line spacing: a multiple, exactly, or at least. */
  lh?: number;
  lx?: number;
  ll?: number;
  kn?: 1;
  pb?: 1;
  bg?: string;
  /** The paragraph mark's formatting (an empty paragraph's height). */
  m: Look;
  lbl?: Look & { t: string; suff: 'tab' | 'space' | 'nothing' };
  sect?: 1;
  runs: Inline[];
  len: number;
}

/** [width px, "RRGGBB" or ""], or null for no border. */
export type Border = [number, string] | null;
export interface Borders {
  t?: Border;
  l?: Border;
  b?: Border;
  r?: Border;
  h?: Border;
  v?: Border;
}

export interface Cell {
  id: string;
  span?: number;
  vm?: 'r' | 'c';
  bg?: string;
  va?: 'center' | 'bottom';
  bd?: Borders;
  blocks: Block[];
}

export interface Table {
  t: 'tbl';
  id: string;
  cols: number[];
  bd?: Borders;
  pad: number;
  jc?: 'center' | 'right';
  ind?: number;
  rows: { cells: Cell[] }[];
}

export interface Box {
  t: 'box';
  id: string;
  blocks: Block[];
}

export interface Other {
  t: 'x';
  id: string;
}

export type Block = Para | Table | Box | Other;

export interface Section {
  /** Page size and margins in CSS pixels; hd/fd: header and footer distance from the edge. */
  w: number;
  h: number;
  mt: number;
  mr: number;
  mb: number;
  ml: number;
  hd: number;
  fd: number;
  hdr: string | null;
  hdr1: string | null;
  ftr: string | null;
  ftr1: string | null;
  /** Different first page. */
  tp: 0 | 1;
  /** The body block that ends this section; null for the last. */
  end: string | null;
}

export interface View {
  rev: number;
  stories: Record<string, { kind: 'body' | 'header' | 'footer'; order: [string, number][] }>;
  blocks: Record<string, Block>;
  sections: Section[];
  styles: [string, string][];
}

export interface Pos {
  p: string;
  o: number;
}

/** An operation (engine/src/ops.rs); opaque to the editor beyond its JSON. */
export type Op = { v: number; op: string; [k: string]: unknown };

export interface Done {
  ops: Op[];
  undo: Op[];
  caret: Pos | null;
}

/** Character formatting a command sets; null removes. */
export interface RunSet {
  b?: boolean;
  i?: boolean;
  u?: boolean;
  s?: boolean;
  color?: string | null;
  sz?: number | null;
  font?: string | null;
  hl?: string | null;
  va?: 'superscript' | 'subscript' | 'baseline';
}
