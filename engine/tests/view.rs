//! What import finds and the view shows: styles resolved, list labels,
//! tables, images, headers and footers, sections, links.

mod common;
use common::*;
use docx_base_engine::docx::Doc;
use docx_base_engine::json::Json;

fn para<'a>(v: &'a Json, id: &str) -> &'a Json {
    v.get("blocks").unwrap().get(id).unwrap_or_else(|| panic!("no block {id}"))
}

#[test]
fn styles_resolve_through_the_theme_and_chain() {
    let mut doc = Doc::open(&fixture("rich.docx")).unwrap();
    let v = view(&mut doc);
    let title = para(&v, &find(&doc, "Quarterly"));
    assert_eq!(title.s("s").unwrap(), "Title");
    let run = &title.a("runs").unwrap()[0];
    assert_eq!(run.s("f").unwrap(), "Aptos Display");
    assert_eq!(run.get("sz").unwrap().num(), Some(28.0));
    let h1 = para(&v, &find(&doc, "Introduction"));
    let r = &h1.a("runs").unwrap()[0];
    assert_eq!(r.s("c").unwrap(), "156082", "theme colour accent1");
    assert_eq!(h1.get("kn").unwrap().num(), Some(1.0));
    // Spacing before: 360 twips is 24 px.
    assert_eq!(h1.get("sb").unwrap().num(), Some(24.0));
    let body = para(&v, &find(&doc, "tomatoes grew"));
    let runs = body.a("runs").unwrap();
    assert_eq!(runs[0].s("f").unwrap(), "Aptos");
    assert_eq!(runs[0].get("sz").unwrap().num(), Some(12.0));
    assert!(runs.iter().any(|r| r.s("t") == Ok("remarkably") && r.get("b").is_some()));
    assert!(runs.iter().any(|r| r.s("t") == Ok("rain") && r.s("c") == Ok("C00000") && r.s("u") == Ok("single")));
    let link = runs.iter().find(|r| r.s("t") == Ok("the seed catalogue")).unwrap();
    assert_eq!(link.s("a").unwrap(), "https://example.com/seeds?kind=tomato&page=2");
    assert_eq!(link.s("c").unwrap(), "467886");
    let hl = para(&v, &find(&doc, "highlighted"));
    assert_eq!(hl.s("jc").unwrap(), "center");
    assert_eq!(hl.a("runs").unwrap()[0].s("hl").unwrap(), "FFFF00");
}

#[test]
fn lists_get_labels_in_order() {
    let mut doc = Doc::open(&fixture("rich.docx")).unwrap();
    let v = view(&mut doc);
    let label = |t: &str| para(&v, &find(&doc, t)).get("lbl").map(|l| l.s("t").unwrap().to_string());
    assert_eq!(label("Tomatoes").as_deref(), Some("•"));
    assert_eq!(label("Cherry").as_deref(), Some("o"));
    assert_eq!(label("Water daily").as_deref(), Some("1."));
    assert_eq!(label("Weed weekly").as_deref(), Some("2."));
    assert_eq!(label("Check slugs").as_deref(), Some("a)"));
    assert_eq!(label("Harvest").as_deref(), Some("3."));
    assert_eq!(label("Introduction"), None);
    // The list's indent comes from its level: 720 left, 360 hanging.
    let p = para(&v, &find(&doc, "Water daily"));
    assert_eq!(p.get("l").unwrap().num(), Some(48.0));
    assert_eq!(p.get("fi").unwrap().num(), Some(-24.0));
}

