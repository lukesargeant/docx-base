//! Helpers shared by the integration tests.
#![allow(dead_code)]

use docx_base_engine::docx::Doc;
use docx_base_engine::json::Json;
use docx_base_engine::zip::Zip;

pub const FIXTURES: &[&str] = &["rich.docx", "unsupported.docx", "renamed.docx"];

pub fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).expect("fixture (run make_fixtures.py)")
}

pub fn view(doc: &mut Doc) -> Json {
    Json::parse(&doc.view(0)).expect("the view is JSON")
}

/// Run a command from JSON text.
pub fn cmd(doc: &mut Doc, text: &str) -> Json {
    let done = doc.command(&Json::parse(text).expect("command JSON")).expect("command runs");
    Json::parse(&done.json()).expect("result JSON")
}

/// Parts whose content differs between two packages (added and removed too).
pub fn changed_parts(a: &[u8], b: &[u8]) -> Vec<String> {
    let (za, zb) = (Zip::open(a).unwrap(), Zip::open(b).unwrap());
    let mut out = Vec::new();
    for n in &za.order {
        if !zb.has(n) || za.read(n).unwrap() != zb.read(n).unwrap() {
            out.push(n.clone());
        }
    }
    for n in &zb.order {
        if !za.has(n) {
            out.push(n.clone());
        }
    }
    out
}

pub fn part(bytes: &[u8], name: &str) -> String {
    String::from_utf8(Zip::open(bytes).unwrap().read(name).unwrap()).unwrap()
}

/// The paragraph ids of the body, in order, with their text.
pub fn body(doc: &Doc) -> Vec<(String, String)> {
    doc.para_order(0).into_iter().map(|id| {
        let t = doc.para(&id).unwrap().text();
        (id, t)
    }).collect()
}

pub fn find(doc: &Doc, text: &str) -> String {
    body(doc).into_iter().find(|(_, t)| t.contains(text)).unwrap_or_else(|| panic!("no paragraph with {text:?}")).0
}

pub fn pos(p: &str, o: usize) -> String {
    format!("{{\"p\":\"{p}\",\"o\":{o}}}")
}

/// `bytes` with some parts changed by `f(name, content)`.
pub fn with_parts(bytes: &[u8], f: impl Fn(&str, Vec<u8>) -> Vec<u8>) -> Vec<u8> {
    let z = Zip::open(bytes).unwrap();
    let mut w = docx_base_engine::zip::ZipWriter::new();
    for name in &z.order {
        w.add(name, &f(name, z.read(name).unwrap()));
    }
    w.finish()
}

/// XML parts with a byte order mark in front, as some tools write them.
pub fn with_byte_order_marks(bytes: &[u8]) -> Vec<u8> {
    with_parts(bytes, |name, b| if name.ends_with(".xml") { [&[0xEF, 0xBB, 0xBF][..], &b].concat() } else { b })
}
