//! Styles (`styles.xml`), the theme's fonts and colours, and the effective
//! formatting of a run or paragraph: document defaults, then the table's
//! style, the paragraph's style chain, the numbering level, the character
//! style chain, and direct formatting, each overriding the last.

use std::collections::HashMap;

use crate::props::Props;
use crate::xml::{parse, Node};

#[derive(Debug, Clone)]
pub struct Style {
    pub id: String,
    pub name: String,
    /// `paragraph`, `character`, `table` or `numbering`.
    pub kind: String,
    pub based: Option<String>,
    pub next: Option<String>,
    pub ppr: Option<Props>,
    pub rpr: Option<Props>,
    pub tblpr: Option<Props>,
    /// Shown in the style gallery (`w:qFormat`).
    pub quick: bool,
    pub hidden: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Theme {
    pub major: Option<String>,
    pub minor: Option<String>,
    /// Scheme colour name (`accent1`, `dk1`…) → RRGGBB.
    pub colors: HashMap<String, String>,
}

#[derive(Debug, Clone, Default)]
pub struct Styles {
    pub list: Vec<Style>,
    by_id: HashMap<String, usize>,
    pub def_rpr: Option<Props>,
    pub def_ppr: Option<Props>,
    pub default_para: Option<String>,
    pub default_char: Option<String>,
    pub default_table: Option<String>,
    pub theme: Theme,
}

/// Cycles in `basedOn` are hostile or broken; chains stop here.
const MAX_CHAIN: usize = 32;

impl Styles {
    pub fn parse(xml: &str) -> Result<Styles, String> {
        let root = parse(xml)?;
        let mut s = Styles::default();
        if let Some(dd) = root.child("docDefaults") {
            s.def_rpr = dd.child("rPrDefault").and_then(|r| r.child("rPr")).map(|r| Props::parse(xml, r));
            s.def_ppr = dd.child("pPrDefault").and_then(|r| r.child("pPr")).map(|r| Props::parse(xml, r));
        }
        for n in root.children.iter().filter(|c| c.is("style")) {
            let id = n.attr("styleId").unwrap_or_default().to_string();
            let kind = n.attr("type").unwrap_or("paragraph").to_string();
            let val = |c: &str| n.child(c).and_then(|x| x.attr("val")).map(str::to_string);
            let st = Style {
                name: val("name").unwrap_or_else(|| id.clone()),
                based: val("basedOn"),
                next: val("next"),
                ppr: n.child("pPr").map(|p| Props::parse(xml, p)),
                rpr: n.child("rPr").map(|p| Props::parse(xml, p)),
                tblpr: n.child("tblPr").map(|p| Props::parse(xml, p)),
                quick: n.child("qFormat").is_some(),
                hidden: n.child("semiHidden").is_some() || n.child("hidden").is_some(),
                kind,
                id,
            };
            if matches!(n.attr("default"), Some("1" | "true" | "on")) {
                match st.kind.as_str() {
                    "paragraph" => s.default_para = Some(st.id.clone()),
                    "character" => s.default_char = Some(st.id.clone()),
                    "table" => s.default_table = Some(st.id.clone()),
                    _ => {}
                }
            }
            if !s.by_id.contains_key(&st.id) {
                s.by_id.insert(st.id.clone(), s.list.len());
                s.list.push(st);
            }
        }
        Ok(s)
    }

    pub fn get(&self, id: &str) -> Option<&Style> {
        self.by_id.get(id).map(|&i| &self.list[i])
    }

    /// The style and the ones it's based on, base first.
    pub fn chain(&self, id: &str) -> Vec<&Style> {
        let mut out = Vec::new();
        let mut cur = self.get(id);
        while let Some(s) = cur {
            if out.len() >= MAX_CHAIN || out.iter().any(|o: &&Style| o.id == s.id) {
                break;
            }
            out.push(s);
            cur = s.based.as_deref().and_then(|b| self.get(b));
        }
        out.reverse();
        out
    }
}

impl Theme {
    pub fn parse(xml: &str) -> Theme {
        let Ok(root) = parse(xml) else { return Theme::default() };
        let mut t = Theme::default();
        if let Some(fs) = root.find("fontScheme") {
            let face = |n: Option<&Node>| n.and_then(|n| n.child("latin")).and_then(|l| l.attr("typeface")).filter(|f| !f.is_empty()).map(str::to_string);
            t.major = face(fs.child("majorFont"));
            t.minor = face(fs.child("minorFont"));
        }
        if let Some(cs) = root.find("clrScheme") {
            for c in &cs.children {
                let v = c.child("srgbClr").and_then(|x| x.attr("val")).or_else(|| c.child("sysClr").and_then(|x| x.attr("lastClr")));
                if let Some(v) = v.and_then(hex) {
                    t.colors.insert(c.local().to_string(), v);
                }
            }
        }
        t
    }

