//! Lists: `numbering.xml`'s abstract definitions and instances, the labels
//! they give paragraphs ("1.", "a)", "•"), and new lists made in the editor.
//!
//! A paragraph names a list instance (`w:numId`) and a level (`w:ilvl`);
//! the instance points at an abstract definition whose level says the
//! format, the start value and the indent. Counting runs through the
//! document in order, per instance, and a level restarts after any
//! paragraph at a shallower level.

use std::collections::HashMap;

use crate::props::Props;
use crate::xml::{esc_attr, parse, Node};

#[derive(Debug, Clone)]
pub struct Level {
    pub start: i64,
    pub fmt: String,
    pub text: String,
    pub ppr: Option<Props>,
    pub rpr: Option<Props>,
    /// What follows the label: `tab`, `space` or `nothing`.
    pub suff: String,
}

#[derive(Debug, Clone, Default)]
pub struct Abstract {
    pub levels: Vec<Option<Level>>,
}

#[derive(Debug, Clone)]
pub struct Num {
    pub abs: String,
    pub start_over: [Option<i64>; 9],
    pub lvl_over: Vec<Option<Level>>,
}

/// A list added in the editor: its abstract definition (id and XML) if it
/// brought a new one, its numId, and the `w:num` XML.
pub type Added = (Option<(String, String)>, String, String);

#[derive(Debug, Clone, Default)]
pub struct Numbering {
    pub abs: HashMap<String, Abstract>,
    pub nums: HashMap<String, Num>,
    /// Definitions added in the editor, written into the part on export:
    /// (abstract id and XML if it's new, num id and XML).
    pub added: Vec<Added>,
}

fn parse_level(src: &str, n: &Node) -> (usize, Level) {
    let ilvl = n.attr("ilvl").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0).min(8);
    let val = |c: &str| n.child(c).and_then(|x| x.attr("val")).map(str::to_string);
    (
        ilvl,
        Level {
            start: val("start").and_then(|v| v.parse().ok()).unwrap_or(1),
            fmt: val("numFmt").unwrap_or_else(|| "decimal".into()),
            text: val("lvlText").unwrap_or_default(),
            ppr: n.child("pPr").map(|p| Props::parse(src, p)),
            rpr: n.child("rPr").map(|p| Props::parse(src, p)),
            suff: val("suff").unwrap_or_else(|| "tab".into()),
        },
    )
}

fn levels(src: &str, n: &Node) -> Vec<Option<Level>> {
    let mut out = vec![None; 9];
    for l in n.children.iter().filter(|c| c.is("lvl")) {
        let (i, lvl) = parse_level(src, l);
        out[i] = Some(lvl);
    }
    out
}

