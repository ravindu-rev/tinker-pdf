//! The richer structured-text model (`docs/design/structured-text.md`, ROADMAP
//! FT-18): each per-character flag held to a page built to show it, read
//! through `Page::text`.
//!
//! The pages are written by hand, object by object, so that each states
//! exactly the render mode, line width, colour, font descriptor, clip or form
//! the flag is read from; the fonts embed nothing, since text extraction reads
//! no font program.

mod text_support;

use tinker_pdf::{Alignment, CharFlags, Document, TextChar, TextFormat, TextWriter};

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

/// The parent tree of [`languages_page`].
const LANGUAGES_PARENTS: &str = "<< /Nums [0 [9 0 R 10 0 R 11 0 R]] >>";

/// The page [`each_span_carries_its_language`] reads: a catalog saying `en`,
/// a structure tree whose `/Span` for `/MCID 0` says `fr`, whose `/Span` for
/// `/MCID 1` says nothing under a `/P` saying `it`, and whose `/Span` for
/// `/MCID 2` says nothing up to the root; a line in each, a `BDC` with
/// `/Lang (de)` and no `/MCID`, one with `/Lang ()`, an untagged line, and a
/// line in one font and size whose second word is in a `/Lang (de)` scope.
/// The tree's root has its `/ParentTree` as `parent_tree` says, `7 0 R` for
/// an object of its own.
fn languages_page(parent_tree: &str) -> Vec<u8> {
    let content = "BT /F0 12 Tf\n\
        1 0 0 1 20 180 Tm /Span << /Lang (de) >> BDC (Deutsch) Tj EMC\n\
        1 0 0 1 20 160 Tm /Span << /MCID 0 >> BDC (francais) Tj EMC\n\
        1 0 0 1 20 140 Tm /Span << /MCID 1 >> BDC (italiano) Tj EMC\n\
        1 0 0 1 20 120 Tm /Span << /Lang () >> BDC (unknown) Tj EMC\n\
        1 0 0 1 20 100 Tm (english) Tj\n\
        1 0 0 1 20 80 Tm /Span << /MCID 2 >> BDC (tagged) Tj EMC\n\
        1 0 0 1 20 60 Tm (one ) Tj /Span << /Lang (de) >> BDC (zwei) Tj EMC\n\
        ET";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /Lang (en) /StructTreeRoot 6 0 R \
         /MarkInfo << /Marked true >> >>"
            .to_string(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 200] \
         /Resources << /Font << /F0 5 0 R >> >> /Contents 4 0 R /StructParents 0 >>"
            .to_string(),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
        helvetica(),
        format!("<< /Type /StructTreeRoot /K [8 0 R] /ParentTree {parent_tree} >>"),
        LANGUAGES_PARENTS.to_string(),
        "<< /Type /StructElem /S /Document /P 6 0 R /K [9 0 R 12 0 R 11 0 R] >>".to_string(),
        "<< /Type /StructElem /S /Span /P 8 0 R /Lang (fr) /Pg 3 0 R /K 0 >>".to_string(),
        "<< /Type /StructElem /S /Span /P 12 0 R /Pg 3 0 R /K 1 >>".to_string(),
        "<< /Type /StructElem /S /Span /P 8 0 R /Pg 3 0 R /K 2 >>".to_string(),
        "<< /Type /StructElem /S /P /P 8 0 R /Lang (it) /K [10 0 R] >>".to_string(),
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

/// **Each character carries the language 14.9.2 gives it**
/// (`docs/design/structured-text.md`, "Language"): the innermost
/// marked-content `/Lang` whether or not its `BDC` carries an `/MCID` (`de`);
/// else the structure element that claims its sequence (`fr`), or the
/// nearest ancestor that states one (`it`); else the catalog's (`en`), for an
/// untagged run and for a tagged one no element above states one for. An
/// empty `/Lang ()` is the statement that the language is unknown, kept as
/// the empty tag rather than taking the catalog's. A language does not cut a
/// span: the line in one font and size whose second word is in another
/// language is one span, as the writers cut it.
///
/// The parent tree that leads from a sequence to its element is read where the
/// tree's root has it in place too (7.3.10).
#[test]
fn each_span_carries_its_language() {
    spans_carry_their_languages("7 0 R");
    spans_carry_their_languages(LANGUAGES_PARENTS);
}

fn spans_carry_their_languages(parent_tree: &str) {
    let document = Document::open(languages_page(parent_tree)).expect("it opens");
    let page = document.page(0).expect("a page");
    let text = page.text();
    let lines = text.lines();
    let language_of = |word: &str| -> Vec<Option<String>> {
        let line = lines
            .iter()
            .find(|line| line.text == word)
            .unwrap_or_else(|| panic!("no line {word:?} in {:?}", text.plain_text()));
        line.chars
            .iter()
            .map(|c| c.lang.as_deref().map(str::to_owned))
            .collect()
    };
    for (word, lang) in [
        ("Deutsch", "de"),
        ("francais", "fr"),
        ("italiano", "it"),
        ("unknown", ""),
        ("english", "en"),
        ("tagged", "en"),
    ] {
        let langs = language_of(word);
        assert_eq!(langs.len(), word.chars().count(), "{word}");
        assert!(
            langs.iter().all(|l| l.as_deref() == Some(lang)),
            "{word}: {langs:?}, not {lang:?}"
        );
    }
    let mixed = language_of("one zwei");
    let want: Vec<Option<String>> = "one zwei"
        .chars()
        .enumerate()
        .map(|(at, _)| Some(if at < 4 { "en" } else { "de" }.to_owned()))
        .collect();
    assert_eq!(mixed, want);

    // The writers' spans are a font and a size: the mixed line is one.
    let mut writer = TextWriter::new(TextFormat::Json);
    writer.page(&page.text_frame(), &text);
    let json = text_support::parse(&writer.finish()).expect("the writer's JSON parses");
    let spans: Vec<usize> = json
        .get("pages")
        .and_then(|pages| pages.arr())
        .and_then(|pages| pages.first())
        .and_then(|page| page.get("blocks"))
        .and_then(|blocks| blocks.arr())
        .into_iter()
        .flatten()
        .flat_map(|block| {
            block
                .get("lines")
                .and_then(|lines| lines.arr())
                .unwrap_or_default()
        })
        .filter(|line| line.get("text").and_then(|t| t.str()) == Some("one zwei"))
        .map(|line| {
            line.get("spans")
                .and_then(|s| s.arr())
                .map_or(0, <[_]>::len)
        })
        .collect();
    assert_eq!(spans, vec![1], "one line, one span");
}

/// Courier at 10 points: every glyph 600 units wide, so a run of `n`
/// characters' em boxes end `6 n` points from where it starts.
const ADVANCE: f64 = 6.0;

/// The size every paragraph of [`a_blocks_alignment_is_what_its_line_edges_show`]
/// is set at.
const SIZE: f64 = 10.0;

/// Courier, its letters `A` to `F` named as Hebrew's first six by
/// `/Differences`, in the Glyph List specification's `uniXXXX` form, so a run
/// of them reads right to left.
fn hebrew_courier() -> String {
    "<< /Type /Font /Subtype /Type1 /BaseFont /Courier /FirstChar 65 /LastChar 70 \
     /Widths [600 600 600 600 600 600] /Encoding << /Type /Encoding /Differences \
     [65 /uni05D0 /uni05D1 /uni05D2 /uni05D3 /uni05D4 /uni05D5] >> >>"
        .to_string()
}

/// One piece of a paragraph: `n` characters drawn from `(x, y)` along a
/// baseline turned as `turn` says.
struct Piece {
    at: (f64, f64),
    n: usize,
    turned: bool,
    hebrew: bool,
}

/// What `pieces` draw, in that order, one text object each.
fn paragraph(pieces: &[Piece]) -> Vec<u8> {
    let mut content = String::new();
    for piece in pieces {
        let letters = if piece.hebrew { "ABCDEF" } else { "abcdefghij" };
        let text: String = letters.chars().cycle().take(piece.n).collect();
        let (x, y) = piece.at;
        let matrix = if piece.turned {
            format!("0 1 -1 0 {x} {y}")
        } else {
            format!("1 0 0 1 {x} {y}")
        };
        content.push_str(&format!("BT /F0 {SIZE} Tf {matrix} Tm ({text}) Tj ET\n"));
    }
    let font = if pieces.iter().any(|p| p.hebrew) {
        hebrew_courier()
    } else {
        "<< /Type /Font /Subtype /Type1 /BaseFont /Courier /Encoding /WinAnsiEncoding >>"
            .to_string()
    };
    page("<< /Font << /F0 5 0 R >> >>", &content, &[font])
}

/// A row as [`rule`] reads it: where it starts and ends along the baseline,
/// and whether it reads right to left.
type Row = (f64, f64, bool);

/// One paragraph of [`a_blocks_alignment_is_what_its_line_edges_show`]: its
/// name, the pieces drawn, the rows they make, and how it was set.
type Case = (&'static str, Vec<Piece>, Vec<Row>, Option<Alignment>);

/// The design's rule (`docs/design/structured-text.md`, "Block alignment")
/// applied to rows given as their extents along the baseline and whether
/// they read right to left, every row at [`SIZE`].
fn rule(rows: &[Row]) -> Option<Alignment> {
    if rows.len() < 2 {
        return None;
    }
    let left = rows.iter().map(|r| r.0).fold(f64::INFINITY, f64::min);
    let right = rows.iter().map(|r| r.1).fold(f64::NEG_INFINITY, f64::max);
    let flush = 0.25 * SIZE;
    let flush_left = |r: &Row| (r.0 - left).abs() <= flush;
    let flush_right = |r: &Row| (r.1 - right).abs() <= flush;
    let centred = |r: &Row| ((r.0 + r.1) / 2.0 - (left + right) / 2.0).abs() <= flush;
    let rtl = rows.iter().filter(|r| r.2).count() * 2 > rows.len();
    let (last, body) = rows.split_last()?;
    let starts = if rtl {
        flush_right(last)
    } else {
        flush_left(last)
    };
    if starts && body.iter().all(|r| flush_left(r) && flush_right(r)) {
        Some(Alignment::Justify)
    } else if rows.iter().all(flush_left) {
        Some(Alignment::Left)
    } else if rows.iter().all(flush_right) {
        Some(Alignment::Right)
    } else if rows.iter().all(centred) {
        Some(Alignment::Center)
    } else {
        None
    }
}

/// **A block's alignment is what its line edges show**
/// (`docs/design/structured-text.md`, "Block alignment"): paragraphs set
/// left, right, centred and justified, a right-to-left justified one whose
/// last row is flush right, a left-set one turned a quarter turn and measured
/// along its turned baseline, a ragged block, a one-line block, and a left-set
/// block one of whose rows the stream drew in two pieces, the second after
/// the row below — each one block, read as the rule computes from the rows'
/// extents, which the test lays out in Courier, and as the paragraph was set.
#[test]
fn a_blocks_alignment_is_what_its_line_edges_show() {
    let line = |x: f64, y: f64, n: usize| Piece {
        at: (x, y),
        n,
        turned: false,
        hebrew: false,
    };
    let ends = |x: f64, n: usize| (x, x + ADVANCE * n as f64);
    // (name, the pieces drawn, the rows they make, what the paragraph is)
    let cases: Vec<Case> = vec![
        {
            let rows = [(20.0, 30), (20.0, 22), (20.0, 26)];
            (
                "left",
                rows.iter()
                    .enumerate()
                    .map(|(at, &(x, n))| line(x, 170.0 - 12.0 * at as f64, n))
                    .collect(),
                rows.iter()
                    .map(|&(x, n)| {
                        let (a, b) = ends(x, n);
                        (a, b, false)
                    })
                    .collect(),
                Some(Alignment::Left),
            )
        },
        {
            let rows = [30usize, 22, 26].map(|n| (380.0 - ADVANCE * n as f64, n));
            (
                "right",
                rows.iter()
                    .enumerate()
                    .map(|(at, &(x, n))| line(x, 170.0 - 12.0 * at as f64, n))
                    .collect(),
                rows.iter()
                    .map(|&(x, n)| {
                        let (a, b) = ends(x, n);
                        (a, b, false)
                    })
                    .collect(),
                Some(Alignment::Right),
            )
        },
        {
            let rows = [30usize, 22, 26].map(|n| (200.0 - ADVANCE * n as f64 / 2.0, n));
            (
                "centred",
                rows.iter()
                    .enumerate()
                    .map(|(at, &(x, n))| line(x, 170.0 - 12.0 * at as f64, n))
                    .collect(),
                rows.iter()
                    .map(|&(x, n)| {
                        let (a, b) = ends(x, n);
                        (a, b, false)
                    })
                    .collect(),
                Some(Alignment::Center),
            )
        },
        {
            let rows = [(20.0, 30), (20.0, 30), (20.0, 12)];
            (
                "justified",
                rows.iter()
                    .enumerate()
                    .map(|(at, &(x, n))| line(x, 170.0 - 12.0 * at as f64, n))
                    .collect(),
                rows.iter()
                    .map(|&(x, n)| {
                        let (a, b) = ends(x, n);
                        (a, b, false)
                    })
                    .collect(),
                Some(Alignment::Justify),
            )
        },
        {
            let rows = [(20.0, 30), (20.0, 30), (200.0 - ADVANCE * 12.0, 12)];
            (
                "right-to-left justified",
                rows.iter()
                    .enumerate()
                    .map(|(at, &(x, n))| Piece {
                        hebrew: true,
                        ..line(x, 170.0 - 12.0 * at as f64, n)
                    })
                    .collect(),
                rows.iter()
                    .map(|&(x, n)| {
                        let (a, b) = ends(x, n);
                        (a, b, true)
                    })
                    .collect(),
                Some(Alignment::Justify),
            )
        },
        {
            // Turned a quarter turn: each line runs up the page from y = 20,
            // the lines a row apart across it, right to left on the page.
            let rows = [(300.0, 30usize), (288.0, 22), (276.0, 26)];
            (
                "turned a quarter turn",
                rows.iter()
                    .map(|&(x, n)| Piece {
                        at: (x, 20.0),
                        n,
                        turned: true,
                        hebrew: false,
                    })
                    .collect(),
                rows.iter()
                    .map(|&(_, n)| {
                        let (a, b) = ends(20.0, n);
                        (a, b, false)
                    })
                    .collect(),
                Some(Alignment::Left),
            )
        },
        {
            let rows = [(20.0, 30), (35.0, 22), (26.0, 26)];
            (
                "ragged",
                rows.iter()
                    .enumerate()
                    .map(|(at, &(x, n))| line(x, 170.0 - 12.0 * at as f64, n))
                    .collect(),
                rows.iter()
                    .map(|&(x, n)| {
                        let (a, b) = ends(x, n);
                        (a, b, false)
                    })
                    .collect(),
                None,
            )
        },
        (
            "one line",
            vec![line(20.0, 170.0, 30)],
            vec![(20.0, 200.0, false)],
            None,
        ),
        {
            // The second row drawn in two pieces, the second after the row
            // below it: one row whatever order the stream drew it in.
            let second = 20.0 + ADVANCE * 11.0;
            (
                "a row drawn in two pieces",
                vec![
                    line(20.0, 170.0, 30),
                    line(20.0, 158.0, 10),
                    line(20.0, 146.0, 26),
                    line(second, 158.0, 12),
                ],
                vec![
                    ends(20.0, 30),
                    (20.0, second + ADVANCE * 12.0),
                    ends(20.0, 26),
                ]
                .into_iter()
                .map(|(a, b)| (a, b, false))
                .collect(),
                Some(Alignment::Left),
            )
        },
    ];
    for (name, pieces, rows, set) in cases {
        assert_eq!(
            rule(&rows),
            set,
            "{name}: the rule reads the paragraph as it was set"
        );
        let document = Document::open(paragraph(&pieces)).expect("it opens");
        let text = document.page(0).expect("a page").text();
        let blocks = text.blocks();
        assert_eq!(blocks.len(), 1, "{name}: {:?}", text.plain_text());
        assert_eq!(blocks[0].align, set, "{name}: {:?}", text.plain_text());
    }
}

// ---- vector blocks (FT-18.8) -----------------------------------------------------

/// A document of `objects`, each written whole as the object its place
/// numbers, from 1: the catalog first.
fn pdf(objects: &[String]) -> Vec<u8> {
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

/// A content stream's object.
fn content_stream(content: &str) -> String {
    format!(
        "<< /Length {} >>\nstream\n{content}\nendstream",
        content.len()
    )
}

/// The model of the first page of `bytes`, read as `Page::text` reads.
fn model(bytes: Vec<u8>) -> tinker_pdf::ModelPage {
    let doc = Document::open(bytes).expect("it opens");
    doc.page(0)
        .expect("a page")
        .text_model(&tinker_pdf::ModelOptions::default())
}

/// The flags named, together.
fn vector_flags(flags: &[tinker_pdf::VectorFlags]) -> tinker_pdf::VectorFlags {
    flags
        .iter()
        .fold(tinker_pdf::VectorFlags::default(), |together, flag| {
            together.union(*flag)
        })
}

/// A box, `(x0, y0, x1, y1)`.
type Rect = (f64, f64, f64, f64);

/// The enclosing rectangle of `points`.
fn enclosing(points: &[(f64, f64)]) -> Rect {
    points.iter().fold(
        (
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ),
        |(x0, y0, x1, y1), &(x, y)| (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
    )
}

/// **Paths are vector blocks with their flags** (`docs/design/structured-text.md`,
/// "Vector blocks"): each path the page fills or strokes is a block, its box
/// the enclosing rectangle of its points — control points included, a stroked
/// path's grown by half its width on every side — cut to the rectangular clip
/// in force, flagged filled and stroked as it was painted, a rectangle at any
/// turn where it is one, and a rule where it is a straight segment stroked no
/// wider than 2 points or a filled rectangle no thicker than that; a `B` path
/// is one block flagged both. A path in a hidden layer and one the clip leaves
/// nothing of are not on the page, and neither is a Type 3 glyph's ink, its
/// procedure's fill inside the text object that shows it; one an `/Artifact`
/// scope paints is flagged so, and one under a clip that is no rectangle is
/// kept whole and says so. Each stands after the text block holding the last
/// glyph shown before it. The model's text is `Page::text_with`'s.
#[test]
fn paths_are_vector_blocks_with_their_flags() {
    use tinker_pdf::VectorFlags as F;
    let content = "1 w 10 150 m 110 150 l S\n\
         BT /F1 12 Tf 10 180 Td (Paths) Tj ET\n\
         BT /T3 12 Tf 350 180 Td (A) Tj ET\n\
         20 100 100 30 re f\n\
         2 w 150 100 100 30 re S\n\
         0.5 w 280 120 80 1.5 re B\n\
         20 20 m 60 80 100 80 140 20 c f\n\
         /OC /Hidden BDC 0 0 400 200 re f EMC\n\
         /Artifact BMC 1 w 200 60 m 300 60 l S EMC\n\
         q 0.8 0.6 -0.6 0.8 300 20 cm 0 0 40 20 re f Q\n\
         q 150 10 40 30 re W n 1 w 100 25 m 300 25 l S 0 0 m 10 0 l S Q\n\
         q 150 160 m 200 160 l 175 190 l h W n 160 170 20 10 re f Q";
    let bytes = pdf(&[
        "<< /Type /Catalog /Pages 2 0 R \
         /OCProperties << /OCGs [6 0 R] /D << /OFF [6 0 R] >> >> >>"
            .to_string(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 200] \
         /Resources << /Font << /F1 5 0 R /T3 7 0 R >> /Properties << /Hidden 6 0 R >> >> \
         /Contents 4 0 R >>"
            .to_string(),
        content_stream(content),
        helvetica(),
        "<< /Type /OCG /Name (Hidden) >>".to_string(),
        "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] \
         /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << /A 8 0 R >> \
         /Encoding << /Type /Encoding /Differences [65 /A] >> \
         /FirstChar 65 /LastChar 65 /Widths [1000] >>"
            .to_string(),
        content_stream("0 0 m 700 0 l 700 700 l 0 700 l f"),
    ]);
    let found = model(bytes.clone());
    // The turned rectangle's corners, through its transform.
    let turn = |x: f64, y: f64| (0.8 * x - 0.6 * y + 300.0, 0.6 * x + 0.8 * y + 20.0);
    let turned = enclosing(&[
        turn(0.0, 0.0),
        turn(40.0, 0.0),
        turn(40.0, 20.0),
        turn(0.0, 20.0),
    ]);
    let expected: Vec<(Rect, tinker_pdf::VectorFlags, Option<usize>)> = vec![
        // A stroked line, a rule, painted before any text.
        (
            (10.0 - 0.5, 150.0 - 0.5, 110.0 + 0.5, 150.0 + 0.5),
            vector_flags(&[F::STROKED, F::RULE]),
            None,
        ),
        // A filled rectangle, too thick to be a rule.
        (
            (20.0, 100.0, 120.0, 130.0),
            vector_flags(&[F::FILLED, F::RECTANGLE]),
            Some(0),
        ),
        // A stroked one, grown by half its width of 2.
        (
            (149.0, 99.0, 251.0, 131.0),
            vector_flags(&[F::STROKED, F::RECTANGLE]),
            Some(0),
        ),
        // `B` on a rectangle 1.5 points thick: one block, both, a rule.
        (
            (280.0 - 0.25, 120.0 - 0.25, 360.0 + 0.25, 121.5 + 0.25),
            vector_flags(&[F::FILLED, F::STROKED, F::RECTANGLE, F::RULE]),
            Some(0),
        ),
        // A filled curve, its control points in its box.
        (
            enclosing(&[(20.0, 20.0), (60.0, 80.0), (100.0, 80.0), (140.0, 20.0)]),
            F::FILLED,
            Some(0),
        ),
        // The hidden layer's fill is not on the page; the artifact's rule is.
        (
            (199.5, 59.5, 300.5, 60.5),
            vector_flags(&[F::STROKED, F::RULE, F::ARTIFACT]),
            Some(0),
        ),
        // A rectangle a turn of 36.87 degrees round.
        (turned, vector_flags(&[F::FILLED, F::RECTANGLE]), Some(0)),
        // A rule cut to the clip; the one past it is not on the page.
        (
            (150.0, 24.5, 190.0, 25.5),
            vector_flags(&[F::STROKED, F::RULE]),
            Some(0),
        ),
        // Under a triangle's clip: kept whole.
        (
            (160.0, 170.0, 180.0, 180.0),
            vector_flags(&[F::FILLED, F::RECTANGLE, F::CLIP_UNKNOWN]),
            Some(0),
        ),
    ];
    let read: Vec<_> = found
        .vectors
        .iter()
        .map(|block| (block.bbox, block.flags, block.after))
        .collect();
    assert_eq!(read.len(), expected.len(), "{read:#?}");
    for (at, (read, expected)) in read.iter().zip(&expected).enumerate() {
        let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
        let ((x0, y0, x1, y1), (e0, f0, e1, f1)) = (read.0, expected.0);
        assert!(
            close(x0, e0) && close(y0, f0) && close(x1, e1) && close(y1, f1),
            "block {at}: {read:?} against {expected:?}"
        );
        assert_eq!((read.1, read.2), (expected.1, expected.2), "block {at}");
    }
    assert!(found.warnings.is_empty());

    // The model's text is the page's, the Type 3 glyph among it.
    assert!(found.text.plain_text().contains('A'));
    let doc = Document::open(bytes).expect("it opens");
    let page = doc.page(0).expect("a page");
    assert_eq!(
        format!("{:?}", found.text.blocks()),
        format!("{:?}", page.text().blocks())
    );
    assert_eq!(found.frame, page.text_frame());
    assert_eq!(found.index, 0);
}

/// **Abutting rules merge into one** (`docs/design/structured-text.md`,
/// "Vector blocks"): three rules end to end, the second half a point after
/// the first and the third a point after the second, a filled rectangle
/// among stroked lines, are one block, its box the union of theirs, filled
/// and stroked as its pieces were and no rectangle, since not every piece is
/// one; a rule two points on, and two rules a point apart across, are blocks
/// of their own. Drawn in any order, the blocks are the same.
#[test]
fn abutting_rules_merge_into_one() {
    use tinker_pdf::VectorFlags as F;
    let rules = [
        "100 100 m 150 100 l S",
        "150.5 100 m 200 100 l S",
        "201 99.75 49 0.5 re f",
        "252 100 m 300 100 l S",
        "100 50 m 200 50 l S",
        "100 51 m 200 51 l S",
    ];
    let page_of = |order: &[usize]| {
        let mut content = String::from("0.5 w\n");
        for at in order {
            content.push_str(rules[*at]);
            content.push('\n');
        }
        pdf(&[
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 200] /Contents 4 0 R >>".to_string(),
            content_stream(&content),
        ])
    };
    let blocks = |order: &[usize]| {
        let mut found: Vec<((u64, u64, u64, u64), tinker_pdf::VectorFlags)> = model(page_of(order))
            .vectors
            .iter()
            .map(|block| {
                let (x0, y0, x1, y1) = block.bbox;
                (
                    (x0.to_bits(), y0.to_bits(), x1.to_bits(), y1.to_bits()),
                    block.flags,
                )
            })
            .collect();
        found.sort_by_key(|(bbox, _)| *bbox);
        found
    };
    let drawn = model(page_of(&[0, 1, 2, 3, 4, 5]));
    let read: Vec<_> = drawn
        .vectors
        .iter()
        .map(|block| (block.bbox, block.flags))
        .collect();
    let stroked_rule = vector_flags(&[F::STROKED, F::RULE]);
    assert_eq!(
        read,
        [
            (
                (99.75, 99.75, 250.0, 100.25),
                vector_flags(&[F::FILLED, F::STROKED, F::RULE])
            ),
            ((251.75, 99.75, 300.25, 100.25), stroked_rule),
            ((99.75, 49.75, 200.25, 50.25), stroked_rule),
            ((99.75, 50.75, 200.25, 51.25), stroked_rule),
        ]
    );
    let first = blocks(&[0, 1, 2, 3, 4, 5]);
    for order in [
        [5, 4, 3, 2, 1, 0],
        [2, 0, 4, 1, 5, 3],
        [1, 3, 5, 0, 2, 4],
        [3, 2, 1, 0, 5, 4],
    ] {
        assert_eq!(blocks(&order), first, "drawn in the order {order:?}");
    }
}

/// **A rule drawn mid-line does not split it** (`docs/design/structured-text.md`,
/// "Vector blocks"): a rule drawn between the two text objects of one line
/// stands after the block that holds the line, which reads whole; a rule
/// drawn before any text stands before every block, and one drawn after the
/// second block after it.
#[test]
fn a_rule_drawn_mid_line_does_not_split_it() {
    // `Hello ` is 2 556 thousandths of an em in Helvetica: at 12 points the
    // second text object starts where the first left the pen.
    let content = "0.5 w 72 760 m 300 760 l S\n\
         BT /F1 12 Tf 72 700 Td (Hello ) Tj ET\n\
         72 697 m 102 697 l S\n\
         BT /F1 12 Tf 102.672 700 Td (world) Tj ET\n\
         BT /F1 12 Tf 72 600 Td (Next) Tj ET\n\
         72 597 m 98 597 l S";
    let found = model(pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 800] \
         /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>"
            .to_string(),
        content_stream(content),
        helvetica(),
    ]));
    let blocks = found.text.blocks();
    assert_eq!(blocks.len(), 2, "{}", found.text.plain_text());
    assert_eq!(blocks[0].lines.len(), 1);
    assert_eq!(blocks[0].lines[0].text, "Hello world");
    assert_eq!(blocks[1].lines[0].text, "Next");
    let after: Vec<Option<usize>> = found.vectors.iter().map(|block| block.after).collect();
    assert_eq!(after, [None, Some(0), Some(1)]);
}

