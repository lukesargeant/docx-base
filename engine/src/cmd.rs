//! Editor commands: what a keystroke or ribbon button means, turned into
//! operations. A command applies its operations as it builds them and
//! returns them, their undo, and where the caret goes.

use crate::docx::Doc;
use crate::edit::{self, RunSet};
use crate::json::{quote, Json};
use crate::model::{u16len, Block, Inline, Para, Snap, Atom, AtomKind};
use crate::ops::{ppr_xml, rpr_xml, Op, Place, Step};
use crate::props::{q, Props, PPR_ORDER, SECT_ORDER};

#[derive(Debug, Clone, PartialEq)]
pub struct Pos {
    pub p: String,
    pub o: usize,
}

impl Pos {
    fn of(j: &Json, key: &str) -> Result<Pos, String> {
        let v = j.get(key).ok_or_else(|| format!("expected \"{key}\""))?;
        Ok(Pos { p: v.s("p")?.to_string(), o: v.u("o")? as usize })
    }

    pub fn json(&self) -> String {
        format!("{{\"p\":{},\"o\":{}}}", quote(&self.p), self.o)
    }
}

/// What a command did.
pub struct Done {
    pub ops: Vec<Op>,
    pub undo: Vec<Op>,
    pub caret: Option<Pos>,
}

impl Done {
    pub fn json(&self) -> String {
        format!(
            "{{\"ops\":{},\"undo\":{},\"caret\":{}}}",
            crate::ops::list_to_json(&self.ops),
            crate::ops::list_to_json(&self.undo),
            self.caret.as_ref().map_or("null".into(), Pos::json)
        )
    }
}

struct Run<'a> {
    doc: &'a mut Doc,
    ops: Vec<Op>,
    undo: Vec<Vec<Op>>,
}

impl Run<'_> {
    fn op(&mut self, op: Op) -> Result<(), String> {
        let u = self.doc.apply(&op)?;
        self.ops.push(op);
        self.undo.push(u);
        Ok(())
    }

    /// Replace a block with an edited copy of itself.
    fn put(&mut self, id: &str, f: impl FnOnce(&mut Block, &mut Doc) -> Result<(), String>) -> Result<(), String> {
        let mut b = self.doc.block(id).ok_or_else(|| format!("no block {id}"))?.clone();
        f(&mut b, self.doc)?;
        b.touch();
        let snap = Snap::of(&b, &self.doc.w);
        self.op(Op::Put { id: id.to_string(), snap })
    }

    /// Change a paragraph's properties (`w:pPr`) with an edited copy.
    fn ppr(&mut self, id: &str, f: impl FnOnce(&mut Para) -> Result<(), String>) -> Result<(), String> {
        let mut p = self.doc.para(id).ok_or_else(|| format!("no paragraph {id}"))?.clone();
        let before = ppr_xml(p.ppr.as_ref());
        f(&mut p)?;
        let after = ppr_xml(p.ppr.as_ref());
        if after != before {
            self.op(Op::Ppr { p: id.to_string(), ppr: after })?;
        }
        Ok(())
    }

    fn finish(self, caret: Option<Pos>) -> Done {
        Done { ops: self.ops, undo: self.undo.into_iter().rev().flatten().collect(), caret }
    }

    fn fail(self, e: String) -> String {
        for u in self.undo.iter().rev() {
            let _ = self.doc.apply_all(u);
        }
        e
    }
}

impl Doc {
    /// Run a command from JSON (`{"cmd":"insert",…}`).
    pub fn command(&mut self, j: &Json) -> Result<Done, String> {
        let mut run = Run { doc: self, ops: Vec::new(), undo: Vec::new() };
        match run_command(&mut run, j) {
            Ok(caret) => Ok(run.finish(caret)),
            Err(e) => Err(run.fail(e)),
        }
    }

    /// Paragraph ids of a story in document order.
    pub fn para_order(&self, story: usize) -> Vec<String> {
        let mut out = Vec::new();
        Doc::paras(&self.stories[story].blocks, &mut out);
        out.into_iter().map(|p| p.id.clone()).collect()
    }

    /// The containers from the story down to a block: (container id, index).
    pub fn ancestry(&self, id: &str) -> Option<(usize, Vec<(String, usize)>)> {
        let (place, i) = self.locate(id)?;
        let mut out = Vec::new();
        for depth in 0..=place.steps.len() {
            let p = Place { story: place.story, steps: place.steps[..depth].to_vec() };
            let cont = self.place_id(&p)?;
            let index = match place.steps.get(depth) {
                Some(Step::Box(i)) | Some(Step::Cell(i, _, _)) => *i,
                None => i,
            };
            out.push((cont, index));
        }
        Some((place.story, out))
    }
}

