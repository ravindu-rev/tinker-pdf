//! The richer structured-text model (`docs/design/structured-text.md`, ROADMAP
//! FT-18): each per-character flag held to a page built to show it, read
//! through `Page::text`.
//!
//! The pages are written by hand, object by object, so that each states
//! exactly the render mode, line width, colour, font descriptor, clip or form
//! the flag is read from; the fonts embed nothing, since text extraction reads
//! no font program.

use tinker_pdf::{CharFlags, Document, TextChar};

/// A one-page document: the page's resources `resources`, its content
/// `content`, and `more` as objects 5 on, each written whole.
fn page(resources: &str, content: &str, more: &[String]) -> Vec<u8> {
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_string(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 200] \
             /Resources {resources} /Contents 4 0 R >>"
        ),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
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

/// Every character of the first page of `bytes`, as `Page::text` reads it.
fn chars(bytes: Vec<u8>) -> Vec<TextChar> {
    let doc = Document::open(bytes).expect("it opens");
    let text = doc.page(0).expect("a page").text();
    text.lines()
        .into_iter()
        .flat_map(|line| line.chars.iter().cloned())
        .collect()
}

/// The flags of the one character of `chars` whose text is `text`.
fn flags_of(chars: &[TextChar], text: &str) -> CharFlags {
    let found: Vec<&TextChar> = chars.iter().filter(|c| c.text == text).collect();
    assert_eq!(found.len(), 1, "one {text:?} among {chars:?}");
    found[0].flags
}

/// The flags named, together.
fn all(flags: &[CharFlags]) -> CharFlags {
    flags
        .iter()
        .fold(CharFlags::default(), |together, flag| together.union(*flag))
}

/// Helvetica, as object 5: a standard font, which states no weight.
fn helvetica() -> String {
    "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_string()
}

/// **Render modes flag filled and stroked** (9.3.6, Table 106): a glyph in
/// each of `Tr` 0 to 7 is filled in modes 0, 2, 4 and 6 and stroked in 1, 2,
/// 5 and 6, and invisible (3) and clip-only (7) text is still extracted,
/// flagged neither; a Type 3 glyph is painted by its procedure's own
/// operators (9.6.5), so whatever mode shows it, it is filled and not
/// stroked. The modes that clip add the glyphs to the clip at `ET`, after
/// every glyph of their text object is shown, and the `Q` after it puts the
/// clip back before the Type 3 glyph.
#[test]
fn render_modes_flag_filled_and_stroked() {
    // A stroke in a colour of its own, so that no mode that strokes and
    // fills thickens the fill (`fill_and_stroke_flags_synthetic_bold`).
    let mut content = String::from("q 1 0 0 RG BT /F1 12 Tf 10 100 Td");
    for (mode, text) in "abcdefgh".chars().enumerate() {
        content.push_str(&format!(" {mode} Tr ({text}) Tj 30 0 Td"));
    }
    // The `Q` puts back the clip the clipping modes added to at `ET`
    // (`a_glyph_outside_the_clip_is_flagged_clipped`).
    content.push_str(" ET Q\nBT /T3 12 Tf 1 Tr 10 50 Td (A) Tj ET");
    let square = "0 0 m 700 0 l 700 700 l 0 700 l f";
    let more = [
        helvetica(),
        "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] \
         /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << /A 7 0 R >> \
         /Encoding << /Type /Encoding /Differences [65 /A] >> \
         /FirstChar 65 /LastChar 65 /Widths [1000] >>"
            .to_string(),
        format!(
            "<< /Length {} >>\nstream\n{square}\nendstream",
            square.len()
        ),
    ];
    let chars = chars(page(
        "<< /Font << /F1 5 0 R /T3 6 0 R >> >>",
        &content,
        &more,
    ));
    let (filled, stroked) = (CharFlags::FILLED, CharFlags::STROKED);
    for (text, expected) in [
        ("a", filled),
        ("b", stroked),
        ("c", all(&[filled, stroked])),
        ("d", CharFlags::default()),
        ("e", filled),
        ("f", stroked),
        ("g", all(&[filled, stroked])),
        ("h", CharFlags::default()),
        ("A", filled),
    ] {
        assert_eq!(flags_of(&chars, text), expected, "{text}");
    }
}

