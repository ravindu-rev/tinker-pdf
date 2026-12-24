//! `Tr` decides fill, stroke and clip independently (9.3.6, Table 106).
//!
//! `show_glyph` checked only whether the mode painted *anything* and then
//! filled, so mode 1 (stroke only) came out solid in the fill colour, mode 2
//! never stroked, and modes 4–7 never clipped. `TextRenderMode::clips` existed,
//! was documented and unit-tested, and was called by nothing outside its own
//! test.

mod render_support;
mod written_support;

use std::sync::Arc;

use render_support::{raw_pdf, raw_stream};
use tinker_pdf::{CharFlags, Document, RenderOptions, SimpleFontProvider, SvgOptions};
use tinker_pdf_cos::DocumentBuilder;

/// A face whose every glyph from 32 up is a filled 700-unit box, so "did this
/// glyph paint, and in what colour" has an unambiguous answer. With `anchor`
/// each has a second contour of one point, at (1000, 300), as a glyph that
/// composite ones place an accent by has.
fn boxy_font(anchor: bool) -> Vec<u8> {
    let points = 4 + usize::from(anchor);
    let mut glyph = Vec::new();
    glyph.extend_from_slice(&(1 + i16::from(anchor)).to_be_bytes());
    glyph.extend_from_slice(&0i16.to_be_bytes());
    glyph.extend_from_slice(&0i16.to_be_bytes());
    glyph.extend_from_slice(&700i16.to_be_bytes());
    glyph.extend_from_slice(&700i16.to_be_bytes());
    for last in 3..points as u16 {
        glyph.extend_from_slice(&last.to_be_bytes());
    }
    glyph.extend_from_slice(&0u16.to_be_bytes());
    glyph.extend(std::iter::repeat_n(0x01, points));
    for dx in [0i16, 700, 0, -700, 1000].into_iter().take(points) {
        glyph.extend_from_slice(&dx.to_be_bytes());
    }
    for dy in [0i16, 0, 700, 0, -400].into_iter().take(points) {
        glyph.extend_from_slice(&dy.to_be_bytes());
    }

    let mut head = vec![0u8; 54];
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    head[50..52].copy_from_slice(&1i16.to_be_bytes());

    const FIRST: usize = 32;
    const LAST: usize = 255;
    let size = glyph.len() as u32;
    let mut glyf = Vec::new();
    for _ in FIRST..=LAST {
        glyf.extend_from_slice(&glyph);
    }
    let mut loca = Vec::new();
    for index in 0..=LAST + 1 {
        loca.extend_from_slice(&((index.saturating_sub(FIRST)) as u32 * size).to_be_bytes());
    }

    let tables: [(&[u8; 4], &[u8]); 3] = [(b"head", &head), (b"loca", &loca), (b"glyf", &glyf)];
    let mut out = Vec::new();
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    out.extend_from_slice(&(tables.len() as u16).to_be_bytes());
    out.extend_from_slice(&[0; 6]);
    let mut offset = 12 + tables.len() * 16;
    let mut body = Vec::new();
    for (tag, data) in tables {
        out.extend_from_slice(tag);
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        offset += data.len();
        body.extend_from_slice(data);
    }
    out.extend_from_slice(&body);
    out
}

fn render(content: &str) -> tinker_pdf::Bitmap {
    open(content, boxy_font(false))
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default())
}

/// A page of `content`, its text in `face`.
fn open(content: &str, face: Vec<u8>) -> Document {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F0", b"Helvetica");
    builder.add_page(60.0, 60.0, |page| {
        page.raw(content.as_bytes());
    });

    Document::open(built("render", builder))
        .expect("it opens")
        .with_fonts(Arc::new(SimpleFontProvider::new(face)))
}

fn pixel(bitmap: &tinker_pdf::Bitmap, x: u32, y: u32) -> (u8, u8, u8) {
    let at = (y as usize) * bitmap.stride + (x as usize) * bitmap.components();
    let p = bitmap.data.get(at..at + 3).unwrap_or(&[0, 0, 0]);
    (p[0], p[1], p[2])
}

