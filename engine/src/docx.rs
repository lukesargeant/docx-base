//! Reading a `.docx` into a `Doc`, and writing it back.
//!
//! Import follows relationships, never part names: `_rels/.rels` names the
//! main document, whose relationships name the styles, numbering, theme,
//! headers, footers and images. Export starts from the source file and
//! replaces only the parts that changed; when nothing did, it returns the
//! source's bytes untouched.

use std::collections::HashMap;

use crate::model::{parse_blocks, Block, Id, Ids, Para};
use crate::numbering::Numbering;
use crate::package::PackageEdit;
use crate::props::Props;
use crate::styles::{Styles, Theme};
use crate::xml::{self, parse, rels, rels_path, Rel};
use crate::zip::{Zip, ZipWriter};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Body,
    Header,
    Footer,
}

/// A part whose content is blocks: the document body, a header or a footer.
#[derive(Debug, Clone)]
pub struct Story {
    /// `body`, or the part's path for headers and footers.
    pub id: String,
    pub part: String,
    pub kind: Kind,
    /// The part's text before the first block and after the last.
    pub prefix: String,
    pub suffix: String,
    pub blocks: Vec<Block>,
    /// The body's final section properties.
    pub sect: Option<Props>,
    pub rels: Vec<Rel>,
    /// The part as read, to compare with on export.
    pub original: String,
    pub dirty: bool,
}

