//! Property elements (`w:rPr`, `w:pPr`, `w:sectPr`, `w:tcPr`…) as ordered
//! lists of their child elements' XML.
//!
//! Word's schema fixes the order of these children, and files carry many we
//! don't interpret (`w:kern`, `w:lang`, `w:rtl`…). Keeping every child's XML
//! and replacing only the ones we set keeps the rest intact, and inserting by
//! the schema's order keeps the result valid.

use crate::xml::{esc_attr, Node};

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// Local name (`b`, `rFonts`).
    pub name: String,
    pub xml: String,
    pub attrs: Vec<(String, String)>,
}

impl Item {
    pub fn attr(&self, local: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| crate::xml::local(k) == local).map(|(_, v)| v.as_str())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Props {
    /// Qualified element name (`w:rPr`).
    pub name: String,
    /// The start tag's attributes as written (` w:rsidR="00AB"`), usually empty.
    pub tag_attrs: String,
    pub items: Vec<Item>,
    /// The element's XML as read, while nothing has been set.
    pub raw: Option<String>,
}

/// `w:rPr` children in schema order (ECMA-376 §17.3.2).
pub const RPR_ORDER: &[&str] = &[
    "rStyle", "rFonts", "b", "bCs", "i", "iCs", "caps", "smallCaps", "strike", "dstrike", "outline", "shadow", "emboss", "imprint", "noProof", "snapToGrid", "vanish", "webHidden", "color", "spacing", "w", "kern", "position", "sz", "szCs", "highlight", "u", "effect", "bdr", "shd", "fitText", "vertAlign", "rtl", "cs", "em", "lang", "eastAsianLayout", "specVanish", "oMath",
];

/// `w:pPr` children in schema order (§17.3.1).
pub const PPR_ORDER: &[&str] = &[
    "pStyle", "keepNext", "keepLines", "pageBreakBefore", "framePr", "widowControl", "numPr", "suppressLineNumbers", "pBdr", "shd", "tabs", "suppressAutoHyphens", "kinsoku", "wordWrap", "overflowPunct", "topLinePunct", "autoSpaceDE", "autoSpaceDN", "bidi", "adjustRightInd", "snapToGrid", "spacing", "ind", "contextualSpacing", "mirrorIndents", "suppressOverlap", "jc", "textDirection", "textAlignment", "textboxTightWrap", "outlineLvl", "divId", "cnfStyle", "rPr", "sectPr", "pPrChange",
];

/// `w:sectPr` children in schema order (§17.6).
pub const SECT_ORDER: &[&str] = &[
    "headerReference", "footerReference", "footnotePr", "endnotePr", "type", "pgSz", "pgMar", "paperSrc", "pgBorders", "lnNumType", "pgNumType", "cols", "formProt", "vAlign", "noEndnote", "titlePg", "textDirection", "bidi", "rtlGutter", "docGrid", "printerSettings", "sectPrChange",
];

impl Props {
    pub fn new(name: &str) -> Self {
        Props { name: name.to_string(), tag_attrs: String::new(), items: Vec::new(), raw: None }
    }

    pub fn parse(src: &str, n: &Node) -> Self {
        let open = n.open(src);
        let after_name = &open[1 + n.name.len()..];
        let tag_attrs = after_name.trim_end_matches('>').trim_end_matches('/').to_string();
        Props {
            name: n.name.clone(),
            tag_attrs,
            items: n.children.iter().map(|c| Item { name: c.local().to_string(), xml: c.xml(src).to_string(), attrs: c.attrs.clone() }).collect(),
            raw: Some(n.xml(src).to_string()),
        }
    }

    /// Parse a property element on its own (from `parse` of a fragment).
    pub fn from_xml(xml: &str) -> Result<Self, String> {
        let n = crate::xml::parse(xml)?;
        Ok(Props::parse(xml, &n))
    }

    pub fn get(&self, local: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.name == local)
    }

    /// The `val` attribute of a child.
    pub fn val(&self, local: &str) -> Option<&str> {
        self.get(local).and_then(|i| i.attr("val"))
    }

    pub fn attr(&self, local: &str, attr: &str) -> Option<&str> {
        self.get(local).and_then(|i| i.attr(attr))
    }

    /// An on/off property (`<w:b/>`, `<w:b w:val="0"/>`): None when absent.
    pub fn flag(&self, local: &str) -> Option<bool> {
        let item = self.get(local)?;
        Some(!matches!(item.attr("val"), Some("0" | "false" | "off" | "none")))
    }