    fn color(&self, name: &str) -> Option<String> {
        let key = match name {
            "dark1" | "text1" => "dk1",
            "light1" | "background1" => "lt1",
            "dark2" | "text2" => "dk2",
            "light2" | "background2" => "lt2",
            "hyperlink" => "hlink",
            "followedHyperlink" => "folHlink",
            other => other,
        };
        self.colors.get(key).cloned()
    }
}

/// A colour as six upper-case hex digits, or None: the only colour form that
/// leaves the engine, so file text never reaches CSS.
pub fn hex(v: &str) -> Option<String> {
    (v.len() == 6 && v.bytes().all(|b| b.is_ascii_hexdigit())).then(|| v.to_ascii_uppercase())
}

/// Highlight names (§17.18.40) as colours.
fn highlight(name: &str) -> Option<&'static str> {
    Some(match name {
        "yellow" => "FFFF00",
        "green" => "00FF00",
        "cyan" => "00FFFF",
        "magenta" => "FF00FF",
        "blue" => "0000FF",
        "red" => "FF0000",
        "darkBlue" => "000080",
        "darkCyan" => "008080",
        "darkGreen" => "008000",
        "darkMagenta" => "800080",
        "darkRed" => "800000",
        "darkYellow" => "808000",
        "darkGray" => "808080",
        "lightGray" => "C0C0C0",
        "black" => "000000",
        "white" => "FFFFFF",
        _ => return None,
    })
}

/// The highlight names the ribbon offers, in the order it offers them.
pub const HIGHLIGHTS: &[&str] = &["yellow", "green", "cyan", "magenta", "red", "blue", "lightGray"];

/// A run's effective formatting.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    pub b: bool,
    pub i: bool,
    /// Underline style (`single`, `double`…) or None.
    pub u: Option<String>,
    pub strike: bool,
    pub color: Option<String>,
    /// Half-points.
    pub sz: f64,
    pub font: Option<String>,
    /// Highlight name and colour.
    pub hl: Option<(String, String)>,
    pub shd: Option<String>,
    /// `superscript` or `subscript`.
    pub va: Option<&'static str>,
    pub caps: bool,
    pub small_caps: bool,
    pub hidden: bool,
}

impl Default for Look {
    fn default() -> Self {
        // Word's defaults with no docDefaults at all: 10 pt Times New Roman.
        Look { b: false, i: false, u: None, strike: false, color: None, sz: 20.0, font: Some("Times New Roman".into()), hl: None, shd: None, va: None, caps: false, small_caps: false, hidden: false }
    }
}

impl Look {
    pub fn apply(&mut self, p: &Props, theme: &Theme) {
        if let Some(v) = p.flag("b") {
            self.b = v;
        }
        if let Some(v) = p.flag("i") {
            self.i = v;
        }
        if let Some(it) = p.get("u") {
            self.u = match it.attr("val") {
                None => Some("single".into()),
                Some("none") => None,
                Some(v) if v.len() < 24 && v.bytes().all(|b| b.is_ascii_alphabetic()) => Some(v.to_string()),
                Some(_) => Some("single".into()),
            };
        }
        if let Some(v) = p.flag("strike").or(p.flag("dstrike")) {
            self.strike = v;
        }
        if let Some(c) = p.get("color") {
            let themed = c.attr("themeColor").and_then(|t| theme.color(t));
            self.color = match (themed, c.attr("val")) {
                (Some(t), _) => Some(t),
                (None, Some("auto")) => None,
                (None, Some(v)) => hex(v),
                (None, None) => None,
            };
        }
        if let Some(sz) = p.val("sz").and_then(|v| v.parse::<f64>().ok()) {
            if sz.is_finite() && (2.0..=3276.0).contains(&sz) {
                self.sz = sz;
            }
        }
        if let Some(f) = p.get("rFonts") {
            let themed = |a: &str| f.attr(a).and_then(|t| if t.starts_with("major") { theme.major.clone() } else { theme.minor.clone() });
            if let Some(font) = themed("asciiTheme").or_else(|| f.attr("ascii").map(str::to_string)).or_else(|| themed("hAnsiTheme")).or_else(|| f.attr("hAnsi").map(str::to_string)) {
                self.font = Some(font);
            }
        }
        if let Some(h) = p.val("highlight") {
            self.hl = highlight(h).map(|c| (h.to_string(), c.to_string()));
        }
        if let Some(s) = p.get("shd") {
            self.shd = s.attr("fill").and_then(hex);
        }
        if let Some(v) = p.val("vertAlign") {
            self.va = match v {
                "superscript" => Some("superscript"),
                "subscript" => Some("subscript"),
                _ => None,
            };
        }
        if let Some(v) = p.flag("caps") {
            self.caps = v;
        }
        if let Some(v) = p.flag("smallCaps") {
            self.small_caps = v;
        }
        if let Some(v) = p.flag("vanish") {
            self.hidden = v;
        }
    }
}

