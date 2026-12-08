//! The WebAssembly interface. No bindings generator: the browser copies bytes
//! into memory from `docx_base_alloc`, calls a function, then reads the
//! result from `out_ptr` / `out_len`. Calls that can fail return 1 with their
//! result in the output buffer, or 0 with an error message there.

use std::cell::RefCell;

use crate::docx::{template, Doc, Media, IMAGE_TYPES};
use crate::json::Json;
use crate::model::Para;

thread_local! {
    static DOC: RefCell<Option<Doc>> = const { RefCell::new(None) };
    /// The file the document was opened from, so export keeps what's unedited.
    static SOURCE: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static OUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn set_out(bytes: Vec<u8>) {
    OUT.with(|o| *o.borrow_mut() = bytes);
}

fn done(r: Result<Vec<u8>, String>) -> u32 {
    match r {
        Ok(b) => {
            set_out(b);
            1
        }
        Err(e) => {
            set_out(e.into_bytes());
            0
        }
    }
}

fn with_doc<R>(f: impl FnOnce(&mut Doc) -> Result<R, String>) -> Result<R, String> {
    DOC.with(|d| match d.borrow_mut().as_mut() {
        Some(doc) => f(doc),
        None => Err("no document is open".into()),
    })
}

/// # Safety
/// `ptr` must point to `len` readable bytes.
unsafe fn bytes<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
    if len == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(ptr, len)
    }
}

unsafe fn text(ptr: *const u8, len: usize) -> Result<String, String> {
    String::from_utf8(bytes(ptr, len).to_vec()).map_err(|_| "expected UTF-8".to_string())
}

#[no_mangle]
pub extern "C" fn docx_base_alloc(len: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len.max(1));
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

/// # Safety
/// `ptr` and `len` must come from one earlier `docx_base_alloc` call.
#[no_mangle]
pub unsafe extern "C" fn docx_base_dealloc(ptr: *mut u8, len: usize) {
    drop(Vec::from_raw_parts(ptr, 0, len.max(1)));
}

#[no_mangle]
pub extern "C" fn out_ptr() -> *const u8 {
    OUT.with(|o| o.borrow().as_ptr())
}

#[no_mangle]
pub extern "C" fn out_len() -> u32 {
    OUT.with(|o| o.borrow().len() as u32)
}

fn open_bytes(b: Vec<u8>) -> Result<Vec<u8>, String> {
    let doc = Doc::open(&b)?;
    DOC.with(|d| *d.borrow_mut() = Some(doc));
    SOURCE.with(|s| *s.borrow_mut() = b);
    Ok(Vec::new())
}

/// Open a `.docx`. On failure the open document stays as it was.
///
/// # Safety
/// `ptr` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn open_docx(ptr: *const u8, len: usize) -> u32 {
    done(open_bytes(bytes(ptr, len).to_vec()))
}

/// Start a blank document.
#[no_mangle]
pub extern "C" fn new_doc() -> u32 {
    done(open_bytes(template()))
}

/// The view as JSON (see `view.rs`), with blocks changed after `since`.
#[no_mangle]
pub extern "C" fn view(since: f64) -> u32 {
    let since = if since.is_finite() && since > 0.0 { since as u64 } else { 0 };
    done(with_doc(|d| Ok(d.view(since).into_bytes())))
}

/// Run an editor command (`cmd.rs`); returns `{ops, undo, caret}`.
///
/// # Safety
/// `ptr` must point to `len` bytes of UTF-8.
#[no_mangle]
pub unsafe extern "C" fn command(ptr: *const u8, len: usize) -> u32 {
    done(text(ptr, len).and_then(|t| {
        let j = Json::parse(&t)?;
        with_doc(|d| Ok(d.command(&j)?.json().into_bytes()))
    }))
}

/// Apply operations (a JSON array); returns the operations that undo them.
///
/// # Safety
/// `ptr` must point to `len` bytes of UTF-8.
#[no_mangle]
pub unsafe extern "C" fn apply(ptr: *const u8, len: usize) -> u32 {
    done(text(ptr, len).and_then(|t| {
        let ops = crate::ops::list_from_json(&t)?;
        with_doc(|d| Ok(crate::ops::list_to_json(&d.apply_all(&ops)?).into_bytes()))
    }))
}

/// Rebase for co-editing (`rebase.rs`): input `{"mine":[…],"theirs":[…]}`,
/// theirs ordered first; returns `{"mine":[…],"theirs":[…]}`, mine as they
/// apply after theirs and theirs as they apply after mine.
///
/// # Safety
/// `ptr` must point to `len` bytes of UTF-8.
#[no_mangle]
pub unsafe extern "C" fn rebase_ops(ptr: *const u8, len: usize) -> u32 {
    use crate::ops::{list_to_json, Op};
    done(text(ptr, len).and_then(|t| {
        let j = Json::parse(&t)?;
        let list = |k: &str| -> Result<Vec<Op>, String> { j.a(k)?.iter().map(Op::from_json).collect() };
        let (mine, theirs) = (list("mine")?, list("theirs")?);
        with_doc(|d| {
            let (m, th) = crate::rebase::rebase(d, &mine, &theirs)?;
            Ok(format!("{{\"mine\":{},\"theirs\":{}}}", list_to_json(&m), list_to_json(&th)).into_bytes())
        })
    }))
}

