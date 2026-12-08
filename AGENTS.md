# Working on docx-base

docx-base is a word processor that opens real `.docx` files, edits them, and
saves them with everything unedited intact. This file is the guide for anyone
changing it, human or agent. [ROADMAP.md](ROADMAP.md) lists what's missing;
update it when you finish or find something.

## Layout

```
engine/            Rust (stable, edition 2021). Deps: miniz_oxide, quick-xml only.
  src/xml.rs         Element tree with byte spans, escaping, relationships
  src/zip.rs         Zip reader/writer; copies unchanged entries' compressed bytes verbatim
  src/package.rs     Adding, replacing and dropping parts with their relationships and content types
  src/props.rs       rPr/pPr/sectPr as ordered child lists, set in the schema's order
  src/model.rs       Blocks (paragraphs, tables, content controls), runs, atoms, marks; read and write
  src/styles.rs      styles.xml, theme fonts and colours, effective run and paragraph formatting
  src/numbering.rs   numbering.xml, list labels, lists added in the editor
  src/docx.rs        Import (follows relationships; never assumes part names), export, blank template
  src/edit.rs        Edits inside paragraphs: insert, delete, split, join, format
  src/ops.rs         Every change as versioned JSON with its undo, snapshots (docs/operations.md)
  src/rebase.rs      Moving one person's operations past another's, for co-editing
  src/cmd.rs         Editor commands (typing, Enter, lists, tables, images, page setup) built from ops
  src/view.rs        The JSON the editor draws, incremental by block revision
  src/ffi.rs         WebAssembly interface (hand-rolled bytes + JSON, no wasm-bindgen)
  tests/             One file per area; fixtures/ holds .docx files and make_fixtures.py
web/               TypeScript + Vite, no framework
  src/main.ts        Caret, selection, keyboard, mouse, ribbon, undo, open/save
  src/engine.ts      Wrapper over the WebAssembly exports
  src/render.ts      View JSON → DOM; src/layout.ts measures and places pages
  src/paginate.ts    Pagination as pure arithmetic; src/caret.ts DOM ↔ positions
  src/history.ts     Undo stack and dirty state; src/embed.ts the embedding protocol and sync tunnel
  src/sync.ts        Co-editing client (protocol.ts messages), over a transport the host gives
  src/safe.ts        The last check on file values reaching CSS or links
  public/_headers    Security headers for the deployed editor (strict CSP)
docs/embedding.md  The host protocol (identical in every base editor; change all copies together)
docs/operations.md Operations, commands and how concurrent operations rebase
docs/collaboration.md  Co-editing: the session, the client, ids, undo, drift
```

## Commands

From `web/`:

```bash
npm run dev       # builds the engine to WebAssembly, serves http://127.0.0.1:5210
npm test          # Rust tests
npm run test:web  # TypeScript unit tests (Vitest; builds the engine first)
npm run build     # type-check and build web/dist
```

docx-base deploys nothing itself: `web/dist` is static files. Sharing, storage
and the co-editing session are the host's
([docs/collaboration.md](docs/collaboration.md) says what the session does).

From `engine/`: `cargo clippy --all-targets -- -D warnings` must pass.
`engine/tests/converge.rs` makes random concurrent edits from two people
and requires every order to give the same document; `SEEDS=4000 MAXN=8`
(with `LIST=1`, `SEED=n`, `DUMP=<dir>`) runs it harder. Run it after changing
operations, commands or `rebase.rs`.
`DOCX_BASE_FILES=<folder> cargo test --release --test external -- --ignored --nocapture`
runs every `.docx` in a folder and reports each one: refused with an
error, or opened, saved unchanged, edited, reopened and undone. Panics,
hangs and anything else fail the run. Apache POI's `test-data/document`
(Apache-2.0, includes fuzzed files) is a good collection; run it before
changing import or export. CI (`.github/workflows/ci.yml`) runs clippy, the Rust tests,
Vitest and the build; actions are pinned to commits and Dependabot keeps
them current.

## Rules

- **Every feature lands with tests.** Engine behaviour in Rust; anything that
  touches files gets fixture tests that re-import what was written.
- **Fidelity is the product.** Export returns the source bytes when nothing
  changed, rewrites only changed parts, and inside them writes untouched
  blocks, runs and property lists from the XML they were read from;
  `exporting_an_unedited_file_returns_it_unchanged` must always pass.
  Content the engine doesn't model stays as opaque XML (atoms and marks in
  `model.rs`), never dropped.
- **Follow relationships**, never part names or the `w:` prefix.
- **Every edit is an operation** (`ops.rs`): JSON with a version, applied with
  its undo returned, and carrying any ids it creates so every copy agrees.
  An operation says exactly what it makes (run properties, new paragraphs'
  properties, where blocks go), never "like its neighbour". New editing
  features are commands (`cmd.rs`) built from operations; add an operation
  only when none fits, with JSON, apply, undo and rebase rules
  (`rebase.rs`), and a place in `random_command` in `tests/converge.rs`.
- **Untrusted input:** files, operations and embedding messages are hostile
  until checked. Snapshots in operations go through the same parser as
  files. Strings reach the DOM only as text; colours, fonts, sizes and links
  are checked in the engine (`view.rs`, `styles.rs`) and again in the editor
  (`safe.ts`). Don't add inline scripts: the deployed CSP forbids them.
- **Dependencies:** keep the toolchain and packages current; add new ones
  only when they earn their place.
- Comments say why, not what. Write for a reader new to the code.

## Checking in a browser

The editor keeps the open document in IndexedDB (`docx-base`, store `docs`);
use a separate browser profile or origin for tests, or expect it replaced.
The dev server serves the engine's fixtures at `/__fixtures/<name>.docx`:
open one by setting `#picker`'s files from a `DataTransfer` and dispatching
`change`. Avoid real downloads in automated checks: intercept
`HTMLAnchorElement.prototype.click`. Dev builds expose `window.docxBase`
(engine, view, selection).

## Checking in a desktop word processor

Changes to export should be opened in a desktop word processor before they
ship: a file it has to repair is a bug, even if docx-base reads it back.
`DOCX_BASE_EXPORT_DIR=<dir> cargo test --test word_check -- --ignored`
writes edited exports to check (add cases there for what you changed).
Note in ROADMAP.md what was checked and in which version.

## Fixtures

`engine/tests/fixtures/make_fixtures.py` (standard library only) writes the
`.docx` fixtures in the XML shapes word processors write. Zip timestamps are
fixed, so regenerating changes only what the script changed.