/// A paragraph's effective formatting. Lengths are twips.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PLook {
    /// `left`, `center`, `right` or `both`.
    pub jc: Option<&'static str>,
    pub left: f64,
    pub right: f64,
    /// First-line indent; negative for a hanging indent.
    pub first: f64,
    pub before: f64,
    pub after: f64,
    /// Line spacing: (value, rule) with rule `auto` (240ths of a line),
    /// `exact` or `atLeast` (twips).
    pub line: Option<(f64, &'static str)>,
    pub keep_next: bool,
    pub break_before: bool,
    pub contextual: bool,
    pub shd: Option<String>,
    /// numId and level.
    pub num: Option<(String, u32)>,
}

fn twips(v: Option<&str>) -> Option<f64> {
    v.and_then(crate::xml::measure).filter(|n| n.abs() < 1e7)
}

impl PLook {
    pub fn apply(&mut self, p: &Props) {
        if let Some(j) = p.val("jc") {
            self.jc = Some(match j {
                "center" => "center",
                "right" | "end" => "right",
                "both" | "distribute" | "thaiDistribute" | "lowKashida" | "mediumKashida" | "highKashida" => "both",
                _ => "left",
            });
        }
        if p.get("ind").is_some() {
            if let Some(v) = twips(p.attr("ind", "left").or(p.attr("ind", "start"))) {
                self.left = v;
            }
            if let Some(v) = twips(p.attr("ind", "right").or(p.attr("ind", "end"))) {
                self.right = v;
            }
            if let Some(v) = twips(p.attr("ind", "hanging")) {
                self.first = -v;
            } else if let Some(v) = twips(p.attr("ind", "firstLine")) {
                self.first = v;
            }
        }
        if p.get("spacing").is_some() {
            if let Some(v) = twips(p.attr("spacing", "before")) {
                self.before = v;
            }
            if let Some(v) = twips(p.attr("spacing", "after")) {
                self.after = v;
            }
            if let Some(v) = twips(p.attr("spacing", "line")) {
                let rule = match p.attr("spacing", "lineRule") {
                    Some("exact") => "exact",
                    Some("atLeast") => "atLeast",
                    _ => "auto",
                };
                if v > 0.0 {
                    self.line = Some((v, rule));
                }
            }
        }
        if let Some(v) = p.flag("keepNext") {
            self.keep_next = v;
        }
        if let Some(v) = p.flag("pageBreakBefore") {
            self.break_before = v;
        }
        if let Some(v) = p.flag("contextualSpacing") {
            self.contextual = v;
        }
        if let Some(s) = p.get("shd") {
            self.shd = s.attr("fill").and_then(hex);
        }
        if let Some(n) = p.get("numPr") {
            // numPr's children are elements, so read them from its XML.
            if let Ok(node) = crate::xml::parse(&n.xml) {
                let id = node.child("numId").and_then(|c| c.attr("val")).map(str::to_string);
                let lvl = node.child("ilvl").and_then(|c| c.attr("val")).and_then(|v| v.parse::<u32>().ok()).unwrap_or(0).min(8);
                match id {
                    Some(id) if id == "0" => self.num = None,
                    Some(id) => self.num = Some((id, lvl)),
                    None => {
                        if let Some((id, _)) = self.num.take() {
                            self.num = Some((id, lvl));
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_must_be_hex() {
        assert_eq!(hex("ff0000"), Some("FF0000".into()));
        assert_eq!(hex("red;x"), None);
        assert_eq!(hex("auto"), None);
    }

    #[test]
    fn chains_stop_at_cycles() {
        let s = Styles::parse(r#"<w:styles xmlns:w="w"><w:style w:type="paragraph" w:styleId="A"><w:basedOn w:val="B"/></w:style><w:style w:type="paragraph" w:styleId="B"><w:basedOn w:val="A"/></w:style></w:styles>"#).unwrap();
        assert_eq!(s.chain("A").len(), 2);
    }
}