/// **A page past the cap keeps no vector block**, and says how many it
/// painted — the firing test the bounds ledger names, painting the cap's
/// worth and one more; a page of the cap's worth keeps them all, and the
/// text of either is read as ever.
#[test]
fn a_page_past_the_vector_block_cap_keeps_none() {
    use tinker_pdf::{ModelWarning, MAX_VECTOR_BLOCKS};
    let squares = |count: usize| {
        let mut content = String::from("BT /F1 12 Tf 10 10 Td (Squares) Tj ET\n");
        for at in 0..count {
            let (x, y) = (20 + (at % 128) * 4, 30 + (at / 128) * 4);
            content.push_str(&format!("{x} {y} 3 3 re f\n"));
        }
        pdf(&[
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 600] \
             /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>"
                .to_string(),
            content_stream(&content),
            helvetica(),
        ])
    };
    let at_the_cap = model(squares(MAX_VECTOR_BLOCKS));
    assert_eq!(at_the_cap.vectors.len(), MAX_VECTOR_BLOCKS);
    assert!(at_the_cap.warnings.is_empty());
    let past = model(squares(MAX_VECTOR_BLOCKS + 1));
    assert!(past.vectors.is_empty());
    assert_eq!(
        past.warnings,
        [ModelWarning::TooManyVectorBlocks {
            drawn: MAX_VECTOR_BLOCKS + 1
        }]
    );
    assert_eq!(past.text.plain_text(), "Squares\n");
}

