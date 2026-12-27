//! One reviewed golden per rendered surface the engine synthesises
//! (ROADMAP row K-08): appearances it draws for annotations and signatures,
//! pages it makes from other formats, the SVG it writes.
//!
//! `render_goldens.rs` holds one golden per operator family; this file holds
//! the surfaces by the same mechanism, `golden_support`'s — the header each
//! golden carries, its refusal of a field absent, blank or white space, the
//! byte-for-byte comparison and the writer — with a directory and ceilings of
//! its own. A surface is a whole synthesised page rather than one operator,
//! so its golden is larger than an operator's, and the operator families'
//! ceilings do not move for it. Every surface with text sets it in the test's
//! own face (`curvy_font`), never a face a build resolves by name, so one
//! golden serves the default and `bundled-fonts` builds and both run this file.
//!
//! A raster golden is a PPM with its header in `#` comment lines; an SVG
//! golden is the writer's output with its header in an XML comment after the
//! XML declaration, compared past that comment byte for byte.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

mod written_support;

use std::path::{Path, PathBuf};

#[cfg(feature = "ocr")]
use tinker_pdf::ocr::{add_text_layer, import};
use tinker_pdf::{
    Bitmap, Document, DocumentBuilder, ImageData, RenderOptions, RenderWarning, SvgOptions,
    WordBoxOptions, WriteMode, WriteOptions,
};
use tinker_pdf_cos::appearance::redaction_overlay;
use tinker_pdf_cos::{Dict, FormXObject, ObjRef, Rect, StampPlacement};

mod cbz_support;
mod golden_support;
mod look_support;
mod render_support;
mod surface_support;
use cbz_support::{rgb_png, zip, Damage, ZipFile};
use golden_support::{
    assert_small_enough, disagreement, goldens_in, ppm_mismatch, ppm_samples, read_header,
    read_svg_header, reviewer_and_date, svg_body, svg_mismatch, to_ppm, to_svg_golden, Golden,
    Header, HeaderError, UNREVIEWED_MARK,
};
use look_support::{
    annotated, annotated_in, curvy_objects, edited, page_file, pdf_file, stream_object, unlooked,
    FIRST_OBJECT,
};
use render_support::curvy_font;
use surface_support::{book_options, built, converted};

/// The most bytes one surface golden may be: a page of about 145 points
/// square at 72 dpi. A reviewer reads the whole picture against its clause.
const PER_SURFACE: u64 = 64 * 1024;

/// The most bytes the surface goldens may be altogether.
const ALL_SURFACES: u64 = 1024 * 1024;

/// A surface and the clause its golden draws.
struct Surface {
    /// The family, which is the golden's file name.
    name: &'static str,
    /// The clause the golden is read against.
    clause: &'static str,
    /// What the golden holds, made by this build.
    golden: Kind,
}

/// What a surface's golden holds.
enum Kind {
    /// A rendered page, held as a PPM.
    Raster {
        /// The surface, drawn by this build.
        draw: fn() -> Bitmap,
        /// The fewest non-background pixels it may paint: a blank golden
        /// matches a blank render forever.
        least_ink: usize,
    },
    /// The SVG a writer produces, held past its header comment.
    Svg {
        /// The surface, written by this build.
        write: fn() -> String,
    },
}

/// The surfaces, in the order their goldens are listed and reviewed.
///
/// Order-sensitive on purpose, as `render_goldens.rs`'s families are: a
/// surface dropped from the list is the failure this exists to make visible.
const SURFACES: &[Surface] = &[
    Surface {
        name: "annotation-appearances",
        clause: "ISO 32000-1 12.5.5, 12.5.6",
        golden: Kind::Raster {
            draw: annotation_appearances,
            // About half of what the page paints, 6 895 pixels.
            least_ink: 3400,
        },
    },
    Surface {
        name: "stamp-looks",
        clause: "ISO 32000-2 12.5.6.12; annotation-looks.md, Rubber stamps",
        golden: Kind::Raster {
            draw: stamp_looks,
            // About half of what the page paints, 11 844 pixels.
            least_ink: 5900,
        },
    },
    Surface {
        name: "icon-looks",
        clause: "ISO 32000-2 12.5.6.4, 12.5.6.15, 12.5.6.16; annotation-looks.md, Icons",
        golden: Kind::Raster {
            draw: icon_looks,
            // About half of what the page paints, 8 447 pixels.
            least_ink: 4200,
        },
    },
    Surface {
        name: "window-looks",
        clause: "ISO 32000-2 12.5.6.14, 12.5.6.22, 12.5.6.23; annotation-looks.md, \
                 Pop-up windows, Watermarks, Redactions",
        golden: Kind::Raster {
            draw: window_looks,
            // About half of what the page paints, 6 395 pixels.
            least_ink: 3200,
        },
    },
    Surface {
        name: "poster-looks",
        clause: "ISO 32000-2 12.5.6.17, 12.5.6.18, 12.5.6.20, 12.5.6.24, 13.6.2, 13.7.2; \
                 annotation-looks.md, Posters, A printer's mark, Icons",
        golden: Kind::Raster {
            draw: poster_looks,
            // About half of what the page paints, 13 681 pixels.
            least_ink: 6800,
        },
    },
    Surface {
        name: "cloud-looks",
        clause: "ISO 32000-2 12.5.4 Table 169; annotation-looks.md, Borders",
        golden: Kind::Raster {
            draw: cloud_looks,
            // About half of what the page paints, 10 224 pixels.
            least_ink: 5100,
        },
    },
    Surface {
        name: "border-looks",
        clause: "ISO 32000-2 12.5.2, 12.5.4 Table 168; annotation-looks.md, Borders",
        golden: Kind::Raster {
            draw: border_looks,
            // About half of what the page paints, 12 305 pixels.
            least_ink: 6100,
        },
    },
    Surface {
        name: "caption-looks",
        clause: "ISO 32000-2 12.5.6.7 Table 178; annotation-looks.md, A line's caption",
        golden: Kind::Raster {
            draw: caption_looks,
            // About half of what the page paints, 1 512 pixels.
            least_ink: 750,
        },
    },
    Surface {
        name: "caret-looks",
        clause: "ISO 32000-2 12.5.6.11 Table 183; annotation-looks.md, A caret's paragraph symbol",
        golden: Kind::Raster {
            draw: caret_looks,
            // About half of what the page paints, 620 pixels.
            least_ink: 310,
        },
    },
    Surface {
        name: "dimension-looks",
        clause: "ISO 32000-2 12.5.6.9 Table 181; annotation-looks.md, A dimension's caption",
        golden: Kind::Raster {
            draw: dimension_looks,
            // About half of what the page paints, 3 768 pixels.
            least_ink: 1800,
        },
    },
    #[cfg(feature = "signing")]
    Surface {
        name: "visible-signature",
        clause: "ISO 32000-1 12.7.4.5, 12.5.5",
        golden: Kind::Raster {
            draw: visible_signature,
            // About half of what the page paints, 2 867 pixels.
            least_ink: 1400,
        },
    },
    #[cfg(feature = "epub")]
    Surface {
        name: "epub-page",
        clause: "EPUB 3.3 3.2, 6.1, 6.3.1",
        golden: Kind::Raster {
            draw: epub_page,
            // About half of what the page paints, 1 306 pixels.
            least_ink: 650,
        },
    },
    #[cfg(feature = "html")]
    Surface {
        name: "html-page",
        clause: "HTML 15.3.3, 15.3.4, 15.3.6, 15.3.8",
        golden: Kind::Raster {
            draw: html_page,
            // About half of what the page paints, 1 124 pixels.
            least_ink: 560,
        },
    },
    #[cfg(feature = "markdown")]
    Surface {
        name: "markdown-page",
        clause: "CommonMark 0.31.2 4.2, 4.8, 5.2, 5.3, 6.2",
        golden: Kind::Raster {
            draw: markdown_page,
            // About half of what the page paints, 810 pixels.
            least_ink: 400,
        },
    },
    #[cfg(feature = "fb2")]
    Surface {
        name: "fb2-page",
        clause: "FictionBook 2.1 section, title, epigraph, p, emphasis",
        golden: Kind::Raster {
            draw: fb2_page,
            // About half of what the page paints, 609 pixels.
            least_ink: 300,
        },
    },
    #[cfg(feature = "svg")]
    Surface {
        name: "svg-page",
        clause: "SVG 1.1 8.3, 9.2, 9.3, 10.4, 11.3, 11.4, 13.2.2",
        golden: Kind::Raster {
            draw: svg_page,
            // About half of what the page paints, 3 441 pixels.
            least_ink: 1700,
        },
    },
    #[cfg(feature = "xps")]
    Surface {
        name: "xps-page",
        clause: "ECMA-388 11.1, 12.1, 13.1, 13.2, 13.5",
        golden: Kind::Raster {
            draw: xps_page,
            // About half of what the page paints, 5 178 pixels.
            least_ink: 2580,
        },
    },
    Surface {
        name: "to-svg",
        clause: "SVG 1.1 5.2, 5.7, 8.3, 11.3, 11.4, 14.3, 14.4, 14.5",
        golden: Kind::Svg { write: to_svg },
    },
    #[cfg(feature = "ocr")]
    Surface {
        name: "ocr-layer-alignment",
        clause: "ISO 32000-2 9.3.4, 9.3.6, 9.3.7, 9.4.4; hOCR 1.2 4.2",
        golden: Kind::Raster {
            draw: ocr_layer_alignment,
            // Not measured: the floor stands under what the page's
            // construction draws at the least, nine stroked word boxes of at
            // least 32 points of perimeter each, their nine baselines and the
            // scan's 32 glyphs.
            least_ink: 400,
        },
    },
];

