//! docx-base's document engine.
//!
//! - `xml`: an element tree that remembers byte spans, escaping, relationships
//! - `zip`, `package`: reading and writing the package, part by part
//! - `props`: property elements (`w:rPr`, `w:pPr`…) as ordered child lists
//! - `model`: blocks, paragraphs, runs, atoms and marks, read and written
//! - `styles`, `numbering`: styles, theme, effective formatting, list labels
//! - `docx`: import (following relationships) and export (only what changed)
//! - `edit`: edits inside paragraphs
//! - `ops`: every change as versioned JSON with its undo
//! - `cmd`: editor commands built from operations
//! - `view`: the JSON the browser draws
//! - `json`: JSON without dependencies
//! - `ffi`: the WebAssembly interface

pub mod cmd;
pub mod docx;
pub mod edit;
pub mod ffi;
pub mod json;
pub mod model;
pub mod numbering;
pub mod ops;
pub mod rebase;
pub mod package;
pub mod props;
pub mod styles;
pub mod view;
pub mod xml;
pub mod zip;
