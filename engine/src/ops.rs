//! Every change to a document is an operation: versioned JSON that applies
//! to a `Doc` and returns the operations that undo it. The editor's undo
//! stack holds those; a future multiplayer server would order and relay
//! the operations themselves (docs/operations.md).
//!
//! Operations name blocks by id, never by position alone, and carry any new
//! ids they create, so applying the same list to two copies of a document
//! gives the same result.

use crate::docx::Doc;
use crate::edit::{self, RunSet};
use crate::json::{quote, Json};
use crate::model::{u16len, clean_text, Block, Id, Para, Snap};
use crate::props::Props;

pub const VERSION: u32 = 2;

/// Operations name paragraphs and blocks by id and positions inside a
/// paragraph in UTF-16 units. Each says exactly what it produces (run
/// properties, new ids, where blocks go), never "like its neighbour", so
/// that `rebase` can move one past another and every copy agrees.
#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    /// Insert text (no paragraph breaks) at a position in a paragraph, with
    /// these run properties (`w:rPr` XML; None for none).
    /// `link`: the text goes in the hyperlink next to it.
    Text { p: Id, at: usize, ins: String, rpr: Option<String>, link: bool },
    /// Delete `n` units of a paragraph from `at`.
    Del { p: Id, at: usize, n: usize },
    /// Change character formatting on `n` units from `at`.
    Fmt { p: Id, at: usize, n: usize, set: RunSet },
    /// Replace the run properties on `n` units from `at` (undo of `Fmt`).
    Rpr { p: Id, at: usize, n: usize, rpr: Option<String> },
    /// Replace a paragraph's properties (`w:pPr` XML; None for none).
    Ppr { p: Id, ppr: Option<String> },
    /// Split a paragraph at `at` (Enter): the rest becomes paragraph `new`,
    /// right after it, with properties `ppr`.
    Split { p: Id, at: usize, new: Id, ppr: Option<String> },
    /// Join paragraph `next` onto the end of `p` (`at`, its length) and
    /// remove it; `n` is `next`'s length. Both are in the same container.
    /// `sect`: the section break `next` ended (it moves to `p`); None, `p`
    /// keeps its own.
    Join { p: Id, at: usize, next: Id, n: usize, sect: Option<String> },
    /// In a container (a story, cell or content control), remove the blocks
    /// `del` and put `ins` right after block `after` (None: at the start).
    Blocks { cont: Id, after: Option<Id>, del: Vec<Id>, ins: Vec<Snap> },
    /// Replace a block, wherever it is, with a snapshot.
    Put { id: Id, snap: Snap },
    /// Replace the body's final section properties.
    Sect { xml: String },
    /// Add a list instance (with this numId) of a kind: `bullet` or `decimal`.
    List { num: String, kind: String },
    /// Remove a list instance added with `List`.
    Unlist { num: String },
    /// Snapshots only: replace every block of a story.
    Restore { story: Id, ins: Vec<Snap> },
    /// Snapshots only: the list instances added since the file, `(numId, kind)`.
    Lists { added: Vec<(String, String)> },
}

impl Op {
    /// Operations only a snapshot carries; a client sending one would replace the document.
    pub fn snapshot_only(&self) -> bool {
        matches!(self, Op::Restore { .. } | Op::Lists { .. })
    }
}

// ---- Finding blocks ---------------------------------------------------------------

/// One step down from a container: into block `i` (a content control), or
/// into cell (`row`, `col`) of the table at block `i`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    Box(usize),
    Cell(usize, usize, usize),
}

/// Where a container is: a story and the steps down to it.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub story: usize,
    pub steps: Vec<Step>,
}

fn search(blocks: &[Block], want: &dyn Fn(&Block) -> bool, steps: &mut Vec<Step>) -> Option<usize> {
    for (i, b) in blocks.iter().enumerate() {
        if want(b) {
            return Some(i);
        }
        match b {
            Block::T(t) => {
                for (r, row) in t.rows.iter().enumerate() {
                    for (c, cell) in row.cells.iter().enumerate() {
                        steps.push(Step::Cell(i, r, c));
                        if let Some(x) = search(&cell.blocks, want, steps) {
                            return Some(x);
                        }
                        steps.pop();
                    }
                }
            }
            Block::B(x) => {
                steps.push(Step::Box(i));
                if let Some(y) = search(&x.blocks, want, steps) {
                    return Some(y);
                }
                steps.pop();
            }
            _ => {}
        }
    }
    None
}

fn search_container(blocks: &[Block], id: &str, steps: &mut Vec<Step>) -> bool {
    for (i, b) in blocks.iter().enumerate() {
        match b {
            Block::T(t) => {
                for (r, row) in t.rows.iter().enumerate() {
                    for (c, cell) in row.cells.iter().enumerate() {
                        steps.push(Step::Cell(i, r, c));
                        if cell.id == id || search_container(&cell.blocks, id, steps) {
                            return true;
                        }
                        steps.pop();
                    }
                }
            }
            Block::B(x) => {
                steps.push(Step::Box(i));
                if x.id == id || search_container(&x.blocks, id, steps) {
                    return true;
                }
                steps.pop();
            }
            _ => {}
        }
    }
    false
}

