//! What the browser draws: the document as JSON, with every style resolved
//! to plain values (lengths in CSS pixels at 96 dpi, font sizes in points,
//! colours as six hex digits). Nothing from the file reaches the browser as
//! markup or CSS text; strings are text, and everything else is a number,
//! a checked colour or one of a few known words.
//!
//! The view is incremental: each top-level block has a revision, and
//! `view(since)` sends only blocks changed after `since`. A paragraph whose
//! list label or contextual spacing changes because of an edit elsewhere
//! gets a new revision too.

use std::collections::HashMap;
use std::fmt::Write;

use crate::docx::{Doc, Kind};
use crate::json::{num, quote};
use crate::model::{AtomKind, Block, Inline, MarkKind, Para};
use crate::props::Props;
use crate::styles::{Look, PLook};

/// Twips to pixels (1440 per inch, 96 pixels per inch).
fn px(tw: f64) -> String {
    num((tw / 15.0 * 100.0).round() / 100.0)
}

fn emu_px(emu: f64) -> String {
    num((emu / 9525.0 * 100.0).round() / 100.0)
}

pub fn para_look(doc: &Doc, p: &Para, table_style: Option<&str>) -> PLook {
    let mut l = PLook::default();
    if let Some(d) = &doc.styles.def_ppr {
        l.apply(d);
    }
    if let Some(ts) = table_style {
        for s in doc.styles.chain(ts) {
            if let Some(pp) = &s.ppr {
                l.apply(pp);
            }
        }
    }
    let style = p.style().map(str::to_string).or_else(|| doc.styles.default_para.clone());
    if let Some(st) = &style {
        for s in doc.styles.chain(st) {
            if let Some(pp) = &s.ppr {
                l.apply(pp);
            }
        }
    }
    let mut probe = l.clone();
    if let Some(pp) = &p.ppr {
        probe.apply(pp);
    }
    if let Some((n, lvl)) = &probe.num {
        if let Some(level) = doc.numbering.level(n, *lvl) {
            if let Some(lp) = &level.ppr {
                l.apply(lp);
            }
        }
    }
    if let Some(pp) = &p.ppr {
        l.apply(pp);
    }
    l
}

/// The formatting a paragraph's text starts from, before a run's own.
fn base_look(doc: &Doc, p: &Para, table_style: Option<&str>) -> Look {
    let mut l = Look::default();
    if doc.styles.def_rpr.is_some() || doc.styles.theme.minor.is_some() {
        l.font = doc.styles.theme.minor.clone().or(l.font);
    }
    if let Some(d) = &doc.styles.def_rpr {
        l.apply(d, &doc.styles.theme);
    }
    if let Some(ts) = table_style {
        for s in doc.styles.chain(ts) {
            if let Some(rp) = &s.rpr {
                l.apply(rp, &doc.styles.theme);
            }
        }
    }
    let style = p.style().map(str::to_string).or_else(|| doc.styles.default_para.clone());
    if let Some(st) = &style {
        for s in doc.styles.chain(st) {
            if let Some(rp) = &s.rpr {
                l.apply(rp, &doc.styles.theme);
            }
        }
    }
    l
}

fn run_look(doc: &Doc, base: &Look, rpr: Option<&Props>) -> Look {
    let mut l = base.clone();
    if let Some(rp) = rpr {
        if let Some(cs) = rp.val("rStyle") {
            for s in doc.styles.chain(cs) {
                if let Some(x) = &s.rpr {
                    l.apply(x, &doc.styles.theme);
                }
            }
        }
        l.apply(rp, &doc.styles.theme);
    }
    l
}

fn mark_rpr(p: &Para) -> Option<Props> {
    p.ppr.as_ref().and_then(|pp| pp.get("rPr")).and_then(|i| Props::from_xml(&i.xml).ok())
}