/// An image added in the editor, written as a new part on export.
#[derive(Debug, Clone)]
pub struct Media {
    /// The relationship id the image's XML uses.
    pub rid: String,
    pub story: String,
    pub ext: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct Doc {
    /// The main namespace's prefix (`w`).
    pub w: String,
    pub main: String,
    pub stories: Vec<Story>,
    pub styles: Styles,
    pub numbering: Numbering,
    pub numbering_part: Option<String>,
    pub media: Vec<Media>,
    pub next: u64,
    /// Revision per top-level block id, for the view.
    pub revs: HashMap<Id, u64>,
    pub rev: u64,
    /// Per paragraph, what the view derived from its neighbours last time.
    pub derived: HashMap<Id, String>,
    pub sect_dirty: bool,
    /// Where blocks removed by operations were (their enclosing ids, innermost
    /// first), so a rebase can still tell what a late edit was inside.
    pub gone: HashMap<Id, Vec<Id>>,
    /// This copy's share of the id space while co-editing (0 when alone), so
    /// copies editing at once never mint the same block id (`set_site`).
    pub site: u32,
}

/// Largest file we open; matches the embedding protocol's limit.
pub const MAX_FILE: usize = 25 * 1024 * 1024;

pub const IMAGE_TYPES: &[(&str, &str)] = &[("png", "image/png"), ("jpg", "image/jpeg"), ("jpeg", "image/jpeg"), ("gif", "image/gif"), ("bmp", "image/bmp"), ("webp", "image/webp")];

fn read_text(zip: &Zip, part: &str) -> Result<String, String> {
    String::from_utf8(zip.read(part)?).map_err(|_| format!("{part} isn't UTF-8"))
}

fn read_rels(zip: &Zip, part: &str) -> Result<Vec<Rel>, String> {
    let rp = rels_path(part);
    if !zip.has(&rp) {
        return Ok(Vec::new());
    }
    rels(part, &read_text(zip, &rp)?)
}

/// Body or header/footer XML split around its blocks.
fn read_story(id: &str, part: &str, kind: Kind, src: String, rels: Vec<Rel>, next: &mut u64) -> Result<(Story, String), String> {
    let root = parse(&src)?;
    let w = xml::prefix(&root.name).to_string();
    let holder = if kind == Kind::Body { root.child("body").ok_or("the document has no body")? } else { &root };
    let mut children: Vec<_> = holder.children.clone();
    let mut sect = None;
    if kind == Kind::Body && children.last().is_some_and(|c| c.is("sectPr")) {
        let s = children.pop().expect("checked");
        sect = Some(Props::parse(&src, &s));
    }
    let mut ids = Ids { given: Default::default(), next };
    let blocks = parse_blocks(&src, &children, &mut ids);
    let (prefix, suffix) = if holder.empty() {
        let open = holder.open(&src);
        (format!("{}{}>", &src[..holder.start], open.trim_end_matches('>').trim_end_matches('/').trim_end()), format!("</{}>{}", holder.name, &src[holder.end..]))
    } else {
        (src[..holder.open_end].to_string(), src[holder.close_start..].to_string())
    };
    let story = Story { id: id.to_string(), part: part.to_string(), kind, prefix, suffix, blocks, sect, rels, original: src, dirty: false };
    Ok((story, w))
}

impl Doc {
    pub fn open(bytes: &[u8]) -> Result<Doc, String> {
        if bytes.len() > MAX_FILE {
            return Err("the file is larger than 25 MB".into());
        }
        let zip = Zip::open(bytes)?;
        let pkg = rels("", &read_text(&zip, "_rels/.rels")?)?;
        let main = pkg.iter().find(|r| r.is("officeDocument") && !r.external).ok_or("this isn't a word-processing document")?.target.clone();
        let main_rels = read_rels(&zip, &main)?;
        let mut next = 0;
        let (body, w) = read_story("body", &main, Kind::Body, read_text(&zip, &main)?, main_rels.clone(), &mut next)?;
        let find = |kind: &str| main_rels.iter().find(|r| r.is(kind) && !r.external && zip.has(&r.target)).map(|r| r.target.clone());
        let mut styles = match find("styles") {
            Some(p) => Styles::parse(&read_text(&zip, &p)?)?,
            None => Styles::default(),
        };
        if let Some(p) = find("theme") {
            styles.theme = Theme::parse(&read_text(&zip, &p)?);
        }
        let numbering_part = find("numbering");
        let numbering = match &numbering_part {
            Some(p) => Numbering::parse(&read_text(&zip, p)?)?,
            None => Numbering::default(),
        };
        let mut stories = vec![body];
        for r in &main_rels {
            let kind = if r.is("header") { Kind::Header } else if r.is("footer") { Kind::Footer } else { continue };
            if r.external || !zip.has(&r.target) || stories.iter().any(|s| s.part == r.target) {
                continue;
            }
            let part_rels = read_rels(&zip, &r.target)?;
            let (s, _) = read_story(&r.target, &r.target, kind, read_text(&zip, &r.target)?, part_rels, &mut next)?;
            stories.push(s);
        }
        let mut doc = Doc { w, main, stories, styles, numbering, numbering_part, media: Vec::new(), next, revs: HashMap::new(), rev: 0, derived: HashMap::new(), sect_dirty: false, gone: HashMap::new(), site: 0 };
        for s in 0..doc.stories.len() {
            for b in 0..doc.stories[s].blocks.len() {
                let id = doc.stories[s].blocks[b].id().to_string();
                doc.revs.insert(id, 0);
            }
        }
        Ok(doc)
    }

    pub fn story(&self, id: &str) -> Option<&Story> {
        self.stories.iter().find(|s| s.id == id)
    }

    pub fn story_mut(&mut self, id: &str) -> Option<&mut Story> {
        self.stories.iter_mut().find(|s| s.id == id)
    }

    /// The header or footer part a relationship id in the body names.
    pub fn story_for_rel(&self, rid: &str) -> Option<&str> {
        let rel = self.stories[0].rels.iter().find(|r| r.id == rid)?;
        self.story(&rel.target).map(|s| s.id.as_str())
    }

    /// Whether anything needs writing.
    pub fn changed(&self) -> bool {
        self.stories.iter().any(|s| s.dirty) || !self.numbering.added.is_empty() || self.sect_dirty
    }