impl Doc {
    /// The container holding block `id`, and its index there.
    pub fn locate(&self, id: &str) -> Option<(Place, usize)> {
        for (s, story) in self.stories.iter().enumerate() {
            let mut steps = Vec::new();
            if let Some(i) = search(&story.blocks, &|b| b.id() == id, &mut steps) {
                return Some((Place { story: s, steps }, i));
            }
        }
        None
    }

    /// A container by id: a story's id, a cell's or a content control's.
    pub fn place_of(&self, id: &str) -> Option<Place> {
        for (s, story) in self.stories.iter().enumerate() {
            if story.id == id {
                return Some(Place { story: s, steps: Vec::new() });
            }
            let mut steps = Vec::new();
            if search_container(&story.blocks, id, &mut steps) {
                return Some(Place { story: s, steps });
            }
        }
        None
    }

    pub fn blocks(&self, place: &Place) -> Option<&Vec<Block>> {
        let mut cur = &self.stories.get(place.story)?.blocks;
        for st in &place.steps {
            cur = match (*st, cur) {
                (Step::Box(i), c) => match c.get(i)? {
                    Block::B(b) => &b.blocks,
                    _ => return None,
                },
                (Step::Cell(i, r, col), c) => match c.get(i)? {
                    Block::T(t) => &t.rows.get(r)?.cells.get(col)?.blocks,
                    _ => return None,
                },
            };
        }
        Some(cur)
    }

    /// The container's blocks for changing. Marks the story changed, every
    /// block around the container as no longer its file XML, and bumps the
    /// revision of the top-level block (or `top` when the change is at the top).
    pub fn blocks_mut(&mut self, place: &Place, top: Option<usize>) -> Option<&mut Vec<Block>> {
        self.rev += 1;
        let rev = self.rev;
        let story = self.stories.get_mut(place.story)?;
        story.dirty = true;
        let top_index = place.steps.first().map(|s| match s {
            Step::Box(i) | Step::Cell(i, _, _) => *i,
        });
        if let Some(i) = top_index.or(top) {
            if let Some(b) = story.blocks.get(i) {
                self.revs.insert(b.id().to_string(), rev);
            }
        }
        let mut cur = &mut story.blocks;
        for st in &place.steps {
            cur = match *st {
                Step::Box(i) => match cur.get_mut(i)? {
                    Block::B(b) => {
                        b.raw = None;
                        &mut b.blocks
                    }
                    _ => return None,
                },
                Step::Cell(i, r, c) => match cur.get_mut(i)? {
                    Block::T(t) => {
                        t.raw = None;
                        &mut t.rows.get_mut(r)?.cells.get_mut(c)?.blocks
                    }
                    _ => return None,
                },
            };
        }
        Some(cur)
    }

    pub fn para(&self, id: &str) -> Option<&Para> {
        let (place, i) = self.locate(id)?;
        match self.blocks(&place)?.get(i)? {
            Block::P(p) => Some(p),
            _ => None,
        }
    }

    pub fn block(&self, id: &str) -> Option<&Block> {
        let (place, i) = self.locate(id)?;
        self.blocks(&place)?.get(i)
    }

    /// Change a paragraph in place.
    pub fn with_para<R>(&mut self, id: &str, f: impl FnOnce(&mut Para) -> R) -> Result<R, String> {
        let (place, i) = self.locate(id).ok_or_else(|| format!("no paragraph {id}"))?;
        let blocks = self.blocks_mut(&place, Some(i)).ok_or("bad place")?;
        match blocks.get_mut(i) {
            Some(Block::P(p)) => Ok(f(p)),
            _ => Err(format!("{id} isn't a paragraph")),
        }
    }

    pub fn snap(&self, id: &str) -> Result<Snap, String> {
        Ok(Snap::of(self.block(id).ok_or_else(|| format!("no block {id}"))?, &self.w))
    }

    /// The id of the container a place names.
    pub fn place_id(&self, place: &Place) -> Option<String> {
        let story = self.stories.get(place.story)?;
        let Some(last) = place.steps.last() else { return Some(story.id.clone()) };
        let parent = Place { story: place.story, steps: place.steps[..place.steps.len() - 1].to_vec() };
        let blocks = self.blocks(&parent)?;
        match *last {
            Step::Box(i) => Some(blocks.get(i)?.id().to_string()),
            Step::Cell(i, r, c) => match blocks.get(i)? {
                Block::T(t) => Some(t.rows.get(r)?.cells.get(c)?.id.clone()),
                _ => None,
            },
        }
    }

    // ---- Where things are -------------------------------------------------------------