fn run_command(r: &mut Run, j: &Json) -> Result<Option<Pos>, String> {
    match j.s("cmd")? {
        "insert" => {
            let from = Pos::of(j, "from")?;
            let to = Pos::of(j, "to")?;
            let set = match j.get("set") {
                None | Some(Json::Null) => None,
                Some(s) => Some(RunSet::from_json(s)?),
            };
            let at = delete_range(r, &from, &to)?;
            insert(r, at, j.s("text")?, set.as_ref()).map(Some)
        }
        "delete" => {
            let at = delete_range(r, &Pos::of(j, "from")?, &Pos::of(j, "to")?)?;
            Ok(Some(at))
        }
        "format" => {
            let set = RunSet::from_json(j.get("set").ok_or("expected \"set\"")?)?;
            let (from, to) = (Pos::of(j, "from")?, Pos::of(j, "to")?);
            for (id, a, b, whole) in range_paras(r.doc, &from, &to)? {
                let w = r.doc.w.clone();
                if b > a {
                    r.op(Op::Fmt { p: id.clone(), at: a, n: b - a, set: set.clone() })?;
                }
                if whole {
                    r.ppr(&id, |p| {
                        edit::format_mark(&w, p, &set);
                        Ok(())
                    })?;
                }
            }
            Ok(Some(to))
        }
        "para" => para_command(r, j),
        "table" => insert_table(r, &Pos::of(j, "at")?, j.u("rows")?.clamp(1, 63) as usize, j.u("cols")?.clamp(1, 63) as usize),
        "table_edit" => table_edit(r, &Pos::of(j, "at")?, j.s("act")?),
        "image" => insert_image(r, &Pos::of(j, "at")?, j.s("media")?, j.u("cx")? as f64, j.u("cy")? as f64, j.get("alt").and_then(Json::str).unwrap_or("")),
        "page" => page_setup(r, j.get("set").ok_or("expected \"set\"")?),
        other => Err(format!("unknown command \"{other}\"")),
    }
}

/// The paragraphs a range touches, in order, with the part of each it
/// covers, and whether it covers the paragraph's end.
fn range_paras(doc: &Doc, from: &Pos, to: &Pos) -> Result<Vec<(String, usize, usize, bool)>, String> {
    let (story, _) = doc.ancestry(&from.p).ok_or("no such paragraph")?;
    let order = doc.para_order(story);
    let i = order.iter().position(|p| *p == from.p).ok_or("no such paragraph")?;
    let k = order.iter().position(|p| *p == to.p).ok_or("the range spans stories")?;
    let (i, k, from, to) = if (i, from.o) <= (k, to.o) { (i, k, from, to) } else { (k, i, to, from) };
    let mut out = Vec::new();
    for (n, id) in order[i..=k].iter().enumerate() {
        let len = doc.para(id).map_or(0, Para::len);
        let a = if n == 0 { from.o.min(len) } else { 0 };
        let b = if i + n == k { to.o.min(len) } else { len };
        out.push((id.clone(), a, b, b == len && (a == 0 || i + n != k || n > 0)));
    }
    Ok(out)
}

