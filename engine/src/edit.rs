//! Edits inside paragraphs: inserting and deleting text, splitting and
//! joining, and character and paragraph formatting. Operations (`ops.rs`)
//! are built from these.

use crate::model::{byte_at, clean_text, Block, Inline, Para, Run};
use crate::props::{q, Props, PPR_ORDER, RPR_ORDER};
use crate::styles::HIGHLIGHTS;
use crate::json::Json;

/// Character formatting to set, from JSON: `{"b":true,"sz":28,"color":"FF0000","font":null…}`.
/// A key that's null removes that property; a key that's absent leaves it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RunSet {
    pub items: Vec<(&'static str, Option<String>)>,
}

impl RunSet {
    pub fn from_json(j: &Json) -> Result<RunSet, String> {
        let Json::Obj(kv) = j else { return Err("formatting must be an object".into()) };
        let mut items = Vec::new();
        for (k, v) in kv {
            let key: &'static str = match k.as_str() {
                "b" => "b",
                "i" => "i",
                "u" => "u",
                "s" => "strike",
                "color" => "color",
                "sz" => "sz",
                "font" => "rFonts",
                "hl" => "highlight",
                "va" => "vertAlign",
                "style" => "rStyle",
                _ => return Err(format!("unknown formatting \"{k}\"")),
            };
            let val = match v {
                Json::Null => None,
                Json::Bool(b) => Some(if *b { "1" } else { "0" }.to_string()),
                Json::Num(n) if key == "sz" && n.is_finite() && (2.0..=3276.0).contains(n) => Some((n.round() as i64).to_string()),
                Json::Str(s) => Some(match key {
                    "color" => crate::styles::hex(s).ok_or("colours are six hex digits")?,
                    "highlight" if HIGHLIGHTS.contains(&s.as_str()) => s.clone(),
                    "vertAlign" if s == "superscript" || s == "subscript" || s == "baseline" => s.clone(),
                    "rFonts" | "rStyle" if !s.is_empty() && s.len() <= 64 => s.clone(),
                    _ => return Err(format!("bad value for \"{k}\"")),
                }),
                _ => return Err(format!("bad value for \"{k}\"")),
            };
            items.push((key, val));
        }
        Ok(RunSet { items })
    }

    pub fn to_json(&self) -> String {
        let mut s = String::from("{");
        for (i, (k, v)) in self.items.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            let key = match *k {
                "strike" => "s",
                "rFonts" => "font",
                "highlight" => "hl",
                "vertAlign" => "va",
                "rStyle" => "style",
                k => k,
            };
            s.push_str(&crate::json::quote(key));
            s.push(':');
            match (k, v) {
                (_, None) => s.push_str("null"),
                (&("b" | "i" | "strike"), Some(v)) => s.push_str(if v == "1" { "true" } else { "false" }),
                (&"u", Some(v)) => s.push_str(if v == "1" { "true" } else { "false" }),
                (&"sz", Some(v)) => s.push_str(v),
                (_, Some(v)) => s.push_str(&crate::json::quote(v)),
            }
        }
        s.push('}');
        s
    }

    pub fn apply(&self, w: &str, rpr: &mut Props) {
        for (k, v) in &self.items {
            match (*k, v) {
                (k, None) => {
                    rpr.set(k, None, RPR_ORDER);
                    if k == "sz" {
                        rpr.set("szCs", None, RPR_ORDER);
                    }
                }
                ("b" | "i" | "strike", Some(v)) => {
                    if v == "1" {
                        rpr.set_attrs(w, k, Some(&[]), RPR_ORDER);
                    } else {
                        rpr.set_attrs(w, k, Some(&[("val", "0".into())]), RPR_ORDER);
                    }
                }
                ("u", Some(v)) => rpr.set_attrs(w, "u", Some(&[("val", if v == "1" { "single" } else { "none" }.into())]), RPR_ORDER),
                ("sz", Some(v)) => {
                    rpr.set_attrs(w, "sz", Some(&[("val", v.clone())]), RPR_ORDER);
                    rpr.set_attrs(w, "szCs", Some(&[("val", v.clone())]), RPR_ORDER);
                }
                ("rFonts", Some(v)) => rpr.set_attrs(w, "rFonts", Some(&[("ascii", v.clone()), ("hAnsi", v.clone()), ("cs", v.clone())]), RPR_ORDER),
                ("vertAlign", Some(v)) if v == "baseline" => rpr.set("vertAlign", None, RPR_ORDER),
                (k, Some(v)) => rpr.set_attrs(w, k, Some(&[("val", v.clone())]), RPR_ORDER),
            }
        }
    }
}

