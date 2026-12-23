//! A host-supplied face puts text on the page (plans 05, 15).
//!
//! This is the gap that stands between the engine and drawing text when no
//! fonts are embedded: a document that names Helvetica and embeds nothing
//! extracts its text perfectly and draws none of it, because the engine
//! bundles no faces and the host supplies them.
//! The seam that closes it is [`tinker_pdf::FontProvider`], and this proves
//! the whole path — provider to glyph outline to ink on the page.
//!
//! The face is synthesised here rather than read from the system, so the test
//! is identical on every platform and the repository carries no font anyone
//! has to licence.

mod type1_support;
mod written_support;

use std::sync::Arc;

use tinker_pdf::{Document, FontProvider, FontRequest, RenderOptions, SimpleFontProvider};
use tinker_pdf_cos::DocumentBuilder;

/// A TrueType font whose every glyph from 32 upward is the same filled box.
///
/// Enough to answer "did a glyph get drawn", which is the question. Real
/// shapes are the font crate's business and are tested there.
fn boxy_font() -> Vec<u8> {
    // A filled square, as one contour of four on-curve points.
    let mut glyph = Vec::new();
    glyph.extend_from_slice(&1i16.to_be_bytes()); // one contour
    glyph.extend_from_slice(&0i16.to_be_bytes()); // xMin
    glyph.extend_from_slice(&0i16.to_be_bytes()); // yMin
    glyph.extend_from_slice(&700i16.to_be_bytes()); // xMax
    glyph.extend_from_slice(&700i16.to_be_bytes()); // yMax
    glyph.extend_from_slice(&3u16.to_be_bytes()); // last point of contour 0
    glyph.extend_from_slice(&0u16.to_be_bytes()); // no instructions
    glyph.extend_from_slice(&[0x01, 0x01, 0x01, 0x01]); // on-curve, word deltas
    for dx in [0i16, 700, 0, -700] {
        glyph.extend_from_slice(&dx.to_be_bytes());
    }
    for dy in [0i16, 0, 700, 0] {
        glyph.extend_from_slice(&dy.to_be_bytes());
    }

    let mut head = vec![0u8; 54];
    head[18..20].copy_from_slice(&1000u16.to_be_bytes()); // unitsPerEm
    head[50..52].copy_from_slice(&1i16.to_be_bytes()); // long loca

    // Glyphs below 32 are empty; every one from 32 up is the box.
    //
    // `loca` gives each glyph its own slice of `glyf`, so the shape has to be
    // repeated once per glyph rather than pointed at repeatedly. Offsets that
    // merely repeat make every glyph *empty* — a glyph is empty precisely
    // when its entry equals the next — which draws nothing at all and looks
    // exactly like a font that failed to load.
    const FIRST: usize = 32;
    const LAST: usize = 255;
    let size = glyph.len() as u32;

    let mut glyf = Vec::with_capacity(glyph.len() * (LAST + 1 - FIRST));
    for _ in FIRST..=LAST {
        glyf.extend_from_slice(&glyph);
    }

    let mut loca = Vec::new();
    for index in 0..=LAST + 1 {
        let offset = (index.saturating_sub(FIRST)) as u32 * size;
        loca.extend_from_slice(&offset.to_be_bytes());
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

/// A page of base-14 text with no embedded font: the shape of most simple
/// documents, and the one the engine could not draw.
fn document() -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F0", b"Helvetica");
    builder.add_page(200.0, 100.0, |page| {
        page.text(b"F0", 24.0, 20.0, 40.0, "HELLO");
    });
    built("document", builder)
}

fn ink(bitmap: &tinker_pdf::Bitmap) -> usize {
    bitmap
        .data
        .chunks_exact(bitmap.components())
        .filter(|p| p[0] < 250)
        .count()
}

/// Without a provider **and without the bundled faces**, which is what this
/// crate's default build is. `cfg`-gated rather than deleted: it is still the
/// claim a default build makes, and a `bundled-fonts` build makes the opposite
/// one three tests below, as a build carrying the `fallback-scripts` faces
/// does in [`without_a_provider_the_fallback_faces_draw_the_text`].
#[test]
#[cfg(not(any(feature = "bundled-fonts", feature = "fallback-scripts")))]
fn without_a_provider_the_text_is_extracted_but_not_drawn() {
    let doc = Document::open(document()).expect("it opens");
    let page = doc.page(0).expect("a page");

    assert!(
        page.text().plain_text().contains("HELLO"),
        "the metrics are built in, so extraction works regardless"
    );

    let bitmap = page.render(&RenderOptions::default());
    assert_eq!(ink(&bitmap), 0, "and nothing is drawn");
    assert!(
        bitmap
            .warnings
            .contains(&tinker_pdf::RenderWarning::UnreadableFont),
        "the gap is reported rather than silent: {:?}",
        bitmap.warnings
    );
}

#[test]
fn a_supplied_face_puts_the_text_on_the_page() {
    let provider = Arc::new(SimpleFontProvider::new(boxy_font()));
    let doc = Document::open(document())
        .expect("it opens")
        .with_fonts(provider);

    let bitmap = doc
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default());

    assert!(
        ink(&bitmap) > 0,
        "the substitute drew nothing, warnings: {:?}",
        bitmap.warnings
    );
    assert!(
        !bitmap
            .warnings
            .contains(&tinker_pdf::RenderWarning::UnreadableFont),
        "and the font is no longer unreadable"
    );
}

/// The glyphs must land where the text is, not merely somewhere. A substitute
/// drawn at the wrong scale or origin still puts ink on the page.
#[test]
fn the_substituted_glyphs_land_where_the_text_is() {
    let provider = Arc::new(SimpleFontProvider::new(boxy_font()));
    let doc = Document::open(document())
        .expect("it opens")
        .with_fonts(provider);
    let bitmap = doc
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default());

    // The text starts at (20, 40) in a 200x100 page at 72 dpi, so in device
    // space it runs rightward from x=20 and upward from y=60 counting down.
    let mut min_x = u32::MAX;
    let mut max_y = 0u32;
    let components = bitmap.components();
    for y in 0..bitmap.height {
        for x in 0..bitmap.width {
            let at = (y as usize) * bitmap.stride + (x as usize) * components;
            if bitmap.data.get(at).is_some_and(|v| *v < 250) {
                min_x = min_x.min(x);
                max_y = max_y.max(y);
            }
        }
    }

    assert!(min_x != u32::MAX, "there is ink to locate");
    assert!(
        (18..=24).contains(&min_x),
        "the first glyph starts at the text origin, not at {min_x}"
    );
    assert!(
        (55..=65).contains(&max_y),
        "and sits on the baseline, not at {max_y}"
    );
}

/// A provider that declines leaves the page exactly as it was, rather than
/// drawing a placeholder nobody asked for.
///
/// Not true of a `bundled-fonts` build, nor of one carrying the
/// `fallback-scripts` faces, and deliberately so: there, a declining provider
/// falls through to the faces this build carries, which is the whole point of
/// the chain ([`without_a_provider_the_fallback_faces_draw_the_text`]).
#[test]
#[cfg(not(any(feature = "bundled-fonts", feature = "fallback-scripts")))]
fn a_declining_provider_changes_nothing() {
    struct Declines;
    impl FontProvider for Declines {
        fn substitute(&self, _request: &FontRequest) -> Option<Arc<Vec<u8>>> {
            None
        }
    }

    let doc = Document::open(document())
        .expect("it opens")
        .with_fonts(Arc::new(Declines));
    let bitmap = doc
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default());

    assert_eq!(ink(&bitmap), 0);
    assert!(bitmap
        .warnings
        .contains(&tinker_pdf::RenderWarning::UnreadableFont));
}

/// The request has to carry enough for a host to pick a face, and it has to
/// describe the font the document actually named.
#[test]
fn the_provider_is_told_which_font_is_wanted() {
    use std::sync::Mutex;

    struct Records(Mutex<Vec<FontRequest>>);
    impl FontProvider for Records {
        fn substitute(&self, request: &FontRequest) -> Option<Arc<Vec<u8>>> {
            if let Ok(mut seen) = self.0.lock() {
                seen.push(request.clone());
            }
            None
        }
    }

    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F0", b"Times-BoldItalic");
    builder.add_page(100.0, 50.0, |page| {
        page.text(b"F0", 12.0, 5.0, 20.0, "x");
    });

    let records = Arc::new(Records(Mutex::new(Vec::new())));
    let doc = Document::open(built("substitute", builder))
        .expect("it opens")
        .with_fonts(records.clone());
    let _ = doc
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default());

    let seen = records.0.lock().expect("not poisoned").clone();
    assert_eq!(seen.len(), 1, "asked once, got: {seen:?}");
    assert_eq!(seen[0].base_font, "Times-BoldItalic");
    assert!(seen[0].bold && seen[0].italic, "read from the name");
}

/// A document that embeds its own font must keep using it. A substitute is a
/// different face with different outlines, and preferring it would change how
/// a correctly embedded document looks.
#[test]
fn an_embedded_font_is_not_replaced() {
    struct Loud;
    impl FontProvider for Loud {
        fn substitute(&self, _request: &FontRequest) -> Option<Arc<Vec<u8>>> {
            panic!("a document that embeds its font must not ask for a substitute");
        }
    }

    // The fixture embeds nothing, so an embedded-font document is built by
    // hand: a font dictionary whose descriptor carries a FontFile2.
    let program = boxy_font();
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"%PDF-1.7\n");
    bytes.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    bytes.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n");
    bytes.extend_from_slice(
        b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100]\n\
          /Resources << /Font << /F0 4 0 R >> >> /Contents 6 0 R >>\nendobj\n",
    );
    bytes.extend_from_slice(
        b"4 0 obj\n<< /Type /Font /Subtype /TrueType /BaseFont /Boxy\n\
          /FirstChar 32 /LastChar 126 /FontDescriptor 5 0 R >>\nendobj\n",
    );
    bytes.extend_from_slice(
        b"5 0 obj\n<< /Type /FontDescriptor /FontName /Boxy /Flags 32 /FontFile2 7 0 R >>\nendobj\n",
    );
    let content = b"BT /F0 24 Tf 20 40 Td (HELLO) Tj ET\n";
    bytes.extend_from_slice(
        format!("6 0 obj\n<< /Length {} >>\nstream\n", content.len()).as_bytes(),
    );
    bytes.extend_from_slice(content);
    bytes.extend_from_slice(b"endstream\nendobj\n");
    bytes.extend_from_slice(
        format!("7 0 obj\n<< /Length {} >>\nstream\n", program.len()).as_bytes(),
    );
    bytes.extend_from_slice(&program);
    bytes.extend_from_slice(b"\nendstream\nendobj\n");
    bytes.extend_from_slice(b"trailer\n<< /Size 8 /Root 1 0 R >>\n%%EOF\n");

    let doc = Document::open(bytes)
        .expect("it opens")
        .with_fonts(Arc::new(Loud));
    let bitmap = doc
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default());

    assert!(ink(&bitmap) > 0, "and the embedded font still draws");
}

/// Adobe's stream cipher, encrypting, so a test can build a Type 1 program
/// the way a font tool would: `tinker_pdf_font::type1`'s own, after `pad`
/// lead bytes a reader discards.
fn t1_encrypt(plain: &[u8], key: u16, pad: usize) -> Vec<u8> {
    tinker_pdf_font::type1::encrypt(plain, key, &vec![0x55u8; pad])
}

/// A Type 1 program whose glyph `A` is a filled 600-unit box.
fn type1_program() -> Vec<u8> {
    let num = |v: i32, out: &mut Vec<u8>| {
        if (-107..=107).contains(&v) {
            out.push((v + 139) as u8);
        } else if (108..=1131).contains(&v) {
            let v = v - 108;
            out.push((v / 256 + 247) as u8);
            out.push((v % 256) as u8);
        } else {
            out.push(255);
            out.extend_from_slice(&v.to_be_bytes());
        }
    };

    let mut cs = Vec::new();
    num(0, &mut cs);
    num(700, &mut cs);
    cs.push(13); // hsbw: no side bearing, 700 wide
    num(0, &mut cs);
    num(0, &mut cs);
    cs.push(21); // rmoveto
    num(600, &mut cs);
    cs.push(6); // hlineto
    num(600, &mut cs);
    cs.push(7); // vlineto
    num(-600, &mut cs);
    cs.push(6); // hlineto
    cs.push(9); // closepath
    cs.push(14); // endchar

    let encrypted = t1_encrypt(&cs, 4330, 4);

    let mut private = Vec::new();
    private.extend_from_slice(
        b"dup /Private 8 dict dup begin
/lenIV 4 def
",
    );
    private.extend_from_slice(
        b"/CharStrings 1 dict dup begin
",
    );
    private.extend_from_slice(format!("/A {} RD ", encrypted.len()).as_bytes());
    private.extend_from_slice(&encrypted);
    private.extend_from_slice(
        b" ND
end
end
",
    );

    let mut out = Vec::new();
    out.extend_from_slice(
        b"%!PS-AdobeFont-1.0: Boxy
",
    );
    out.extend_from_slice(
        b"/FontMatrix [0.001 0 0 0.001 0 0] readonly def
",
    );
    out.extend_from_slice(
        b"/Encoding 256 array
dup 65 /A put
readonly def
",
    );
    out.extend_from_slice(
        b"currentfile eexec
",
    );
    out.extend_from_slice(&t1_encrypt(&private, 55_665, 4));
    out
}