/// Delete between two positions; returns where the caret goes.
fn delete_range(r: &mut Run, from: &Pos, to: &Pos) -> Result<Pos, String> {
    let (story_a, chain_a) = r.doc.ancestry(&from.p).ok_or_else(|| format!("no paragraph {}", from.p))?;
    let (story_b, chain_b) = r.doc.ancestry(&to.p).ok_or_else(|| format!("no paragraph {}", to.p))?;
    if story_a != story_b {
        return Err("a range can't span a header and the body".into());
    }
    let order = r.doc.para_order(story_a);
    let ia = order.iter().position(|p| *p == from.p).unwrap_or(0);
    let ib = order.iter().position(|p| *p == to.p).unwrap_or(0);
    let (from, to, chain_a, chain_b) = if (ia, from.o) <= (ib, to.o) { (from, to, chain_a, chain_b) } else { (to, from, chain_b, chain_a) };
    if from == to {
        return Ok(from.clone());
    }
    if from.p == to.p {
        let len = r.doc.para(&from.p).map_or(0, Para::len);
        let (a, b) = (from.o.min(len), to.o.min(len));
        if b > a {
            r.op(Op::Del { p: from.p.clone(), at: a, n: b - a })?;
        }
        return Ok(Pos { p: from.p.clone(), o: a });
    }
    // Both directly in the same container: merge them, removing what's between.
    let (ca, xa) = chain_a.last().cloned().expect("a chain has a container");
    let (cb, xb) = chain_b.last().cloned().expect("a chain has a container");
    if ca == cb {
        let first = r.doc.para(&from.p).cloned().ok_or("no paragraph")?;
        let last = r.doc.para(&to.p).cloned().ok_or("no paragraph")?;
        let (flen, llen) = (first.len(), last.len());
        let fo = from.o.min(flen);
        let lo = to.o.min(llen);
        let place = r.doc.place_of(&ca).ok_or("bad place")?;
        let middle: Vec<String> = r.doc.blocks(&place).ok_or("bad place")?[xa + 1..xb].iter().map(|b| b.id().to_string()).collect();
        if flen > fo {
            r.op(Op::Del { p: from.p.clone(), at: fo, n: flen - fo })?;
        }
        if lo > 0 {
            r.op(Op::Del { p: to.p.clone(), at: 0, n: lo })?;
        }
        if !middle.is_empty() {
            r.op(Op::Blocks { cont: ca.clone(), after: Some(from.p.clone()), del: middle, ins: Vec::new() })?;
        }
        if first.is_empty() && from.o == 0 {
            // Joining onto an empty paragraph keeps the second one's formatting, as Word does.
            r.op(Op::Ppr { p: from.p.clone(), ppr: ppr_xml(last.ppr.as_ref()) })?;
        }
        let sect = last.ppr.as_ref().and_then(|pp| pp.get("sectPr")).map(|i| i.xml.clone());
        r.op(Op::Join { p: from.p.clone(), at: fo, next: to.p.clone(), n: llen - lo, sect })?;
        return Ok(Pos { p: from.p.clone(), o: fo });
    }
    // Across cells or containers: clear the text, keep the structure.
    for (id, a, b, _) in range_paras(r.doc, from, to)? {
        if b > a {
            r.op(Op::Del { p: id, at: a, n: b - a })?;
        }
    }
    Ok(from.clone())
}

/// Insert text at a position; `\u{2029}` starts a new paragraph.
fn insert(r: &mut Run, at: Pos, text: &str, set: Option<&RunSet>) -> Result<Pos, String> {
    let mut caret = at;
    for (n, piece) in text.split('\u{2029}').enumerate() {
        if n > 0 {
            caret = split_at(r, &caret)?;
        }
        if !piece.is_empty() {
            let len = u16len(&crate::model::clean_text(piece));
            let para = r.doc.para(&caret.p).ok_or("no paragraph")?;
            let rpr = rpr_xml(edit::typed_rpr(&r.doc.w, para, caret.o, set).as_ref());
            let link = edit::rpr_at(para, caret.o.min(para.len())).1.is_some();
            r.op(Op::Text { p: caret.p.clone(), at: caret.o, ins: piece.to_string(), rpr, link })?;
            caret.o += len;
        }
    }
    Ok(caret)
}

/// Split a paragraph (Enter). Returns the start of the new paragraph.
fn split_at(r: &mut Run, at: &Pos) -> Result<Pos, String> {
    let mut left = r.doc.para(&at.p).cloned().ok_or("no paragraph")?;
    let at_end = at.o >= left.len();
    let next_style = if at_end {
        let style = left.style().map(str::to_string).or_else(|| r.doc.styles.default_para.clone());
        style.and_then(|s| r.doc.styles.get(&s).and_then(|st| st.next.clone()).filter(|n| *n != s).map(|n| if Some(&n) == r.doc.styles.default_para.as_ref() { String::new() } else { n }))
    } else {
        None
    };
    let id = r.doc.fresh('p');
    let w = r.doc.w.clone();
    let mut right = edit::split(&w, &mut left, at.o, id.clone(), next_style.as_deref());
    if at_end && next_style.is_some() {
        // A heading's next paragraph doesn't continue the heading's list.
        let differs = left.style() != right.style();
        if let Some(pp) = &mut right.ppr {
            if differs {
                pp.set("numPr", None, PPR_ORDER);
            }
        }
    }
    r.op(Op::Split { p: at.p.clone(), at: at.o.min(left.len() + right.len()), new: id.clone(), ppr: ppr_xml(right.ppr.as_ref()) })?;
    Ok(Pos { p: id, o: 0 })
}