/// `page` with every character's underline and strike-out flags taken off:
/// the two flags the model's vector blocks give its own copy of a page.
fn undecorated(page: &tinker_pdf::TextPage) -> tinker_pdf::TextPage {
    let mut page = page.clone();
    for block in page.blocks_mut() {
        for line in &mut block.lines {
            for c in &mut line.chars {
                let mut kept = CharFlags::default();
                for flag in [
                    CharFlags::FILLED,
                    CharFlags::STROKED,
                    CharFlags::BOLD,
                    CharFlags::SYNTHETIC_BOLD,
                    CharFlags::CLIPPED,
                    CharFlags::CLIP_UNKNOWN,
                ] {
                    if c.flags.contains(flag) {
                        kept.insert(flag);
                    }
                }
                c.flags = kept;
            }
        }
    }
    page
}

/// **The model reads the text `Page::text_with` reads**, character for
/// character and field for field, under each set of options and on every
/// page of the committed fixtures, but for the underline and strike-out
/// flags the model's own copy carries and `Page::text_with`'s never does:
/// the tee hands the text device what the interpreter hands it for
/// `Page::text_with`, and the facade's steps after it are the same steps.
#[test]
fn the_models_text_is_text_withs() {
    use tinker_pdf::{CharBoxes, TextClip, TextOptions};
    let options = [
        TextOptions::default(),
        TextOptions {
            content_order: true,
            ..TextOptions::default()
        },
        TextOptions {
            boxes: CharBoxes::FontMetrics,
            insert_spaces: true,
            split_ligatures: true,
            normalize_whitespace: true,
            clip: TextClip::CropBox,
            indent_breaks: true,
            ..TextOptions::default()
        },
    ];
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata");
    let mut entries: Vec<_> = std::fs::read_dir(root)
        .expect("the committed fixtures are present")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("pdf"))
        .collect();
    entries.sort();
    let mut pages = 0usize;
    for path in entries {
        let Ok(doc) = Document::open(std::fs::read(&path).expect("readable")) else {
            continue;
        };
        for page in doc.pages() {
            for options in &options {
                let found = page.text_model(&tinker_pdf::ModelOptions {
                    text: *options,
                    ..tinker_pdf::ModelOptions::default()
                });
                let text = page.text_with(options);
                let name = format!("{} page {} {options:?}", path.display(), page.index());
                // The model's own copy carries the underline and strike-out
                // flags its vector blocks give its characters, and
                // `Page::text_with`'s never does.
                assert!(
                    text.lines().iter().flat_map(|l| l.chars.iter()).all(|c| {
                        !c.flags.contains(CharFlags::UNDERLINE)
                            && !c.flags.contains(CharFlags::STRIKE_OUT)
                    }),
                    "{name}"
                );
                assert_eq!(
                    format!("{:?}", undecorated(&found.text).blocks()),
                    format!("{:?}", text.blocks()),
                    "{name}"
                );
                assert_eq!(found.text.warnings, text.warnings, "{name}");
                assert_eq!(found.text.stated, text.stated, "{name}");
                assert_eq!(
                    format!("{:?}", found.text.mcid_props),
                    format!("{:?}", text.mcid_props),
                    "{name}"
                );
            }
            pages += 1;
        }
    }
    assert!(pages > 0, "no committed page was read");
    println!("RAN the model's text against text_with's on {pages} pages");
}

