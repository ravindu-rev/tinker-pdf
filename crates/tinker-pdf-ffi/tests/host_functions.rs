//! A function of the host's through the C ABI (`docs/design/bindings-write.md`,
//! *Closures*): called on the workers and on the calling thread alike, with the
//! context it was handed over with, and refused by its name where it is none or
//! answers with another kind; and one that the engine keeps, which it lets go of
//! once. The values that hold a live object, which it may be handed, are copied
//! with it or not at all.

use std::ffi::{c_void, CStr};
use std::ptr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

use tinker_pdf::{PageBox, Parallelism};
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

/// What a function that the engine keeps writes down.
#[derive(Default)]
struct Served {
    names: Mutex<Vec<String>>,
    let_go: AtomicU32,
}

impl Served {
    fn context(&self) -> *mut c_void {
        ptr::from_ref(self).cast_mut().cast()
    }

    fn let_go(&self) -> u32 {
        self.let_go.load(Ordering::SeqCst)
    }
}

/// The picture for `one.png`, nothing for `none.png`, and a number, which is no
/// file, for any other.
extern "C" fn serve(ctx: *mut c_void, args: *const TpdfValue) -> *mut TpdfValue {
    let served = unsafe { &*ctx.cast::<Served>() };
    let picture = include_bytes!("../../../testdata/formats/picture.png");
    let name = unsafe {
        let name = tpdf_value_at(tpdf_value_at(args, 0), 0);
        CStr::from_ptr(tpdf_value_text(name, ptr::null_mut()))
    };
    let name = name.to_string_lossy().into_owned();
    let answer = match name.as_str() {
        "one.png" => unsafe { tpdf_value_new_bytes(picture.as_ptr(), picture.len()) },
        "none.png" => ptr::null_mut(),
        _ => unsafe { tpdf_value_new_uint(7) },
    };
    served.names.lock().expect("no other panics").push(name);
    answer
}

extern "C" fn gone(ctx: *mut c_void) {
    let served = unsafe { &*ctx.cast::<Served>() };
    served.let_go.fetch_add(1, Ordering::SeqCst);
}

