//! The object model and the byte sources through the C ABI
//! (`docs/design/bindings-write.md`, *Live objects* and *Byte sources*): every
//! object of every fixture equal to the facade's, and a source the host
//! implements behind every other.

use std::ffi::{c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use tinker_pdf::{CosDocument, Document, ObjRef};
use tinker_pdf_ffi::*;
use tinker_pdf_values::{block, show, Cx, Take};

/// The fixtures, each with the password that opens it.
fn fixtures() -> Vec<(PathBuf, &'static str)> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata");
    let entries = std::fs::read_dir(folder).expect("the fixtures are there");
    let paths = entries.map(|entry| entry.expect("an entry").path());
    let mut all: Vec<_> = paths
        .filter(|path| path.extension().is_some_and(|ext| ext == "pdf"))
        .map(|path| {
            let password = match path.file_name().and_then(|name| name.to_str()) {
                Some("encrypted-aes256.pdf") => "open-sesame",
                Some("permissions-noprint.pdf") => "user",
                _ => "",
            };
            (path, password)
        })
        .collect();
    all.sort();
    assert!(all.len() >= 5, "{all:?}");
    all
}

fn message() -> String {
    let text = unsafe { tpdf_last_error_message() };
    assert!(!text.is_null(), "a refusal says why");
    unsafe { CStr::from_ptr(text) }
        .to_string_lossy()
        .into_owned()
}

/// What a buffer holds, which is freed.
fn drained(buffer: *mut TpdfBuffer) -> Vec<u8> {
    let mut len = 0;
    let data = unsafe { tpdf_buffer_data(buffer, &mut len) };
    let bytes = match data.is_null() {
        true => Vec::new(),
        false => unsafe { std::slice::from_raw_parts(data, len) }.to_vec(),
    };
    unsafe { tpdf_buffer_free(buffer) };
    bytes
}

/// What a value holds, as one block; it is freed.
fn blocked(value: *mut TpdfValue) -> Vec<u8> {
    let mut buffer = ptr::null_mut();
    assert_eq!(
        unsafe { tpdf_value_encode(value, &mut buffer) },
        TpdfStatus::Ok
    );
    unsafe { tpdf_value_free(value) };
    drained(buffer)
}

/// A value of the facade as a host has it.
fn value(of: impl Take, cx: &Cx) -> *mut TpdfValue {
    let block = block::write(&of.take(cx));
    let mut out = ptr::null_mut();
    let status =
        unsafe { tpdf_value_decode(block.as_ptr(), block.len(), ptr::null(), 0, &mut out) };
    assert_eq!(status, TpdfStatus::Ok, "{}", message());
    out
}

/// A call that hands bytes back: what they are, or the sentence it is refused
/// with.
fn bytes_of(call: impl FnOnce(*mut *mut TpdfBuffer) -> TpdfStatus) -> Result<Vec<u8>, String> {
    let mut out = ptr::null_mut();
    match call(&mut out) {
        TpdfStatus::Ok => Ok(drained(out)),
        _ => Err(message()),
    }
}

/// Every object, stream, entry and revision of a document, read through the C
/// ABI and through the facade alike.
fn compare(name: &str, handle: *const TpdfCosDocument, cos: &CosDocument) {
    let cx = Cx::new();
    cx.names_of(cos);
    let same = |what: &str, call: &dyn Fn(*mut *mut TpdfValue) -> TpdfStatus, facade: Vec<u8>| {
        let mut out = ptr::null_mut();
        assert_eq!(call(&mut out), TpdfStatus::Ok, "{name}: {what}");
        let block = blocked(out);
        let shown = |block: &[u8]| {
            let node = block::read(block, &mut |_| None);
            node.map_or_else(|wrong| wrong.to_string(), |node| show::show(&node))
        };
        let differ = || (shown(&block), shown(&facade));
        assert!(block == facade, "{name}: {what}: {:?}", differ());
    };
    same(
        "the trailer",
        &|out| unsafe { tpdf_cos_document_trailer(handle, out) },
        block::write(&cos.trailer().take(&cx)),
    );
    same(
        "the revisions",
        &|out| unsafe { tpdf_cos_document_revisions(handle, out) },
        block::write(&cos.revisions().take(&cx)),
    );
    let mut table = ptr::null_mut();
    let status = unsafe { tpdf_cos_document_xref(handle, &mut table) };
    assert_eq!(status, TpdfStatus::Ok);
    let entries: Vec<_> = cos.xref().iter().collect();
    let numbers: Vec<u32> = entries.iter().map(|(number, _)| *number).collect();
    same(
        "the table",
        &|out| unsafe { tpdf_xref_table_iter(table, out) },
        block::write(&entries.take(&cx)),
    );
    unsafe { tpdf_xref_table_free(table) };

    let (mut objects, mut streams) = (0, 0);
    // One past the last has no entry, and is null on both sides.
    for number in numbers.iter().copied().chain([u32::MAX]) {
        let of = ObjRef::new(number, 0);
        let given = value(of, &cx);
        let own = cos.get(of).expect("a read finds null at the least");
        same(
            &format!("object {number}"),
            &|out| unsafe { tpdf_cos_document_get(handle, given, out) },
            block::write(&own.take(&cx)),
        );
        let raw = bytes_of(|out| unsafe { tpdf_cos_document_stream_raw(handle, given, out) });
        let own = cos.stream_raw(of).map_err(|error| error.to_string());
        assert_eq!(raw, own, "{name}: stream {number}, raw");
        let read = bytes_of(|out| unsafe { tpdf_cos_document_stream_decoded(handle, given, out) });
        let own = cos.stream_decoded(of).map_err(|error| error.to_string());
        assert_eq!(read, own, "{name}: stream {number}, decoded");
        unsafe { tpdf_value_free(given) };
        objects += 1;
        streams += usize::from(raw.is_ok());
    }
    assert!(objects > 3 && streams > 0, "{name}: {objects}, {streams}");
}

#[test]
fn every_object_of_every_fixture_is_the_facades() {
    for (path, password) in fixtures() {
        let name = path.display().to_string();
        let bytes = std::fs::read(&path).expect("a fixture reads");
        let facade = Document::open(&bytes[..]).expect("it opens");
        let mut document = ptr::null_mut();
        let status = unsafe { tpdf_document_open(bytes.as_ptr(), bytes.len(), &mut document) };
        assert_eq!(status, TpdfStatus::Ok, "{name}");
        if !password.is_empty() {
            let word = CString::new(password).expect("a password");
            let mut level = TpdfAuthLevel::None;
            let status = unsafe { tpdf_document_authenticate(document, word.as_ptr(), &mut level) };
            assert_eq!(status, TpdfStatus::Ok, "{name}");
            facade.authenticate(password).expect("the same password");
        }
        let mut cos = ptr::null_mut();
        let status = unsafe { tpdf_document_shared_cos(document, &mut cos) };
        assert_eq!(status, TpdfStatus::Ok, "{name}");
        // It has a share of the document, which goes first.
        unsafe { tpdf_document_free(document) };
        compare(&name, cos, facade.cos());
        unsafe { tpdf_cos_document_free(cos) };
    }
}

/// A host's own source: bytes in hand, of which those before `from` alone are
/// here.
struct Host {
    bytes: Vec<u8>,
    from: u64,
    freed: Arc<AtomicUsize>,
}

extern "C" fn host_len(ctx: *mut c_void) -> u64 {
    let host = unsafe { &*ctx.cast::<Host>() };
    host.bytes.len() as u64
}

extern "C" fn host_read(ctx: *mut c_void, offset: u64, out: *mut u8, capacity: u64) -> i64 {
    let host = unsafe { &*ctx.cast::<Host>() };
    if offset + capacity > host.from {
        return -1;
    }
    let at = offset as usize;
    let bytes = &host.bytes[at..at + capacity as usize];
    unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len()) };
    bytes.len() as i64
}

