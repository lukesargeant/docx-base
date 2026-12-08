//! The document model: blocks (paragraphs, tables, content controls), and
//! inside paragraphs, runs of text, atoms and marks.
//!
//! Everything keeps the XML it was read from. A block, run or property list
//! that hasn't been edited writes back exactly what was read (`raw`), so an
//! edit to one word rewrites one run and leaves its neighbours' bytes alone.
//!
//! Positions inside a paragraph count UTF-16 code units, as the browser's
//! strings do. A run's text is its `w:t`s with `\t` for tabs, `\n` for line
//! breaks and `\u{c}` for page breaks. An atom (an image, a field, a footnote
//! reference, tracked changes: anything this engine shows but doesn't edit
//! inside) counts as one unit. A mark (bookmark ends, proofing marks, the
//! fldChar runs around a field's result) counts as zero and survives edits
//! around it.

use crate::props::{q, Props};
use crate::xml::{esc, Node};

pub type Id = String;

/// Hands out ids for new blocks: from a list (a snapshot being restored with
/// the ids it had) and then fresh ones.
pub struct Ids<'a> {
    pub given: std::collections::VecDeque<Id>,
    pub next: &'a mut u64,
}

impl Ids<'_> {
    pub fn take(&mut self, kind: char) -> Id {
        if let Some(id) = self.given.pop_front() {
            return id;
        }
        *self.next += 1;
        format!("{kind}{}", self.next)
    }
}

#[derive(Debug, Clone)]
pub struct Run {
    pub raw: Option<String>,
    /// The start tag (`<w:r w:rsidR="…">`).
    pub open: String,
    pub rpr: Option<Props>,
    pub text: String,
    pub link: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MarkKind {
    FieldBegin,
    FieldSeparate,
    FieldEnd,
    Instr(String),
    Other,
}

#[derive(Debug, Clone)]
pub struct Mark {
    pub xml: String,
    pub link: Option<usize>,
    pub kind: MarkKind,
}

#[derive(Debug, Clone)]
pub enum AtomKind {
    /// A picture: its relationship id (in the part that holds the paragraph)
    /// and size in EMU. `floating` pictures are anchored in the file; they
    /// show inline here.
    Image { rid: String, cx: f64, cy: f64, alt: String, floating: bool },
    /// Anything else, shown as its text. `cls` says what it is for display.
    Other { text: String, cls: &'static str },
}

#[derive(Debug, Clone)]
pub struct Atom {
    pub xml: String,
    pub link: Option<usize>,
    pub rpr: Option<Props>,
    pub kind: AtomKind,
}

#[derive(Debug, Clone)]
pub enum Inline {
    Run(Run),
    Mark(Mark),
    Atom(Atom),
}

impl Inline {
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn len(&self) -> usize {
        match self {
            Inline::Run(r) => u16len(&r.text),
            Inline::Mark(_) => 0,
            Inline::Atom(_) => 1,
        }
    }

    pub fn link(&self) -> Option<usize> {
        match self {
            Inline::Run(r) => r.link,
            Inline::Mark(m) => m.link,
            Inline::Atom(a) => a.link,
        }
    }

    pub fn set_link(&mut self, l: Option<usize>) {
        match self {
            Inline::Run(r) => r.link = l,
            Inline::Mark(m) => m.link = l,
            Inline::Atom(a) => a.link = l,
        }
    }