/// The surfaces no person has read yet: exactly those whose golden's header
/// reads `reviewer: unreviewed`. A surface leaves this list when a person has
/// read its golden against its clause and put their name in it (H-73, and H-66
/// for the looks this engine states).
const UNREVIEWED: &[&str] = &[
    "annotation-appearances",
    "stamp-looks",
    "icon-looks",
    "window-looks",
    "poster-looks",
    "cloud-looks",
    "border-looks",
    "caption-looks",
    "caret-looks",
    "dimension-looks",
    "visible-signature",
    "epub-page",
    "html-page",
    "markdown-page",
    "fb2-page",
    "svg-page",
    "xps-page",
    "to-svg",
    "ocr-layer-alignment",
];

fn surfaces_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("goldens")
        .join("surfaces")
}

fn golden_path(surface: &Surface) -> PathBuf {
    let extension = match surface.golden {
        Kind::Raster { .. } => "ppm",
        Kind::Svg { .. } => "svg",
    };
    surfaces_dir().join(format!("{}.{extension}", surface.name))
}

/// Pixels that are not the white the page started as.
fn ink(bitmap: &Bitmap) -> usize {
    bitmap
        .data
        .chunks_exact(bitmap.components())
        .filter(|pixel| pixel.iter().any(|value| *value != 255))
        .count()
}

// ---- the surfaces -----------------------------------------------------------

/// The annotation page's size in points, and so in pixels at 72 dpi.
const ANNOTATION_PAGE: (f64, f64) = (140.0, 120.0);

/// The subtypes appearance synthesis draws from a design this repository
/// states, each as `DocumentEditor::add_annotation` is handed it with no
/// `/AP`: a line with an ending at each point, a polyline with its own two,
/// the three shapes, an ink path, the four text markups and a free text box,
/// laid out apart so that each is read on its own.
const ANNOTATIONS: [&str; 11] = [
    "<< /Type /Annot /Subtype /Line /Rect [0 0 140 120] /L [10 105 60 105] \
     /BS << /W 2 >> /C [0.8 0.1 0.1] /IC [0.1 0.3 0.9] /LE [/ClosedArrow /Square] >>",
    "<< /Type /Annot /Subtype /PolyLine /Rect [0 0 140 120] \
     /Vertices [75 95 95 112 115 95 132 110] /BS << /W 1.5 >> /C [0.1 0.5 0.2] \
     /IC [0.95 0.8 0.3] /LE [/Circle /OpenArrow] >>",
    "<< /Type /Annot /Subtype /Square /Rect [8 58 38 84] /BS << /W 2 >> \
     /C [0.8 0.1 0.1] /IC [0.95 0.8 0.3] >>",
    "<< /Type /Annot /Subtype /Circle /Rect [44 58 74 84] /BS << /W 2 >> \
     /C [0.1 0.3 0.9] /IC [0.7 0.9 0.7] >>",
    "<< /Type /Annot /Subtype /Polygon /Rect [0 0 140 120] \
     /Vertices [80 58 108 58 94 84] /BS << /W 1.5 >> /C [0.5 0.1 0.6] /IC [0.9 0.8 0.95] >>",
    "<< /Type /Annot /Subtype /Ink /Rect [0 0 140 120] /BS << /W 2 >> /C [0.2 0.2 0.2] \
     /InkList [[114 60 120 82 126 62 132 84]] >>",
    "<< /Type /Annot /Subtype /Highlight /Rect [0 0 140 120] /C [1 0.85 0.2] \
     /QuadPoints [8 50 38 50 8 38 38 38] >>",
    "<< /Type /Annot /Subtype /Underline /Rect [0 0 140 120] /C [0.1 0.3 0.9] \
     /QuadPoints [42 50 72 50 42 38 72 38] >>",
    "<< /Type /Annot /Subtype /StrikeOut /Rect [0 0 140 120] /C [0.8 0.1 0.1] \
     /QuadPoints [76 50 106 50 76 38 106 38] >>",
    "<< /Type /Annot /Subtype /Squiggly /Rect [0 0 140 120] /C [0.1 0.5 0.2] \
     /QuadPoints [110 50 134 50 110 38 134 38] >>",
    "<< /Type /Annot /Subtype /FreeText /Rect [8 4 132 32] /C [0.9 0.95 1] \
     /BS << /W 1 >> /DA (/Cv 9 Tf 0.1 0.1 0.4 rg) /Contents (Free text in the curvy face) >>",
];

/// The page of `document`, whose annotations the editor drew, rendered: the
/// file is held to have nothing wrong in it, and each annotation to have an
/// appearance.
fn drawn(name: &str, document: &Document) -> Bitmap {
    let document = written_support::authored(name, document.cos().bytes());
    let page = document.page(0).expect("the page");
    assert!(
        page.annotations().iter().all(|a| a.has_appearance),
        "{name}: each was given an appearance"
    );
    page.render(&RenderOptions::default())
}

/// 12.5.5 and 12.5.6: every annotation of [`ANNOTATIONS`], as the editor draws
/// it.
fn annotation_appearances() -> Bitmap {
    let annotations: Vec<String> = ANNOTATIONS.iter().map(|a| (*a).to_owned()).collect();
    let name = "annotation appearances";
    drawn(name, &annotated(name, ANNOTATION_PAGE, &[], &annotations))
}

/// The standard's fourteen rubber stamps (12.5.6.12), three to a row, in the
/// design's red and in a blue and a green of their own `/C`, and an image stamp
/// over its `/C` in the last place.
fn stamp_looks() -> Bitmap {
    const NAMES: [&str; 14] = [
        "Approved",
        "AsIs",
        "Confidential",
        "Departmental",
        "Draft",
        "Experimental",
        "Expired",
        "Final",
        "ForComment",
        "ForPublicRelease",
        "NotApproved",
        "NotForPublicRelease",
        "Sold",
        "TopSecret",
    ];
    let place = |index: usize| {
        let x = 1.0 + 60.0 * (index % 3) as f64;
        let y = 97.0 - 24.0 * (index / 3) as f64;
        format!("/Rect [{x} {y} {} {}]", x + 58.0, y + 22.0)
    };
    let mut objects: Vec<Vec<u8>> = NAMES
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let colour = ["", "/C [0.1 0.3 0.7]", "/C [0.1 0.45 0.2]"][index % 3];
            format!(
                "<< /Type /Annot /Subtype /Stamp /Name /{name} {colour} {} >>",
                place(index)
            )
            .into_bytes()
        })
        .collect();
    objects.push(format!("<< /C [0.9 0.9 0.8] {} >>", place(NAMES.len())).into_bytes());
    let file = page_file((180.0, 120.0), "", &objects);
    let document = edited("stamp looks", file, |editor| {
        for num in (FIRST_OBJECT..).take(NAMES.len()) {
            let dict = unlooked(editor, num);
            editor.add_annotation(0, dict).expect("the stamp is added");
        }
        // Two samples by two, a corner each, so that a flip or a turn shows.
        let image = editor
            .add_image(&ImageData::Rgb8 {
                width: 2,
                height: 2,
                data: &[200, 30, 30, 30, 30, 200, 30, 150, 30, 240, 200, 40],
            })
            .expect("the image is added");
        let dict = unlooked(editor, FIRST_OBJECT + NAMES.len() as u32);
        editor
            .add_image_stamp(0, dict, image)
            .expect("the image stamp is added");
    });
    drawn("stamp looks", &document)
}