// ---- underline, strike-out and highlight (FT-18.9) -------------------------------

/// A block as FT-18.1's bands read it, written down by the test from what
/// it drew: its corners — a rectangle's own, a stroked segment's widened by
/// half its width, a stroked rectangle's grown by its width — and what the
/// bands ask of it.
struct Decorating {
    corners: [(f64, f64); 4],
    /// A rectangle stroked and not filled: a box, never a decoration.
    boxed: bool,
    /// A filled rectangle whose colour is not white.
    inked_rectangle: bool,
    /// How many glyphs the page had shown when it was painted.
    shown: u32,
}

/// The four corners of the rectangle `(x, y, w, h)`, grown by `grow` on every
/// side.
fn corners(x: f64, y: f64, w: f64, h: f64, grow: f64) -> [(f64, f64); 4] {
    let (x0, y0, x1, y1) = (x - grow, y - grow, x + w + grow, y + h + grow);
    [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
}

/// The four corners of the segment from `p` to `q` stroked `width` wide with
/// butt caps: the segment widened by half the width on either side.
fn stroke_corners(p: (f64, f64), q: (f64, f64), width: f64) -> [(f64, f64); 4] {
    let length = (q.0 - p.0).hypot(q.1 - p.1);
    let half = width / 2.0;
    let n = (-(q.1 - p.1) / length * half, (q.0 - p.0) / length * half);
    [
        (p.0 - n.0, p.1 - n.1),
        (q.0 - n.0, q.1 - n.1),
        (q.0 + n.0, q.1 + n.1),
        (p.0 + n.0, p.1 + n.1),
    ]
}

/// What FT-18.1's bands say `block` is to `line`
/// (`docs/design/structured-text.md`, "Underline, strike-out and highlight"),
/// in the line's baseline frame — from its first character's origin, along
/// the baseline its em box runs on and across it, up as the glyph is, in ems
/// of the line's size: the flag it gives the characters it covers and which
/// they are, or whether it is a highlight.
fn bands(
    line: &tinker_pdf::TextLine,
    block: &Decorating,
) -> (Option<(CharFlags, Vec<usize>)>, bool) {
    let first = &line.chars[0];
    let q = first.quad;
    let length = (q.lr.0 - q.ll.0).hypot(q.lr.1 - q.ll.1);
    let u = ((q.lr.0 - q.ll.0) / length, (q.lr.1 - q.ll.1) / length);
    let mut n = (-u.1, u.0);
    if n.0 * (q.ul.0 - q.ll.0) + n.1 * (q.ul.1 - q.ll.1) < 0.0 {
        n = (-n.0, -n.1);
    }
    let em = line.size;
    let place = |(x, y): (f64, f64)| {
        let (dx, dy) = (x - first.origin.0, y - first.origin.1);
        (dx * u.0 + dy * u.1, dx * n.0 + dy * n.1)
    };
    let range = |values: Vec<f64>| {
        (
            values.iter().copied().fold(f64::INFINITY, f64::min),
            values.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        )
    };
    let mapped: Vec<(f64, f64)> = block.corners.iter().map(|&p| place(p)).collect();
    let (a0, a1) = range(mapped.iter().map(|p| p.0).collect());
    let (b0, b1) = range(mapped.iter().map(|p| p.1).collect());
    // Each character's em box along the baseline.
    let chars: Vec<(f64, f64)> = line
        .chars
        .iter()
        .map(|c| {
            range(
                [c.quad.ll, c.quad.lr, c.quad.ul, c.quad.ur]
                    .map(|p| place(p).0)
                    .to_vec(),
            )
        })
        .collect();
    let centre = |(s, e): (f64, f64)| (s + e) / 2.0;
    let holds = |(s, e): (f64, f64)| a0 <= centre((s, e)) && centre((s, e)) <= a1;
    let thick = b1 - b0;
    if thick <= 0.15 * em && a1 - a0 > thick {
        let mid = (b0 + b1) / 2.0;
        let flag = if (-0.35 * em..=0.05 * em).contains(&mid) {
            CharFlags::UNDERLINE
        } else if (0.15 * em..=0.45 * em).contains(&mid) {
            CharFlags::STRIKE_OUT
        } else {
            return (None, false);
        };
        if block.boxed {
            return (None, false);
        }
        let overlapped: Vec<(f64, f64)> = chars
            .iter()
            .copied()
            .filter(|&(s, e)| s <= a1 && e >= a0)
            .collect();
        if overlapped.is_empty() {
            return (None, false);
        }
        let (c0, _) = range(overlapped.iter().map(|c| c.0).collect());
        let (_, c1) = range(overlapped.iter().map(|c| c.1).collect());
        if a0 < c0 - 0.5 * em || a1 > c1 + 0.5 * em {
            return (None, false);
        }
        let covered: Vec<usize> = (0..chars.len()).filter(|&at| holds(chars[at])).collect();
        return ((!covered.is_empty()).then_some((flag, covered)), false);
    }
    let edges = (-0.6 * em..=0.1 * em).contains(&b0) && (0.6 * em..=1.4 * em).contains(&b1);
    let held: Vec<usize> = (0..chars.len()).filter(|&at| holds(chars[at])).collect();
    if !block.inked_rectangle || !edges || held.is_empty() {
        return (None, false);
    }
    let (c0, _) = range(held.iter().map(|&at| chars[at].0).collect());
    let (_, c1) = range(held.iter().map(|&at| chars[at].1).collect());
    let first_glyph = held.iter().filter_map(|&at| line.chars[at].glyph).min();
    let behind = first_glyph.is_some_and(|glyph| block.shown <= glyph);
    (
        None,
        (a0 - c0).abs() <= em && (a1 - c1).abs() <= em && behind,
    )
}

/// Holds the model of the page `content` draws to what [`bands`] computes for
/// every pair of its lines and of `drawn`, the blocks the test wrote down in
/// the order the page paints them: each character's underline and
/// strike-out flags, and each block's, highlight included. The text is the
/// page's, but for those two flags, and `Page::text` carries neither.
fn decorations_are_the_bands(content: &str, drawn: &[Decorating]) -> tinker_pdf::ModelPage {
    use tinker_pdf::VectorFlags as F;
    let bytes = pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
         /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>"
            .to_string(),
        content_stream(content),
        helvetica(),
    ]);
    let found = model(bytes.clone());
    assert_eq!(found.vectors.len(), drawn.len(), "{:#?}", found.vectors);
    let mut expected_blocks = vec![tinker_pdf::VectorFlags::default(); drawn.len()];
    for line in found.text.lines() {
        let mut expected = vec![CharFlags::default(); line.chars.len()];
        for (at, block) in drawn.iter().enumerate() {
            let (rule, highlight) = bands(line, block);
            if let Some((flag, covered)) = rule {
                expected_blocks[at].insert(if flag == CharFlags::UNDERLINE {
                    F::UNDERLINE
                } else {
                    F::STRIKE_OUT
                });
                for c in covered {
                    expected[c].insert(flag);
                }
            }
            if highlight {
                expected_blocks[at].insert(F::HIGHLIGHT);
            }
        }
        for (c, expected) in line.chars.iter().zip(&expected) {
            let read = (
                c.flags.contains(CharFlags::UNDERLINE),
                c.flags.contains(CharFlags::STRIKE_OUT),
            );
            let computed = (
                expected.contains(CharFlags::UNDERLINE),
                expected.contains(CharFlags::STRIKE_OUT),
            );
            assert_eq!(read, computed, "{:?} of {:?}", c.text, line.text);
        }
    }
    for (at, (block, expected)) in found.vectors.iter().zip(&expected_blocks).enumerate() {
        for flag in [F::UNDERLINE, F::STRIKE_OUT, F::HIGHLIGHT] {
            assert_eq!(
                block.flags.contains(flag),
                expected.contains(flag),
                "block {at}: {block:?}"
            );
        }
    }
    // The text is the page's, and the page's carries neither flag.
    let doc = Document::open(bytes).expect("it opens");
    let text = doc.page(0).expect("a page").text();
    assert_eq!(found.text.plain_text(), text.plain_text());
    assert_eq!(
        format!("{:?}", undecorated(&found.text).blocks()),
        format!("{:?}", text.blocks())
    );
    assert!(text.lines().iter().flat_map(|l| l.chars.iter()).all(|c| {
        !c.flags.contains(CharFlags::UNDERLINE) && !c.flags.contains(CharFlags::STRIKE_OUT)
    }));
    found
}

