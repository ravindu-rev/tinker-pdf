//! The host's system fonts through the C ABI (FT-13.5,
//! `docs/design/system-fonts.md`, "Its surfaces"):
//! `tpdf_document_use_system_fonts` installs `tinker-pdf-sysfonts`' provider
//! on a document, over the roots a caller names, each crossing as UTF-8 bytes
//! and a length.
//!
//! Each test reads only the root it writes under the system's temporary
//! directory, never the machine's fonts: the one call that names no root,
//! which would search the system's directories at the first page asked for a
//! face, is made on a document no page of which is drawn.
//!
//! The page names a font the bundled faces decline — its descriptor says it
//! is symbolic — so it draws nothing without a provider in a `bundled-fonts`
//! build too, and the provider answers it by its name alone (the policy's
//! first step), from a face synthesised here whose family is that name.

use std::ffi::{c_int, CStr};
use std::path::{Path, PathBuf};
use std::ptr;

use tinker_pdf_ffi::{
    tpdf_bitmap_data, tpdf_bitmap_free, tpdf_bitmap_height, tpdf_bitmap_stride, tpdf_bitmap_width,
    tpdf_document_free, tpdf_document_open, tpdf_document_use_system_fonts,
    tpdf_last_error_message, tpdf_page_render, TpdfBitmap, TpdfDocument, TpdfPixelFormat,
    TpdfStatus,
};

/// Big-endian `u16`s.
fn words(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

/// An sfnt of TrueType outlines holding `tables`, in tag order, each
/// four-byte aligned.
fn sfnt(tables: &mut [([u8; 4], Vec<u8>)]) -> Vec<u8> {
    tables.sort_by_key(|(tag, _)| *tag);
    let count = u16::try_from(tables.len()).expect("a few tables");
    let mut out = 0x0001_0000u32.to_be_bytes().to_vec();
    out.extend(words(&[count, 0, 0, 0]));
    let start = 12 + 16 * tables.len();
    let mut body = Vec::new();
    for (tag, data) in tables.iter() {
        let offset = u32::try_from(start + body.len()).expect("a small face");
        let length = u32::try_from(data.len()).expect("a small table");
        out.extend_from_slice(tag);
        out.extend(0u32.to_be_bytes());
        out.extend(offset.to_be_bytes());
        out.extend(length.to_be_bytes());
        body.extend_from_slice(data);
        while body.len() % 4 != 0 {
            body.push(0);
        }
    }
    out.extend(body);
    out
}

/// A `name` table of Windows US English records, `(name ID, text)`.
fn names(records: &[(u16, &str)]) -> Vec<u8> {
    let count = u16::try_from(records.len()).expect("a few records");
    let mut out = words(&[0, count, 6 + 12 * count]);
    let mut strings = Vec::new();
    for (id, text) in records {
        let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
        let length = u16::try_from(bytes.len()).expect("a short name");
        let offset = u16::try_from(strings.len()).expect("short names");
        out.extend(words(&[3, 1, 0x0409, *id, length, offset]));
        strings.extend(bytes);
    }
    out.extend(strings);
    out
}

/// The family of [`face`], which the page names.
const FAMILY: &str = "Tinker Sans";

/// A face of the family [`FAMILY`], regular: glyph 1 a filled square 700
/// units a side, drawn by every printable ASCII character through a `(3,10)`
/// subtable of format 13, and its names, `OS/2`, `post` and metrics, so that
/// `describe_faces` describes it as drawing those characters.
fn face() -> Vec<u8> {
    // Glyph 1: one contour of four on-curve points, coordinates as deltas.
    let mut glyf = words(&[1, 0, 0, 700, 700, 3, 0]);
    glyf.extend([1, 1, 1, 1]);
    for delta in [0i16, 700, 0, -700, 0, 0, 700, 0] {
        glyf.extend(delta.to_be_bytes());
    }
    let half = u16::try_from(glyf.len() / 2).expect("a short glyph");

    let mut cmap = words(&[0, 1, 3, 10, 0, 12]);
    cmap.extend(words(&[13, 0]));
    cmap.extend(28u32.to_be_bytes());
    cmap.extend(0u32.to_be_bytes());
    cmap.extend(1u32.to_be_bytes());
    for value in [0x20u32, 0x7E, 1] {
        cmap.extend(value.to_be_bytes());
    }

    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    let mut hhea = vec![0u8; 36];
    hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    hhea[34..36].copy_from_slice(&2u16.to_be_bytes());
    let mut maxp = 0x0000_5000u32.to_be_bytes().to_vec();
    maxp.extend(2u16.to_be_bytes());
    let mut os2 = vec![0u8; 96];
    os2[0..2].copy_from_slice(&4u16.to_be_bytes());
    os2[4..6].copy_from_slice(&400u16.to_be_bytes());
    os2[62..64].copy_from_slice(&0x40u16.to_be_bytes());
    let mut post = vec![0u8; 32];
    post[0..4].copy_from_slice(&0x0003_0000u32.to_be_bytes());

    sfnt(&mut [
        (*b"OS/2", os2),
        (*b"cmap", cmap),
        (*b"glyf", glyf),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", words(&[700, 0, 700, 0])),
        (*b"loca", words(&[0, 0, half])),
        (*b"maxp", maxp),
        (
            *b"name",
            names(&[(1, FAMILY), (2, "Regular"), (4, FAMILY), (6, "TinkerSans")]),
        ),
        (*b"post", post),
    ])
}

/// A PDF of `objects`, numbered from 1 in order, the first its catalog, with
/// a cross-reference table, so that it opens without repair.
fn pdf(objects: &[String]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (index, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// A page of text in `TinkerSans`, a TrueType font the document does not
/// embed, its descriptor symbolic.
fn page() -> Vec<u8> {
    let content = "BT /F0 24 Tf 10 20 Td (HELLO) Tj ET";
    let widths = vec!["700"; 95].join(" ");
    pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 120 60] \
         /Resources << /Font << /F0 4 0 R >> >> /Contents 5 0 R >>"
            .to_string(),
        format!(
            "<< /Type /Font /Subtype /TrueType /BaseFont /TinkerSans \
             /FirstChar 32 /LastChar 126 /Widths [{widths}] /FontDescriptor 6 0 R >>"
        ),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
        "<< /Type /FontDescriptor /FontName /TinkerSans /Flags 4 \
         /FontBBox [0 0 700 700] /ItalicAngle 0 /Ascent 700 /Descent 0 \
         /CapHeight 700 /StemV 80 >>"
            .to_string(),
    ])
}