fn rpr_or_new(w: &str, r: &Option<Props>) -> Props {
    r.clone().unwrap_or_else(|| Props::new(&q(w, "rPr")))
}

/// The run properties new text at `at` takes: the character before it (as
/// Word does), else the one after, else the paragraph mark's.
pub fn rpr_at(p: &Para, at: usize) -> (Option<Props>, Option<usize>) {
    let mut pos = 0;
    let mut after = None;
    for i in &p.inl {
        let len = i.len();
        if let Inline::Run(r) = i {
            if at > pos && at <= pos + len {
                return (r.rpr.clone(), r.link);
            }
            if at == pos && after.is_none() && len > 0 {
                after = Some((r.rpr.clone(), r.link));
            }
        }
        pos += len;
    }
    if let Some(a) = after {
        return a;
    }
    let mark = p.ppr.as_ref().and_then(|pp| pp.get("rPr")).and_then(|i| Props::from_xml(&i.xml).ok());
    (mark.map(|mut m| {
        // The mark's own revision and paragraph-only children don't belong on text.
        m.set("ins", None, RPR_ORDER);
        m.set("del", None, RPR_ORDER);
        m.raw = None;
        m
    }), None)
}

/// Split the inline holding position `at` so that a boundary falls there;
/// returns the index of the first inline at or after `at`.
fn cut(p: &mut Para, at: usize) -> usize {
    let mut pos = 0;
    let mut idx = 0;
    while idx < p.inl.len() {
        let len = p.inl[idx].len();
        if pos == at && len > 0 {
            return idx;
        }
        if at > pos && at < pos + len {
            if let Inline::Run(r) = &mut p.inl[idx] {
                let b = byte_at(&r.text, at - pos);
                let tail = r.text.split_off(b);
                r.raw = None;
                let mut right = r.clone();
                right.text = tail;
                p.inl.insert(idx + 1, Inline::Run(right));
                return idx + 1;
            }
        }
        pos += len;
        idx += 1;
        if pos > at {
            return idx;
        }
    }
    // Past the end, after any trailing marks.
    p.inl.len()
}

/// The run properties text typed at `at` gets: its neighbour's (`rpr_at`),
/// changed by `set`. Operations carry the result, so the text looks the same
/// in every copy whatever its neighbours have become there.
pub fn typed_rpr(w: &str, p: &Para, at: usize, set: Option<&RunSet>) -> Option<Props> {
    let (base, _) = rpr_at(p, at.min(p.len()));
    match set {
        Some(s) if !s.items.is_empty() => {
            let mut r = rpr_or_new(w, &base);
            s.apply(w, &mut r);
            if r.is_empty() { None } else { Some(r) }
        }
        _ => base,
    }
}

/// Insert text at `at`. `set` formats it differently from its neighbours.
pub fn insert_text(w: &str, p: &mut Para, at: usize, text: &str, set: Option<&RunSet>) {
    let rpr = typed_rpr(w, p, at, set);
    let in_link = rpr_at(p, at.min(p.len())).1.is_some();
    insert_with(w, p, at, text, rpr, in_link);
}

/// The hyperlink of the character before `at`, else of the one after.
fn link_near(p: &Para, at: usize) -> Option<usize> {
    let mut pos = 0;
    let mut after = None;
    for i in &p.inl {
        let len = i.len();
        if len > 0 {
            if at > pos && at <= pos + len {
                if let Some(l) = i.link() {
                    return Some(l);
                }
            }
            if at == pos && after.is_none() {
                after = Some(i.link());
            }
        }
        pos += len;
    }
    after.flatten()
}

