//! A small element tree over XML text that remembers where every element
//! starts and ends, so a part can be read into a model and still be written
//! back by copying the untouched spans byte for byte.
//!
//! Only elements and their attributes are kept; text is read back from the
//! source span when it's needed (`w:t`). Names are compared by local name
//! (`w:p` and `p` are the same): the WordprocessingML namespace is the only
//! one whose elements this engine interprets, and anything else is kept as
//! opaque XML.

use std::borrow::Cow;

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};

/// Deepest element nesting we read; deeper input is hostile.
const MAX_DEPTH: usize = 256;
/// Most elements in one part.
pub const MAX_NODES: usize = 4_000_000;

#[derive(Debug, Clone)]
pub struct Node {
    /// The qualified name as written (`w:p`).
    pub name: String,
    /// Byte offsets: the start tag is `start..open_end`, the content
    /// `open_end..close_start`, and the end tag `close_start..end`. For an
    /// empty element (`<w:b/>`) all three meet at `end`.
    pub start: usize,
    pub open_end: usize,
    pub close_start: usize,
    pub end: usize,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
}

impl Node {
    /// The name without its prefix.
    pub fn local(&self) -> &str {
        local(&self.name)
    }

    pub fn is(&self, local_name: &str) -> bool {
        self.local() == local_name
    }

    /// An attribute's value by local name (`w:val` and `val` match `"val"`).
    pub fn attr(&self, local_name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| local(k) == local_name).map(|(_, v)| v.as_str())
    }

    /// An attribute's value by its exact qualified name (`r:id`).
    pub fn qattr(&self, qname: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == qname).map(|(_, v)| v.as_str())
    }

    pub fn child(&self, local_name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.is(local_name))
    }

    /// The first descendant (depth-first, self excluded) with this local name.
    pub fn find(&self, local_name: &str) -> Option<&Node> {
        for c in &self.children {
            if c.is(local_name) {
                return Some(c);
            }
            if let Some(f) = c.find(local_name) {
                return Some(f);
            }
        }
        None
    }

    pub fn xml<'a>(&self, src: &'a str) -> &'a str {
        &src[self.start..self.end]
    }

    /// The element's start tag, as written.
    pub fn open<'a>(&self, src: &'a str) -> &'a str {
        &src[self.start..self.open_end]
    }

    /// The element's content (between its tags), unescaped as text.
    pub fn text(&self, src: &str) -> String {
        if self.open_end >= self.close_start {
            return String::new();
        }
        unescape(&src[self.open_end..self.close_start])
    }

    pub fn empty(&self) -> bool {
        self.open_end == self.end
    }
}

pub fn local(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, l)| l)
}

/// The prefix of a qualified name (`"w"` for `w:p`), or `""`.
pub fn prefix(name: &str) -> &str {
    name.split_once(':').map_or("", |(p, _)| p)
}