extern "C" fn host_free(ctx: *mut c_void) {
    let host = unsafe { Box::from_raw(ctx.cast::<Host>()) };
    host.freed.fetch_add(1, Ordering::SeqCst);
}

fn vtable() -> TpdfSourceVtable {
    TpdfSourceVtable {
        len: Some(host_len),
        read: Some(host_read),
        free: Some(host_free),
    }
}

/// The context of a source with everything before `from`, and how often it was
/// freed.
fn host(from: u64) -> (*mut c_void, Arc<AtomicUsize>) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/form-fields.pdf");
    let freed = Arc::new(AtomicUsize::new(0));
    let host = Host {
        bytes: std::fs::read(path).expect("a fixture reads"),
        from,
        freed: Arc::clone(&freed),
    };
    (Box::into_raw(Box::new(host)).cast(), freed)
}

/// A counting source over one of the host's, both held behind their handles,
/// and the source an open takes.
fn counted(ctx: *mut c_void) -> (*mut TpdfCountingSource, *mut TpdfByteSource) {
    let (mut own, mut counting, mut source) = (ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
    unsafe {
        assert_eq!(
            tpdf_byte_source_new(vtable(), ctx, &mut own),
            TpdfStatus::Ok
        );
        assert_eq!(tpdf_counting_source_new(own, &mut counting), TpdfStatus::Ok);
        let status = tpdf_counting_source_as_byte_source(counting, &mut source);
        assert_eq!(status, TpdfStatus::Ok);
        tpdf_byte_source_free(own);
    }
    (counting, source)
}

#[test]
fn a_hosts_source_stands_behind_the_facades_own() {
    let (ctx, freed) = host(u64::MAX);
    let (counting, source) = counted(ctx);
    let mut document = ptr::null_mut();
    let status = unsafe { tpdf_document_open_streaming_value(source, &mut document) };
    assert_eq!(status, TpdfStatus::Ok, "{}", message());
    unsafe { tpdf_byte_source_free(source) };
    let mut read = 0;
    let status = unsafe { tpdf_counting_source_bytes_read(counting, &mut read) };
    assert_eq!((status, read > 0), (TpdfStatus::Ok, true));
    assert_eq!(unsafe { tpdf_document_page_count(document) }, 1);
    // It is freed once, when the last of those that have it is.
    unsafe { tpdf_document_free(document) };
    assert_eq!(freed.load(Ordering::SeqCst), 0);
    unsafe { tpdf_counting_source_free(counting) };
    assert_eq!(freed.load(Ordering::SeqCst), 1);
}

#[test]
fn a_range_the_host_has_not_is_named_as_the_facades_error() {
    let (ctx, freed) = host(0);
    let (counting, source) = counted(ctx);
    let mut document = ptr::null_mut();
    let status = unsafe { tpdf_document_open_streaming_value(source, &mut document) };
    assert_eq!(status, TpdfStatus::OpenErrorSourceUnavailable);
    assert!(document.is_null());
    let said = message();
    assert!(said.contains("are not available"), "{said}");
    let mut error = ptr::null_mut();
    let status = unsafe { tpdf_last_error_value(&mut error) };
    assert_eq!((status, error.is_null()), (TpdfStatus::Ok, false));
    unsafe {
        tpdf_value_free(error);
        tpdf_byte_source_free(source);
        tpdf_counting_source_free(counting);
    }
    assert_eq!(freed.load(Ordering::SeqCst), 1);
}

#[test]
fn a_host_source_without_its_calls_is_refused_and_freed() {
    for missing in ["len", "read"] {
        let (ctx, freed) = host(u64::MAX);
        let mut table = vtable();
        match missing {
            "len" => table.len = None,
            _ => table.read = None,
        }
        let mut out = ptr::null_mut();
        let status = unsafe { tpdf_byte_source_new(table, ctx, &mut out) };
        assert_eq!((status, out.is_null()), (TpdfStatus::BadArgument, true));
        assert_eq!(message(), format!("the source vtable has no `{missing}`"));
        assert_eq!(freed.load(Ordering::SeqCst), 1);
    }
    let status = unsafe { tpdf_byte_source_new(vtable(), ptr::null_mut(), ptr::null_mut()) };
    assert_eq!(status, TpdfStatus::BadArgument);
}
