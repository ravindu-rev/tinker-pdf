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
/// every glyph here is shown.
#[test]
fn render_modes_flag_filled_and_stroked() {
    // A stroke in a colour of its own, so that no mode that strokes and
    // fills thickens the fill (`fill_and_stroke_flags_synthetic_bold`).
    let mut content = String::from("1 0 0 RG BT /F1 12 Tf 10 100 Td");
    for (mode, text) in "abcdefgh".chars().enumerate() {
        content.push_str(&format!(" {mode} Tr ({text}) Tj 30 0 Td"));
    }
    content.push_str(" ET\nBT /T3 12 Tf 1 Tr 10 50 Td (A) Tj ET");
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
