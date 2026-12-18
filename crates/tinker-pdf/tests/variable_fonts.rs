//! A variable face a PDF embeds, drawn at its default instance (FT-05.13,
//! `docs/design/variable-fonts.md`, "Glyph selection").
//!
//! A PDF names no instance of a face it embeds, so the face is drawn at its
//! default: a `CFF2`-flavoured `OTTO` face through the CFF2 reader, every
//! `blend` at its default, and a `glyf` face with its `gvar` deltas unread.
//! The faces are the two the font crate commits for every crate's tests
//! (`crates/tinker-pdf-font/tests/variable/`), embedded with
//! `include_bytes!`.

mod written_support;

use tinker_pdf::{Bitmap, Document, Hinting, PixelFormat, RenderOptions};
use tinker_pdf_font::instance::instantiate;
use tinker_pdf_font::variation::{DesignSpace, Instance, UserCoordinate};
use tinker_pdf_font::{glyf, Cff2, Sfnt};

/// The committed CFF2 face: `wght` and `wdth`, two Font DICTs, stems and
/// masks on its letters.
const CFF2_FACE: &[u8] = include_bytes!("../../tinker-pdf-font/tests/variable/variable-cff2.otf");

/// The committed `glyf` face: `wght`, `wdth`, `slnt` and `opsz`, with `gvar`.
const GLYF_FACE: &[u8] = include_bytes!("../../tinker-pdf-font/tests/variable/variable-glyf.ttf");

/// The page every test draws on, `(width, height)` in points.
const PAGE: (f64, f64) = (200.0, 200.0);

/// Where a glyph is drawn from, and at what size: far enough in that the
/// largest instance's glyph stays on the page.
const ORIGIN: (f64, f64) = (40.3, 50.6);
const SIZE: f64 = 100.0;

/// How the program is embedded and the code addresses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Font {
    /// A simple font: `/FontFile3` `/OpenType` under `/Type1`, a code a
    /// `/WinAnsiEncoding` byte.
    SimpleCff,
    /// A composite font: `/Identity-H` over a `/CIDFontType0` whose
    /// `/FontFile3` `/OpenType` holds the program, a code a CID.
    CompositeCff,
    /// A simple TrueType font: `/FontFile2`, a code a `/WinAnsiEncoding` byte.
    SimpleTrueType,
}

/// A stream object holding `bytes`, its dictionary's other entries `extra`.
fn stream(extra: &str, bytes: &[u8]) -> Vec<u8> {
    let mut out = format!("<< /Length {} {extra} >>\nstream\n", bytes.len()).into_bytes();
    out.extend_from_slice(bytes);
    out.extend_from_slice(b"\nendstream");
    out
}

/// A document of `objects`, each written whole as the object its place
/// numbers, from 1: the catalog first, with a cross-reference table.
fn pdf(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (index, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        out.extend_from_slice(object);
        out.extend_from_slice(b"\nendobj\n");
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

/// A one-page document drawing `shown` — a string's bytes for a simple font,
/// two-byte CIDs for a composite one — in `program` embedded as `font`, at
/// [`SIZE`] from [`ORIGIN`].
fn page(program: &[u8], font: Font, shown: &[u16]) -> Vec<u8> {
    page_at(program, font, shown, SIZE)
}

/// [`page`] at `size` points.
fn page_at(program: &[u8], font: Font, shown: &[u16], size: f64) -> Vec<u8> {
    let text: String = match font {
        Font::CompositeCff => shown.iter().map(|cid| format!("{cid:04X}")).collect(),
        Font::SimpleCff | Font::SimpleTrueType => shown
            .iter()
            .map(|code| format!("{:02X}", u8::try_from(*code).expect("a byte")))
            .collect(),
    };
    let content = format!(
        "BT /F1 {size} Tf {} {} Td <{text}> Tj ET",
        ORIGIN.0, ORIGIN.1
    );
    let descriptor = |file: &str| {
        format!(
            "<< /Type /FontDescriptor /FontName /VariableFace /Flags 32 \
             /FontBBox [-200 -300 1200 1100] /ItalicAngle 0 /Ascent 800 /Descent -200 \
             /CapHeight 700 /StemV 80 {file} 7 0 R >>"
        )
        .into_bytes()
    };
    let widths: String = (32..=126).map(|_| "600 ").collect();
    let (font_dict, descriptor, file, extra) = match font {
        Font::SimpleCff => (
            format!(
                "<< /Type /Font /Subtype /Type1 /BaseFont /VariableFace /FirstChar 32 \
                 /LastChar 126 /Widths [{widths}] /Encoding /WinAnsiEncoding \
                 /FontDescriptor 6 0 R >>"
            ),
            descriptor("/FontFile3"),
            stream("/Subtype /OpenType", program),
            None,
        ),
        Font::SimpleTrueType => (
            format!(
                "<< /Type /Font /Subtype /TrueType /BaseFont /VariableFace /FirstChar 32 \
                 /LastChar 126 /Widths [{widths}] /Encoding /WinAnsiEncoding \
                 /FontDescriptor 6 0 R >>"
            ),
            descriptor("/FontFile2"),
            stream("", program),
            None,
        ),
        Font::CompositeCff => (
            "<< /Type /Font /Subtype /Type0 /BaseFont /VariableFace /Encoding /Identity-H \
             /DescendantFonts [8 0 R] >>"
                .to_owned(),
            descriptor("/FontFile3"),
            stream("/Subtype /OpenType", program),
            Some(
                b"<< /Type /Font /Subtype /CIDFontType0 /BaseFont /VariableFace \
                  /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> \
                  /FontDescriptor 6 0 R /DW 600 >>"
                    .to_vec(),
            ),
        ),
    };
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] \
             /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>",
            PAGE.0, PAGE.1
        )
        .into_bytes(),
        stream("", content.as_bytes()),
        font_dict.into_bytes(),
        descriptor,
        file,
    ];
    objects.extend(extra);
    pdf(&objects)
}