fn push_look(s: &mut String, l: &Look) {
    if l.b {
        s.push_str(",\"b\":1");
    }
    if l.i {
        s.push_str(",\"i\":1");
    }
    if let Some(u) = &l.u {
        let _ = write!(s, ",\"u\":{}", quote(u));
    }
    if l.strike {
        s.push_str(",\"s\":1");
    }
    if let Some(c) = &l.color {
        let _ = write!(s, ",\"c\":\"{c}\"");
    }
    if let Some((_, c)) = &l.hl {
        let _ = write!(s, ",\"hl\":\"{c}\"");
    } else if let Some(c) = &l.shd {
        let _ = write!(s, ",\"hl\":\"{c}\"");
    }
    let _ = write!(s, ",\"sz\":{}", num(l.sz / 2.0));
    if let Some(f) = &l.font {
        let _ = write!(s, ",\"f\":{}", quote(f));
    }
    if let Some(v) = l.va {
        let _ = write!(s, ",\"va\":\"{}\"", if v == "superscript" { "sup" } else { "sub" });
    }
    if l.caps {
        s.push_str(",\"caps\":1");
    }
    if l.small_caps {
        s.push_str(",\"sc\":1");
    }
    if l.hidden {
        s.push_str(",\"h\":1");
    }
}

/// Only links a browser can follow safely leave the engine.
fn safe_href(h: &str) -> bool {
    let lower = h.trim_start().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:")
}

/// What `view` knows about a paragraph beyond its own XML.
#[derive(Clone)]
struct Derived {
    label: Option<String>,
    zero_before: bool,
    zero_after: bool,
}

struct Ctx<'a> {
    doc: &'a Doc,
    story: &'a str,
    derived: &'a HashMap<String, Derived>,
}

fn para_json(cx: &Ctx, p: &Para, table_style: Option<&str>, out: &mut String) {
    let doc = cx.doc;
    let pl = para_look(doc, p, table_style);
    let base = base_look(doc, p, table_style);
    let d = cx.derived.get(&p.id);
    let _ = write!(out, "{{\"t\":\"p\",\"id\":{}", quote(&p.id));
    if let Some(s) = p.style().or(doc.styles.default_para.as_deref()) {
        let _ = write!(out, ",\"s\":{}", quote(s));
    }
    if let Some(j) = pl.jc {
        let _ = write!(out, ",\"jc\":\"{j}\"");
    }
    let _ = write!(out, ",\"l\":{},\"r\":{},\"fi\":{}", px(pl.left), px(pl.right), px(pl.first));
    let before = if d.is_some_and(|d| d.zero_before) { 0.0 } else { pl.before };
    let after = if d.is_some_and(|d| d.zero_after) { 0.0 } else { pl.after };
    let _ = write!(out, ",\"sb\":{},\"sa\":{}", px(before), px(after));
    match pl.line {
        Some((v, "auto")) => {
            let _ = write!(out, ",\"lh\":{}", num((v / 240.0 * 1000.0).round() / 1000.0));
        }
        Some((v, "exact")) => {
            let _ = write!(out, ",\"lx\":{}", px(v));
        }
        Some((v, _)) => {
            let _ = write!(out, ",\"ll\":{}", px(v));
        }
        None => {}
    }
    if pl.keep_next {
        out.push_str(",\"kn\":1");
    }
    if pl.break_before {
        out.push_str(",\"pb\":1");
    }
    if let Some(bg) = &pl.shd {
        let _ = write!(out, ",\"bg\":\"{bg}\"");
    }
    let mark = mark_rpr(p);
    let mark_look = run_look(doc, &base, mark.as_ref());
    out.push_str(",\"m\":{\"_\":0");
    push_look(out, &mark_look);
    out.push('}');
    if let (Some(d), Some((n, lvl))) = (d, &pl.num) {
        if let Some(label) = &d.label {
            let level = doc.numbering.level(n, *lvl);
            let mut ll = mark_look.clone();
            if let Some(rp) = level.and_then(|l| l.rpr.as_ref()) {
                ll.apply(rp, &doc.styles.theme);
            }
            ll.u = None;
            let suff = level.map_or("tab", |l| match l.suff.as_str() {
                "space" => "space",
                "nothing" => "nothing",
                _ => "tab",
            });
            let _ = write!(out, ",\"lbl\":{{\"t\":{},\"suff\":\"{suff}\"", quote(label));
            push_look(out, &ll);
            out.push('}');
        }
    }
    if p.ppr.as_ref().is_some_and(|pp| pp.get("sectPr").is_some()) {
        out.push_str(",\"sect\":1");
    }
    out.push_str(",\"runs\":[");
    let mut o = 0usize;
    let mut first = true;
    let mut field: Option<String> = None;
    let mut instr = String::new();
    let mut in_instr = false;
    for i in &p.inl {
        let href = i.link().and_then(|l| p.links.get(l)).and_then(|lk| match (&lk.rid, &lk.anchor) {
            (Some(rid), _) => doc.link_target(cx.story, rid).filter(|h| safe_href(h)).map(str::to_string),
            (None, Some(a)) => Some(format!("#{a}")),
            _ => None,
        });
        match i {
            Inline::Mark(m) => {
                match &m.kind {
                    MarkKind::FieldBegin => {
                        in_instr = true;
                        instr.clear();
                    }
                    MarkKind::Instr(t) if in_instr => instr.push_str(t),
                    MarkKind::FieldSeparate => {
                        in_instr = false;
                        let word = instr.split_whitespace().next().unwrap_or("").to_ascii_uppercase();
                        field = (word == "PAGE" || word == "NUMPAGES").then_some(word);
                    }
                    MarkKind::FieldEnd => {
                        in_instr = false;
                        field = None;
                    }
                    _ => {}
                }
                continue;
            }
            Inline::Run(r) => {
                if !first {
                    out.push(',');
                }
                first = false;
                let _ = write!(out, "{{\"o\":{o},\"t\":{}", quote(&r.text));
                push_look(out, &run_look(doc, &base, r.rpr.as_ref()));
                if let Some(f) = &field {
                    let _ = write!(out, ",\"fld\":\"{f}\"");
                }
                if let Some(h) = &href {
                    let _ = write!(out, ",\"a\":{}", quote(h));
                }
                out.push('}');
            }
            Inline::Atom(a) => {
                if !first {
                    out.push(',');
                }
                first = false;
                let _ = write!(out, "{{\"o\":{o}");
                match &a.kind {
                    AtomKind::Image { rid, cx: w, cy: h, alt, floating } => {
                        let _ = write!(out, ",\"img\":{},\"story\":{},\"w\":{},\"h\":{},\"alt\":{}", quote(rid), quote(cx.story), emu_px(*w), emu_px(*h), quote(alt));
                        if *floating {
                            out.push_str(",\"float\":1");
                        }
                    }
                    AtomKind::Other { text, cls } => {
                        let _ = write!(out, ",\"x\":{},\"cls\":\"{cls}\"", quote(text));
                        push_look(out, &run_look(doc, &base, a.rpr.as_ref()));
                    }
                }
                if let Some(h) = &href {
                    let _ = write!(out, ",\"a\":{}", quote(h));
                }
                out.push('}');
            }
        }
        o += i.len();
    }
    let _ = write!(out, "],\"len\":{o}}}");
}