/// The flag `flag` on each character of the line whose text is `text`.
fn line_flags(found: &tinker_pdf::ModelPage, text: &str, flag: CharFlags) -> Vec<bool> {
    let lines = found.text.lines();
    let line = lines
        .iter()
        .find(|line| line.text == text)
        .unwrap_or_else(|| panic!("a line {text:?}"));
    line.chars.iter().map(|c| c.flags.contains(flag)).collect()
}

/// **Rules under and through text flag underline and strike-out**
/// (`docs/design/structured-text.md`, "Underline, strike-out and
/// highlight"): a rule in the band under a word's baseline underlines each
/// character whose em box's centre it spans, and one through the middle of a
/// word strikes it out; an underline under a turned line is measured in the
/// line's own frame; a rule under part of a word underlines that part; a
/// table's rule under a row runs past each cell's text and decorates none; a
/// box round a word, and a flat stroked box under one, are boxes, where a bar
/// filled and stroked is an underline; and a bar thicker than 0.15 em is no
/// underline. Each flags exactly what the bands compute in the test, and the
/// text is unchanged.
#[test]
fn rules_under_and_through_text_flag_underline_and_strike_out() {
    use tinker_pdf::VectorFlags as F;
    let content = "BT /F1 12 Tf 72 700 Td (Underlined) Tj ET\n\
         71 697.6 60 0.8 re f\n\
         BT /F1 12 Tf 200 700 Td (Struck) Tj ET\n\
         0.8 w 199 703.6 m 235 703.6 l S\n\
         BT /F1 12 Tf 0.8 0.6 -0.6 0.8 300 600 Tm (Turned) Tj ET\n\
         q 0.8 0.6 -0.6 0.8 300 600 cm 0.8 w -1 -2 m 39 -2 l S Q\n\
         BT /F1 12 Tf 72 500 Td (Cell one) Tj ET\n\
         BT /F1 12 Tf 250 500 Td (Cell two) Tj ET\n\
         60 496 400 0.5 re f\n\
         BT /F1 12 Tf 72 400 Td (Boxed) Tj ET\n\
         0.5 w 69 396 40 16 re S\n\
         BT /F1 12 Tf 200 400 Td (Flat) Tj ET\n\
         0.5 w 199 397.7 22 0.6 re S\n\
         BT /F1 12 Tf 300 400 Td (Partly) Tj ET\n\
         300 397.6 15 0.8 re f\n\
         BT /F1 12 Tf 72 300 Td (Thick) Tj ET\n\
         71 296.5 34 2.5 re f\n\
         BT /F1 12 Tf 400 400 Td (Barred) Tj ET\n\
         0.2 w 399 397.6 40 0.6 re B";
    let turn = |x: f64, y: f64| (0.8 * x - 0.6 * y + 300.0, 0.6 * x + 0.8 * y + 600.0);
    let rule = |corners| Decorating {
        corners,
        boxed: false,
        inked_rectangle: false,
        shown: 0,
    };
    let drawn = [
        rule(corners(71.0, 697.6, 60.0, 0.8, 0.0)),
        rule(stroke_corners((199.0, 703.6), (235.0, 703.6), 0.8)),
        rule(stroke_corners(turn(-1.0, -2.0), turn(39.0, -2.0), 0.8)),
        rule(corners(60.0, 496.0, 400.0, 0.5, 0.0)),
        Decorating {
            boxed: true,
            ..rule(corners(69.0, 396.0, 40.0, 16.0, 0.25))
        },
        Decorating {
            boxed: true,
            ..rule(corners(199.0, 397.7, 22.0, 0.6, 0.25))
        },
        rule(corners(300.0, 397.6, 15.0, 0.8, 0.0)),
        rule(corners(71.0, 296.5, 34.0, 2.5, 0.0)),
        rule(corners(399.0, 397.6, 40.0, 0.6, 0.1)),
    ];
    let found = decorations_are_the_bands(content, &drawn);

    // What the bands computed, said for each case.
    let every = |flags: Vec<bool>| flags.iter().all(|&f| f);
    let none = |flags: Vec<bool>| flags.iter().all(|&f| !f);
    assert!(every(line_flags(
        &found,
        "Underlined",
        CharFlags::UNDERLINE
    )));
    assert!(every(line_flags(&found, "Struck", CharFlags::STRIKE_OUT)));
    assert!(none(line_flags(&found, "Struck", CharFlags::UNDERLINE)));
    assert!(every(line_flags(&found, "Turned", CharFlags::UNDERLINE)));
    // Filled and stroked, a bar is no box.
    assert!(every(line_flags(&found, "Barred", CharFlags::UNDERLINE)));
    for word in ["Cell one", "Cell two", "Boxed", "Flat", "Thick"] {
        assert!(
            none(line_flags(&found, word, CharFlags::UNDERLINE)),
            "{word}"
        );
        assert!(
            none(line_flags(&found, word, CharFlags::STRIKE_OUT)),
            "{word}"
        );
    }
    assert_eq!(
        line_flags(&found, "Partly", CharFlags::UNDERLINE),
        [true, true, false, false, false, false]
    );
    let flags: Vec<F> = found.vectors.iter().map(|block| block.flags).collect();
    assert!(flags[0].contains(F::UNDERLINE) && flags[0].contains(F::RULE));
    assert!(flags[1].contains(F::STRIKE_OUT) && flags[1].contains(F::STROKED));
    assert!(flags[2].contains(F::UNDERLINE));
    for at in [3, 4, 5, 7] {
        assert!(
            !flags[at].contains(F::UNDERLINE) && !flags[at].contains(F::STRIKE_OUT),
            "block {at}"
        );
    }
    assert!(flags[6].contains(F::UNDERLINE));
    assert!(flags[8].contains(F::UNDERLINE) && flags[8].contains(F::RECTANGLE));
}