fn inked(bitmap: &tinker_pdf::Bitmap) -> usize {
    bitmap
        .data
        .chunks_exact(bitmap.components())
        .filter(|p| !(p[0] > 240 && p[1] > 240 && p[2] > 240))
        .count()
}

/// Mode 0 fills in the fill colour: the baseline the rest are compared to.
#[test]
fn mode_zero_fills() {
    let bitmap = render("BT 1 0 0 rg 0 0 1 RG /F0 40 Tf 5 10 Td 0 Tr (A) Tj ET");
    let (r, g, b) = pixel(&bitmap, 20, 30);
    assert!(
        r > 200 && g < 60 && b < 60,
        "filled red, got ({r}, {g}, {b})"
    );
}

/// Mode 1 strokes the outline and leaves the interior alone. Filling it —
/// which is what happened — paints a solid box in the wrong colour entirely.
#[test]
fn mode_one_strokes_without_filling() {
    let outlined = render("BT 1 0 0 rg 0 0 1 RG /F0 40 Tf 5 10 Td 2 w 1 Tr (A) Tj ET");

    let interior = pixel(&outlined, 20, 30);
    assert!(
        interior.0 > 200 && interior.1 > 200 && interior.2 > 200,
        "the interior stays blank, got {interior:?}"
    );
    assert!(inked(&outlined) > 0, "and the outline is drawn");

    let filled = render("BT 1 0 0 rg 0 0 1 RG /F0 40 Tf 5 10 Td 0 Tr (A) Tj ET");
    assert!(
        inked(&outlined) < inked(&filled),
        "an outline covers less than a fill: {} against {}",
        inked(&outlined),
        inked(&filled)
    );
}

/// Mode 2 does both, so it covers at least as much as a fill alone.
#[test]
fn mode_two_fills_and_strokes() {
    let both = render("BT 1 0 0 rg 0 0 1 RG /F0 40 Tf 5 10 Td 2 w 2 Tr (A) Tj ET");
    let fill_only = render("BT 1 0 0 rg 0 0 1 RG /F0 40 Tf 5 10 Td 0 Tr (A) Tj ET");
    assert!(
        inked(&both) >= inked(&fill_only),
        "{} against {}",
        inked(&both),
        inked(&fill_only)
    );
}

/// Mode 3 paints nothing: the invisible layer a scanned page puts its OCR
/// text in.
#[test]
fn mode_three_paints_nothing() {
    let bitmap = render("BT 1 0 0 rg /F0 40 Tf 5 10 Td 3 Tr (A) Tj ET");
    assert_eq!(inked(&bitmap), 0);
}

/// Mode 7 adds the glyphs to the clip and paints nothing itself, so a fill
/// after `ET` shows only through the glyph shapes.
#[test]
fn mode_seven_clips_what_follows() {
    let clipped = render("q BT /F0 40 Tf 5 10 Td 7 Tr (A) Tj ET 0 1 0 rg 0 0 60 60 re f Q");
    let unclipped = render("q 0 1 0 rg 0 0 60 60 re f Q");

    assert!(inked(&clipped) > 0, "the glyph area is painted");
    assert!(
        inked(&clipped) < inked(&unclipped) / 2,
        "but only the glyph area: {} against a whole page at {}",
        inked(&clipped),
        inked(&unclipped)
    );
}

/// Mode 4 fills *and* clips, so the glyph is painted and later content is
/// still restricted to it.
#[test]
fn mode_four_fills_and_clips() {
    let bitmap = render("q BT 1 0 0 rg /F0 40 Tf 5 10 Td 4 Tr (A) Tj ET 0 1 0 rg 0 0 60 60 re f Q");

    let (r, g, b) = pixel(&bitmap, 20, 30);
    assert!(
        g > 200 && r < 80 && b < 80,
        "green shows through the glyph, got ({r}, {g}, {b})"
    );

    let corner = pixel(&bitmap, 58, 2);
    assert!(
        corner.0 > 240 && corner.1 > 240,
        "and the rest of the page is untouched, got {corner:?}"
    );
}

