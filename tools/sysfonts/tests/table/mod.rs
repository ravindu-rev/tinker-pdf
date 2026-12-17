//! The mapping policy's table (FT-13.3, `docs/design/system-fonts.md`, "The
//! policy"), which `policy_table.rs` resolves against the faces as values
//! and `provider.rs` against the same faces written out as font files under
//! a root.
//!
//! The faces are values exactly as `tinker_pdf::describe_faces` hands them
//! back about a machine's installed fonts — each has an `OS/2`, so a face
//! that classifies nothing has zeros for its PANOSE, family class and ranges,
//! and characters it draws in adjacent runs are one range. Each row names its
//! face by its full name, and the rows cover every rule: subset-prefixed,
//! `,Bold` and `-BoldMT` names and the style within a family, and a face
//! that draws nothing; PANOSE-only and flags-only matches, and a PANOSE that
//! classifies nothing; symbolic fonts; each registry collection's CJK
//! defaults and its code pages; a composite font that names no collection;
//! each script chain and the emoji chain, an alphabet's chain passed over
//! for a request that states its style, and a text face taken before an
//! ornamental, script or symbol one for characters no chain draws; and
//! requests no step answers.

use tinker_pdf::{CharacterCollection, FaceDescription};
use tinker_pdf_sysfonts::Query;

/// Latin, Greek and Cyrillic.
const LATIN: &[(char, char)] = &[(' ', '~'), ('\u{A0}', '\u{24F}'), ('\u{370}', '\u{4FF}')];

/// A face of `family`, its subfamily `subfamily` and its PostScript name
/// `postscript`, at `weight`, sloped or not, its full name the family and
/// the subfamily, `Regular` left out. Its `OS/2` classifies nothing and
/// names no range: its PANOSE, family class and ranges are zeros, as such a
/// face's table holds them.
fn face(
    family: &str,
    subfamily: &str,
    postscript: &str,
    weight: u16,
    italic: bool,
) -> FaceDescription {
    let full = if subfamily == "Regular" {
        family.to_string()
    } else {
        format!("{family} {subfamily}")
    };
    FaceDescription {
        family: Some(family.to_string()),
        subfamily: Some(subfamily.to_string()),
        full_name: Some(full),
        postscript_name: Some(postscript.to_string()),
        weight_class: Some(weight),
        italic: Some(italic),
        fixed_pitch: Some(false),
        panose: Some([0; 10]),
        family_class: Some(0),
        code_page_ranges: Some([0, 0]),
        unicode_ranges: Some([0; 4]),
        ..FaceDescription::default()
    }
}

/// A regular face of `family` drawing `drawn`.
fn drawing(family: &str, drawn: &[(char, char)]) -> FaceDescription {
    FaceDescription {
        drawn: drawn.to_vec(),
        ..face(family, "Regular", &family.replace(' ', ""), 400, false)
    }
}

/// `face` with a PANOSE classification and a family class.
fn classed(face: FaceDescription, panose: [u8; 10], class: u16) -> FaceDescription {
    FaceDescription {
        panose: Some(panose),
        family_class: Some(class),
        ..face
    }
}

/// `face` with `ulCodePageRange1` bit `bit` set, drawing the CJK
/// characters: punctuation, kana, the unified ideographs and Hangul.
fn cjk(face: FaceDescription, bit: u32) -> FaceDescription {
    FaceDescription {
        code_page_ranges: Some([1 << bit, 0]),
        drawn: vec![
            ('\u{3000}', '\u{30FF}'),
            ('\u{4E00}', '\u{9FFF}'),
            ('\u{AC00}', '\u{D7A3}'),
        ],
        ..face
    }
}