/// **Fill and stroke flag synthetic bold** (`docs/design/structured-text.md`,
/// "Synthetic bold from a stroke"): `Tr 2` with a stroke in the fill's colour
/// at least 0.015 em wide — the line width carried into device space by the
/// CTM, over the character's size there — thickens every stem, and is bold;
/// at 0.01 em it is not, nor at a line width of 0, nor at 0.02 em in another
/// colour, which outlines the glyph. A CTM that scales both the stroke and
/// the size leaves the ratio as it was.
#[test]
fn fill_and_stroke_flags_synthetic_bold() {
    let content = "BT /F1 10 Tf 2 Tr 0 g 0 G\n\
         0.2 w 10 100 Td (a) Tj\n\
         0.1 w 30 0 Td (b) Tj\n\
         0 w 30 0 Td (c) Tj\n\
         1 0 0 RG 0.2 w 30 0 Td (d) Tj\n\
         ET\n\
         q 2 0 0 2 0 0 cm BT /F1 10 Tf 2 Tr 0 g 0 G\n\
         0.2 w 10 20 Td (e) Tj\n\
         0.1 w 30 0 Td (f) Tj\n\
         ET Q";
    let chars = chars(page("<< /Font << /F1 5 0 R >> >>", content, &[helvetica()]));
    let painted = all(&[CharFlags::FILLED, CharFlags::STROKED]);
    let bold = painted.union(CharFlags::SYNTHETIC_BOLD);
    for (text, expected) in [
        ("a", bold),
        ("b", painted),
        ("c", painted),
        ("d", painted),
        ("e", bold),
        ("f", painted),
    ] {
        assert_eq!(flags_of(&chars, text), expected, "{text}");
    }
}

/// **A bold face flags real bold** (`docs/design/structured-text.md`, "Real
/// bold from the font"): a font is bold where its descriptor's flags say
/// `ForceBold`, its name says so, its `/StemV` is 120 or more, or its
/// `/FontWeight` is 600 or more (9.8.1) — and not at a `/FontWeight` of 500,
/// nor where it says nothing of its weight.
#[test]
fn a_bold_face_flags_real_bold() {
    let fonts = [
        ("Plain", "/Flags 262176 /StemV 80", "a"),
        ("Plain-Bold", "/Flags 32 /StemV 80", "b"),
        ("Plain", "/Flags 32 /StemV 140", "c"),
        ("Plain", "/Flags 32 /FontWeight 700", "d"),
        ("Plain", "/Flags 32 /FontWeight 600", "e"),
        ("Plain", "/Flags 32 /FontWeight 500", "f"),
        ("Plain", "/Flags 32 /StemV 80", "g"),
    ];
    let mut resources = String::from("<< /Font <<");
    let mut content = String::new();
    let mut more = Vec::new();
    for (at, (name, descriptor, text)) in fonts.iter().enumerate() {
        let font = 5 + 2 * at;
        resources.push_str(&format!(" /F{at} {font} 0 R"));
        content.push_str(&format!(
            "BT /F{at} 12 Tf {} 100 Td ({text}) Tj ET\n",
            10 + 40 * at
        ));
        more.push(format!(
            "<< /Type /Font /Subtype /TrueType /BaseFont /{name} /Encoding /WinAnsiEncoding \
             /FirstChar 97 /LastChar 103 /Widths [500 500 500 500 500 500 500] \
             /FontDescriptor {} 0 R >>",
            font + 1
        ));
        more.push(format!(
            "<< /Type /FontDescriptor /FontName /{name} {descriptor} \
             /FontBBox [0 -200 1000 800] /ItalicAngle 0 /Ascent 800 /Descent -200 \
             /CapHeight 700 >>"
        ));
    }
    resources.push_str(" >> >>");
    let chars = chars(page(&resources, &content, &more));
    for (_, _, text) in fonts {
        let bold = flags_of(&chars, text).contains(CharFlags::BOLD);
        assert_eq!(bold, !matches!(text, "f" | "g"), "{text}");
        assert!(
            flags_of(&chars, text).contains(CharFlags::FILLED),
            "{text} is filled"
        );
    }
}

/// What FT-18.1's rule says of a character whose em box is `quad` under the
/// rectangle `(x0, y0, x1, y1)`: clipped where the centre of the box's
/// enclosing rectangle is outside it, edges included.
fn outside((x0, y0, x1, y1): (f64, f64, f64, f64), quad: &tinker_pdf::Quad) -> bool {
    let xs = [quad.ll.0, quad.lr.0, quad.ul.0, quad.ur.0];
    let ys = [quad.ll.1, quad.lr.1, quad.ul.1, quad.ur.1];
    let centre = |vs: [f64; 4]| {
        (vs.iter().copied().fold(f64::INFINITY, f64::min)
            + vs.iter().copied().fold(f64::NEG_INFINITY, f64::max))
            / 2.0
    };
    let (cx, cy) = (centre(xs), centre(ys));
    !(x0 <= cx && cx <= x1 && y0 <= cy && cy <= y1)
}