    /// Write the document over its source file.
    pub fn export(&self, src: &[u8]) -> Result<Vec<u8>, String> {
        if !self.changed() {
            return Ok(src.to_vec());
        }
        let zip = Zip::open(src)?;
        let mut pkg = PackageEdit::new(&zip);
        let mut texts: Vec<(String, String)> = Vec::new();
        for s in &self.stories {
            if s.dirty || (s.kind == Kind::Body && self.sect_dirty) {
                let xml = s.xml(&self.w);
                if xml != s.original && !s.same_as_read(&self.w) {
                    texts.push((s.part.clone(), xml));
                }
            }
        }
        for m in &self.media {
            let Some(story) = self.story(&m.story) else { continue };
            // Images inserted and then deleted again aren't written.
            let used = texts.iter().find(|(p, _)| *p == story.part).is_some_and(|(_, x)| x.contains(&format!("\"{}\"", m.rid)));
            if !used {
                continue;
            }
            let ctype = IMAGE_TYPES.iter().find(|(e, _)| *e == m.ext).map_or("application/octet-stream", |(_, t)| t);
            let path = pkg.free_name(&format!("word/media/image{{}}.{}", m.ext));
            pkg.add(&path, ctype, m.bytes.clone())?;
            pkg.relate_as(&story.part, &m.rid, "/image", &path)?;
        }
        if !self.numbering.added.is_empty() {
            self.write_numbering(&mut pkg)?;
        }
        for (part, xml) in texts {
            pkg.replace(&part, xml.into_bytes());
        }
        if pkg.is_empty() {
            return Ok(src.to_vec());
        }
        pkg.finish()
    }

    fn write_numbering(&self, pkg: &mut PackageEdit) -> Result<(), String> {
        let w = &self.w;
        let abs: String = self.numbering.added.iter().filter_map(|(a, _, _)| a.as_ref().map(|(_, x)| x.as_str())).collect();
        let nums: String = self.numbering.added.iter().map(|(_, _, x)| x.as_str()).collect();
        match &self.numbering_part {
            Some(part) => {
                let text = String::from_utf8(pkg.read(part)?).map_err(|_| "numbering isn't UTF-8")?;
                let root = parse(&text)?;
                // Every abstractNum must come before the first num (the schema's order).
                let at = root.children.iter().find(|c| c.is("num") || c.is("numIdMacAtCleanup")).map_or(root.close_start, |c| c.start);
                let text = xml::splice(&text, vec![(at, at, abs)]);
                let text = xml::insert_before_close(&text, "numbering", &nums)?;
                pkg.replace(part, text.into_bytes());
            }
            None => {
                let ns = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
                let text = format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<{w}:numbering xmlns:{w}=\"{ns}\">{abs}{nums}</{w}:numbering>");
                let path = pkg.free_name("word/numbering{}.xml").replace("numbering1.xml", "numbering.xml");
                pkg.add(&path, "application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml", text.into_bytes())?;
                pkg.relate(&self.main, "/numbering", &path)?;
            }
        }
        Ok(())
    }

    /// A fresh id of a kind (`p`, `t`, `c`…).
    pub fn fresh(&mut self, kind: char) -> Id {
        self.next += 1;
        format!("{kind}{}", self.next)
    }

    /// Mint new ids from a range of their own (the high 32 bits), carrying on
    /// after any this site made earlier. Ids are a letter and a number.
    pub fn set_site(&mut self, site: u32) {
        self.site = site;
        if site == 0 {
            return;
        }
        let base = (site as u64) << 32;
        let mut ids = Vec::new();
        for s in &self.stories {
            ids.push(s.id.clone());
            for b in &s.blocks {
                b.ids(&mut ids);
            }
        }
        let mine = ids.iter().filter_map(|i| i.get(1..)?.parse::<u64>().ok()).filter(|n| n >> 32 == site as u64).max();
        self.next = mine.unwrap_or(base).max(base);
    }

