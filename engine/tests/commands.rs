//! Editor commands, checked by exporting and reading the file back.

mod common;
use common::*;
use docx_base_engine::docx::{template, Doc};

fn reopen(doc: &Doc, src: &[u8]) -> Doc {
    Doc::open(&doc.export(src).unwrap()).unwrap()
}

#[test]
fn enter_splits_and_backspace_joins() {
    let src = fixture("rich.docx");
    let mut doc = Doc::open(&src).unwrap();
    let p = find(&doc, "tomatoes grew");
    let r = cmd(&mut doc, &format!(r#"{{"cmd":"insert","from":{0},"to":{0},"text":" "}}"#, pos(&p, 4)));
    let caret = r.get("caret").unwrap();
    let new = caret.s("p").unwrap().to_string();
    assert_eq!(doc.para(&p).unwrap().text(), "The ");
    assert!(doc.para(&new).unwrap().text().starts_with("tomatoes grew"));
    // Backspace at the start of the new paragraph: delete from the end of the previous one.
    cmd(&mut doc, &format!(r#"{{"cmd":"delete","from":{},"to":{}}}"#, pos(&p, 4), pos(&new, 0)));
    assert!(doc.para(&p).unwrap().text().starts_with("The tomatoes grew"));
    assert!(doc.para(&new).is_none());
    let d2 = reopen(&doc, &src);
    assert!(body(&d2).iter().any(|(_, t)| t.starts_with("The tomatoes grew remarkably")));
}

#[test]
fn enter_after_a_heading_starts_its_next_style() {
    let src = fixture("rich.docx");
    let mut doc = Doc::open(&src).unwrap();
    let h = find(&doc, "Introduction");
    let r = cmd(&mut doc, &format!(r#"{{"cmd":"insert","from":{0},"to":{0},"text":" Body"}}"#, pos(&h, 12)));
    let new = r.get("caret").unwrap().s("p").unwrap().to_string();
    assert_eq!(doc.para(&new).unwrap().style(), None, "Normal, the default, is written as no style");
    assert_eq!(doc.para(&new).unwrap().text(), "Body");
}

#[test]
fn deleting_across_paragraphs_removes_blocks_between() {
    let src = fixture("rich.docx");
    let mut doc = Doc::open(&src).unwrap();
    let a = find(&doc, "Bookmarked");
    let b = find(&doc, "Cherry");
    cmd(&mut doc, &format!(r#"{{"cmd":"delete","from":{},"to":{}}}"#, pos(&a, 10), pos(&b, 3)));
    let texts: Vec<String> = body(&doc).into_iter().map(|(_, t)| t).collect();
    assert!(texts.iter().any(|t| t == "Bookmarkedrry"), "{texts:?}");
    assert!(!texts.iter().any(|t| t == "Planted beds"));
    assert!(texts.iter().any(|t| t == "Beans"));
    let out = doc.export(&src).unwrap();
    // The bookmark's start and end survive.
    let x = part(&out, "word/document.xml");
    assert!(x.contains(r#"<w:bookmarkStart w:id="0" w:name="_Toc1"/>"#) && x.contains(r#"<w:bookmarkEnd w:id="0"/>"#));
}

#[test]
fn formatting_and_paragraph_settings_are_written() {
    let src = fixture("rich.docx");
    let mut doc = Doc::open(&src).unwrap();
    let p = find(&doc, "Wide pages");
    cmd(&mut doc, &format!(r#"{{"cmd":"format","from":{},"to":{},"set":{{"b":true,"i":true,"u":true,"sz":36,"color":"00AA00","font":"Georgia","hl":"cyan"}}}}"#, pos(&p, 0), pos(&p, 4)));
    cmd(&mut doc, &format!(r#"{{"cmd":"para","from":{0},"to":{0},"set":{{"jc":"right","style":"Heading2"}}}}"#, pos(&p, 0)));
    let out = doc.export(&src).unwrap();
    let x = part(&out, "word/document.xml");
    assert!(x.contains(r#"<w:rPr><w:rFonts w:ascii="Georgia" w:hAnsi="Georgia" w:cs="Georgia"/><w:b/><w:i/><w:color w:val="00AA00"/><w:sz w:val="36"/><w:szCs w:val="36"/><w:highlight w:val="cyan"/><w:u w:val="single"/></w:rPr><w:t>Wide</w:t>"#), "{x}");
    assert!(x.contains(r#"<w:pPr><w:pStyle w:val="Heading2"/><w:jc w:val="right"/></w:pPr>"#));
    let mut d2 = Doc::open(&out).unwrap();
    let v = view(&mut d2);
    let b = v.get("blocks").unwrap().get(&find(&d2, "Wide pages")).unwrap();
    let r = &b.a("runs").unwrap()[0];
    assert_eq!((r.s("f").unwrap(), r.get("sz").unwrap().num()), ("Georgia", Some(18.0)));
}

#[test]
fn lists_toggle_and_create_numbering() {
    // The blank template has no numbering part: making a list adds one.
    let src = template();
    let mut doc = Doc::open(&src).unwrap();
    let p = doc.para_order(0)[0].clone();
    let r = cmd(&mut doc, &format!(r#"{{"cmd":"insert","from":{0},"to":{0},"text":"One Two"}}"#, pos(&p, 0)));
    let second = r.get("caret").unwrap().s("p").unwrap().to_string();
    cmd(&mut doc, &format!(r#"{{"cmd":"para","from":{},"to":{},"set":{{"list":"number"}}}}"#, pos(&p, 0), pos(&second, 3)));
    let out = doc.export(&src).unwrap();
    let changed = changed_parts(&src, &out);
    assert!(changed.contains(&"word/numbering.xml".to_string()), "{changed:?}");
    assert!(part(&out, "word/_rels/document.xml.rels").contains("/numbering\" Target=\"numbering.xml\""));
    assert!(part(&out, "[Content_Types].xml").contains("/word/numbering.xml"));
    let mut d2 = Doc::open(&out).unwrap();
    let v = view(&mut d2);
    let label = |id: &str| v.get("blocks").unwrap().get(id).unwrap().get("lbl").unwrap().s("t").unwrap().to_string();
    assert_eq!(label(&find(&d2, "One")), "1.");
    assert_eq!(label(&find(&d2, "Two")), "2.");
    // Toggling the same kind again takes the list off.
    let (a, b) = (find(&d2, "One"), find(&d2, "Two"));
    cmd(&mut d2, &format!(r#"{{"cmd":"para","from":{},"to":{},"set":{{"list":"number"}}}}"#, pos(&a, 0), pos(&b, 0)));
    let v = view(&mut d2);
    assert!(v.get("blocks").unwrap().get(&a).unwrap().get("lbl").is_none());
}

#[test]
fn bullets_in_a_file_with_numbering_extend_it() {
    let src = fixture("rich.docx");
    let mut doc = Doc::open(&src).unwrap();
    let p = find(&doc, "Wide pages");
    cmd(&mut doc, &format!(r#"{{"cmd":"para","from":{0},"to":{0},"set":{{"list":"bullet"}}}}"#, pos(&p, 0)));
    cmd(&mut doc, &format!(r#"{{"cmd":"para","from":{0},"to":{0},"set":{{"indent":1}}}}"#, pos(&p, 0)));
    let out = doc.export(&src).unwrap();
    let n = part(&out, "word/numbering.xml");
    // New definitions go after the existing abstract ones and before the instances.
    let abs = n.find("docx-base-bullet").unwrap();
    assert!(abs < n.find("<w:num w:numId=\"1\"").unwrap());
    assert!(n.contains(r#"<w:num w:numId="4"><w:abstractNumId w:val="2"/></w:num></w:numbering>"#), "{n}");
    let mut d2 = Doc::open(&out).unwrap();
    let v = view(&mut d2);
    let l = v.get("blocks").unwrap().get(&find(&d2, "Wide pages")).unwrap().get("lbl").unwrap().s("t").unwrap().to_string();
    assert_eq!(l, "◦", "level 2 of the new bullet list");
}

#[test]
fn tables_insert_and_change_shape() {
    let src = fixture("rich.docx");
    let mut doc = Doc::open(&src).unwrap();
    let p = find(&doc, "Wide pages");
    let r = cmd(&mut doc, &format!(r#"{{"cmd":"table","at":{},"rows":2,"cols":3}}"#, pos(&p, 4)));
    let cell = r.get("caret").unwrap().s("p").unwrap().to_string();
    cmd(&mut doc, &format!(r#"{{"cmd":"insert","from":{0},"to":{0},"text":"A1"}}"#, pos(&cell, 0)));
    cmd(&mut doc, &format!(r#"{{"cmd":"table_edit","at":{},"act":"row_below"}}"#, pos(&cell, 0)));
    let r = cmd(&mut doc, &format!(r#"{{"cmd":"table_edit","at":{},"act":"col_right"}}"#, pos(&cell, 0)));
    let new_cell = r.get("caret").unwrap().s("p").unwrap().to_string();
    cmd(&mut doc, &format!(r#"{{"cmd":"insert","from":{0},"to":{0},"text":"B1"}}"#, pos(&new_cell, 0)));
    let mut d2 = reopen(&doc, &src);
    let v = view(&mut d2);
    let order = v.get("stories").unwrap().get("body").unwrap().a("order").unwrap();
    let blocks: Vec<_> = order.iter().map(|o| v.get("blocks").unwrap().get(o.arr().unwrap()[0].str().unwrap()).unwrap()).collect();
    let i = blocks.iter().position(|b| b.a("runs").ok().and_then(|r| r.first()).and_then(|r| r.s("t").ok()) == Some("Wide")).unwrap();
    let t = blocks[i + 1];
    assert_eq!(t.s("t").unwrap(), "tbl");
    assert_eq!(t.a("rows").unwrap().len(), 3);
    assert_eq!(t.a("cols").unwrap().len(), 4);
    let row0 = t.a("rows").unwrap()[0].a("cells").unwrap();
    let text = |c: &docx_base_engine::json::Json| c.a("blocks").unwrap()[0].a("runs").unwrap().first().map(|r| r.s("t").unwrap().to_string());
    assert_eq!(text(&row0[0]).as_deref(), Some("A1"));
    assert_eq!(text(&row0[1]).as_deref(), Some("B1"));
    assert_eq!(blocks[i + 2].a("runs").unwrap()[0].s("t").unwrap(), " pages for wide tables.");
    // Deleting the last row and columns takes the table away.
    let mut doc = d2;
    let c = find(&doc, "A1");
    cmd(&mut doc, &format!(r#"{{"cmd":"table_edit","at":{},"act":"del_table"}}"#, pos(&c, 0)));
    assert!(!body(&doc).iter().any(|(_, t)| t == "A1"));
}

#[test]
fn images_are_added_as_parts() {
    let src = template();
    let mut doc = Doc::open(&src).unwrap();
    let p = doc.para_order(0)[0].clone();
    let png = fixture_png();
    doc.media.push(docx_base_engine::docx::Media { rid: "rIdDocxBaseImg1".into(), story: "body".into(), ext: "png".into(), bytes: png.clone() });
    cmd(&mut doc, &format!(r#"{{"cmd":"image","at":{},"media":"rIdDocxBaseImg1","cx":952500,"cy":952500}}"#, pos(&p, 0)));
    let out = doc.export(&src).unwrap();
    assert!(part(&out, "word/_rels/document.xml.rels").contains(r#"Id="rIdDocxBaseImg1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/image1.png""#));
    assert!(part(&out, "[Content_Types].xml").contains(r#"PartName="/word/media/image1.png" ContentType="image/png""#));
    let d2 = Doc::open(&out).unwrap();
    let (bytes, _) = d2.image(&out, "body", "rIdDocxBaseImg1").unwrap();
    assert_eq!(bytes, png);
}

fn fixture_png() -> Vec<u8> {
    docx_base_engine::zip::Zip::open(&fixture("rich.docx")).unwrap().read("word/media/image1.png").unwrap()
}

#[test]
fn page_setup_changes_every_section() {
    let src = fixture("rich.docx");
    let mut doc = Doc::open(&src).unwrap();
    cmd(&mut doc, r#"{"cmd":"page","set":{"w":11906,"h":16838,"top":720,"left":720,"right":720,"bottom":720}}"#);
    let mut d2 = reopen(&doc, &src);
    let v = view(&mut d2);
    for s in v.a("sections").unwrap() {
        assert_eq!(s.get("w").unwrap().num(), Some(793.73));
        assert_eq!(s.get("ml").unwrap().num(), Some(48.0));
    }
}

#[test]
fn new_tables_fit_the_caret_section() {
    // rich.docx's first section is portrait (9360 twips of text), its last landscape.
    let src = fixture("rich.docx");
    let mut doc = Doc::open(&src).unwrap();
    let p = find(&doc, "Bookmarked");
    cmd(&mut doc, &format!(r#"{{"cmd":"table","at":{},"rows":1,"cols":4}}"#, pos(&p, 0)));
    let x = part(&doc.export(&src).unwrap(), "word/document.xml");
    assert!(x.contains(r#"<w:gridCol w:w="2340"/>"#), "a quarter of 9360");
}

#[test]
fn list_and_alignment_in_one_command_both_apply() {
    // Found opening an export in a desktop word processor: the list branch dropped the rest.
    let src = fixture("rich.docx");
    let mut doc = Doc::open(&src).unwrap();
    let p = find(&doc, "Wide pages");
    cmd(&mut doc, &format!(r#"{{"cmd":"para","from":{0},"to":{0},"set":{{"list":"bullet","jc":"center"}}}}"#, pos(&p, 0)));
    let pp = doc.para(&p).unwrap().ppr.clone().unwrap();
    assert_eq!(pp.val("jc"), Some("center"));
    assert!(pp.get("numPr").is_some());
}