    /// The ids enclosing a place's blocks, innermost first: content
    /// controls, cells and their tables, then the story.
    fn enclosing(&self, place: &Place) -> Option<Vec<Id>> {
        let story = self.stories.get(place.story)?;
        let mut out = vec![story.id.clone()];
        let mut cur = &story.blocks;
        for st in &place.steps {
            match *st {
                Step::Box(i) => {
                    let Block::B(b) = cur.get(i)? else { return None };
                    out.push(b.id.clone());
                    cur = &b.blocks;
                }
                Step::Cell(i, r, c) => {
                    let Block::T(t) = cur.get(i)? else { return None };
                    out.push(t.id.clone());
                    let cell = t.rows.get(r)?.cells.get(c)?;
                    out.push(cell.id.clone());
                    cur = &cell.blocks;
                }
            }
        }
        out.reverse();
        Some(out)
    }

    /// What encloses a block or a container, innermost first (a story: nothing),
    /// or what enclosed it if an operation removed it. None for ids never seen.
    pub fn chain(&self, id: &str) -> Option<Vec<Id>> {
        if let Some((place, _)) = self.locate(id) {
            return self.enclosing(&place);
        }
        if let Some(place) = self.place_of(id) {
            let mut c = self.enclosing(&place)?;
            if c.first().map(String::as_str) == Some(id) {
                c.remove(0);
            }
            return Some(c);
        }
        self.gone.get(id).cloned()
    }

    fn exists(&self, id: &str) -> bool {
        self.locate(id).is_some() || self.place_of(id).is_some()
    }

    fn bury(&mut self, b: &Block, chain: &[Id], keep: &[Id]) {
        let mut all = Vec::new();
        walk_chains(b, chain, &mut all);
        for (id, c) in all {
            if !keep.contains(&id) {
                self.gone.insert(id, c);
            }
        }
    }

    // ---- Applying ---------------------------------------------------------------------