/// A fresh directory under the system's temporary one, for the test `name`.
fn fresh_root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "tinker-pdf-ffi-system-fonts-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("the root is made");
    root
}

/// A root holding [`face`] two directories below it, beside a file that is
/// no font by its name.
fn root_of_one_face(name: &str) -> PathBuf {
    let root = fresh_root(name);
    let directory = root.join("truetype").join("tinker");
    std::fs::create_dir_all(&directory).expect("the directories are made");
    std::fs::write(directory.join("TinkerSans.ttf"), face()).expect("the face is written");
    std::fs::write(root.join("README.txt"), b"a face for the C ABI's test")
        .expect("the note is written");
    root
}

/// `path` as the UTF-8 bytes a root crosses as.
fn utf8(path: &Path) -> &[u8] {
    path.to_str()
        .expect("the temporary directory is named in UTF-8")
        .as_bytes()
}

/// The document `bytes` open, through the C ABI.
fn open(bytes: &[u8]) -> *mut TpdfDocument {
    let mut doc: *mut TpdfDocument = ptr::null_mut();
    let status = unsafe { tpdf_document_open(bytes.as_ptr(), bytes.len(), &mut doc) };
    assert_eq!(status, TpdfStatus::Ok);
    doc
}

/// The pixels page 0 of `doc` inks — those whose red is below 250 — rendered
/// at 72 dpi in RGB, row by row within the bitmap's width.
fn ink(doc: *mut TpdfDocument) -> usize {
    let mut bitmap: *mut TpdfBitmap = ptr::null_mut();
    let status =
        unsafe { tpdf_page_render(doc, 0, 1.0, TpdfPixelFormat::Rgb8 as c_int, &mut bitmap) };
    assert_eq!(status, TpdfStatus::Ok);
    let (width, height, stride) = unsafe {
        (
            tpdf_bitmap_width(bitmap) as usize,
            tpdf_bitmap_height(bitmap) as usize,
            tpdf_bitmap_stride(bitmap),
        )
    };
    let mut len = 0usize;
    let data = unsafe { tpdf_bitmap_data(bitmap, &mut len) };
    assert!(!data.is_null() && len >= stride * height);
    let pixels = unsafe { std::slice::from_raw_parts(data, len) };
    let painted = (0..height)
        .flat_map(|row| pixels[row * stride..row * stride + width * 3].chunks_exact(3))
        .filter(|pixel| pixel[0] < 250)
        .count();
    unsafe { tpdf_bitmap_free(bitmap) };
    painted
}

/// The message the last refused call on this thread left.
fn last_error() -> String {
    let message = unsafe { tpdf_last_error_message() };
    assert!(!message.is_null(), "a refusal leaves a message");
    unsafe { CStr::from_ptr(message) }
        .to_string_lossy()
        .into_owned()
}