/// The faces every row is resolved against, in the order a provider hands
/// them over.
pub fn faces() -> Vec<FaceDescription> {
    let latin = |face: FaceDescription| FaceDescription {
        drawn: LATIN.to_vec(),
        ..face
    };
    let arial = [2, 11, 6, 4, 2, 2, 2, 2, 2, 4];
    let arial_bold = [2, 11, 7, 4, 2, 2, 2, 2, 2, 4];
    let times = [2, 2, 6, 3, 5, 4, 5, 2, 3, 4];
    let times_bold = [2, 2, 8, 3, 7, 5, 5, 2, 3, 4];
    vec![
        classed(
            latin(face("Arial", "Regular", "ArialMT", 400, false)),
            arial,
            0x0805,
        ),
        classed(
            latin(face("Arial", "Bold", "Arial-BoldMT", 700, false)),
            arial_bold,
            0x0805,
        ),
        classed(
            latin(face("Arial", "Italic", "Arial-ItalicMT", 400, true)),
            arial,
            0x0805,
        ),
        classed(
            latin(face(
                "Arial",
                "Bold Italic",
                "Arial-BoldItalicMT",
                700,
                true,
            )),
            arial_bold,
            0x0805,
        ),
        classed(
            latin(face(
                "Times New Roman",
                "Regular",
                "TimesNewRomanPSMT",
                400,
                false,
            )),
            times,
            0x0105,
        ),
        classed(
            latin(face(
                "Times New Roman",
                "Bold",
                "TimesNewRomanPS-BoldMT",
                700,
                false,
            )),
            times_bold,
            0x0105,
        ),
        classed(
            FaceDescription {
                fixed_pitch: Some(true),
                ..latin(face("Courier New", "Regular", "CourierNewPSMT", 400, false))
            },
            [2, 7, 3, 9, 2, 2, 5, 2, 4, 4],
            0x0205,
        ),
        classed(
            FaceDescription {
                drawn: vec![
                    (' ', '~'),
                    ('\u{A0}', '\u{24F}'),
                    ('\u{370}', '\u{4FF}'),
                    ('\u{530}', '\u{6FF}'),
                    ('\u{10A0}', '\u{10FF}'),
                    ('\u{2700}', '\u{27BF}'),
                ],
                full_name: Some("DejaVu Sans".to_string()),
                ..face("DejaVu Sans", "Book", "DejaVuSans", 400, false)
            },
            [2, 11, 6, 3, 3, 8, 4, 2, 2, 4],
            0,
        ),
        classed(
            drawing("Wingdings", &[('\u{F020}', '\u{F0FF}')]),
            [5, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            0x0C00,
        ),
        classed(
            latin(face("Zapfino", "Regular", "Zapfino", 400, false)),
            [3, 3, 5, 2, 2, 2, 2, 2, 2, 2],
            0x0A00,
        ),
        classed(
            drawing(
                "Segoe UI",
                &[
                    (' ', '~'),
                    ('\u{A0}', '\u{24F}'),
                    ('\u{370}', '\u{4FF}'),
                    ('\u{530}', '\u{6FF}'),
                    ('\u{10A0}', '\u{10FF}'),
                ],
            ),
            [2, 11, 5, 2, 4, 2, 4, 2, 2, 3],
            0x0806,
        ),
        drawing(
            "Segoe UI Emoji",
            &[('\u{2764}', '\u{2764}'), ('\u{1F600}', '\u{1F64F}')],
        ),
        // A colour face with no outlines: it draws nothing here.
        drawing("Noto Color Emoji", &[]),
        cjk(
            face(
                "Noto Sans CJK JP",
                "Regular",
                "NotoSansCJKjp-Regular",
                400,
                false,
            ),
            17,
        ),
        cjk(face("MS Mincho", "Regular", "MS-Mincho", 400, false), 17),
        cjk(
            face("Yu Gothic", "Regular", "YuGothic-Regular", 400, false),
            17,
        ),
        cjk(
            face("Microsoft YaHei", "Regular", "MicrosoftYaHei", 400, false),
            18,
        ),
        cjk(face("SimSun", "Regular", "SimSun", 400, false), 18),
        classed(
            cjk(
                face(
                    "Microsoft JhengHei",
                    "Regular",
                    "MicrosoftJhengHeiRegular",
                    400,
                    false,
                ),
                20,
            ),
            [0; 10],
            0x0800,
        ),
        // A Traditional Chinese face of no default family, light and
        // classed serif: what a CNS1 serif request takes by its code pages.
        classed(
            cjk(face("Ming Light", "Regular", "MingLight", 300, false), 20),
            [0; 10],
            0x0105,
        ),
        cjk(
            face(
                "Malgun Gothic",
                "Regular",
                "MalgunGothicRegular",
                400,
                false,
            ),
            19,
        ),
        cjk(face("Batang", "Regular", "Batang", 400, false), 19),
        drawing("Noto Naskh Arabic", &[('\u{600}', '\u{6FF}')]),
        drawing("Noto Sans Hebrew", &[('\u{590}', '\u{5FF}')]),
        drawing("MV Boli", &[('\u{780}', '\u{7BF}')]),
        drawing("Noto Sans Devanagari", &[('\u{900}', '\u{97F}')]),
        // Every Brahmic script of India and Sri Lanka, Tamil short of its
        // signs past U+0BEF.
        drawing(
            "Nirmala UI",
            &[('\u{900}', '\u{BEF}'), ('\u{C00}', '\u{DFF}')],
        ),
        drawing("Lohit Tamil", &[('\u{B80}', '\u{BFF}')]),
        drawing("Noto Sans Thai", &[('\u{E00}', '\u{E7F}')]),
        drawing(
            "Leelawadee UI",
            &[('\u{E00}', '\u{EFF}'), ('\u{1780}', '\u{17FF}')],
        ),
        drawing("Microsoft Himalaya", &[('\u{F00}', '\u{FFF}')]),
        drawing("Myanmar Text", &[('\u{1000}', '\u{109F}')]),
        drawing("Ebrima", &[('\u{1200}', '\u{139F}')]),
        drawing("Gadugi", &[('\u{13A0}', '\u{13FF}')]),
        drawing(
            "Sylfaen",
            &[('\u{530}', '\u{58F}'), ('\u{10A0}', '\u{10FF}')],
        ),
    ]
}

/// A request named `name` with nothing else said.
fn named(name: &str) -> Query {
    Query {
        name: name.to_string(),
        ..Query::default()
    }
}

/// A composite request in `Adobe-ordering`, its serif flag `serif`.
fn collection(ordering: &str, serif: bool) -> Query {
    Query {
        name: "Unknown".to_string(),
        serif,
        collection: Some(CharacterCollection {
            registry: "Adobe".to_string(),
            ordering: ordering.to_string(),
            supplement: Some(0),
        }),
        ..Query::default()
    }
}

/// A request of an unknown name whose text is in `script` and names `c`.
fn script(code: &[u8; 4], c: char) -> Query {
    Query {
        name: "UnknownFace".to_string(),
        scripts: vec![*code],
        characters: vec![c],
        ..Query::default()
    }
}

/// The table: each row's name, its request, and the full name of the face it
/// is to be drawn with, or `None`.
pub fn rows() -> Vec<(&'static str, Query, Option<&'static str>)> {
    let bold = |query: Query| Query {
        bold: true,
        ..query
    };
    let italic = |query: Query| Query {
        italic: true,
        ..query
    };
    let serif = |query: Query| Query {
        serif: true,
        ..query
    };
    let fixed = |query: Query| Query {
        fixed_pitch: true,
        ..query
    };
    let symbolic = |query: Query| Query {
        symbolic: true,
        ..query
    };
    let panose = |query: Query, digits: [u8; 10]| Query {
        panose: Some(digits),
        ..query
    };
    let characters = |query: Query, text: &str| Query {
        characters: text.chars().collect(),
        ..query
    };
    let emoji = |text: &str| Query {
        name: "UnknownFace".to_string(),
        emoji: true,
        characters: text.chars().collect(),
        ..Query::default()
    };
    let identity = Query {
        collection: Some(CharacterCollection {
            registry: "Adobe".to_string(),
            ordering: "Identity".to_string(),
            supplement: Some(0),
        }),
        ..named("UnknownFace")
    };
    // A composite font whose descendant names no collection.
    let composite = Query {
        composite: true,
        ..named("UnknownFace")
    };

    vec![
        // The family the name names, and the style within it.
        (
            "a subset prefix and -BoldMT",
            named("ABCDEF+Arial-BoldMT"),
            Some("Arial Bold"),
        ),
        (
            "a style after a comma",
            named("Arial,Bold"),
            Some("Arial Bold"),
        ),
        (
            "bold italic after a comma",
            named("Arial,BoldItalic"),
            Some("Arial Bold Italic"),
        ),
        (
            "italic after a comma",
            named("Arial,Italic"),
            Some("Arial Italic"),
        ),
        (
            "-BoldItalicMT",
            named("Arial-BoldItalicMT"),
            Some("Arial Bold Italic"),
        ),
        (
            "the flags where the name says none",
            bold(named("ArialMT")),
            Some("Arial Bold"),
        ),
        (
            "the italic flag",
            italic(named("ArialMT")),
            Some("Arial Italic"),
        ),
        (
            "the name over the flags",
            bold(named("Arial-Regular")),
            Some("Arial"),
        ),
        ("PSMT", named("TimesNewRomanPSMT"), Some("Times New Roman")),
        (
            "PS before the hyphen",
            named("TimesNewRomanPS-BoldMT"),
            Some("Times New Roman Bold"),
        ),
        (
            "a comma style on a run-together name",
            named("TimesNewRoman,Bold"),
            Some("Times New Roman Bold"),
        ),
        (
            "no face of the slope: the family's regular",
            named("TimesNewRomanPS-ItalicMT"),
            Some("Times New Roman"),
        ),
        (
            "nor bold italic",
            named("TimesNewRomanPS-BoldItalicMT"),
            Some("Times New Roman"),
        ),
        (
            "the nearest weight of the slope",
            named("Arial-Black"),
            Some("Arial Bold"),
        ),
        ("lighter than any", named("Arial-Light"), Some("Arial")),
        (
            "a name with spaces",
            named("Courier New"),
            Some("Courier New"),
        ),
        (
            "a PostScript name",
            named("CourierNewPSMT"),
            Some("Courier New"),
        ),
        (
            "a part after a hyphen that is no style",
            named("MS-Mincho"),
            Some("MS Mincho"),
        ),
        (
            "a face that draws nothing, even by its name: the likest",
            named("Noto Color Emoji"),
            Some("Arial"),
        ),
        // PANOSE, where the name names nothing here.
        (
            "a sans PANOSE",
            panose(named("FooSans"), [2, 11, 6, 4, 2, 2, 2, 2, 2, 4]),
            Some("Arial"),
        ),
        (
            "a serif PANOSE",
            panose(named("FooSerif"), [2, 2, 6, 3, 5, 4, 5, 2, 3, 4]),
            Some("Times New Roman"),
        ),
        (
            "a bold serif PANOSE",
            bold(panose(named("FooSerif"), [2, 2, 8, 3, 7, 5, 5, 2, 3, 4])),
            Some("Times New Roman Bold"),
        ),
        (
            "a monospaced PANOSE",
            fixed(panose(named("FooMono"), [2, 7, 3, 9, 2, 2, 5, 2, 4, 4])),
            Some("Courier New"),
        ),
        (
            "a script face's PANOSE: likeness passes over script faces",
            panose(named("FooScript"), [3, 3, 5, 2, 2, 2, 2, 2, 2, 2]),
            Some("Segoe UI"),
        ),
        (
            "which its name takes",
            panose(named("Zapfino"), [3, 3, 5, 2, 2, 2, 2, 2, 2, 2]),
            Some("Zapfino"),
        ),
        (
            "a PANOSE that classifies nothing: the serif flag",
            serif(panose(named("FooSerif"), [0; 10])),
            Some("Times New Roman"),
        ),
        // The family class against the serif flag, where there is no PANOSE.
        (
            "the serif flag alone",
            serif(named("FooSerif")),
            Some("Times New Roman"),
        ),
        ("sans serif alone", named("FooSans"), Some("Arial")),
        (
            "fixed pitch among serifs",
            fixed(serif(named("FooMono"))),
            Some("Courier New"),
        ),
        // Symbolic fonts: the name or nothing.
        (
            "a symbolic font by its name",
            symbolic(named("Wingdings")),
            Some("Wingdings"),
        ),
        (
            "a symbolic font of no face",
            symbolic(named("UnknownDingbats")),
            None,
        ),
        // Each collection's CJK defaults, and its code pages.
        (
            "Japan1 sans serif",
            collection("Japan1", false),
            Some("Noto Sans CJK JP"),
        ),
        (
            "Japan1 serif, the fifth default",
            collection("Japan1", true),
            Some("MS Mincho"),
        ),
        (
            "GB1 sans serif",
            collection("GB1", false),
            Some("Microsoft YaHei"),
        ),
        ("GB1 serif", collection("GB1", true), Some("SimSun")),
        (
            "CNS1 sans serif",
            collection("CNS1", false),
            Some("Microsoft JhengHei"),
        ),
        (
            "CNS1 serif, by its code pages",
            collection("CNS1", true),
            Some("Ming Light"),
        ),
        (
            "Korea1 sans serif",
            collection("Korea1", false),
            Some("Malgun Gothic"),
        ),
        ("Korea1 serif", collection("Korea1", true), Some("Batang")),
        ("KR", collection("KR", false), Some("Malgun Gothic")),
        (
            "a collection's own family by its name",
            Query {
                name: "MS-Mincho".to_string(),
                ..collection("Japan1", false)
            },
            Some("MS Mincho"),
        ),
        (
            "a named face of another region is passed over",
            Query {
                name: "MS-Mincho".to_string(),
                ..collection("GB1", false)
            },
            Some("Microsoft YaHei"),
        ),
        (
            "a named face of no region is passed over",
            Query {
                name: "Arial".to_string(),
                ..collection("Japan1", false)
            },
            Some("Noto Sans CJK JP"),
        ),
        ("Identity with no characters named", identity.clone(), None),
        (
            "Identity with its characters named",
            Query {
                scripts: vec![*b"Arab"],
                ..characters(identity.clone(), "ب")
            },
            Some("Noto Naskh Arabic"),
        ),
        (
            "Identity naming a character no face draws",
            characters(identity, "\u{10FFFD}"),
            None,
        ),
        (
            "a composite font of no collection with no characters named",
            composite.clone(),
            None,
        ),
        (
            "a composite font of no collection with its characters named",
            Query {
                scripts: vec![*b"Arab"],
                ..characters(composite.clone(), "ب")
            },
            Some("Noto Naskh Arabic"),
        ),
        (
            "a symbolic composite font is read by its characters too",
            Query {
                scripts: vec![*b"Hebr"],
                ..symbolic(characters(composite, "א"))
            },
            Some("Noto Sans Hebrew"),
        ),
        // Each script chain.
        ("Latin", script(b"Latn", 'A'), Some("Segoe UI")),
        ("Greek", script(b"Grek", 'Ω'), Some("Segoe UI")),
        ("Cyrillic", script(b"Cyrl", 'Ж'), Some("Segoe UI")),
        ("Armenian", script(b"Armn", 'Ա'), Some("Sylfaen")),
        ("Georgian", script(b"Geor", 'ა'), Some("Sylfaen")),
        ("Hebrew", script(b"Hebr", 'א'), Some("Noto Sans Hebrew")),
        ("Arabic", script(b"Arab", 'ب'), Some("Noto Naskh Arabic")),
        ("Thaana", script(b"Thaa", '\u{780}'), Some("MV Boli")),
        (
            "Devanagari",
            script(b"Deva", 'क'),
            Some("Noto Sans Devanagari"),
        ),
        ("Bengali", script(b"Beng", '\u{995}'), Some("Nirmala UI")),
        ("Gurmukhi", script(b"Guru", '\u{A15}'), Some("Nirmala UI")),
        ("Gujarati", script(b"Gujr", '\u{A95}'), Some("Nirmala UI")),
        ("Oriya", script(b"Orya", '\u{B15}'), Some("Nirmala UI")),
        ("Tamil", script(b"Taml", '\u{B95}'), Some("Nirmala UI")),
        (
            "a Tamil sign the earlier face lacks",
            script(b"Taml", '\u{BFA}'),
            Some("Lohit Tamil"),
        ),
        ("Telugu", script(b"Telu", '\u{C15}'), Some("Nirmala UI")),
        ("Kannada", script(b"Knda", '\u{C95}'), Some("Nirmala UI")),
        ("Malayalam", script(b"Mlym", '\u{D15}'), Some("Nirmala UI")),
        ("Sinhala", script(b"Sinh", '\u{D9A}'), Some("Nirmala UI")),
        ("Thai", script(b"Thai", '\u{E01}'), Some("Noto Sans Thai")),
        ("Lao", script(b"Laoo", '\u{E81}'), Some("Leelawadee UI")),
        (
            "Tibetan",
            script(b"Tibt", '\u{F40}'),
            Some("Microsoft Himalaya"),
        ),
        ("Myanmar", script(b"Mymr", '\u{1000}'), Some("Myanmar Text")),
        ("Khmer", script(b"Khmr", '\u{1780}'), Some("Leelawadee UI")),
        ("Ethiopic", script(b"Ethi", '\u{1200}'), Some("Ebrima")),
        ("Cherokee", script(b"Cher", '\u{13A0}'), Some("Gadugi")),
        ("Hangul", script(b"Hang", '한'), Some("Malgun Gothic")),
        ("Hiragana", script(b"Hira", 'あ'), Some("Noto Sans CJK JP")),
        ("Katakana", script(b"Kana", 'ア'), Some("Noto Sans CJK JP")),
        ("Han", script(b"Hani", '中'), Some("Microsoft YaHei")),
        (
            "a name whose face draws none of the text",
            Query {
                scripts: vec![*b"Arab"],
                ..characters(named("Arial"), "ب")
            },
            Some("Noto Naskh Arabic"),
        ),
        (
            "characters no chain names",
            characters(named("UnknownFace"), "\u{1200}"),
            Some("Ebrima"),
        ),
        // An alphabet's chain, for a request that states its style: the
        // style chooses among the faces that draw the text.
        (
            "Latin text of a serif face: likeness, not the chain",
            serif(script(b"Latn", 'A')),
            Some("Times New Roman"),
        ),
        (
            "Latin text of a fixed-pitch serif face",
            fixed(serif(script(b"Latn", 'A'))),
            Some("Courier New"),
        ),
        (
            "Latin text with a PANOSE that classifies",
            panose(script(b"Latn", 'A'), [2, 2, 6, 3, 5, 4, 5, 2, 3, 4]),
            Some("Times New Roman"),
        ),
        (
            "Latin text with a PANOSE that classifies nothing: the chain",
            panose(script(b"Latn", 'A'), [0; 10]),
            Some("Segoe UI"),
        ),
        (
            "Greek text of a serif face",
            serif(script(b"Grek", 'Ω')),
            Some("Times New Roman"),
        ),
        (
            "Cyrillic text of a serif face",
            serif(script(b"Cyrl", 'Ж')),
            Some("Times New Roman"),
        ),
        (
            "Arabic text of a serif face: its chain all the same",
            serif(script(b"Arab", 'ب')),
            Some("Noto Naskh Arabic"),
        ),
        // Characters no chain draws: a text face before an ornamental,
        // script or symbol one.
        (
            "a script face's PANOSE, its text named: the likest text face",
            characters(
                panose(named("FooScript"), [3, 3, 5, 2, 2, 2, 2, 2, 2, 2]),
                "A",
            ),
            Some("Segoe UI"),
        ),
        (
            "a character only a symbol face draws",
            characters(named("UnknownFace"), "\u{F041}"),
            Some("Wingdings"),
        ),
        // The emoji chain.
        ("an emoji", emoji("😀"), Some("Segoe UI Emoji")),
        (
            "a dingbat the emoji face draws",
            emoji("❤"),
            Some("Segoe UI Emoji"),
        ),
        (
            "one only the chain's last face draws",
            emoji("\u{2713}"),
            Some("DejaVu Sans"),
        ),
    ]
}