/// Every icon a table of 12.5.6 names, 24 points square: a text annotation's
/// seven, and a file attachment's four with a sound's two, in the design's
/// colours and again in a dark blue, on which their marks are white. The last
/// place of the second row is an icon with nothing for a body.
fn icon_looks() -> Bitmap {
    const NAMES: [&[(&str, &str)]; 2] = [
        &[
            ("Text", "Note"),
            ("Text", "Comment"),
            ("Text", "Key"),
            ("Text", "Help"),
            ("Text", "NewParagraph"),
            ("Text", "Paragraph"),
            ("Text", "Insert"),
        ],
        &[
            ("FileAttachment", "PushPin"),
            ("FileAttachment", "Paperclip"),
            ("FileAttachment", "Graph"),
            ("FileAttachment", "Tag"),
            ("Sound", "Speaker"),
            ("Sound", "Mic"),
        ],
    ];
    let icon = |subtype: &str, name: &str, colour: &str, column: usize, row: usize| {
        let (x, y) = (1 + 26 * column, 91 - 29 * row);
        format!(
            "<< /Type /Annot /Subtype /{subtype} /Name /{name} {colour} \
             /Rect [{x} {y} {} {}] >>",
            x + 24,
            y + 24
        )
    };
    let mut annotations = vec![icon("Text", "Comment", "/C []", 6, 1)];
    for (block, colour) in ["", "/C [0.1 0.25 0.5]"].into_iter().enumerate() {
        for (row, names) in NAMES.iter().enumerate() {
            for (column, (subtype, name)) in names.iter().enumerate() {
                annotations.push(icon(subtype, name, colour, column, 2 * block + row));
            }
        }
    }
    let name = "icon looks";
    drawn(name, &annotated(name, (182.0, 118.0), &[], &annotations))
}

/// A pop-up's window over the note it opens for; two marks for redaction, one
/// of them turned; what two redactions leave, a line of text over the fill and
/// a text repeated until its region is full; and two watermarks. A pop-up has
/// no appearance of its own (12.5.6.14) and what a redaction leaves is the
/// page's, so both are stamped on it.
fn window_looks() -> Bitmap {
    let objects = [
        "<< /Type /Annot /Subtype /Text /Rect [0 0 9 9] /T (Ada) /M (D:20260131) \
         /Contents (The sum of the last row is not the total) >>",
        "<< /Type /Annot /Subtype /Popup /Rect [2 62 106 118] /Parent 7 0 R >>",
        "<< /Subtype /Redact /Rect [2 34 62 58] /QuadPoints [2 58 62 58 2 47 62 47 \
         2 45 42 45 2 34 42 34] /IC [0 0 0] /OverlayText (Gone) >>",
        "<< /Subtype /Redact /Rect [66 34 122 58] /IC [0.85 0.85 0.9] /OverlayText (b 6) \
         /Repeat true /DA (/Cv 8 Tf 0.6 0 0 rg) >>",
        "<< /Type /Annot /Subtype /Redact /Rect [110 62 178 118] /QuadPoints [110 118 178 118 \
         110 104 178 104 115 80 163 98 120 66 168 84] >>",
        "<< /Type /Annot /Subtype /Watermark /Rect [126 2 178 60] /Contents (DRAFT) >>",
        "<< /Type /Annot /Subtype /Watermark /Rect [2 2 122 31] /C [0.6 0.7 0.95] \
         /Contents (Not for\\nprint) >>",
    ]
    .map(|text| text.as_bytes().to_vec());
    let file = page_file((180.0, 120.0), "/DA (/Cv 9 Tf 0 g)", &objects);
    let document = edited("window looks", file, |editor| {
        let popup = ObjRef::new(FIRST_OBJECT + 1, 0);
        let mut left = vec![editor.add_popup_window(popup).expect("it has a window")];
        for (num, rect) in [(2, [2.0, 34.0, 62.0, 58.0]), (3, [66.0, 34.0, 122.0, 58.0])] {
            let [x0, y0, x1, y1] = rect;
            let dict = unlooked(editor, FIRST_OBJECT + num);
            let overlay = redaction_overlay(editor, &dict, Rect { x0, y0, x1, y1 })
                .expect("it leaves an overlay");
            left.push(editor.add_drawn(overlay));
        }
        for form in left {
            editor
                .stamp(0, form, StampPlacement::Over)
                .expect("it is on the page");
        }
        for num in 4..7 {
            let dict = unlooked(editor, FIRST_OBJECT + num);
            editor.add_annotation(0, dict).expect("it is added");
        }
    });
    drawn("window looks", &document)
}

/// Posters, and a printer's marks. The first row: a movie with no poster of its
/// own, one whose image is turned a quarter clockwise, a screen's icon inside
/// its border, and a screen turned a quarter counter-clockwise. The second: a 3D
/// artwork in its view box, rich media that is a sound and one that is a 3D
/// artwork, and a projection. The third: a registration target, a colour bar
/// over a mark whose name is lettered, and a colour bar down a higher box.
fn poster_looks() -> Bitmap {
    let objects = [
        stream_object(
            "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceRGB \
             /BitsPerComponent 8",
            &[200, 30, 30, 30, 30, 200, 30, 150, 30, 240, 200, 40],
        ),
        stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 30 12]",
            b"0.2 0.4 0.7 rg 0 0 30 12 re f 0.95 0.75 0.2 rg 2 2 m 14 6 l 2 10 l f",
        ),
    ];
    let place = |x: u32, y: u32, width: u32, height: u32| {
        format!("/Rect [{x} {y} {} {}]", x + width, y + height)
    };
    let (image, icon) = (FIRST_OBJECT, FIRST_OBJECT + 1);
    let annotations = [
        format!("/Subtype /Movie {}", place(2, 82, 42, 36)),
        format!(
            "/Subtype /Movie {} /Movie << /Poster {image} 0 R /Aspect [3 2] /Rotate 90 >>",
            place(47, 82, 42, 36)
        ),
        format!(
            "/Subtype /Screen {} /BS << /W 2 >> /MK << /BG [0.9 0.95 0.9] /BC [0 0.45 0.2] \
             /I {icon} 0 R >>",
            place(92, 82, 42, 36)
        ),
        format!(
            "/Subtype /Screen {} /MK << /BG [0.95 0.9 0.8] /R 90 >>",
            place(137, 82, 42, 36)
        ),
        format!(
            "/Subtype /3D {} /3DV << /BG << /C [1 0.95 0.8] >> >> /3DB [-13 -18 21 14] \
             /C [0.45 0.5 0.6]",
            place(2, 42, 42, 36)
        ),
        format!(
            "/Subtype /RichMedia {} /RichMediaContent << /Configurations [<< /Subtype /Sound >>] >>",
            place(47, 42, 42, 36)
        ),
        format!(
            "/Subtype /RichMedia {} /RichMediaContent << /Configurations [<< /Subtype /3D >>] >> \
             /BS << /W 2 /S /D /D [4 2] >>",
            place(92, 42, 42, 36)
        ),
        format!("/Subtype /Projection {}", place(140, 42, 36, 36)),
        format!(
            "/Subtype /PrinterMark {} /MN /RegistrationTarget",
            place(2, 2, 36, 36)
        ),
        format!(
            "/Subtype /PrinterMark {} /MN /ColorBar",
            place(44, 24, 110, 12)
        ),
        format!(
            "/Subtype /PrinterMark {} /MN /TrimMarks",
            place(44, 4, 110, 12)
        ),
        format!(
            "/Subtype /PrinterMark {} /MN /ColorBar",
            place(164, 3, 10, 33)
        ),
    ]
    .map(|entries| format!("<< /Type /Annot {entries} >>"));
    let name = "poster looks";
    drawn(
        name,
        &annotated(name, (180.0, 120.0), &objects, &annotations),
    )
}