fn para_command(r: &mut Run, j: &Json) -> Result<Option<Pos>, String> {
    let (from, to) = (Pos::of(j, "from")?, Pos::of(j, "to")?);
    let set = j.get("set").ok_or("expected \"set\"")?;
    let paras: Vec<String> = range_paras(r.doc, &from, &to)?.into_iter().map(|(id, ..)| id).collect();
    let w = r.doc.w.clone();
    if let Some(list) = set.get("list") {
        let kind = list.str();
        let looks: Vec<Option<(String, u32)>> = paras.iter().map(|id| r.doc.para(id).and_then(|p| list_of(r.doc, p))).collect();
        let kind_of = |l: &Option<(String, u32)>| l.as_ref().and_then(|(n, _)| r.doc.numbering.kind(n)).map(|k| if k == "bullet" { "bullet" } else { "number" });
        let all_same = kind.is_some() && looks.iter().all(|l| kind_of(l) == kind);
        let num = match kind {
            None => None,
            Some(_) if all_same => None,
            Some(k) => {
                // Continue the list just before, if it's the same kind.
                let order = r.doc.para_order(r.doc.ancestry(&paras[0]).ok_or("no paragraph")?.0);
                let i = order.iter().position(|p| *p == paras[0]).unwrap_or(0);
                let prev = i.checked_sub(1).and_then(|i| r.doc.para(&order[i])).and_then(|p| list_of(r.doc, p));
                match prev.filter(|l| kind_of(&Some(l.clone())) == Some(k)) {
                    Some((n, _)) => Some(n),
                    None => {
                        let n = free_num(r.doc);
                        r.op(Op::List { num: n.clone(), kind: if k == "bullet" { "bullet".into() } else { "decimal".into() } })?;
                        Some(n)
                    }
                }
            }
        };
        for (id, look) in paras.iter().zip(&looks) {
            let num = num.clone();
            let lvl = look.as_ref().map_or(0, |l| l.1);
            let list_style = r.doc.styles.get("ListParagraph").map(|s| s.id.clone());
            r.ppr(id, |p| {
                match &num {
                    Some(n) => {
                        edit::para_set(&w, p, &Json::Obj(vec![("num".into(), Json::Arr(vec![Json::Str(n.clone()), Json::Num(lvl as f64)]))]))?;
                        if p.style().is_none() {
                            if let Some(s) = &list_style {
                                edit::para_set(&w, p, &Json::Obj(vec![("style".into(), Json::Str(s.clone()))]))?;
                            }
                        }
                    }
                    None => {
                        // Off: numId 0 overrides a list that comes from the style.
                        let from_style = p.ppr.as_ref().and_then(|pp| pp.get("numPr")).is_none();
                        if from_style {
                            edit::para_set(&w, p, &Json::Obj(vec![("num".into(), Json::Arr(vec![Json::Str("0".into()), Json::Num(0.0)]))]))?;
                        } else {
                            edit::para_set(&w, p, &Json::Obj(vec![("num".into(), Json::Null)]))?;
                        }
                        if p.style() == Some("ListParagraph") {
                            edit::para_set(&w, p, &Json::Obj(vec![("style".into(), Json::Null)]))?;
                        }
                    }
                }
                Ok(())
            })?;
        }
    }
    if let Some(step) = set.get("indent").and_then(Json::num) {
        for id in &paras {
            let list = r.doc.para(id).and_then(|p| list_of(r.doc, p));
            let left = r.doc.para(id).map(|p| crate::view::para_look(r.doc, p, None).left).unwrap_or(0.0);
            r.ppr(id, |p| {
                match &list {
                    Some((n, l)) => {
                        let lvl = (*l as f64 + step).clamp(0.0, 8.0);
                        edit::para_set(&w, p, &Json::Obj(vec![("num".into(), Json::Arr(vec![Json::Str(n.clone()), Json::Num(lvl)]))]))
                    }
                    None => edit::para_set(&w, p, &Json::Obj(vec![("ind".into(), Json::Num((left + step * 720.0).clamp(0.0, 31680.0)))])),
                }
            })?;
        }
    }
    // Everything else in `set` (alignment, style, spacing…) applies as well.
    let rest = match set {
        Json::Obj(kv) => Json::Obj(kv.iter().filter(|(k, _)| k != "list" && k != "indent").cloned().collect()),
        other => other.clone(),
    };
    if !matches!(&rest, Json::Obj(kv) if kv.is_empty()) {
        for id in &paras {
            r.ppr(id, |p| edit::para_set(&w, p, &rest))?;
        }
    }
    Ok(Some(to))
}

/// The list a paragraph is in (numId, level), counting its style's.
pub fn list_of(doc: &Doc, p: &Para) -> Option<(String, u32)> {
    crate::view::para_look(doc, p, None).num.filter(|(n, _)| doc.numbering.nums.contains_key(n))
}

/// The section properties for the section a paragraph is in: the first
/// section break at or after its top-level block, else the body's last.
fn section_of(doc: &Doc, para: &str) -> Option<Props> {
    let (place, i) = doc.locate(para)?;
    let top = match place.steps.first() {
        Some(Step::Box(t)) | Some(Step::Cell(t, _, _)) => *t,
        None => i,
    };
    if place.story != 0 {
        return doc.stories[0].sect.clone();
    }
    for b in &doc.stories[0].blocks[top..] {
        if let Block::P(p) = b {
            if let Some(it) = p.ppr.as_ref().and_then(|pp| pp.get("sectPr")) {
                return Props::from_xml(&it.xml).ok();
            }
        }
    }
    doc.stories[0].sect.clone()
}

