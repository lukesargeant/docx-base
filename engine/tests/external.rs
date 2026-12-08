//! Opt-in: run every `.docx` in a folder through the engine and report what
//! happened to each, without stopping at the first problem.
//!
//!     DOCX_BASE_FILES=<folder> cargo test --release --test external -- --ignored --nocapture
//!
//! Each file must either be refused with an error or: open, show, export
//! unedited byte-identical, keep an edit through export and reopening, and
//! export byte-identical again once the edit is undone. A panic or a file
//! taking longer than `LIMIT` fails the run, as does any other problem; a
//! refusal doesn't (real-world collections include deliberately broken files).
//! With `DOCX_BASE_EXPORT_DIR` set, files that change on save are written
//! there (named by input size) for comparing with the original.

mod common;
use common::*;
use docx_base_engine::docx::Doc;
use docx_base_engine::json::Json;
use std::sync::mpsc;
use std::time::{Duration, Instant};

const VAR: &str = "DOCX_BASE_FILES";
const EXPORT_VAR: &str = "DOCX_BASE_EXPORT_DIR";
const EXT: &str = "docx";
const LIMIT: Duration = Duration::from_secs(60);
const MARK: &str = "·";

/// What happened to one file: `Ok(note)` or `Err((outcome, detail))`.
type Checked = Result<String, (&'static str, String)>;

fn check(src: &[u8]) -> Checked {
    let mut doc = Doc::open(src).map_err(|e| ("refused", e))?;
    Json::parse(&doc.view(0)).map_err(|e| ("bad-view", e))?;
    let out = doc.export(src).map_err(|e| ("export-error", e))?;
    if out != src {
        keep(src, &out);
        return Err(("changed-on-save", format!("{} bytes in, {} out", src.len(), out.len())));
    }
    let Some(id) = doc.para_order(0).into_iter().next() else { return Ok("no paragraphs".into()) };
    let len = doc.para(&id).unwrap().len();
    let insert = format!(r#"{{"cmd":"insert","from":{0},"to":{0},"text":"{MARK}"}}"#, pos(&id, len));
    let done = doc.command(&Json::parse(&insert).unwrap()).map_err(|e| ("edit-refused", e))?;
    let edited = doc.export(src).map_err(|e| ("edit-lost", format!("export: {e}")))?;
    let mut back = Doc::open(&edited).map_err(|e| ("edit-lost", format!("reopen: {e}")))?;
    back.view(0);
    let first = back.para_order(0).into_iter().next().and_then(|id| back.para(&id).map(|p| p.text()));
    if !first.is_some_and(|t| t.ends_with(MARK)) {
        return Err(("edit-lost", "first paragraph lost the edit".into()));
    }
    doc.apply_all(&done.undo).map_err(|e| ("undo-failed", e))?;
    let undone = doc.export(src).map_err(|e| ("undo-failed", e))?;
    if undone != src {
        keep(src, &undone);
        return Err(("changed-after-undo", format!("{} bytes in, {} out", src.len(), undone.len())));
    }
    Ok(String::new())
}

#[test]
#[ignore]
fn files_in_a_folder() {
    let dir = std::env::var(VAR).unwrap_or_else(|_| panic!("set {VAR} to a folder of .{EXT} files"));
    let mut paths: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|x| x.to_str()).is_some_and(|x| x.eq_ignore_ascii_case(EXT)))
        .collect();
    paths.sort();
    // Panics are reported per file below; the default hook would print each one twice.
    std::panic::set_hook(Box::new(|_| {}));
    let mut outcomes: std::collections::BTreeMap<&str, usize> = Default::default();
    let mut bad = 0;
    for path in &paths {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let src = std::fs::read(path).unwrap();
        let (tx, rx) = mpsc::channel();
        let started = Instant::now();
        let worker = std::thread::spawn(move || {
            let r = std::panic::catch_unwind(|| check(&src)).unwrap_or_else(|p| {
                let msg = p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()));
                Err(("panic", msg.unwrap_or_default()))
            });
            let _ = tx.send(r);
        });
        let r = rx.recv_timeout(LIMIT).unwrap_or(Err(("hang", format!("over {}s", LIMIT.as_secs()))));
        if !matches!(r, Err(("hang", _))) {
            let _ = worker.join();
        }
        let ms = started.elapsed().as_millis();
        let (outcome, detail) = match r {
            Ok(note) => ("ok", note),
            Err(e) => e,
        };
        *outcomes.entry(outcome).or_default() += 1;
        if outcome != "ok" && outcome != "refused" {
            bad += 1;
        }
        let detail: String = detail.chars().take(160).collect();
        println!("{outcome:16} {ms:>6}ms  {name}  {detail}");
    }
    let _ = std::panic::take_hook();
    println!("\n{} files: {outcomes:?}", paths.len());
    assert_eq!(bad, 0, "{bad} files had problems other than being refused");
}

/// With `<VAR>`'s sibling `*_EXPORT_DIR` set, keep a file that changed on save for comparing.
fn keep(src: &[u8], out: &[u8]) {
    if let Ok(dir) = std::env::var(EXPORT_VAR) {
        let _ = std::fs::write(std::path::Path::new(&dir).join(format!("{}.{EXT}", src.len())), out);
    }
}