/// Cloudy borders. The first row: a square of intensity 1, one filled of
/// intensity 2 and a circle. The second: a polygon with a corner that turns
/// inwards, a dashed square over a text box, and a polygon that crosses itself.
fn cloud_looks() -> Bitmap {
    let annotations = [
        "/Subtype /Square /Rect [2 62 54 108] /C [0.8 0.1 0.1] /BE << /S /C /I 1 >>",
        "/Subtype /Square /Rect [56 62 108 108] /C [0.1 0.2 0.6] /IC [0.85 0.9 1] \
         /BS << /W 2 >> /BE << /S /C /I 2 >>",
        "/Subtype /Circle /Rect [110 62 158 108] /C [0.1 0.45 0.2] /IC [0.9 1 0.9] \
         /BE << /S /C /I 1.2 >>",
        "/Subtype /Polygon /Rect [2 2 54 58] /Vertices [9 9 47 9 47 51 28 27 9 51] \
         /C [0.5 0 0.5] /IC [1 0.92 1] /BE << /S /C /I 1 >>",
        "/Subtype /Square /Rect [56 32 108 58] /BS << /S /D /D [4 2] >> /C [0 0 0] \
         /BE << /S /C /I 1.2 >>",
        "/Subtype /FreeText /Rect [56 2 108 29] /DA (/Cv 8 Tf 0 0.3 0.6 rg) \
         /C [1 0.96 0.8] /Contents (Cloud) /Q 1 /BE << /S /C /I 0.8 >>",
        "/Subtype /Polygon /Rect [110 2 158 58] /Vertices [116 8 152 52 152 8 116 52] \
         /C [0 0 0] /IC [1 1 0.75] /BE << /S /C /I 0.8 >>",
    ]
    .map(|entries| format!("<< /Type /Annot {entries} >>"));
    let name = "cloud looks";
    drawn(name, &annotated(name, (160.0, 110.0), &[], &annotations))
}

/// Borders by their style. The first row: a beveled box, an inset one and an
/// underlined one. The second: a beveled circle, an inset one and a box with
/// rounded corners. The third: a beveled text box, a dashed one with rounded
/// corners and an inset poster.
fn border_looks() -> Bitmap {
    let place = |column: u32, row: u32| {
        let (x, y) = (3 + 49 * column, 75 - 36 * row);
        format!("/Rect [{x} {y} {} {}]", x + 45, y + 32)
    };
    let shape = "/C [0.15 0.2 0.35] /IC [0.55 0.75 0.9]";
    let text = "/DA (/Cv 8 Tf 0.1 0.3 0.5 rg) /C [0.9 0.95 1] /Contents (Edge) /Q 1";
    let annotations = [
        format!(
            "/Subtype /Square {} {shape} /BS << /W 3 /S /B >>",
            place(0, 0)
        ),
        format!(
            "/Subtype /Square {} {shape} /BS << /W 3 /S /I >>",
            place(1, 0)
        ),
        format!(
            "/Subtype /Square {} {shape} /BS << /W 3 /S /U >>",
            place(2, 0)
        ),
        format!(
            "/Subtype /Circle {} {shape} /BS << /W 3 /S /B >>",
            place(0, 1)
        ),
        format!(
            "/Subtype /Circle {} {shape} /BS << /W 3 /S /I >>",
            place(1, 1)
        ),
        format!("/Subtype /Square {} {shape} /Border [14 8 2]", place(2, 1)),
        format!(
            "/Subtype /FreeText {} {text} /BS << /W 2 /S /B >>",
            place(0, 2)
        ),
        format!(
            "/Subtype /FreeText {} {text} /Border [8 8 2 [6 3 2 3]]",
            place(1, 2)
        ),
        format!(
            "/Subtype /Movie {} /C [0.8 0.8 0.75] /BS << /W 2 /S /I >>",
            place(2, 2)
        ),
    ]
    .map(|entries| format!("<< /Type /Annot {entries} >>"));
    let name = "border looks";
    drawn(name, &annotated(name, (149.0, 110.0), &[], &annotations))
}

/// Lines with captions. From the top: one in its line between two arrowheads, one
/// on top of its line, two lines of text in a line that rises, and a dimension with
/// its leader lines and a caption moved to the right; and up the left side one in a
/// line that is upright.
fn caption_looks() -> Bitmap {
    let line = |entries: &str| {
        format!(
            "<< /Type /Annot /Subtype /Line /Rect [0 0 130 90] /Cap true \
             /BS << /W 1 >> {entries} >>"
        )
    };
    let annotations = [
        "/L [22 80 124 80] /Contents (Edge) /DA (/Cv 9 Tf 0.6 0.1 0.1 rg) /C [0.6 0.1 0.1] \
         /IC [0.6 0.1 0.1] /LE [/ClosedArrow /ClosedArrow]",
        "/L [124 62 22 62] /Contents (On top) /CP /Top /DA (/Cv 9 Tf 0.1 0.2 0.6 rg) \
         /C [0.1 0.2 0.6] /LE [/Butt /Butt]",
        "/L [22 32 124 52] /Contents (Two\nlines) /DA (/Cv 7 Tf 0 0.4 0.2 rg) /C [0 0.4 0.2]",
        "/L [24 6 120 6] /LL -14 /LLE 4 /LLO 2 /Contents (96) /CO [12 0] \
         /DA (/Cv 9 Tf 0 g) /C [0.3 0.3 0.3] /LE [/OpenArrow /OpenArrow]",
        "/L [9 86 9 4] /Contents (Upright) /DA (/Cv 8 Tf 0.4 0.1 0.5 rg) /C [0.4 0.1 0.5]",
    ]
    .map(line);
    let name = "caption looks";
    drawn(name, &annotated(name, (130.0, 90.0), &[], &annotations))
}

/// Three carets: one with a paragraph symbol, one without, and one whose box is
/// narrow for its symbol.
fn caret_looks() -> Bitmap {
    let caret = |entries: &str| format!("<< /Type /Annot /Subtype /Caret {entries} >>");
    let annotations = [
        "/Rect [2 2 42 38] /C [0.1 0.3 0.6] /Sy /P",
        "/Rect [44 2 60 38] /C [0.1 0.3 0.6] /Sy /None",
        "/Rect [62 2 78 38] /C [0.6 0.1 0.1] /Sy /P",
    ]
    .map(caret);
    let name = "caret looks";
    drawn(name, &annotated(name, (80.0, 40.0), &[], &annotations))
}

/// Dimensions with their captions. Above, a floor of three parts whose area stands in
/// the wider of its two arms, and a dark one with its own in white; below, a way whose
/// length is on top of the longest of its sides, and one over an arch.
fn dimension_looks() -> Bitmap {
    let shape = |(subtype, entries): (&str, &str)| {
        format!(
            "<< /Type /Annot /Subtype /{subtype} /IT /{subtype}Dimension /Rect [0 0 130 90] \
             /BS << /W 1 >> {entries} >>"
        )
    };
    let annotations = [
        (
            "Polygon",
            "/Vertices [6 46 64 46 64 84 36 84 36 58 22 58 22 84 6 84] /Contents (42) \
             /C [0.2 0.3 0.6] /IC [0.85 0.9 1]",
        ),
        (
            "Polygon",
            "/Vertices [72 50 126 50 126 86] /Contents (7) /C [0.1 0.2 0.1] /IC [0.1 0.35 0.2]",
        ),
        (
            "PolyLine",
            "/Vertices [6 8 14 36 50 14 58 20] /Contents (Way) /DA (/Cv 8 Tf 0.6 0.1 0.1 rg) \
             /C [0.6 0.1 0.1] /LE [/None /OpenArrow]",
        ),
        (
            "PolyLine",
            "/Path [[72 6] [82 38 114 38 124 6]] /Contents (Two\nlines) \
             /DA (/Cv 6 Tf 0.1 0.2 0.6 rg) /C [0.4 0.1 0.5]",
        ),
    ]
    .map(shape);
    let name = "dimension looks";
    let form = "/DA (/Cv 0 Tf 0 g)";
    drawn(
        name,
        &annotated_in(name, (130.0, 90.0), form, &[], &annotations),
    )
}

