//! Rebasing: moving one person's operations past someone else's that the
//! session ordered first, so every copy of a shared document ends up the
//! same (docs/collaboration.md). `rebase(doc, mine, theirs)` returns mine as
//! they apply after theirs, and theirs as they apply after mine:
//!
//! ```text
//! apply(theirs) then apply(mine')  ==  apply(mine) then apply(theirs')
//! ```
//!
//! Positions inside a paragraph shift past each other's text; a split moves
//! edits after it into the new paragraph and a join moves them back.
//! Concurrent formatting on the same text: the later in the session's order
//! wins, key by key. A whole-block replacement (`put`: tables changing shape,
//! pictures) or removal wins over edits inside the block. Neither side can
//! rebase snapshots.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::docx::Doc;
use crate::model::{clean_text, u16len, Block, Id, Snap};
use crate::ops::{ppr_xml, rpr_xml, walk_chains, Op};
use crate::props::{q, Props, PPR_ORDER};

/// Mine after theirs (which the session ordered first), and theirs after mine.
/// `doc` is the copy doing the rebasing, with either list applied.
pub fn rebase(doc: &Doc, mine: &[Op], theirs: &[Op]) -> Result<(Vec<Op>, Vec<Op>), String> {
    if mine.iter().chain(theirs).any(Op::snapshot_only) {
        return Err("snapshots aren't rebased".into());
    }
    let mut world = World { doc, made: HashMap::new(), dead: [RefCell::new(HashMap::new()), RefCell::new(HashMap::new())] };
    for op in theirs.iter().chain(mine) {
        world.learn(op);
    }
    let mut m = mine.to_vec();
    let mut t_out = Vec::new();
    for t in theirs {
        let (m2, t2) = world.list_over_one(&m, t, false)?;
        m = m2;
        t_out.extend(t2);
    }
    Ok((m, t_out))
}

struct World<'a> {
    doc: &'a Doc,
    /// What encloses the blocks the operations create (innermost first).
    made: HashMap<Id, Vec<Id>>,
    /// Ids whose creation rebased away, with the block they'd have followed,
    /// per side (index: whether that side is ordered first). They're gone only
    /// for their own side's later edits: the other side applies after them.
    dead: [RefCell<HashMap<Id, Option<Id>>>; 2],
}

/// Text length in the units positions count.
fn units(s: &str) -> usize {
    u16len(&clean_text(s).replace('\u{2029}', ""))
}

/// A position after deleting `[b, b + m)`.
fn after_del(x: usize, b: usize, m: usize) -> usize {
    if x <= b {
        x
    } else if x < b + m {
        b
    } else {
        x - m
    }
}

fn restore(s: &Snap) -> Option<Block> {
    let mut next = 0;
    s.restore(&mut next).ok()
}

/// The ids an operation creates.
fn creates(op: &Op) -> Vec<Id> {
    let mut out = Vec::new();
    match op {
        Op::Split { new, .. } => out.push(new.clone()),
        Op::Blocks { ins, .. } => out.extend(ins.iter().flat_map(|s| s.ids.iter().cloned())),
        _ => {}
    }
    out
}

fn has_sect(ppr: &Option<String>) -> bool {
    ppr.as_deref().is_some_and(|x| x.contains("sectPr"))
}

fn y_ppr(y: &Op) -> Option<String> {
    match y {
        Op::Split { ppr, .. } => ppr.clone(),
        _ => None,
    }
}

fn split_new(y: &Op) -> Id {
    match y {
        Op::Split { new, .. } => new.clone(),
        _ => unreachable!("only for splits"),
    }
}

fn with_sect(w: &str, ppr: &Option<String>, sect: &str) -> Option<String> {
    let mut p = ppr.as_deref().and_then(|x| Props::from_xml(x).ok()).unwrap_or_else(|| Props::new(&q(w, "pPr")));
    p.set("sectPr", Some(sect.to_string()), PPR_ORDER);
    p.raw = None;
    ppr_xml(Some(&p))
}

