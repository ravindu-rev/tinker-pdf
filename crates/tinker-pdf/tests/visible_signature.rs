//! A visible signature: `SigningTarget::NewVisibleField` (12.7.4.5, 12.5.5).
//!
//! The roadmap row's exit criterion, clause by clause: the widget carries an
//! `/AP /N`; it **renders non-blank inside its rectangle** and nowhere else;
//! the signature **still verifies** — `Document::verify_signatures` answers
//! `Verified` over a `Matches` digest and a chain anchored to the signer's own
//! certificate; and the **`/ByteRange` covers the appearance**, shown two ways:
//! the appearance's object lies inside a covered span, and changing one byte
//! of what the seal draws turns the digest to `Differs`.
//!
//! # The signer, and what it is worth
//!
//! Verifying needs a real signature over the digest this engine computes when
//! it lays the file out, so the signer here is real, and `signer_support` says
//! what that shows and what it does not: it is still this engine agreeing with
//! its own reading of RFC 5652, and `docs/features/signatures.md` says so.
//!
//! # Injections
//!
//! Put back one at a time, `cargo test --no-fail-fast -p tinker-pdf --test
//! visible_signature`, 26 September 2026:
//!
//! | Defect | Fires (of 7) |
//! | --- | --- |
//! | the widget written with no `/AP` | 3 |
//! | the appearance drawn with no text (`lines` ignored) | 3 |
//! | the image left out of the appearance's resources | 1 |
//! | the invisible field's zero `/Rect` kept for the visible one | 3 |
//! | the seal's date written without its zone | 1 |
//! | a character the seal drew as `?` not reported | 1 |
//!
//! The image injection fired **zero** on its first run, and the reason is
//! worth keeping: a missing image draws ruling 2's neutral placeholder, which
//! is ink, and the assertion then counted ink. It now asks for the picture's
//! own two greys.
//!
//! The one clause no injection here can reach is the `/ByteRange`'s: the seal
//! is written by the same update as the signature dictionary, and there is no
//! plausible edit to this code that writes it anywhere else. What
//! `the_byte_range_covers_the_appearance` holds is the consequence — change a
//! byte of the seal and the digest differs — so a writer that one day moved
//! the appearance out of the signed update would fail it.

#![cfg(feature = "signing")]

use std::sync::Arc;

use tinker_pdf::{
    AnnotationKind, Chain, Coverage, Date, Document, DocumentDigest, FontProvider, Rect,
    RenderOptions, SignError, SignatureAppearance, SignatureCheck, SignatureImage, Signer,
    SigningRequest, SigningTarget, SimpleFontProvider, TrustAnchors, WarningKind, WriteMode,
    WriteOptions,
};
mod render_support;
use render_support::curvy_font;
mod signer_support;
use signer_support::{anchors, RsaSigner};
mod written_support;
use written_support::rewritten;

// ---- helpers ---------------------------------------------------------------

fn simple_text() -> Vec<u8> {
    std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/simple-text.pdf"
    ))
    .expect("testdata/simple-text.pdf")
}

fn incremental() -> WriteOptions {
    WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    }
}

/// Where the seal goes on page 0 of the A4 fixture: clear of its text.
const SEAL: Rect = Rect {
    x0: 300.0,
    y0: 100.0,
    x1: 540.0,
    y1: 180.0,
};

/// A 48 by 32 greyscale picture: a dark disc on a mid-grey ground.
fn picture() -> SignatureImage {
    let (width, height) = (48u32, 32u32);
    let mut data = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let (dx, dy) = (f64::from(x) - 24.0, f64::from(y) - 16.0);
            data.push(if dx * dx + dy * dy < 144.0 { 20 } else { 140 });
        }
    }
    SignatureImage::Gray8 {
        width,
        height,
        data,
    }
}

fn request<'a>(signer: &'a dyn Signer, appearance: SignatureAppearance) -> SigningRequest<'a> {
    let mut request = SigningRequest::new(
        SigningTarget::NewVisibleField {
            name: "Seal".to_string(),
            page: 0,
            rect: SEAL,
            appearance,
        },
        signer,
    );
    request.reserve = 4096;
    request.name = Some("Ada Lovelace".to_string());
    request.reason = Some("I approve this document".to_string());
    request.location = Some("London".to_string());
    request.signed_at = Some(Date {
        year: 2026,
        month: 9,
        day: 26,
        hour: 10,
        minute: 30,
        second: 0,
        utc_offset_minutes: Some(60),
    });
    request
}