    /// Apply one operation; returns the operations that undo it.
    pub fn apply(&mut self, op: &Op) -> Result<Vec<Op>, String> {
        let w = self.w.clone();
        match op {
            Op::Text { p, at, ins, rpr, link } => {
                let text = clean_text(ins).replace('\u{2029}', "");
                let n = u16len(&text);
                let rpr = props_of(rpr.as_deref(), "rPr")?;
                let len = self.para(p).ok_or_else(|| format!("no paragraph {p}"))?.len();
                if *at > len {
                    return Err("position past the paragraph's end".into());
                }
                self.with_para(p, |para| edit::insert_with(&w, para, *at, &text, rpr, *link))?;
                Ok(vec![Op::Del { p: p.clone(), at: *at, n }])
            }
            Op::Del { p, at, n } => {
                let old = self.para(p).ok_or_else(|| format!("no paragraph {p}"))?.clone();
                if at + n > old.len() {
                    return Err("deleting past the paragraph's end".into());
                }
                self.with_para(p, |para| edit::delete(para, *at, *n))?;
                // Undo puts the text back as text when that gives back the same
                // paragraph, so undoing doesn't overwrite what others typed there
                // meanwhile; otherwise (pictures, fields) it restores the snapshot.
                let now = self.para(p).expect("just edited").clone();
                let undo = edit::text_of(&old, *at, at + n).and_then(|pieces| {
                    let mut ops = Vec::new();
                    let mut o = *at;
                    for (t, r, link) in pieces {
                        let l = u16len(&t);
                        ops.push(Op::Text { p: p.clone(), at: o, ins: t, rpr: rpr_xml(r.as_ref()), link });
                        o += l;
                    }
                    let mut test = now.clone();
                    for op in &ops {
                        if let Op::Text { at, ins, rpr, link, .. } = op {
                            edit::insert_with(&w, &mut test, *at, ins, props_of(rpr.as_deref(), "rPr").ok()?, *link);
                        }
                    }
                    (test.xml(&w) == old.xml(&w)).then_some(ops)
                });
                Ok(undo.unwrap_or_else(|| vec![Op::Put { id: p.clone(), snap: Snap::of(&Block::P(old), &w) }]))
            }
            Op::Fmt { p, at, n, set } => self.restyle(p, *at, *n, |para| edit::format(&w, para, *at, at + n, set)),
            Op::Rpr { p, at, n, rpr } => {
                let props = props_of(rpr.as_deref(), "rPr")?;
                self.restyle(p, *at, *n, |para| edit::set_rpr(para, *at, at + n, props.as_ref()))
            }
            Op::Ppr { p, ppr } => {
                let props = props_of(ppr.as_deref(), "pPr")?;
                let before = self.para(p).ok_or_else(|| format!("no paragraph {p}"))?.ppr.as_ref().and_then(|x| ppr_xml(Some(x)));
                self.with_para(p, |para| {
                    para.ppr = props;
                    para.raw = None;
                })?;
                Ok(vec![Op::Ppr { p: p.clone(), ppr: before }])
            }
            Op::Split { p, at, new, ppr } => {
                if self.exists(new) {
                    return Err(format!("block {new} already exists"));
                }
                let props = props_of(ppr.as_deref(), "pPr")?;
                let old = self.para(p).ok_or_else(|| format!("no paragraph {p}"))?.clone();
                if *at > old.len() {
                    return Err("splitting past the paragraph's end".into());
                }
                let (place, i) = self.locate(p).ok_or("no paragraph")?;
                let top = place.steps.is_empty();
                let blocks = self.blocks_mut(&place, Some(i)).ok_or("bad place")?;
                let Some(Block::P(para)) = blocks.get_mut(i) else { return Err(format!("{p} isn't a paragraph")) };
                let sect = para.ppr.as_ref().and_then(|pp| pp.get("sectPr")).map(|i| i.xml.clone());
                let mut right = edit::split(&w, para, *at, new.clone(), None);
                // A section break moves to the second half only when the operation
                // says so (its properties carry one); otherwise it stays, so a
                // split rebased onto a paragraph with a break doesn't drop it.
                let moves = props.as_ref().is_some_and(|pp| pp.get("sectPr").is_some());
                if let (Some(x), false) = (sect, moves) {
                    let pp = para.ppr.get_or_insert_with(|| Props::new(&crate::props::q(&w, "pPr")));
                    pp.set("sectPr", Some(x), crate::props::PPR_ORDER);
                }
                right.ppr = props;
                blocks.insert(i + 1, Block::P(right));
                if top {
                    self.revs.insert(new.clone(), self.rev);
                }
                self.gone.remove(new);
                let sect = if moves { props_of(ppr.as_deref(), "pPr")?.and_then(|pp| pp.get("sectPr").map(|i| i.xml.clone())) } else { None };
                Ok(vec![Op::Join { p: p.clone(), at: *at, next: new.clone(), n: old.len() - at, sect }, Op::Ppr { p: p.clone(), ppr: ppr_xml(old.ppr.as_ref()) }])
            }
            Op::Join { p, at, next, n, sect } => {
                let (pa, i) = self.locate(p).ok_or_else(|| format!("no paragraph {p}"))?;
                let (pb, j) = self.locate(next).ok_or_else(|| format!("no paragraph {next}"))?;
                if pa != pb || i == j {
                    return Err("joining paragraphs in different places".into());
                }
                let (Some(Block::P(a)), Some(Block::P(b))) = (self.blocks(&pa).and_then(|x| x.get(i)), self.blocks(&pa).and_then(|x| x.get(j))) else {
                    return Err("joining something that isn't a paragraph".into());
                };
                if a.len() != *at || b.len() != *n {
                    return Err("joining at the wrong lengths".into());
                }
                let undo = vec![
                    Op::Split { p: p.clone(), at: *at, new: next.clone(), ppr: ppr_xml(b.ppr.as_ref()) },
                    Op::Put { id: next.clone(), snap: Snap::of(&Block::P(b.clone()), &w) },
                    Op::Ppr { p: p.clone(), ppr: ppr_xml(a.ppr.as_ref()) },
                ];
                let chain = self.enclosing(&pa).ok_or("bad place")?;
                let blocks = self.blocks_mut(&pa, Some(i)).ok_or("bad place")?;
                let Block::P(mut b) = blocks.remove(j) else { unreachable!("checked") };
                // The operation says which section break moves, so a rebased join
                // agrees in every copy whatever `next` carries there.
                match sect {
                    Some(x) => b.ppr.get_or_insert_with(|| Props::new(&crate::props::q(&w, "pPr"))).set("sectPr", Some(x.clone()), crate::props::PPR_ORDER),
                    None => {
                        if let Some(pp) = &mut b.ppr {
                            pp.set("sectPr", None, crate::props::PPR_ORDER);
                        }
                    }
                }
                let i = if j < i { i - 1 } else { i };
                let gone = Block::P(Para { inl: Vec::new(), ..b.clone() });
                if let Block::P(a) = &mut blocks[i] {
                    edit::join(a, b);
                }
                self.bury(&gone, &chain, &[]);
                Ok(undo)
            }
            Op::Put { id, snap } => {
                let (place, i) = self.locate(id).ok_or_else(|| format!("no block {id}"))?;
                let old = self.block(id).ok_or("no block")?.clone();
                let mut next = self.next;
                let block = snap.restore(&mut next)?;
                check_ids(&block, snap)?;
                if block.id() != id {
                    return Err("a snapshot must keep its block's id".into());
                }
                let mut kept = Vec::new();
                block.ids(&mut kept);
                let mut before = Vec::new();
                old.ids(&mut before);
                for k in &kept {
                    if !before.contains(k) && self.exists(k) {
                        return Err(format!("block {k} already exists"));
                    }
                }
                let chain = self.enclosing(&place).ok_or("bad place")?;
                let blocks = self.blocks_mut(&place, Some(i)).ok_or("bad place")?;
                blocks[i] = block;
                if place.steps.is_empty() {
                    self.revs.insert(id.clone(), self.rev);
                }
                self.bury(&old, &chain, &kept);
                for k in &kept {
                    self.gone.remove(k);
                }
                Ok(vec![Op::Put { id: id.clone(), snap: Snap::of(&old, &w) }])
            }
            Op::Blocks { cont, after, del, ins } => {
                let place = self.place_of(cont).ok_or_else(|| format!("no container {cont}"))?;
                let blocks = self.blocks(&place).ok_or("bad place")?;
                let index = |id: &str| blocks.iter().position(|b| b.id() == id);
                let mut at: Vec<usize> = Vec::new();
                for d in del {
                    let i = index(d).ok_or_else(|| format!("no block {d} in {cont}"))?;
                    if at.contains(&i) {
                        return Err(format!("block {d} is removed twice"));
                    }
                    at.push(i);
                }
                if let Some(a) = after {
                    if del.contains(a) {
                        return Err("blocks can't go after a block being removed".into());
                    }
                    index(a).ok_or_else(|| format!("no block {a} in {cont}"))?;
                }
                at.sort_unstable();
                let removed: Vec<Block> = at.iter().map(|&i| blocks[i].clone()).collect();
                let mut removed_ids = Vec::new();
                for b in &removed {
                    b.ids(&mut removed_ids);
                }
                let mut next = self.next;
                let mut new_blocks = Vec::with_capacity(ins.len());
                for s in ins {
                    let b = s.restore(&mut next)?;
                    check_ids(&b, s)?;
                    new_blocks.push(b);
                }
                let mut new_ids = Vec::new();
                for b in &new_blocks {
                    b.ids(&mut new_ids);
                }
                for (k, id) in new_ids.iter().enumerate() {
                    if (self.exists(id) && !removed_ids.contains(id)) || new_ids[..k].contains(id) {
                        return Err(format!("block {id} already exists"));
                    }
                }
                let chain = self.enclosing(&place).ok_or("bad place")?;
                let top_ids: Vec<Id> = new_blocks.iter().map(|b| b.id().to_string()).collect();
                let top = place.steps.is_empty();
                let blocks = self.blocks_mut(&place, None).ok_or("bad place")?;
                for &i in at.iter().rev() {
                    blocks.remove(i);
                }
                let pos = match after {
                    Some(a) => blocks.iter().position(|b| b.id() == a).expect("checked") + 1,
                    None => 0,
                };
                blocks.splice(pos..pos, new_blocks);
                if top {
                    let rev = self.rev;
                    for id in &top_ids {
                        self.revs.insert(id.clone(), rev);
                    }
                }
                for b in &removed {
                    self.bury(b, &chain, &new_ids);
                }
                for id in &new_ids {
                    self.gone.remove(id);
                }
                let snaps = removed.iter().map(|b| Snap::of(b, &w)).collect();
                Ok(vec![Op::Blocks { cont: cont.clone(), after: after.clone(), del: top_ids, ins: snaps }])
            }
            Op::Sect { xml } => {
                let body = &mut self.stories[0];
                let before = body.sect.as_ref().map(Props::xml).unwrap_or_default();
                body.sect = if xml.is_empty() {
                    None
                } else {
                    let p = Props::from_xml(xml)?;
                    if p.name.rsplit(':').next() != Some("sectPr") {
                        return Err("section properties must be a sectPr".into());
                    }
                    Some(p)
                };
                body.dirty = true;
                self.sect_dirty = true;
                self.rev += 1;
                Ok(vec![Op::Sect { xml: before }])
            }
            Op::List { num, kind } => {
                if !num.bytes().all(|b| b.is_ascii_digit()) || num.is_empty() || num.len() > 9 {
                    return Err("numIds are digits".into());
                }
                if self.numbering.nums.contains_key(num) {
                    return Err(format!("list {num} already exists"));
                }
                let kind = if kind == "bullet" { "bullet" } else { "decimal" };
                self.numbering.add(&w, kind, Some(num));
                self.rev += 1;
                Ok(vec![Op::Unlist { num: num.clone() }])
            }
            Op::Unlist { num } => {
                let kind = self.list_kind(num);
                if !self.numbering.added.iter().any(|(_, n, _)| n == num) {
                    return Err(format!("list {num} wasn't added here"));
                }
                self.numbering.remove_added(num);
                self.rev += 1;
                Ok(vec![Op::List { num: num.clone(), kind }])
            }
            Op::Restore { story, ins } => {
                let s = self.stories.iter().position(|x| x.id == *story).ok_or_else(|| format!("no story {story}"))?;
                let mut next = self.next;
                let mut blocks = Vec::with_capacity(ins.len());
                for snap in ins {
                    let b = snap.restore(&mut next)?;
                    check_ids(&b, snap)?;
                    blocks.push(b);
                }
                self.rev += 1;
                let rev = self.rev;
                for b in &blocks {
                    self.revs.insert(b.id().to_string(), rev);
                }
                let st = &mut self.stories[s];
                let old: Vec<Snap> = st.blocks.iter().map(|b| Snap::of(b, &w)).collect();
                st.blocks = blocks;
                st.dirty = true;
                Ok(vec![Op::Restore { story: story.clone(), ins: old }])
            }
            Op::Lists { added } => {
                let before = self.added_lists();
                for (_, n, _) in self.numbering.added.clone() {
                    self.numbering.remove_added(&n);
                }
                for (num, kind) in added {
                    if !num.bytes().all(|b| b.is_ascii_digit()) || num.is_empty() || num.len() > 9 || self.numbering.nums.contains_key(num) {
                        return Err(format!("bad list {num}"));
                    }
                    self.numbering.add(&w, if kind == "bullet" { "bullet" } else { "decimal" }, Some(num));
                }
                self.rev += 1;
                Ok(vec![Op::Lists { added: before }])
            }
        }
    }