/// [`surface_support::visible_signature`]'s page, rendered with its widget.
#[cfg(feature = "signing")]
fn visible_signature() -> Bitmap {
    surface_support::visible_signature()
        .page(0)
        .expect("the page")
        .render(&RenderOptions::default())
}

// ---- pages made from other formats --------------------------------------------

/// The one page of a synthesised document, rendered, after checking that the
/// sample is what it is meant to be: a document of its format that fits one
/// page, with nothing in it a reader is told was dropped.
fn only_page(name: &str, document: &Document) -> Bitmap {
    assert_eq!(document.page_count(), 1, "{name}: the sample fits one page");
    let report = document
        .archive()
        .expect("a synthesised document has a report");
    assert!(
        report.warnings().is_empty(),
        "{name}: the sample is not clean: {:?}",
        report.warnings()
    );
    document
        .page(0)
        .expect("the page")
        .render(&RenderOptions::default())
}

/// OCF 3.3's container document, naming the one package.
const CONTAINER_XML: &str = concat!(
    r#"<?xml version="1.0" encoding="utf-8"?>"#,
    r#"<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">"#,
    r#"<rootfiles><rootfile full-path="EPUB/package.opf" "#,
    r#"media-type="application/oebps-package+xml"/></rootfiles></container>"#
);

/// A book of one chapter whose every character is set in its own embedded
/// face: the package, a navigation document, the chapter and `curvy_font`
/// as `font/ttf`, a core media type (3.2), named by the chapter's
/// `@font-face`.
fn epub_sample() -> Vec<u8> {
    let package = concat!(
        r#"<?xml version="1.0" encoding="utf-8"?>"#,
        r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">"#,
        r#"<metadata xmlns:dc="http://purl.org/dc/elements/1.1/">"#,
        r#"<dc:identifier id="id">urn:uuid:5a1d0c62-8d0e-4c1b-9f4a-0b7c3e2d1a90</dc:identifier>"#,
        r#"<dc:title>A Sample Book</dc:title><dc:language>en</dc:language>"#,
        r#"<meta property="dcterms:modified">2026-11-13T00:00:00Z</meta></metadata>"#,
        r#"<manifest>"#,
        r#"<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>"#,
        r#"<item id="c1" href="chapter.xhtml" media-type="application/xhtml+xml"/>"#,
        r#"<item id="face" href="fonts/curvy.ttf" media-type="font/ttf"/>"#,
        r#"</manifest><spine><itemref idref="c1"/></spine></package>"#
    );
    let nav = concat!(
        r#"<?xml version="1.0" encoding="utf-8"?>"#,
        r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">"#,
        r#"<head><title>Contents</title></head><body><nav epub:type="toc"><ol>"#,
        r#"<li><a href="chapter.xhtml">Chapter One</a></li></ol></nav></body></html>"#
    );
    let chapter = concat!(
        r#"<?xml version="1.0" encoding="utf-8"?>"#,
        r#"<html xmlns="http://www.w3.org/1999/xhtml" xml:lang="en" lang="en"><head>"#,
        r#"<title>Chapter One</title><style>"#,
        r#"@font-face { font-family: "Curvy"; src: url(fonts/curvy.ttf) format("truetype"); } "#,
        r#"body { margin: 0; font-family: "Curvy"; } "#,
        r#"h1 { font-size: 1.6em; margin: 0 0 0.5em 0; color: #1f3a93; } "#,
        r#"p { margin: 0; text-indent: 1em; text-align: justify; }"#,
        r#"</style></head><body><h1>Chapter 1</h1>"#,
        r#"<p>The road ran on through the hills, and the rain came down.</p>"#,
        r#"<p>Then it stopped.</p></body></html>"#
    );
    let files = [
        ZipFile::stored("mimetype", b"application/epub+zip"),
        ZipFile::deflated("META-INF/container.xml", CONTAINER_XML.as_bytes()),
        ZipFile::deflated("EPUB/package.opf", package.as_bytes()),
        ZipFile::deflated("EPUB/nav.xhtml", nav.as_bytes()),
        ZipFile::deflated("EPUB/chapter.xhtml", chapter.as_bytes()),
        ZipFile::deflated("EPUB/fonts/curvy.ttf", &curvy_font()),
    ];
    zip(&files, Damage::None)
}

/// EPUB 3.3 6.1 and 6.3.1: the chapter, an XHTML content document, laid out
/// with its style sheet into the book box, its text in the face the book
/// embeds (3.2) and no other.
fn epub_page() -> Bitmap {
    let document = converted(
        "epub page",
        Document::open_with(epub_sample(), &book_options(false)).expect("the book opens"),
    );
    only_page("epub-page", &document)
}

/// [`surface_support::html_page`], rendered.
fn html_page() -> Bitmap {
    only_page("html-page", &surface_support::html_page())
}

/// [`surface_support::markdown_page`], rendered.
#[cfg(feature = "markdown")]
fn markdown_page() -> Bitmap {
    only_page("markdown-page", &surface_support::markdown_page())
}

/// [`surface_support::fb2_page`], rendered.
fn fb2_page() -> Bitmap {
    only_page("fb2-page", &surface_support::fb2_page())
}

/// The SVG sample's page, in points: the document's own `width` and `height`
/// of 160 by 128 CSS pixels, which a standalone SVG's page is, its `viewBox`
/// making one user unit a point.
const SVG_PAGE: (f64, f64) = (120.0, 96.0);

/// [`surface_support::svg_page`], rendered, on a page the document's own
/// size.
fn svg_page() -> Bitmap {
    let document = surface_support::svg_page();
    let page = document.page(0).expect("page one");
    assert_eq!(page.size(), SVG_PAGE, "the page is the document's own size");
    only_page("svg-page", &document)
}

/// ECMA-388's 1.0 namespace, which every fixed-payload part here is in.
const XPS_NS: &str = "http://schemas.microsoft.com/xps/2005/06";