/// Insert text at `at` with exactly these run properties, inside the
/// hyperlink next to it if `in_link` (none, if there isn't one there).
pub fn insert_with(w: &str, p: &mut Para, at: usize, text: &str, rpr: Option<Props>, in_link: bool) {
    let text = clean_text(text);
    if text.is_empty() {
        return;
    }
    let at = at.min(p.len());
    let link = if in_link { link_near(p, at) } else { None };
    let rpr = rpr.filter(|r| !r.is_empty());
    p.raw = None;
    // Typing at the end of a run with the same formatting extends that run
    // (or, at a run's start with nothing before, that run).
    let same = |r: &Run| {
        let props = match (&r.rpr, &rpr) {
            (None, None) => true,
            (Some(a), Some(b)) => a.same(b),
            (Some(a), None) | (None, Some(a)) => a.is_empty(),
        };
        props && r.link == link
    };
    for pass in 0..2 {
        let mut pos = 0;
        for i in p.inl.iter_mut() {
            let len = i.len();
            if let Inline::Run(r) = i {
                let hit = if pass == 0 { at > pos && at <= pos + len } else { at == pos && len > 0 };
                if hit && same(r) {
                    let b = byte_at(&r.text, at - pos);
                    r.text.insert_str(b, &text);
                    r.raw = None;
                    tidy(p);
                    return;
                }
            }
            pos += len;
        }
    }
    let idx = cut(p, at);
    // Marks just before the position (a bookmark's start) stay before the text.
    let open = format!("<{}>", q(w, "r"));
    p.inl.insert(idx, Inline::Run(Run { raw: None, open, rpr, text, link }));
    tidy(p);
}

/// Join neighbouring runs that edits left with the same start tag,
/// properties and link. Runs still as the file had them are left alone, so
/// undo gives back the file's bytes.
pub fn tidy(p: &mut Para) {
    let mut out: Vec<Inline> = Vec::with_capacity(p.inl.len());
    for item in p.inl.drain(..) {
        if let (Some(Inline::Run(prev)), Inline::Run(r)) = (out.last_mut(), &item) {
            if prev.raw.is_none() && r.raw.is_none() && same_look(prev, r) && prev.open == r.open {
                prev.text.push_str(&r.text);
                continue;
            }
        }
        out.push(item);
    }
    p.inl = out;
}

fn same_look(a: &Run, b: &Run) -> bool {
    let props = match (&a.rpr, &b.rpr) {
        (None, None) => true,
        (Some(x), Some(y)) => x.same(y),
        (Some(x), None) | (None, Some(x)) => x.is_empty(),
    };
    props && a.link == b.link
}

/// The paragraph with every run of the same look merged, whatever its start
/// tag or source: what two copies are compared by. Edits reach the same text
/// and formatting by different routes (the order two people's edits land
/// in), and where runs split can differ while nothing visible does.
pub fn canonical(p: &Para) -> Para {
    let mut c = p.clone();
    c.raw = None;
    let mut out: Vec<Inline> = Vec::with_capacity(c.inl.len());
    for item in c.inl.drain(..) {
        let item = match item {
            Inline::Run(mut r) => {
                r.raw = None;
                r.open = String::from("<w:r>");
                if r.text.is_empty() {
                    continue;
                }
                Inline::Run(r)
            }
            other => other,
        };
        if let (Some(Inline::Run(prev)), Inline::Run(r)) = (out.last_mut(), &item) {
            if same_look(prev, r) {
                prev.text.push_str(&r.text);
                continue;
            }
        }
        out.push(item);
    }
    c.inl = out;
    c
}