/// 9.3.6 strokes a glyph as it does a path, so its caps, joins, miter limit and
/// dashes are the ones in force. The face's box of 700 units at 40 points is
/// the square of 28 that `re` draws from the same corner the same way round.
#[test]
fn a_stroked_glyph_is_drawn_with_the_pen_in_force() {
    let solid = render("0 0 1 RG 4 w BT /F0 40 Tf 5 10 Td 1 Tr (A) Tj ET");
    let pens = [
        "1 j",
        "2 j",
        "1 M",
        "[9 5] 3 d",
        "1 J [9 5] 3 d",
        "2 J 2 j [9 5] 3 d",
    ];
    for pen in pens {
        let state = format!("0 0 1 RG 1 0 0 rg 4 w {pen}");
        let stroked = render(&format!("{state} BT /F0 40 Tf 5 10 Td 1 Tr (A) Tj ET"));
        let path = render(&format!("{state} 5 10 28 28 re S"));
        assert!(stroked.data == path.data, "stroked under `{pen}`");
        assert!(stroked.data != solid.data, "`{pen}` is seen");
        let both = render(&format!("{state} BT /F0 40 Tf 5 10 Td 2 Tr (A) Tj ET"));
        let path = render(&format!("{state} 5 10 28 28 re B"));
        assert!(both.data == path.data, "filled and stroked under `{pen}`");
    }
}

/// **A glyph's anchor is not drawn**: a contour of one point places the parts
/// of a composite glyph and is no part of any shape, where a path's is a dot
/// under a round cap (8.5.3.2). So a face with one in each glyph draws what the
/// face without them does, however it is stroked, on a page and in its SVG.
#[test]
fn a_contour_of_one_point_is_no_dot() {
    let page = |content: &str, anchor: bool| {
        let document = open(content, boxy_font(anchor));
        let page = document.page(0).expect("a page");
        let svg = page.to_svg(&SvgOptions::default());
        (page.render(&RenderOptions::default()).data, svg.markup)
    };
    for mode in 0..=2 {
        for pen in ["0 J 1 j", "1 J 0 j", "1 J 1 j", "1 J [0 9] 0 d", "2 J 0 w"] {
            let content = format!("4 w {pen} BT /F0 40 Tf 5 10 Td {mode} Tr (A) Tj ET");
            assert!(
                page(&content, true) == page(&content, false),
                "mode {mode} under `{pen}`"
            );
        }
    }
    let dot = render("1 J 4 w 45 22 m h S");
    assert_eq!(
        pixel(&dot, 45, 38),
        (0, 0, 0),
        "a path's point there is one"
    );
}

/// The clip takes effect at `ET`, not per glyph. Applying it glyph by glyph
/// would leave the second clipped to the first, and the result empty.
#[test]
fn several_clipped_glyphs_union_rather_than_intersect() {
    let one = render("q BT /F0 30 Tf 3 15 Td 7 Tr (A) Tj ET 0 0 0 rg 0 0 60 60 re f Q");
    let two = render("q BT /F0 30 Tf 3 15 Td 7 Tr (AA) Tj ET 0 0 0 rg 0 0 60 60 re f Q");
    assert!(
        inked(&two) > inked(&one),
        "two glyphs clip a larger area than one: {} against {}",
        inked(&two),
        inked(&one)
    );
}

/// A clipping text mode whose glyphs cannot be resolved must clip everything
/// away, not nothing.
///
/// 9.3.6 is unambiguous: the clip is the union of the glyphs shown, and an
/// empty union is an empty clip. The renderer only recorded the clip when a
/// glyph outline actually resolved, so a page using `7 Tr` with a font this
/// build cannot read clipped *nothing* — and everything drawn afterwards
/// painted across the whole page. With no bundled faces that is the default
/// configuration, not an edge case.
#[test]
fn a_clip_mode_with_no_resolvable_glyphs_clips_everything() {
    let content = "BT 7 Tr /F0 24 Tf 5 20 Td (Hello) Tj ET\n\
                   1 0 0 rg 0 0 40 40 re f";
    let bytes = format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40]\n\
   /Resources << /Font << /F0 5 0 R >> >> /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Symbol\n\
   /Encoding << /Differences [72 /g72 101 /g101 108 /g108 111 /g111] >> >>\nendobj\n\
trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n",
        content.len()
    )
    .into_bytes();

    // No font provider, and glyph names that stand for no character, so no
    // glyph outline resolves in any build — not even from the fallback
    // faces, which draw a character and not a name — which is the point.
    let bitmap = tinker_pdf::Document::open(bytes)
        .expect("it opens")
        .page(0)
        .expect("a page")
        .render(&tinker_pdf::RenderOptions::default());

    let at = (20usize) * bitmap.stride + (20usize) * bitmap.components();
    let px = bitmap.data.get(at..at + 3).unwrap_or(&[0, 0, 0]);
    assert!(
        px[0] > 200 && px[1] > 200 && px[2] > 200,
        "the red fill is clipped away rather than covering the page: {px:?}"
    );
    assert!(
        bitmap
            .warnings
            .iter()
            .any(|w| matches!(w, tinker_pdf::RenderWarning::EmptyTextClip)),
        "and it says so, because a blank region is not obviously deliberate: {:?}",
        bitmap.warnings
    );
}

/// What `builder` writes, held to the validate-on-save helper as a document
/// this engine wrote from nothing it did not write.
#[track_caller]
fn built(label: &str, builder: tinker_pdf::DocumentBuilder) -> Vec<u8> {
    let bytes = builder.finish();
    written_support::authored(label, &bytes);
    bytes
}

/// A page 60 points a side in the boxy face, `/F0`, whose content is `content`. `/T3`
/// is a Type 3 font whose one glyph, as wide as nothing, shows text of its own;
/// `/White` sets a soft mask that lets everything through, whose group shows some
/// too; `/Off` is a layer that is hidden and `/On` one that is not.
fn drawn_among(content: &str) -> Document {
    let own = "/Resources << /Font << /F0 5 0 R >> >>";
    let layer = |name: &str| format!("<< /Type /OCG /Name ({name}) >>").into_bytes();
    let objects = [
        b"<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [9 0 R 10 0 R] \
          /D << /OFF [9 0 R] >> >> >>"
            .to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 60 60] /Contents 4 0 R /Resources << \
          /Font << /F0 5 0 R /T3 6 0 R >> /Properties << /Off 9 0 R /On 10 0 R >> \
          /ExtGState << /White << /SMask << /S /Luminosity /G 8 0 R >> >> >> >> >>"
            .to_vec(),
        raw_stream("", content.as_bytes()),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        format!(
            "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 9 9] /FontMatrix [1 0 0 1 0 0] {own} \
             /CharProcs << /a 7 0 R >> /Encoding << /Differences [97 /a] >> /FirstChar 97 \
             /LastChar 97 /Widths [0] >>"
        )
        .into_bytes(),
        raw_stream("", b"0 0 d0 BT /F0 5 Tf (A) Tj ET"),
        raw_stream(
            &format!(
                "/Subtype /Form /BBox [0 0 60 60] {own} \
                 /Group << /S /Transparency /CS /DeviceGray >>"
            ),
            b"1 g 0 0 60 60 re f BT /F0 5 Tf (A) Tj ET",
        ),
        layer("off"),
        layer("on"),
    ];
    Document::open(raw_pdf(&objects))
        .expect("it opens")
        .with_fonts(Arc::new(SimpleFontProvider::new(boxy_font(false))))
}