/// 9.9: `/FontFile` is a Type 1 program. Before this existed its bytes went to
/// the sfnt and CFF parsers, both of which declined them correctly — so an
/// embedded Type 1 font drew nothing at all and reported only that some font
/// was unreadable.
#[test]
fn an_embedded_type1_font_draws() {
    let program = type1_program();

    let mut bytes = Vec::new();
    bytes.extend_from_slice(
        b"%PDF-1.7
",
    );
    bytes.extend_from_slice(
        b"1 0 obj
<< /Type /Catalog /Pages 2 0 R >>
endobj
",
    );
    bytes.extend_from_slice(
        b"2 0 obj
<< /Type /Pages /Count 1 /Kids [3 0 R] >>
endobj
",
    );
    bytes.extend_from_slice(
        b"3 0 obj
<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 60]
          /Resources << /Font << /F0 4 0 R >> >> /Contents 6 0 R >>
endobj
",
    );
    bytes.extend_from_slice(
        b"4 0 obj
<< /Type /Font /Subtype /Type1 /BaseFont /Boxy
          /FirstChar 65 /LastChar 65 /Widths [700] /FontDescriptor 5 0 R >>
endobj
",
    );
    bytes.extend_from_slice(
        b"5 0 obj
<< /Type /FontDescriptor /FontName /Boxy /Flags 4 /FontFile 7 0 R >>
endobj
",
    );
    let content = b"BT /F0 40 Tf 10 10 Td (A) Tj ET
";
    bytes.extend_from_slice(
        format!(
            "6 0 obj
<< /Length {} >>
stream
",
            content.len()
        )
        .as_bytes(),
    );
    bytes.extend_from_slice(content);
    bytes.extend_from_slice(
        b"endstream
endobj
",
    );
    bytes.extend_from_slice(
        format!(
            "7 0 obj
<< /Length {} /Length1 {} >>
stream
",
            program.len(),
            program.len()
        )
        .as_bytes(),
    );
    bytes.extend_from_slice(&program);
    bytes.extend_from_slice(
        b"
endstream
endobj
",
    );
    bytes.extend_from_slice(
        b"trailer
<< /Size 8 /Root 1 0 R >>
%%EOF
",
    );

    let doc = Document::open(bytes).expect("it opens");
    let page = doc.page(0).expect("a page");
    let bitmap = page.render(&RenderOptions::default());

    assert!(
        ink(&bitmap) > 0,
        "the Type 1 glyph drew nothing, warnings: {:?}",
        bitmap.warnings
    );
    assert!(
        !bitmap
            .warnings
            .contains(&tinker_pdf::RenderWarning::UnreadableFont),
        "and the font is no longer unreadable"
    );
}

/// A page drawing `shown` at 50 points in a Type 1 font embedding
/// [`encoded_type1`]: `encoding` its `/Encoding` entry, if any, and
/// `to_unicode` its `/ToUnicode` CMap's one `bfchar` line, if any.
fn type1_page(encoding: Option<&str>, to_unicode: Option<&str>, shown: &str) -> Vec<u8> {
    let program = encoded_type1();
    let encoding = encoding
        .map(|encoding| format!(" /Encoding {encoding}"))
        .unwrap_or_default();
    let unicode = if to_unicode.is_some() {
        " /ToUnicode 8 0 R"
    } else {
        ""
    };
    let cmap = format!(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
         /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
         1 begincodespacerange\n<00> <FF>\nendcodespacerange\n\
         1 beginbfchar\n{}\nendbfchar\nendcmap\n\
         CMapName currentdict /CMap defineresource pop\nend\nend\n",
        to_unicode.unwrap_or("<20> <0020>")
    );
    let content = format!("BT /F0 50 Tf 10 20 Td ({shown}) Tj ET");
    render_support::raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 80] \
          /Resources << /Font << /F0 5 0 R >> >> /Contents 4 0 R >>"
            .to_vec(),
        render_support::raw_stream("", content.as_bytes()),
        format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /Fixture /FirstChar 65 \
             /LastChar 70 /Widths [800 800 800 800 800 800] /FontDescriptor 6 0 R\
             {encoding}{unicode} >>"
        )
        .into_bytes(),
        b"<< /Type /FontDescriptor /FontName /Fixture /Flags 32 \
          /FontBBox [0 0 1000 1000] /ItalicAngle 0 /Ascent 1000 /Descent 0 \
          /CapHeight 700 /StemV 80 /FontFile 7 0 R >>"
            .to_vec(),
        type1_support::font_file(&program),
        render_support::raw_stream("", cmap.as_bytes()),
    ])
}

/// A Type 1 program of three glyphs of three shapes — `A` tall, `B` wide,
/// and `ornament1`, a name with no Unicode meaning, a small square high up —
/// whose built-in encoding puts `A` at 65, `B` at 66 and `ornament1` at 70.
fn encoded_type1() -> type1_support::Program {
    use type1_support::{n, rect, ENDCHAR, HSBW};
    type1_support::program(
        &[
            (".notdef", [n(&[0, 800]), vec![HSBW, ENDCHAR]].concat()),
            ("A", rect(800, 0, 0, 300, 700)),
            ("B", rect(800, 0, 0, 700, 300)),
            ("ornament1", rect(800, 300, 500, 200, 200)),
        ],
        &[],
        &[(65, "A"), (66, "B"), (70, "ornament1")],
    )
}

/// The page's pixels.
fn pixels(bytes: Vec<u8>) -> Vec<u8> {
    let doc = Document::open(bytes).expect("it opens");
    let bitmap = doc
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default());
    assert!(ink(&bitmap) > 0, "it drew: {:?}", bitmap.warnings);
    bitmap.data
}

/// **The encoding's glyph name chooses a Type 1 charstring** (ISO 32000-2
/// 9.6.5.2): before this, the code's *text* chose it, so a `/Differences` name
/// with no Unicode meaning fell through to the built-in encoding and drew
/// that code's glyph, and a `/ToUnicode` naming another letter drew that
/// letter. Each now draws the glyph the encoding names, pixel for pixel the
/// page that reaches the same glyph by a route nothing disputes.
#[test]
fn a_type1_glyph_is_chosen_by_its_encoding_name() {
    // `/Differences` names `ornament1` for code 65, whose built-in glyph is
    // `A`; the twin reaches `ornament1` through the built-in encoding's 70.
    let named = pixels(type1_page(
        Some("<< /Differences [65 /ornament1] >>"),
        None,
        "A",
    ));
    let twin = pixels(type1_page(None, None, "F"));
    assert_eq!(
        named, twin,
        "code 65 draws ornament1, as the encoding names"
    );
    let a = pixels(type1_page(None, None, "A"));
    assert_ne!(named, a, "and not the built-in encoding's A");

    // `/ToUnicode` says code 66 is the letter A, and `/Differences` names B;
    // the twin draws B with nothing to dispute.
    let disputed = pixels(type1_page(
        Some("<< /Differences [66 /B] >>"),
        Some("<42> <0041>"),
        "B",
    ));
    let twin = pixels(type1_page(None, None, "B"));
    assert_eq!(disputed, twin, "code 66 draws B, as the encoding names");
    assert_ne!(disputed, a, "and not the A its text names");
}

// ---- the bundled faces (roadmap Tier 1) ----------------------------------
//
// Everything above is about the seam: a face the *host* supplies. These are
// about the other answer, for the host that has none — the twelve Liberation
// faces a `bundled-fonts` build carries. The tests are `cfg`-gated rather than
// skipped at run time, so a build without the feature does not compile them
// and cannot report them as passing.

/// **A base-14 document draws its text with no provider installed.**
///
/// The exact document the first test in this file renders blank. That pair is
/// the whole claim of the feature, and it is why the two live in one file: the
/// gap and its closing are the same fixture, one `--features` apart.
#[test]
#[cfg(feature = "bundled-fonts")]
fn a_bundled_build_draws_base_fourteen_text_with_no_provider() {
    let doc = Document::open(document()).expect("it opens");
    let page = doc.page(0).expect("a page");
    let bitmap = page.render(&RenderOptions::default());

    assert!(
        ink(&bitmap) > 0,
        "nothing was drawn, warnings: {:?}",
        bitmap.warnings
    );
    assert!(
        !bitmap
            .warnings
            .contains(&tinker_pdf::RenderWarning::UnreadableFont),
        "and the font is not reported unreadable: {:?}",
        bitmap.warnings
    );
}

/// **A host provider still wins**, and the bundled set answers only what it
/// declines.
///
/// Turning the feature on must not take a face away from anybody. The check is
/// per *request* rather than per document: this provider answers for the
/// regular face and declines symbolic fonts, and both halves have to hold at
/// once.
#[test]
#[cfg(feature = "bundled-fonts")]
fn a_host_provider_is_asked_first_and_the_bundled_faces_only_after() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Counting(AtomicUsize);
    impl FontProvider for Counting {
        fn substitute(&self, _: &FontRequest) -> Option<Arc<Vec<u8>>> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Some(Arc::new(boxy_font()))
        }
    }

    let provider = Arc::new(Counting(AtomicUsize::new(0)));
    let doc = Document::open(document())
        .expect("it opens")
        .with_fonts(provider.clone());
    let bitmap = doc
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default());

    assert!(provider.0.load(Ordering::Relaxed) > 0, "the host was asked");
    assert!(ink(&bitmap) > 0, "and its face drew: {:?}", bitmap.warnings);

    // The host's face is the boxy one, so every glyph is a filled square and
    // the page is far darker than Liberation would make it. Ink count is the
    // cheapest way to tell the two apart without a fingerprint.
    let bundled = Document::open(document())
        .expect("it opens")
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default());
    assert!(
        ink(&bitmap) > ink(&bundled),
        "the host's boxes ({}) should out-ink Liberation ({})",
        ink(&bitmap),
        ink(&bundled)
    );

    // And for a CJK request (FT-01.9): the host is asked first for an
    // unembedded Adobe-Japan1 font, and its face draws `日` as that face's
    // lower-left quarter box and nothing else of the em; a host that
    // declines is asked as well, and Source Han Sans JP draws the character
    // after it, with nothing reported.
    #[cfg(feature = "cmap-predefined")]
    {
        use render_support::{LOWER_RIGHT, UPPER_LEFT};

        struct Hosting {
            asked: AtomicUsize,
            face: Option<Vec<u8>>,
        }
        impl FontProvider for Hosting {
            fn substitute(&self, _: &FontRequest) -> Option<Arc<Vec<u8>>> {
                self.asked.fetch_add(1, Ordering::Relaxed);
                self.face.clone().map(Arc::new)
            }
        }

        let (_, encoding, info, characters) = CJK_COLLECTIONS[0];
        let drawn = |provider: Arc<Hosting>| {
            Document::open(cjk_collection_page(encoding, info, characters))
                .expect("it opens")
                .with_fonts(provider)
                .page(0)
                .expect("a page")
                .render(&RenderOptions::default())
        };
        let host = Arc::new(Hosting {
            asked: AtomicUsize::new(0),
            face: Some(fallback_face(true, false)),
        });
        let hosted = drawn(Arc::clone(&host));
        assert!(host.asked.load(Ordering::Relaxed) > 0, "the host was asked");
        assert!(!reports(&hosted), "{:?}", hosted.warnings);
        let pen = CJK_PENS[0];
        assert!(
            inked(&hosted, 120.0, pen, CJK_SIZE, centre(LOWER_LEFT)),
            "the host's 日 is its lower-left box"
        );
        for quarter in [LOWER_RIGHT, UPPER_LEFT, UPPER_RIGHT] {
            assert!(
                !inked(&hosted, 120.0, pen, CJK_SIZE, centre(quarter)),
                "and nothing of the em but that box"
            );
        }

        let declining = Arc::new(Hosting {
            asked: AtomicUsize::new(0),
            face: None,
        });
        let bundled = drawn(Arc::clone(&declining));
        assert!(
            declining.asked.load(Ordering::Relaxed) > 0,
            "a declining host is asked too"
        );
        assert!(bundled.warnings.is_empty(), "{:?}", bundled.warnings);
        assert!(
            ink_in_em(&bundled, 120.0, pen, CJK_SIZE) > drawn_floor(CJK_SIZE),
            "the bundled face draws 日 after the host declines"
        );
    }
}

/// **A symbolic font is still declined**, feature or no feature.
///
/// Symbol and ZapfDingbats are two of the standard 14 and neither has a
/// Liberation equivalent. Drawing a text face for one puts letters where the
/// document meant arrows: legible, plausible and wrong, which is worse than
/// the gap it replaces. So this is the one row of the standard 14 the feature
/// deliberately does not close, and it is asserted rather than assumed.
///
/// With `fallback-scripts` as well, no font-level substitute draws the font
/// all the same, and the reading path draws each code's character, the one
/// Symbol's built-in encoding names (Annex D.5) — `abgd` is αβγδ — from the
/// face the fallback lookup gives it (`docs/design/fallback-faces.md`, "The
/// two paths"): `b` alone inks the box Noto Sans's β fills, below the
/// baseline where a text face's `b` stops at it.
#[test]
#[cfg(feature = "bundled-fonts")]
fn a_symbolic_font_is_declined_by_the_bundled_faces_too() {
    let drawn = |text: &str| {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Symbol");
        builder.add_page(200.0, 100.0, |page| {
            page.text(b"F0", 24.0, 20.0, 40.0, text);
        });
        Document::open(built(
            "a symbolic font is declined by the bundled faces too",
            builder,
        ))
        .expect("it opens")
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default())
    };
    let bitmap = drawn("abgd");
    #[cfg(not(feature = "fallback-scripts"))]
    {
        assert_eq!(ink(&bitmap), 0, "a symbolic font draws nothing");
        assert!(
            bitmap
                .warnings
                .contains(&tinker_pdf::RenderWarning::UnreadableFont),
            "and says so: {:?}",
            bitmap.warnings
        );
    }
    #[cfg(feature = "fallback-scripts")]
    {
        assert!(ink(&bitmap) > 0, "the fallback faces draw αβγδ");
        assert!(bitmap.warnings.is_empty(), "{:?}", bitmap.warnings);
        let beta = drawn("b");
        let want = face_box(
            &["Noto Sans"],
            '\u{3B2}',
            24.0,
            (20.0, 40.0),
            f64::from(beta.height),
        );
        let ink = ink_box(&beta, 0, beta.width as usize).expect("β inks");
        let inside = ink[0] as f64 >= want[0] - 1.0
            && ink[1] as f64 >= want[1] - 1.0
            && ink[2] as f64 <= want[2] + 1.0
            && ink[3] as f64 <= want[3] + 1.0;
        let filling = (ink[2] - ink[0] + 1) as f64 >= 0.7 * (want[2] - want[0])
            && (ink[3] - ink[1] + 1) as f64 >= 0.7 * (want[3] - want[1]);
        assert!(
            inside && filling,
            "β is not drawn as Noto Sans draws it: inks {ink:?}, the face {want:?}"
        );
    }
}

