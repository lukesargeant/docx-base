//! Co-editing: two people edit the same document at once, the session puts
//! one person's edits first, and every copy must end up the same. For each
//! seed, A and B make random edits from the same start; the session applies
//! B's then A's rebased over them, while A's copy applies its own then B's
//! rebased over them, and B's copy (whose edits came first) applies A's
//! rebased ones. All three must match.

mod common;
use common::*;
use docx_base_engine::docx::Doc;
use docx_base_engine::model::{Block, Inline};
use docx_base_engine::json::Json;
use docx_base_engine::ops::{list_to_json, Op};
use docx_base_engine::rebase::rebase;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn below(&mut self, n: usize) -> usize {
        if n == 0 { 0 } else { (self.next() % n as u64) as usize }
    }
}

/// The document as compared: its canonical form (runs merged wherever they
/// look the same, since where runs split can differ between copies while
/// nothing visible does), with bookmarks set aside. A
/// bookmark at a seam (where text was deleted, or paragraphs joined) can
/// land on either side of text typed there, depending on the order edits
/// arrive in; positions count characters and bookmarks take none. The
/// session's drift check repairs that (docs/collaboration.md).
fn state(doc: &Doc) -> String {
    let mut copy = Doc::open(&fixture("rich.docx")).unwrap();
    copy.apply_all(&doc.snapshot_ops()).unwrap();
    fn strip(blocks: &mut [Block]) {
        for b in blocks {
            match b {
                Block::P(p) => {
                    p.inl.retain(|i| !matches!(i, Inline::Mark(m) if m.xml.contains("<w:bookmark")));
                    p.raw = None;
                }
                Block::T(t) => {
                    t.raw = None;
                    for r in &mut t.rows {
                        for c in &mut r.cells {
                            strip(&mut c.blocks);
                        }
                    }
                }
                Block::B(x) => {
                    x.raw = None;
                    strip(&mut x.blocks);
                }
                _ => {}
            }
        }
    }
    for st in &mut copy.stories {
        strip(&mut st.blocks);
    }
    list_to_json(&copy.canonical_ops())
}

fn open(src: &[u8], site: u32) -> Doc {
    let mut d = Doc::open(src).unwrap();
    d.set_site(site);
    d
}

/// Every paragraph of the body, cells included, with its length.
fn paras(doc: &Doc) -> Vec<(String, usize)> {
    doc.para_order(0).into_iter().map(|p| {
        let n = doc.para(&p).map_or(0, |x| x.len());
        (p, n)
    }).collect()
}


