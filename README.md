# docx-base

A word processor that opens real `.docx` files, edits them, and saves them
back with everything it didn't touch left byte-for-byte as it was. Built from
scratch: a Rust document engine compiled to WebAssembly and a plain
TypeScript page-layout editor.

![docx-base in the browser: a garden report with a title, headings, formatting and lists](docs/screenshot.png)

**For builders:** if you're making something that needs a document editor
inside it (an AI workflow over customers' contracts, a report generator with
a human in the loop, a domain tool), docx-base is a starting point that
already handles styles, numbering, page layout and the file format. No
framework, two Rust dependencies, and tests for what it does.

**For everyone else:** it runs in the browser, free, with no account. Your
document stays in your browser.

## What it does

- **Text and formatting:** bold, italic, underline, strikethrough, fonts,
  sizes, colours, highlight, superscript and subscript; alignment, indents,
  spacing and line spacing, keep-with-next and page breaks.
- **Styles and lists:** named paragraph and character styles resolved through
  their chains and the theme's fonts and colours; bulleted and numbered lists
  with levels, restarts and the file's own number formats.
- **Tables:** column grids, merged cells, shading and borders from the table
  or its style; insert tables, add and delete rows and columns.
- **Pictures:** inline images shown and inserted (PNG, JPEG, GIF, BMP, WebP).
- **Pages:** sections with their own page size, orientation and margins;
  headers and footers with live page numbers; paragraphs and tables split
  across pages.
- **Faithful `.docx`:** import follows the package's relationships; export
  rewrites only the parts you changed, and inside them only the paragraphs
  you edited. Content docx-base shows but doesn't edit yet (tracked changes,
  comments, fields, footnotes, content controls, floating pictures) is kept as
  it was. The test suite checks unedited files come back identical.
- **Undo for everything:** every edit is a versioned JSON operation with its
  inverse.
- **Co-editing, through a host:** operations rebase over other people's, so
  a page that embeds the editor can share a document and run its session;
  concurrent edits merge (see Hosting below).
- **Embeddable:** a host page can load the editor in an iframe and hand it
  files over [`postMessage`](docs/embedding.md).

See [ROADMAP.md](ROADMAP.md) for what's missing.

## Run it

Needs Rust (stable, with the `wasm32-unknown-unknown` target) and Node 22+.

```bash
rustup target add wasm32-unknown-unknown
cd web && npm install && npm run dev
```

The editor opens on http://127.0.0.1:5210. Tests: `npm test` (engine) and
`npm run test:web` (editor) in `web/`.

## Hosting and co-editing

`web/` builds to static files (`npm run build`, then serve `web/dist` with its
`_headers`; Cloudflare Pages and Netlify read that file, other hosts need the
same headers set their way): the editor works on its own, with no server.

Storage, sharing and co-editing belong to a host page that embeds the editor
([docs/embedding.md](docs/embedding.md)) and owns accounts, storage and who
may open what. Embedded (`?embed=1`), the editor hides Open, Save and New,
opens and saves files over `postMessage`, and syncs a shared document through
the host (`web/src/embed.ts`, `web/src/sync.ts`); it opens no connections of
its own. The host runs a session per shared document that orders everyone's
edits and merges concurrent ones with the engine;
[docs/collaboration.md](docs/collaboration.md) says what it must do.

Only origins listed at build time may embed the editor or talk to it:

```bash
VITE_EMBED_ORIGINS=https://hub.example npm run build
```

The build writes the same list into the `frame-ancestors` of `_headers`.

## Sibling editors

docx-base is one of three editors built the same way (a Rust engine in
WebAssembly, a plain TypeScript view, and the same embedding protocol), so a
host page can frame all three alike:

- [xlsx-base](https://github.com/lukesargeant/xlsx-base): spreadsheets (`.xlsx`)
- [pptx-base](https://github.com/lukesargeant/pptx-base): presentations (`.pptx`)

## License

[Apache License 2.0](LICENSE): use it, change it and sell what you build,
commercially or not, keeping the license and [NOTICE](NOTICE) with it. It
comes with no warranty, and the contributors aren't liable for how it's used.

docx-base is independent and not affiliated with Microsoft; Word is
Microsoft's trademark. If you ship or sell something built on docx-base,
checking that it doesn't infringe anyone's copyright, trademarks or other
rights (including its name and how closely it resembles other
word-processing software) is your responsibility. See [NOTICE](NOTICE).

## Working on it

See [CONTRIBUTING.md](CONTRIBUTING.md) to send a change and
[SECURITY.md](SECURITY.md) to report a vulnerability.
[AGENTS.md](AGENTS.md) is the guide for contributors, human or AI: the layout,
the commands and the rules that keep files faithful.
[docs/operations.md](docs/operations.md) describes the operations and
[docs/collaboration.md](docs/collaboration.md) the co-editing protocol.