/// The first page of `bytes` rendered with `options`.
fn render(bytes: Vec<u8>, options: &RenderOptions) -> Bitmap {
    Document::open(bytes)
        .expect("it opens")
        .page(0)
        .expect("a page")
        .render(options)
}

/// Grey at 1x, a point a pixel.
fn grey() -> RenderOptions {
    RenderOptions {
        format: PixelFormat::Gray8,
        ..RenderOptions::default()
    }
}

/// The pixels the page inked, `(x0, y0, x1, y1)` inclusive, y downward;
/// `None` for a blank page.
fn ink_extent(bitmap: &Bitmap) -> Option<(u32, u32, u32, u32)> {
    let mut extent: Option<(u32, u32, u32, u32)> = None;
    for y in 0..bitmap.height {
        for x in 0..bitmap.width {
            let at = y as usize * bitmap.stride + x as usize * bitmap.components();
            let pixel = &bitmap.data[at..at + bitmap.components()];
            if pixel.iter().any(|v| *v != 255) {
                extent = Some(match extent {
                    None => (x, y, x, y),
                    Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
                });
            }
        }
    }
    extent
}

/// Whether the inked pixels are the ones an outline whose box is `bounds`,
/// in font units of a thousand an em, covers when drawn at [`SIZE`] from
/// [`ORIGIN`] on a [`PAGE`] rendered a point a pixel: each edge within a
/// pixel of where the box puts it.
fn inks_the_box(bitmap: &Bitmap, bounds: (f64, f64, f64, f64)) -> bool {
    let (bx0, by0, bx1, by1) = bounds;
    let s = SIZE / 1000.0;
    // User space y upward; the bitmap's rows downward from the top.
    let expected = (
        ORIGIN.0 + bx0 * s,
        PAGE.1 - (ORIGIN.1 + by1 * s),
        ORIGIN.0 + bx1 * s,
        PAGE.1 - (ORIGIN.1 + by0 * s),
    );
    let Some((x0, y0, x1, y1)) = ink_extent(bitmap) else {
        return false;
    };
    let near = |pixel: u32, edge: f64, last: bool| {
        // The first pixel an edge inks is the one it falls in; the last is
        // the one before the edge.
        let at = if last {
            edge.ceil() - 1.0
        } else {
            edge.floor()
        };
        (f64::from(pixel) - at).abs() <= 1.0
    };
    near(x0, expected.0, false)
        && near(y0, expected.1, false)
        && near(x1, expected.2, true)
        && near(y1, expected.3, true)
}

/// The committed CFF2 face's `sfnt` and `CFF2` table.
fn cff2_face() -> (Sfnt<'static>, Cff2<'static>) {
    let sfnt = Sfnt::parse(CFF2_FACE).expect("an sfnt");
    let cff2 = Cff2::parse(
        sfnt.table(u32::from_be_bytes(*b"CFF2"))
            .expect("a CFF2 table"),
    )
    .expect("it reads");
    (sfnt, cff2)
}

/// The box of a CFF2 glyph's outline at the default instance, in font units.
fn default_box(cff2: &Cff2, glyph: u16) -> (f64, f64, f64, f64) {
    cff2.outline(glyph)
        .expect("an outline")
        .bounds()
        .expect("a box")
}

