//! A function of the host's through the C ABI (`docs/design/bindings-write.md`,
//! *Closures*): called on the workers and on the calling thread alike, with the
//! context it was handed over with, and refused by its name where it is none or
//! answers with another kind.

use std::ffi::{c_void, CStr};
use std::ptr;
use std::sync::Mutex;

use tinker_pdf::Parallelism;
use tinker_pdf_ffi::*;
use tinker_pdf_values::{block, Cx, Take};

fn message() -> String {
    let text = unsafe { tpdf_last_error_message() };
    assert!(!text.is_null(), "a refusal says why");
    unsafe { CStr::from_ptr(text) }
        .to_string_lossy()
        .into_owned()
}

/// A value of the facade as a host has it.
fn value(of: impl Take) -> *mut TpdfValue {
    let block = block::write(&of.take(&Cx::new()));
    let mut out = ptr::null_mut();
    let status =
        unsafe { tpdf_value_decode(block.as_ptr(), block.len(), ptr::null(), 0, &mut out) };
    assert_eq!(status, TpdfStatus::Ok, "{}", message());
    out
}

/// What the two functions of a walk write down.
#[derive(Default)]
struct Seen {
    /// The indices the work was asked for, in no order of its own.
    worked: Mutex<Vec<u64>>,
    /// What came of each, in the walk's order.
    each: Mutex<Vec<(u64, u64)>>,
}

fn seen<'a>(ctx: *mut c_void) -> &'a Seen {
    unsafe { &*ctx.cast::<Seen>() }
}

fn number(args: *const TpdfValue, at: usize) -> u64 {
    unsafe { tpdf_value_uint(tpdf_value_at(args, at)) }
}

/// A page's own index beside the one it was asked by, or 5 for none.
extern "C" fn work(ctx: *mut c_void, args: *const TpdfValue) -> *mut TpdfValue {
    let index = number(args, 0);
    seen(ctx)
        .worked
        .lock()
        .expect("no other panics")
        .push(index);
    let kind = unsafe { tpdf_value_kind(tpdf_value_at(args, 1)) };
    if kind == TpdfValueKind::Nothing {
        return unsafe { tpdf_value_new_uint(index * 10 + 5) };
    }
    let (mut page, mut own) = (ptr::null_mut(), 0);
    unsafe {
        // The first live object of what it is called with.
        assert_eq!(tpdf_page_take(args, 0, &mut page), TpdfStatus::Ok);
        assert_eq!(tpdf_page_index(page, &mut own), TpdfStatus::Ok);
        tpdf_page_free(page);
        tpdf_value_new_uint(index * 10 + u64::from(own))
    }
}

extern "C" fn each(ctx: *mut c_void, args: *const TpdfValue) -> *mut TpdfValue {
    let own = (number(args, 0), number(args, 1));
    seen(ctx).each.lock().expect("no other panics").push(own);
    ptr::null_mut()
}

/// One that answers with text where a number is asked for.
extern "C" fn text(_: *mut c_void, _: *const TpdfValue) -> *mut TpdfValue {
    unsafe { tpdf_value_new_text(c"text".as_ptr(), 4) }
}

type Function = extern "C" fn(*mut c_void, *const TpdfValue) -> *mut TpdfValue;

/// A walk of pages 2, 0, 9 and 1 of a file of three.
fn walk(parallelism: Parallelism, work: Option<Function>, seen: &Seen) -> TpdfStatus {
    let file = include_bytes!("../../../testdata/simple-text.pdf");
    let mut document = ptr::null_mut();
    let ctx = ptr::from_ref(seen).cast_mut().cast::<c_void>();
    let (pages, parallelism) = (value(vec![2_u32, 0, 9, 1]), value(parallelism));
    unsafe {
        let opened = tpdf_document_open(file.as_ptr(), file.len(), &mut document);
        assert_eq!(opened, TpdfStatus::Ok);
        let status =
            tpdf_document_walk_pages(document, pages, parallelism, work, ctx, Some(each), ctx);
        tpdf_value_free(pages);
        tpdf_value_free(parallelism);
        tpdf_document_free(document);
        status
    }
}

/// **Each page reaches the work, wherever it runs, and what comes of them
/// comes in the walk's order.**
#[test]
fn a_function_is_called_with_its_context_on_every_thread() {
    for parallelism in [Parallelism::Serial, Parallelism::Threads(3)] {
        let seen = Seen::default();
        assert_eq!(walk(parallelism, Some(work), &seen), TpdfStatus::Ok);
        let each = seen.each.into_inner().expect("nothing panicked");
        assert_eq!(each, [(2, 22), (0, 0), (9, 95), (1, 11)], "{parallelism:?}");
        let mut worked = seen.worked.into_inner().expect("nothing panicked");
        worked.sort_unstable();
        assert_eq!(worked, [0, 1, 2, 9], "{parallelism:?}");
    }
}

/// **One that answers with another kind is named**, once the walk is over, and
/// so is one that is none.
#[test]
fn a_function_that_is_wrong_is_refused_by_its_name() {
    let refused = |work| {
        let status = walk(Parallelism::Threads(2), work, &Seen::default());
        assert_eq!(status, TpdfStatus::BadArgument);
        message()
    };
    assert_eq!(
        refused(Some(text)),
        "work is text, where an unsigned 64-bit integer belongs"
    );
    let none = refused(None);
    assert!(none.contains("work"), "{none}");
}