    /// Formatting change on a range; the undo is the old run properties,
    /// piece by piece, when they give back the same paragraph.
    fn restyle(&mut self, p: &str, at: usize, n: usize, f: impl FnOnce(&mut Para)) -> Result<Vec<Op>, String> {
        let w = self.w.clone();
        let old = self.para(p).ok_or_else(|| format!("no paragraph {p}"))?.clone();
        if at + n > old.len() {
            return Err("formatting past the paragraph's end".into());
        }
        self.with_para(p, f)?;
        let now = self.para(p).expect("just edited").clone();
        let pieces: Vec<Op> = edit::segments(&old, at, at + n).into_iter().map(|(a, l, r)| Op::Rpr { p: p.to_string(), at: a, n: l, rpr: rpr_xml(r.as_ref()) }).collect();
        let mut test = now;
        for op in &pieces {
            if let Op::Rpr { at, n, rpr, .. } = op {
                edit::set_rpr(&mut test, *at, at + n, props_of(rpr.as_deref(), "rPr")?.as_ref());
            }
        }
        if test.xml(&w) == old.xml(&w) {
            Ok(pieces)
        } else {
            Ok(vec![Op::Put { id: p.to_string(), snap: Snap::of(&Block::P(old), &w) }])
        }
    }

    fn list_kind(&self, num: &str) -> String {
        if self.numbering.kind(num) == Some("bullet") { "bullet" } else { "decimal" }.to_string()
    }