/// A package of one fixed page whose text is set in its own font part: a
/// `Path` filled with a solid colour and stroked (11.1, 13.1), one filled with
/// a linear gradient (13.5), one filled with a picture (13.2) and a `Glyphs`
/// run (12.1) in `curvy_font`, a plain OpenType part (9.1.7).
fn xps_sample() -> Vec<u8> {
    let picture: Vec<u8> = (0..8u32)
        .flat_map(|y| {
            (0..8u32).flat_map(move |x| {
                if (x + y) % 2 == 0 {
                    [40u8, 40, 160]
                } else {
                    [240u8, 220, 120]
                }
            })
        })
        .collect();
    let page = format!(
        concat!(
            r#"<FixedPage xmlns="{ns}" Width="160" Height="128" xml:lang="en-US">"#,
            r##"<Path Data="M 8,8 L 72,8 L 72,56 L 8,56 Z" Fill="#FF3366CC" "##,
            r##"Stroke="#FF1A1A1A" StrokeThickness="3"/>"##,
            r#"<Path Data="M 84,8 L 152,8 L 152,56 L 84,56 Z"><Path.Fill>"#,
            r#"<LinearGradientBrush MappingMode="Absolute" StartPoint="84,8" EndPoint="152,56">"#,
            r#"<LinearGradientBrush.GradientStops>"#,
            r##"<GradientStop Color="#FFFFC107" Offset="0"/><GradientStop Color="#FF2E7D32" Offset="1"/>"##,
            r#"</LinearGradientBrush.GradientStops></LinearGradientBrush></Path.Fill></Path>"#,
            r#"<Path Data="M 8,68 L 48,68 L 48,108 L 8,108 Z"><Path.Fill>"#,
            r#"<ImageBrush ImageSource="/Resources/picture.png" Viewbox="0,0,8,8" "#,
            r#"ViewboxUnits="Absolute" Viewport="8,68,40,40" ViewportUnits="Absolute"/>"#,
            r#"</Path.Fill></Path>"#,
            r##"<Glyphs OriginX="60" OriginY="98" FontRenderingEmSize="18" "##,
            r##"FontUri="/Resources/curvy.ttf" UnicodeString="XPS text" Fill="#FF202020"/>"##,
            r#"</FixedPage>"#
        ),
        ns = XPS_NS
    );
    let types = concat!(
        r#"<?xml version="1.0" encoding="utf-8"?>"#,
        r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
        r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
        r#"<Default Extension="fdseq" ContentType="application/vnd.ms-package.xps-fixeddocumentsequence+xml"/>"#,
        r#"<Default Extension="fdoc" ContentType="application/vnd.ms-package.xps-fixeddocument+xml"/>"#,
        r#"<Default Extension="fpage" ContentType="application/vnd.ms-package.xps-fixedpage+xml"/>"#,
        r#"<Default Extension="png" ContentType="image/png"/>"#,
        r#"<Default Extension="ttf" ContentType="application/vnd.ms-opentype"/>"#,
        r#"</Types>"#
    );
    let rels = format!(
        concat!(
            r#"<?xml version="1.0" encoding="utf-8"?>"#,
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
            r#"<Relationship Type="{ns}/fixedrepresentation" Target="/Sequence.fdseq" Id="R0"/>"#,
            r#"</Relationships>"#
        ),
        ns = XPS_NS
    );
    let page_rels = concat!(
        r#"<?xml version="1.0" encoding="utf-8"?>"#,
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
        r#"<Relationship Type="http://schemas.microsoft.com/xps/2005/06/required-resource" "#,
        r#"Target="/Resources/curvy.ttf" Id="R1"/>"#,
        r#"<Relationship Type="http://schemas.microsoft.com/xps/2005/06/required-resource" "#,
        r#"Target="/Resources/picture.png" Id="R2"/>"#,
        r#"</Relationships>"#
    );
    let sequence = format!(
        r#"<FixedDocumentSequence xmlns="{XPS_NS}"><DocumentReference Source="/Document.fdoc"/></FixedDocumentSequence>"#
    );
    let document = format!(
        r#"<FixedDocument xmlns="{XPS_NS}"><PageContent Source="/Pages/1.fpage"/></FixedDocument>"#
    );
    let files = [
        ZipFile::deflated("_rels/.rels", rels.as_bytes()),
        ZipFile::deflated("Sequence.fdseq", sequence.as_bytes()),
        ZipFile::deflated("Document.fdoc", document.as_bytes()),
        ZipFile::deflated("Pages/1.fpage", page.as_bytes()),
        ZipFile::deflated("Pages/_rels/1.fpage.rels", page_rels.as_bytes()),
        ZipFile::deflated("Resources/curvy.ttf", &curvy_font()),
        ZipFile::deflated("Resources/picture.png", &rgb_png(8, 8, &picture)),
        ZipFile::deflated("[Content_Types].xml", types.as_bytes()),
    ];
    zip(&files, Damage::None)
}

/// ECMA-388: the package's one fixed page, its text drawn from the package's
/// own font part.
fn xps_page() -> Bitmap {
    let document = converted(
        "xps page",
        Document::open(xps_sample()).expect("the package opens"),
    );
    only_page("xps-page", &document)
}

// ---- the SVG the writer produces ----------------------------------------------

/// The `to_svg` page's size in points.
const TO_SVG_PAGE: (u32, u32) = (120, 90);

/// A one-page file of everything `Page::to_svg` maps: a filled path and a
/// stroked curve, a line of text in `curvy_font` embedded as objects 4 to 6,
/// an image (object 8), a fill under a clip, a transparency group drawn at
/// half opacity (object 9) and a fill under a luminosity soft mask whose
/// group is object 10.
fn to_svg_fixture() -> Vec<u8> {
    let (width, height) = TO_SVG_PAGE;
    let content = "0.15 0.35 0.75 rg 8 46 40 34 re f\n\
                   0.8 0.2 0.1 RG 2 w 1 J 8 8 m 30 44 60 0 112 28 c S\n\
                   BT /Cv 16 Tf 0.1 0.1 0.1 rg 56 66 Td (Svg) Tj ET\n\
                   q 22 0 0 22 92 58 cm /Im Do Q\n\
                   q 56 30 26 26 re W n 0.2 0.6 0.3 rg 50 24 40 40 re f Q\n\
                   q /Half gs /Grp Do Q\n\
                   q /Soft gs 0.95 0.6 0.1 rg 92 30 20 20 re f Q";
    // Four by four pixels of four colours, a quadrant each.
    let samples: Vec<u8> = (0..4u32)
        .flat_map(|y| {
            (0..4u32).flat_map(move |x| match (x < 2, y < 2) {
                (true, true) => [200u8, 30, 30],
                (false, true) => [30, 160, 60],
                (true, false) => [40, 60, 200],
                (false, false) => [240, 200, 40],
            })
        })
        .collect();
    let mut bodies: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] /Contents 7 0 R \
             /Resources << /Font << /Cv 4 0 R >> /XObject << /Im 8 0 R /Grp 9 0 R >> \
             /ExtGState << /Half << /ca 0.5 /CA 0.5 >> \
             /Soft << /SMask << /S /Luminosity /G 10 0 R >> >> >> >> >>"
        )
        .into_bytes(),
    ];
    bodies.extend(curvy_objects());
    bodies.push(stream_object("", content.as_bytes()));
    bodies.push(stream_object(
        "/Type /XObject /Subtype /Image /Width 4 /Height 4 /ColorSpace /DeviceRGB \
         /BitsPerComponent 8",
        &samples,
    ));
    bodies.push(stream_object(
        "/Type /XObject /Subtype /Form /BBox [0 0 120 90] /Group << /S /Transparency >> \
         /Resources << >>",
        b"0.55 0.1 0.6 rg 60 4 44 20 re f",
    ));
    bodies.push(stream_object(
        "/Type /XObject /Subtype /Form /BBox [0 0 120 90] \
         /Group << /S /Transparency /CS /DeviceGray >> /Resources << >>",
        b"0.5 g 0 0 120 90 re f",
    ));
    pdf_file(&bodies)
}

/// SVG 1.1 as `Page::to_svg` writes a page onto it: paths and the text's
/// glyph outlines as path data (8.3) with their fill and stroke properties
/// (11.3, 11.4), the image as an `image` (5.7), the clip as a `clipPath`
/// (14.3), the group as a `g` (5.2) at the group's opacity (14.5) and the soft
/// mask as a `mask` (14.4) round what is drawn under it. The page asks for
/// nothing that the writer declines.
fn to_svg() -> String {
    let document = converted(
        "to svg",
        Document::open(to_svg_fixture()).expect("the fixture opens"),
    );
    let svg = document
        .page(0)
        .expect("the page")
        .to_svg(&SvgOptions::default());
    assert_eq!(svg.warnings, Vec::new(), "nothing of the page is declined");
    svg.markup
}

// ---- an OCR text layer, drawn so that it shows ------------------------------

/// The scanned page's size in points.
const OCR_PAGE: (f64, f64) = (160.0, 120.0);

/// The scan's resolution, twice the page's: a recogniser's boxes are in the
/// scan's pixels, and the layer scales them onto the page.
const SCAN_DPI: f64 = 144.0;

/// What the scan shows: each line's left edge, baseline and size in points,
/// and its text, set in the test's own face.
const SCANNED: [(f64, f64, f64, &str); 3] = [
    (12.0, 92.0, 14.0, "Scanned text"),
    (12.0, 64.0, 10.0, "set in a face"),
    (12.0, 40.0, 10.0, "and read back"),
];