/// What clips the red fill that `document` ends with, as each reading of the page
/// has it: the picture, the box of what is marked, and the path in an SVG of it.
fn clipped_by(document: &Document) -> (Vec<u8>, String, Option<String>) {
    let page = document.page(0).expect("a page");
    let options = RenderOptions::default();
    let marks = format!("{:?}", page.analysis(&options).marks);
    let svg = page.to_svg(&SvgOptions::default()).markup;
    let attribute = |from: &str, name: &str| {
        let (_, value) = from.split_once(&format!("{name}=\""))?;
        value.split_once('"').map(|(value, _)| value.to_string())
    };
    let fill = svg.rfind("fill=\"#ff0000\"").expect("the fill");
    let fill = &svg[svg[..fill].rfind('<').expect("its element")..];
    let clip = fill.split_once("url(#").and_then(|(before, clip)| {
        // Of the element itself.
        (!before.contains('>')).then(|| clip.split_once(')').map(|(id, _)| id.to_string()))?
    });
    let path = clip.map(|id| {
        let (_, made) = svg.split_once(&format!("id=\"{id}\"")).expect("its clip");
        attribute(made, " d").expect("its path")
    });
    (page.render(&options).data, marks, path)
}

/// A text object clips by the glyphs it showed itself: not by what a glyph's
/// procedure or a mask's group shows in text objects of their own while it is open,
/// which clips what they draw, and by all of its own.
#[test]
fn a_text_object_clips_by_its_own_glyphs() {
    let page = |mode: u32, shown: &str| {
        drawn_among(&format!(
            "BT /F0 20 Tf {mode} Tr 5 5 Td {shown} ET 1 0 0 rg 0 0 60 60 re f \
             BT /F0 9 Tf 0 Tr 0 g 5 45 Td (A) Tj ET"
        ))
    };
    let alone = page(7, "(AA) Tj");
    let (picture, marks, path) = clipped_by(&alone);
    assert!(path.is_some(), "it clips");
    let is_red = |p: &&[u8]| p[0] > 240 && p[1] < 16;
    let red = picture.chunks_exact(3).filter(is_red).count();
    assert!((300..500).contains(&red), "two boxes of 14 a side: {red}");
    let last_flags = |document: &Document| {
        let page = document.page(0).expect("a page");
        let text = page.text();
        let chars = text.lines().into_iter().flat_map(|line| &line.chars);
        chars.last().expect("the last character").flags
    };
    // No mode has an effect on a glyph of a Type 3 font (9.3.6).
    for unclipped in [page(0, "(AA) Tj"), page(7, "/T3 1 Tf (a) Tj")] {
        assert!(clipped_by(&unclipped).2.is_none());
        assert!(!last_flags(&unclipped).contains(CharFlags::CLIP_UNKNOWN));
    }
    let whole = (picture, marks, path);
    for between in ["/T3 1 Tf (a) Tj", "/White gs", "/White gs /T3 1 Tf (a) Tj"] {
        let shown = page(7, &format!("(AA) Tj {between}"));
        assert!(clipped_by(&shown) == whole, "{between}");
        assert!(
            last_flags(&shown).contains(CharFlags::CLIP_UNKNOWN),
            "{between}"
        );
    }
}

/// 8.11.3.2: past a hidden layer the graphics state is what it would be past the
/// same one shown, so its text clips what follows it and paints nothing.
#[test]
fn hidden_text_clips_what_follows_its_layer() {
    let page = |layer: &str, mode: u32, text: &str| {
        drawn_among(&format!(
            "/OC /{layer} BDC BT /F0 40 Tf {mode} Tr 5 10 Td 0 0 1 rg ({text}) Tj ET EMC \
             1 0 0 rg 0 0 60 60 re f"
        ))
    };
    let shown = clipped_by(&page("On", 7, "A"));
    assert!(shown.2.is_some());
    // The mode that fills too fills nothing where it is hidden.
    for mode in [4, 5, 6, 7] {
        assert!(clipped_by(&page("Off", mode, "A")) == shown, "{mode} Tr");
    }
    // And one that shows nothing there is to clip by clips everything away.
    assert_eq!(clipped_by(&page("Off", 7, "\\001")).1, "None");
}