/// **A fill behind text is a highlight** (`docs/design/structured-text.md`,
/// "Underline, strike-out and highlight"): a coloured rectangle painted
/// before the phrase it covers, from under the baseline to over the x-height
/// and ending within an em of the text, is a highlight, upright or under a
/// turned line; one painted after the text it covers, a white one, one too
/// tall, one running far past its text and one only stroked are not. A
/// highlight flags its block and no character, so each flags exactly what
/// the bands compute in the test, and the text is unchanged.
#[test]
fn a_fill_behind_text_is_a_highlight() {
    use tinker_pdf::VectorFlags as F;
    let content = "1 1 0 rg 70 597 70 13 re f 0 g\n\
         BT /F1 12 Tf 72 600 Td (Highlighted) Tj ET\n\
         BT /F1 12 Tf 72 500 Td (Covered) Tj ET\n\
         1 1 0 rg 70 497 60 13 re f 0 g\n\
         1 g 70 397 60 13 re f 0 g\n\
         BT /F1 12 Tf 72 400 Td (Whited) Tj ET\n\
         1 1 0 rg 70 280 60 40 re f 0 g\n\
         BT /F1 12 Tf 72 300 Td (Tall) Tj ET\n\
         1 1 0 rg 40 197 120 13 re f 0 g\n\
         BT /F1 12 Tf 100 200 Td (Wide) Tj ET\n\
         0 0 1 RG 0.5 w 70 97 40 13 re S 0 G\n\
         BT /F1 12 Tf 72 100 Td (Framed) Tj ET\n\
         q 0.8 0.6 -0.6 0.8 400 600 cm 1 1 0 rg -2 -3 40 13 re f Q\n\
         BT /F1 12 Tf 0.8 0.6 -0.6 0.8 400 600 Tm (Tilted) Tj ET";
    let turn = |x: f64, y: f64| (0.8 * x - 0.6 * y + 400.0, 0.6 * x + 0.8 * y + 600.0);
    // `Highlighted` is eleven glyphs and `Covered` seven, `Whited` six,
    // `Tall` four and `Wide` four, `Framed` six.
    let fill = |corners, shown| Decorating {
        corners,
        boxed: false,
        inked_rectangle: true,
        shown,
    };
    let drawn = [
        fill(corners(70.0, 597.0, 70.0, 13.0, 0.0), 0),
        fill(corners(70.0, 497.0, 60.0, 13.0, 0.0), 18),
        Decorating {
            inked_rectangle: false,
            ..fill(corners(70.0, 397.0, 60.0, 13.0, 0.0), 18)
        },
        fill(corners(70.0, 280.0, 60.0, 40.0, 0.0), 24),
        fill(corners(40.0, 197.0, 120.0, 13.0, 0.0), 28),
        Decorating {
            boxed: true,
            inked_rectangle: false,
            ..fill(corners(70.0, 97.0, 40.0, 13.0, 0.25), 32)
        },
        fill(
            [
                turn(-2.0, -3.0),
                turn(38.0, -3.0),
                turn(38.0, 10.0),
                turn(-2.0, 10.0),
            ],
            38,
        ),
    ];
    let found = decorations_are_the_bands(content, &drawn);
    let highlights: Vec<bool> = found
        .vectors
        .iter()
        .map(|block| block.flags.contains(F::HIGHLIGHT))
        .collect();
    assert_eq!(highlights, [true, false, false, false, false, false, true]);
    // A highlight flags no character.
    assert!(found
        .text
        .lines()
        .iter()
        .flat_map(|l| l.chars.iter())
        .all(
            |c| !c.flags.contains(CharFlags::UNDERLINE) && !c.flags.contains(CharFlags::STRIKE_OUT)
        ));
}