/// The page of [`a_glyph_outside_the_clip_is_flagged_clipped`], its clipping
/// paths `W n` where `clipping`, and its form's `/BBox` the one given.
fn clipped_page(clipping: bool, bbox: &str) -> Vec<u8> {
    let w = if clipping { "W n" } else { "n" };
    let content = format!(
        "q 100 100 100 50 re {w}\n\
         BT /F1 10 Tf 110 120 Td (in) Tj ET\n\
         BT /F1 10 Tf 195 130 Td (across) Tj ET\n\
         BT /F1 10 Tf 300 120 Td (out) Tj ET\n\
         q 100 100 20 50 re {w}\n\
         BT /F1 10 Tf 130 110 Td (nest) Tj ET\n\
         Q\n\
         BT /F1 10 Tf 150 110 Td (back) Tj ET\n\
         Q\n\
         BT /F1 10 Tf 300 30 Td (free) Tj ET\n\
         /Fm1 Do\n\
         BT /F1 10 Tf 10 30 Td (after) Tj ET\n\
         q BT /F1 10 Tf 7 Tr 10 10 Td (mode) Tj ET\n\
         BT /F1 10 Tf 0 Tr 60 10 Td (unknown) Tj ET Q\n\
         BT /F1 10 Tf 300 10 Td (open) Tj ET\n\
         q 0.8 0.6 -0.6 0.8 250 50 cm 0 0 60 30 re {w}\n\
         BT /F1 10 Tf 5 10 Td (turned) Tj ET Q"
    );
    let form = "BT /F1 10 Tf 2 5 Td (form) Tj 45 0 Td (beyond) Tj ET";
    page(
        "<< /Font << /F1 5 0 R >> /XObject << /Fm1 6 0 R >> >>",
        &content,
        &[
            helvetica(),
            format!(
                "<< /Type /XObject /Subtype /Form /BBox {bbox} /Matrix [1 0 0 1 50 160] \
                 /Resources << /Font << /F1 5 0 R >> >> /Length {} >>\nstream\n{form}\nendstream",
                form.len()
            ),
        ],
    )
}

/// **A glyph outside the clip is flagged clipped**
/// (`docs/design/structured-text.md`, "The clipped flag"): under a `re W n`
/// clip, a word inside carries nothing, a word outside is
/// [`CharFlags::CLIPPED`] glyph by glyph, and a word across its edge is
/// clipped where each glyph's em box's centre is outside the rectangle; a
/// nested `q` intersects its clip with the one in force, and its `Q` puts
/// back the one before; a form's `/BBox` clips what the form draws and no
/// more; a text object in mode 7 adds its glyphs to the clip at its `ET`,
/// which no rectangle describes, so a glyph shown after it is
/// [`CharFlags::CLIP_UNKNOWN`] — never clipped — until the `Q` that restores
/// the clip; and so is a glyph under a turned clip, a rectangle that is no
/// rectangle in device space. The text is the text the page reads with no
/// clip at all.
#[test]
fn a_glyph_outside_the_clip_is_flagged_clipped() {
    let chars = chars(clipped_page(true, "[0 0 40 20]"));
    let words = |word: &str| -> Vec<&TextChar> {
        // A word's characters: the run of characters whose texts spell it,
        // each line's in the order it reads.
        let all: Vec<&TextChar> = chars.iter().collect();
        let letters: Vec<String> = word.chars().map(String::from).collect();
        let at = all
            .windows(letters.len())
            .position(|window| window.iter().zip(&letters).all(|(c, l)| c.text == *l))
            .unwrap_or_else(|| panic!("{word} is on the page"));
        all[at..at + letters.len()].to_vec()
    };
    let flags = |c: &TextChar| {
        (
            c.flags.contains(CharFlags::CLIPPED),
            c.flags.contains(CharFlags::CLIP_UNKNOWN),
        )
    };
    let outer = (100.0, 100.0, 200.0, 150.0);
    let inner = (100.0, 100.0, 120.0, 150.0);
    let form = (50.0, 160.0, 90.0, 180.0);
    for (word, clip) in [
        ("in", Some(outer)),
        ("across", Some(outer)),
        ("out", Some(outer)),
        ("nest", Some(inner)),
        ("back", Some(outer)),
        ("free", None),
        ("form", Some(form)),
        ("beyond", Some(form)),
        ("after", None),
        ("mode", None),
        ("open", None),
    ] {
        for c in words(word) {
            let clipped = clip.is_some_and(|clip| outside(clip, &c.quad));
            assert_eq!(flags(c), (clipped, false), "{word}: {:?}", c.text);
        }
    }
    // The rule reaches both ways at the edge, and all of each word beyond it.
    let across = words("across");
    assert!(!across[0].flags.contains(CharFlags::CLIPPED), "a is inside");
    assert!(across[1..]
        .iter()
        .all(|c| c.flags.contains(CharFlags::CLIPPED)));
    assert!(words("out")
        .iter()
        .all(|c| c.flags.contains(CharFlags::CLIPPED)));
    assert!(words("nest")
        .iter()
        .all(|c| c.flags.contains(CharFlags::CLIPPED)));
    assert!(words("beyond")
        .iter()
        .all(|c| c.flags.contains(CharFlags::CLIPPED)));
    assert!(words("in")
        .iter()
        .all(|c| !c.flags.contains(CharFlags::CLIPPED)));
    for word in ["unknown", "turned"] {
        for c in words(word) {
            assert_eq!(flags(c), (false, true), "{word}: {:?}", c.text);
        }
    }

    let read = |bytes: Vec<u8>| {
        Document::open(bytes)
            .expect("it opens")
            .page(0)
            .expect("a page")
            .text()
            .plain_text()
    };
    assert_eq!(
        read(clipped_page(true, "[0 0 40 20]")),
        read(clipped_page(false, "[0 0 400 200]")),
        "a clip moves no text"
    );
}