/// Parse a part (or a fragment holding one root element) into its root element.
pub fn parse(src: &str) -> Result<Node, String> {
    let mut r = Reader::from_reader(src.as_bytes());
    let mut stack: Vec<Node> = Vec::new();
    let mut count = 0usize;
    let mut root = None;
    loop {
        let before = r.buffer_position() as usize;
        let ev = r.read_event().map_err(|e| format!("XML error at byte {before}: {e}"))?;
        let after = r.buffer_position() as usize;
        let (start, empty) = match &ev {
            Event::Start(e) => (Some(e), false),
            Event::Empty(e) => (Some(e), true),
            _ => (None, false),
        };
        if let Some(e) = start {
            {
                count += 1;
                if count > MAX_NODES {
                    return Err("the document has too many elements".into());
                }
                let node = Node {
                    name: e.name().as_ref().to_string(),
                    start: before,
                    open_end: after,
                    close_start: after,
                    end: after,
                    attrs: attrs(e),
                    children: Vec::new(),
                };
                if empty {
                    match stack.last_mut() {
                        Some(p) => p.children.push(node),
                        None => {
                            root = Some(node);
                            break;
                        }
                    }
                } else {
                    if stack.len() >= MAX_DEPTH {
                        return Err("the document is nested too deeply".into());
                    }
                    stack.push(node);
                }
            }
            continue;
        }
        match ev {
            Event::End(_) => {
                let mut node = stack.pop().ok_or("unbalanced XML")?;
                node.close_start = before;
                node.end = after;
                match stack.last_mut() {
                    Some(p) => p.children.push(node),
                    None => {
                        root = Some(node);
                        break;
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    root.ok_or_else(|| "no root element".into())
}

fn attrs(e: &BytesStart) -> Vec<(String, String)> {
    e.attributes()
        .flatten()
        .map(|a| {
            let k = a.key.as_ref().to_string();
            let v = a.normalized_value(XmlVersion::Implicit1_0).map(|v| v.into_owned()).unwrap_or_default();
            (k, v)
        })
        .collect()
}

pub fn unescape(s: &str) -> String {
    match quick_xml::escape::unescape(s) {
        Ok(Cow::Borrowed(b)) => b.to_string(),
        Ok(Cow::Owned(o)) => o,
        Err(_) => s.to_string(),
    }
}

/// Text for element content: `&`, `<` and `>` escaped, and characters XML 1.0
/// can't hold dropped.
pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c if xml_char(c) => out.push(c),
            _ => {}
        }
    }
    out
}

/// Text for an attribute value in double quotes.
pub fn esc_attr(s: &str) -> String {
    esc(s).replace('"', "&quot;")
}

/// Characters XML 1.0 allows.
pub fn xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
}

/// Replace byte ranges of `s`; edits must not overlap.
pub fn splice(s: &str, mut edits: Vec<(usize, usize, String)>) -> String {
    edits.sort_by_key(|e| (e.0, e.1));
    let mut out = String::with_capacity(s.len() + 256);
    let mut at = 0;
    for (a, b, rep) in edits {
        out.push_str(&s[at..a]);
        out.push_str(&rep);
        at = b;
    }
    out.push_str(&s[at..]);
    out
}

/// Insert `snippet` just before the last `</…local>` end tag.
pub fn insert_before_close(xml: &str, local_name: &str, snippet: &str) -> Result<String, String> {
    let mut r = Reader::from_reader(xml.as_bytes());
    let mut at = None;
    loop {
        let before = r.buffer_position() as usize;
        match r.read_event().map_err(|e| e.to_string())? {
            Event::End(e) if e.local_name().as_ref() == local_name => at = Some(before),
            Event::Eof => break,
            _ => {}
        }
    }
    let at = at.ok_or_else(|| format!("no </{local_name}>"))?;
    Ok(splice(xml, vec![(at, at, snippet.to_string())]))
}

/// Remove empty `<local …/>` elements whose `attr_name` value satisfies `pred`
/// (given the value and the element's XML).
pub fn remove_elements(xml: &str, local_name: &str, pred: impl Fn(&str, &str) -> bool, attr_name: &str) -> Result<String, String> {
    let mut r = Reader::from_reader(xml.as_bytes());
    let mut edits = Vec::new();
    loop {
        let before = r.buffer_position() as usize;
        let ev = r.read_event().map_err(|e| e.to_string())?;
        let after = r.buffer_position() as usize;
        match &ev {
            Event::Empty(e) if e.local_name().as_ref() == local_name => {
                let v = attrs(e).into_iter().find(|(k, _)| local(k) == attr_name).map(|(_, v)| v).unwrap_or_default();
                if pred(&v, &xml[before..after]) {
                    edits.push((before, after, String::new()));
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(splice(xml, edits))
}

// ---- Relationships ------------------------------------------------------

#[derive(Debug, Clone)]
pub struct Rel {
    pub id: String,
    /// The relationship type URI.
    pub kind: String,
    /// A package path for internal targets (resolved against the owning part),
    /// or the target as written for external ones.
    pub target: String,
    pub external: bool,
}

impl Rel {
    /// Whether the type ends with `/suffix` (`"styles"`, `"header"`…).
    pub fn is(&self, suffix: &str) -> bool {
        self.kind.rsplit('/').next() == Some(suffix)
    }
}

/// The relationships part for a part: `word/document.xml` → `word/_rels/document.xml.rels`.
pub fn rels_path(part: &str) -> String {
    match part.rsplit_once('/') {
        Some((dir, file)) => format!("{dir}/_rels/{file}.rels"),
        None => format!("_rels/{part}.rels"),
    }
}

/// Resolve a relationship target against the directory of the part that owns it.
pub fn resolve(base: &str, target: &str) -> String {
    let joined = match target.strip_prefix('/') {
        Some(abs) => abs.to_string(),
        None if base.is_empty() => target.to_string(),
        None => format!("{base}/{target}"),
    };
    let mut out: Vec<&str> = Vec::new();
    for seg in joined.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            s => out.push(s),
        }
    }
    out.join("/")
}

/// Parse `part`'s relationships from the XML of its `.rels` part.
pub fn rels(part: &str, xml: &str) -> Result<Vec<Rel>, String> {
    let root = parse(xml)?;
    let dir = part.rsplit_once('/').map_or("", |(d, _)| d);
    Ok(root
        .children
        .iter()
        .filter(|c| c.is("Relationship"))
        .map(|c| {
            let external = c.attr("TargetMode") == Some("External");
            let target = c.attr("Target").unwrap_or_default();
            Rel {
                id: c.attr("Id").unwrap_or_default().to_string(),
                kind: c.attr("Type").unwrap_or_default().to_string(),
                target: if external { target.to_string() } else { resolve(dir, target) },
                external,
            }
        })
        .collect())
}

/// The number in a measurement attribute: twips, half-points, EMU. Word also
/// writes units on some (`"1in"`, `"12pt"`) in strict files; those convert
/// to twips.
pub fn measure(v: &str) -> Option<f64> {
    let v = v.trim();
    if let Ok(n) = v.parse::<f64>() {
        return n.is_finite().then_some(n);
    }
    let (num, unit) = v.split_at(v.len().checked_sub(2)?);
    let n: f64 = num.parse().ok()?;
    let tw = match unit {
        "in" => n * 1440.0,
        "pt" => n * 20.0,
        "cm" => n * 1440.0 / 2.54,
        "mm" => n * 144.0 / 2.54,
        "pc" => n * 240.0,
        _ => return None,
    };
    tw.is_finite().then_some(tw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_cover_tags_and_content() {
        let src = r#"<a x="1"><b/><c>t&amp;u</c></a>"#;
        let root = parse(src).unwrap();
        assert_eq!(root.attr("x"), Some("1"));
        assert_eq!(root.children[0].xml(src), "<b/>");
        assert!(root.children[0].empty());
        let c = &root.children[1];
        assert_eq!(c.xml(src), "<c>t&amp;u</c>");
        assert_eq!(c.text(src), "t&u");
        assert_eq!(root.end, src.len());
    }

    #[test]
    fn escaping_drops_characters_xml_cannot_hold() {
        assert_eq!(esc("a<b&\u{1}c"), "a&lt;b&amp;c");
        assert_eq!(esc_attr("\"x\""), "&quot;x&quot;");
    }

    #[test]
    fn measures_accept_units() {
        assert_eq!(measure("720"), Some(720.0));
        assert_eq!(measure("1in"), Some(1440.0));
        assert_eq!(measure("12pt"), Some(240.0));
        assert_eq!(measure("x"), None);
    }
}