// ---- the model of a range of pages, and its walker (FT-18.10) ---------------------

/// A three-page document: on the first, a rule before any text, a heading, a
/// rule under it and a paragraph of two lines; on the second, a line set in
/// two fonts and a box after it; on the third, a line drawn by two showing
/// operators in one font, and a rule under it.
fn three_pages() -> Vec<u8> {
    let first = "0.5 w 72 760 m 300 760 l S\n\
         BT /F1 14 Tf 72 700 Td (Heading) Tj ET\n\
         72 697 m 130 697 l S\n\
         BT /F1 10 Tf 72 600 Td (One line) Tj 0 -12 Td (and another) Tj ET";
    let second = "BT /F1 12 Tf 72 700 Td (Plain ) Tj /F2 12 Tf (bold) Tj ET\n\
         70 690 100 30 re f";
    let third = "BT /F1 12 Tf 72 700 Td (Two ) Tj (shows) Tj ET\n\
         72 697 m 140 697 l S";
    pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Count 3 /Kids [3 0 R 4 0 R 5 0 R] >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 800] \
         /Resources << /Font << /F1 9 0 R >> >> /Contents 6 0 R >>"
            .to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 800] \
         /Resources << /Font << /F1 9 0 R /F2 10 0 R >> >> /Contents 7 0 R >>"
            .to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 800] \
         /Resources << /Font << /F1 9 0 R >> >> /Contents 8 0 R >>"
            .to_string(),
        content_stream(first),
        content_stream(second),
        content_stream(third),
        helvetica(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>"
            .to_string(),
    ])
}

/// One call a walk makes, by what it names: begun or ended, and the node —
/// a page by its index, a block, a line or a span by its text, a character
/// by its text and its glyph, a vector block by its box.
#[derive(Clone, Debug, PartialEq)]
enum Call {
    Page(bool, u32),
    Block(bool, String),
    Line(bool, String),
    Span(bool, String),
    Char(bool, String, Option<u32>),
    Vector(bool, [u64; 4]),
}