impl Numbering {
    pub fn parse(xml: &str) -> Result<Numbering, String> {
        let root = parse(xml)?;
        let mut out = Numbering::default();
        for n in &root.children {
            if n.is("abstractNum") {
                let id = n.attr("abstractNumId").unwrap_or_default().to_string();
                out.abs.insert(id, Abstract { levels: levels(xml, n) });
            } else if n.is("num") {
                let id = n.attr("numId").unwrap_or_default().to_string();
                let abs = n.child("abstractNumId").and_then(|a| a.attr("val")).unwrap_or_default().to_string();
                let mut start_over = [None; 9];
                let mut lvl_over = vec![None; 9];
                for o in n.children.iter().filter(|c| c.is("lvlOverride")) {
                    let i = o.attr("ilvl").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0).min(8);
                    start_over[i] = o.child("startOverride").and_then(|s| s.attr("val")).and_then(|v| v.parse().ok());
                    if let Some(l) = o.child("lvl") {
                        lvl_over[i] = Some(parse_level(xml, l).1);
                    }
                }
                out.nums.insert(id, Num { abs, start_over, lvl_over });
            }
        }
        Ok(out)
    }

    pub fn level(&self, num: &str, ilvl: u32) -> Option<&Level> {
        let n = self.nums.get(num)?;
        let i = ilvl.min(8) as usize;
        if let Some(Some(l)) = n.lvl_over.get(i) {
            return Some(l);
        }
        self.abs.get(&n.abs)?.levels.get(i)?.as_ref()
    }

    /// Labels for paragraphs in document order, given each one's list (or None).
    pub fn labels(&self, paras: &[Option<(String, u32)>]) -> Vec<Option<String>> {
        let mut counters: HashMap<&str, [Option<i64>; 9]> = HashMap::new();
        paras
            .iter()
            .map(|p| {
                let (num, ilvl) = p.as_ref()?;
                let lvl = self.level(num, *ilvl)?;
                let i = (*ilvl).min(8) as usize;
                let c = counters.entry(num.as_str()).or_insert([None; 9]);
                let start = self.nums.get(num).and_then(|n| n.start_over[i]).unwrap_or(lvl.start);
                c[i] = Some(match c[i] {
                    Some(v) => v + 1,
                    None => start,
                });
                for deeper in c.iter_mut().skip(i + 1) {
                    *deeper = None;
                }
                if lvl.fmt == "bullet" {
                    return Some(bullet(&lvl.text));
                }
                if lvl.fmt == "none" {
                    return Some(String::new());
                }
                let mut label = String::new();
                let mut chars = lvl.text.chars().peekable();
                while let Some(ch) = chars.next() {
                    if ch == '%' {
                        if let Some(d) = chars.peek().and_then(|d| d.to_digit(10)) {
                            chars.next();
                            let k = (d as usize).clamp(1, 9) - 1;
                            let fmt = self.level(num, k as u32).map_or("decimal", |l| l.fmt.as_str());
                            let start_k = self.level(num, k as u32).map_or(1, |l| l.start);
                            label.push_str(&format_number(c[k].unwrap_or(start_k), fmt));
                            continue;
                        }
                    }
                    label.push(ch);
                }
                Some(label)
            })
            .collect()
    }

    /// Ids for a new list instance and abstract definition.
    fn free_ids(&self) -> (String, String) {
        let max = |it: &mut dyn Iterator<Item = &String>| it.filter_map(|k| k.parse::<i64>().ok()).max().unwrap_or(0);
        let added_abs = self.added.iter().filter_map(|(a, _, _)| a.as_ref().map(|(id, _)| id));
        let added_num = self.added.iter().map(|(_, id, _)| id);
        let a = max(&mut self.abs.keys().chain(added_abs)) + 1;
        let n = max(&mut self.nums.keys().chain(added_num)) + 1;
        (n.to_string(), a.to_string())
    }

    /// Add a list instance of `kind` (`bullet` or `decimal`), reusing an
    /// abstract definition made earlier for the same kind. `num` gives the
    /// instance's id (operations carry it, so every copy agrees); None picks
    /// the next free one. Returns the numId.
    pub fn add(&mut self, w: &str, kind: &str, num: Option<&str>) -> String {
        let (free_num, _) = self.free_ids();
        let num = num.map_or(free_num, str::to_string);
        // The definition's id depends only on the file and the kind, so copies
        // that add lists in a different order still agree on it.
        let added_abs: Vec<&String> = self.added.iter().filter_map(|(a, _, _)| a.as_ref().map(|(id, _)| id)).collect();
        let file_max = self.abs.keys().filter(|k| !added_abs.contains(k)).filter_map(|k| k.parse::<i64>().ok()).max().unwrap_or(0);
        let new_abs = (file_max + if kind == "bullet" { 1 } else { 2 }).to_string();
        let marker = format!("docx-base-{kind}");
        let existing = self.added.iter().find_map(|(a, _, _)| a.as_ref().filter(|(_, x)| x.contains(&marker)).map(|(id, _)| id.clone()));
        let (abs_id, abs_xml) = match existing {
            Some(id) => (id, None),
            None => {
                let xml = abstract_xml(w, &new_abs, kind, &marker);
                (new_abs.clone(), Some(xml))
            }
        };
        let num_xml = format!(r#"<{w}:num {w}:numId="{num}"><{w}:abstractNumId {w}:val="{abs_id}"/></{w}:num>"#);
        if let Some(xml) = &abs_xml {
            let n = parse(xml).expect("our own XML");
            self.abs.insert(abs_id.clone(), Abstract { levels: levels(xml, &n) });
        }
        self.nums.insert(num.clone(), Num { abs: abs_id.clone(), start_over: [None; 9], lvl_over: vec![None; 9] });
        self.added.push((abs_xml.map(|x| (abs_id, x)), num.clone(), num_xml));
        num
    }

    /// Undo `add`: drop an instance added in the editor (and its abstract
    /// definition, if no other added instance uses it).
    pub fn remove_added(&mut self, num: &str) {
        let Some(i) = self.added.iter().position(|(_, n, _)| n == num) else { return };
        let (abs, _, _) = self.added.remove(i);
        self.nums.remove(num);
        if let Some((aid, axml)) = abs {
            let user = self.added.iter().position(|(_, n, _)| self.nums.get(n).is_some_and(|x| x.abs == aid));
            match user {
                // A later instance shares the definition, so it carries it now.
                Some(j) => self.added[j].0 = Some((aid, axml)),
                None => {
                    self.abs.remove(&aid);
                }
            }
        }
    }

    /// The kind of list (`bullet` or `decimal`…) of an instance's first level.
    pub fn kind(&self, num: &str) -> Option<&str> {
        self.level(num, 0).map(|l| if l.fmt == "bullet" { "bullet" } else { "number" })
    }
}