#[test]
fn tables_images_and_breaks() {
    let mut doc = Doc::open(&fixture("rich.docx")).unwrap();
    let v = view(&mut doc);
    let order = v.get("stories").unwrap().get("body").unwrap().a("order").unwrap();
    let table = order.iter().map(|o| para(&v, o.arr().unwrap()[0].str().unwrap())).find(|b| b.s("t") == Ok("tbl")).unwrap();
    assert_eq!(table.a("cols").unwrap().len(), 3);
    let rows = table.a("rows").unwrap();
    assert_eq!(rows.len(), 3);
    let first = &rows[0].a("cells").unwrap()[0];
    assert_eq!(first.s("bg").unwrap(), "D9E2F3");
    assert_eq!(rows[2].a("cells").unwrap()[0].get("span").unwrap().num(), Some(2.0));
    assert!(table.get("bd").unwrap().get("h").is_some(), "Table Grid's inside borders");
    // Table Grid's paragraph spacing applies inside cells.
    let cell_para = &first.a("blocks").unwrap()[0];
    assert_eq!(cell_para.get("sa").unwrap().num(), Some(0.0));
    let img = para(&v, &find(&doc, "An image follows"));
    let atom = img.a("runs").unwrap().iter().find(|r| r.get("img").is_some()).unwrap();
    assert_eq!(atom.s("img").unwrap(), "rId21");
    assert_eq!(atom.get("w").unwrap().num(), Some(100.0));
    let src = fixture("rich.docx");
    let (bytes, mime) = doc.image(&src, "body", "rId21").unwrap();
    assert_eq!(mime, "image/png");
    assert!(bytes.starts_with(b"\x89PNG"));
    let brk = doc.para(&find(&doc, "Page two")).unwrap().text();
    assert!(brk.ends_with('\u{c}'));
    assert!(doc.para(&find(&doc, "Tabs")).unwrap().text().contains("Tabs\tand line\nbreaks"));
}

#[test]
fn sections_headers_and_footers() {
    let mut doc = Doc::open(&fixture("rich.docx")).unwrap();
    let v = view(&mut doc);
    let sections = v.a("sections").unwrap();
    assert_eq!(sections.len(), 2);
    assert_eq!(sections[0].get("w").unwrap().num(), Some(816.0));
    assert_eq!(sections[1].get("w").unwrap().num(), Some(1056.0));
    assert_eq!(sections[0].s("hdr").unwrap(), "word/header1.xml");
    assert_eq!(sections[1].s("ftr").unwrap(), "word/footer1.xml");
    let stories = v.get("stories").unwrap();
    let footer = stories.get("word/footer1.xml").unwrap();
    assert_eq!(footer.s("kind").unwrap(), "footer");
    let fid = footer.a("order").unwrap()[0].arr().unwrap()[0].str().unwrap().to_string();
    let runs = para(&v, &fid).a("runs").unwrap();
    assert!(runs.iter().any(|r| r.s("fld") == Ok("PAGE") && r.s("t") == Ok("1")), "the page number is marked live");
}

#[test]
fn the_view_sends_only_what_changed() {
    let mut doc = Doc::open(&fixture("rich.docx")).unwrap();
    let v = view(&mut doc);
    let rev = v.get("rev").unwrap().num().unwrap() as u64;
    let p = find(&doc, "Water daily");
    let next = find(&doc, "Harvest");
    // Taking "Water daily" out of the list renumbers the paragraphs after it.
    cmd(&mut doc, &format!(r#"{{"cmd":"para","from":{0},"to":{0},"set":{{"list":null}}}}"#, pos(&p, 0)));
    let v2 = Json::parse(&doc.view(rev)).unwrap();
    let blocks = v2.get("blocks").unwrap();
    assert!(blocks.get(&p).is_some());
    assert_eq!(blocks.get(&next).unwrap().get("lbl").unwrap().s("t").unwrap(), "2.");
    assert!(blocks.get(&find(&doc, "Introduction")).is_none());
}

#[test]
fn style_list_offers_quick_styles() {
    let mut doc = Doc::open(&fixture("rich.docx")).unwrap();
    let v = view(&mut doc);
    let names: Vec<&str> = v.a("styles").unwrap().iter().map(|s| s.arr().unwrap()[1].str().unwrap()).collect();
    assert!(names.contains(&"Normal") && names.contains(&"Heading 1") && names.contains(&"Title"));
    assert!(!names.contains(&"Header"), "unused, non-gallery styles stay out: {names:?}");
}
