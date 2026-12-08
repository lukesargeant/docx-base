//! Operations: JSON both ways, undo, determinism, and hostile input.

mod common;
use common::*;
use docx_base_engine::docx::Doc;
use docx_base_engine::json::Json;
use docx_base_engine::ops::{list_from_json, list_to_json};

/// A session of edits touching every operation kind.
fn session(doc: &mut Doc) -> Vec<String> {
    let a = find(doc, "tomatoes grew");
    let b = find(doc, "Water daily");
    let c = find(doc, "Wide pages");
    let mut cmds = vec![
        format!(r#"{{"cmd":"insert","from":{0},"to":{0},"text":"Hi there"}}"#, pos(&a, 3)),
        format!(r#"{{"cmd":"format","from":{},"to":{},"set":{{"i":true}}}}"#, pos(&b, 0), pos(&b, 5)),
        format!(r#"{{"cmd":"para","from":{0},"to":{0},"set":{{"list":"bullet"}}}}"#, pos(&c, 0)),
        format!(r#"{{"cmd":"table","at":{},"rows":2,"cols":2}}"#, pos(&c, 0)),
        r#"{"cmd":"page","set":{"w":11906,"h":16838}}"#.to_string(),
    ];
    let mut json = Vec::new();
    for c in cmds.drain(..) {
        let done = doc.command(&Json::parse(&c).unwrap()).unwrap();
        json.push(list_to_json(&done.ops));
    }
    json
}

#[test]
fn operations_replay_the_same_on_another_copy() {
    let src = fixture("rich.docx");
    let mut a = Doc::open(&src).unwrap();
    let ops = session(&mut a);
    let mut b = Doc::open(&src).unwrap();
    for o in &ops {
        b.apply_all(&list_from_json(o).unwrap()).unwrap();
    }
    assert_eq!(a.export(&src).unwrap(), b.export(&src).unwrap());
}

#[test]
fn json_round_trips_and_carries_a_version() {
    let src = fixture("rich.docx");
    let mut a = Doc::open(&src).unwrap();
    for o in session(&mut a) {
        let parsed = list_from_json(&o).unwrap();
        assert_eq!(list_to_json(&parsed), o);
        assert!(o.contains("\"v\":2"));
    }
    assert!(list_from_json(r#"[{"v":1,"op":"text","p":"p1","at":0,"ins":"x"}]"#).unwrap_err().contains("version 1"));
}

#[test]
fn undo_and_redo_alternate() {
    let src = fixture("rich.docx");
    let mut doc = Doc::open(&src).unwrap();
    let p = find(&doc, "Wide pages");
    let done = doc.command(&Json::parse(&format!(r#"{{"cmd":"insert","from":{0},"to":{0},"text":"Very  "}}"#, pos(&p, 0))).unwrap()).unwrap();
    let edited = doc.export(&src).unwrap();
    let redo = doc.apply_all(&done.undo).unwrap();
    assert_eq!(doc.export(&src).unwrap(), src);
    doc.apply_all(&redo).unwrap();
    assert_eq!(doc.export(&src).unwrap(), edited);
}

#[test]
fn bad_operations_are_refused_and_change_nothing() {
    let src = fixture("rich.docx");
    let mut doc = Doc::open(&src).unwrap();
    let p = find(&doc, "Wide pages");
    for bad in [
        format!(r#"[{{"v":1,"op":"text","p":"{p}","at":9999,"ins":"x"}}]"#),
        format!(r#"[{{"v":1,"op":"del","p":"{p}","at":0,"n":9999}}]"#),
        r#"[{"v":1,"op":"text","p":"nope","at":0,"ins":"x"}]"#.to_string(),
        r#"[{"v":1,"op":"blocks","in":"body","at":0,"del":0,"ins":[{"xml":"<w:p><w:r><w:t>unclosed","ids":[]}]}]"#.to_string(),
        format!(r#"[{{"v":1,"op":"put","id":"{p}","snap":{{"xml":"<w:p/><w:p/>","ids":["{p}"]}}}}]"#),
        format!(r#"[{{"v":1,"op":"put","id":"{p}","snap":{{"xml":"<w:p/>","ids":["other"]}}}}]"#),
        r#"[{"v":1,"op":"sect","xml":"<w:script/>"}]"#.to_string(),
        r#"[{"v":1,"op":"list","num":"1\"/><x","kind":"bullet"}]"#.to_string(),
        // A good operation followed by a bad one: the good one is undone.
        format!(r#"[{{"v":1,"op":"text","p":"{p}","at":0,"ins":"x"}},{{"v":1,"op":"text","p":"nope","at":0,"ins":"x"}}]"#),
    ] {
        let ops = list_from_json(&bad);
        if let Ok(ops) = ops {
            assert!(doc.apply_all(&ops).is_err(), "{bad}");
        }
        assert_eq!(doc.export(&src).unwrap(), src, "{bad}");
    }
}

#[test]
fn hostile_files_are_refused_not_crashed_on() {
    assert!(Doc::open(b"not a zip").is_err());
    assert!(Doc::open(&[0u8; 100]).is_err());
    let deep = format!("{}{}", "<w:p>".repeat(1000), "</w:p>".repeat(1000));
    assert!(docx_base_engine::xml::parse(&deep).is_err());
}

#[test]
fn text_from_files_never_becomes_markup_in_the_view() {
    let src = docx_base_engine::docx::template();
    let mut doc = Doc::open(&src).unwrap();
    let p = doc.para_order(0)[0].clone();
    cmd(&mut doc, &format!(r#"{{"cmd":"insert","from":{0},"to":{0},"text":"<img src=x onerror=alert(1)>\"quoted\""}}"#, pos(&p, 0)));
    let v = doc.view(0);
    // It's a JSON string; the browser sets it as text.
    let j = Json::parse(&v).unwrap();
    let t = j.get("blocks").unwrap().get(&p).unwrap().a("runs").unwrap()[0].s("t").unwrap().to_string();
    assert_eq!(t, "<img src=x onerror=alert(1)>\"quoted\"");
    let out = doc.export(&src).unwrap();
    assert!(part(&out, "word/document.xml").contains("&lt;img src=x onerror=alert(1)&gt;\"quoted\""));
}