/// The fixture signed under a seal drawn with `appearance`, held to the
/// validate-on-save helper as an update of it, over the bytes a reader gets.
#[track_caller]
fn signed(appearance: SignatureAppearance) -> (Vec<u8>, usize) {
    let original = simple_text();
    let signer = RsaSigner::committed();
    let bytes = Document::open(original.clone())
        .expect("the fixture opens")
        .editor()
        .save_signed(&incremental(), &request(&signer, appearance))
        .expect("signing succeeds");
    rewritten("simple-text.pdf, signed under a seal", &original, &bytes);
    (bytes, original.len())
}

/// The seal widget's `/AP /N` object number, found through the facade's
/// annotation model and the object model under it.
fn appearance_object(document: &Document) -> u32 {
    let page = document.page(0).expect("a page");
    let widget = page
        .annotations()
        .into_iter()
        .find(|a| a.kind == AnnotationKind::Widget && a.rect.2 > a.rect.0)
        .expect("a visible widget on page 0");
    assert!(widget.has_appearance, "the widget has an /AP /N");
    assert_eq!(
        widget.rect,
        (SEAL.x0, SEAL.y0, SEAL.x1, SEAL.y1),
        "in the rectangle asked for"
    );
    assert!(widget.flags.print() && !widget.flags.hidden() && !widget.flags.no_view());
    let cos = document.cos();
    let object = cos
        .get(widget.reference.expect("an indirect widget"))
        .expect("the widget object");
    let ap = cos.resolve_key(object.as_dict().expect("a dictionary"), cos.intern(b"AP"));
    ap.as_dict()
        .and_then(|ap| ap.get_ref(cos.intern(b"N")))
        .expect("/AP /N is a stream reference")
        .num
}

/// How many pixels inside `r` are not near-white.
fn inked(bitmap: &tinker_pdf::Bitmap, page_height: f64, r: Rect) -> usize {
    let components = bitmap.components();
    let mut count = 0;
    for y in (page_height - r.y1) as u32..(page_height - r.y0) as u32 {
        for x in r.x0 as u32..r.x1 as u32 {
            let at = y as usize * bitmap.stride + x as usize * components;
            if bitmap
                .data
                .get(at..at + 3)
                .is_some_and(|p| p.iter().any(|&c| c < 200))
            {
                count += 1;
            }
        }
    }
    count
}

/// Whether `r` holds [`picture`] rather than a flat stand-in for it: the
/// disc's near-black and the ground's mid-grey both, as grey pixels.
///
/// Counting ink alone cannot tell the picture from ruling 2's neutral
/// placeholder, which a missing image draws in its place.
fn shows_the_picture(bitmap: &tinker_pdf::Bitmap, page_height: f64, r: Rect) -> bool {
    let components = bitmap.components();
    let (mut disc, mut ground) = (0, 0);
    for y in (page_height - r.y1) as u32..(page_height - r.y0) as u32 {
        for x in r.x0 as u32..r.x1 as u32 {
            let at = y as usize * bitmap.stride + x as usize * components;
            if let Some(p) = bitmap.data.get(at..at + 3) {
                let grey = p[0] == p[1] && p[1] == p[2];
                if grey && p[0] < 50 {
                    disc += 1;
                } else if grey && (120..=160).contains(&p[0]) {
                    ground += 1;
                }
            }
        }
    }
    disc > 100 && ground > 100
}

// ---- the exit criterion ----------------------------------------------------

/// The signature over a document with a seal on it verifies, and covers the
/// whole file.
#[test]
fn a_visible_signature_verifies() {
    let (bytes, _) = signed(SignatureAppearance::with_image(picture()));
    let document = Document::open(bytes).expect("the signed file reopens");

    let signatures = document.signatures();
    assert_eq!(signatures.len(), 1);
    assert_eq!(signatures[0].coverage, Coverage::WholeFile);
    assert_eq!(signatures[0].field.as_deref(), Some("Seal"));

    let verdicts = document.verify_signatures(&anchors(), None);
    assert_eq!(verdicts.len(), 1);
    let verdict = &verdicts[0];
    assert_eq!(verdict.document_digest, DocumentDigest::Matches);
    assert_eq!(verdict.signature, SignatureCheck::Verified);
    assert!(
        matches!(verdict.chain, Chain::AnchoredTo { .. }),
        "{:?}",
        verdict.chain
    );
    assert!(verdict.is_trusted(), "{verdict:?}");
}