/// **An overprinted copy flags synthetic bold** (`docs/design/structured-text.md`,
/// "Synthetic bold from an overprinted copy"): a word drawn twice a quarter
/// point apart at 12 points — 0.021 of an em, inside 0.05 and past 0.001 —
/// flags every character of both copies, whether the copy lands in a line of
/// its own, as a long word drawn again in a text object of its own does, or
/// in its original's line, as a short word drawn again by moving the pen back
/// inside one does. A shadow two points away (0.24 em), a copy drawn in place,
/// and two different words drawn over each other flag nothing. The plain text
/// keeps both copies, as it did.
#[test]
fn an_overprinted_copy_flags_synthetic_bold() {
    // `Bold` at 12 points in Helvetica is 2001 thousandths of an em, 24.012
    // points: moving the pen back by 2001 less a quarter point's 20.833
    // thousandths starts the copy a quarter point on.
    let cases: [(&str, &str, &str, bool, usize); 5] = [
        (
            "a long word drawn again in a text object of its own",
            "BT /F1 12 Tf 10 100 Td (Emboldened) Tj ET\n\
             BT /F1 12 Tf 10.25 100 Td (Emboldened) Tj ET",
            "EmboldenedEmboldened",
            true,
            2,
        ),
        (
            "a short word drawn again by moving the pen back",
            "BT /F1 12 Tf 10 100 Td [(Bold) 1980.167 (Bold)] TJ ET",
            "BoldBold",
            true,
            1,
        ),
        (
            "a shadow two points away",
            "BT /F1 12 Tf 10 100 Td (Bold) Tj ET\nBT /F1 12 Tf 12 98 Td (Bold) Tj ET",
            "BoldBold",
            false,
            0,
        ),
        (
            "a copy drawn in place",
            "BT /F1 12 Tf 10 100 Td (Bold) Tj ET\nBT /F1 12 Tf 10 100 Td (Bold) Tj ET",
            "BoldBold",
            false,
            0,
        ),
        (
            "two different words drawn over each other",
            "BT /F1 12 Tf 10 100 Td (Bold) Tj ET\nBT /F1 12 Tf 10.25 100 Td (Dolb) Tj ET",
            "BoldDolb",
            false,
            0,
        ),
    ];
    for (what, content, both, bold, lines) in cases {
        let bytes = page("<< /Font << /F1 5 0 R >> >>", content, &[helvetica()]);
        let doc = Document::open(bytes).expect("it opens");
        let text = doc.page(0).expect("a page").text();
        let read: Vec<&TextChar> = text
            .lines()
            .into_iter()
            .flat_map(|l| l.chars.iter())
            .collect();
        assert_eq!(
            read.len(),
            both.chars().count(),
            "{what}: both copies are read"
        );
        for c in &read {
            assert_eq!(
                c.flags.contains(CharFlags::SYNTHETIC_BOLD),
                bold,
                "{what}: {:?} at {:?}",
                c.text,
                c.origin
            );
        }
        let plain: String = text.plain_text().split_whitespace().collect();
        assert_eq!(plain, both, "{what}: the text keeps both copies");
        if lines > 0 {
            assert_eq!(text.lines().len(), lines, "{what}: the copy's line");
        }
    }
}