    /// Replace a child (`None` removes it), keeping the schema's order.
    pub fn set(&mut self, local: &str, xml: Option<String>, order: &[&str]) {
        let before = self.items.clone();
        self.items.retain(|i| i.name != local);
        if let Some(xml) = xml {
            let attrs = crate::xml::parse(&xml).map(|n| n.attrs).unwrap_or_default();
            let rank = |n: &str| order.iter().position(|o| *o == n).unwrap_or(order.len());
            let r = rank(local);
            let at = self.items.iter().position(|i| rank(&i.name) > r).unwrap_or(self.items.len());
            self.items.insert(at, Item { name: local.to_string(), xml, attrs });
        }
        if self.items != before {
            self.raw = None;
        }
    }

    /// Set a child to an empty element with these attributes (`w:` prefixed
    /// names are given without the prefix), or remove it with `None`.
    pub fn set_attrs(&mut self, w: &str, local: &str, attrs: Option<&[(&str, String)]>, order: &[&str]) {
        let xml = attrs.map(|a| {
            let mut s = format!("<{}", q(w, local));
            for (k, v) in a {
                s.push_str(&format!(" {}=\"{}\"", q(w, k), esc_attr(v)));
            }
            s.push_str("/>");
            s
        });
        self.set(local, xml, order);
    }

    /// Update some attributes of a child, keeping its others (creating it if absent).
    pub fn merge_attrs(&mut self, w: &str, local: &str, set: &[(&str, Option<String>)], order: &[&str]) {
        let mut attrs: Vec<(String, String)> = self.get(local).map(|i| i.attrs.clone()).unwrap_or_default();
        for (k, v) in set {
            attrs.retain(|(name, _)| crate::xml::local(name) != *k);
            if let Some(v) = v {
                attrs.push((q(w, k), v.clone()));
            }
        }
        if attrs.is_empty() {
            self.set(local, None, order);
            return;
        }
        let mut s = format!("<{}", q(w, local));
        for (k, v) in &attrs {
            s.push_str(&format!(" {k}=\"{}\"", esc_attr(v)));
        }
        s.push_str("/>");
        self.set(local, Some(s), order);
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn xml(&self) -> String {
        if let Some(r) = &self.raw {
            return r.clone();
        }
        if self.items.is_empty() && self.tag_attrs.is_empty() {
            return String::new();
        }
        let mut s = format!("<{}{}>", self.name, self.tag_attrs);
        for i in &self.items {
            s.push_str(&i.xml);
        }
        s.push_str(&format!("</{}>", self.name));
        s
    }

    /// The same properties, compared by content (raw XML aside).
    pub fn same(&self, other: &Props) -> bool {
        self.items == other.items
    }
}

/// A qualified name with the document's prefix for the main namespace.
pub fn q(w: &str, local: &str) -> String {
    if w.is_empty() {
        local.to_string()
    } else {
        format!("{w}:{local}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_keeps_schema_order_and_unknown_children() {
        let mut p = Props::from_xml(r#"<w:rPr><w:rFonts w:ascii="Arial"/><w:lang w:val="en-GB"/></w:rPr>"#).unwrap();
        assert!(p.raw.is_some());
        p.set_attrs("w", "b", Some(&[]), RPR_ORDER);
        p.set_attrs("w", "sz", Some(&[("val", "28".into())]), RPR_ORDER);
        assert_eq!(p.xml(), r#"<w:rPr><w:rFonts w:ascii="Arial"/><w:b/><w:sz w:val="28"/><w:lang w:val="en-GB"/></w:rPr>"#);
        assert_eq!(p.flag("b"), Some(true));
        p.set("b", None, RPR_ORDER);
        assert_eq!(p.flag("b"), None);
    }

    #[test]
    fn setting_what_is_there_keeps_the_raw_xml() {
        let xml = r#"<w:rPr><w:b /></w:rPr>"#;
        let mut p = Props::from_xml(xml).unwrap();
        p.set("i", None, RPR_ORDER);
        assert_eq!(p.xml(), xml);
    }

    #[test]
    fn flags_read_off_values() {
        let p = Props::from_xml(r#"<w:rPr><w:b w:val="0"/><w:i w:val="true"/><w:u w:val="none"/></w:rPr>"#).unwrap();
        assert_eq!(p.flag("b"), Some(false));
        assert_eq!(p.flag("i"), Some(true));
        assert_eq!(p.flag("u"), Some(false));
    }
}