/// A border as `[width px, "RRGGBB" or ""]`, or null for none.
fn border(p: Option<&Props>, side: &str) -> Option<String> {
    let p = p?;
    let item = p.get(side)?;
    let val = item.attr("val").unwrap_or("none");
    if val == "none" || val == "nil" {
        return Some("null".into());
    }
    let sz = item.attr("sz").and_then(|v| v.parse::<f64>().ok()).unwrap_or(4.0).clamp(2.0, 96.0);
    let color = item.attr("color").and_then(crate::styles::hex).unwrap_or_default();
    // Eighths of a point, to pixels; double borders show thicker.
    let w = (sz / 8.0 * 4.0 / 3.0 * if val == "double" { 3.0 } else { 1.0 }).max(1.0);
    Some(format!("[{},\"{color}\"]", num((w * 100.0).round() / 100.0)))
}

fn borders_json(p: Option<&Props>) -> Option<String> {
    let b = p?.get("tblBorders").or(p?.get("tcBorders"))?;
    let inner = Props::from_xml(&b.xml).ok()?;
    let mut parts = Vec::new();
    for (side, key) in [("top", "t"), ("left", "l"), ("start", "l"), ("bottom", "b"), ("right", "r"), ("end", "r"), ("insideH", "h"), ("insideV", "v")] {
        if let Some(v) = border(Some(&inner), side) {
            if !parts.iter().any(|p: &String| p.starts_with(&format!("\"{key}\""))) {
                parts.push(format!("\"{key}\":{v}"));
            }
        }
    }
    Some(format!("{{{}}}", parts.join(",")))
}