fn abstract_xml(w: &str, id: &str, kind: &str, marker: &str) -> String {
    let mut s = format!(r#"<{w}:abstractNum {w}:abstractNumId="{id}"><{w}:multiLevelType {w}:val="hybridMultilevel"/><{w}:name {w}:val="{}"/>"#, esc_attr(marker));
    for l in 0..9 {
        let (fmt, text) = if kind == "bullet" {
            ("bullet", ["•", "◦", "▪"][l % 3].to_string())
        } else {
            (["decimal", "lowerLetter", "lowerRoman"][l % 3], format!("%{}.", l + 1))
        };
        let left = 720 * (l + 1);
        s.push_str(&format!(
            r#"<{w}:lvl {w}:ilvl="{l}"><{w}:start {w}:val="1"/><{w}:numFmt {w}:val="{fmt}"/><{w}:lvlText {w}:val="{text}"/><{w}:lvlJc {w}:val="left"/><{w}:pPr><{w}:ind {w}:left="{left}" {w}:hanging="360"/></{w}:pPr></{w}:lvl>"#
        ));
    }
    s.push_str(&format!("</{w}:abstractNum>"));
    s
}

/// Bullet characters from symbol fonts (private-use code points) as the
/// Unicode characters they draw.
fn bullet(text: &str) -> String {
    let c = text.chars().next().unwrap_or('•');
    match c as u32 {
        0xF0B7 | 0xF0A8 => "•".into(),
        0xF0A7 | 0xF06E => "▪".into(),
        0xF0D8 => "➢".into(),
        0xF0FC => "✓".into(),
        0xF076 => "❖".into(),
        0xF000..=0xF0FF => "•".into(),
        _ => text.to_string(),
    }
}

pub fn format_number(n: i64, fmt: &str) -> String {
    match fmt {
        "lowerLetter" => letters(n, false),
        "upperLetter" => letters(n, true),
        "lowerRoman" => roman(n).to_lowercase(),
        "upperRoman" => roman(n),
        "decimalZero" if (0..10).contains(&n) => format!("0{n}"),
        "ordinal" => {
            let suffix = match (n % 100, n % 10) {
                (11..=13, _) => "th",
                (_, 1) => "st",
                (_, 2) => "nd",
                (_, 3) => "rd",
                _ => "th",
            };
            format!("{n}{suffix}")
        }
        _ => n.to_string(),
    }
}

/// a, b, … z, aa, bb, … as Word counts letters.
fn letters(n: i64, upper: bool) -> String {
    if n < 1 {
        return n.to_string();
    }
    let idx = ((n - 1) % 26) as u8;
    let reps = ((n - 1) / 26 + 1).min(50) as usize;
    let c = (if upper { b'A' } else { b'a' } + idx) as char;
    std::iter::repeat_n(c, reps).collect()
}

fn roman(n: i64) -> String {
    if !(1..4000).contains(&n) {
        return n.to_string();
    }
    let table = [(1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"), (50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")];
    let mut n = n;
    let mut s = String::new();
    for (v, r) in table {
        while n >= v {
            s.push_str(r);
            n -= v;
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_formats() {
        assert_eq!(format_number(4, "lowerRoman"), "iv");
        assert_eq!(format_number(28, "lowerLetter"), "bb");
        assert_eq!(format_number(3, "ordinal"), "3rd");
        assert_eq!(format_number(12, "ordinal"), "12th");
    }

    #[test]
    fn levels_count_and_restart() {
        let mut n = Numbering::default();
        let id = n.add("w", "decimal", None);
        let p = |l| Some((id.clone(), l));
        let labels = n.labels(&[p(0), p(1), p(1), p(0), p(1), None]);
        assert_eq!(labels, vec![Some("1.".into()), Some("a.".into()), Some("b.".into()), Some("2.".into()), Some("a.".into()), None]);
    }
}
