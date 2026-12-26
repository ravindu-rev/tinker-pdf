//! The faces a build carries, through the C ABI: `fonts::bundled` as the
//! provider it is, or none, and a page that embeds no face drawn as the
//! facade's own build draws it.

use std::ffi::c_int;
use std::path::Path;
use std::ptr;

use tinker_pdf::{Document, PixelFormat, RenderOptions};
use tinker_pdf_ffi::*;

/// A page's pixels, drawn through the C ABI.
fn drawn(document: *const TpdfDocument) -> Vec<u8> {
    let mut bitmap = ptr::null_mut();
    let status = unsafe {
        tpdf_page_render(
            document,
            0,
            1.0,
            TpdfPixelFormat::Rgb8 as c_int,
            &mut bitmap,
        )
    };
    assert_eq!(status, TpdfStatus::Ok);
    let mut len = 0;
    let data = unsafe { tpdf_bitmap_data(bitmap, &mut len) };
    let pixels = unsafe { std::slice::from_raw_parts(data, len) }.to_vec();
    unsafe { tpdf_bitmap_free(bitmap) };
    pixels
}

#[test]
fn a_build_hands_over_the_faces_it_carries_and_draws_with_them() {
    let mut faces = ptr::null_mut();
    assert_eq!(unsafe { tpdf_fonts_bundled(&mut faces) }, TpdfStatus::Ok);
    let carries = cfg!(any(feature = "bundled-fonts", feature = "cjk-fonts"));
    assert_eq!(!faces.is_null(), carries);

    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/simple-text.pdf");
    let bytes = std::fs::read(path).expect("a fixture reads");
    let facade = Document::open(&bytes[..]).expect("it opens");
    let page = facade.page(0).expect("it has a page");
    let options = RenderOptions {
        scale: 1.0,
        format: PixelFormat::Rgb8,
        ..RenderOptions::default()
    };
    let own = page.render(&options);
    // It embeds no face, so what is drawn is drawn with the build's.
    let inked = own.data.iter().any(|&byte| byte < 200);
    assert_eq!(inked, cfg!(feature = "bundled-fonts"));

    let mut document = ptr::null_mut();
    let status = unsafe { tpdf_document_open(bytes.as_ptr(), bytes.len(), &mut document) };
    assert_eq!(status, TpdfStatus::Ok);
    assert!(drawn(document) == own.data, "as the facade draws it");
    if carries {
        // The same faces handed over as a host's own.
        let mut with = ptr::null_mut();
        let status = unsafe { tpdf_document_with_fonts(document, faces, &mut with) };
        assert_eq!(status, TpdfStatus::Ok);
        assert!(drawn(with) == own.data, "the same faces, handed over");
        unsafe { tpdf_document_free(with) };
    }
    unsafe {
        tpdf_document_free(document);
        tpdf_font_provider_free(faces);
    }
}