    fn added_lists(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = self.numbering.added.iter().map(|(_, n, _)| (n.clone(), self.list_kind(n))).collect();
        out.sort_by(|a, b| (a.0.len(), &a.0).cmp(&(b.0.len(), &b.0)));
        out
    }

    /// Operations that rebuild this document from the file it was opened
    /// from: the lists added, the final section, every story's blocks.
    pub fn snapshot_ops(&self) -> Vec<Op> {
        let mut ops = vec![Op::Lists { added: self.added_lists() }, Op::Sect { xml: self.stories[0].sect.as_ref().map(Props::xml).unwrap_or_default() }];
        for s in &self.stories {
            ops.push(Op::Restore { story: s.id.clone(), ins: s.blocks.iter().map(|b| Snap::of(b, &self.w)).collect() });
        }
        ops

    }

    /// The document as copies compare it for drift: the snapshot with every
    /// paragraph in `edit::canonical` form, so copies that agree on text and
    /// formatting agree here even where their runs split differently.
    pub fn canonical_ops(&self) -> Vec<Op> {
        fn canon(b: &Block) -> Block {
            match b {
                Block::P(p) => Block::P(edit::canonical(p)),
                Block::T(t) => {
                    let mut t = t.clone();
                    t.raw = None;
                    for r in &mut t.rows {
                        for c in &mut r.cells {
                            c.blocks = c.blocks.iter().map(canon).collect();
                        }
                    }
                    Block::T(t)
                }
                Block::B(x) => {
                    let mut x = x.clone();
                    x.raw = None;
                    x.blocks = x.blocks.iter().map(canon).collect();
                    Block::B(x)
                }
                other => other.clone(),
            }
        }
        self.snapshot_ops()
            .into_iter()
            .map(|op| match op {
                Op::Restore { story, .. } => {
                    let s = self.stories.iter().find(|s| s.id == story).expect("a snapshot names its stories");
                    Op::Restore { story, ins: s.blocks.iter().map(|b| Snap::of(&canon(b), &self.w)).collect() }
                }
                other => other,
            })
            .collect()
    }

    /// Apply operations in order; returns the undo for all of them (to apply
    /// in its order). On error, what was applied is undone.
    pub fn apply_all(&mut self, ops: &[Op]) -> Result<Vec<Op>, String> {
        let mut undo: Vec<Vec<Op>> = Vec::new();
        for op in ops {
            match self.apply(op) {
                Ok(u) => undo.push(u),
                Err(e) => {
                    for u in undo.iter().rev() {
                        let _ = self.apply_all(u);
                    }
                    return Err(e);
                }
            }
        }
        Ok(undo.into_iter().rev().flatten().collect())
    }
}