/// What `builder` writes, held to the validate-on-save helper as a document
/// this engine wrote from nothing it did not write.
#[track_caller]
fn built(label: &str, builder: tinker_pdf::DocumentBuilder) -> Vec<u8> {
    let bytes = builder.finish();
    written_support::authored(label, &bytes);
    bytes
}

/// A page showing two CIDs in `font`, a Type 0 font of `encoding` over a
/// CIDFontType0 descendant whose `/CIDSystemInfo` is `info` and which embeds
/// no program: the shape of an unembedded CJK font. Written by hand, because
/// the builder embeds every font it writes.
fn composite_page(encoding: &str, info: &str, content: &str) -> Vec<u8> {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100]\n\
         /Resources << /Font << /F0 5 0 R >> >> /Contents 4 0 R >>"
            .to_string(),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
        format!(
            "<< /Type /Font /Subtype /Type0 /BaseFont /KozMinPr6N-Regular \
             /Encoding {encoding} /DescendantFonts [6 0 R] >>"
        ),
        format!(
            "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /KozMinPr6N-Regular \
             {info} /FontDescriptor 7 0 R /DW 1000 >>"
        ),
        "<< /Type /FontDescriptor /FontName /KozMinPr6N-Regular /Flags 4 \
         /FontBBox [0 -120 1000 880] /ItalicAngle 0 /Ascent 880 /Descent -120 \
         /CapHeight 740 /StemV 80 >>"
            .to_string(),
    ];
    let mut out = String::from("%PDF-1.7\n");
    for (index, object) in objects.iter().enumerate() {
        out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", index + 1));
    }
    out.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\n%%EOF\n",
        objects.len() + 1
    ));
    out.into_bytes()
}

/// **The provider is told the character collection** (FT-01.2): an
/// unembedded Adobe-Japan1 font's request carries the registry, the
/// ordering and the supplement its descendant names, so a provider can
/// choose a face by the characters its CIDs stand for. A recording provider
/// is the host's, asked before any bundled face, so the same holds in the
/// default and the `bundled-fonts` builds.
#[test]
fn the_provider_is_told_the_character_collection() {
    use std::sync::Mutex;
    use tinker_pdf::CharacterCollection;

    struct Records(Mutex<Vec<FontRequest>>);
    impl FontProvider for Records {
        fn substitute(&self, request: &FontRequest) -> Option<Arc<Vec<u8>>> {
            if let Ok(mut seen) = self.0.lock() {
                seen.push(request.clone());
            }
            None
        }
    }

    let asked = |info: &str| {
        let records = Arc::new(Records(Mutex::new(Vec::new())));
        let doc = Document::open(composite_page(
            "/Identity-H",
            info,
            "BT /F0 24 Tf 20 40 Td <00410042> Tj ET",
        ))
        .expect("it opens")
        .with_fonts(records.clone());
        let _ = doc
            .page(0)
            .expect("a page")
            .render(&RenderOptions::default());
        let seen = records.0.lock().expect("not poisoned").clone();
        assert_eq!(seen.len(), 1, "asked once for the font, got: {seen:?}");
        seen.into_iter().next().expect("one request")
    };

    let request = asked("/CIDSystemInfo << /Registry (Adobe) /Ordering (Japan1) /Supplement 6 >>");
    assert_eq!(request.base_font, "KozMinPr6N-Regular");
    assert_eq!(
        request.character_collection,
        Some(CharacterCollection {
            registry: "Adobe".to_string(),
            ordering: "Japan1".to_string(),
            supplement: Some(6),
        })
    );

    // Leniently, as rendering reads it: names for strings, no supplement.
    let request = asked("/CIDSystemInfo << /Registry /Adobe /Ordering /Japan1 >>");
    assert_eq!(
        request.character_collection,
        Some(CharacterCollection {
            registry: "Adobe".to_string(),
            ordering: "Japan1".to_string(),
            supplement: None,
        })
    );

    // A descendant that names no collection carries none.
    assert_eq!(asked("").character_collection, None);
}

/// A simple font's request carries no character collection.
#[test]
fn a_simple_fonts_request_names_no_character_collection() {
    use std::sync::Mutex;

    struct Records(Mutex<Vec<FontRequest>>);
    impl FontProvider for Records {
        fn substitute(&self, request: &FontRequest) -> Option<Arc<Vec<u8>>> {
            if let Ok(mut seen) = self.0.lock() {
                seen.push(request.clone());
            }
            None
        }
    }
    let records = Arc::new(Records(Mutex::new(Vec::new())));
    let doc = Document::open(document())
        .expect("it opens")
        .with_fonts(records.clone());
    let _ = doc
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default());
    let seen = records.0.lock().expect("not poisoned").clone();
    assert!(!seen.is_empty(), "the base-14 font is asked for");
    assert!(seen
        .iter()
        .all(|request| request.character_collection.is_none()));
}

/// A page drawing one code in `/F0`, the font dictionary object 5, whose
/// descriptor is object 6 — or, for a composite font, whose descendant is
/// object 7 and the descendant's descriptor object 6. Written by hand,
/// because the builder embeds every font it describes.
fn described_page(
    font: &str,
    descriptor: &str,
    descendant: Option<&str>,
    content: &str,
) -> Vec<u8> {
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100]\n\
         /Resources << /Font << /F0 5 0 R >> >> /Contents 4 0 R >>"
            .to_string(),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
        font.to_string(),
        descriptor.to_string(),
    ];
    if let Some(descendant) = descendant {
        objects.push(descendant.to_string());
    }
    let mut out = String::from("%PDF-1.7\n");
    for (index, object) in objects.iter().enumerate() {
        out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", index + 1));
    }
    out.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\n%%EOF\n",
        objects.len() + 1
    ));
    out.into_bytes()
}

/// **The provider is told the PANOSE** (FT-12.2): a font's request carries
/// the family class and the ten PANOSE bytes its descriptor's `/Style`
/// states (9.8.3.2) — a simple font's own descriptor, and a composite font's
/// descendant's — and nothing where the descriptor states none or states it
/// malformed. A recording provider is the host's, asked before any bundled
/// face, so this holds in the default and the `bundled-fonts` builds.
#[test]
fn the_provider_is_told_the_panose() {
    use std::sync::Mutex;

    struct Records(Mutex<Vec<FontRequest>>);
    impl FontProvider for Records {
        fn substitute(&self, request: &FontRequest) -> Option<Arc<Vec<u8>>> {
            if let Ok(mut seen) = self.0.lock() {
                seen.push(request.clone());
            }
            None
        }
    }

    let asked = |bytes: Vec<u8>| {
        let records = Arc::new(Records(Mutex::new(Vec::new())));
        let doc = Document::open(bytes)
            .expect("it opens")
            .with_fonts(records.clone());
        let _ = doc
            .page(0)
            .expect("a page")
            .render(&RenderOptions::default());
        let seen = records.0.lock().expect("not poisoned").clone();
        assert_eq!(seen.len(), 1, "asked once for the font, got: {seen:?}");
        seen.into_iter().next().expect("one request")
    };

    // A sans face of class 8, subclass 1.
    let simple = asked(described_page(
        "<< /Type /Font /Subtype /TrueType /BaseFont /Sans /FirstChar 65 \
         /LastChar 65 /Widths [600] /FontDescriptor 6 0 R >>",
        "<< /Type /FontDescriptor /FontName /Sans /Flags 32 \
         /FontBBox [0 0 1000 1000] /ItalicAngle 0 /Ascent 800 /Descent -200 \
         /CapHeight 700 /StemV 80 /Style << /Panose <0801020B0604020202020204> >> >>",
        None,
        "BT /F0 24 Tf 20 40 Td (A) Tj ET",
    ));
    assert_eq!(simple.base_font, "Sans");
    assert_eq!(simple.family_class, Some(0x0801));
    assert_eq!(simple.panose, Some([2, 0x0B, 6, 4, 2, 2, 2, 2, 2, 4]));

    // A composite font's classification is its descendant's, 9.8.3.2's own
    // example.
    let composite = asked(described_page(
        "<< /Type /Font /Subtype /Type0 /BaseFont /Mincho /Encoding /Identity-H \
         /DescendantFonts [7 0 R] >>",
        "<< /Type /FontDescriptor /FontName /Mincho /Flags 6 \
         /FontBBox [0 -120 1000 880] /ItalicAngle 0 /Ascent 880 /Descent -120 \
         /CapHeight 740 /StemV 80 /Style << /Panose <01 05 02 02 03 00 00 00 00 00 00 00> >> >>",
        Some(
            "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /Mincho \
             /CIDSystemInfo << /Registry (Adobe) /Ordering (Japan1) /Supplement 6 >> \
             /FontDescriptor 6 0 R /DW 1000 >>",
        ),
        "BT /F0 24 Tf 20 40 Td <0041> Tj ET",
    ));
    assert_eq!(composite.family_class, Some(0x0105));
    assert_eq!(composite.panose, Some([2, 2, 3, 0, 0, 0, 0, 0, 0, 0]));

    // Eleven bytes state nothing, and nothing is made of them.
    let short = asked(described_page(
        "<< /Type /Font /Subtype /TrueType /BaseFont /Sans /FirstChar 65 \
         /LastChar 65 /Widths [600] /FontDescriptor 6 0 R >>",
        "<< /Type /FontDescriptor /FontName /Sans /Flags 32 \
         /FontBBox [0 0 1000 1000] /ItalicAngle 0 /Ascent 800 /Descent -200 \
         /CapHeight 700 /StemV 80 /Style << /Panose <0801020B06040202020202> >> >>",
        None,
        "BT /F0 24 Tf 20 40 Td (A) Tj ET",
    ));
    assert_eq!((short.family_class, short.panose), (None, None));

    // And a standard-14 font, which has no descriptor, states none either.
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F0", b"Times-Roman");
    builder.add_page(100.0, 50.0, |page| {
        page.text(b"F0", 12.0, 5.0, 20.0, "x");
    });
    let standard = asked(built("panose, a standard font", builder));
    assert_eq!((standard.family_class, standard.panose), (None, None));
}

/// A page drawing one code in `/F0`, the font dictionary `font` as object 5;
/// `more` are objects 6 on — a descendant, a descriptor, a `/ToUnicode`
/// stream, each written whole. Written by hand, because the builder embeds
/// every font it writes.
fn font_page(font: &str, more: &[String], content: &str) -> Vec<u8> {
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100]\n\
         /Resources << /Font << /F0 5 0 R >> >> /Contents 4 0 R >>"
            .to_string(),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
        font.to_string(),
    ];
    objects.extend(more.iter().cloned());
    let mut out = String::from("%PDF-1.7\n");
    for (index, object) in objects.iter().enumerate() {
        out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", index + 1));
    }
    out.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\n%%EOF\n",
        objects.len() + 1
    ));
    out.into_bytes()
}

/// A `/ToUnicode` stream object whose CMap's code space is `bytes` bytes wide
/// and which maps `chars` (`<code> <UTF-16BE>` pairs) and `ranges`
/// (`<low> <high> <UTF-16BE>` triples).
fn to_unicode_stream(
    bytes: usize,
    chars: &[(&str, &str)],
    ranges: &[(&str, &str, &str)],
) -> String {
    let zero = "00".repeat(bytes);
    let full = "FF".repeat(bytes);
    let mut body = format!(
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n\
         1 begincodespacerange <{zero}> <{full}> endcodespacerange\n"
    );
    if !chars.is_empty() {
        body.push_str(&format!("{} beginbfchar\n", chars.len()));
        for (code, text) in chars {
            body.push_str(&format!("<{code}> <{text}>\n"));
        }
        body.push_str("endbfchar\n");
    }
    if !ranges.is_empty() {
        body.push_str(&format!("{} beginbfrange\n", ranges.len()));
        for (low, high, text) in ranges {
            body.push_str(&format!("<{low}> <{high}> <{text}>\n"));
        }
        body.push_str("endbfrange\n");
    }
    body.push_str("endcmap CMapName currentdict /CMap defineresource pop end end");
    format!("<< /Length {} >>\nstream\n{body}\nendstream", body.len())
}

/// The one request a render of `bytes` asks its provider for, the provider a
/// recording one that declines. The recording provider is the host's, asked
/// before any bundled face, so the default and the `bundled-fonts` builds
/// ask alike.
fn the_request(bytes: Vec<u8>) -> FontRequest {
    use std::sync::Mutex;

    struct Records(Mutex<Vec<FontRequest>>);
    impl FontProvider for Records {
        fn substitute(&self, request: &FontRequest) -> Option<Arc<Vec<u8>>> {
            if let Ok(mut seen) = self.0.lock() {
                seen.push(request.clone());
            }
            None
        }
    }
    let records = Arc::new(Records(Mutex::new(Vec::new())));
    let doc = Document::open(bytes)
        .expect("it opens")
        .with_fonts(records.clone());
    let _ = doc
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default());
    let mut seen = records.0.lock().expect("not poisoned").clone();
    assert_eq!(seen.len(), 1, "asked once for the font");
    seen.pop().expect("one request")
}