    fn xml(&self, w: &str) -> String {
        match self {
            Inline::Run(r) => r.xml(w),
            Inline::Mark(m) => m.xml.clone(),
            Inline::Atom(a) => a.xml.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Link {
    /// The `w:hyperlink` start tag.
    pub open: String,
    pub rid: Option<String>,
    pub anchor: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Para {
    pub id: Id,
    pub raw: Option<String>,
    pub open: String,
    pub ppr: Option<Props>,
    pub inl: Vec<Inline>,
    pub links: Vec<Link>,
}

#[derive(Debug, Clone)]
pub struct Cell {
    pub id: Id,
    /// Elements between the previous cell and this one (bookmarks…).
    pub pre: String,
    pub open: String,
    pub tcpr: Option<Props>,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone)]
pub struct Row {
    pub pre: String,
    pub open: String,
    /// `w:tblPrEx`, `w:trPr` and anything else before the first cell.
    pub head: String,
    pub trpr: Option<Props>,
    pub cells: Vec<Cell>,
    pub tail: String,
}

#[derive(Debug, Clone)]
pub struct Table {
    pub id: Id,
    pub raw: Option<String>,
    pub open: String,
    /// Everything before the first row (`w:tblPr`, `w:tblGrid`).
    pub head: String,
    pub tblpr: Option<Props>,
    /// Grid column widths in twips.
    pub grid: Vec<f64>,
    pub rows: Vec<Row>,
    pub tail: String,
}

/// A block container that isn't a table: a content control (`w:sdt`) or
/// custom XML around blocks.
#[derive(Debug, Clone)]
pub struct Boxed {
    pub id: Id,
    pub raw: Option<String>,
    pub open: String,
    pub blocks: Vec<Block>,
    pub close: String,
}

#[derive(Debug, Clone)]
pub struct Other {
    pub id: Id,
    pub xml: String,
}

#[derive(Debug, Clone)]
pub enum Block {
    P(Para),
    T(Table),
    B(Boxed),
    X(Other),
}

impl Block {
    pub fn id(&self) -> &str {
        match self {
            Block::P(p) => &p.id,
            Block::T(t) => &t.id,
            Block::B(b) => &b.id,
            Block::X(x) => &x.id,
        }
    }

    pub fn xml(&self, w: &str) -> String {
        match self {
            Block::P(p) => p.xml(w),
            Block::T(t) => t.xml(w),
            Block::B(b) => b.xml(w),
            Block::X(x) => x.xml.clone(),
        }
    }

    /// The ids in this block, in document order, for a snapshot.
    pub fn ids(&self, out: &mut Vec<Id>) {
        out.push(self.id().to_string());
        match self {
            Block::T(t) => {
                for r in &t.rows {
                    for c in &r.cells {
                        out.push(c.id.clone());
                        for b in &c.blocks {
                            b.ids(out);
                        }
                    }
                }
            }
            Block::B(b) => {
                for x in &b.blocks {
                    x.ids(out);
                }
            }
            _ => {}
        }
    }

    /// Forget the XML this block and everything in it was read from, so all of
    /// it is written from the model.
    pub fn forget_xml(&mut self) {
        match self {
            Block::P(p) => {
                p.raw = None;
                for i in &mut p.inl {
                    if let Inline::Run(r) = i {
                        r.raw = None;
                    }
                }
            }
            Block::T(t) => {
                t.raw = None;
                for c in t.rows.iter_mut().flat_map(|r| r.cells.iter_mut()) {
                    c.blocks.iter_mut().for_each(Block::forget_xml);
                }
            }
            Block::B(b) => {
                b.raw = None;
                b.blocks.iter_mut().for_each(Block::forget_xml);
            }
            Block::X(_) => {}
        }
    }

    /// Forget the XML this block was read from, so it is written from the model.
    pub fn touch(&mut self) {
        match self {
            Block::P(p) => p.raw = None,
            Block::T(t) => t.raw = None,
            Block::B(b) => b.raw = None,
            Block::X(_) => {}
        }
    }
}

// ---- Text positions --------------------------------------------------------

pub fn u16len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

/// The byte index of UTF-16 position `n` in `s` (clamped; a position inside a
/// surrogate pair moves to the character's end).
pub fn byte_at(s: &str, n: usize) -> usize {
    let mut units = 0;
    for (i, c) in s.char_indices() {
        if units >= n {
            return i;
        }
        units += c.len_utf16();
    }
    s.len()
}

/// Text that can go in a run: characters XML can't hold are dropped, `\r\n`
/// and `\r` become `\n`, and form feed (a page break) is kept.
pub fn clean_text(s: &str) -> String {
    let s = s.replace("\r\n", "\n").replace('\r', "\n");
    s.chars().filter(|&c| c == '\u{c}' || crate::xml::xml_char(c)).collect()
}

// ---- Reading ------------------------------------------------------------------

pub fn parse_blocks(src: &str, nodes: &[Node], ids: &mut Ids) -> Vec<Block> {
    nodes.iter().map(|n| parse_block(src, n, ids)).collect()
}

pub fn parse_block(src: &str, n: &Node, ids: &mut Ids) -> Block {
    match n.local() {
        "p" => Block::P(parse_para(src, n, ids)),
        "tbl" => Block::T(parse_table(src, n, ids)),
        "sdt" => match n.child("sdtContent") {
            Some(content) if !content.empty() => {
                let id = ids.take('b');
                Block::B(Boxed {
                    id,
                    raw: Some(n.xml(src).to_string()),
                    open: src[n.start..content.open_end].to_string(),
                    blocks: parse_blocks(src, &content.children, ids),
                    close: src[content.close_start..n.end].to_string(),
                })
            }
            _ => Block::X(Other { id: ids.take('x'), xml: n.xml(src).to_string() }),
        },
        "customXml" if !n.empty() => {
            let id = ids.take('b');
            Block::B(Boxed {
                id,
                raw: Some(n.xml(src).to_string()),
                open: n.open(src).to_string(),
                blocks: parse_blocks(src, &n.children, ids),
                close: src[n.close_start..n.end].to_string(),
            })
        }
        _ => Block::X(Other { id: ids.take('x'), xml: n.xml(src).to_string() }),
    }
}

/// A start tag as an open tag even when the element was empty (`<w:p/>`).
fn open_tag(src: &str, n: &Node) -> String {
    let o = n.open(src);
    if n.empty() {
        format!("{}>", o.trim_end_matches('>').trim_end_matches('/').trim_end())
    } else {
        o.to_string()
    }
}

const MARKS: &[&str] = &[
    "bookmarkStart", "bookmarkEnd", "proofErr", "permStart", "permEnd", "commentRangeStart", "commentRangeEnd", "moveFromRangeStart", "moveFromRangeEnd", "moveToRangeStart", "moveToRangeEnd", "customXmlInsRangeStart", "customXmlInsRangeEnd", "customXmlDelRangeStart", "customXmlDelRangeEnd",
];

pub fn parse_para(src: &str, n: &Node, ids: &mut Ids) -> Para {
    let mut p = Para { id: ids.take('p'), raw: Some(n.xml(src).to_string()), open: open_tag(src, n), ppr: None, inl: Vec::new(), links: Vec::new() };
    for c in &n.children {
        if c.is("pPr") {
            p.ppr = Some(Props::parse(src, c));
        } else if c.is("hyperlink") && !c.empty() {
            p.links.push(Link { open: c.open(src).to_string(), rid: c.attr("id").map(str::to_string), anchor: c.attr("anchor").map(str::to_string) });
            let li = p.links.len() - 1;
            for h in &c.children {
                p.inl.push(parse_inline(src, h, Some(li)));
            }
        } else {
            p.inl.push(parse_inline(src, c, None));
        }
    }
    p
}

fn parse_inline(src: &str, n: &Node, link: Option<usize>) -> Inline {
    if n.is("r") {
        return parse_run(src, n, link);
    }
    let xml = n.xml(src).to_string();
    if MARKS.contains(&n.local()) {
        return Inline::Mark(Mark { xml, link, kind: MarkKind::Other });
    }
    let cls = match n.local() {
        "ins" => "ins",
        "del" => "del",
        "fldSimple" => "field",
        "oMath" | "oMathPara" => "math",
        _ => "other",
    };
    let mut text = String::new();
    descendant_text(src, n, &mut text);
    if cls == "field" {
        if let Some(instr) = n.attr("instr") {
            // Simple fields keep their instruction, so page numbers can show live.
            let word = instr.split_whitespace().next().unwrap_or("").to_ascii_uppercase();
            if word == "PAGE" || word == "NUMPAGES" {
                return Inline::Atom(Atom { xml, link, rpr: first_rpr(src, n), kind: AtomKind::Other { text, cls: if word == "PAGE" { "page" } else { "pages" } } });
            }
        }
    }
    Inline::Atom(Atom { xml, link, rpr: first_rpr(src, n), kind: AtomKind::Other { text, cls } })
}

fn first_rpr(src: &str, n: &Node) -> Option<Props> {
    n.find("rPr").map(|r| Props::parse(src, r))
}

fn descendant_text(src: &str, n: &Node, out: &mut String) {
    for c in &n.children {
        match c.local() {
            "t" | "delText" => out.push_str(&c.text(src)),
            "tab" => out.push('\t'),
            "br" | "cr" => out.push('\n'),
            "instrText" | "delInstrText" | "rPr" | "pPr" => {}
            _ => descendant_text(src, c, out),
        }
    }
}

fn parse_run(src: &str, n: &Node, link: Option<usize>) -> Inline {
    let mut rpr = None;
    let mut text = String::new();
    let mut plain = true;
    let mut mark = None;
    let mut image = None;
    for c in &n.children {
        match c.local() {
            "rPr" => rpr = Some(Props::parse(src, c)),
            "t" => text.push_str(&c.text(src)),
            "tab" => text.push('\t'),
            "br" => text.push(if c.attr("type") == Some("page") { '\u{c}' } else { '\n' }),
            "cr" => text.push('\n'),
            "noBreakHyphen" => text.push('\u{2011}'),
            "softHyphen" => text.push('\u{ad}'),
            "lastRenderedPageBreak" => {}
            "fldChar" => {
                mark = Some(match c.attr("fldCharType") {
                    Some("begin") => MarkKind::FieldBegin,
                    Some("separate") => MarkKind::FieldSeparate,
                    Some("end") => MarkKind::FieldEnd,
                    _ => MarkKind::Other,
                })
            }
            "instrText" => mark = Some(MarkKind::Instr(c.text(src))),
            "delInstrText" => mark = Some(MarkKind::Other),
            "drawing" => {
                image = picture(c);
                if image.is_none() {
                    plain = false;
                }
            }
            _ => plain = false,
        }
    }
    let xml = n.xml(src).to_string();
    if let Some(kind) = mark {
        if text.is_empty() && image.is_none() && plain {
            return Inline::Mark(Mark { xml, link, kind });
        }
        plain = false;
    }
    if let Some(kind) = image {
        if text.is_empty() && plain {
            return Inline::Atom(Atom { xml, link, rpr, kind });
        }
        plain = false;
    }
    if !plain {
        let mut t = String::new();
        descendant_text(src, n, &mut t);
        return Inline::Atom(Atom { xml, link, rpr, kind: AtomKind::Other { text: t, cls: "other" } });
    }
    Inline::Run(Run { raw: Some(xml), open: open_tag(src, n), rpr, text, link })
}

/// A picture inside `w:drawing`: inline or anchored, with a blip to show.
fn picture(drawing: &Node) -> Option<AtomKind> {
    let (holder, floating) = match drawing.child("inline") {
        Some(i) => (i, false),
        None => (drawing.child("anchor")?, true),
    };
    let ext = holder.child("extent")?;
    let cx = ext.attr("cx")?.parse::<f64>().ok()?;
    let cy = ext.attr("cy")?.parse::<f64>().ok()?;
    let blip = holder.find("blip")?;
    let rid = blip.attr("embed")?.to_string();
    let alt = holder.child("docPr").and_then(|d| d.attr("descr")).unwrap_or("").to_string();
    (cx.is_finite() && cy.is_finite()).then_some(AtomKind::Image { rid, cx, cy, alt, floating })
}

fn parse_table(src: &str, n: &Node, ids: &mut Ids) -> Table {
    let id = ids.take('t');
    let first_row = n.children.iter().position(|c| c.is("tr"));
    let head_end = first_row.map_or(n.close_start, |i| n.children[i].start);
    let mut t = Table {
        id,
        raw: Some(n.xml(src).to_string()),
        open: open_tag(src, n),
        head: src[n.open_end.min(head_end)..head_end].to_string(),
        tblpr: n.child("tblPr").map(|p| Props::parse(src, p)),
        grid: n.child("tblGrid").map(|g| g.children.iter().filter(|c| c.is("gridCol")).map(|c| c.attr("w").and_then(crate::xml::measure).unwrap_or(0.0)).collect()).unwrap_or_default(),
        rows: Vec::new(),
        tail: String::new(),
    };
    let mut pending = String::new();
    for c in n.children.iter().skip(first_row.unwrap_or(n.children.len())) {
        if !c.is("tr") {
            pending.push_str(c.xml(src));
            continue;
        }
        let first_cell = c.children.iter().position(|x| x.is("tc"));
        let head_end = first_cell.map_or(c.close_start, |i| c.children[i].start);
        let mut row = Row {
            pre: std::mem::take(&mut pending),
            open: open_tag(src, c),
            head: src[c.open_end.min(head_end)..head_end].to_string(),
            trpr: c.child("trPr").map(|p| Props::parse(src, p)),
            cells: Vec::new(),
            tail: String::new(),
        };
        let mut cell_pre = String::new();
        for x in c.children.iter().skip(first_cell.unwrap_or(c.children.len())) {
            if !x.is("tc") {
                cell_pre.push_str(x.xml(src));
                continue;
            }
            let cid = ids.take('c');
            let tcpr = x.child("tcPr").map(|p| Props::parse(src, p));
            let content: Vec<Node> = x.children.iter().filter(|k| !k.is("tcPr")).cloned().collect();
            row.cells.push(Cell { id: cid, pre: std::mem::take(&mut cell_pre), open: open_tag(src, x), tcpr, blocks: parse_blocks(src, &content, ids) });
        }
        row.tail = cell_pre;
        t.rows.push(row);
    }
    t.tail = pending;
    t
}

// ---- Writing --------------------------------------------------------------------

impl Run {
    pub fn xml(&self, w: &str) -> String {
        if let Some(r) = &self.raw {
            return r.clone();
        }
        let mut s = self.open.clone();
        if let Some(p) = &self.rpr {
            s.push_str(&p.xml());
        }
        let mut buf = String::new();
        let flush = |buf: &mut String, s: &mut String| {
            if !buf.is_empty() {
                let space = if buf.starts_with(' ') || buf.ends_with(' ') || buf.contains("  ") { " xml:space=\"preserve\"" } else { "" };
                s.push_str(&format!("<{}{space}>{}</{}>", q(w, "t"), esc(buf), q(w, "t")));
                buf.clear();
            }
        };
        for c in self.text.chars() {
            let el = match c {
                '\t' => format!("<{}/>", q(w, "tab")),
                '\n' => format!("<{}/>", q(w, "br")),
                '\u{c}' => format!("<{} {}=\"page\"/>", q(w, "br"), q(w, "type")),
                '\u{2011}' => format!("<{}/>", q(w, "noBreakHyphen")),
                '\u{ad}' => format!("<{}/>", q(w, "softHyphen")),
                c => {
                    buf.push(c);
                    continue;
                }
            };
            flush(&mut buf, &mut s);
            s.push_str(&el);
        }
        flush(&mut buf, &mut s);
        s.push_str(&format!("</{}>", q(w, "r")));
        s
    }
}

impl Para {
    pub fn len(&self) -> usize {
        self.inl.iter().map(Inline::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The paragraph's text, with U+FFFC for each atom.
    pub fn text(&self) -> String {
        let mut s = String::new();
        for i in &self.inl {
            match i {
                Inline::Run(r) => s.push_str(&r.text),
                Inline::Atom(_) => s.push('\u{fffc}'),
                Inline::Mark(_) => {}
            }
        }
        s
    }

    pub fn xml(&self, w: &str) -> String {
        if let Some(r) = &self.raw {
            return r.clone();
        }
        let mut s = self.open.clone();
        if let Some(p) = &self.ppr {
            s.push_str(&p.xml());
        }
        let mut cur: Option<usize> = None;
        let close_link = format!("</{}>", q(w, "hyperlink"));
        for i in &self.inl {
            let l = i.link().filter(|&l| l < self.links.len());
            if l != cur {
                if cur.is_some() {
                    s.push_str(&close_link);
                }
                if let Some(l) = l {
                    s.push_str(&self.links[l].open);
                }
                cur = l;
            }
            s.push_str(&i.xml(w));
        }
        if cur.is_some() {
            s.push_str(&close_link);
        }
        s.push_str(&format!("</{}>", q(w, "p")));
        s
    }

    /// The paragraph style's id.
    pub fn style(&self) -> Option<&str> {
        self.ppr.as_ref().and_then(|p| p.val("pStyle"))
    }
}

impl Table {
    pub fn xml(&self, w: &str) -> String {
        if let Some(r) = &self.raw {
            return r.clone();
        }
        let mut s = self.open.clone();
        s.push_str(&self.head);
        for r in &self.rows {
            s.push_str(&r.pre);
            s.push_str(&r.open);
            s.push_str(&r.head);
            for c in &r.cells {
                s.push_str(&c.pre);
                s.push_str(&c.open);
                if let Some(p) = &c.tcpr {
                    s.push_str(&p.xml());
                }
                for b in &c.blocks {
                    s.push_str(&b.xml(w));
                }
                s.push_str(&format!("</{}>", q(w, "tc")));
            }
            s.push_str(&r.tail);
            s.push_str(&format!("</{}>", q(w, "tr")));
        }
        s.push_str(&self.tail);
        s.push_str(&format!("</{}>", q(w, "tbl")));
        s
    }

    /// The grid's head rewritten from `grid` (after columns are added or removed).
    pub fn set_grid(&mut self, w: &str, grid: Vec<f64>) {
        let cols: String = grid.iter().map(|g| format!("<{} {}=\"{}\"/>", q(w, "gridCol"), q(w, "w"), g.round() as i64)).collect();
        let new_grid = format!("<{g}>{cols}</{g}>", g = q(w, "tblGrid"));
        self.head = match crate::xml::parse(&format!("<x>{}</x>", self.head)) {
            Ok(root) => match root.child("tblGrid") {
                Some(g) => {
                    let wrapped = format!("<x>{}</x>", self.head);
                    let inner = crate::xml::splice(&wrapped, vec![(g.start, g.end, new_grid)]);
                    inner[3..inner.len() - 4].to_string()
                }
                None => format!("{}{new_grid}", self.head),
            },
            Err(_) => format!("{}{new_grid}", self.head),
        };
        self.grid = grid;
        self.raw = None;
    }
}

impl Boxed {
    pub fn xml(&self, w: &str) -> String {
        if let Some(r) = &self.raw {
            return r.clone();
        }
        let mut s = self.open.clone();
        for b in &self.blocks {
            s.push_str(&b.xml(w));
        }
        s.push_str(&self.close);
        s
    }
}

/// A snapshot of blocks: their XML and ids, enough to put them back exactly.
#[derive(Debug, Clone, PartialEq)]
pub struct Snap {
    pub xml: String,
    pub ids: Vec<Id>,
}

impl Snap {
    pub fn of(b: &Block, w: &str) -> Snap {
        let mut ids = Vec::new();
        b.ids(&mut ids);
        Snap { xml: b.xml(w), ids }
    }

    /// The block again. Snapshots are as untrusted as files (they arrive in
    /// operations), so this is the same parser.
    pub fn restore(&self, next: &mut u64) -> Result<Block, String> {
        let n = crate::xml::parse(&self.xml)?;
        if n.end != self.xml.len() || n.start != self.xml.len() - self.xml.trim_start().len() {
            return Err("a snapshot must be one element".into());
        }
        let mut ids = Ids { given: self.ids.iter().cloned().collect(), next };
        Ok(parse_block(&self.xml, &n, &mut ids))
    }
}