/// Every id inside a block, with what encloses it (innermost first), given
/// what encloses the block.
pub fn walk_chains(b: &Block, chain: &[Id], out: &mut Vec<(Id, Vec<Id>)>) {
    out.push((b.id().to_string(), chain.to_vec()));
    let within = |id: &str, chain: &[Id]| {
        let mut c = vec![id.to_string()];
        c.extend_from_slice(chain);
        c
    };
    match b {
        Block::T(t) => {
            let ct = within(&t.id, chain);
            for r in &t.rows {
                for c in &r.cells {
                    out.push((c.id.clone(), ct.clone()));
                    let cc = within(&c.id, &ct);
                    for x in &c.blocks {
                        walk_chains(x, &cc, out);
                    }
                }
            }
        }
        Block::B(x) => {
            let cb = within(&x.id, chain);
            for y in &x.blocks {
                walk_chains(y, &cb, out);
            }
        }
        _ => {}
    }
}

/// A snapshot's ids must be exactly its block's: a short list would have
/// each copy mint its own ids for the rest.
fn check_ids(b: &Block, s: &Snap) -> Result<(), String> {
    let mut ids = Vec::new();
    b.ids(&mut ids);
    if ids != s.ids {
        return Err("a snapshot's ids must name every block in it".into());
    }
    Ok(())
}

fn props_of(xml: Option<&str>, local: &str) -> Result<Option<Props>, String> {
    let Some(xml) = xml else { return Ok(None) };
    let p = Props::from_xml(xml)?;
    if p.name.rsplit(':').next() != Some(local) {
        return Err(format!("expected {local}"));
    }
    Ok(if p.is_empty() && p.tag_attrs.is_empty() { None } else { Some(p) })
}

pub fn rpr_xml(p: Option<&Props>) -> Option<String> {
    p.filter(|x| !x.is_empty()).map(Props::xml).filter(|x| !x.is_empty())
}

pub fn ppr_xml(p: Option<&Props>) -> Option<String> {
    p.map(Props::xml).filter(|x| !x.is_empty())
}

// ---- JSON -------------------------------------------------------------------------

fn snap_json(s: &Snap) -> String {
    let ids: Vec<String> = s.ids.iter().map(|i| quote(i)).collect();
    format!("{{\"xml\":{},\"ids\":[{}]}}", quote(&s.xml), ids.join(","))
}

fn snap_of(j: &Json) -> Result<Snap, String> {
    let ids = j.a("ids")?.iter().map(|i| i.str().map(str::to_string).ok_or("ids are strings")).collect::<Result<Vec<_>, _>>()?;
    Ok(Snap { xml: j.s("xml")?.to_string(), ids })
}

fn opt(key: &str, v: &Option<String>) -> String {
    v.as_ref().map(|x| format!(",\"{key}\":{}", quote(x))).unwrap_or_default()
}

fn opt_of(j: &Json, key: &str) -> Result<Option<String>, String> {
    match j.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(Json::Str(s)) => Ok(Some(s.clone())),
        _ => Err(format!("\"{key}\" is a string")),
    }
}

fn ids_json(ids: &[Id]) -> String {
    let v: Vec<String> = ids.iter().map(|i| quote(i)).collect();
    format!("[{}]", v.join(","))
}