/// A Type 0 font of `/Identity-H` over an unembedded CIDFontType2 in the
/// collection `registry`-`ordering`, its descriptor's flags `flags`, and a
/// `/ToUnicode` where `to_unicode` is one: the page [`font_page`] writes.
fn composite_with(
    registry: &str,
    ordering: &str,
    flags: u32,
    to_unicode: Option<String>,
) -> Vec<u8> {
    let mapped = if to_unicode.is_some() {
        " /ToUnicode 8 0 R"
    } else {
        ""
    };
    let mut more = vec![
        format!(
            "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /UnknownFace \
             /CIDSystemInfo << /Registry ({registry}) /Ordering ({ordering}) /Supplement 0 >> \
             /FontDescriptor 7 0 R /DW 1000 >>"
        ),
        format!(
            "<< /Type /FontDescriptor /FontName /UnknownFace /Flags {flags} \
             /FontBBox [0 -200 1000 800] /ItalicAngle 0 /Ascent 800 /Descent -200 \
             /CapHeight 700 /StemV 80 >>"
        ),
    ];
    more.extend(to_unicode);
    font_page(
        &format!(
            "<< /Type /Font /Subtype /Type0 /BaseFont /UnknownFace /Encoding /Identity-H \
             /DescendantFonts [6 0 R]{mapped} >>"
        ),
        &more,
        "BT /F0 24 Tf 20 40 Td <0001> Tj ET",
    )
}

/// A simple TrueType font named `name`, unembedded, of descriptor flags
/// `flags`, stating widths for codes 65 to 67, its encoding `encoding`.
fn simple_with(name: &str, flags: u32, encoding: &str) -> Vec<u8> {
    simple_showing(name, flags, encoding, "ABC")
}

/// [`simple_with`]'s font showing `shown`, a literal string's bytes, from
/// (20, 40) at 24 points.
fn simple_showing(name: &str, flags: u32, encoding: &str, shown: &str) -> Vec<u8> {
    font_page(
        &format!(
            "<< /Type /Font /Subtype /TrueType /BaseFont /{name} {encoding} \
             /FirstChar 65 /LastChar 67 /Widths [600 600 600] /FontDescriptor 6 0 R >>"
        ),
        &[format!(
            "<< /Type /FontDescriptor /FontName /{name} /Flags {flags} \
             /FontBBox [0 -200 1000 800] /ItalicAngle 0 /Ascent 800 /Descent -200 \
             /CapHeight 700 /StemV 80 >>"
        )],
        &format!("BT /F0 24 Tf 20 40 Td ({shown}) Tj ET"),
    )
}

/// **The provider is told the collection and the scripts** (FT-13.6): a
/// request carries a composite font's `/CIDSystemInfo` collection and that it
/// is composite, and the Unicode scripts its mapped text covers, the script
/// most of its characters are in first, whether that text holds an emoji, and
/// the characters it names that draw something. The mapped text is a
/// composite font's `/ToUnicode`, its lowest 65 536 codes at most however far
/// a range runs; a simple font's codes it states a width for, through its
/// encoding; and nothing for a symbolic font, or a composite one with no
/// `/ToUnicode`. A recording provider is the host's, so this holds in the
/// default and the `bundled-fonts` builds.
#[test]
fn the_provider_is_told_the_collection_and_the_scripts() {
    use tinker_pdf::CharacterCollection;

    // Three Arabic letters, two Latin, a space and a zero-width joiner: the
    // space and the joiner draw nothing and are named by no script.
    let mixed = to_unicode_stream(
        2,
        &[
            ("0001", "0628"),
            ("0002", "062A"),
            ("0003", "062B"),
            ("0004", "0041"),
            ("0005", "0042"),
            ("0006", "0020"),
            ("0007", "200D"),
        ],
        &[],
    );
    let identity = the_request(composite_with("Adobe", "Identity", 32, Some(mixed)));
    assert!(identity.composite);
    assert_eq!(
        identity.character_collection,
        Some(CharacterCollection {
            registry: "Adobe".to_string(),
            ordering: "Identity".to_string(),
            supplement: Some(0),
        })
    );
    assert_eq!(identity.scripts, [*b"Arab", *b"Latn"], "most first");
    assert_eq!(identity.characters, ['A', 'B', 'ب', 'ت', 'ث']);
    assert!(!identity.emoji);

    // A tie goes to the script the lowest code reaches first.
    let tied = to_unicode_stream(2, &[("0001", "3042"), ("0002", "4E2D")], &[]);
    let japan = the_request(composite_with("Adobe", "Japan1", 4, Some(tied)));
    assert_eq!(
        japan
            .character_collection
            .as_ref()
            .map(|c| c.ordering.as_str()),
        Some("Japan1")
    );
    assert_eq!(japan.scripts, [*b"Hira", *b"Hani"]);
    assert_eq!(japan.characters, ['あ', '中']);

    // A composite font with no `/ToUnicode` names no text, so a provider has
    // no character to read its substitute by.
    let bare = the_request(composite_with("Adobe", "Identity", 32, None));
    assert!(bare.composite);
    assert!(bare.scripts.is_empty() && bare.characters.is_empty() && !bare.emoji);

    // Emoji: a character drawn as one by default, or a pictograph that
    // U+FE0F asks to be one; U+FE0E asks for text, and a pictograph alone is
    // text. A private-use character draws nothing a provider could know.
    for (text, emoji) in [
        ("D83DDE00", true),
        ("2764FE0F", true),
        ("D83DDE00FE0E", false),
        ("2764", false),
    ] {
        let page = composite_with(
            "Adobe",
            "Identity",
            32,
            Some(to_unicode_stream(
                2,
                &[("0001", text), ("0002", "E000")],
                &[],
            )),
        );
        let request = the_request(page);
        assert_eq!(request.emoji, emoji, "{text}");
        assert!(
            !request.characters.contains(&'\u{E000}'),
            "private use is named by no script"
        );
    }

    // A range of four billion codes is read as far as the bound, and no
    // further.
    let endless = to_unicode_stream(4, &[], &[("00000000", "FFFFFFFF", "0041")]);
    let bounded = the_request(composite_with("Adobe", "Identity", 32, Some(endless)));
    assert!(bounded.characters.len() <= 1 << 16);
    assert!(
        bounded.characters.last().is_some_and(|c| *c <= '\u{10040}'),
        "the lowest 65 536 codes: {:?}",
        bounded.characters.last()
    );
    assert_eq!(
        bounded.scripts.first(),
        Some(b"Hani"),
        "the script most of the plane's first characters are in"
    );

    // A simple font: the codes it states a width for, through its encoding.
    let latin = the_request(simple_with("UnknownSans", 32, "/Encoding /WinAnsiEncoding"));
    assert!(!latin.composite);
    assert_eq!(latin.character_collection, None);
    assert_eq!(latin.scripts, [*b"Latn"]);
    assert_eq!(latin.characters, ['A', 'B', 'C']);
    let greek = the_request(simple_with(
        "UnknownGreek",
        32,
        "/Encoding << /Differences [65 /uni0391 /uni0392 /uni0393] >>",
    ));
    assert_eq!(greek.scripts, [*b"Grek"]);
    assert_eq!(greek.characters, ['Α', 'Β', 'Γ']);

    // A symbolic font's codes name its own glyphs, not characters.
    let symbolic = the_request(simple_with("UnknownDingbats", 4, ""));
    assert!(symbolic.symbolic);
    assert!(symbolic.scripts.is_empty() && symbolic.characters.is_empty());
}

// ---- a substituted face read by character (FT-01.3) -------------------------

mod render_support;

use render_support::{
    composite_fonts_page, fallback_face, substituted_cjk_page, to_unicode_body, FaceBox,
    UnembeddedFont, CJK_PENS, CJK_SIZE, JAPAN1, LOWER_LEFT, NOTDEF_BOX, UPPER_RIGHT,
};

/// The centre of a box in the face's 1000-unit em.
fn centre([x0, y0, x1, y1]: FaceBox) -> (f64, f64) {
    (
        f64::from(i32::from(x0) + i32::from(x1)) / 2.0,
        f64::from(i32::from(y0) + i32::from(y1)) / 2.0,
    )
}

/// A point of the em inside no character's box, the `.notdef`'s or the
/// vertical form's: only a decoy, the whole em, inks it.
const DECOY_ONLY: (f64, f64) = (950.0, 500.0);

/// Whether the pixel under the point `at` of a glyph's 1000-unit em is
/// inked, the glyph's origin at `origin` and its size `size` in points, on a
/// page `height` points tall drawn at 1x.
fn inked(
    bitmap: &tinker_pdf::Bitmap,
    height: f64,
    origin: (f64, f64),
    size: f64,
    at: (f64, f64),
) -> bool {
    let x = origin.0 + at.0 * size / 1000.0;
    let y = height - (origin.1 + at.1 * size / 1000.0);
    let (x, y) = (x.floor() as usize, y.floor() as usize);
    let at = y * bitmap.stride + x * bitmap.components();
    bitmap.data.get(at).is_some_and(|value| *value < 128)
}

/// **Without a provider, the fallback faces draw the text** of an unembedded
/// font no font-level substitute draws (`docs/design/fallback-faces.md`,
/// "The two paths"): Helvetica's `HELLO`, from Noto Sans, the Latin face,
/// reporting nothing — and the same behind a provider that declines.
#[test]
#[cfg(all(feature = "fallback-scripts", not(feature = "bundled-fonts")))]
fn without_a_provider_the_fallback_faces_draw_the_text() {
    struct Declines;
    impl FontProvider for Declines {
        fn substitute(&self, _request: &FontRequest) -> Option<Arc<Vec<u8>>> {
            None
        }
    }
    for declining in [false, true] {
        let mut doc = Document::open(document()).expect("it opens");
        if declining {
            doc = doc.with_fonts(Arc::new(Declines));
        }
        let page = doc.page(0).expect("a page");
        assert!(page.text().plain_text().contains("HELLO"));
        let bitmap = page.render(&RenderOptions::default());
        assert!(ink(&bitmap) > 0, "the Latin face draws the text");
        assert!(bitmap.warnings.is_empty(), "{:?}", bitmap.warnings);
    }
}

/// **A glyph name Annex D lists draws and reads as its character** (9.6.5.4,
/// 9.10.2): an unembedded font whose `/Differences` names `eacute`, `Scaron`
/// and `alpha` is, to the pixel and in its text, the one that names them by
/// their values, `uni00E9`, `uni0160` and `uni03B1`, and not the letters its
/// codes are in the standard encoding. The face is the host's, so every build
/// draws it alike.
#[test]
fn a_listed_glyph_name_draws_and_reads_as_its_character() {
    let sans = include_bytes!("../../tinker-pdf-font/data/liberation/LiberationSans-Regular.ttf");
    let named = |names: &str| {
        let encoding = format!("/Encoding << /Differences [65 {names}] >>");
        let page = simple_with("Unembedded", 32, &encoding);
        let text = Document::open(page.clone())
            .expect("it opens")
            .page(0)
            .expect("a page")
            .text()
            .plain_text();
        let drawn = drawn_with(page, sans.to_vec());
        assert!(drawn.warnings.is_empty(), "{names}: {:?}", drawn.warnings);
        (text.trim().to_string(), drawn.data)
    };
    let (text, drawn) = named("/eacute /Scaron /alpha");
    let (by_value, drawn_by_value) = named("/uni00E9 /uni0160 /uni03B1");
    let (letters, drawn_letters) = named("/A /B /C");
    assert_eq!(text, "éŠα");
    assert_eq!(by_value, text);
    assert_eq!(letters, "ABC");
    assert!(drawn == drawn_by_value, "the glyphs the values name");
    assert!(drawn != drawn_letters, "and not the letters of the codes");
}

/// The box a glyph's ink fills on a 1x render, `[x0, y0, x1, y1]` in pixels,
/// within the columns `from..to`; `None` where it inks none of them.
#[cfg(any(feature = "fallback-scripts", feature = "bundled-fonts"))]
fn ink_box(bitmap: &tinker_pdf::Bitmap, from: usize, to: usize) -> Option<[usize; 4]> {
    let mut found: Option<[usize; 4]> = None;
    for y in 0..bitmap.height as usize {
        for x in from..to.min(bitmap.width as usize) {
            let at = y * bitmap.stride + x * bitmap.components();
            if bitmap.data.get(at).is_some_and(|value| *value < 128) {
                found = Some(match found {
                    None => [x, y, x, y],
                    Some([x0, y0, x1, y1]) => [x0.min(x), y0.min(y), x1.max(x), y1.max(y)],
                });
            }
        }
    }
    found
}

/// The box, in pixels on a 1x render of a page `height` points tall, the
/// glyph of `c` in the first of `families` the build carries that maps it
/// fills at `size` points from `origin`: its outline's points' extent.
#[cfg(feature = "fallback-scripts")]
fn face_box(families: &[&str], c: char, size: f64, origin: (f64, f64), height: f64) -> [f64; 4] {
    use tinker_pdf_font::{glyf, Segment, Sfnt};
    for family in families {
        let Some(program) = tinker_pdf_font::bundled::fallback_face(family) else {
            continue;
        };
        let sfnt = Sfnt::parse(&program).expect("the face reads");
        let Some(glyph) = sfnt.glyph_for_char(c).filter(|glyph| *glyph != 0) else {
            continue;
        };
        let outline = glyf::outline(&sfnt, glyph).expect("the glyph reads");
        let units = f64::from(sfnt.units_per_em);
        let mut extent = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        for segment in &outline.segments {
            let points: Vec<(f64, f64)> = match *segment {
                Segment::MoveTo { x, y } | Segment::LineTo { x, y } => vec![(x, y)],
                Segment::QuadTo { cx, cy, x, y } => vec![(cx, cy), (x, y)],
                Segment::CurveTo {
                    c1x,
                    c1y,
                    c2x,
                    c2y,
                    x,
                    y,
                } => vec![(c1x, c1y), (c2x, c2y), (x, y)],
                Segment::Close => vec![],
            };
            for (x, y) in points {
                let (x, y) = (
                    origin.0 + x * size / units,
                    height - (origin.1 + y * size / units),
                );
                extent = [
                    extent[0].min(x),
                    extent[1].min(y),
                    extent[2].max(x),
                    extent[3].max(y),
                ];
            }
        }
        return extent;
    }
    panic!("no face of {families:?} maps {c:?}");
}