fn table_json(cx: &Ctx, t: &crate::model::Table, out: &mut String) {
    let doc = cx.doc;
    let style = t.tblpr.as_ref().and_then(|p| p.val("tblStyle")).map(str::to_string).or_else(|| doc.styles.default_table.clone());
    let _ = write!(out, "{{\"t\":\"tbl\",\"id\":{}", quote(&t.id));
    let cols: Vec<String> = t.grid.iter().map(|g| px(*g)).collect();
    let _ = write!(out, ",\"cols\":[{}]", cols.join(","));
    // Borders: the table's own, else its style's (nearest in the chain).
    let mut bd = borders_json(t.tblpr.as_ref());
    let mut margin = 108.0;
    if let Some(st) = &style {
        for s in doc.styles.chain(st).iter().rev() {
            if bd.is_none() {
                bd = borders_json(s.tblpr.as_ref());
            }
        }
        for s in doc.styles.chain(st) {
            if let Some(m) = s.tblpr.as_ref().and_then(|p| p.get("tblCellMar")).and_then(|i| Props::from_xml(&i.xml).ok()) {
                if let Some(v) = m.attr("left", "w").or(m.attr("start", "w")).and_then(crate::xml::measure) {
                    margin = v;
                }
            }
        }
    }
    if let Some(m) = t.tblpr.as_ref().and_then(|p| p.get("tblCellMar")).and_then(|i| Props::from_xml(&i.xml).ok()) {
        if let Some(v) = m.attr("left", "w").or(m.attr("start", "w")).and_then(crate::xml::measure) {
            margin = v;
        }
    }
    if let Some(b) = bd {
        let _ = write!(out, ",\"bd\":{b}");
    }
    let _ = write!(out, ",\"pad\":{}", px(margin.clamp(0.0, 2000.0)));
    if let Some(j) = t.tblpr.as_ref().and_then(|p| p.val("jc")) {
        if j == "center" || j == "right" || j == "end" {
            let _ = write!(out, ",\"jc\":\"{}\"", if j == "center" { "center" } else { "right" });
        }
    }
    if let Some(ind) = t.tblpr.as_ref().and_then(|p| p.attr("tblInd", "w")).and_then(crate::xml::measure) {
        let _ = write!(out, ",\"ind\":{}", px(ind.clamp(-20000.0, 20000.0)));
    }
    out.push_str(",\"rows\":[");
    for (ri, row) in t.rows.iter().enumerate() {
        if ri > 0 {
            out.push(',');
        }
        out.push_str("{\"cells\":[");
        for (ci, c) in row.cells.iter().enumerate() {
            if ci > 0 {
                out.push(',');
            }
            let tc = c.tcpr.as_ref();
            let _ = write!(out, "{{\"id\":{}", quote(&c.id));
            if let Some(s) = tc.and_then(|p| p.val("gridSpan")).and_then(|v| v.parse::<u32>().ok()) {
                let _ = write!(out, ",\"span\":{}", s.clamp(1, 63));
            }
            if let Some(vm) = tc.and_then(|p| p.get("vMerge")) {
                let _ = write!(out, ",\"vm\":\"{}\"", if vm.attr("val") == Some("restart") { "r" } else { "c" });
            }
            if let Some(bg) = tc.and_then(|p| p.attr("shd", "fill")).and_then(crate::styles::hex) {
                let _ = write!(out, ",\"bg\":\"{bg}\"");
            }
            if let Some(v) = tc.and_then(|p| p.val("vAlign")) {
                if v == "center" || v == "bottom" {
                    let _ = write!(out, ",\"va\":\"{v}\"");
                }
            }
            if let Some(b) = borders_json(tc) {
                let _ = write!(out, ",\"bd\":{b}");
            }
            out.push_str(",\"blocks\":[");
            blocks_json(cx, &c.blocks, style.as_deref(), out);
            out.push_str("]}");
        }
        out.push_str("]}");
    }
    out.push_str("]}");
}

fn blocks_json(cx: &Ctx, blocks: &[Block], table_style: Option<&str>, out: &mut String) {
    for (i, b) in blocks.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        block_json(cx, b, table_style, out);
    }
}