/// The runs in `[from, to)`: where each starts, its length and its properties.
pub fn segments(p: &Para, from: usize, to: usize) -> Vec<(usize, usize, Option<Props>)> {
    let mut out = Vec::new();
    let mut pos = 0;
    for i in &p.inl {
        let len = i.len();
        if let Inline::Run(r) = i {
            let (a, b) = (pos.max(from), (pos + len).min(to));
            if a < b {
                out.push((a, b - a, r.rpr.clone()));
            }
        }
        pos += len;
    }
    out
}

/// The text of `[from, to)`: each run's piece, properties and whether it's
/// in a hyperlink. None if there's a picture or other item in it.
pub fn text_of(p: &Para, from: usize, to: usize) -> Option<Vec<(String, Option<Props>, bool)>> {
    let mut out = Vec::new();
    let mut pos = 0;
    for i in &p.inl {
        let len = i.len();
        let (a, b) = (pos.max(from), (pos + len).min(to));
        match i {
            Inline::Run(r) if a < b => {
                let s = byte_at(&r.text, a - pos);
                let e = byte_at(&r.text, b - pos);
                out.push((r.text[s..e].to_string(), r.rpr.clone(), r.link.is_some()));
            }
            Inline::Atom(_) if a < b => return None,
            _ => {}
        }
        pos += len;
    }
    Some(out)
}

/// Replace the run properties on `[from, to)`.
pub fn set_rpr(p: &mut Para, from: usize, to: usize, rpr: Option<&Props>) {
    if from >= to {
        return;
    }
    let a = cut(p, from);
    let b = cut(p, to);
    for i in &mut p.inl[a..b] {
        if let Inline::Run(r) = i {
            r.rpr = rpr.filter(|x| !x.is_empty()).cloned();
            r.raw = None;
        }
    }
    p.raw = None;
    tidy(p);
}

/// Delete `n` units from `at`. Marks in the range stay; atoms go.
pub fn delete(p: &mut Para, at: usize, n: usize) {
    if n == 0 {
        return;
    }
    let end = (at + n).min(p.len());
    let a = cut(p, at);
    let mut b = cut(p, end);
    // Marks right after the deleted text aren't in it.
    while b > a && p.inl[b - 1].is_empty() {
        b -= 1;
    }
    // Marks in the deleted text stay, except proofing marks and bookmarks
    // wholly inside it, which go with it as in a word processor. Otherwise
    // they'd all collapse to one point, and which side of a later split each
    // lands on would depend on the order two people's edits arrived in.
    let bookmark = |m: &crate::model::Mark| -> Option<(bool, String)> {
        let start = m.xml.contains("bookmarkStart");
        if !start && !m.xml.contains("bookmarkEnd") {
            return None;
        }
        let n = crate::xml::parse(&m.xml).ok()?;
        n.attrs.iter().find(|(k, _)| k.rsplit(':').next() == Some("id")).map(|(_, v)| (start, v.clone()))
    };
    let mut opened = Vec::new();
    let mut closed = Vec::new();
    for item in &p.inl[a..b] {
        if let Inline::Mark(m) = item {
            match bookmark(m) {
                Some((true, id)) => opened.push(id),
                Some((false, id)) => closed.push(id),
                None => {}
            }
        }
    }
    let mut kept = Vec::new();
    for (i, item) in p.inl.drain(..).enumerate() {
        if i >= a && i < b {
            let keep = match &item {
                Inline::Mark(m) if m.kind == crate::model::MarkKind::Other => {
                    if m.xml.contains("proofErr") {
                        false
                    } else {
                        bookmark(m).is_none_or(|(_, id)| !(opened.contains(&id) && closed.contains(&id)))
                    }
                }
                Inline::Mark(_) => true,
                _ => false,
            };
            if !keep {
                continue;
            }
        }
        kept.push(item);
    }
    p.inl = kept;
    // Runs the deletion emptied go; an empty run the file had (`<w:r><w:rPr/></w:r>`)
    // and nothing has touched stays, so undoing an edit beside it gives back the file.
    p.inl.retain(|i| !matches!(i, Inline::Run(r) if r.text.is_empty() && r.raw.is_none()));
    p.raw = None;
    tidy(p);
}