/// The appearance is an object of the signed update, and the `/ByteRange`
/// covers it: its offset is inside a covered span, and changing one byte of
/// what the seal draws is a change the signature detects.
#[test]
fn the_byte_range_covers_the_appearance() {
    let (bytes, original) = signed(SignatureAppearance::new());
    let document = Document::open(bytes.clone()).expect("reopens");
    let number = appearance_object(&document);

    let header = format!("\n{number} 0 obj");
    let at = bytes
        .windows(header.len())
        .position(|w| w == header.as_bytes())
        .expect("the appearance object is in the file");
    assert!(
        at >= original,
        "written by the signed update, not before it"
    );

    let spans = document.signatures()[0].spans.clone();
    let covered = |offset: usize| {
        spans
            .iter()
            .any(|s| (s.start as usize) <= offset && offset < s.end as usize)
    };
    let stream = bytes[at..]
        .windows(b"stream\n".len())
        .position(|w| w == b"stream\n")
        .map(|p| at + p + b"stream\n".len())
        .expect("its stream");
    let end = bytes[stream..]
        .windows(b"endstream".len())
        .position(|w| w == b"endstream")
        .map(|p| stream + p)
        .expect("its end");
    assert!(
        (at..end).all(covered),
        "every byte of the appearance object is covered"
    );

    // Tamper with the seal: one bit of the appearance's stream data, so the
    // seal draws something else and no offset in the file moves.
    let mut tampered = bytes.clone();
    tampered[stream] ^= 0x01;
    let document = Document::open(tampered).expect("still opens");
    let verdicts = document.verify_signatures(&TrustAnchors::new(), None);
    assert_eq!(
        verdicts[0].document_digest,
        DocumentDigest::Differs,
        "a changed seal is a changed document"
    );
    assert_eq!(verdicts[0].signature, SignatureCheck::Verified);
}

/// The seal draws inside its rectangle and nowhere it was not asked to.
///
/// Drawn twice: once with the synthetic face `render_support` builds standing
/// in for Helvetica, which is not embedded, so the text is ink; and once with
/// no face at all, where the image alone is what shows — which is the case a
/// host with no fonts would see.
#[test]
fn the_seal_renders_in_its_rectangle() {
    let (bytes, _) = signed(SignatureAppearance::with_image(picture()));
    let face: Arc<dyn FontProvider> = Arc::new(SimpleFontProvider::new(curvy_font()));
    let document = Document::open(bytes.clone())
        .expect("reopens")
        .with_fonts(face);
    let page = document.page(0).expect("a page");
    let height = page.size().1;
    let bitmap = page.render(&RenderOptions::default());

    let image_part = Rect {
        x0: SEAL.x0,
        y0: SEAL.y0,
        x1: SEAL.x0 + (SEAL.x1 - SEAL.x0) * 0.4,
        y1: SEAL.y1,
    };
    let text_part = Rect {
        x0: image_part.x1,
        ..SEAL
    };
    assert!(
        shows_the_picture(&bitmap, height, image_part),
        "the picture"
    );
    assert!(inked(&bitmap, height, text_part) > 200, "the text");
    let beside = Rect {
        x0: SEAL.x0,
        y0: SEAL.y1 + 2.0,
        x1: SEAL.x1,
        y1: SEAL.y1 + 40.0,
    };
    assert_eq!(inked(&bitmap, height, beside), 0, "nothing above it");

    // The same page drawn without the seal: the rectangle is empty there.
    let unsigned = Document::open(simple_text()).expect("opens");
    let page = unsigned.page(0).expect("a page");
    let bare = page.render(&RenderOptions::default());
    assert_eq!(inked(&bare, height, SEAL), 0, "the fixture leaves it blank");

    // No face at all: the picture still draws.
    let document = Document::open(bytes).expect("reopens");
    let page = document.page(0).expect("a page");
    let bitmap = page.render(&RenderOptions::default());
    assert!(shows_the_picture(&bitmap, height, image_part));
}

/// The seal says what the signature dictionary says.
#[test]
fn the_seal_text_is_the_requests_own() {
    let (bytes, _) = signed(SignatureAppearance::new());
    let document = Document::open(bytes).expect("reopens");
    let number = appearance_object(&document);
    let content = document
        .cos()
        .stream_decoded(tinker_pdf::ObjRef::new(number, 0))
        .expect("the appearance decodes");
    let content = String::from_utf8_lossy(&content);
    for line in [
        "(Digitally signed by Ada Lovelace) Tj",
        "(Date: 2026-09-26 10:30:00 +01:00) Tj",
        "(Reason: I approve this document) Tj",
        "(Location: London) Tj",
    ] {
        assert!(content.contains(line), "{line} in {content}");
    }
}

