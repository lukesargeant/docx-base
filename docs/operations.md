# Operations

Every change to a document is an operation: a JSON object the engine
applies, returning the operations that undo it. The editor's undo stack
holds those; a co-editing session orders them, and `rebase`
(`engine/src/rebase.rs`) moves one person's past another's so every copy
ends up the same. Every operation carries `"v": 2`; an engine refuses
versions it doesn't know.

Blocks (paragraphs, tables, cells, content controls) have ids. Ids are
stable while a document is open, and operations that create blocks carry
the new ids, so applying the same operations to two copies gives the same
document. While co-editing, each copy mints ids from its own range
(`set_site`), so two people pressing Enter at once never make the same id.
Positions inside a paragraph count UTF-16 code units; a picture or other
uneditable item counts as one, and bookmarks and field codes as none.

Each operation says exactly what it produces (the run properties of new
text, a new paragraph's properties, where blocks go) rather than "like its
neighbour", because the neighbour may differ in another copy by the time
the operation arrives there.

## The operations

| op       | fields                                   | does |
|----------|------------------------------------------|------|
| `text`   | `p`, `at`, `ins`, `rpr?`, `link?`        | inserts text (no paragraph breaks) into paragraph `p` with run properties `rpr` (`<w:rPr>` XML), in the hyperlink beside it if `link` |
| `del`    | `p`, `at`, `n`                           | deletes `n` units of paragraph `p`; field codes and bookmarks that also span other text stay |
| `fmt`    | `p`, `at`, `n`, `set`                    | character formatting on a range (keys as in the `format` command) |
| `rpr`    | `p`, `at`, `n`, `rpr?`                   | replaces the run properties on a range (the undo of `fmt`) |
| `ppr`    | `p`, `ppr?`                              | replaces a paragraph's properties (`<w:pPr>` XML) |
| `split`  | `p`, `at`, `new`, `ppr?`                 | Enter: the rest of `p` becomes paragraph `new`, right after it, with `ppr`; a section break moves to `new` only if `ppr` has one |
| `join`   | `p`, `at`, `next`, `n`, `sect?`          | joins paragraph `next` (length `n`) onto `p` (length `at`) and removes it; `sect` is the section break `next` ended, which moves to `p` |
| `blocks` | `in`, `after`, `del: id[]`, `ins: Snap[]` | in container `in` (a story, cell or content control), removes blocks `del` and puts `ins` right after block `after` (null: at the start) |
| `put`    | `id`, `snap: Snap`                       | replaces block `id` with a snapshot (which must keep the id): tables changing shape, pictures |
| `sect`   | `xml`                                    | replaces the body's final section properties (`""` removes them) |
| `list`   | `num`, `kind`                            | adds a list instance with that numId, `bullet` or `decimal` |
| `unlist` | `num`                                    | removes a list instance added with `list` |
| `restore`| `story`, `ins: Snap[]`                   | snapshots only: replaces every block of a story |
| `lists`  | `added: [numId, kind][]`                 | snapshots only: the list instances added since the file |

A `Snap` is `{ "xml": "<w:p>…</w:p>", "ids": ["p12", …] }`: one block's XML and
the ids of it and every block and cell inside it, in document order (an
engine refuses a snapshot whose ids don't name them all). Snapshots are
parsed exactly as files are, so they're no more trusted than files; a
snapshot restored unchanged writes back byte for byte.

Undo is `del` for `text`; `text` with the old run properties for `del`, and
`rpr` for `fmt`, when that gives back the same paragraph (so undoing doesn't
overwrite what someone else typed there meanwhile), otherwise `put` with the
old snapshot; `join` for `split` and the reverse. Applying a list of
operations is atomic: if one fails, the ones before it are undone.

A snapshot (`snapshot_ops`) rebuilds a document from the file it was opened
from: `lists`, `sect`, then `restore` for every story. Copies compare
`canonical_ops` for drift: the same, with runs merged wherever they look
the same, since edits arriving in different orders can split runs
differently while the text and formatting agree.

## Concurrent edits

`rebase(mine, theirs)` returns mine as they apply after theirs (which the
session ordered first) and theirs as they apply after mine. The rules:

- Text and deletions shift past each other; text typed inside a range
  someone deletes survives, and a range formatted while someone types in it
  doesn't take in the new text (it has its own run properties).
- A split carries edits after it into the new paragraph; a join carries
  edits in `next` into `p`. A range deleted across a split point is deleted
  on both sides.
- Formatting the same text at once: the later in the session's order wins,
  property by property; paragraph properties, the later wins outright.
- Replacing a block (`put`) or removing it wins over edits inside it, and a
  paragraph split or joined meanwhile goes with it.
- Blocks put in the same place at once: the earlier in order goes first.

`engine/tests/converge.rs` checks this with random edits from two people:
the session's order and each person's must give the same document. Known
limits, which the session's drift check repairs by sending a fresh copy:
a bookmark at a seam (where text was deleted or paragraphs joined) can land
on either side of text typed there, since positions don't count it; text
typed into a hyperlink whose text someone else deletes entirely; a block
placed in a range someone else deletes and then splits; and a section
break whose paragraph is deleted while being joined.

## Commands

The editor doesn't build operations itself. It sends commands, and the
engine turns them into operations (`engine/src/cmd.rs`) and returns
`{ ops, undo, caret }`:

| cmd          | fields |
|--------------|--------|
| `insert`     | `from`, `to`, `text`, `set?` — replace the range with text; ` ` starts a paragraph, `\n` is a line break, `\f` a page break |
| `delete`     | `from`, `to` |
| `format`     | `from`, `to`, `set` — character formatting: `b`, `i`, `u`, `s`, `color`, `sz` (half-points), `font`, `hl`, `va`; null removes |
| `para`       | `from`, `to`, `set` — `jc`, `style`, `list` (`bullet`, `number`, null), `indent` (±1), `spacing`, `keepNext`, `pageBreakBefore` |
| `table`      | `at`, `rows`, `cols` |
| `table_edit` | `at`, `act` — `row_above`, `row_below`, `col_left`, `col_right`, `del_row`, `del_col`, `del_table` |
| `image`      | `at`, `media`, `cx`, `cy`, `alt?` — `media` from `add_media`; sizes in EMU |
| `page`       | `set` — `w`, `h`, `top`, `right`, `bottom`, `left` in twips, for every section |

Positions are `{ "p": paragraphId, "o": offset }`.