/// A scanned page with the text layer OC-01's import seam writes over it,
/// drawn so that it shows: each word's box as text extraction reads it off
/// the layer, stroked in red, and its baseline, a fifth of the box up, in
/// blue — so a reviewer sees the layer sit on the words of the scan.
///
/// The scan is a page of text in `curvy_font` rendered at [`SCAN_DPI`] and
/// placed as a grey image; the recogniser's file is hOCR stating each word's
/// box in the scan's pixels, rounded outward to whole ones, as FT-24's word
/// boxes find them on the page the scan was made from; the layer is written
/// with [`add_text_layer`] onto the whole page, and the boxes drawn are read
/// back from the layer alone, the scan having no text.
#[cfg(feature = "ocr")]
fn ocr_layer_alignment() -> Bitmap {
    // The words, in the test's own face.
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_embedded_font(b"F0", b"Curvy", &curvy_font()));
    builder.add_page(OCR_PAGE.0, OCR_PAGE.1, |page| {
        for (x, y, size, text) in SCANNED {
            page.text(b"F0", size, x, y, text);
        }
    });
    let source =
        Document::open(built("the page of text", builder)).expect("the page of text opens");
    let printed = source.page(0).expect("its page");

    // The scan: that page at twice the resolution, in grey.
    let scan = printed.render(&RenderOptions::at_dpi(SCAN_DPI));
    let grey: Vec<u8> = scan
        .data
        .chunks_exact(scan.components())
        .map(|pixel| {
            let sum = u16::from(pixel[0]) + u16::from(pixel[1]) + u16::from(pixel[2]);
            (sum / 3) as u8
        })
        .collect();

    // The recogniser's file: each word's box in the scan's pixels.
    let mut body = String::new();
    let found = printed.word_boxes(&WordBoxOptions::at_dpi(SCAN_DPI));
    let mut words = 0usize;
    for line in found
        .blocks
        .iter()
        .flat_map(|b| &b.paragraphs)
        .flat_map(|p| &p.lines)
    {
        body.push_str("<span class=\"ocr_line\">");
        for word in &line.words {
            let (x0, y0, x1, y1) = word.quad.bounds();
            body.push_str(&format!(
                "<span class=\"ocrx_word\" title=\"bbox {} {} {} {}\">{}</span> ",
                x0.floor(),
                y0.floor(),
                x1.ceil(),
                y1.ceil(),
                word.text
            ));
            words += 1;
        }
        body.push_str("</span>\n");
    }
    assert_eq!(words, 9, "the scan's nine words are found");
    let hocr = format!(
        "<!DOCTYPE html>\n<html><head><title>scan</title></head><body>\
         <div class=\"ocr_page\" title=\"bbox 0 0 {} {}; scan_res 144 144\">\n{body}</div>\
         </body></html>\n",
        scan.width, scan.height
    );
    let imported = import(hocr.as_bytes())
        .expect("the file imports")
        .pages
        .remove(0);

    // The scanned page: the scan filling a page with no text of its own.
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_image(
        b"Scan",
        &ImageData::Gray8 {
            width: scan.width,
            height: scan.height,
            data: &grey,
        },
    ));
    builder.add_page(OCR_PAGE.0, OCR_PAGE.1, |page| {
        page.image(b"Scan", 0.0, 0.0, OCR_PAGE.0, OCR_PAGE.1);
    });
    let scanned =
        Document::open(built("the scanned page", builder)).expect("the scanned page opens");

    // The layer, written over it.
    let mut editor = scanned.editor();
    let report = add_text_layer(&mut editor, 0, &imported, None).expect("the layer is written");
    assert_eq!(report.drawn, words, "every word is drawn");
    let layered = Document::open(editor.save(&WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    }))
    .expect("the layered page opens");

    // The layer made visible: each word's box as extraction reads it, and its
    // baseline.
    let read = layered
        .page(0)
        .expect("the page")
        .word_boxes(&WordBoxOptions::default());
    let mut boxes = String::from("0.85 0.1 0.1 RG 0.6 w\n");
    let mut baselines = String::from("0.1 0.3 0.9 RG 0.6 w\n");
    for word in read
        .blocks
        .iter()
        .flat_map(|b| &b.paragraphs)
        .flat_map(|p| &p.lines)
        .flat_map(|l| &l.words)
    {
        // The frame at 72 dpi is the page in points, `y` down.
        let (left, top, right, bottom) = word.quad.bounds();
        let (low, high) = (OCR_PAGE.1 - bottom, OCR_PAGE.1 - top);
        boxes.push_str(&format!(
            "{left:.3} {low:.3} {:.3} {:.3} re S\n",
            right - left,
            high - low
        ));
        let baseline = low + (high - low) / 5.0;
        baselines.push_str(&format!(
            "{left:.3} {baseline:.3} m {right:.3} {baseline:.3} l S\n"
        ));
    }
    let overlay = format!("{boxes}{baselines}");
    let mut editor = layered.editor();
    let form = editor
        .add_form(
            &FormXObject {
                bbox: [0.0, 0.0, OCR_PAGE.0, OCR_PAGE.1],
                matrix: None,
                group: None,
                content: overlay.as_bytes(),
            },
            Dict::new(),
        )
        .expect("the overlay's form");
    editor
        .stamp(0, form, StampPlacement::Over)
        .expect("the overlay is stamped");
    Document::open(editor.save(&WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    }))
    .expect("the drawn page opens")
    .page(0)
    .expect("the page")
    .render(&RenderOptions::default())
}

// ---- the checks -------------------------------------------------------------

