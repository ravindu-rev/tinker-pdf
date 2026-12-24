//! ED-36a: what becomes of an image under a rectangle.

use tinker_pdf::redact::{LineArtMode, RedactionOptions};
use tinker_pdf::Document;

mod redact_support;
mod render_support;
mod written_support;
use redact_support::{differing, redacted, sheet, streams};
use render_support::raw_stream;

/// A picture of four by four gray samples, which spell `text`.
fn picture(text: &str, entries: &str) -> Vec<u8> {
    assert_eq!(text.len(), 16);
    let entries =
        format!("/Type /XObject /Subtype /Image /Width 4 /Height 4 /BitsPerComponent 8 {entries}");
    raw_stream(&entries, text.as_bytes())
}

/// An image that goes takes with it what it was drawn with: the mask that has its outline,
/// its other sizes, the shapes that its coder kept apart and what a writer said of it. What
/// something else draws or names of that stays.
#[test]
fn what_a_scrubbed_image_was_drawn_with_goes_too() {
    let gray = "/ColorSpace /DeviceGray";
    let colours = "/ColorSpace [/Indexed /DeviceGray 9 11 0 R]";
    let image = format!(
        "{colours} /SMask 6 0 R /Alternates [<< /Image 7 0 R >> << /Image 8 0 R >>] \
         /Filter /JBIG2Decode /DecodeParms << /JBIG2Globals 9 0 R >> /Metadata 10 0 R"
    );
    let objects = [
        picture("the image itself", &image),
        picture("its very outline", gray),
        picture("its smaller size", gray),
        picture("one also visible", colours),
        raw_stream("", b"the shapes of it"),
        raw_stream("/Type /Metadata /Subtype /XML", b"what is said of it"),
        raw_stream("", b"every gray"),
    ];
    let content = "q 80 0 0 80 60 60 cm /Im0 Do Q q 40 0 0 40 0 0 cm /Im1 Do Q";
    let entries = "/Resources << /XObject << /Im0 5 0 R /Im1 8 0 R >> >>";
    let file = sheet(content, entries, &objects);
    let area = [70.0, 70.0, 90.0, 90.0];
    let options = RedactionOptions::default();
    let (after, report) = redacted("an image with a mask", &file, &[area], &options);
    assert_eq!((report.images, report.warnings.len()), (1, 0));
    let left = streams(&after);
    for gone in ["itself", "outline", "smaller", "shapes", "said"] {
        assert!(!left.contains(gone), "{gone}: {left}");
    }
    for kept in ["one also visible", "every gray"] {
        assert!(left.contains(kept), "{kept}: {left}");
    }

    let beside = [0.0, 100.0, 50.0, 150.0];
    let (after, report) = redacted("an image beside", &file, &[beside], &options);
    assert_eq!((report.images, report.warnings.len()), (0, 0));
    assert!(
        streams(&after).contains("its very outline"),
        "nothing was cut"
    );
}

/// An image that was masked, by another or by a colour of its own, hides nothing once it is
/// scrubbed: what stands behind it is seen where the mask let it be, and everywhere. One
/// that hid what is behind it still does.
#[test]
fn a_scrubbed_image_that_was_masked_hides_nothing() {
    let gray = "/ColorSpace /DeviceGray";
    let square = "0 0 1 rg 60 60 80 80 re f";
    let content = format!("{square} q 80 0 0 80 60 60 cm /Im0 Do Q");
    let entries = "/Resources << /XObject << /Im0 5 0 R >> >>";
    let area = [130.0, 130.0, 150.0, 150.0];
    let bare = sheet(square, "", &[]);
    let bare = Document::open(bare).expect("the fixture opens");
    let options = RedactionOptions {
        line_art: LineArtMode::Keep,
        ..RedactionOptions::default()
    };
    let decode = "/ImageMask true /BitsPerComponent 1 /Decode [1 0]";
    let stencil = format!("/Type /XObject /Subtype /Image /Width 4 /Height 4 {decode}");
    for (masked, hides) in [
        ("/SMask 6 0 R", false),
        ("/Mask 7 0 R", false),
        ("/Mask [97 120]", false),
        ("/Mask /None", true),
        ("", true),
    ] {
        let objects = [
            picture("the image itself", &format!("{gray} {masked}")),
            picture("its very outline", gray),
            raw_stream(&stencil, b"mask"),
        ];
        let file = sheet(&content, entries, &objects);
        let (after, report) = redacted("a masked image", &file, &[area], &options);
        assert_eq!((report.images, report.warnings.len()), (1, 0), "{masked}");
        let (hidden, _) = differing(&bare, &after, [60.0, 60.0, 140.0, 140.0]);
        assert_eq!(hidden, if hides { 80 * 80 } else { 0 }, "{masked}");
    }
}