/// **A glyph the substitute lacks is drawn from its script's face**
/// (`docs/design/fallback-faces.md`, "The two paths"): an unembedded simple
/// font whose `/Differences` names Ethiopic HA, Cherokee A and N-ARY
/// SUMMATION by their `uni` names, with no font-level substitute to draw
/// them, draws each in the
/// face the lookup gives it — Noto Sans Ethiopic, Noto Sans Cherokee, and
/// the Latin face's summation, the mathematics face's where it has none —
/// each glyph's ink inside the box its outline fills at its place, and
/// filling most of it, and reports nothing.
///
/// With `bundled-fonts` the Liberation substitute draws the summation, which
/// it has, and the Ethiopic and Cherokee letters, which it lacks, are the
/// lookup's all the same: read by their codes it would draw its `A` and `B`
/// (`substitute_glyph_by_cmap`).
#[test]
#[cfg(all(
    feature = "fallback-scripts",
    feature = "fallback-scripts-limited",
    feature = "fallback-math",
))]
fn a_glyph_the_substitute_lacks_is_drawn_from_its_scripts_face() {
    let encoding = "/Encoding << /Differences [65 /uni1200 /uni13A0 /uni2211] >>";
    let text = Document::open(simple_with("Unembedded", 32, encoding))
        .expect("it opens")
        .page(0)
        .expect("a page")
        .text()
        .plain_text();
    assert_eq!(text.trim(), "\u{1200}\u{13A0}\u{2211}");
    for (code, c, families) in [
        ('A', '\u{1200}', &["Noto Sans Ethiopic"][..]),
        ('B', '\u{13A0}', &["Noto Sans Cherokee"][..]),
        ('C', '\u{2211}', &["Noto Sans", "Noto Sans Math"][..]),
    ] {
        if cfg!(feature = "bundled-fonts") && c == '\u{2211}' {
            continue;
        }
        // Each alone on a page of its own, from (20, 40) at 24 points.
        let bytes = font_page(
            &format!(
                "<< /Type /Font /Subtype /TrueType /BaseFont /Unembedded {encoding} \
                 /FirstChar 65 /LastChar 67 /Widths [600 600 600] /FontDescriptor 6 0 R >>"
            ),
            &["<< /Type /FontDescriptor /FontName /Unembedded /Flags 32 \
               /FontBBox [0 -200 1000 800] /ItalicAngle 0 /Ascent 800 /Descent -200 \
               /CapHeight 700 /StemV 80 >>"
                .to_string()],
            &format!("BT /F0 24 Tf 20 40 Td ({code}) Tj ET"),
        );
        let bitmap = Document::open(bytes)
            .expect("it opens")
            .page(0)
            .expect("a page")
            .render(&RenderOptions::default());
        assert!(bitmap.warnings.is_empty(), "{c:?}: {:?}", bitmap.warnings);
        let height = f64::from(bitmap.height);
        let want = face_box(families, c, 24.0, (20.0, 40.0), height);
        let drawn = ink_box(&bitmap, 0, bitmap.width as usize)
            .unwrap_or_else(|| panic!("{c:?} inks nothing"));
        let inside = drawn[0] as f64 >= want[0] - 1.0
            && drawn[1] as f64 >= want[1] - 1.0
            && drawn[2] as f64 <= want[2] + 1.0
            && drawn[3] as f64 <= want[3] + 1.0;
        let filling = (drawn[2] - drawn[0] + 1) as f64 >= 0.7 * (want[2] - want[0])
            && (drawn[3] - drawn[1] + 1) as f64 >= 0.7 * (want[3] - want[1]);
        assert!(
            inside && filling,
            "{c:?} is not drawn as its face draws it: inks {drawn:?}, the face {want:?}"
        );
    }
}

/// The box, in pixels on a 1x render of a page `height` points tall, the
/// glyph of `c` in FT-01's face for `region` fills at `size` points from
/// `origin`: its CFF outline's points' extent.
#[cfg(feature = "cjk-fonts")]
fn han_box(
    region: tinker_pdf_font::bundled::Region,
    c: char,
    size: f64,
    origin: (f64, f64),
    height: f64,
) -> [f64; 4] {
    use tinker_pdf_font::bundled::cjk_face;
    use tinker_pdf_font::{Cff, Segment, Sfnt};
    let program = cjk_face(region).expect("the region's face");
    let sfnt = Sfnt::parse(&program).expect("the face reads");
    let glyph = sfnt
        .glyph_for_char(c)
        .filter(|glyph| *glyph != 0)
        .expect("the face maps it");
    let cff = sfnt
        .table(u32::from_be_bytes(*b"CFF "))
        .and_then(Cff::parse)
        .expect("its CFF outlines read");
    let outline = cff.outline(glyph).expect("the glyph reads");
    let units = f64::from(sfnt.units_per_em);
    let mut extent = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for segment in &outline.segments {
        let points: Vec<(f64, f64)> = match *segment {
            Segment::MoveTo { x, y } | Segment::LineTo { x, y } => vec![(x, y)],
            Segment::QuadTo { cx, cy, x, y } => vec![(cx, cy), (x, y)],
            Segment::CurveTo {
                c1x,
                c1y,
                c2x,
                c2y,
                x,
                y,
            } => vec![(c1x, c1y), (c2x, c2y), (x, y)],
            Segment::Close => vec![],
        };
        for (x, y) in points {
            let (x, y) = (
                origin.0 + x * size / units,
                height - (origin.1 + y * size / units),
            );
            extent = [
                extent[0].min(x),
                extent[1].min(y),
                extent[2].max(x),
                extent[3].max(y),
            ];
        }
    }
    extent
}

/// Whether what `bitmap` inks is in the box `want` and fills most of it, and
/// the two boxes.
#[cfg(feature = "cjk-fonts")]
fn fills(bitmap: &tinker_pdf::Bitmap, want: [f64; 4]) -> (bool, String) {
    let drawn = ink_box(bitmap, 0, bitmap.width as usize).expect("the page inks");
    let inside = drawn[0] as f64 >= want[0] - 1.0
        && drawn[1] as f64 >= want[1] - 1.0
        && drawn[2] as f64 <= want[2] + 1.0
        && drawn[3] as f64 <= want[3] + 1.0;
    let filling = (drawn[2] - drawn[0] + 1) as f64 >= 0.7 * (want[2] - want[0])
        && (drawn[3] - drawn[1] + 1) as f64 >= 0.7 * (want[3] - want[1]);
    (
        inside && filling,
        format!("inks {drawn:?}, the face {want:?}"),
    )
}

/// **A character the substitute lacks is the lookup's, not its code's**
/// (`docs/design/fallback-faces.md`, "The two paths"): an unembedded simple
/// font whose `/Differences` names 日 at code 65, for which the bundled
/// faces give the Liberation substitute, which has no Han, draws Source Han
/// Sans's 日, its ink inside the box that face's outline fills at its place
/// and filling most of it, and reports nothing. Read by its code, the
/// substitute would draw its `A` there (`substitute_glyph_by_cmap`).
#[test]
#[cfg(feature = "bundled-fonts")]
fn a_character_the_substitute_lacks_is_drawn_from_the_lookups_face() {
    let bytes = font_page(
        "<< /Type /Font /Subtype /TrueType /BaseFont /Unembedded \
         /Encoding << /Differences [65 /uni65E5] >> /FirstChar 65 /LastChar 65 \
         /Widths [1000] /FontDescriptor 6 0 R >>",
        &["<< /Type /FontDescriptor /FontName /Unembedded /Flags 32 \
           /FontBBox [0 -200 1000 800] /ItalicAngle 0 /Ascent 800 /Descent -200 \
           /CapHeight 700 /StemV 80 >>"
            .to_string()],
        "BT /F0 24 Tf 20 40 Td (A) Tj ET",
    );
    let bitmap = Document::open(bytes)
        .expect("it opens")
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default());
    assert!(bitmap.warnings.is_empty(), "{:?}", bitmap.warnings);
    let height = f64::from(bitmap.height);
    let region = tinker_pdf_font::bundled::Region::SimplifiedChinese;
    let want = han_box(region, '\u{65E5}', 24.0, (20.0, 40.0), height);
    let (drawn, how) = fills(&bitmap, want);
    assert!(drawn, "日 is not drawn as Source Han Sans draws it: {how}");
}

/// **A script the reading path refuses is reported by name**
/// (`docs/design/fallback-faces.md`, "The reading path, drawn and
/// reported"): an unembedded font whose `/Differences` names two Arabic
/// letters, which a glyph a character at a time would draw unjoined, draws
/// neither from Noto Sans Arabic, and the page reports
/// `RenderWarning::ScriptNotDrawn` naming the font and `Arab`, once.
#[test]
#[cfg(feature = "fallback-scripts")]
fn a_script_the_reading_path_refuses_is_reported_by_name() {
    let encoding = "/Encoding << /Differences [65 /uni0628 /uni062A /uni0041] >>";
    let bytes = simple_with("Unembedded", 32, encoding);
    let doc = Document::open(bytes).expect("it opens");
    let bitmap = doc
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default());
    let refused = tinker_pdf::RenderWarning::ScriptNotDrawn {
        font: "F0".to_string(),
        script: "Arab".to_string(),
    };
    let named: Vec<&tinker_pdf::RenderWarning> = bitmap
        .warnings
        .iter()
        .filter(|warning| matches!(warning, tinker_pdf::RenderWarning::ScriptNotDrawn { .. }))
        .collect();
    assert_eq!(named, [&refused], "{:?}", bitmap.warnings);
    // The two letters' cells ink nothing, the font having no program; with
    // `bundled-fonts` each inks the Liberation substitute's own `.notdef`,
    // the one glyph for both, where read by their codes they would be its
    // `A` and `B` (`substitute_glyph_by_cmap`): each alone on a page of its
    // own inks what the other does, and the Latin letter alone inks
    // otherwise. The Latin letter after them is drawn.
    if cfg!(feature = "bundled-fonts") {
        let alone = |shown: &str| {
            Document::open(simple_showing("Unembedded", 32, encoding, shown))
                .expect("it opens")
                .page(0)
                .expect("a page")
                .render(&RenderOptions::default())
                .data
        };
        let (beh, teh, latin) = (alone("A"), alone("B"), alone("C"));
        assert!(
            beh.iter().any(|value| *value < 128),
            "the substitute's .notdef inks nothing"
        );
        assert!(beh == teh, "the two letters are not the one .notdef");
        assert!(beh != latin, "the Latin letter is drawn as the .notdef");
    } else {
        assert!(
            ink_box(&bitmap, 20, 48).is_none(),
            "an Arabic letter was drawn"
        );
    }
    assert!(
        ink_box(&bitmap, 49, 63).is_some(),
        "the Latin letter was not drawn"
    );
}

/// **An embedded font's missing glyph is still the font's own `.notdef`**
/// (`docs/design/fallback-faces.md`, "The two paths"): a composite font
/// embedding Noto Sans, the Latin face, whose `/CIDToGIDMap` gives CID 1 no
/// glyph and whose `/ToUnicode` says it is Ethiopic HA, draws no glyph of
/// Noto Sans Ethiopic for it, reports the glyph it could not reach, and
/// refuses no script.
#[test]
#[cfg(feature = "fallback-scripts")]
fn an_embedded_fonts_missing_glyph_is_its_own_notdef() {
    let program = tinker_pdf_font::bundled::fallback_face("Noto Sans").expect("Noto Sans");
    let to_unicode = "/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
        /CMapName /HA def 1 begincodespacerange <0000> <FFFF> endcodespacerange \
        1 beginbfchar <0001> <1200> endbfchar endcmap \
        CMapName currentdict /CMap defineresource pop end end";
    let mut bytes = Vec::new();
    let mut offsets = Vec::new();
    let mut object = |bytes: &mut Vec<u8>, body: &[u8]| {
        offsets.push(bytes.len());
        bytes.extend_from_slice(format!("{} 0 obj\n", offsets.len()).as_bytes());
        bytes.extend_from_slice(body);
        bytes.extend_from_slice(b"\nendobj\n");
    };
    bytes.extend_from_slice(b"%PDF-1.7\n");
    object(&mut bytes, b"<< /Type /Catalog /Pages 2 0 R >>");
    object(&mut bytes, b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>");
    object(
        &mut bytes,
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] \
          /Resources << /Font << /F0 4 0 R >> >> /Contents 6 0 R >>",
    );
    object(
        &mut bytes,
        b"<< /Type /Font /Subtype /Type0 /BaseFont /NotoSans /Encoding /Identity-H \
          /DescendantFonts [5 0 R] /ToUnicode 9 0 R >>",
    );
    object(
        &mut bytes,
        b"<< /Type /Font /Subtype /CIDFontType2 /BaseFont /NotoSans \
          /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> \
          /FontDescriptor 7 0 R /CIDToGIDMap 10 0 R /DW 600 >>",
    );
    let content = b"BT /F0 24 Tf 20 40 Td <0001> Tj ET";
    let mut stream = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
    stream.extend_from_slice(content);
    stream.extend_from_slice(b"\nendstream");
    object(&mut bytes, &stream);
    object(
        &mut bytes,
        b"<< /Type /FontDescriptor /FontName /NotoSans /Flags 32 \
          /FontBBox [0 -200 1000 800] /ItalicAngle 0 /Ascent 800 /Descent -200 \
          /CapHeight 700 /StemV 80 /FontFile2 8 0 R >>",
    );
    let mut stream = format!("<< /Length {} >>\nstream\n", program.len()).into_bytes();
    stream.extend_from_slice(&program);
    stream.extend_from_slice(b"\nendstream");
    object(&mut bytes, &stream);
    let mut stream = format!("<< /Length {} >>\nstream\n", to_unicode.len()).into_bytes();
    stream.extend_from_slice(to_unicode.as_bytes());
    stream.extend_from_slice(b"\nendstream");
    object(&mut bytes, &stream);
    // CIDs 0 and 1, both glyph 0: CID 1 is one the font does not carry.
    let mut stream = b"<< /Length 4 >>\nstream\n".to_vec();
    stream.extend_from_slice(&[0, 0, 0, 0]);
    stream.extend_from_slice(b"\nendstream");
    object(&mut bytes, &stream);
    let xref = bytes.len();
    bytes.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes(),
    );
    for offset in &offsets {
        bytes.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    bytes.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            offsets.len() + 1
        )
        .as_bytes(),
    );

    let doc = Document::open(bytes).expect("it opens");
    let page = doc.page(0).expect("a page");
    assert_eq!(
        page.text().plain_text().trim(),
        "\u{1200}",
        "the text is HA"
    );
    let bitmap = page.render(&RenderOptions::default());
    assert!(
        reports(&bitmap),
        "the missing glyph is not reported: {:?}",
        bitmap.warnings
    );
    assert!(
        !bitmap
            .warnings
            .iter()
            .any(|warning| matches!(warning, tinker_pdf::RenderWarning::ScriptNotDrawn { .. })),
        "{:?}",
        bitmap.warnings
    );
    // Not Noto Sans Ethiopic's HA: its ink is not the box that face's glyph
    // fills there.
    let height = f64::from(bitmap.height);
    let want = face_box(
        &["Noto Sans Ethiopic"],
        '\u{1200}',
        24.0,
        (20.0, 40.0),
        height,
    );
    let drawn = ink_box(
        &bitmap,
        want[0].floor() as usize,
        want[2].ceil() as usize + 1,
    );
    let as_ha = drawn.is_some_and(|[x0, y0, x1, y1]| {
        (x0 as f64 - want[0]).abs() <= 1.0
            && (y0 as f64 - want[1]).abs() <= 1.0
            && (x1 as f64 - want[2]).abs() <= 1.0
            && (y1 as f64 - want[3]).abs() <= 1.0
    });
    assert!(
        !as_ha,
        "the embedded font's glyph was drawn from the lookup's face"
    );
}