/// One random editing command, as JSON.
fn random_command(doc: &Doc, rng: &mut Rng) -> String {
    let ps = paras(doc);
    let (p, n) = ps[rng.below(ps.len())].clone();
    let o = rng.below(n + 1);
    match rng.below(14) {
        0..=3 => {
            let words = ["x", "hello", " ", "ab", "Zz9", "é"];
            format!(r#"{{"cmd":"insert","from":{0},"to":{0},"text":"{1}"}}"#, pos(&p, o), words[rng.below(words.len())])
        }
        4 => format!(r#"{{"cmd":"insert","from":{0},"to":{0},"text":" "}}"#, pos(&p, o)),
        5 | 6 => {
            let e = o + rng.below(n - o + 1);
            format!(r#"{{"cmd":"delete","from":{},"to":{}}}"#, pos(&p, o), pos(&p, e))
        }
        7 => {
            // Across paragraphs: from here to somewhere in a later one.
            let i = ps.iter().position(|x| x.0 == p).unwrap();
            let k = (i + 1 + rng.below(3)).min(ps.len() - 1);
            let (q, m) = &ps[k];
            format!(r#"{{"cmd":"delete","from":{},"to":{}}}"#, pos(&p, o), pos(q, rng.below(m + 1)))
        }
        8 | 9 => {
            let e = o + rng.below(n - o + 1);
            let sets = [r#"{"b":true}"#, r#"{"i":true}"#, r#"{"b":null}"#, r#"{"color":"FF0000"}"#, r#"{"b":false,"sz":28}"#];
            format!(r#"{{"cmd":"format","from":{},"to":{},"set":{}}}"#, pos(&p, o), pos(&p, e), sets[rng.below(sets.len())])
        }
        10 => {
            let sets = [r#"{"jc":"center"}"#, r#"{"jc":null}"#, r#"{"style":"Heading1"}"#, r#"{"list":"bullet"}"#, r#"{"list":"number"}"#, r#"{"indent":1}"#];
            format!(r#"{{"cmd":"para","from":{0},"to":{0},"set":{1}}}"#, pos(&p, o), sets[rng.below(sets.len())])
        }
        11 => format!(r#"{{"cmd":"table","at":{},"rows":{},"cols":{}}}"#, pos(&p, o), 1 + rng.below(2), 1 + rng.below(2)),
        12 => {
            let acts = ["row_above", "row_below", "col_right", "del_row", "del_table"];
            format!(r#"{{"cmd":"table_edit","at":{},"act":"{}"}}"#, pos(&p, o), acts[rng.below(acts.len())])
        }
        _ => format!(r#"{{"cmd":"insert","from":{},"to":{},"text":"swap"}}"#, pos(&p, o), pos(&p, (o + 2).min(n))),
    }
}

/// A few random edits on `doc`; their operations, in order.
fn edits(doc: &mut Doc, rng: &mut Rng, count: usize) -> Vec<Op> {
    let mut ops = Vec::new();
    for _ in 0..count {
        let c = random_command(doc, rng);
        // Commands that don't apply here (a table edit outside a table) are skipped.
        if let Ok(done) = doc.command(&Json::parse(&c).unwrap()) {
            ops.extend(done.ops);
        }
    }
    ops
}

fn run(src: &[u8], seed: u64, count: usize) -> Result<(), String> {
    let mut rng = Rng(seed);
    let mut a = open(src, 1);
    let mut b = open(src, 2);
    let mut server = open(src, 0);
    let ours = edits(&mut a, &mut rng, count);
    let theirs = edits(&mut b, &mut rng, count);

    // The session: B's first, then A's rebased over them.
    server.apply_all(&theirs).map_err(|e| format!("server, theirs: {e}"))?;
    let (ours_late, _) = rebase(&server, &ours, &theirs).map_err(|e| format!("server rebase: {e}"))?;
    server.apply_all(&ours_late).map_err(|e| format!("server, ours rebased: {e}\n{}", list_to_json(&ours_late)))?;

    // A's copy: its own first, then B's rebased over them.
    let (_, theirs_late) = rebase(&a, &ours, &theirs).map_err(|e| format!("A rebase: {e}"))?;
    a.apply_all(&theirs_late).map_err(|e| format!("A, theirs rebased: {e}\n{}", list_to_json(&theirs_late)))?;

    // B's copy receives A's edits as the session ordered them.
    b.apply_all(&ours_late).map_err(|e| format!("B, ours rebased: {e}"))?;

    let s = state(&server);
    if state(&a) != s {
        if let Ok(dir) = std::env::var("DUMP") {
            std::fs::write(format!("{dir}/a.json"), state(&a)).unwrap();
            std::fs::write(format!("{dir}/server.json"), &s).unwrap();
        }
        if std::env::var("SHOW").is_ok() {
            let (x, y) = (state(&a), s.clone());
            let k = x.bytes().zip(y.bytes()).take_while(|(p, q)| p == q).count();
            eprintln!("A:      {}\nserver: {}", &x[k.saturating_sub(300)..(k + 300).min(x.len())], &y[k.saturating_sub(300)..(k + 300).min(y.len())]);
        }
        return Err(format!("A differs from the session\nours: {}\ntheirs: {}\nours': {}\ntheirs': {}", list_to_json(&ours), list_to_json(&theirs), list_to_json(&ours_late), list_to_json(&theirs_late)));
    }
    if state(&b) != s {
        return Err("B differs from the session".into());
    }
    Ok(())
}

#[test]
fn random_concurrent_edits_converge() {
    let src = fixture("rich.docx");
    let mut failures = Vec::new();
    let only: Option<u64> = std::env::var("SEED").ok().and_then(|s| s.parse().ok());
    for seed in 0..std::env::var("SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(600u64) {
        if only.is_some_and(|o| o != seed) {
            continue;
        }
        let count = 1 + (seed % std::env::var("MAXN").ok().and_then(|s| s.parse().ok()).unwrap_or(4u64)) as usize;
        if let Err(e) = run(&src, seed, count) {
            failures.push(format!("seed {seed} ({count} edits each): {e}"));
        }
    }
    if std::env::var("LIST").is_ok() {
        for f in &failures {
            eprintln!("{}", f.lines().next().unwrap_or(""));
        }
    }
    assert!(failures.is_empty(), "{} diverged; first:\n{}", failures.len(), failures[0]);
}

#[test]
fn typing_in_one_paragraph_at_once_keeps_both() {
    let src = fixture("rich.docx");
    let mut a = open(&src, 1);
    let mut b = open(&src, 2);
    let p = find(&a, "tomatoes grew");
    let ours = a.command(&Json::parse(&format!(r#"{{"cmd":"insert","from":{0},"to":{0},"text":"AAA"}}"#, pos(&p, 0))).unwrap()).unwrap().ops;
    let theirs = b.command(&Json::parse(&format!(r#"{{"cmd":"insert","from":{0},"to":{0},"text":" BBB"}}"#, pos(&p, 3))).unwrap()).unwrap().ops;
    let (_, late) = rebase(&a, &ours, &theirs).unwrap();
    a.apply_all(&late).unwrap();
    let order = a.para_order(0);
    let i = order.iter().position(|x| *x == p).unwrap();
    assert!(a.para(&order[i]).unwrap().text().starts_with("AAA"));
    assert!(a.para(&order[i + 1]).unwrap().text().starts_with("BBB"));
}