/// Without the attributes that must be unique per paragraph.
pub fn fresh_open(open: &str) -> String {
    let Ok(n) = crate::xml::parse(&format!("{}</{}>", open, open[1..].split([' ', '>', '/']).next().unwrap_or("p"))) else {
        return open.to_string();
    };
    let mut s = format!("<{}", n.name);
    for (k, v) in &n.attrs {
        if k.ends_with(":paraId") || k.ends_with(":textId") {
            continue;
        }
        s.push_str(&format!(" {k}=\"{}\"", crate::xml::esc_attr(v)));
    }
    s.push('>');
    s
}

/// Split at `at`: `p` keeps the start and the returned paragraph the rest.
/// A section break stays with the second half, since it ends the section.
pub fn split(w: &str, p: &mut Para, at: usize, id: String, next_style: Option<&str>) -> Para {
    let at = at.min(p.len());
    let idx = cut(p, at);
    let tail: Vec<Inline> = p.inl.split_off(idx);
    let mut right = Para { id, raw: None, open: fresh_open(&p.open), ppr: p.ppr.clone(), inl: tail, links: p.links.clone() };
    p.raw = None;
    if let Some(pp) = &mut p.ppr {
        pp.set("sectPr", None, PPR_ORDER);
    }
    if let (Some(style), Some(pp)) = (next_style, &mut right.ppr) {
        if right.inl.iter().all(Inline::is_empty) {
            if style.is_empty() {
                pp.set("pStyle", None, PPR_ORDER);
            } else {
                pp.set_attrs(w, "pStyle", Some(&[("val", style.to_string())]), PPR_ORDER);
            }
        }
    }
    right.inl.retain(|i| !matches!(i, Inline::Run(r) if r.text.is_empty()));
    p.inl.retain(|i| !matches!(i, Inline::Run(r) if r.text.is_empty()));
    tidy(p);
    tidy(&mut right);
    right
}

/// Join `b` onto the end of `a`. `a` keeps its properties, except that a
/// section break `b` ended moves to `a`.
pub fn join(a: &mut Para, b: Para) {
    let offset = a.links.len();
    for mut i in b.inl {
        let l = i.link().map(|l| l + offset);
        i.set_link(l);
        a.inl.push(i);
    }
    a.links.extend(b.links);
    if let Some(sect) = b.ppr.as_ref().and_then(|pp| pp.get("sectPr")).cloned() {
        let pp = a.ppr.get_or_insert_with(|| Props::new(&q("w", "pPr")));
        pp.set("sectPr", Some(sect.xml), PPR_ORDER);
    }
    a.raw = None;
    tidy(a);
}

/// Set character formatting on `[from, to)`.
pub fn format(w: &str, p: &mut Para, from: usize, to: usize, set: &RunSet) {
    if from >= to {
        return;
    }
    let a = cut(p, from);
    let b = cut(p, to);
    for i in &mut p.inl[a..b] {
        if let Inline::Run(r) = i {
            let mut rpr = rpr_or_new(w, &r.rpr);
            set.apply(w, &mut rpr);
            r.rpr = if rpr.is_empty() { None } else { Some(rpr) };
            r.raw = None;
        }
    }
    p.raw = None;
    tidy(p);
}

/// Set the paragraph mark's formatting too, so an empty paragraph shows it.
pub fn format_mark(w: &str, p: &mut Para, set: &RunSet) {
    let pp = p.ppr.get_or_insert_with(|| Props::new(&q(w, "pPr")));
    let mut mark = pp.get("rPr").and_then(|i| Props::from_xml(&i.xml).ok()).unwrap_or_else(|| Props::new(&q(w, "rPr")));
    set.apply(w, &mut mark);
    mark.raw = None;
    pp.set("rPr", if mark.is_empty() { None } else { Some(mark.xml()) }, PPR_ORDER);
    p.raw = None;
}