/// A host provider answering every request with `face`, symbolic ones
/// included, as a CJK font's descriptor says it is.
fn provider_of(face: Vec<u8>) -> Arc<SimpleFontProvider> {
    Arc::new(SimpleFontProvider::new(face).substituting_symbolic())
}

/// `bytes` rendered at 1x with `face` supplied.
fn drawn_with(bytes: Vec<u8>, face: Vec<u8>) -> tinker_pdf::Bitmap {
    Document::open(bytes)
        .expect("it opens")
        .with_fonts(provider_of(face))
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default())
}

/// Whether `bitmap` reports a font it could not draw.
fn reports(bitmap: &tinker_pdf::Bitmap) -> bool {
    bitmap
        .warnings
        .contains(&tinker_pdf::RenderWarning::UnreadableFont)
}

/// The resource name every one-character page's font is given.
const FONT: &str = "F";

/// A one-character page in `font` at [`CJK_SIZE`], its pen at `(20, 20)` on a
/// 120-point-square page.
fn one_glyph_page(font: UnembeddedFont<'_>, code: &str) -> Vec<u8> {
    composite_fonts_page(
        120.0,
        120.0,
        &[font],
        &format!("BT /{FONT} {CJK_SIZE} Tf 20 20 Td <{code}> Tj ET"),
    )
}

/// **A substituted face draws a composite font by character, not by CID**
/// (`docs/design/fallback-faces.md`). An unembedded Adobe-Japan1 font under
/// `UniJIS-UTF16-H` shows `日本語A`, and a provider's face draws it whose
/// `cmap` gives each character its own quarter of the em and whose glyph at
/// each CID's number is a decoy filling the whole em: every character inks
/// its own quarter, and nothing else of its em — not another character's
/// quarter, not the `.notdef`'s centre, and not the corner only the decoy
/// covers. In a vertical font under `UniJIS-UTF16-V`, `、` is CID 7887, the
/// vertical comma, reached through `UniJIS-UTF32-V` as `、` and drawn in the
/// face's `vert` form. Nothing is reported.
#[cfg(feature = "cmap-predefined")]
#[test]
fn a_substituted_face_draws_a_composite_font_by_character_not_by_cid() {
    use render_support::{
        CJK_VERTICAL_PEN, FALLBACK_CHARACTERS, LOWER_RIGHT, UPPER_LEFT, VERTICAL_COMMA,
    };

    let bitmap = drawn_with(substituted_cjk_page(), fallback_face(true, true));
    assert!(!reports(&bitmap), "{:?}", bitmap.warnings);
    let quarters = [LOWER_LEFT, LOWER_RIGHT, UPPER_LEFT, UPPER_RIGHT];
    for (slot, (character, _, own)) in FALLBACK_CHARACTERS.iter().take(4).enumerate() {
        let pen = CJK_PENS[slot];
        assert!(
            inked(&bitmap, 120.0, pen, CJK_SIZE, centre(*own)),
            "{character} inks its own box"
        );
        for other in quarters.iter().filter(|quarter| *quarter != own) {
            assert!(
                !inked(&bitmap, 120.0, pen, CJK_SIZE, centre(*other)),
                "{character} inks no other character's box"
            );
        }
        for (point, what) in [(centre(NOTDEF_BOX), ".notdef"), (DECOY_ONLY, "the decoy")] {
            assert!(
                !inked(&bitmap, 120.0, pen, CJK_SIZE, point),
                "{character} draws not {what}"
            );
        }
    }
    // 9.7.4.3: the vertical origin stands `(w0 / 2, 880)` units above and
    // right of the glyph's own, `/DW 1000` and `/DW2`'s default.
    let (x, y) = CJK_VERTICAL_PEN;
    let origin = (x - 0.5 * CJK_SIZE, y - 0.88 * CJK_SIZE);
    assert!(
        inked(&bitmap, 120.0, origin, CJK_SIZE, centre(VERTICAL_COMMA.1)),
        "the vertical comma is drawn in the face's vertical form"
    );
    assert!(
        !inked(&bitmap, 120.0, origin, CJK_SIZE, centre(LOWER_LEFT)),
        "and not as the horizontal comma"
    );
}

/// **A CID no route reaches draws `.notdef` and reports.** `字`, which the
/// face has no character for, under `UniJIS-UTF16-H`; `<FFFF>`, which that
/// CMap maps to no CID; and an `Adobe-Identity` CIDFontType2 with no
/// `/ToUnicode` showing CID 1, which is no character of any collection —
/// drawn `.notdef` and reported even though glyph 1 of this face is a real
/// glyph, which is the price ruling 23 takes. Each draws the face's
/// `.notdef` and not the decoy at its CID's number. The same Identity font
/// with a `/ToUnicode` naming `日` draws `日`'s box and reports nothing.
///
/// `字` is a character the document says it shows, by its CID's in the
/// collection (9.10.2), so a build that carries a CJK face reaches it by one
/// route more: the lookup's, which gives the Japanese face to draw it from
/// (`docs/design/fallback-faces.md`, "The two paths").
#[test]
fn an_unreached_cid_draws_notdef_and_reports() {
    let japan1 = |code: &str| {
        one_glyph_page(
            UnembeddedFont {
                name: FONT,
                encoding: "/UniJIS-UTF16-H",
                subtype: "CIDFontType0",
                info: JAPAN1,
                to_unicode: None,
            },
            code,
        )
    };
    let identity = "/CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >>";
    let to_unicode = to_unicode_body(&[(0x0001, '\u{65e5}')]);
    let lacking = japan1("5B57");
    #[cfg(all(feature = "cjk-fonts", feature = "cmap-predefined"))]
    {
        let bitmap = drawn_with(lacking.clone(), fallback_face(true, false));
        assert!(!reports(&bitmap), "{:?}", bitmap.warnings);
        let region = tinker_pdf_font::bundled::Region::Japan;
        let (drawn, how) = fills(
            &bitmap,
            han_box(region, '\u{5B57}', CJK_SIZE, (20.0, 20.0), 120.0),
        );
        assert!(drawn, "字 is not drawn from the lookup's face: {how}");
    }
    let unreached = [
        #[cfg(not(all(feature = "cjk-fonts", feature = "cmap-predefined")))]
        ("a character the face does not have", lacking),
        ("a code the CMap maps to no CID", japan1("FFFF")),
        (
            "an Identity font with no /ToUnicode",
            one_glyph_page(
                UnembeddedFont {
                    name: FONT,
                    encoding: "/Identity-H",
                    subtype: "CIDFontType2",
                    info: identity,
                    to_unicode: None,
                },
                "0001",
            ),
        ),
    ];
    for (what, page) in unreached {
        let bitmap = drawn_with(page, fallback_face(true, false));
        assert!(reports(&bitmap), "{what}: reported, {:?}", bitmap.warnings);
        assert!(
            inked(&bitmap, 120.0, (20.0, 20.0), CJK_SIZE, centre(NOTDEF_BOX)),
            "{what}: the face's .notdef"
        );
        for (point, never) in [(DECOY_ONLY, "a decoy"), (centre(LOWER_LEFT), "glyph 1")] {
            assert!(
                !inked(&bitmap, 120.0, (20.0, 20.0), CJK_SIZE, point),
                "{what}: never {never}"
            );
        }
    }

    let mapped = one_glyph_page(
        UnembeddedFont {
            name: FONT,
            encoding: "/Identity-H",
            subtype: "CIDFontType2",
            info: identity,
            to_unicode: Some(&to_unicode),
        },
        "0001",
    );
    let bitmap = drawn_with(mapped, fallback_face(true, false));
    assert!(!reports(&bitmap), "{:?}", bitmap.warnings);
    assert!(inked(
        &bitmap,
        120.0,
        (20.0, 20.0),
        CJK_SIZE,
        centre(LOWER_LEFT)
    ));
    assert!(!inked(
        &bitmap,
        120.0,
        (20.0, 20.0),
        CJK_SIZE,
        centre(NOTDEF_BOX)
    ));
}

/// **A vertical font draws the face's vertical form**, and a face with no
/// `vert` draws the character upright: `、` under `UniJIS-UTF16-V` is the
/// vertical comma's CID, reached through `UniJIS-UTF32-V` as `、`.
#[cfg(feature = "cmap-predefined")]
#[test]
fn a_vertical_font_draws_the_faces_vertical_form() {
    use render_support::VERTICAL_COMMA;

    let page = || {
        composite_fonts_page(
            120.0,
            120.0,
            &[UnembeddedFont {
                name: FONT,
                encoding: "/UniJIS-UTF16-V",
                subtype: "CIDFontType0",
                info: JAPAN1,
                to_unicode: None,
            }],
            &format!("BT /{FONT} {CJK_SIZE} Tf 60 100 Td <3001> Tj ET"),
        )
    };
    let origin = (60.0 - 0.5 * CJK_SIZE, 100.0 - 0.88 * CJK_SIZE);
    for (with_vert, drawn, other) in [
        (true, VERTICAL_COMMA.1, LOWER_LEFT),
        (false, LOWER_LEFT, VERTICAL_COMMA.1),
    ] {
        let bitmap = drawn_with(page(), fallback_face(true, with_vert));
        assert!(!reports(&bitmap), "{:?}", bitmap.warnings);
        assert!(
            inked(&bitmap, 120.0, origin, CJK_SIZE, centre(drawn)),
            "with vert {with_vert}"
        );
        assert!(
            !inked(&bitmap, 120.0, origin, CJK_SIZE, centre(other)),
            "with vert {with_vert}"
        );
    }
}

/// **A face with no `cmap` keeps the index reading**: with no characters to
/// be read by — the corpus's synthetic face, the test faces — an Adobe-Japan1
/// CID is the face's glyph number, here the decoy at 3284, and nothing is
/// reported.
#[cfg(feature = "cmap-predefined")]
#[test]
fn a_face_with_no_cmap_keeps_the_index_reading() {
    let page = one_glyph_page(
        UnembeddedFont {
            name: FONT,
            encoding: "/UniJIS-UTF16-H",
            subtype: "CIDFontType0",
            info: JAPAN1,
            to_unicode: None,
        },
        "65E5",
    );
    let bitmap = drawn_with(page, fallback_face(false, false));
    assert!(!reports(&bitmap), "{:?}", bitmap.warnings);
    assert!(inked(&bitmap, 120.0, (20.0, 20.0), CJK_SIZE, DECOY_ONLY));
}

/// **A simple font's code takes only the readings a `cmap` admits.** An
/// unembedded WinAnsi TrueType font shows `A` and `B`: `A` reaches its box
/// through the face's `cmap`; `B`, which the face has no character for, draws
/// `.notdef` and reports, not glyph 66, the decoy its code would number. The
/// same face with no `cmap` keeps the code as the glyph number, and draws the
/// decoy for `B`.
#[test]
fn a_simple_font_takes_only_the_readings_a_cmap_admits() {
    let content =
        format!("BT /F {CJK_SIZE} Tf 20 20 Td (A) Tj ET BT /F {CJK_SIZE} Tf 120 20 Td (B) Tj ET");
    let page = simple_font_page(&content);
    let bitmap = drawn_with(page.clone(), fallback_face(true, false));
    // Where the build carries the `fallback-scripts` faces, the glyph the
    // face lacks is the Latin face's `B`, and nothing is reported.
    let lookup = cfg!(feature = "fallback-scripts");
    assert!(
        reports(&bitmap) != lookup,
        "B is reported where no face the build carries draws it: {:?}",
        bitmap.warnings
    );
    assert!(
        inked(&bitmap, 120.0, (20.0, 20.0), CJK_SIZE, centre(UPPER_RIGHT)),
        "A"
    );
    assert!(
        !inked(&bitmap, 120.0, (20.0, 20.0), CJK_SIZE, DECOY_ONLY),
        "A, not a decoy"
    );
    assert!(
        lookup || inked(&bitmap, 120.0, (120.0, 20.0), CJK_SIZE, centre(NOTDEF_BOX)),
        "B, .notdef"
    );
    assert!(
        !inked(&bitmap, 120.0, (120.0, 20.0), CJK_SIZE, DECOY_ONLY),
        "B, not glyph 66"
    );

    let bitmap = drawn_with(page, fallback_face(false, false));
    assert!(
        inked(&bitmap, 120.0, (120.0, 20.0), CJK_SIZE, DECOY_ONLY),
        "B as glyph 66"
    );
}