impl Op {
    pub fn to_json(&self) -> String {
        let head = format!("{{\"v\":{VERSION},\"op\":");
        match self {
            Op::Text { p, at, ins, rpr, link } => format!("{head}\"text\",\"p\":{},\"at\":{at},\"ins\":{}{}{}}}", quote(p), quote(ins), opt("rpr", rpr), if *link { ",\"link\":true" } else { "" }),
            Op::Del { p, at, n } => format!("{head}\"del\",\"p\":{},\"at\":{at},\"n\":{n}}}", quote(p)),
            Op::Fmt { p, at, n, set } => format!("{head}\"fmt\",\"p\":{},\"at\":{at},\"n\":{n},\"set\":{}}}", quote(p), set.to_json()),
            Op::Rpr { p, at, n, rpr } => format!("{head}\"rpr\",\"p\":{},\"at\":{at},\"n\":{n}{}}}", quote(p), opt("rpr", rpr)),
            Op::Ppr { p, ppr } => format!("{head}\"ppr\",\"p\":{}{}}}", quote(p), opt("ppr", ppr)),
            Op::Split { p, at, new, ppr } => format!("{head}\"split\",\"p\":{},\"at\":{at},\"new\":{}{}}}", quote(p), quote(new), opt("ppr", ppr)),
            Op::Join { p, at, next, n, sect } => format!("{head}\"join\",\"p\":{},\"at\":{at},\"next\":{},\"n\":{n}{}}}", quote(p), quote(next), opt("sect", sect)),
            Op::Blocks { cont, after, del, ins } => {
                let ins: Vec<String> = ins.iter().map(snap_json).collect();
                let after = after.as_ref().map_or("null".to_string(), |a| quote(a));
                format!("{head}\"blocks\",\"in\":{},\"after\":{after},\"del\":{},\"ins\":[{}]}}", quote(cont), ids_json(del), ins.join(","))
            }
            Op::Put { id, snap } => format!("{head}\"put\",\"id\":{},\"snap\":{}}}", quote(id), snap_json(snap)),
            Op::Sect { xml } => format!("{head}\"sect\",\"xml\":{}}}", quote(xml)),
            Op::List { num, kind } => format!("{head}\"list\",\"num\":{},\"kind\":{}}}", quote(num), quote(kind)),
            Op::Unlist { num } => format!("{head}\"unlist\",\"num\":{}}}", quote(num)),
            Op::Restore { story, ins } => {
                let ins: Vec<String> = ins.iter().map(snap_json).collect();
                format!("{head}\"restore\",\"story\":{},\"ins\":[{}]}}", quote(story), ins.join(","))
            }
            Op::Lists { added } => {
                let v: Vec<String> = added.iter().map(|(n, k)| format!("[{},{}]", quote(n), quote(k))).collect();
                format!("{head}\"lists\",\"added\":[{}]}}", v.join(","))
            }
        }
    }

    pub fn from_json(j: &Json) -> Result<Op, String> {
        let v = j.u("v")?;
        if v != VERSION {
            return Err(format!("operation version {v} isn't supported (this engine reads {VERSION})"));
        }
        let usize_of = |k: &str| j.u(k).map(|n| n as usize);
        let strs = |k: &str| -> Result<Vec<String>, String> { j.a(k)?.iter().map(|i| i.str().map(str::to_string).ok_or_else(|| format!("\"{k}\" holds strings"))).collect() };
        Ok(match j.s("op")? {
            "text" => Op::Text { p: j.s("p")?.into(), at: usize_of("at")?, ins: j.s("ins")?.into(), rpr: opt_of(j, "rpr")?, link: matches!(j.get("link"), Some(Json::Bool(true))) },
            "del" => Op::Del { p: j.s("p")?.into(), at: usize_of("at")?, n: usize_of("n")? },
            "fmt" => Op::Fmt { p: j.s("p")?.into(), at: usize_of("at")?, n: usize_of("n")?, set: RunSet::from_json(j.get("set").ok_or("expected \"set\"")?)? },
            "rpr" => Op::Rpr { p: j.s("p")?.into(), at: usize_of("at")?, n: usize_of("n")?, rpr: opt_of(j, "rpr")? },
            "ppr" => Op::Ppr { p: j.s("p")?.into(), ppr: opt_of(j, "ppr")? },
            "split" => Op::Split { p: j.s("p")?.into(), at: usize_of("at")?, new: j.s("new")?.into(), ppr: opt_of(j, "ppr")? },
            "join" => Op::Join { p: j.s("p")?.into(), at: usize_of("at")?, next: j.s("next")?.into(), n: usize_of("n")?, sect: opt_of(j, "sect")? },
            "blocks" => Op::Blocks { cont: j.s("in")?.into(), after: opt_of(j, "after")?, del: strs("del")?, ins: j.a("ins")?.iter().map(snap_of).collect::<Result<_, _>>()? },
            "put" => Op::Put { id: j.s("id")?.into(), snap: snap_of(j.get("snap").ok_or("expected \"snap\"")?)? },
            "sect" => Op::Sect { xml: j.s("xml")?.into() },
            "list" => Op::List { num: j.s("num")?.into(), kind: j.s("kind")?.into() },
            "unlist" => Op::Unlist { num: j.s("num")?.into() },
            "restore" => Op::Restore { story: j.s("story")?.into(), ins: j.a("ins")?.iter().map(snap_of).collect::<Result<_, _>>()? },
            "lists" => Op::Lists {
                added: j
                    .a("added")?
                    .iter()
                    .map(|x| match x.arr() {
                        Some([Json::Str(n), Json::Str(k)]) => Ok((n.clone(), k.clone())),
                        _ => Err("lists are [numId, kind] pairs".to_string()),
                    })
                    .collect::<Result<_, _>>()?,
            },
            other => return Err(format!("unknown operation \"{other}\"")),
        })
    }
}

pub fn list_to_json(ops: &[Op]) -> String {
    let parts: Vec<String> = ops.iter().map(Op::to_json).collect();
    format!("[{}]", parts.join(","))
}

pub fn list_from_json(text: &str) -> Result<Vec<Op>, String> {
    let j = Json::parse(text)?;
    j.arr().ok_or("operations are a JSON array")?.iter().map(Op::from_json).collect()
}