/// Paragraph formatting to set: `{"jc":"center","style":"Heading1","num":["3",0],"ind":720…}`.
pub fn para_set(w: &str, p: &mut Para, j: &Json) -> Result<(), String> {
    let Json::Obj(kv) = j else { return Err("paragraph formatting must be an object".into()) };
    let pp = p.ppr.get_or_insert_with(|| Props::new(&q(w, "pPr")));
    for (k, v) in kv {
        match (k.as_str(), v) {
            ("jc", Json::Null) => pp.set("jc", None, PPR_ORDER),
            ("jc", Json::Str(s)) if ["left", "center", "right", "both"].contains(&s.as_str()) => pp.set_attrs(w, "jc", Some(&[("val", s.clone())]), PPR_ORDER),
            ("style", Json::Null) => pp.set("pStyle", None, PPR_ORDER),
            ("style", Json::Str(s)) if !s.is_empty() && s.len() <= 253 => pp.set_attrs(w, "pStyle", Some(&[("val", s.clone())]), PPR_ORDER),
            ("num", Json::Null) => pp.set("numPr", None, PPR_ORDER),
            ("num", Json::Arr(a)) if a.len() == 2 => {
                let id = a[0].str().filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).ok_or("numId must be digits")?;
                let lvl = a[1].num().filter(|n| (0.0..=8.0).contains(n)).ok_or("list levels are 0 to 8")? as u32;
                let xml = format!(r#"<{p}><{i} {v}="{lvl}"/><{n} {v}="{id}"/></{p}>"#, p = q(w, "numPr"), i = q(w, "ilvl"), n = q(w, "numId"), v = q(w, "val"));
                pp.set("numPr", Some(xml), PPR_ORDER);
            }
            ("ind", Json::Null) => pp.set("ind", None, PPR_ORDER),
            ("ind", Json::Num(n)) if n.is_finite() && (0.0..=31680.0).contains(n) => {
                let v = if *n == 0.0 { None } else { Some((n.round() as i64).to_string()) };
                pp.merge_attrs(w, "ind", &[("left", v), ("start", None)], PPR_ORDER);
            }
            ("spacing", Json::Obj(_)) => {
                let mut set: Vec<(&str, Option<String>)> = Vec::new();
                for key in ["before", "after", "line"] {
                    match v.get(key) {
                        Some(Json::Num(n)) if n.is_finite() && (0.0..=31680.0).contains(n) => set.push((key, Some((n.round() as i64).to_string()))),
                        Some(Json::Null) => set.push((key, None)),
                        None => {}
                        _ => return Err(format!("bad spacing \"{key}\"")),
                    }
                }
                if let Some(rule) = v.get("lineRule") {
                    match rule {
                        Json::Str(s) if ["auto", "exact", "atLeast"].contains(&s.as_str()) => set.push(("lineRule", Some(s.clone()))),
                        Json::Null => set.push(("lineRule", None)),
                        _ => return Err("bad line rule".into()),
                    }
                }
                pp.merge_attrs(w, "spacing", &set, PPR_ORDER);
            }
            ("keepNext", Json::Bool(b)) => pp.set_attrs(w, "keepNext", b.then_some(&[][..]), PPR_ORDER),
            ("pageBreakBefore", Json::Bool(b)) => pp.set_attrs(w, "pageBreakBefore", b.then_some(&[][..]), PPR_ORDER),
            _ => return Err(format!("bad paragraph formatting \"{k}\"")),
        }
    }
    if pp.is_empty() && pp.raw.is_none() {
        p.ppr = None;
    }
    p.raw = None;
    Ok(())
}

/// An empty paragraph like `like`: same properties, no text, a fresh id.
pub fn empty_like(like: &Para, id: String) -> Para {
    let mut ppr = like.ppr.clone();
    if let Some(pp) = &mut ppr {
        pp.set("sectPr", None, PPR_ORDER);
    }
    Para { id, raw: None, open: fresh_open(&like.open), ppr, inl: Vec::new(), links: Vec::new() }
}

/// A new empty paragraph.
pub fn empty_para(w: &str, id: String) -> Para {
    Para { id, raw: None, open: format!("<{}>", q(w, "p")), ppr: None, inl: Vec::new(), links: Vec::new() }
}