/// **A function the engine keeps answers after the call that took it**, and is
/// let go of once, when nothing it was handed to is left.
#[test]
fn a_function_that_is_kept_is_let_go_of_with_the_last_that_has_it() {
    let served = Served::default();
    let page = value(PageBox::new(240.0, 200.0));
    let markup =
        br#"<img src="one.png" alt=""><img src="none.png" alt=""><img src="other.png" alt="">"#;
    unsafe {
        let (mut provider, mut files, mut made) =
            (ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
        let status =
            tpdf_resource_provider_of(Some(serve), served.context(), Some(gone), &mut provider);
        assert_eq!(status, TpdfStatus::Ok);
        assert_eq!(
            tpdf_host_resources_new(provider, &mut files),
            TpdfStatus::Ok
        );
        tpdf_resource_provider_free(provider);
        let status = tpdf_builder_from_html_with(
            markup.as_ptr(),
            markup.len(),
            c"".as_ptr(),
            page.cast(),
            files,
            &mut made,
        );
        assert_eq!(status, TpdfStatus::Ok, "{}", message());
        tpdf_value_free(made);
        assert_eq!(served.let_go(), 0, "the resources have it");
        tpdf_host_resources_free(files);
        tpdf_value_free(page);
    }
    assert_eq!(served.let_go(), 1);
    let names = served.names.into_inner().expect("nothing panicked");
    assert_eq!(names, ["one.png", "none.png", "other.png"]);
}

/// **Whatever comes of the call, its context is the engine's from there on**,
/// so a call that is refused lets go of it.
#[test]
fn a_function_that_is_refused_is_let_go_of() {
    let served = Served::default();
    let mut provider = ptr::null_mut();
    unsafe {
        let none = tpdf_resource_provider_of(None, served.context(), Some(gone), &mut provider);
        assert_eq!(none, TpdfStatus::BadArgument, "{}", message());
        assert!(message().contains("resource"), "{}", message());
        assert_eq!((served.let_go(), provider.is_null()), (1, true));
        let nowhere =
            tpdf_resource_provider_of(Some(serve), served.context(), Some(gone), ptr::null_mut());
        assert_eq!(nowhere, TpdfStatus::BadArgument);
    }
    assert_eq!(served.let_go(), 2);
}

/// A host whose language may not be called to let go of one has a number set.
#[test]
fn a_context_is_marked_when_it_is_let_go_of() {
    let mut mark = [0_i32, 5];
    let context = mark.as_mut_ptr().cast::<c_void>();
    unsafe {
        let mut provider = ptr::null_mut();
        let free = Some(tpdf_host_let_go as extern "C" fn(*mut c_void));
        let status = tpdf_resource_provider_of(Some(serve), context, free, &mut provider);
        assert_eq!(status, TpdfStatus::Ok);
        assert_eq!(context.cast::<i32>().read(), 0);
        tpdf_resource_provider_free(provider);
        tpdf_host_let_go(ptr::null_mut());
    }
    assert_eq!(mark, [1, 5]);
}

/// **A copy of a value has a copy of each object in it**, and there is none of
/// one whose object has no copy or is taken.
#[test]
fn a_value_is_copied_with_its_objects_or_not_at_all() {
    let file = include_bytes!("../../../testdata/simple-text.pdf");
    unsafe {
        let nothing = tpdf_value_copy(ptr::null());
        assert_eq!(tpdf_value_kind(nothing), TpdfValueKind::Nothing);
        tpdf_value_free(nothing);

        let (mut document, mut own) = (ptr::null_mut(), ptr::null_mut());
        let opened = tpdf_document_open(file.as_ptr(), file.len(), &mut document);
        assert_eq!(opened, TpdfStatus::Ok);
        assert_eq!(tpdf_document_value(document, &mut own), TpdfStatus::Ok);
        let copy = tpdf_value_copy(own);
        assert!(!copy.is_null());
        for value in [own, copy] {
            let mut taken = ptr::null_mut();
            assert_eq!(tpdf_document_take(value, 0, &mut taken), TpdfStatus::Ok);
            assert_eq!(tpdf_document_page_count(taken), 3);
            tpdf_document_free(taken);
            assert!(tpdf_value_copy(value).is_null(), "it is taken");
            tpdf_value_free(value);
        }

        let (mut editor, mut own) = (ptr::null_mut(), ptr::null_mut());
        assert_eq!(tpdf_document_editor(document, &mut editor), TpdfStatus::Ok);
        assert_eq!(tpdf_editor_value(editor, &mut own), TpdfStatus::Ok);
        assert!(tpdf_value_copy(own).is_null(), "an editor has no copy");
        tpdf_value_free(own);
        tpdf_editor_free(editor);
        tpdf_document_free(document);
    }
}

/// **An editor that a value has is the value's**: each call on its handle, of
/// either half of the ABI, says what consumed it, until it is taken out again.
#[test]
fn an_editor_that_a_value_has_is_refused_by_every_call() {
    let file = include_bytes!("../../../testdata/simple-text.pdf");
    unsafe {
        let (mut document, mut editor) = (ptr::null_mut(), ptr::null_mut());
        let opened = tpdf_document_open(file.as_ptr(), file.len(), &mut document);
        assert_eq!(opened, TpdfStatus::Ok);
        assert_eq!(tpdf_document_editor(document, &mut editor), TpdfStatus::Ok);
        let mut own = ptr::null_mut();
        assert_eq!(tpdf_editor_value(editor, &mut own), TpdfStatus::Ok);
        let refused = |status| {
            assert_eq!(status, TpdfStatus::SpentHandle);
            assert!(message().contains("tpdf_editor_value"), "{}", message());
        };
        refused(tpdf_editor_delete_page(editor, 0));
        let mut catalog = ptr::null_mut();
        refused(tpdf_editor_catalog(editor, &mut catalog));
        let mut again = ptr::null_mut();
        refused(tpdf_editor_value(editor, &mut again));
        assert_eq!(tpdf_editor_page_count(editor), 0);
        tpdf_editor_free(editor);

        let mut back = ptr::null_mut();
        assert_eq!(tpdf_editor_take(own, 0, &mut back), TpdfStatus::Ok);
        assert_eq!(tpdf_editor_delete_page(back, 0), TpdfStatus::Ok);
        assert_eq!(tpdf_editor_page_count(back), 2);
        tpdf_editor_free(back);
        tpdf_value_free(own);
        tpdf_document_free(document);
    }
}