    /// Every paragraph of a story in document order, cells and content controls included.
    pub fn paras<'a>(blocks: &'a [Block], out: &mut Vec<&'a Para>) {
        for b in blocks {
            match b {
                Block::P(p) => out.push(p),
                Block::T(t) => {
                    for r in &t.rows {
                        for c in &r.cells {
                            Doc::paras(&c.blocks, out);
                        }
                    }
                }
                Block::B(x) => Doc::paras(&x.blocks, out),
                Block::X(_) => {}
            }
        }
    }

    /// Bytes of an image part for display: a part in the source with an
    /// image extension, or an image added in the editor.
    pub fn image(&self, src: &[u8], story: &str, rid: &str) -> Option<(Vec<u8>, &'static str)> {
        if let Some(m) = self.media.iter().find(|m| m.rid == rid && m.story == story) {
            let t = IMAGE_TYPES.iter().find(|(e, _)| *e == m.ext)?.1;
            return Some((m.bytes.clone(), t));
        }
        let s = self.story(story)?;
        let rel = s.rels.iter().find(|r| r.id == rid && !r.external)?;
        let ext = rel.target.rsplit('.').next()?.to_ascii_lowercase();
        let t = IMAGE_TYPES.iter().find(|(e, _)| *e == ext)?.1;
        let zip = Zip::open(src).ok()?;
        Some((zip.read(&rel.target).ok()?, t))
    }

    /// A hyperlink's external target, for paragraphs in `story`.
    pub fn link_target(&self, story: &str, rid: &str) -> Option<&str> {
        let s = self.story(story)?;
        s.rels.iter().find(|r| r.id == rid && r.external).map(|r| r.target.as_str())
    }
}

impl Story {
    /// The story written entirely from its model, ignoring the XML it was read from.
    fn model_xml(&self, w: &str) -> String {
        let mut s = self.clone();
        s.blocks.iter_mut().for_each(Block::forget_xml);
        s.xml(w)
    }

    /// Whether the story holds what it was read with, edits since undone: its
    /// model writes the same XML as the original's model does. Writing it
    /// would change only how the XML is spelled, so export keeps the original.
    fn same_as_read(&self, w: &str) -> bool {
        let mut next = 0;
        match read_story(&self.id, &self.part, self.kind, self.original.clone(), self.rels.clone(), &mut next) {
            Ok((read, _)) => read.model_xml(w) == self.model_xml(w),
            Err(_) => false,
        }
    }

    pub fn xml(&self, w: &str) -> String {
        let mut s = self.prefix.clone();
        for b in &self.blocks {
            s.push_str(&b.xml(w));
        }
        if let Some(p) = &self.sect {
            s.push_str(&p.xml());
        }
        s.push_str(&self.suffix);
        s
    }
}

