//! Fidelity: unedited files come back byte for byte, and edits rewrite only
//! the parts they touch.

mod common;
use common::*;
use docx_base_engine::docx::{template, Doc};

#[test]
fn exporting_an_unedited_file_returns_it_unchanged() {
    for name in FIXTURES {
        let src = fixture(name);
        let mut doc = Doc::open(&src).unwrap();
        // Looking at it changes nothing either.
        doc.view(0);
        assert_eq!(doc.export(&src).unwrap(), src, "{name}");
    }
    let blank = template();
    assert_eq!(Doc::open(&blank).unwrap().export(&blank).unwrap(), blank);
}

#[test]
fn editing_then_undoing_returns_the_file_unchanged() {
    for name in FIXTURES {
        let src = fixture(name);
        let mut doc = Doc::open(&src).unwrap();
        let p = doc.para_order(0).last().unwrap().clone();
        let mut undo = Vec::new();
        for c in [
            format!(r#"{{"cmd":"insert","from":{0},"to":{0},"text":"Hello World"}}"#, pos(&p, 0)),
            format!(r#"{{"cmd":"format","from":{},"to":{},"set":{{"b":true,"color":"FF0000"}}}}"#, pos(&p, 0), pos(&p, 3)),
            format!(r#"{{"cmd":"para","from":{0},"to":{0},"set":{{"list":"bullet"}}}}"#, pos(&p, 0)),
        ] {
            let done = doc.command(&docx_base_engine::json::Json::parse(&c).unwrap()).unwrap();
            undo.push(done.undo);
        }
        assert_ne!(doc.export(&src).unwrap(), src);
        for u in undo.iter().rev() {
            doc.apply_all(u).unwrap();
        }
        assert_eq!(doc.export(&src).unwrap(), src, "{name}");
    }
}

#[test]
fn typing_rewrites_only_the_document_part() {
    let src = fixture("rich.docx");
    let mut doc = Doc::open(&src).unwrap();
    let p = find(&doc, "tomatoes grew");
    cmd(&mut doc, &format!(r#"{{"cmd":"insert","from":{0},"to":{0},"text":"Really: "}}"#, pos(&p, 0)));
    let out = doc.export(&src).unwrap();
    assert_eq!(changed_parts(&src, &out), vec!["word/document.xml"]);
    let before = part(&src, "word/document.xml");
    let after = part(&out, "word/document.xml");
    // Only that paragraph's XML changed: everything before and after it is the same text.
    let start = before.find("The tomatoes").unwrap();
    let para_start = before[..start].rfind("<w:p ").unwrap();
    assert_eq!(&before[..para_start], &after[..para_start]);
    let para_end = before[start..].find("</w:p>").unwrap() + start;
    let tail = &before[para_end..];
    assert!(after.ends_with(tail));
    // The untouched runs in it keep their exact XML.
    assert!(after.contains(r#"<w:r><w:rPr><w:b/><w:bCs/></w:rPr><w:t>remarkably</w:t></w:r>"#));
    assert!(after.contains(r#"<w:proofErr w:type="spellStart"/>"#));
    let doc2 = Doc::open(&out).unwrap();
    assert!(body(&doc2).iter().any(|(_, t)| t.starts_with("Really: The tomatoes")));
}

#[test]
fn editing_a_header_rewrites_only_the_header() {
    let src = fixture("rich.docx");
    let mut doc = Doc::open(&src).unwrap();
    let h = doc.para_order(doc.stories.iter().position(|s| s.id == "word/header1.xml").unwrap())[0].clone();
    cmd(&mut doc, &format!(r#"{{"cmd":"insert","from":{0},"to":{0},"text":"My "}}"#, pos(&h, 0)));
    let out = doc.export(&src).unwrap();
    assert_eq!(changed_parts(&src, &out), vec!["word/header1.xml"]);
    assert!(part(&out, "word/header1.xml").contains("<w:t>My Garden report</w:t>"));
}

#[test]
fn unsupported_content_survives_edits_around_it() {
    let src = fixture("unsupported.docx");
    let mut doc = Doc::open(&src).unwrap();
    let before = part(&src, "word/document.xml");
    // Edit every paragraph's end, where nothing unsupported is.
    for (id, t) in body(&doc) {
        let n = t.encode_utf16().count();
        cmd(&mut doc, &format!(r#"{{"cmd":"insert","from":{0},"to":{0},"text":" (edited)"}}"#, pos(&id, n)));
    }
    let out = doc.export(&src).unwrap();
    assert_eq!(changed_parts(&src, &out), vec!["word/document.xml"]);
    let after = part(&out, "word/document.xml");
    for kept in [
        r#"<w:ins w:id="1" w:author="Ana" w:date="2026-01-02T10:00:00Z"><w:r><w:t>inserted words</w:t></w:r></w:ins>"#,
        r#"<w:del w:id="2" w:author="Ana" w:date="2026-01-02T10:00:00Z"><w:r><w:delText>deleted words</w:delText></w:r></w:del>"#,
        r#"<w:commentRangeStart w:id="0"/>"#,
        r#"<w:footnoteReference w:id="1"/>"#,
        r#"<w:sdtPr><w:id w:val="-1234567"/>"#,
        r#"<wp:positionH relativeFrom="column"><wp:posOffset>3000000</wp:posOffset></wp:positionH>"#,
        r#"<w:fldSimple w:instr=" DATE \@ &quot;d MMMM yyyy&quot; ">"#,
    ] {
        assert!(before.contains(kept), "fixture lacks {kept}");
        assert!(after.contains(kept), "lost {kept}");
    }
    let doc2 = Doc::open(&out).unwrap();
    assert!(body(&doc2).iter().all(|(_, t)| t.ends_with(" (edited)")));
}

#[test]
fn files_with_other_names_and_prefixes_round_trip() {
    let src = fixture("renamed.docx");
    let mut doc = Doc::open(&src).unwrap();
    assert_eq!(doc.w, "x");
    let p = find(&doc, "Right and bold");
    cmd(&mut doc, &format!(r#"{{"cmd":"insert","from":{0},"to":{0},"text":"Still "}}"#, pos(&p, 0)));
    let out = doc.export(&src).unwrap();
    assert_eq!(changed_parts(&src, &out), vec!["content/main-text.xml"]);
    assert!(part(&out, "content/main-text.xml").contains("<x:r><x:rPr><x:b/></x:rPr><x:t>Still Right and bold.</x:t></x:r>"));
}

#[test]
fn files_spelled_differently_take_edits_and_undo_back_to_the_same_bytes() {
    // A byte order mark (the XML reader's positions skip it) and line breaks
    // between paragraphs, which writing from the model wouldn't reproduce.
    let src = with_parts(&with_byte_order_marks(&fixture("rich.docx")), |name, b| {
        if name == "word/document.xml" { String::from_utf8(b).unwrap().replace("<w:p ", "\n<w:p ").into_bytes() } else { b }
    });
    let mut doc = Doc::open(&src).unwrap();
    let p = doc.para_order(0)[0].clone();
    let done = doc.command(&docx_base_engine::json::Json::parse(&format!(r#"{{"cmd":"insert","from":{0},"to":{0},"text":"Hi "}}"#, pos(&p, 0))).unwrap()).unwrap();
    let edited = doc.export(&src).unwrap();
    let back = Doc::open(&edited).unwrap();
    assert!(back.para(&back.para_order(0)[0]).unwrap().text().starts_with("Hi "));
    doc.apply_all(&done.undo).unwrap();
    assert_eq!(doc.export(&src).unwrap(), src);
}

#[test]
fn typing_beside_an_empty_run_and_undoing_gives_back_the_same_bytes() {
    // An empty first paragraph holding one empty run, as some tools write it.
    let src = with_parts(&fixture("rich.docx"), |name, b| {
        if name != "word/document.xml" {
            return b;
        }
        let xml = String::from_utf8(b).unwrap();
        let at = xml.find("<w:body>").unwrap() + "<w:body>".len();
        format!("{}<w:p><w:r><w:rPr></w:rPr></w:r></w:p>{}", &xml[..at], &xml[at..]).into_bytes()
    });
    let mut doc = Doc::open(&src).unwrap();
    assert_eq!(doc.export(&src).unwrap(), src);
    let p = doc.para_order(0)[0].clone();
    let done = doc.command(&docx_base_engine::json::Json::parse(&format!(r#"{{"cmd":"insert","from":{0},"to":{0},"text":"Hi"}}"#, pos(&p, 0))).unwrap()).unwrap();
    let back = Doc::open(&doc.export(&src).unwrap()).unwrap();
    assert_eq!(back.para(&back.para_order(0)[0]).unwrap().text(), "Hi");
    doc.apply_all(&done.undo).unwrap();
    assert_eq!(doc.export(&src).unwrap(), src);
}
