//! Opt-in: write edited exports for checking in a desktop word processor.
//!
//!     DOCX_BASE_EXPORT_DIR=<dir> cargo test --test word_check -- --ignored
//!
//! Open each file; one that needs repairing is a bug even if docx-base reads it back.

mod common;
use common::*;
use docx_base_engine::docx::{template, Doc, Media};

fn write(dir: &str, name: &str, doc: &Doc, src: &[u8]) {
    let out = doc.export(src).unwrap();
    Doc::open(&out).unwrap();
    std::fs::write(format!("{dir}/{name}"), out).unwrap();
}

#[test]
#[ignore]
fn write_exports() {
    let Ok(dir) = std::env::var("DOCX_BASE_EXPORT_DIR") else { return };
    std::fs::create_dir_all(&dir).unwrap();

    // Typing, splitting, formatting, a new bullet list and a header edit in a rich file.
    let src = fixture("rich.docx");
    let mut d = Doc::open(&src).unwrap();
    let p = find(&d, "tomatoes grew");
    cmd(&mut d, &format!(r#"{{"cmd":"insert","from":{0},"to":{0},"text":"Edited:  New paragraph. "}}"#, pos(&p, 0)));
    let w = find(&d, "Wide pages");
    cmd(&mut d, &format!(r#"{{"cmd":"format","from":{},"to":{},"set":{{"b":true,"color":"C00000","sz":32,"font":"Georgia","hl":"yellow"}}}}"#, pos(&w, 0), pos(&w, 10)));
    cmd(&mut d, &format!(r#"{{"cmd":"para","from":{0},"to":{0},"set":{{"list":"bullet","jc":"center"}}}}"#, pos(&w, 0)));
    let h = d.para_order(d.stories.iter().position(|s| s.id == "word/header1.xml").unwrap())[0].clone();
    cmd(&mut d, &format!(r#"{{"cmd":"insert","from":{0},"to":{0},"text":"Edited "}}"#, pos(&h, 0)));
    let a = find(&d, "Bookmarked");
    let b = find(&d, "Cherry");
    cmd(&mut d, &format!(r#"{{"cmd":"delete","from":{},"to":{}}}"#, pos(&a, 4), pos(&b, 2)));
    write(&dir, "1-rich-edited.docx", &d, &src);

    // Tables: insert, grow, shrink; page setup.
    let mut d = Doc::open(&src).unwrap();
    let p = find(&d, "Wide pages");
    let r = cmd(&mut d, &format!(r#"{{"cmd":"table","at":{},"rows":2,"cols":3}}"#, pos(&p, 4)));
    let c = r.get("caret").unwrap().s("p").unwrap().to_string();
    cmd(&mut d, &format!(r#"{{"cmd":"insert","from":{0},"to":{0},"text":"Cell"}}"#, pos(&c, 0)));
    cmd(&mut d, &format!(r#"{{"cmd":"table_edit","at":{},"act":"row_below"}}"#, pos(&c, 0)));
    cmd(&mut d, &format!(r#"{{"cmd":"table_edit","at":{},"act":"col_right"}}"#, pos(&c, 0)));
    let t = find(&d, "12 kg");
    cmd(&mut d, &format!(r#"{{"cmd":"table_edit","at":{},"act":"del_col"}}"#, pos(&t, 0)));
    cmd(&mut d, r#"{"cmd":"page","set":{"w":11906,"h":16838,"top":720,"right":720,"bottom":720,"left":720}}"#);
    write(&dir, "2-rich-tables-page.docx", &d, &src);

    // A blank document: text, a numbered list (adds numbering.xml), a picture (adds a media part).
    let blank = template();
    let mut d = Doc::open(&blank).unwrap();
    let p = d.para_order(0)[0].clone();
    let r = cmd(&mut d, &format!(r#"{{"cmd":"insert","from":{0},"to":{0},"text":"Title line First Second Picture: "}}"#, pos(&p, 0)));
    let last = r.get("caret").unwrap().s("p").unwrap().to_string();
    cmd(&mut d, &format!(r#"{{"cmd":"para","from":{0},"to":{0},"set":{{"style":"Heading1"}}}}"#, pos(&p, 0)));
    let f = find(&d, "First");
    let s = find(&d, "Second");
    cmd(&mut d, &format!(r#"{{"cmd":"para","from":{},"to":{},"set":{{"list":"number"}}}}"#, pos(&f, 0), pos(&s, 0)));
    let png = docx_base_engine::zip::Zip::open(&src).unwrap().read("word/media/image1.png").unwrap();
    d.media.push(Media { rid: "rIdDocxBaseImg1".into(), story: "body".into(), ext: "png".into(), bytes: png });
    cmd(&mut d, &format!(r#"{{"cmd":"image","at":{},"media":"rIdDocxBaseImg1","cx":952500,"cy":714375,"alt":"green"}}"#, pos(&last, 9)));
    write(&dir, "3-blank-list-picture.docx", &d, &blank);

    // Edits around content docx-base doesn't model.
    let src = fixture("unsupported.docx");
    let mut d = Doc::open(&src).unwrap();
    for (id, t) in body(&d) {
        let n = t.encode_utf16().count();
        cmd(&mut d, &format!(r#"{{"cmd":"insert","from":{0},"to":{0},"text":" (edited)"}}"#, pos(&id, n)));
    }
    write(&dir, "4-unsupported-edited.docx", &d, &src);

    // Unedited, as a control.
    std::fs::write(format!("{dir}/0-rich-unedited.docx"), fixture("rich.docx")).unwrap();
}