/// The text width of the section a paragraph is in, in twips.
fn content_width(doc: &Doc, para: &str) -> f64 {
    let s = section_of(doc, para);
    let get = |el: &str, a: &str, d: f64| s.as_ref().and_then(|p| p.attr(el, a)).and_then(crate::xml::measure).unwrap_or(d);
    (get("pgSz", "w", 12240.0) - get("pgMar", "left", 1440.0) - get("pgMar", "right", 1440.0)).max(1440.0)
}

fn insert_table(r: &mut Run, at: &Pos, rows: usize, cols: usize) -> Result<Option<Pos>, String> {
    let w = r.doc.w.clone();
    let mut width = content_width(r.doc, &at.p);
    let (_, chain) = r.doc.ancestry(&at.p).ok_or("no paragraph")?;
    if chain.len() > 1 {
        width /= 2.0;
    }
    let col = (width / cols as f64).floor();
    let style = if r.doc.styles.get("TableGrid").is_some() {
        format!(r#"<{}{}/>"#, q(&w, "tblStyle"), format_args!(" {}=\"TableGrid\"", q(&w, "val")))
    } else {
        let side = |s: &str| format!(r#"<{} {v}="single" {sz}="4" {sp}="0" {c}="auto"/>"#, q(&w, s), v = q(&w, "val"), sz = q(&w, "sz"), sp = q(&w, "space"), c = q(&w, "color"));
        format!("<{b}>{}{}{}{}{}{}</{b}>", side("top"), side("left"), side("bottom"), side("right"), side("insideH"), side("insideV"), b = q(&w, "tblBorders"))
    };
    let (ww, ty) = (q(&w, "w"), q(&w, "type"));
    let mut xml = format!(r#"<{tbl}><{pr}>{style}<{tw} {ww}="0" {ty}="auto"/><{look} {v}="04A0"/></{pr}><{grid}>"#, tbl = q(&w, "tbl"), pr = q(&w, "tblPr"), tw = q(&w, "tblW"), look = q(&w, "tblLook"), v = q(&w, "val"), grid = q(&w, "tblGrid"));
    for _ in 0..cols {
        xml.push_str(&format!(r#"<{} {ww}="{col}"/>"#, q(&w, "gridCol")));
    }
    xml.push_str(&format!("</{}>", q(&w, "tblGrid")));
    for _ in 0..rows {
        xml.push_str(&format!("<{}>", q(&w, "tr")));
        for _ in 0..cols {
            xml.push_str(&format!(r#"<{tc}><{tcpr}><{tcw} {ww}="{col}" {ty}="dxa"/></{tcpr}><{p}/></{tc}>"#, tc = q(&w, "tc"), tcpr = q(&w, "tcPr"), tcw = q(&w, "tcW"), p = q(&w, "p")));
        }
        xml.push_str(&format!("</{}>", q(&w, "tr")));
    }
    xml.push_str(&format!("</{}>", q(&w, "tbl")));
    let mut next = r.doc.next;
    let table = Snap { xml, ids: Vec::new() }.restore(&mut next)?;
    r.doc.next = next;
    let first_cell_para = match &table {
        Block::T(t) => t.rows[0].cells[0].blocks[0].id().to_string(),
        _ => unreachable!("we built a table"),
    };
    let snap = Snap::of(&table, &w);
    // The table goes before the caret's paragraph, splitting it first if the
    // caret is inside text, so a paragraph always follows the table.
    let target = if at.o > 0 { split_at(r, at)? } else { at.clone() };
    let (_, chain) = r.doc.ancestry(&target.p).ok_or("no paragraph")?;
    let (cont, index) = chain.last().cloned().expect("a chain has a container");
    let after = block_before(r.doc, &cont, index);
    r.op(Op::Blocks { cont, after, del: Vec::new(), ins: vec![snap] })?;
    Ok(Some(Pos { p: first_cell_para, o: 0 }))
}

fn table_edit(r: &mut Run, at: &Pos, act: &str) -> Result<Option<Pos>, String> {
    let (_, chain) = r.doc.ancestry(&at.p).ok_or("no paragraph")?;
    // The innermost table around the caret: the step before the last cell container.
    let (place, _) = r.doc.locate(&at.p).ok_or("no paragraph")?;
    let k = place.steps.iter().rposition(|s| matches!(s, Step::Cell(..))).ok_or("the caret isn't in a table")?;
    let Step::Cell(ti, row, col) = place.steps[k] else { unreachable!() };
    let parent = Place { story: place.story, steps: place.steps[..k].to_vec() };
    let table_id = r.doc.blocks(&parent).and_then(|b| b.get(ti)).map(|b| b.id().to_string()).ok_or("no table")?;
    let cont = chain[k].0.clone();
    let w = r.doc.w.clone();
    let Some(Block::T(t)) = r.doc.block(&table_id).cloned() else { return Err("no table".into()) };
    let remove_table = |r: &mut Run| -> Result<Option<Pos>, String> {
        let blocks = r.doc.blocks(&parent).ok_or("bad place")?;
        let after = blocks.get(ti + 1).and_then(|b| if let Block::P(p) = b { Some(p.id.clone()) } else { None });
        let mut ins = Vec::new();
        let caret = match after {
            Some(p) => p,
            None => {
                let id = r.doc.fresh('p');
                ins.push(Snap::of(&Block::P(edit::empty_para(&w, id.clone())), &w));
                id
            }
        };
        let after = block_before(r.doc, &cont, ti);
        r.op(Op::Blocks { cont: cont.clone(), after, del: vec![table_id.clone()], ins })?;
        Ok(Some(Pos { p: caret, o: 0 }))
    };
    match act {
        "del_table" => remove_table(r),
        "del_row" if t.rows.len() <= 1 => remove_table(r),
        "del_col" if t.rows.iter().all(|x| x.cells.len() <= 1) => remove_table(r),
        _ => {
            let mut caret = at.clone();
            let fresh = |r: &mut Run, c: char| r.doc.fresh(c);
            let mut t = t;
            match act {
                "row_above" | "row_below" => {
                    let src = &t.rows[row];
                    let mut new_row = src.clone();
                    new_row.pre = String::new();
                    new_row.open = edit::fresh_open(&src.open);
                    for cell in &mut new_row.cells {
                        cell.id = fresh(r, 'c');
                        let like = cell.blocks.iter().find_map(|b| if let Block::P(p) = b { Some(p.clone()) } else { None });
                        let pid = fresh(r, 'p');
                        let p = match like {
                            Some(l) => edit::empty_like(&l, pid),
                            None => edit::empty_para(&w, pid),
                        };
                        cell.blocks = vec![Block::P(p)];
                        cell.pre = String::new();
                        if let Some(tc) = &mut cell.tcpr {
                            tc.set("vMerge", None, &[]);
                        }
                    }
                    let to = if act == "row_above" { row } else { row + 1 };
                    caret = Pos { p: new_row.cells.get(col.min(new_row.cells.len().saturating_sub(1))).map(|c| c.blocks[0].id().to_string()).unwrap_or(caret.p), o: 0 };
                    t.rows.insert(to, new_row);
                }
                "del_row" => {
                    t.rows.remove(row);
                    let r2 = row.min(t.rows.len() - 1);
                    if let Some(c) = t.rows[r2].cells.get(col.min(t.rows[r2].cells.len().saturating_sub(1))) {
                        caret = Pos { p: first_para(&c.blocks).unwrap_or(caret.p), o: 0 };
                    }
                }
                "col_left" | "col_right" => {
                    let gi = grid_index(&t.rows[row].cells, col);
                    let to_grid = if act == "col_left" { gi } else { gi + span(&t.rows[row].cells[col]) };
                    let mut grid = t.grid.clone();
                    let base = grid.get(gi).copied().unwrap_or(1440.0);
                    let half = (base / 2.0).floor().max(200.0);
                    if let Some(g) = grid.get_mut(gi) {
                        *g = half;
                    }
                    grid.insert(to_grid.min(grid.len()), half);
                    for (ri, rw) in t.rows.iter_mut().enumerate() {
                        // The cell in each row that covers grid column `gi`.
                        let mut acc = 0;
                        let mut ci = rw.cells.len();
                        for (n, c) in rw.cells.iter().enumerate() {
                            if gi < acc + span(c) {
                                ci = n;
                                break;
                            }
                            acc += span(c);
                        }
                        if ci >= rw.cells.len() {
                            continue;
                        }
                        let mut cell = rw.cells[ci].clone();
                        cell.id = fresh(r, 'c');
                        cell.pre = String::new();
                        let like = cell.blocks.iter().find_map(|b| if let Block::P(p) = b { Some(p.clone()) } else { None });
                        let pid = fresh(r, 'p');
                        cell.blocks = vec![Block::P(match like {
                            Some(l) => edit::empty_like(&l, pid.clone()),
                            None => edit::empty_para(&w, pid.clone()),
                        })];
                        let tcpr = cell.tcpr.get_or_insert_with(|| Props::new(&q(&w, "tcPr")));
                        tcpr.set("gridSpan", None, &[]);
                        tcpr.merge_attrs(&w, "tcW", &[("w", Some(half.to_string())), ("type", Some("dxa".into()))], &["cnfStyle", "tcW"]);
                        if let Some(tc) = &mut rw.cells[ci].tcpr {
                            if tc.get("gridSpan").is_none() {
                                tc.merge_attrs(&w, "tcW", &[("w", Some(half.to_string())), ("type", Some("dxa".into()))], &["cnfStyle", "tcW"]);
                            }
                        }
                        let at_i = if act == "col_left" { ci } else { ci + 1 };
                        if ri == row {
                            caret = Pos { p: pid.clone(), o: 0 };
                        }
                        rw.cells.insert(at_i, cell);
                    }
                    t.set_grid(&w, grid);
                }
                "del_col" => {
                    let gi = grid_index(&t.rows[row].cells, col);
                    for rw in &mut t.rows {
                        let mut acc = 0;
                        for n in 0..rw.cells.len() {
                            let s = span(&rw.cells[n]);
                            if gi < acc + s {
                                if s > 1 {
                                    let tc = rw.cells[n].tcpr.as_mut().expect("a span lives in tcPr");
                                    tc.merge_attrs(&w, "gridSpan", &[("val", Some((s - 1).to_string()))], &["cnfStyle", "tcW", "gridSpan"]);
                                } else {
                                    rw.cells.remove(n);
                                }
                                break;
                            }
                            acc += s;
                        }
                    }
                    t.rows.retain(|rw| !rw.cells.is_empty());
                    let mut grid = t.grid.clone();
                    if gi < grid.len() {
                        grid.remove(gi);
                    }
                    t.set_grid(&w, grid);
                    if t.rows.is_empty() {
                        return remove_table(r);
                    }
                    let r2 = row.min(t.rows.len() - 1);
                    let c2 = col.min(t.rows[r2].cells.len() - 1);
                    caret = Pos { p: first_para(&t.rows[r2].cells[c2].blocks).unwrap_or(caret.p), o: 0 };
                }
                other => return Err(format!("unknown table edit \"{other}\"")),
            }
            let mut b = Block::T(t);
            b.touch();
            let snap = Snap::of(&b, &w);
            r.op(Op::Put { id: table_id, snap })?;
            Ok(Some(caret))
        }
    }
}

fn first_para(blocks: &[Block]) -> Option<String> {
    let mut out = Vec::new();
    Doc::paras(blocks, &mut out);
    out.first().map(|p| p.id.clone())
}

fn span(c: &crate::model::Cell) -> usize {
    c.tcpr.as_ref().and_then(|p| p.val("gridSpan")).and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).clamp(1, 63)
}

fn grid_index(cells: &[crate::model::Cell], col: usize) -> usize {
    cells[..col.min(cells.len())].iter().map(span).sum()
}

const WP: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const PIC: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn insert_image(r: &mut Run, at: &Pos, media: &str, cx: f64, cy: f64, alt: &str) -> Result<Option<Pos>, String> {
    let (story, _) = r.doc.ancestry(&at.p).ok_or("no paragraph")?;
    let story_id = r.doc.stories[story].id.clone();
    if !r.doc.media.iter().any(|m| m.rid == media && m.story == story_id) {
        return Err("add the image's bytes first".into());
    }
    let (cx, cy) = (cx.clamp(1.0, 2.0e7).round(), cy.clamp(1.0, 2.0e7).round());
    // docPr ids are 32-bit; a co-editing site's counter is far larger.
    let id = 10_000 + r.doc.next % 1_000_000_000;
    r.doc.next += 1;
    let alt = crate::xml::esc_attr(alt);
    let w = r.doc.w.clone();
    let xml = format!(
        r#"<{r}><{drawing}><wp:inline xmlns:wp="{WP}" distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{cx}" cy="{cy}"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:docPr id="{id}" name="Picture {id}" descr="{alt}"/><wp:cNvGraphicFramePr><a:graphicFrameLocks xmlns:a="{A}" noChangeAspect="1"/></wp:cNvGraphicFramePr><a:graphic xmlns:a="{A}"><a:graphicData uri="{PIC}"><pic:pic xmlns:pic="{PIC}"><pic:nvPicPr><pic:cNvPr id="0" name="Picture {id}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip xmlns:r="{REL}" r:embed="{media}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></{drawing}></{r}>"#,
        r = q(&w, "r"),
        drawing = q(&w, "drawing"),
    );
    let o = at.o;
    let link = None;
    r.put(&at.p, |b, _| {
        let Block::P(p) = b else { return Err("not a paragraph".into()) };
        let o = o.min(p.len());
        // Insert as an atom by cutting at the position with an empty insert.
        edit::insert_text(&w, p, o, "\u{fffc}", None);
        let mut pos = 0;
        for i in 0..p.inl.len() {
            let len = p.inl[i].len();
            if let Inline::Run(run) = &mut p.inl[i] {
                if o >= pos && o < pos + len {
                    let b0 = crate::model::byte_at(&run.text, o - pos);
                    let b1 = crate::model::byte_at(&run.text, o - pos + 1);
                    let tail = run.text.split_off(b1);
                    run.text.truncate(b0);
                    let mut right = run.clone();
                    right.text = tail;
                    let atom = Inline::Atom(Atom { xml: xml.clone(), link, rpr: None, kind: AtomKind::Image { rid: media.to_string(), cx, cy, alt: String::new(), floating: false } });
                    p.inl.insert(i + 1, atom);
                    p.inl.insert(i + 2, Inline::Run(right));
                    p.inl.retain(|x| !matches!(x, Inline::Run(r) if r.text.is_empty()));
                    return Ok(());
                }
            }
            pos += len;
        }
        Err("couldn't place the image".into())
    })?;
    Ok(Some(Pos { p: at.p.clone(), o: at.o + 1 }))
}

/// Page size, orientation and margins, for every section.
fn page_setup(r: &mut Run, set: &Json) -> Result<Option<Pos>, String> {
    let w = r.doc.w.clone();
    let num = |k: &str| -> Result<Option<f64>, String> {
        match set.get(k) {
            None | Some(Json::Null) => Ok(None),
            Some(Json::Num(n)) if n.is_finite() && (0.0..=31680.0).contains(n) => Ok(Some(n.round())),
            _ => Err(format!("bad page setting \"{k}\"")),
        }
    };
    let (pw, ph) = (num("w")?, num("h")?);
    let margins: Vec<(&str, Option<f64>)> = ["top", "right", "bottom", "left"].iter().map(|k| num(k).map(|v| (*k, v))).collect::<Result<_, _>>()?;
    let apply = |sp: &mut Props| {
        let mut size: Vec<(&str, Option<String>)> = Vec::new();
        if let Some(v) = pw {
            size.push(("w", Some(v.to_string())));
        }
        if let Some(v) = ph {
            size.push(("h", Some(v.to_string())));
        }
        if let (Some(a), Some(b)) = (pw, ph) {
            size.push(("orient", if a > b { Some("landscape".into()) } else { None }));
        }
        if !size.is_empty() {
            sp.merge_attrs(&w, "pgSz", &size, SECT_ORDER);
        }
        let m: Vec<(&str, Option<String>)> = margins.iter().filter_map(|(k, v)| v.map(|v| (*k, Some(v.to_string())))).collect();
        if !m.is_empty() {
            let mut m = m;
            if sp.get("pgMar").is_none() {
                for k in ["header", "footer", "gutter"] {
                    m.push((k, Some(if k == "gutter" { "0" } else { "720" }.into())));
                }
            }
            sp.merge_attrs(&w, "pgMar", &m, SECT_ORDER);
        }
    };
    let ids: Vec<String> = {
        let mut out = Vec::new();
        for b in &r.doc.stories[0].blocks {
            if let Block::P(p) = b {
                if p.ppr.as_ref().is_some_and(|pp| pp.get("sectPr").is_some()) {
                    out.push(p.id.clone());
                }
            }
        }
        out
    };
    for id in ids {
        r.ppr(&id, |p| {
            let pp = p.ppr.as_mut().expect("checked");
            let mut sp = Props::from_xml(&pp.get("sectPr").expect("checked").xml)?;
            apply(&mut sp);
            sp.raw = None;
            pp.set("sectPr", Some(sp.xml()), PPR_ORDER);
            Ok(())
        })?;
    }
    let mut sp = r.doc.stories[0].sect.clone().unwrap_or_else(|| Props::new(&q(&w, "sectPr")));
    apply(&mut sp);
    let xml = if sp.raw.is_some() { sp.xml() } else { sp.raw = None; sp.xml() };
    r.op(Op::Sect { xml })?;
    Ok(None)
}

/// The id of the block before index `i` of a container, if any.
fn block_before(doc: &Doc, cont: &str, i: usize) -> Option<String> {
    let place = doc.place_of(cont)?;
    i.checked_sub(1).and_then(|k| doc.blocks(&place)?.get(k)).map(|b| b.id().to_string())
}

/// A numId for a new list. Alone, the next free one; co-editing, one from
/// this site's own range, so two people starting lists at once don't clash.
fn free_num(doc: &Doc) -> String {
    let taken = |n: u64| doc.numbering.nums.contains_key(&n.to_string());
    let mut n = if doc.site == 0 {
        doc.numbering.nums.keys().filter_map(|k| k.parse::<u64>().ok()).max().unwrap_or(0) + 1
    } else {
        (doc.site as u64 % 90_000 + 10_000) * 10_000
    };
    while taken(n) {
        n += 1;
    }
    n.to_string()
}