/// Every surface golden is what this build makes, byte for byte: a raster
/// above the surface's ink floor and with every glyph it names drawn, an SVG
/// past its header comment.
#[test]
fn every_surface_golden_is_what_this_build_draws() {
    let mut wrong = Vec::new();
    for surface in SURFACES {
        match surface.golden {
            Kind::Raster { draw, least_ink } => {
                let bitmap = draw();
                let drawn = ink(&bitmap);
                assert!(
                    drawn >= least_ink,
                    "{}: the page painted {drawn} pixels, fewer than the {least_ink} it \
                     is supposed to -- a blank golden matches a blank render forever",
                    surface.name
                );
                assert!(
                    !bitmap.warnings.contains(&RenderWarning::UnreadableFont),
                    "{}: a font this build cannot draw, so its glyphs are missing",
                    surface.name
                );
                let committed = std::fs::read(golden_path(surface)).expect("the golden reads");
                wrong.extend(ppm_mismatch(surface.name, &committed, &bitmap));
            }
            Kind::Svg { write } => {
                let committed =
                    std::fs::read_to_string(golden_path(surface)).expect("the golden reads");
                wrong.extend(svg_mismatch(surface.name, &committed, &write()));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", disagreement(&wrong));
}

/// One byte changed in a surface golden is a golden this build does not make:
/// every byte is compared, and no tolerance stands between a golden and the
/// picture or the markup.
#[test]
fn one_changed_byte_in_a_surface_golden_fails_it() {
    for surface in SURFACES {
        let mut committed = std::fs::read(golden_path(surface)).expect("the golden reads");
        let still_matched = match surface.golden {
            Kind::Raster { draw, .. } => {
                // The middle pixel's first component, one level away.
                let samples = ppm_samples(&committed).len();
                let at = committed.len() - samples + samples / 6 * 3;
                committed[at] ^= 1;
                ppm_mismatch(surface.name, &committed, &draw()).is_none()
            }
            Kind::Svg { write } => {
                // The first letter or digit past the middle of the markup
                // after the header comment, one bit away: an ASCII byte stays
                // one, so the golden is still UTF-8 and only that byte moves.
                let text = String::from_utf8(committed.clone()).expect("the golden is UTF-8");
                let body = text.find("-->\n").expect("a header comment") + "-->\n".len();
                let at = (body + (text.len() - body) / 2..text.len())
                    .find(|&at| committed[at].is_ascii_alphanumeric())
                    .expect("a letter or digit past the middle");
                committed[at] ^= 1;
                let changed = String::from_utf8(committed).expect("still UTF-8");
                svg_mismatch(surface.name, &changed, &write()).is_none()
            }
        };
        assert!(
            !still_matched,
            "{}: a golden one byte off still matched",
            surface.name
        );
    }
}

/// Every surface has a golden whose header names it and its clause, the
/// surfaces left unreviewed are exactly those `UNREVIEWED` lists, and the
/// directory holds nothing the list does not name.
#[cfg(feature = "full")]
#[test]
fn every_surface_family_has_a_golden() {
    let mut unreviewed = Vec::new();
    for surface in SURFACES {
        let path = golden_path(surface);
        assert!(
            path.exists(),
            "{} has no golden; run the writer below with --ignored",
            surface.name
        );
        let bytes = std::fs::read(&path).expect("the golden reads");
        let header = match surface.golden {
            Kind::Raster { .. } => read_header(&bytes),
            Kind::Svg { .. } => read_svg_header(&String::from_utf8_lossy(&bytes)),
        }
        .unwrap_or_else(|e| panic!("{}: its header is refused: {e:?}", surface.name));
        assert_eq!(header.family, surface.name, "the header names its family");
        assert_eq!(header.clause, surface.clause, "the header names its clause");
        if header.reviewer == UNREVIEWED_MARK {
            unreviewed.push(surface.name);
        }
    }
    let mut listed = UNREVIEWED.to_vec();
    listed.sort_unstable();
    unreviewed.sort_unstable();
    assert_eq!(
        listed, unreviewed,
        "UNREVIEWED is the surfaces whose goldens read `reviewer: unreviewed`"
    );

    // A golden left behind by a renamed surface reads exactly like a
    // reviewed one.
    let mut wanted: Vec<String> = SURFACES.iter().map(|s| s.name.to_string()).collect();
    wanted.sort();
    assert_eq!(
        goldens_in(&surfaces_dir(), &["ppm", "svg"]),
        wanted,
        "the surface goldens on disk are the surfaces listed"
    );
}

/// A header with a field absent, blank or white space is refused, in the PPM
/// form and in the SVG comment form alike, and the undamaged twin of each is
/// read; a golden made from the writer's output gives that output back past
/// its header comment, and one changed byte is a difference.
#[test]
fn a_surface_golden_without_a_reviewer_is_refused() {
    let ppm = |reviewer: &str, reviewed: &str| {
        format!(
            "P6\n# tinker-pdf reviewed golden\n# family: signature\n# clause: 12.7.4.5\n\
             {reviewer}{reviewed}# built-by: surface_goldens.rs::signature\n1 1\n255\n\0\0\0"
        )
        .into_bytes()
    };
    let read = read_header(&ppm("# reviewer: A Person\n", "# reviewed: 2026-11-13\n"));
    assert_eq!(
        read,
        Ok(Header {
            family: "signature".into(),
            clause: "12.7.4.5".into(),
            reviewer: "A Person".into(),
            reviewed: "2026-11-13".into(),
            built_by: "surface_goldens.rs::signature".into(),
        }),
        "the undamaged twin is read"
    );
    let reviewed = "# reviewed: 2026-11-13\n";
    assert_eq!(
        read_header(&ppm("", reviewed)),
        Err(HeaderError::Missing("reviewer"))
    );
    assert_eq!(
        read_header(&ppm("# reviewer:\n", reviewed)),
        Err(HeaderError::Empty("reviewer"))
    );
    assert_eq!(
        read_header(&ppm("# reviewer: \t  \n", reviewed)),
        Err(HeaderError::Empty("reviewer"))
    );
    assert_eq!(
        read_header(&ppm("# reviewer: A Person\n", "# reviewed:  \n")),
        Err(HeaderError::Empty("reviewed")),
        "a later field is read as closely as the first"
    );

    let svg = |reviewer: &str, reviewed: &str| {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!--\ntinker-pdf reviewed golden\n\
             family: to-svg\nclause: SVG 1.1 8.3\n{reviewer}{reviewed}\
             built-by: surface_goldens.rs::to-svg\n-->\n<svg xmlns=\"http://www.w3.org/2000/svg\"/>\n"
        )
    };
    assert!(
        read_svg_header(&svg("reviewer: A Person\n", "reviewed: 2026-11-13\n")).is_ok(),
        "the undamaged twin is read"
    );
    let reviewed = "reviewed: 2026-11-13\n";
    assert_eq!(
        read_svg_header(&svg("", reviewed)),
        Err(HeaderError::Missing("reviewer"))
    );
    assert_eq!(
        read_svg_header(&svg("reviewer:\n", reviewed)),
        Err(HeaderError::Empty("reviewer"))
    );
    assert_eq!(
        read_svg_header(&svg("reviewer: \t  \n", reviewed)),
        Err(HeaderError::Empty("reviewer"))
    );
    assert_eq!(
        read_svg_header(&svg("reviewer: A Person\n", "reviewed:  \n")),
        Err(HeaderError::Empty("reviewed"))
    );
    assert_eq!(
        read_svg_header("<?xml version=\"1.0\"?>\n<svg/>\n"),
        Err(HeaderError::NotAnSvgGolden),
        "an SVG with no header comment is no golden"
    );
    assert_eq!(read_header(b"P5\n# family: x\n"), Err(HeaderError::NotAPpm));

    // The two forms, written and read back.
    let golden = Golden {
        family: "to-svg",
        clause: "SVG 1.1 8.3",
        built_by: "surface_goldens.rs::to-svg",
    };
    let output = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg width=\"1pt\"/>\n";
    let committed = to_svg_golden(output, golden, UNREVIEWED_MARK, UNREVIEWED_MARK);
    assert_eq!(svg_body(&committed).as_deref(), Some(output));
    let header = read_svg_header(&committed).expect("a written header reads");
    assert_eq!(
        (header.family.as_str(), header.reviewer.as_str()),
        ("to-svg", UNREVIEWED_MARK)
    );
    assert_eq!(svg_mismatch("to-svg", &committed, output), None);
    assert!(svg_mismatch("to-svg", &committed, &output.replace("1pt", "2pt")).is_some());

    let bitmap = Bitmap {
        width: 1,
        height: 1,
        format: tinker_pdf::PixelFormat::Rgb8,
        stride: 3,
        data: vec![10, 20, 30],
        warnings: Vec::new(),
        premultiplied: false,
        stats: None,
        space: tinker_pdf::BitmapSpace::Srgb,
    };
    let committed = to_ppm(&bitmap, golden, UNREVIEWED_MARK, UNREVIEWED_MARK);
    assert!(read_header(&committed).is_ok(), "a written header reads");
    assert_eq!(ppm_mismatch("to-svg", &committed, &bitmap), None);
    let mut changed = bitmap.clone();
    changed.data[1] = 21;
    assert!(ppm_mismatch("to-svg", &committed, &changed).is_some());
}

/// A surface golden stays small enough that reviewing one is a real act, under
/// ceilings of the surfaces' own.
#[test]
fn a_surface_golden_stays_small_enough_to_review() {
    let goldens: Vec<(String, PathBuf)> = SURFACES
        .iter()
        .map(|surface| (surface.name.to_string(), golden_path(surface)))
        .collect();
    assert_small_enough(&goldens, PER_SURFACE, ALL_SURFACES);
}

/// Writes the surface goldens. Run with `--ignored` when a change moves a
/// picture and has been checked against the clause the golden's header names
/// (ruling 24), and commit what it writes in that change.
#[test]
#[ignore = "writes the committed goldens"]
fn write_the_surface_goldens() {
    let (reviewer, reviewed) = reviewer_and_date();
    std::fs::create_dir_all(surfaces_dir()).expect("the surfaces directory");
    for surface in SURFACES {
        let built_by = format!("surface_goldens.rs::{}", surface.name);
        let golden = Golden {
            family: surface.name,
            clause: surface.clause,
            built_by: &built_by,
        };
        match surface.golden {
            Kind::Raster { draw, least_ink } => {
                let bitmap = draw();
                let drawn = ink(&bitmap);
                assert!(
                    drawn >= least_ink,
                    "{}: the page painted {drawn} pixels, fewer than the {least_ink} it \
                     is supposed to -- a blank golden is not written",
                    surface.name
                );
                let bytes = to_ppm(&bitmap, golden, &reviewer, &reviewed);
                std::fs::write(golden_path(surface), &bytes).expect("the golden writes");
                println!(
                    "  wrote {} ({} bytes, {drawn} pixels of ink)",
                    surface.name,
                    bytes.len()
                );
            }
            Kind::Svg { write } => {
                let text = to_svg_golden(&write(), golden, &reviewer, &reviewed);
                std::fs::write(golden_path(surface), &text).expect("the golden writes");
                println!("  wrote {} ({} bytes)", surface.name, text.len());
            }
        }
    }
}