/// A 240 by 120 page showing `content` in `/F`, an unembedded, non-symbolic
/// WinAnsi TrueType font whose two codes `A` and `B` are each a full em wide.
fn simple_font_page(content: &str) -> Vec<u8> {
    render_support::raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 240 120] \
          /Resources << /Font << /F 5 0 R >> >> /Contents 4 0 R >>"
            .to_vec(),
        render_support::raw_stream("", content.as_bytes()),
        b"<< /Type /Font /Subtype /TrueType /BaseFont /Fallback-Simple \
          /Encoding /WinAnsiEncoding /FirstChar 65 /LastChar 66 /Widths [1000 1000] \
          /FontDescriptor 6 0 R >>"
            .to_vec(),
        b"<< /Type /FontDescriptor /FontName /Fallback-Simple /Flags 32 \
          /FontBBox [0 0 1000 1000] /ItalicAngle 0 /Ascent 1000 /Descent 0 \
          /CapHeight 700 /StemV 80 >>"
            .to_vec(),
    ])
}

/// **Without the tables, unembedded CJK text is reported**, never guessed: a
/// build without `cmap-predefined` maps no `UniJIS-UTF16-H` code to a CID and
/// inverts no collection, so each character of `日本語A` draws `.notdef` and
/// the page reports, the decoys at the codes' numbers undrawn.
#[cfg(not(feature = "cmap-predefined"))]
#[test]
fn without_the_tables_unembedded_cjk_text_is_reported() {
    let bitmap = drawn_with(substituted_cjk_page(), fallback_face(true, true));
    assert!(reports(&bitmap), "{:?}", bitmap.warnings);
    for pen in CJK_PENS {
        assert!(inked(&bitmap, 120.0, pen, CJK_SIZE, centre(NOTDEF_BOX)));
        assert!(!inked(&bitmap, 120.0, pen, CJK_SIZE, DECOY_ONLY));
    }
}

// ---- the bundled CJK faces (FT-01.9) ------------------------------------------

/// The registry's five CJK collections, each with the UTF-16 CMap its page is
/// encoded in, its `/CIDSystemInfo`, and three characters of its own script
/// its page shows: the pages a bundled build draws with each region's face.
const CJK_COLLECTIONS: [(&str, &str, &str, [char; 3]); 5] = [
    (
        "Japan1",
        "/UniJIS-UTF16-H",
        JAPAN1,
        ['\u{65e5}', '\u{672c}', '\u{8a9e}'],
    ),
    (
        "GB1",
        "/UniGB-UTF16-H",
        "/CIDSystemInfo << /Registry (Adobe) /Ordering (GB1) /Supplement 5 >>",
        ['\u{4e2d}', '\u{6587}', '\u{5b57}'],
    ),
    (
        "CNS1",
        "/UniCNS-UTF16-H",
        "/CIDSystemInfo << /Registry (Adobe) /Ordering (CNS1) /Supplement 7 >>",
        ['\u{4e2d}', '\u{570b}', '\u{5b57}'],
    ),
    (
        "Korea1",
        "/UniKS-UTF16-H",
        "/CIDSystemInfo << /Registry (Adobe) /Ordering (Korea1) /Supplement 2 >>",
        ['\u{d55c}', '\u{ad6d}', '\u{c5b4}'],
    ),
    (
        "KR",
        "/UniAKR-UTF16-H",
        "/CIDSystemInfo << /Registry (Adobe) /Ordering (KR) /Supplement 9 >>",
        ['\u{d55c}', '\u{ad6d}', '\u{c5b4}'],
    ),
];

/// A 300 by 120 page showing `characters` in one unembedded Type 0 font of
/// `encoding` and `/CIDSystemInfo` `info` — a CJK font's shape, its
/// descriptor symbolic — at [`CJK_SIZE`], each at its own pen of
/// [`CJK_PENS`].
fn cjk_collection_page(encoding: &str, info: &str, characters: [char; 3]) -> Vec<u8> {
    let mut content = String::new();
    for ((x, y), c) in CJK_PENS.iter().zip(characters) {
        content.push_str(&format!(
            "BT /{FONT} {CJK_SIZE} Tf {x} {y} Td <{:04X}> Tj ET\n",
            u32::from(c)
        ));
    }
    composite_fonts_page(
        300.0,
        120.0,
        &[UnembeddedFont {
            name: FONT,
            encoding,
            subtype: "CIDFontType0",
            info,
            to_unicode: None,
        }],
        &content,
    )
}

/// How many pixels of a glyph's em are inked: the square `size` points wide
/// from its origin, from the descender a CJK font's descriptor states, 120
/// units below the baseline, to its ascender 880 above, on a page `height`
/// points tall drawn at 1x.
#[cfg(any(not(feature = "cjk-fonts"), feature = "cmap-predefined"))]
fn ink_in_em(bitmap: &tinker_pdf::Bitmap, height: f64, origin: (f64, f64), size: f64) -> usize {
    let (left, right) = (origin.0.floor(), (origin.0 + size).ceil());
    let top = (height - (origin.1 + 0.88 * size)).floor().max(0.0);
    let bottom = (height - (origin.1 - 0.12 * size)).ceil();
    let (left, right, top, bottom) = (left as usize, right as usize, top as usize, bottom as usize);
    let mut inked = 0;
    for y in top..bottom.min(bitmap.height as usize) {
        for x in left..right.min(bitmap.width as usize) {
            let at = y * bitmap.stride + x * bitmap.components();
            if bitmap.data.get(at).is_some_and(|value| *value < 128) {
                inked += 1;
            }
        }
    }
    inked
}

/// The least a character's em is inked by a glyph that draws it: a
/// twentieth of the em, which a real ideograph or syllable passes many times
/// over and a `.notdef`, or no glyph at all, does not reach.
#[cfg(all(feature = "cjk-fonts", feature = "cmap-predefined"))]
fn drawn_floor(size: f64) -> usize {
    (size * size / 20.0) as usize
}

/// **A bundled build draws unembedded CJK text in every collection**
/// (FT-01.9): a page of each of the registry's five collections, its font
/// unembedded, its descriptor symbolic and no host provider installed, inks
/// every character's em through its region's face and reports nothing.
#[cfg(all(feature = "cjk-fonts", feature = "cmap-predefined"))]
#[test]
fn a_bundled_build_draws_unembedded_cjk_text_in_every_collection() {
    for (ordering, encoding, info, characters) in CJK_COLLECTIONS {
        let bitmap = Document::open(cjk_collection_page(encoding, info, characters))
            .expect("it opens")
            .page(0)
            .expect("a page")
            .render(&RenderOptions::default());
        assert!(
            bitmap.warnings.is_empty(),
            "{ordering}: nothing is reported, {:?}",
            bitmap.warnings
        );
        for (pen, c) in CJK_PENS.iter().zip(characters) {
            let ink = ink_in_em(&bitmap, 120.0, *pen, CJK_SIZE);
            assert!(
                ink > drawn_floor(CJK_SIZE),
                "{ordering}: {c} inks its em ({ink} pixels)"
            );
        }
    }
}

/// **A CJK request is never answered with a Latin face** (FT-01.9): an
/// unembedded Adobe-Japan1 font named `Helvetica`, its descriptor not
/// symbolic — the name and flags the Liberation faces answer — draws `日本`
/// through Source Han Sans JP and reports nothing, where Liberation Sans,
/// which has neither character, would draw `.notdef` and report it.
#[cfg(all(feature = "cjk-fonts", feature = "cmap-predefined"))]
#[test]
fn a_cjk_request_is_never_answered_with_a_latin_face() {
    let page = described_page(
        "<< /Type /Font /Subtype /Type0 /BaseFont /Helvetica /Encoding /UniJIS-UTF16-H \
         /DescendantFonts [7 0 R] >>",
        "<< /Type /FontDescriptor /FontName /Helvetica /Flags 32 \
         /FontBBox [0 -120 1000 880] /ItalicAngle 0 /Ascent 880 /Descent -120 \
         /CapHeight 700 /StemV 80 >>",
        Some(
            "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Helvetica \
             /CIDSystemInfo << /Registry (Adobe) /Ordering (Japan1) /Supplement 6 >> \
             /FontDescriptor 6 0 R /DW 1000 >>",
        ),
        "BT /F0 80 Tf 20 10 Td <65E5> Tj ET BT /F0 80 Tf 110 10 Td <672C> Tj ET",
    );
    let bitmap = Document::open(page)
        .expect("it opens")
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default());
    assert!(bitmap.warnings.is_empty(), "{:?}", bitmap.warnings);
    for (x, c) in [(20.0, '\u{65e5}'), (110.0, '\u{672c}')] {
        let ink = ink_in_em(&bitmap, 100.0, (x, 10.0), 80.0);
        assert!(ink > drawn_floor(80.0), "{c} inks its em ({ink} pixels)");
    }
}

/// **Without the tables, the CJK faces draw no CID by guess**: a build with
/// `cjk-fonts` and without `cmap-predefined` maps no `Uni*-UTF16-H` code to
/// a CID and inverts no collection, so each collection's page reports the
/// font it could not draw, though its region's face is carried.
#[cfg(all(feature = "cjk-fonts", not(feature = "cmap-predefined")))]
#[test]
fn without_the_tables_the_cjk_faces_draw_no_cid_by_guess() {
    for (ordering, encoding, info, characters) in CJK_COLLECTIONS {
        let bitmap = Document::open(cjk_collection_page(encoding, info, characters))
            .expect("it opens")
            .page(0)
            .expect("a page")
            .render(&RenderOptions::default());
        assert!(reports(&bitmap), "{ordering}: {:?}", bitmap.warnings);
    }
}

/// **Without the CJK profile, unembedded CJK text is reported** (FT-01.9):
/// a build without `cjk-fonts` carries no CJK face, so with no host
/// provider each collection's page draws nothing and reports the font it
/// could not draw, as a bitmap and as SVG.
#[cfg(not(feature = "cjk-fonts"))]
#[test]
fn without_the_cjk_profile_unembedded_cjk_text_is_reported() {
    for (ordering, encoding, info, characters) in CJK_COLLECTIONS {
        let document =
            Document::open(cjk_collection_page(encoding, info, characters)).expect("it opens");
        let page = document.page(0).expect("a page");
        let bitmap = page.render(&RenderOptions::default());
        assert!(reports(&bitmap), "{ordering}: {:?}", bitmap.warnings);
        for pen in CJK_PENS.iter().take(3) {
            assert_eq!(
                ink_in_em(&bitmap, 120.0, *pen, CJK_SIZE),
                0,
                "{ordering}: nothing is drawn"
            );
        }
        let svg = page.to_svg(&tinker_pdf::SvgOptions::default());
        assert!(
            svg.warnings.contains(&tinker_pdf::SvgWarning::Render(
                tinker_pdf::RenderWarning::UnreadableFont
            )),
            "{ordering}: as SVG, {:?}",
            svg.warnings
        );
    }
}

// ---- Symbol and ZapfDingbats drawn by glyph name (FT-03.4) -------------------

use render_support::{
    symbol_box, symbol_draws, symbol_face, symbol_glyph, symbol_pen, symbols_page,
    symbols_page_size, SYMBOL_CELL, SYMBOL_COLUMNS, SYMBOL_SIZE,
};

/// The device-pixel box `[x0, y0, x1, y1)` the dark pixels of cell `at` of a
/// [`symbols_page`]-sized page cover, `y` down; `None` for a blank cell.
fn symbol_ink(bitmap: &tinker_pdf::Bitmap, at: usize) -> Option<[usize; 4]> {
    let (width, height) = (SYMBOL_CELL.0 as usize, SYMBOL_CELL.1 as usize);
    let (left, top) = (
        (at % SYMBOL_COLUMNS) * width,
        (at / SYMBOL_COLUMNS) * height,
    );
    let mut found: Option<[usize; 4]> = None;
    for y in top..top + height {
        for x in left..left + width {
            let pixel = y * bitmap.stride + x * bitmap.components();
            if bitmap.data.get(pixel).is_some_and(|value| *value < 128) {
                found = Some(match found {
                    None => [x, y, x + 1, y + 1],
                    Some([x0, y0, x1, y1]) => [x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1)],
                });
            }
        }
    }
    found
}

/// The device-pixel box [`symbol_face`]'s glyph `glyph` covers drawn at the
/// pen of cell `at`, `y` down: every edge on a pixel's edge at
/// [`SYMBOL_SIZE`].
fn symbol_expected(at: usize, glyph: u16) -> [usize; 4] {
    let (x, y) = symbol_pen(at);
    let (_, height) = symbols_page_size();
    let [x0, y0, x1, y1] = symbol_box(glyph);
    let unit = SYMBOL_SIZE / 1000.0;
    let pixel = |value: f64| value.round() as usize;
    [
        pixel(x + f64::from(x0) * unit),
        pixel(height - (y + f64::from(y1) * unit)),
        pixel(x + f64::from(x1) * unit),
        pixel(height - (y + f64::from(y0) * unit)),
    ]
}

/// A page of [`symbols_page`]'s size showing each of `draws`, a font resource
/// and a code, at the pen of its place among them: the fonts, each a resource
/// name and its dictionary written verbatim, are objects 5 on, and `more`
/// follows them.
fn symbolic_page(fonts: &[(&str, &str)], draws: &[(&str, u8)], more: &[Vec<u8>]) -> Vec<u8> {
    let (width, height) = symbols_page_size();
    let mut content = String::new();
    for (at, (font, code)) in draws.iter().enumerate() {
        let (x, y) = symbol_pen(at);
        content.push_str(&format!(
            "BT /{font} {SYMBOL_SIZE} Tf {x} {y} Td <{code:02X}> Tj ET\n"
        ));
    }
    let resources: String = fonts
        .iter()
        .enumerate()
        .map(|(index, (name, _))| format!("/{name} {} 0 R ", index + 5))
        .collect();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] \
             /Resources << /Font << {resources}>> >> /Contents 4 0 R >>"
        )
        .into_bytes(),
        render_support::raw_stream("", content.as_bytes()),
    ];
    objects.extend(fonts.iter().map(|(_, dict)| dict.as_bytes().to_vec()));
    objects.extend(more.iter().cloned());
    render_support::raw_pdf(&objects)
}