/// Operations that rebuild the document from the file it was opened from.
#[no_mangle]
pub extern "C" fn snapshot_ops() -> u32 {
    done(with_doc(|d| Ok(crate::ops::list_to_json(&d.snapshot_ops()).into_bytes())))
}

/// The snapshot in the form copies compare for drift (`Doc::canonical_ops`).
#[no_mangle]
pub extern "C" fn canonical_ops() -> u32 {
    done(with_doc(|d| Ok(crate::ops::list_to_json(&d.canonical_ops()).into_bytes())))
}

/// Mint block ids from this site's own range while co-editing (`Doc::set_site`).
#[no_mangle]
pub extern "C" fn set_site(site: u32) -> u32 {
    done(with_doc(|d| {
        d.set_site(site);
        Ok(Vec::new())
    }))
}

/// The document as a `.docx`.
#[no_mangle]
pub extern "C" fn export_docx() -> u32 {
    done(with_doc(|d| SOURCE.with(|s| d.export(&s.borrow()))))
}

/// An image's bytes, for `{"story","rid"}`: its MIME type, a newline, then the bytes.
///
/// # Safety
/// `ptr` must point to `len` bytes of UTF-8.
#[no_mangle]
pub unsafe extern "C" fn image(ptr: *const u8, len: usize) -> u32 {
    done(text(ptr, len).and_then(|t| {
        let j = Json::parse(&t)?;
        let (story, rid) = (j.s("story")?.to_string(), j.s("rid")?.to_string());
        with_doc(|d| {
            let (b, mime) = SOURCE.with(|s| d.image(&s.borrow(), &story, &rid)).ok_or("no such image")?;
            let mut out = format!("{mime}\n").into_bytes();
            out.extend(b);
            Ok(out)
        })
    }))
}

/// Add an image's bytes for `{"story","ext"}`; returns the relationship id
/// for the `image` command.
///
/// # Safety
/// Each pointer must point to its length of readable bytes.
#[no_mangle]
pub unsafe extern "C" fn add_media(hptr: *const u8, hlen: usize, dptr: *const u8, dlen: usize) -> u32 {
    let data = bytes(dptr, dlen).to_vec();
    done(text(hptr, hlen).and_then(|t| {
        let j = Json::parse(&t)?;
        let story = j.s("story")?.to_string();
        let ext = j.s("ext")?.to_ascii_lowercase();
        if !IMAGE_TYPES.iter().any(|(e, _)| *e == ext) {
            return Err("that image type isn't supported".into());
        }
        if data.len() > crate::docx::MAX_FILE {
            return Err("the image is larger than 25 MB".into());
        }
        with_doc(|d| {
            let s = d.story(&story).ok_or("no such story")?;
            let mut n = d.media.len() + 1;
            let taken = |id: &str| s.rels.iter().any(|r| r.id == id);
            while taken(&format!("rIdDocxBaseImg{n}")) {
                n += 1;
            }
            let rid = format!("rIdDocxBaseImg{n}");
            d.media.push(Media { rid: rid.clone(), story, ext, bytes: data });
            Ok(rid.into_bytes())
        })
    }))
}

/// The plain text between `{"from":{p,o},"to":{p,o}}`, paragraphs on their own lines.
///
/// # Safety
/// `ptr` must point to `len` bytes of UTF-8.
#[no_mangle]
pub unsafe extern "C" fn text_of(ptr: *const u8, len: usize) -> u32 {
    done(text(ptr, len).and_then(|t| {
        let j = Json::parse(&t)?;
        let get = |k: &str| -> Result<(String, usize), String> {
            let v = j.get(k).ok_or("expected from and to")?;
            Ok((v.s("p")?.to_string(), v.u("o")? as usize))
        };
        let (from, to) = (get("from")?, get("to")?);
        with_doc(|d| {
            let (story, _) = d.ancestry(&from.0).ok_or("no paragraph")?;
            let order = d.para_order(story);
            let i = order.iter().position(|p| *p == from.0).ok_or("no paragraph")?;
            let k = order.iter().position(|p| *p == to.0).ok_or("no paragraph")?;
            let ((i, a), (k, b)) = if (i, from.1) <= (k, to.1) { ((i, from.1), (k, to.1)) } else { ((k, to.1), (i, from.1)) };
            let mut out = Vec::new();
            for (n, id) in order[i..=k].iter().enumerate() {
                let t: Vec<u16> = d.para(id).map(Para::text).unwrap_or_default().encode_utf16().collect();
                let s = if n == 0 { a.min(t.len()) } else { 0 };
                let e = if i + n == k { b.min(t.len()) } else { t.len() };
                let piece = String::from_utf16_lossy(&t[s..e.max(s)]).replace('\u{fffc}', "");
                out.push(piece);
            }
            Ok(out.join("\n").into_bytes())
        })
    }))
}