fn block_text(block: &tinker_pdf::TextBlock) -> String {
    block
        .lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

fn span_text(chars: &[TextChar]) -> String {
    chars.iter().map(|c| c.text.as_str()).collect()
}

fn vector_bits(vector: &tinker_pdf::VectorBlock) -> [u64; 4] {
    let (x0, y0, x1, y1) = vector.bbox;
    [x0.to_bits(), y0.to_bits(), x1.to_bits(), y1.to_bits()]
}

/// A walker that writes down every call, answers `SkipChildren` to the
/// begun call equal to `skip` and `Stop` to the one equal to `stop`.
struct Recording {
    calls: Vec<Call>,
    skip: Option<Call>,
    stop: Option<Call>,
}

impl Recording {
    fn begun(&mut self, call: Call) -> tinker_pdf::Walk {
        let answer = if self.stop.as_ref() == Some(&call) {
            tinker_pdf::Walk::Stop
        } else if self.skip.as_ref() == Some(&call) {
            tinker_pdf::Walk::SkipChildren
        } else {
            tinker_pdf::Walk::Continue
        };
        self.calls.push(call);
        answer
    }
}

impl tinker_pdf::TextWalker for Recording {
    fn begin_page(&mut self, page: &tinker_pdf::ModelPage) -> tinker_pdf::Walk {
        self.begun(Call::Page(true, page.index))
    }
    fn end_page(&mut self, page: &tinker_pdf::ModelPage) {
        self.calls.push(Call::Page(false, page.index));
    }
    fn begin_block(&mut self, block: &tinker_pdf::TextBlock) -> tinker_pdf::Walk {
        self.begun(Call::Block(true, block_text(block)))
    }
    fn end_block(&mut self, block: &tinker_pdf::TextBlock) {
        self.calls.push(Call::Block(false, block_text(block)));
    }
    fn begin_line(&mut self, line: &tinker_pdf::TextLine) -> tinker_pdf::Walk {
        self.begun(Call::Line(true, line.text.clone()))
    }
    fn end_line(&mut self, line: &tinker_pdf::TextLine) {
        self.calls.push(Call::Line(false, line.text.clone()));
    }
    fn begin_span(&mut self, span: &tinker_pdf::TextSpan<'_>) -> tinker_pdf::Walk {
        self.begun(Call::Span(true, span_text(span.chars)))
    }
    fn end_span(&mut self, span: &tinker_pdf::TextSpan<'_>) {
        self.calls.push(Call::Span(false, span_text(span.chars)));
    }
    fn begin_char(&mut self, c: &TextChar) -> tinker_pdf::Walk {
        self.begun(Call::Char(true, c.text.clone(), c.glyph))
    }
    fn end_char(&mut self, c: &TextChar) {
        self.calls.push(Call::Char(false, c.text.clone(), c.glyph));
    }
    fn begin_vector(&mut self, vector: &tinker_pdf::VectorBlock) -> tinker_pdf::Walk {
        self.begun(Call::Vector(true, vector_bits(vector)))
    }
    fn end_vector(&mut self, vector: &tinker_pdf::VectorBlock) {
        self.calls.push(Call::Vector(false, vector_bits(vector)));
    }
}

/// A line's spans as the writers cut them: a run of characters sharing a
/// font name and a size, and, `unmerged`, drawn by one showing operator.
fn cut_spans(line: &tinker_pdf::TextLine, unmerged: bool) -> Vec<&[TextChar]> {
    let mut spans = Vec::new();
    let mut start = 0;
    for at in 1..=line.chars.len() {
        let cut = match (line.chars.get(at - 1), line.chars.get(at)) {
            (Some(a), Some(b)) => {
                a.font != b.font
                    || (a.size - b.size).abs() >= 0.0005
                    || (unmerged && a.show.is_some() && b.show.is_some() && a.show != b.show)
            }
            _ => true,
        };
        if cut {
            spans.push(&line.chars[start..at]);
            start = at;
        }
    }
    spans
}

/// The calls a walk of `pages` makes, built from each page's model as the
/// walk is stated: each page, its vector blocks standing before every text
/// block where `after` is `None` and after the block it names otherwise, each
/// block's lines, each line's spans, each span's characters, each node begun
/// and ended; `SkipChildren` to the begun call equal to `skip`, and nothing
/// at all after the one equal to `stop`.
fn expected_calls(
    pages: &[tinker_pdf::ModelPage],
    unmerged: bool,
    skip: Option<&Call>,
    stop: Option<&Call>,
) -> Vec<Call> {
    // Each node as the calls naming it and its children, in order.
    enum Node<'a> {
        Page(&'a tinker_pdf::ModelPage),
        Block(&'a tinker_pdf::TextBlock),
        Line(&'a tinker_pdf::TextLine),
        Span(&'a [TextChar]),
        Char(&'a TextChar),
        Vector(&'a tinker_pdf::VectorBlock),
    }
    fn calls<'a>(node: &Node<'a>, unmerged: bool) -> (Call, Call, Vec<Node<'a>>) {
        match node {
            Node::Page(page) => {
                // A vector block naming no text block of the page stands
                // after the last, or before every one where there is none.
                let blocks = page.text.blocks();
                let last = blocks.len().checked_sub(1);
                let standing = move |vector: &tinker_pdf::VectorBlock| match vector.after {
                    Some(after) if after >= blocks.len() => last,
                    after => after,
                };
                let at = |place: Option<usize>| {
                    page.vectors
                        .iter()
                        .filter(move |v| standing(v) == place)
                        .map(Node::Vector)
                };
                let mut children: Vec<Node<'a>> = at(None).collect();
                for (place, block) in blocks.iter().enumerate() {
                    children.push(Node::Block(block));
                    children.extend(at(Some(place)));
                }
                (
                    Call::Page(true, page.index),
                    Call::Page(false, page.index),
                    children,
                )
            }
            Node::Block(block) => (
                Call::Block(true, block_text(block)),
                Call::Block(false, block_text(block)),
                block.lines.iter().map(Node::Line).collect(),
            ),
            Node::Line(line) => (
                Call::Line(true, line.text.clone()),
                Call::Line(false, line.text.clone()),
                cut_spans(line, unmerged)
                    .into_iter()
                    .map(Node::Span)
                    .collect(),
            ),
            Node::Span(chars) => (
                Call::Span(true, span_text(chars)),
                Call::Span(false, span_text(chars)),
                chars.iter().map(Node::Char).collect(),
            ),
            Node::Char(c) => (
                Call::Char(true, c.text.clone(), c.glyph),
                Call::Char(false, c.text.clone(), c.glyph),
                Vec::new(),
            ),
            Node::Vector(vector) => (
                Call::Vector(true, vector_bits(vector)),
                Call::Vector(false, vector_bits(vector)),
                Vec::new(),
            ),
        }
    }
    // Whether the walk goes on after `node`.
    fn visit(
        node: &Node<'_>,
        unmerged: bool,
        skip: Option<&Call>,
        stop: Option<&Call>,
        out: &mut Vec<Call>,
    ) -> bool {
        let (begun, ended, children) = calls(node, unmerged);
        out.push(begun.clone());
        if stop == Some(&begun) {
            return false;
        }
        if skip != Some(&begun) {
            for child in &children {
                if !visit(child, unmerged, skip, stop, out) {
                    return false;
                }
            }
        }
        out.push(ended);
        true
    }
    let mut out = Vec::new();
    for page in pages {
        if !visit(&Node::Page(page), unmerged, skip, stop, &mut out) {
            break;
        }
    }
    out
}

/// **A walker visits every node in order** (`docs/design/structured-text.md`,
/// "The model and its walker"): on a built three-page document, a recording
/// walker's calls equal the list the test builds from each page's own model —
/// each node begun and ended, the vector blocks where `after` puts them, the
/// spans as the writers cut them, and cut at each showing operator too where
/// the model asks for unmerged spans; a `SkipChildren` answer visits none of
/// a node's children and still ends it, and a `Stop` answer ends the walk,
/// no node ended after it.
#[test]
fn a_walker_visits_every_node_in_order() {
    use tinker_pdf::{ModelOptions, TextModel};
    let doc = Document::open(three_pages()).expect("it opens");
    for unmerged in [false, true] {
        let options = ModelOptions {
            unmerged_spans: unmerged,
            ..ModelOptions::default()
        };
        let pages: Vec<tinker_pdf::ModelPage> = (0..3)
            .map(|at| doc.page(at).expect("a page").text_model(&options))
            .collect();
        let model = doc.text_model(0..3, &options);
        let walk = |model: &TextModel, skip: Option<Call>, stop: Option<Call>| {
            let mut walker = Recording {
                calls: Vec::new(),
                skip,
                stop,
            };
            model.walk(&mut walker);
            walker.calls
        };
        let all = walk(&model, None, None);
        assert_eq!(
            all,
            expected_calls(&pages, unmerged, None, None),
            "unmerged {unmerged}"
        );

        // What the walk met: each kind of node, vector blocks before every
        // block and after one, and on the third page the spans the
        // operators cut where the model asks for that.
        let first_vector = all.iter().position(|c| matches!(c, Call::Vector(true, _)));
        let first_block = all.iter().position(|c| matches!(c, Call::Block(true, _)));
        assert!(
            first_vector < first_block,
            "a rule painted first stands first"
        );
        let spans: Vec<&Call> = all
            .iter()
            .filter(|c| matches!(c, Call::Span(true, text) if text.contains("Two") || text.contains("shows")))
            .collect();
        assert_eq!(spans.len(), if unmerged { 2 } else { 1 }, "{spans:?}");
        assert!(all.contains(&Call::Span(true, "bold".to_string())));

        // SkipChildren on the first page's paragraph, and Stop at the second
        // page's first character.
        let skip = Call::Block(true, "One line\nand another".to_string());
        let stop = all
            .iter()
            .skip_while(|c| **c != Call::Page(true, 1))
            .find(|c| matches!(c, Call::Char(true, ..)))
            .cloned()
            .expect("the second page has a character");
        let skipped = walk(&model, Some(skip.clone()), None);
        assert_eq!(skipped, expected_calls(&pages, unmerged, Some(&skip), None));
        assert!(skipped.contains(&Call::Block(false, "One line\nand another".to_string())));
        assert!(!skipped.contains(&Call::Line(true, "One line".to_string())));
        let stopped = walk(&model, None, Some(stop.clone()));
        assert_eq!(stopped, expected_calls(&pages, unmerged, None, Some(&stop)));
        assert_eq!(stopped.last(), Some(&stop), "no call after a stop");
        assert!(!stopped.contains(&Call::Page(false, 1)));

        // A model a caller builds may name a text block a page does not
        // have: its vector block stands after the last, and on a page with
        // no text block, before every one, as one naming none does.
        let mut built = model.clone();
        built.pages[2].vectors[0].after = Some(99);
        let mut blank = built.pages[2].clone();
        blank.text = tinker_pdf::TextPage::default();
        blank.index = 3;
        built.pages.push(blank);
        let mut own = pages.clone();
        own[2].vectors[0].after = Some(99);
        own.push(built.pages[3].clone());
        let walked = walk(&built, None, None);
        assert_eq!(walked, expected_calls(&own, unmerged, None, None));
        assert_eq!(
            walked
                .iter()
                .filter(|c| matches!(c, Call::Vector(true, _)))
                .count(),
            own.iter().map(|page| page.vectors.len()).sum::<usize>(),
            "every vector block is visited"
        );
    }
}

/// **A range of pages is one value**: the model of pages two and three of
/// three is those two pages, each equal to its own page's model; a range
/// reaching past the last page is cut to it, and one past it holds none.
#[test]
fn a_range_of_pages_is_one_value() {
    use tinker_pdf::{ModelOptions, TextOptions};
    let doc = Document::open(three_pages()).expect("it opens");
    let options = ModelOptions {
        text: TextOptions {
            insert_spaces: true,
            ..TextOptions::default()
        },
        unmerged_spans: true,
    };
    let model = doc.text_model(1..3, &options);
    assert_eq!(model.options, options);
    assert_eq!(model.pages.len(), 2);
    for (found, at) in model.pages.iter().zip(1..3) {
        let own = doc.page(at).expect("a page").text_model(&options);
        assert_eq!(found.index, at);
        assert_eq!(found.index, own.index);
        assert_eq!(found.frame, own.frame);
        assert_eq!(
            format!("{:?}", found.text.blocks()),
            format!("{:?}", own.text.blocks())
        );
        assert_eq!(found.text.warnings, own.text.warnings);
        assert_eq!(found.vectors, own.vectors);
        assert_eq!(found.warnings, own.warnings);
    }
    let cut = doc.text_model(1..u32::MAX, &options);
    assert_eq!(
        cut.pages.iter().map(|p| p.index).collect::<Vec<_>>(),
        [1, 2]
    );
    assert!(doc.text_model(3..9, &options).pages.is_empty());
}