/// A JPEG is placed as it is, its size read from its own frame header.
#[test]
fn a_jpeg_seal_is_placed_as_it_is() {
    let jpeg = include_bytes!("cbz/source/page3.jpg").to_vec();
    let (bytes, _) = signed(SignatureAppearance::with_image(SignatureImage::Jpeg(
        jpeg.clone(),
    )));
    let document = Document::open(bytes.clone()).expect("reopens");
    assert!(
        bytes.windows(jpeg.len()).any(|w| w == jpeg.as_slice()),
        "the JPEG's bytes are in the file unchanged"
    );
    let verdicts = document.verify_signatures(&TrustAnchors::new(), None);
    assert_eq!(verdicts[0].signature, SignatureCheck::Verified);
    assert_eq!(verdicts[0].document_digest, DocumentDigest::Matches);
}

/// A JPEG file of four components under Adobe's marker holds the complement of
/// its ink (ISO/IEC 10918-6, 6.5.3), and the seal's image says so in its
/// `/Decode`; one without the marker takes none.
#[test]
fn a_seal_of_complemented_ink_is_placed_under_its_decode() {
    let marker = b"\xFF\xEE\x00\x0EAdobe\x00\x64\x00\x00\x00\x00\x00";
    let frame = b"\xFF\xC0\x00\x14\x08\x00\x08\x00\x08\x04\
                  \x01\x11\x00\x02\x11\x00\x03\x11\x00\x04\x11\x00\xFF\xD9";
    for (segments, complemented) in [(&[&marker[..], frame][..], true), (&[frame], false)] {
        let jpeg = [&b"\xFF\xD8"[..], &segments.concat()].concat();
        let (bytes, _) = signed(SignatureAppearance::with_image(SignatureImage::Jpeg(jpeg)));
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/ColorSpace /DeviceCMYK"));
        assert_eq!(
            text.contains("/Decode [1 0 1 0 1 0 1 0]"),
            complemented,
            "the marker or none"
        );
    }
}

/// Each refusal by name.
#[test]
fn a_seal_that_cannot_be_drawn_is_refused() {
    let signer = RsaSigner::committed();
    let attempt = |target: SigningTarget| {
        let mut request = request(&signer, SignatureAppearance::new());
        request.target = target;
        Document::open(simple_text())
            .expect("opens")
            .editor()
            .save_signed(&incremental(), &request)
    };
    let visible =
        |page: u32, rect: Rect, appearance: SignatureAppearance| SigningTarget::NewVisibleField {
            name: "Seal".to_string(),
            page,
            rect,
            appearance,
        };
    assert_eq!(
        attempt(visible(9, SEAL, SignatureAppearance::new())),
        Err(SignError::NoSuchPage(9))
    );
    assert_eq!(
        attempt(visible(
            0,
            Rect {
                x1: SEAL.x0,
                ..SEAL
            },
            SignatureAppearance::new()
        )),
        Err(SignError::RectUnusable)
    );
    assert_eq!(
        attempt(visible(
            0,
            SEAL,
            SignatureAppearance::with_image(SignatureImage::Jpeg(b"not a jpeg".to_vec()))
        )),
        Err(SignError::ImageUnusable)
    );
    assert_eq!(
        attempt(visible(
            0,
            SEAL,
            SignatureAppearance::with_image(SignatureImage::Rgb8 {
                width: 4,
                height: 4,
                data: vec![0; 47],
            })
        )),
        Err(SignError::ImageUnusable),
        "one sample short of 4 x 4 x 3"
    );
}

/// A character the seal's font cannot draw is drawn as `?` and named against
/// the widget (ruling 10).
#[test]
fn a_name_the_font_cannot_draw_is_reported() {
    let signer = RsaSigner::committed();
    let mut request = request(&signer, SignatureAppearance::new());
    request.name = Some("\u{674E}\u{767D}".to_string());
    let document = Document::open(simple_text()).expect("opens");
    let bytes = document
        .editor()
        .save_signed(&incremental(), &request)
        .expect("signed");
    let named: Vec<char> = document
        .warnings()
        .into_iter()
        .filter_map(|w| match w.kind {
            WarningKind::FieldCharacterUnrepresentable { character } => {
                assert!(w.object.is_some(), "named against the widget");
                Some(character)
            }
            _ => None,
        })
        .collect();
    assert_eq!(named, vec!['\u{674E}', '\u{767D}']);

    let reopened = rewritten(
        "simple-text.pdf, signed by a name the font cannot draw",
        simple_text(),
        bytes,
    );
    let verdicts = reopened.verify_signatures(&TrustAnchors::new(), None);
    assert_eq!(verdicts[0].signature, SignatureCheck::Verified);
}