/// **An embedded CFF2 face draws its default instance**: a simple font
/// whose `/FontFile3` holds the committed CFF2 face draws its `H`, and the
/// pixels it inks are the box of the `H`'s outline with every `blend` at its
/// default — not the heaviest instance's, whose box the test holds apart at
/// this size — with nothing to report. Before this the face, with neither
/// `glyf` nor `CFF `, drew nothing.
#[test]
fn an_embedded_cff2_face_draws_its_default_instance() {
    let (sfnt, cff2) = cff2_face();
    let h = sfnt.glyph_for_char('H').expect("H");
    let bitmap = render(
        page(CFF2_FACE, Font::SimpleCff, &[u16::from(b'H')]),
        &grey(),
    );
    assert!(bitmap.warnings.is_empty(), "{:?}", bitmap.warnings);
    let default = default_box(&cff2, h);
    assert!(
        inks_the_box(&bitmap, default),
        "{:?} against the default's {default:?}",
        ink_extent(&bitmap)
    );

    // The heaviest instance's `H` is a box of its own, so the check above
    // tells the default from it.
    let design = DesignSpace::read(&sfnt).expect("a design space");
    let heaviest = design
        .location(&Instance::User(vec![UserCoordinate::new(*b"wght", 900.0)]))
        .expect("a location");
    let heavy = cff2
        .outline_at(h, &heaviest)
        .expect("an outline")
        .bounds()
        .expect("a box");
    assert!(
        !inks_the_box(&bitmap, heavy),
        "the heaviest instance's box {heavy:?} reads as the default's {default:?}"
    );
}

/// **A CFF2 glyph is chosen in a simple and a composite font**
/// (`docs/design/variable-fonts.md`, "Glyph selection"): a CFF2 program
/// names no glyph and maps no code, so a simple font reaches each glyph
/// through the face's `cmap` and a composite font reads its CID as the
/// glyph index. Each of the face's letters and its colon, shown alone, inks
/// the box of the glyph its character's `cmap` entry names, in both kinds of
/// font; and the composite font's page is, to the byte, its static default
/// instance's — the face written with a CID-keyed `CFF ` table, each CID its
/// glyph id — under the same dictionaries. A CID past the face's glyphs
/// draws `.notdef` and reports.
#[test]
fn a_cff2_glyph_is_chosen_in_a_simple_and_a_composite_font() {
    let (sfnt, cff2) = cff2_face();
    let instance = instantiate(CFF2_FACE, &Instance::default()).expect("the default instance");
    for c in ['H', 'I', 'O', ':'] {
        let glyph = sfnt.glyph_for_char(c).expect("the face covers it");
        let expected = default_box(&cff2, glyph);
        let code = u16::try_from(u32::from(c)).expect("a byte");
        for (font, shown) in [(Font::SimpleCff, code), (Font::CompositeCff, glyph)] {
            let bitmap = render(page(CFF2_FACE, font, &[shown]), &grey());
            assert!(
                bitmap.warnings.is_empty(),
                "{c:?} {font:?}: {:?}",
                bitmap.warnings
            );
            assert!(
                inks_the_box(&bitmap, expected),
                "{c:?} {font:?}: {:?} against {expected:?}",
                ink_extent(&bitmap)
            );
        }
        let drawn = render(page(CFF2_FACE, Font::CompositeCff, &[glyph]), &grey());
        let twin = render(page(&instance, Font::CompositeCff, &[glyph]), &grey());
        assert!(twin.warnings.is_empty(), "{c:?}: {:?}", twin.warnings);
        assert_eq!(drawn.data, twin.data, "{c:?}: the static default instance");
    }

    // A CID past the glyphs is `.notdef`, reported.
    let past = u16::try_from(cff2.glyph_count()).expect("a CID");
    let bitmap = render(page(CFF2_FACE, Font::CompositeCff, &[past]), &grey());
    assert!(!bitmap.warnings.is_empty(), "a CID past the glyphs reports");
    assert!(
        inks_the_box(&bitmap, default_box(&cff2, 0)),
        "{:?}",
        ink_extent(&bitmap)
    );
}

/// **An embedded `gvar` face draws its default instance**, as it did before
/// CFF2 faces drew at all: a TrueType font whose `/FontFile2` holds the
/// committed `glyf` face draws its `H` as the `glyf` table's outline, its
/// `gvar` deltas unread, inking that outline's box, and the page is, to the
/// byte, the page of its static default instance under the same font
/// dictionary.
#[test]
fn an_embedded_gvar_face_draws_its_default_instance() {
    let sfnt = Sfnt::parse(GLYF_FACE).expect("an sfnt");
    let h = sfnt.glyph_for_char('H').expect("H");
    let units = f64::from(sfnt.units_per_em);
    let (x0, y0, x1, y1) = glyf::outline(&sfnt, h)
        .expect("an outline")
        .bounds()
        .expect("a box");
    let per_thousand = 1000.0 / units;
    let expected = (
        x0 * per_thousand,
        y0 * per_thousand,
        x1 * per_thousand,
        y1 * per_thousand,
    );
    let shown = [u16::from(b'H')];
    let bitmap = render(page(GLYF_FACE, Font::SimpleTrueType, &shown), &grey());
    assert!(bitmap.warnings.is_empty(), "{:?}", bitmap.warnings);
    assert!(
        inks_the_box(&bitmap, expected),
        "{:?} against {expected:?}",
        ink_extent(&bitmap)
    );
    let instance = instantiate(GLYF_FACE, &Instance::default()).expect("the default instance");
    let twin = render(page(&instance, Font::SimpleTrueType, &shown), &grey());
    assert_eq!(bitmap.data, twin.data, "the static default instance");
}