/// The unembedded Symbol font of the pages below, as the standard 14 are
/// written: no `/Widths`, no `/Encoding`, no descriptor.
const SYMBOL: &str = "<< /Type /Font /Subtype /Type1 /BaseFont /Symbol >>";

/// **Every code of both built-in encodings draws its named glyph**
/// (`docs/design/symbol-faces.md`, FT-03.4). A host face naming all 377 of
/// its glyphs in its `post` table, each a box of its own size, draws the 189
/// codes of Symbol's built-in encoding and the 188 of ZapfDingbats', each
/// code alone at its own pen in an unembedded font: every code inks exactly
/// the box of the glyph its built-in name names, `space` the one glyph both
/// encodings name, and nothing is reported.
#[test]
fn every_code_of_both_built_in_encodings_draws_its_named_glyph() {
    let bitmap = drawn_with(symbols_page(), symbol_face(true, &[]));
    assert!(
        !reports(&bitmap),
        "every code reached its glyph: {:?}",
        bitmap.warnings
    );
    let draws = symbol_draws();
    assert_eq!(draws.len(), 189 + 188, "both encodings' codes");
    for (at, (font, code, name)) in draws.iter().enumerate() {
        assert_eq!(
            symbol_ink(&bitmap, at),
            Some(symbol_expected(at, symbol_glyph(name))),
            "/{font} {code:#04x} draws {name}'s box"
        );
    }
}

/// **A `/Differences` name wins over the built-in encoding**, and so does a
/// base encoding the dictionary names. Symbol's `0x41` is `Alpha` and its
/// `0x42` `Beta`; renamed `heart` and `a1` — a ZapfDingbats name, which the
/// face holds too — they draw those, while `0x43`, renamed nothing, keeps
/// `Chi`. ZapfDingbats encodes nothing at `0x95`, and under a named
/// `/WinAnsiEncoding` base it is `bullet`, while `0x61` there is `a`, which
/// the face neither names nor maps: `.notdef`, reported.
#[test]
fn a_differences_name_wins_over_the_built_in_encoding() {
    let page = symbolic_page(
        &[
            (
                "R",
                "<< /Type /Font /Subtype /Type1 /BaseFont /Symbol \
                 /Encoding << /Differences [65 /heart /a1] >> >>",
            ),
            (
                "B",
                "<< /Type /Font /Subtype /Type1 /BaseFont /ZapfDingbats \
                 /Encoding << /BaseEncoding /WinAnsiEncoding >> >>",
            ),
        ],
        &[
            ("R", 0x41),
            ("R", 0x42),
            ("R", 0x43),
            ("B", 0x95),
            ("B", 0x61),
        ],
        &[],
    );
    let bitmap = drawn_with(page, symbol_face(true, &[]));
    for (at, name) in [(0, "heart"), (1, "a1"), (2, "Chi"), (3, "bullet")] {
        assert_eq!(
            symbol_ink(&bitmap, at),
            Some(symbol_expected(at, symbol_glyph(name))),
            "draw {at} is {name}"
        );
    }
    if cfg!(feature = "fallback-scripts") {
        // The build's Latin face draws the `a` the face lacks.
        let drawn = symbol_ink(&bitmap, 4);
        assert!(
            drawn.is_some() && drawn != Some(symbol_expected(4, 0)),
            "a WinAnsi `a` is drawn from the Latin face: {drawn:?}"
        );
        assert!(!reports(&bitmap), "{:?}", bitmap.warnings);
    } else {
        assert_eq!(
            symbol_ink(&bitmap, 4),
            Some(symbol_expected(4, 0)),
            "a WinAnsi `a` reaches nothing and draws .notdef"
        );
        assert!(reports(&bitmap), "and reports it: {:?}", bitmap.warnings);
    }
}

/// **An embedded Symbol program keeps its own encoding.** A TrueType font
/// named Symbol embedding a face whose `(3,0)` `cmap` maps `0x41` to the
/// glyph named `heart` draws the heart, by its own encoding, though a host
/// face is on offer; the same face substituted for the same font with
/// nothing embedded draws `Alpha`, the built-in encoding's name, which the
/// route asks the face's names for first.
#[test]
fn an_embedded_symbol_program_keeps_its_own_encoding() {
    let heart = symbol_glyph("heart");
    let program = symbol_face(true, &[(0x41, heart)]);
    let descriptor = |more: &str| {
        format!(
            "<< /Type /FontDescriptor /FontName /Symbol /Flags 4 \
             /FontBBox [0 0 1000 1000] /ItalicAngle 0 /Ascent 1000 /Descent 0 \
             /CapHeight 700 /StemV 80{more} >>"
        )
        .into_bytes()
    };
    let font = "<< /Type /Font /Subtype /TrueType /BaseFont /Symbol /FontDescriptor 6 0 R >>";
    let embedded = symbolic_page(
        &[("E", font)],
        &[("E", 0x41)],
        &[
            descriptor(" /FontFile2 7 0 R"),
            render_support::raw_stream("", &program),
        ],
    );
    let bitmap = drawn_with(embedded, symbol_face(true, &[]));
    assert!(!reports(&bitmap), "{:?}", bitmap.warnings);
    assert_eq!(
        symbol_ink(&bitmap, 0),
        Some(symbol_expected(0, heart)),
        "the program's own (3,0) reading"
    );

    let substituted = symbolic_page(&[("E", font)], &[("E", 0x41)], &[descriptor("")]);
    let bitmap = drawn_with(substituted, program);
    assert!(!reports(&bitmap), "{:?}", bitmap.warnings);
    assert_eq!(
        symbol_ink(&bitmap, 0),
        Some(symbol_expected(0, symbol_glyph("Alpha"))),
        "the face substituted is read by the code's name first"
    );
}

/// **So does a Type 1 program named Symbol**, whose codes reach its glyphs
/// through its own encoding (9.6.5.2): one with a `beta` where Annex D.5 has
/// `alpha` draws the `beta`, and its `alpha` by the code it has that at.
#[test]
fn an_embedded_symbol_type1_program_is_drawn_by_its_own_encoding() {
    use type1_support::{n, rect, ENDCHAR, HSBW};
    let (alpha, beta) = ((300, 250), (700, 100));
    let program = type1_support::program(
        &[
            (".notdef", [n(&[0, 800]), vec![HSBW, ENDCHAR]].concat()),
            ("alpha", rect(800, 0, 0, alpha.0, alpha.1)),
            ("beta", rect(800, 0, 0, beta.0, beta.1)),
        ],
        &[],
        &[(0x61, "beta"), (0x62, "alpha")],
    );
    let page = symbolic_page(
        &[(
            "E",
            "<< /Type /Font /Subtype /Type1 /BaseFont /ABCDEF+Symbol /FontDescriptor 6 0 R >>",
        )],
        &[("E", 0x61), ("E", 0x62)],
        &[
            b"<< /Type /FontDescriptor /FontName /ABCDEF+Symbol /Flags 4 \
              /FontBBox [0 0 1000 1000] /ItalicAngle 0 /Ascent 1000 /Descent 0 \
              /CapHeight 700 /StemV 80 /FontFile 7 0 R >>"
                .to_vec(),
            type1_support::font_file(&program),
        ],
    );
    let bitmap = drawn_with(page, symbol_face(true, &[]));
    assert!(!reports(&bitmap), "{:?}", bitmap.warnings);
    for (at, (width, height)) in [beta, alpha].into_iter().enumerate() {
        let (x, y) = symbol_pen(at);
        let foot = symbols_page_size().1 - y;
        let unit = SYMBOL_SIZE / 1000.0;
        let edges = [
            x,
            foot - f64::from(height) * unit,
            x + f64::from(width) * unit,
            foot,
        ];
        let drawn = edges.map(|edge| edge.round() as usize);
        assert_eq!(symbol_ink(&bitmap, at), Some(drawn), "glyph {at}");
    }
}

/// **A face with neither names nor a `cmap` keeps the index reading**, as it
/// does for a composite font: it has nothing to be read by name through, so
/// Symbol's `0x41` draws glyph 65, the code as a glyph number, and nothing is
/// reported.
#[test]
fn a_face_with_neither_names_nor_a_cmap_keeps_the_index_reading() {
    let page = symbolic_page(&[("S", SYMBOL)], &[("S", 0x41)], &[]);
    let bitmap = drawn_with(page, symbol_face(false, &[]));
    assert!(!reports(&bitmap), "{:?}", bitmap.warnings);
    assert_eq!(symbol_ink(&bitmap, 0), Some(symbol_expected(0, 65)));
}

/// **The `(3,0)` reading stays, last**: a face that names nothing and maps
/// Symbol's codes through a `(3,0)` subtable alone, as a face that draws a
/// Symbol page today may, still draws each code its subtable maps, and a code
/// it does not map draws `.notdef` and reports.
#[test]
fn a_face_read_by_its_symbol_subtable_alone_still_draws() {
    let beta = symbol_glyph("Beta");
    let page = symbolic_page(&[("S", SYMBOL)], &[("S", 0x41), ("S", 0x43)], &[]);
    let bitmap = drawn_with(page, symbol_face(false, &[(0x41, beta)]));
    assert_eq!(
        symbol_ink(&bitmap, 0),
        Some(symbol_expected(0, beta)),
        "what the subtable maps"
    );
    if cfg!(feature = "fallback-scripts") {
        // The build's Latin face draws the `Chi` the face lacks.
        let drawn = symbol_ink(&bitmap, 1);
        assert!(
            drawn.is_some() && drawn != Some(symbol_expected(1, 0)),
            "0x43 is drawn from the Latin face: {drawn:?}"
        );
        assert!(!reports(&bitmap), "{:?}", bitmap.warnings);
    } else {
        assert_eq!(symbol_ink(&bitmap, 1), Some(symbol_expected(1, 0)));
        assert!(reports(&bitmap), "0x43 is reported: {:?}", bitmap.warnings);
    }
}

/// **Zapf Chancery is no ZapfDingbats.** A text face of that family is read
/// as a text face is: its `0x41` through the face's `cmap` by its character,
/// here the glyph the `(3,0)` subtable maps at `0xF041`, and not the glyph
/// ZapfDingbats' built-in encoding names at `0x41`.
#[test]
fn zapf_chancery_keeps_the_readings_a_text_face_gets() {
    let heart = symbol_glyph("heart");
    let page = symbolic_page(
        &[(
            "Z",
            "<< /Type /Font /Subtype /Type1 /BaseFont /ZapfChancery-MediumItalic >>",
        )],
        &[("Z", 0x41)],
        &[],
    );
    let bitmap = drawn_with(page, symbol_face(true, &[(0x41, heart)]));
    assert!(!reports(&bitmap), "{:?}", bitmap.warnings);
    assert_eq!(symbol_ink(&bitmap, 0), Some(symbol_expected(0, heart)));
}

/// **A code with no `/Widths` takes its name's advance**: each character's
/// box, as the page's text reads it, is the advance Adobe's Core 14 metrics
/// give the code's glyph name — Symbol's `Alpha` 722 and `Beta` 667,
/// ZapfDingbats' `a1` 974 and `a20` 846 — where it was a flat 600; a name
/// the metrics do not list, here `A` by `/Differences`, keeps 600; and a font
/// with `/Widths` takes its own.
#[test]
fn a_code_with_no_widths_takes_its_names_advance() {
    let page = render_support::raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 400] \
          /Resources << /Font << /S 5 0 R /D 6 0 R /X 7 0 R /W 8 0 R >> >> \
          /Contents 4 0 R >>"
            .to_vec(),
        render_support::raw_stream(
            "",
            b"BT /S 10 Tf 20 300 Td <4142> Tj ET\n\
              BT /D 10 Tf 20 250 Td <2134> Tj ET\n\
              BT /X 10 Tf 20 200 Td <4142> Tj ET\n\
              BT /W 10 Tf 20 150 Td <4142> Tj ET\n",
        ),
        SYMBOL.as_bytes().to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /ZapfDingbats >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Symbol \
          /Encoding << /Differences [65 /A] >> >>"
            .to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Symbol \
          /FirstChar 65 /LastChar 66 /Widths [400 500] >>"
            .to_vec(),
    ]);
    let doc = Document::open(page).expect("it opens");
    let text = doc
        .page(0)
        .expect("a page")
        .text_with(&tinker_pdf::TextOptions {
            content_order: true,
            ..Default::default()
        });
    let lines: Vec<(String, Vec<f64>)> = text
        .lines()
        .iter()
        .map(|line| {
            let read: String = line.chars.iter().map(|c| c.text.as_str()).collect();
            let widths = line
                .chars
                .iter()
                .map(|c| {
                    let (x0, _, x1, _) = c.quad.bounds();
                    x1 - x0
                })
                .collect();
            (read, widths)
        })
        .collect();
    for (read, want, why) in [
        ("\u{391}\u{392}", [7.22, 6.67], "Symbol's Alpha and Beta"),
        ("\u{2701}\u{2714}", [9.74, 8.46], "ZapfDingbats' a1 and a20"),
        (
            "A\u{392}",
            [6.0, 6.67],
            "a name the metrics do not list, then Beta",
        ),
        ("\u{391}\u{392}", [4.0, 5.0], "the font's own /Widths"),
    ] {
        assert!(
            lines.iter().any(|(text, widths)| text == read
                && widths.len() == want.len()
                && widths
                    .iter()
                    .zip(want)
                    .all(|(width, want)| (width - want).abs() < 1e-6)),
            "{why}: {lines:?}"
        );
    }
}
