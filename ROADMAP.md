# Roadmap

What works is in the [README](README.md). This file lists what's missing,
roughly in the order people miss it, and notes worth knowing before changing
the areas involved. Update it when you close or find a gap.

## Deeper document features

Each is kept intact in files today (as atoms and marks in `model.rs`) and
shown where it has text; none is editable yet.

- **Tracked changes.** `w:ins` and `w:del` show as underlined and struck
  through, uneditable. Next: accept and reject, then recording edits as
  revisions (operations would carry author and date).
- **Comments.** Ranges and references are kept; `comments.xml` isn't read.
  Next: show them in a margin, then add and reply.
- **Fields.** Complex fields keep their codes; the result text is editable.
  `PAGE` and `NUMPAGES` show live in headers and footers. Next: tables of
  contents, cross-references and dates updated on request.
- **Footnotes and endnotes.** References show as atoms; `footnotes.xml`
  isn't read or laid out.
- **Floating shapes and pictures.** Anchored pictures show inline at their
  anchor; text boxes, shapes and wrapping aren't drawn. Charts and
  embedded objects show as placeholders.

## Editing

- Custom tab stops (`w:tabs`): tabs use the default 0.5″ grid.
- Paragraph borders and shading patterns; page borders; columns.
- Resizing pictures; inserting links; find and replace.
- Table cell merge and split; row heights; repeated header rows on new
  pages; table styles' conditional formatting (first row, banding).
- Editing styles and creating new ones; the style gallery offers the
  file's quick styles only.
- Rich paste (HTML in, formatted runs out); copy keeps text only.
- Page setup applies to every section at once; per-section setup, page
  number restarts, and different first-page or even-page headers (shown,
  but not created in the editor).
- Right-to-left and vertical text; East Asian line breaking.
- Widow and orphan control, keep-lines-together; hyphenation.

## Files

- Opening a password-protected file says so; docx-base can't decrypt it.
- Checked against Apache POI's 130 test documents (2026-11): every file
  opens and round-trips or is refused with an error.

## Editor

- Layout re-places every page after each edit (about 40 ms per keystroke
  at 190 pages). Next: re-place only from the first changed page.
- Line height approximates single spacing as 1.17 × the font size; fonts
  the browser lacks fall back to look-alikes, so line breaks can differ
  from the file's original layout.
- Zoom, print and PDF export; a ruler.
- Screen readers: the caret and selection are drawn, not native.
- Touch: selection handles and the on-screen keyboard on phones.

## Collaboration

Co-editing works when a host shares a document (docs/collaboration.md):
operations rebase over each other (`engine/src/rebase.rs`, checked by a
randomized convergence test), the host's session orders them, and
each person's undo is rebased over others' edits. Missing:

- Pictures in shared documents: their bytes don't travel in operations, so
  inserting one is refused while shared.
- Exact convergence in four rare cases, repaired by the drift check's fresh
  copy (docs/operations.md, "Concurrent edits"): a bookmark at a seam, text
  typed into a hyperlink someone deletes entirely, a block placed in a range
  someone deletes and then splits, a section break deleted while joined.
- Table structure edits (rows, columns) replace the whole table, so they win
  over typing in that table at the same moment.
- Others' selections (only carets show), and a viewer role.

## Desktop word processor checks

Checked 2026-11-26 in Word for Mac 16.77 with the exports from
`engine/tests/word_check.rs`; all five opened without a repair prompt:

- Typing, splitting and deleting across paragraphs (a bookmark inside the
  deleted range), a header edit, and run formatting (font, bold, size,
  colour) read back as written.
- A numbered list added to a blank document (new `numbering.xml`) numbers
  1., 2.; a bullet list added to a file with numbering shows its bullet.
- Inserted tables, rows and columns, and a deleted column, have the expected
  shape; an inserted picture has its size (100 × 75 px).
- Tracked changes, a comment, a footnote reference, a content control, a
  floating picture and a simple field survive edits around them.
- A list paragraph set to centred shows centred on screen. (Word's scripting
  reports it as left-aligned; trust the screen, not that property.)

Still open:

- Page setup: on screen the margins are half an inch and the landscape
  section turned portrait, as set. Whether Word reads the size as A4
  (`w:pgSz` 11906 × 16838, as written) needs a licensed copy, whose
  Layout → Size shows it; view-only Word and its scripting don't.