/// **A CFF2 glyph that declares no hints is autohinted**
/// (`docs/design/hinting.md`, "Which glyphs are unhinted"): no fitter here
/// reads a CFF2 glyph's hints, so under `Font` every glyph of the committed
/// face draws as with hinting off; under `FontOrAuto` its `.notdef`, a box
/// that declares no stem, is fitted by the autohinter, which measures the
/// face once, while its `H`, whose stems and masks declare hints, draws as
/// with hinting off and measures nothing.
#[test]
fn a_cff2_glyph_without_hints_is_autohinted() {
    let (sfnt, cff2) = cff2_face();
    let h = sfnt.glyph_for_char('H').expect("H");
    assert!(!cff2.declares_hints(0) && cff2.declares_hints(h));
    // Small and off the pixel grid, where a fit moves edges.
    let render_as = |glyph: u16, hinting: Hinting| {
        render(
            page_at(CFF2_FACE, Font::CompositeCff, &[glyph], 11.7),
            &RenderOptions {
                hinting,
                stats: true,
                ..grey()
            },
        )
    };
    let analysed = |bitmap: &Bitmap| bitmap.stats.as_ref().map(|stats| stats.faces_analysed);
    for glyph in [0, h] {
        let off = render_as(glyph, Hinting::Off);
        assert!(ink_extent(&off).is_some(), "glyph {glyph} draws");
        let font = render_as(glyph, Hinting::Font);
        assert_eq!(
            font.data, off.data,
            "glyph {glyph}: Font fits no CFF2 glyph"
        );
        assert_eq!(
            analysed(&font),
            Some(0),
            "glyph {glyph}: Font measures nothing"
        );
        let auto = render_as(glyph, Hinting::FontOrAuto);
        assert!(
            auto.warnings.is_empty(),
            "glyph {glyph}: {:?}",
            auto.warnings
        );
        if glyph == h {
            assert_eq!(auto.data, off.data, "the H declares hints");
            assert_eq!(analysed(&auto), Some(0), "nothing is measured for the H");
        } else {
            assert_ne!(auto.data, off.data, "the .notdef is autohinted");
            assert_eq!(analysed(&auto), Some(1), "the face is measured once");
        }
    }
}

/// **A CFF2 program met on a rewrite is kept whole** (FT-05.1,
/// `docs/design/variable-fonts.md`, "Glyph selection"): the subsetter's
/// glyph-usage walk now reaches the glyphs the page draws, as the renderer
/// does, and the subsetter, which rewrites CFF only, leaves the program as
/// it is and names it, in both kinds of font, so the saved page still draws
/// what it drew.
#[test]
fn a_cff2_program_met_on_a_rewrite_is_kept_whole() {
    use tinker_pdf::subset::UntouchedReason;
    use tinker_pdf::write::{save, SaveOptions, SubsetOutcome};
    let (sfnt, _) = cff2_face();
    let h = sfnt.glyph_for_char('H').expect("H");
    for (font, shown) in [(Font::SimpleCff, u16::from(b'H')), (Font::CompositeCff, h)] {
        let bytes = page(CFF2_FACE, font, &[shown]);
        let doc = Document::open(bytes.clone()).expect("it opens");
        let mut editor = doc.editor();
        let saved = save(&mut editor, &SaveOptions::default());
        let SubsetOutcome::Cut(report) = saved.fonts else {
            panic!("{font:?}: a rewriting save cuts: {:?}", saved.fonts);
        };
        written_support::rewritten("a CFF2 program kept whole", &bytes, &saved.bytes);
        assert!(report.subsetted.is_empty(), "{font:?}: {report:?}");
        let reasons: Vec<UntouchedReason> = report.untouched.iter().map(|u| u.reason).collect();
        assert_eq!(
            reasons,
            [UntouchedReason::ProgramNotRebuildable],
            "{font:?}"
        );
        assert_eq!(
            report.untouched[0].bytes,
            CFF2_FACE.len(),
            "{font:?}: whole"
        );
        assert_eq!(
            render(saved.bytes, &grey()).data,
            render(bytes, &grey()).data,
            "{font:?}: the saved page draws what it drew"
        );
    }
}