fn block_json(cx: &Ctx, b: &Block, table_style: Option<&str>, out: &mut String) {
    match b {
        Block::P(p) => para_json(cx, p, table_style, out),
        Block::T(t) => table_json(cx, t, out),
        Block::B(x) => {
            let _ = write!(out, "{{\"t\":\"box\",\"id\":{},\"blocks\":[", quote(&x.id));
            blocks_json(cx, &x.blocks, table_style, out);
            out.push_str("]}");
        }
        Block::X(x) => {
            let _ = write!(out, "{{\"t\":\"x\",\"id\":{}}}", quote(&x.id));
        }
    }
}

/// Walk a container's paragraphs: (paragraph, top-level block index,
/// table style), and contextual spacing between neighbours.
fn walk<'a>(doc: &Doc, blocks: &'a [Block], top: Option<usize>, ts: Option<String>, out: &mut Vec<(&'a Para, usize, Option<String>, bool, bool)>) {
    for (i, b) in blocks.iter().enumerate() {
        let t = top.unwrap_or(i);
        match b {
            Block::P(p) => {
                let me = para_look(doc, p, ts.as_deref());
                let style = p.style().map(str::to_string).or_else(|| doc.styles.default_para.clone());
                let same = |j: Option<usize>| -> bool {
                    match j.and_then(|j| blocks.get(j)) {
                        Some(Block::P(q)) => q.style().map(str::to_string).or_else(|| doc.styles.default_para.clone()) == style,
                        _ => false,
                    }
                };
                let zb = me.contextual && same(i.checked_sub(1));
                let za = me.contextual && same(Some(i + 1));
                out.push((p, t, ts.clone(), zb, za));
            }
            Block::T(tb) => {
                let style = tb.tblpr.as_ref().and_then(|p| p.val("tblStyle")).map(str::to_string).or_else(|| doc.styles.default_table.clone());
                for r in &tb.rows {
                    for c in &r.cells {
                        walk(doc, &c.blocks, Some(t), style.clone(), out);
                    }
                }
            }
            Block::B(x) => walk(doc, &x.blocks, Some(t), ts.clone(), out),
            Block::X(_) => {}
        }
    }
}

fn sect_json(doc: &Doc, sp: Option<&Props>, prev: &mut [Option<String>; 6], end: Option<&str>) -> String {
    let get = |el: &str, a: &str, d: f64| sp.and_then(|p| p.attr(el, a)).and_then(crate::xml::measure).filter(|v| v.is_finite() && *v >= 0.0 && *v < 1e6).unwrap_or(d);
    if let Some(p) = sp {
        for it in p.items.iter().filter(|i| i.name == "headerReference" || i.name == "footerReference") {
            let slot = match (it.name.as_str(), it.attr("type")) {
                ("headerReference", Some("first")) => 1,
                ("headerReference", Some("even")) => 2,
                ("headerReference", _) => 0,
                ("footerReference", Some("first")) => 4,
                ("footerReference", Some("even")) => 5,
                _ => 3,
            };
            prev[slot] = it.attr("id").and_then(|rid| doc.story_for_rel(rid)).map(str::to_string);
        }
    }
    let story = |s: &Option<String>| s.as_ref().map_or("null".into(), |x| quote(x));
    let title = sp.and_then(|p| p.flag("titlePg")).unwrap_or(false);
    format!(
        "{{\"w\":{},\"h\":{},\"mt\":{},\"mr\":{},\"mb\":{},\"ml\":{},\"hd\":{},\"fd\":{},\"hdr\":{},\"hdr1\":{},\"ftr\":{},\"ftr1\":{},\"tp\":{},\"end\":{}}}",
        px(get("pgSz", "w", 12240.0).max(1440.0)),
        px(get("pgSz", "h", 15840.0).max(1440.0)),
        px(get("pgMar", "top", 1440.0)),
        px(get("pgMar", "right", 1440.0)),
        px(get("pgMar", "bottom", 1440.0)),
        px(get("pgMar", "left", 1440.0)),
        px(get("pgMar", "header", 720.0)),
        px(get("pgMar", "footer", 720.0)),
        story(&prev[0]),
        story(&prev[1]),
        story(&prev[3]),
        story(&prev[4]),
        u8::from(title),
        end.map_or("null".into(), quote)
    )
}