// ---- A blank document ------------------------------------------------------------

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn style(id: &str, name: &str, body: &str) -> String {
    format!(r#"<w:style w:type="paragraph" w:styleId="{id}"><w:name w:val="{name}"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/>{body}</w:style>"#)
}

/// A blank document: Letter-size page, one-inch margins, and the usual styles.
pub fn template() -> Vec<u8> {
    let heading = |n: u32, size: u32, color: &str| style(&format!("Heading{n}"), &format!("heading {n}"), &format!(r#"<w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before="{}" w:after="80"/><w:outlineLvl w:val="{}"/></w:pPr><w:rPr><w:rFonts w:asciiTheme="majorHAnsi" w:hAnsiTheme="majorHAnsi"/><w:color w:val="{color}"/><w:sz w:val="{size}"/></w:rPr>"#, if n == 1 { 360 } else { 160 }, n - 1));
    let styles = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="{W}"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:asciiTheme="minorHAnsi" w:hAnsiTheme="minorHAnsi" w:eastAsiaTheme="minorHAnsi" w:cstheme="minorBidi"/><w:sz w:val="22"/><w:szCs w:val="22"/><w:lang w:val="en-US"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="160" w:line="259" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>{}{}{}{}{}{}<w:style w:type="character" w:default="1" w:styleId="DefaultParagraphFont"><w:name w:val="Default Paragraph Font"/><w:uiPriority w:val="1"/><w:semiHidden/></w:style><w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/><w:rPr><w:color w:val="0563C1"/><w:u w:val="single"/></w:rPr></w:style><w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/><w:semiHidden/><w:tblPr><w:tblInd w:w="0" w:type="dxa"/><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="108" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="108" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style><w:style w:type="table" w:styleId="TableGrid"><w:name w:val="Table Grid"/><w:basedOn w:val="TableNormal"/><w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr><w:tblPr><w:tblBorders><w:top w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:left w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:bottom w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:right w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:insideH w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:insideV w:val="single" w:sz="4" w:space="0" w:color="auto"/></w:tblBorders></w:tblPr></w:style></w:styles>"#,
        style("Title", "Title", r#"<w:pPr><w:spacing w:after="80" w:line="240" w:lineRule="auto"/><w:contextualSpacing/></w:pPr><w:rPr><w:rFonts w:asciiTheme="majorHAnsi" w:hAnsiTheme="majorHAnsi"/><w:sz w:val="56"/></w:rPr>"#),
        heading(1, 40, "2F5496"),
        heading(2, 32, "2F5496"),
        heading(3, 28, "1F3763"),
        style("Quote", "Quote", r#"<w:pPr><w:spacing w:before="160"/><w:ind w:left="864" w:right="864"/><w:jc w:val="center"/></w:pPr><w:rPr><w:i/><w:color w:val="404040"/></w:rPr>"#),
        style("ListParagraph", "List Paragraph", r#"<w:pPr><w:ind w:left="720"/><w:contextualSpacing/></w:pPr>"#),
    );
    let theme = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Office Theme"><a:themeElements><a:clrScheme name="Office"><a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1><a:lt1><a:sysClr val="window" lastClr="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="44546A"/></a:dk2><a:lt2><a:srgbClr val="E7E6E6"/></a:lt2><a:accent1><a:srgbClr val="4472C4"/></a:accent1><a:accent2><a:srgbClr val="ED7D31"/></a:accent2><a:accent3><a:srgbClr val="A5A5A5"/></a:accent3><a:accent4><a:srgbClr val="FFC000"/></a:accent4><a:accent5><a:srgbClr val="5B9BD5"/></a:accent5><a:accent6><a:srgbClr val="70AD47"/></a:accent6><a:hlink><a:srgbClr val="0563C1"/></a:hlink><a:folHlink><a:srgbClr val="954F72"/></a:folHlink></a:clrScheme><a:fontScheme name="Office"><a:majorFont><a:latin typeface="Calibri Light"/><a:ea typeface=""/><a:cs typeface=""/></a:majorFont><a:minorFont><a:latin typeface="Calibri"/><a:ea typeface=""/><a:cs typeface=""/></a:minorFont></a:fontScheme><a:fmtScheme name="Office"><a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:fillStyleLst><a:lnStyleLst><a:ln w="6350"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln><a:ln w="12700"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln><a:ln w="19050"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln></a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>"#;
    let mut z = ZipWriter::new();
    z.add("[Content_Types].xml", br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"/><Override PartName="/word/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/></Types>"#);
    z.add("_rels/.rels", format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{R}/officeDocument" Target="word/document.xml"/></Relationships>"#).as_bytes());
    z.add("word/_rels/document.xml.rels", format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{R}/styles" Target="styles.xml"/><Relationship Id="rId2" Type="{R}/settings" Target="settings.xml"/><Relationship Id="rId3" Type="{R}/theme" Target="theme/theme1.xml"/></Relationships>"#).as_bytes());
    z.add("word/document.xml", format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="{W}" xmlns:r="{R}"><w:body><w:p/><w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/><w:cols w:space="720"/><w:docGrid w:linePitch="360"/></w:sectPr></w:body></w:document>"#).as_bytes());
    z.add("word/styles.xml", styles.as_bytes());
    z.add("word/settings.xml", format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:settings xmlns:w="{W}"><w:defaultTabStop w:val="720"/><w:characterSpacingControl w:val="doNotCompress"/><w:compat><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/></w:compat></w:settings>"#).as_bytes());
    z.add("word/theme/theme1.xml", theme.as_bytes());
    z.finish()
}