/// **A document can use system fonts** (FT-13.5): a page whose font no face
/// draws is blank, and inked once `tpdf_document_use_system_fonts` installs
/// the provider over a temporary root holding a face of that font's family —
/// the root crossing as its UTF-8 bytes and a length, from a buffer that
/// holds more than the root and no terminating NUL, so the length is what is
/// read.
#[test]
fn a_document_can_use_system_fonts() {
    let root = root_of_one_face("inked");
    let bytes = page();
    let doc = open(&bytes);
    assert_eq!(
        ink(doc),
        0,
        "without a face there is nothing to draw, in a bundled build too: the \
         font is symbolic, which the bundled faces decline"
    );

    let mut buffer = utf8(&root).to_vec();
    let len = buffer.len();
    buffer.extend_from_slice(b"/not-part-of-the-root");
    let roots = [buffer.as_ptr()];
    let lens = [len];
    let status = unsafe { tpdf_document_use_system_fonts(doc, roots.as_ptr(), lens.as_ptr(), 1) };
    assert_eq!(status, TpdfStatus::Ok);
    let painted = ink(doc);
    assert!(
        painted > 100,
        "the provider answers the font with the face its root holds: {painted} pixels"
    );
    assert_eq!(ink(doc), painted, "and again, the same face");

    unsafe { tpdf_document_free(doc) };
    let _ = std::fs::remove_dir_all(&root);
}

/// **Roots that cannot cross are refused, and the document keeps its
/// provider**: a null document; a null array with roots counted; a null root;
/// a root that is not UTF-8 — each `BadArgument`, its message naming what it
/// refused, and the page still drawn through the provider installed before.
/// No root at all is the system's directories, and is taken; that document
/// draws no page, so nothing of the machine's is read.
#[test]
fn roots_that_cannot_cross_are_refused_and_change_nothing() {
    let root = root_of_one_face("refused");
    let bytes = page();
    let doc = open(&bytes);
    let path = utf8(&root);
    let status = unsafe { tpdf_document_use_system_fonts(doc, &path.as_ptr(), &path.len(), 1) };
    assert_eq!(status, TpdfStatus::Ok);
    let painted = ink(doc);
    assert!(painted > 100, "{painted} pixels through the provider");

    let one = [path.as_ptr()];
    let length = [path.len()];
    let null_root = [ptr::null::<u8>()];
    let none = [0usize];
    let not_utf8 = [0x2F, 0xFF, 0xFE];
    let bad = [not_utf8.as_ptr()];
    let bad_length = [not_utf8.len()];
    let cases: [(
        &str,
        *mut TpdfDocument,
        *const *const u8,
        *const usize,
        &str,
    ); 5] = [
        (
            "a null document",
            ptr::null_mut(),
            one.as_ptr(),
            length.as_ptr(),
            "null document",
        ),
        (
            "a null roots array",
            doc,
            ptr::null(),
            length.as_ptr(),
            "null roots or root lengths array",
        ),
        (
            "a null lengths array",
            doc,
            one.as_ptr(),
            ptr::null(),
            "null roots or root lengths array",
        ),
        (
            "a null root",
            doc,
            null_root.as_ptr(),
            none.as_ptr(),
            "root 0 is null",
        ),
        (
            "a root that is not UTF-8",
            doc,
            bad.as_ptr(),
            bad_length.as_ptr(),
            "root 0 is not valid UTF-8",
        ),
    ];
    for (what, target, roots, lens, message) in cases {
        let status = unsafe { tpdf_document_use_system_fonts(target, roots, lens, 1) };
        assert_eq!(status, TpdfStatus::BadArgument, "{what}");
        assert_eq!(last_error(), message, "{what}");
        assert_eq!(ink(doc), painted, "{what} leaves the provider installed");
    }
    // The second root refused, the first not taken alone.
    let roots = [path.as_ptr(), not_utf8.as_ptr()];
    let lens = [path.len(), not_utf8.len()];
    let status = unsafe { tpdf_document_use_system_fonts(doc, roots.as_ptr(), lens.as_ptr(), 2) };
    assert_eq!(status, TpdfStatus::BadArgument);
    assert_eq!(last_error(), "root 1 is not valid UTF-8");
    assert_eq!(ink(doc), painted);
    unsafe { tpdf_document_free(doc) };

    let undrawn = open(&bytes);
    let status = unsafe { tpdf_document_use_system_fonts(undrawn, ptr::null(), ptr::null(), 0) };
    assert_eq!(
        status,
        TpdfStatus::Ok,
        "no root names the system's directories"
    );
    unsafe { tpdf_document_free(undrawn) };
    let _ = std::fs::remove_dir_all(&root);
}