/// The blocks a story or cell must not be left without.
pub fn ensure_para(w: &str, blocks: &mut Vec<Block>, id: impl FnOnce() -> String) {
    if !blocks.iter().any(|b| matches!(b, Block::P(_))) {
        blocks.push(Block::P(empty_para(w, id())));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{parse_para, Ids};

    fn para(xml: &str) -> Para {
        let n = crate::xml::parse(xml).unwrap();
        let mut next = 0;
        parse_para(xml, &n, &mut Ids { given: Default::default(), next: &mut next })
    }

    #[test]
    fn typing_extends_the_run_before_the_caret() {
        let mut p = para(r#"<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>Bold</w:t></w:r><w:r><w:t> plain</w:t></w:r></w:p>"#);
        insert_text("w", &mut p, 4, "er", None);
        assert_eq!(p.text(), "Bolder plain");
        assert_eq!(p.xml("w"), r#"<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>Bolder</w:t></w:r><w:r><w:t> plain</w:t></w:r></w:p>"#);
    }

    #[test]
    fn deleting_takes_bookmarks_inside_and_keeps_the_rest() {
        // A bookmark wholly inside the deleted text goes; one that only starts
        // there stays, and so does the empty run the file had.
        let mut p = para(r#"<w:p><w:r><w:t>ab</w:t></w:r><w:bookmarkStart w:id="0" w:name="x"/><w:r><w:t>cd</w:t></w:r><w:bookmarkEnd w:id="0"/><w:bookmarkStart w:id="1" w:name="y"/><w:r><w:t>ef</w:t></w:r><w:r><w:rPr/></w:r><w:bookmarkEnd w:id="1"/></w:p>"#);
        delete(&mut p, 1, 4);
        assert_eq!(p.text(), "af");
        assert_eq!(p.xml("w"), r#"<w:p><w:r><w:t>a</w:t></w:r><w:bookmarkStart w:id="1" w:name="y"/><w:r><w:t>f</w:t></w:r><w:r><w:rPr/></w:r><w:bookmarkEnd w:id="1"/></w:p>"#);
    }

    #[test]
    fn split_and_join_round_trip_text() {
        let mut p = para(r#"<w:p w14:paraId="1A2B"><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:t>Hello world</w:t></w:r></w:p>"#);
        let right = split("w", &mut p, 5, "n".into(), None);
        assert_eq!(p.text(), "Hello");
        assert_eq!(right.text(), " world");
        assert!(!right.open.contains("paraId"));
        assert_eq!(right.ppr.as_ref().unwrap().val("jc"), Some("center"));
        join(&mut p, right);
        assert_eq!(p.text(), "Hello world");
    }

    #[test]
    fn formatting_a_range_splits_runs() {
        let mut p = para(r#"<w:p><w:r><w:t>abcdef</w:t></w:r></w:p>"#);
        let set = RunSet::from_json(&Json::parse(r#"{"b":true}"#).unwrap()).unwrap();
        format("w", &mut p, 2, 4, &set);
        assert_eq!(p.xml("w"), r#"<w:p><w:r><w:t>ab</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>cd</w:t></w:r><w:r><w:t>ef</w:t></w:r></w:p>"#);
    }

    #[test]
    fn text_is_escaped_and_cleaned() {
        let mut p = para("<w:p/>");
        insert_text("w", &mut p, 0, " <a>&\u{1}\tb ", None);
        assert_eq!(p.xml("w"), r#"<w:p><w:r><w:t xml:space="preserve"> &lt;a&gt;&amp;</w:t><w:tab/><w:t xml:space="preserve">b </w:t></w:r></w:p>"#);
    }

    #[test]
    fn bad_formatting_values_are_refused() {
        for bad in [r#"{"color":"red;x"}"#, r#"{"hl":"<x>"}"#, r#"{"sz":1e9}"#, r#"{"zz":1}"#] {
            assert!(RunSet::from_json(&Json::parse(bad).unwrap()).is_err(), "{bad}");
        }
    }
}