fn pretty(name: &str) -> String {
    let mut c = name.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

impl Doc {
    /// The view as JSON, with the content of blocks changed after `since`
    /// (0 for everything).
    pub fn view(&mut self, since: u64) -> String {
        // Labels and contextual spacing depend on neighbours: recompute them,
        // and give paragraphs whose values changed a new revision.
        let mut derived: HashMap<String, Derived> = HashMap::new();
        let mut bump: Vec<String> = Vec::new();
        for story in &self.stories {
            let mut items = Vec::new();
            walk(self, &story.blocks, None, None, &mut items);
            let nums: Vec<Option<(String, u32)>> = items.iter().map(|(p, _, ts, _, _)| para_look(self, p, ts.as_deref()).num).collect();
            let labels = self.numbering.labels(&nums);
            for ((p, top, _, zb, za), label) in items.into_iter().zip(labels) {
                let d = Derived { label, zero_before: zb, zero_after: za };
                let key = format!("{:?}|{zb}|{za}", d.label);
                if self.derived.get(&p.id) != Some(&key) {
                    bump.push(story.blocks[top].id().to_string());
                    bump.push(p.id.clone());
                    bump.push(key);
                }
                derived.insert(p.id.clone(), d);
            }
        }
        if !bump.is_empty() {
            self.rev += 1;
            for chunk in bump.chunks(3) {
                self.revs.insert(chunk[0].clone(), self.rev);
                self.derived.insert(chunk[1].clone(), chunk[2].clone());
            }
        }
        let mut out = format!("{{\"rev\":{},\"stories\":{{", self.rev);
        for (si, story) in self.stories.iter().enumerate() {
            if si > 0 {
                out.push(',');
            }
            let _ = write!(out, "{}:{{\"kind\":\"{}\",\"order\":[", quote(&story.id), match story.kind {
                Kind::Body => "body",
                Kind::Header => "header",
                Kind::Footer => "footer",
            });
            for (i, b) in story.blocks.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let _ = write!(out, "[{},{}]", quote(b.id()), self.revs.get(b.id()).copied().unwrap_or(0));
            }
            out.push_str("]}");
        }
        out.push_str("},\"blocks\":{");
        let mut first = true;
        for story in &self.stories {
            let cx = Ctx { doc: self, story: &story.id, derived: &derived };
            for b in &story.blocks {
                let rev = self.revs.get(b.id()).copied().unwrap_or(0);
                if since > 0 && rev <= since {
                    continue;
                }
                if !first {
                    out.push(',');
                }
                first = false;
                let _ = write!(out, "{}:", quote(b.id()));
                block_json(&cx, b, None, &mut out);
            }
        }
        out.push_str("},\"sections\":[");
        let mut prev: [Option<String>; 6] = Default::default();
        let mut n = 0;
        for b in &self.stories[0].blocks {
            if let Block::P(p) = b {
                if let Some(it) = p.ppr.as_ref().and_then(|pp| pp.get("sectPr")) {
                    let sp = Props::from_xml(&it.xml).ok();
                    if n > 0 {
                        out.push(',');
                    }
                    n += 1;
                    out.push_str(&sect_json(self, sp.as_ref(), &mut prev, Some(&p.id)));
                }
            }
        }
        if n > 0 {
            out.push(',');
        }
        out.push_str(&sect_json(self, self.stories[0].sect.as_ref(), &mut prev, None));
        out.push_str("],\"styles\":[");
        let mut used: Vec<&str> = Vec::new();
        let mut ps = Vec::new();
        Doc::paras(&self.stories[0].blocks, &mut ps);
        for p in ps {
            if let Some(s) = p.style() {
                if !used.contains(&s) {
                    used.push(s);
                }
            }
        }
        let mut first = true;
        for s in &self.styles.list {
            if s.kind != "paragraph" || !(used.contains(&s.id.as_str()) || (s.quick && !s.hidden) || self.styles.default_para.as_deref() == Some(&s.id)) {
                continue;
            }
            if !first {
                out.push(',');
            }
            first = false;
            let _ = write!(out, "[{},{}]", quote(&s.id), quote(&pretty(&s.name)));
        }
        out.push_str("]}");
        out
    }
}