fn strip_sect(ppr: &Option<String>) -> Option<String> {
    let mut p = Props::from_xml(ppr.as_deref()?).ok()?;
    p.set("sectPr", None, PPR_ORDER);
    p.raw = None;
    ppr_xml(Some(&p))
}

impl World<'_> {
    fn chain(&self, id: &str) -> Option<Vec<Id>> {
        self.made.get(id).cloned().or_else(|| self.doc.chain(id))
    }

    fn cont(&self, id: &str) -> Result<Id, String> {
        self.chain(id).and_then(|c| c.first().cloned()).ok_or_else(|| format!("no block {id}"))
    }

    /// Record where the blocks an operation creates are.
    fn learn(&mut self, op: &Op) {
        let mut found = Vec::new();
        match op {
            Op::Split { p, new, .. } => {
                if let Some(c) = self.chain(p) {
                    found.push((new.clone(), c));
                }
            }
            Op::Blocks { cont, ins, .. } => {
                let mut c = vec![cont.clone()];
                c.extend(self.chain(cont).unwrap_or_default());
                for b in ins.iter().filter_map(restore) {
                    walk_chains(&b, &c, &mut found);
                }
            }
            Op::Put { id, snap } => {
                if let (Some(c), Some(b)) = (self.chain(id), restore(snap)) {
                    walk_chains(&b, &c, &mut found);
                }
            }
            _ => {}
        }
        self.made.extend(found);
    }

    /// Whether `y` removes `t` or replaces a block around it.
    fn inside(&self, t: &str, y: &Op) -> Result<bool, String> {
        let check = |f: &dyn Fn(&[Id]) -> bool| -> Result<bool, String> { Ok(f(&self.chain(t).ok_or_else(|| format!("no block {t}"))?)) };
        match y {
            Op::Blocks { del, .. } => {
                if del.iter().any(|d| d == t) {
                    return Ok(true);
                }
                check(&|anc| del.iter().any(|d| anc.contains(d)))
            }
            Op::Put { id, .. } => check(&|anc| anc.contains(id)),
            _ => Ok(false),
        }
    }

    /// Whether `y` takes away paragraph `p` (or replaces it) for an edit inside it.
    fn gone(&self, p: &str, y: &Op) -> Result<bool, String> {
        Ok(matches!(y, Op::Put { id, .. } if id == p) || self.inside(p, y)?)
    }

    fn is_dead(&self, id: &str, side: bool) -> bool {
        self.dead[side as usize].borrow().contains_key(id)
    }

    /// An anchor that still exists: a dead block's stand-in, followed back.
    fn alive(&self, mut a: Option<Id>, side: bool) -> Option<Id> {
        let dead = self.dead[side as usize].borrow();
        while let Some(x) = a.as_ref().and_then(|x| dead.get(x)) {
            a = x.clone();
        }
        a
    }

    // ---- Lists -------------------------------------------------------------------------

    /// `xs` after `y`, and `y` after `xs`.
    fn list_over_one(&self, xs: &[Op], y: &Op, xs_first: bool) -> Result<(Vec<Op>, Vec<Op>), String> {
        let mut ys = vec![y.clone()];
        let mut xs_out = Vec::new();
        for x in xs {
            let (x2, ys2) = if ys.len() == 1 { (self.over(x, &ys[0], xs_first)?, self.over(&ys[0], x, !xs_first)?) } else { self.one_over_list(x, &ys, xs_first)? };
            xs_out.extend(x2);
            ys = ys2;
        }
        Ok((xs_out, ys))
    }

    /// `x` after `ys`, and `ys` after `x`.
    fn one_over_list(&self, x: &Op, ys: &[Op], x_first: bool) -> Result<(Vec<Op>, Vec<Op>), String> {
        let mut xs = vec![x.clone()];
        let mut ys_out = Vec::new();
        for y in ys {
            let (xs2, y2) = self.list_over_one(&xs, y, x_first)?;
            xs = xs2;
            ys_out.extend(y2);
        }
        Ok((xs, ys_out))
    }

    /// `x` after `y`. `x_first`: the session ordered `x` before `y`.
    fn over(&self, x: &Op, y: &Op, x_first: bool) -> Result<Vec<Op>, String> {
        let out = self.over_live(x, y, x_first)?;
        // A creation that rebased away: later edits to what it made go too.
        let kept: Vec<Id> = out.iter().flat_map(creates).collect();
        let mut dead = self.dead[x_first as usize].borrow_mut();
        let mut prev = match x {
            Op::Split { p, .. } => Some(p.clone()),
            Op::Blocks { after, .. } => after.clone(),
            _ => None,
        };
        for id in creates(x) {
            if !kept.contains(&id) {
                dead.insert(id.clone(), prev.clone());
            }
            if matches!(x, Op::Blocks { ins, .. } if ins.iter().any(|s| s.ids.first() == Some(&id))) {
                prev = Some(id);
            }
        }
        Ok(out)
    }

    fn over_live(&self, x: &Op, y: &Op, x_first: bool) -> Result<Vec<Op>, String> {
        // Edits to blocks whose creation was dropped go with them.
        let refs_dead = match x {
            Op::Text { p, .. } | Op::Del { p, .. } | Op::Fmt { p, .. } | Op::Rpr { p, .. } | Op::Ppr { p, .. } | Op::Split { p, .. } => self.is_dead(p, x_first),
            Op::Join { p, next, .. } => self.is_dead(p, x_first) || self.is_dead(next, x_first),
            Op::Put { id, .. } => self.is_dead(id, x_first),
            Op::Blocks { cont, .. } => self.is_dead(cont, x_first),
            _ => false,
        };
        if refs_dead {
            return Ok(Vec::new());
        }
        match x {
            Op::Text { p, at, ins, rpr, link } => Ok(self
                .moved(p, *at, y, |t| t < *at || (t == *at && !x_first))?
                .map(|(p, at)| Op::Text { p, at, ins: ins.clone(), rpr: rpr.clone(), link: *link })
                .into_iter()
                .collect()),
            Op::Del { p, at, n } => Ok(self.range(p, *at, *n, y)?.into_iter().map(|(p, at, n)| Op::Del { p, at, n }).collect()),
            Op::Fmt { p, at, n, set } => {
                let mut out = Vec::new();
                for (p2, a, n2) in self.range(p, *at, *n, y)? {
                    out.extend(self.restyle(&p2, a, n2, Style::Set(set), y, x_first)?);
                }
                Ok(out)
            }
            Op::Rpr { p, at, n, rpr } => {
                let mut out = Vec::new();
                for (p2, a, n2) in self.range(p, *at, *n, y)? {
                    out.extend(self.restyle(&p2, a, n2, Style::Exact(rpr), y, x_first)?);
                }
                Ok(out)
            }
            Op::Ppr { p, ppr } => Ok(match y {
                Op::Ppr { p: q, .. } if q == p => {
                    if x_first {
                        vec![]
                    } else {
                        vec![x.clone()]
                    }
                }
                // The split took the section break to its second half.
                Op::Split { p: q, ppr: sp, .. } if q == p && has_sect(sp) => vec![Op::Ppr { p: p.clone(), ppr: strip_sect(ppr) }],
                Op::Join { next, .. } if next == p => vec![],
                // The join brought a section break; it stands over mine.
                Op::Join { p: p0, sect: Some(x2), .. } if p0 == p => vec![Op::Ppr { p: p.clone(), ppr: with_sect(&self.doc.w, ppr, x2) }],
                _ if self.gone(p, y)? => vec![],
                _ => vec![x.clone()],
            }),
            Op::Split { p, at, new, ppr } => {
                if let Op::Split { p: q, at: s2, new: n2, .. } = y {
                    if q == p {
                        let to = |p: &Id, at| vec![Op::Split { p: p.clone(), at, new: new.clone(), ppr: ppr.clone() }];
                        return Ok(if *s2 < *at {
                            to(n2, at - s2)
                        } else if *s2 > *at || x_first {
                            // Their split, further on, took the section break with it.
                            let sp = if has_sect(&y_ppr(y)) { strip_sect(ppr) } else { ppr.clone() };
                            vec![Op::Split { p: p.clone(), at: *at, new: new.clone(), ppr: sp }]
                        } else {
                            to(n2, 0)
                        });
                    }
                }
                if let Op::Join { p: p0, sect: Some(x2), .. } = y {
                    if p0 == p {
                        // In the other order the joined-on section break ends up in my second half.
                        return Ok(vec![Op::Split { p: p.clone(), at: *at, new: new.clone(), ppr: with_sect(&self.doc.w, ppr, x2) }]);
                    }
                }
                Ok(self
                    .moved(p, *at, y, |t| t <= *at)?
                    .map(|(p, at)| Op::Split { p, at, new: new.clone(), ppr: ppr.clone() })
                    .into_iter()
                    .collect())
            }
            Op::Join { p, at, next, n, sect } => self.join_over(p, *at, next, *n, sect, y),
            Op::Blocks { cont, after, del, ins } => self.blocks_over(cont, after, del, ins, y, x_first),
            Op::Put { id, snap } => Ok(match y {
                Op::Put { id: i2, .. } if i2 == id => {
                    if x_first {
                        vec![]
                    } else {
                        vec![x.clone()]
                    }
                }
                Op::Split { p, new, .. } if p == id => vec![x.clone(), Op::Blocks { cont: self.cont(p)?, after: None, del: vec![new.clone()], ins: vec![] }],
                Op::Join { p: p0, at: a0, next, .. } if next == id => {
                    let ppr = match restore(snap) {
                        Some(Block::P(para)) => ppr_xml(para.ppr.as_ref()),
                        _ => None,
                    };
                    vec![Op::Split { p: p0.clone(), at: *a0, new: next.clone(), ppr }, x.clone()]
                }
                _ if self.inside(id, y)? => vec![],
                _ => vec![x.clone()],
            }),
            Op::Sect { .. } => Ok(if matches!(y, Op::Sect { .. }) && x_first { vec![] } else { vec![x.clone()] }),
            Op::List { num, .. } | Op::Unlist { num } => match y {
                Op::List { num: n2, .. } | Op::Unlist { num: n2 } if n2 == num => Err(format!("two edits of list {num} at once")),
                _ => Ok(vec![x.clone()]),
            },
            Op::Restore { .. } | Op::Lists { .. } => Err("snapshots aren't rebased".into()),
        }
    }

    /// A position in paragraph `p` after `y`: None if `y` took the paragraph
    /// away. `before(t)`: whether text `y` inserts at `t` lands before it.
    fn moved(&self, p: &Id, at: usize, y: &Op, before: impl Fn(usize) -> bool) -> Result<Option<(Id, usize)>, String> {
        Ok(Some(match y {
            Op::Text { p: q, at: t, ins, .. } if q == p => (p.clone(), if before(*t) { at + units(ins) } else { at }),
            Op::Del { p: q, at: b, n: m } if q == p => (p.clone(), after_del(at, *b, *m)),
            Op::Split { p: q, at: s, new, .. } if q == p && at > *s => (new.clone(), at - s),
            Op::Join { p: p0, at: a0, next, .. } if next == p => (p0.clone(), at + a0),
            _ if self.gone(p, y)? => return Ok(None),
            _ => (p.clone(), at),
        }))
    }

    /// A range of paragraph `p` after `y`, in pieces (rightmost first within
    /// a paragraph, so deleting them in order needs no further shifting).
    fn range(&self, p: &Id, at: usize, n: usize, y: &Op) -> Result<Vec<(Id, usize, usize)>, String> {
        let e = at + n;
        let p = p.clone();
        let out = match y {
            Op::Text { p: q, at: t, ins, .. } if *q == p => {
                let l = units(ins);
                if *t <= at {
                    vec![(p, at + l, n)]
                } else if *t < e {
                    vec![(p.clone(), t + l, e - t), (p, at, t - at)]
                } else {
                    vec![(p, at, n)]
                }
            }
            Op::Del { p: q, at: b, n: m } if *q == p => {
                let (a2, e2) = (after_del(at, *b, *m), after_del(e, *b, *m));
                vec![(p, a2, e2 - a2)]
            }
            Op::Split { p: q, at: s, new, .. } if *q == p => {
                if e <= *s {
                    vec![(p, at, n)]
                } else if at >= *s {
                    vec![(new.clone(), at - s, n)]
                } else {
                    vec![(new.clone(), 0, e - s), (p, at, s - at)]
                }
            }
            Op::Join { p: p0, at: a0, next, .. } if *next == p => vec![(p0.clone(), at + a0, n)],
            _ if self.gone(&p, y)? => vec![],
            _ => vec![(p, at, n)],
        };
        Ok(out.into_iter().filter(|r| r.2 > 0).collect())
    }

    /// Formatting on `[at, at + n)` of `p` after `y`. Where `y` formats the
    /// same text and comes later in the session's order, `y` wins there.
    fn restyle(&self, p: &Id, at: usize, n: usize, mine: Style, y: &Op, x_first: bool) -> Result<Vec<Op>, String> {
        let make = |at: usize, n: usize, s: &Style| -> Option<Op> {
            match s {
                Style::Set(set) if set.items.is_empty() => None,
                Style::Set(set) => Some(Op::Fmt { p: p.clone(), at, n, set: (*set).clone() }),
                Style::Exact(r) => Some(Op::Rpr { p: p.clone(), at, n, rpr: (*r).clone() }),
                Style::Owned(r) => Some(Op::Rpr { p: p.clone(), at, n, rpr: r.clone() }),
                Style::Keys(set) if set.items.is_empty() => None,
                Style::Keys(set) => Some(Op::Fmt { p: p.clone(), at, n, set: set.clone() }),
            }
        };
        let theirs = match y {
            Op::Fmt { p: q, at: b, n: m, set } if q == p && x_first => Some((*b, *m, Some(set))),
            Op::Rpr { p: q, at: b, n: m, .. } if q == p && x_first => Some((*b, *m, None)),
            _ => None,
        };
        let Some((b, m, yset)) = theirs.filter(|(b, m, _)| *b < at + n && at < b + m) else {
            return Ok(make(at, n, &mine).into_iter().collect());
        };
        let (o1, o2) = (at.max(b), (at + n).min(b + m));
        let inner = match (&mine, yset) {
            // Their keys win; mine stand for the rest.
            (Style::Set(set), Some(ys)) => {
                let mut s = (*set).clone();
                s.items.retain(|(k, _)| !ys.items.iter().any(|(k2, _)| k2 == k));
                Some(Style::Keys(s))
            }
            // Their exact properties win outright.
            (_, None) => None,
            // My exact properties, with their change applied on top.
            (Style::Exact(r), Some(ys)) => {
                let w = &self.doc.w;
                let mut props = r.as_deref().and_then(|x| Props::from_xml(x).ok()).unwrap_or_else(|| Props::new(&q(w, "rPr")));
                ys.apply(w, &mut props);
                props.raw = None;
                Some(Style::Owned(rpr_xml(Some(&props))))
            }
            _ => None,
        };
        let mut out = Vec::new();
        if o2 < at + n {
            out.extend(make(o2, at + n - o2, &mine));
        }
        if let Some(s) = &inner {
            out.extend(make(o1, o2 - o1, s));
        }
        if at < o1 {
            out.extend(make(at, o1 - at, &mine));
        }
        Ok(out)
    }

    fn join_over(&self, p0: &Id, a0: usize, next: &Id, n0: usize, sect: &Option<String>, y: &Op) -> Result<Vec<Op>, String> {
        let js = |p: &Id, at: usize, n: usize, sect: Option<String>| Ok(vec![Op::Join { p: p.clone(), at, next: next.clone(), n, sect }]);
        let j = |p: &Id, at: usize, n: usize| js(p, at, n, sect.clone());
        match y {
            Op::Text { p, ins, .. } if p == p0 => j(p0, a0 + units(ins), n0),
            Op::Text { p, ins, .. } if p == next => j(p0, a0, n0 + units(ins)),
            Op::Del { p, at, n } if p == p0 => j(p0, after_del(a0, *at, *n), n0),
            Op::Del { p, at, n } if p == next => j(p0, a0, after_del(n0, *at, *n)),
            Op::Split { p, at: s, .. } if p == p0 => j(&split_new(y), a0 - s, n0),
            // Their split took `next`'s section break into its second half.
            Op::Split { p, at: s, ppr, .. } if p == next => js(p0, a0, *s, if has_sect(ppr) { None } else { sect.clone() }),
            Op::Join { p: q0, at: b0, next: qn, n: m, sect: s2 } => {
                if q0 == p0 && qn == next {
                    Ok(vec![])
                } else if qn == p0 {
                    j(q0, a0 + b0, n0)
                } else if q0 == next {
                    js(p0, a0, n0 + m, s2.clone().or_else(|| sect.clone()))
                } else if qn == next || q0 == p0 {
                    Err("two joins into one paragraph at once".into())
                } else {
                    j(p0, a0, n0)
                }
            }
            Op::Blocks { .. } => {
                if self.inside(next, y)? {
                    Ok(vec![])
                } else if self.inside(p0, y)? {
                    // The paragraph it joined onto went, and with it, in the other
                    // order, everything joined onto it.
                    Ok(vec![Op::Blocks { cont: self.cont(next)?, after: None, del: vec![next.clone()], ins: vec![] }])
                } else {
                    j(p0, a0, n0)
                }
            }
            Op::Put { id, .. } if id == p0 => Ok(vec![Op::Blocks { cont: self.cont(next)?, after: None, del: vec![next.clone()], ins: vec![] }]),
            Op::Put { id, .. } if id == next => Ok(vec![]),
            Op::Put { .. } if self.inside(p0, y)? => Ok(vec![]),
            _ => j(p0, a0, n0),
        }
    }

    fn blocks_over(&self, cont: &Id, after: &Option<Id>, del: &[Id], ins: &[Snap], y: &Op, x_first: bool) -> Result<Vec<Op>, String> {
        if matches!(y, Op::Put { id, .. } if id == cont) || self.inside(cont, y)? {
            return Ok(vec![]);
        }
        let mut after = self.alive(after.clone(), x_first);
        let mut del: Vec<Id> = del.iter().filter(|d| !self.is_dead(d, x_first)).cloned().collect();
        let mut out = Vec::new();
        match y {
            Op::Split { p, new, .. } => {
                if let Some(i) = del.iter().position(|d| d == p) {
                    del.insert(i + 1, new.clone());
                }
                if after.as_ref() == Some(p) {
                    after = Some(new.clone());
                }
            }
            Op::Join { p: p0, at: a0, next, n: n0, .. } => {
                if let Some(i) = del.iter().position(|d| d == next) {
                    del.remove(i);
                    if !del.contains(p0) {
                        // What was `next` is now the end of `p0`.
                        out.push(Op::Del { p: p0.clone(), at: *a0, n: *n0 });
                    }
                }
                if after.as_ref() == Some(next) {
                    if del.contains(p0) {
                        return Err("blocks placed after a paragraph joined into one being removed".into());
                    }
                    after = Some(p0.clone());
                }
            }
            Op::Blocks { cont: c2, after: a2, del: d2, ins: i2 } if c2 == cont => {
                del.retain(|d| !d2.contains(d));
                let last = i2.last().and_then(|s| s.ids.first()).cloned();
                match &after {
                    Some(a) if d2.contains(a) => after = last.or_else(|| a2.clone()),
                    // Both put blocks in the same place: the earlier in the session's
                    // order goes first. A removal alone places nothing: what it
                    // removes now follows what they put there.
                    _ if after == *a2 && (!x_first || ins.is_empty()) && last.is_some() => after = last,
                    _ => {}
                }
            }
            _ => {}
        }
        if !del.is_empty() || !ins.is_empty() {
            out.push(Op::Blocks { cont: cont.clone(), after, del, ins: ins.to_vec() });
        }
        Ok(out)
    }
}

enum Style<'a> {
    Set(&'a crate::edit::RunSet),
    Keys(crate::edit::RunSet),
    Exact(&'a Option<String>),
    Owned(Option<String>),
}
