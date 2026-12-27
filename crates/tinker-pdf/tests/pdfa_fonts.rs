//! One fixture per font rule, each built at the edge of its clause, and each
//! with the near-miss twin that must **not** fire (milestone 5 of
//! `docs/design/pdfa.md`).
//!
//! The discipline is `pdfa_syntax.rs`'s: every test starts from [`conforming`]
//! — a document this build finds nothing wrong with, which draws text with an
//! embedded TrueType font — makes exactly one change, and asserts exactly one
//! finding of exactly one kind. [`the_baseline_is_clean`] fails first when the
//! baseline itself grows a finding, which is what keeps the single-finding
//! assertions honest rather than accidental.
//!
//! # The one test here that is not about a clause
//!
//! [`a_font_drawn_only_at_rendering_mode_three_is_not_used_for_rendering`] is
//! about the qualifier every clause in ISO 19005 6.3 opens with. It is the
//! test that would have caught the first version of this rule group, which
//! judged every font dictionary in the file and reported twelve conforming
//! corpus files for carrying a `/Helvetica` nobody draws with.

use tinker_pdf::{Document, FindingKind, PdfACoverage};

// A face with real `cmap`, `glyf` and `hmtx` tables, for the width rule,
// which has to reach a glyph through the program's own mapping: the font
// builder of the EPUB fixtures, and nothing that builds or opens a book.
#[allow(dead_code, reason = "the font builder alone is read here")]
#[path = "epub_support/typeface.rs"]
mod typeface;

// ---- building a document at the edge of a clause --------------------------

/// A real `sfnt` header: the version tag, one table, and a directory entry.
///
/// Twenty-eight bytes, and every one of them load-bearing —
/// `tinker_pdf_font::Sfnt::parse` reads the tag, the table count and the
/// directory before it answers, so filler would be refused at the first byte
/// and the "the program parses" half of the embedding rule would be testing
/// nothing.
const SFNT: &[u8] = &[
    0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x10, 0x00, 0x03, 0x00, 0x04, b'h', b'e', b'a', b'd',
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1C, 0x00, 0x00, 0x00, 0x36,
];

/// The XMP packet claiming `part` and `level`.
fn packet(part: &str, level: Option<&str>) -> String {
    let conformance = match level {
        Some(letter) => format!(r#" pdfaid:conformance="{letter}""#),
        None => String::new(),
    };
    let revision = if part == "4" {
        r#" pdfaid:rev="2020""#
    } else {
        ""
    };
    format!(
        r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF
 xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description rdf:about="" xmlns:pdfaid="http://www.aiim.org/pdfa/ns/id/"
 pdfaid:part="{part}"{conformance}{revision}/></rdf:RDF></x:xmpmeta><?xpacket end="w"?>"#
    )
}

/// A document under construction, with every piece a font rule looks at
/// exposed.
struct Fixture {
    part: String,
    level: Option<String>,
    /// The page's `/Resources`, as written.
    resources: String,
    /// More pages, each the number it has and its `/Resources`, with the first
    /// one's content.
    pages: Vec<(u32, String)>,
    /// The page's content stream.
    content: String,
    /// The font dictionary, object 5, without its enclosing `<< >>`.
    font: String,
    /// The font descriptor, object 6, without its enclosing `<< >>`. Empty
    /// means the font has none, which is what a standard-14 font looks like.
    descriptor: String,
    /// The embedded program, object 7: its dictionary entries and its bytes.
    program: Option<(String, Vec<u8>)>,
    /// Objects 8 and up, for fixtures that need one.
    extra: Vec<(u32, Vec<u8>)>,
}

impl Fixture {
    /// A document this build finds nothing wrong with, claiming `part`/`level`.
    ///
    /// One page, one non-symbolic TrueType font with `/WinAnsiEncoding`, an
    /// embedded program that parses, and a content stream that draws one
    /// character with it at a visible rendering mode. Everything below is this
    /// document plus one defect.
    fn new(part: &str, level: Option<&str>) -> Fixture {
        Fixture {
            part: part.to_string(),
            level: level.map(str::to_string),
            resources: "<< /Font << /F1 5 0 R >> >>".to_string(),
            pages: Vec::new(),
            content: "BT /F1 12 Tf 10 10 Td (A) Tj ET".to_string(),
            font: "/Type /Font /Subtype /TrueType /BaseFont /ABCDEF+Acme \
                   /Encoding /WinAnsiEncoding /FirstChar 65 /LastChar 65 \
                   /Widths [500] /FontDescriptor 6 0 R"
                .to_string(),
            descriptor: "/Type /FontDescriptor /FontName /ABCDEF+Acme /Flags 32 \
                         /FontBBox [0 0 1000 1000] /ItalicAngle 0 /Ascent 800 \
                         /Descent -200 /CapHeight 700 /StemV 80 /FontFile2 7 0 R"
                .to_string(),
            program: Some((String::new(), SFNT.to_vec())),
            extra: Vec::new(),
        }
    }

    fn build(&self) -> Vec<u8> {
        let packet = packet(&self.part, self.level.as_deref());
        let page = |resources: &str| {
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] \
                 /Resources {resources} /Contents 9 0 R >>"
            )
            .into_bytes()
        };
        let more: String = self
            .pages
            .iter()
            .map(|(number, _)| format!(" {number} 0 R"))
            .collect();
        let count = 1 + self.pages.len();
        let mut objects: Vec<(u32, Vec<u8>)> = vec![
            (
                1,
                b"<< /Type /Catalog /Pages 2 0 R /Metadata 4 0 R >>".to_vec(),
            ),
            (
                2,
                format!("<< /Type /Pages /Kids [3 0 R{more}] /Count {count} >>").into_bytes(),
            ),
            (3, page(&self.resources)),
            (
                4,
                stream("/Type /Metadata /Subtype /XML", packet.as_bytes()),
            ),
            (9, stream("", self.content.as_bytes())),
        ];
        if !self.font.is_empty() {
            objects.push((5, format!("<< {} >>", self.font).into_bytes()));
        }
        if !self.descriptor.is_empty() {
            objects.push((6, format!("<< {} >>", self.descriptor).into_bytes()));
        }
        if let Some((entries, bytes)) = &self.program {
            objects.push((7, stream(entries, bytes)));
        }
        for (number, resources) in &self.pages {
            objects.push((*number, page(resources)));
        }
        objects.extend(self.extra.iter().cloned());
        objects.sort_by_key(|(num, _)| *num);

        let highest = objects.iter().map(|(n, _)| *n).max().unwrap_or(0) as usize;
        let header: &[u8] = if self.part == "4" {
            b"%PDF-2.0\n%\xE2\xE3\xCF\xD3\n"
        } else {
            b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n"
        };
        let mut out = header.to_vec();
        let mut offsets = vec![0u64; highest + 1];
        for (num, body) in &objects {
            offsets[*num as usize] = out.len() as u64;
            out.extend_from_slice(format!("{num} 0 obj\n").as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref_at = out.len() as u64;
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", highest + 1).as_bytes());
        // 7.5.4: an object number the file does not define is a **free**
        // entry, not an in-use one pointing at offset zero. Writing `n` for
        // a gap names the file header as an object header, which the strict
        // structural validator reports as `ObjectHeaderAbsent` -- and it was
        // right: these fixtures number their objects sparsely, so every one
        // of them carried two such entries until the PDF/A group learned to
        // ask it.
        for entry in offsets.iter().skip(1) {
            if *entry == 0 {
                out.extend_from_slice(b"0000000000 65535 f \n");
            } else {
                out.extend_from_slice(format!("{entry:010} 00000 n \n").as_bytes());
            }
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R /ID [<0102030405060708090A0B0C0D0E0F10> \
                 <0102030405060708090A0B0C0D0E0F10>] >>\nstartxref\n{xref_at}\n%%EOF\n",
                highest + 1
            )
            .as_bytes(),
        );
        out
    }

    /// Every finding a full validation of this fixture reports.
    fn findings(&self) -> Vec<FindingKind> {
        Document::open(self.build())
            .expect("the fixture opens")
            .validate_pdfa()
            .findings
            .into_iter()
            .map(|finding| finding.kind)
            .collect()
    }

    /// The one finding this fixture is built to produce.
    #[track_caller]
    fn one_finding(&self) -> FindingKind {
        let findings = self.findings();
        assert_eq!(
            findings.len(),
            1,
            "expected exactly one finding, got {findings:#?}"
        );
        findings.into_iter().next().expect("one")
    }
}

/// A stream object: `entries` inside the dictionary, `data` after it.
fn stream(entries: &str, data: &[u8]) -> Vec<u8> {
    let mut body = format!("<< {} /Length {} >>\nstream\n", entries, data.len()).into_bytes();
    body.extend_from_slice(data);
    body.extend_from_slice(b"\nendstream");
    body
}

/// A conforming part 2 level B document.
fn conforming() -> Fixture {
    Fixture::new("2", Some("B"))
}

// ---- the baseline ---------------------------------------------------------

/// Without this, every `one_finding` below could be passing by accident.
#[test]
fn the_baseline_is_clean() {
    assert_eq!(
        conforming().findings(),
        Vec::<FindingKind>::new(),
        "the fixture every other test mutates must itself be clean"
    );
    for (part, level) in [
        ("1", Some("B")),
        ("2", Some("U")),
        ("3", Some("B")),
        ("4", None),
    ] {
        assert_eq!(
            Fixture::new(part, level).findings(),
            Vec::<FindingKind>::new(),
            "clean baseline for part {part}"
        );
    }
}

/// And the group says it ran, which is the half of the answer that stops an
/// empty finding list being read as conformance.
#[test]
fn the_verdict_names_the_font_group_as_having_run() {
    let document = Document::open(conforming().build()).expect("opens");
    assert!(document.validate_pdfa().coverage.fonts);
    assert!(
        !document
            .validate_pdfa_with(PdfACoverage::SYNTAX)
            .coverage
            .fonts
    );
}

// ---- "used for rendering", which is every clause's own qualifier ----------

/// ISO 19005-1 6.3.4 constrains fonts **used for rendering**, and 9.3.6's
/// rendering mode 3 paints nothing.
///
/// This is the fixture the corpus wrote for us: `6-2-10-4-1-t01-pass-a.pdf`
/// carries an unembedded Type 1 font and is annotated `pass`, and its own
/// title says why — *"the text rendering mode is 3"*. The near-miss twin is
/// the same document with the `3 Tr` removed, and it must fire.
#[test]
fn a_font_drawn_only_at_rendering_mode_three_is_not_used_for_rendering() {
    let mut invisible = conforming();
    invisible.descriptor = String::new();
    invisible.program = None;
    invisible.font = "/Type /Font /Subtype /Type1 /BaseFont /Helvetica".to_string();
    invisible.content = "BT 3 Tr /F1 12 Tf 10 10 Td (A) Tj ET".to_string();
    assert_eq!(
        invisible.findings(),
        Vec::<FindingKind>::new(),
        "a font whose glyphs are never painted is not used for rendering"
    );

    let mut visible = invisible;
    visible.content = "BT /F1 12 Tf 10 10 Td (A) Tj ET".to_string();
    assert_eq!(
        visible.one_finding(),
        FindingKind::FontNotEmbedded {
            subtype: "Type1".to_string()
        }
    );
}

/// `q` and `Q` restore the rendering mode, so a font drawn after a `Q` that
/// popped a `3 Tr` **is** used for rendering.
///
/// The twin is the same stream without the `Q`, where the mode is still 3 when
/// the text is shown. Two streams differing by one byte, opposite verdicts.
#[test]
fn the_rendering_mode_is_restored_by_q_like_the_rest_of_the_graphics_state() {
    let mut base = conforming();
    base.descriptor = String::new();
    base.program = None;
    base.font = "/Type /Font /Subtype /Type1 /BaseFont /Helvetica".to_string();

    let mut popped = base.clone_shallow();
    popped.content = "q 3 Tr Q BT /F1 12 Tf 10 10 Td (A) Tj ET".to_string();
    assert_eq!(
        popped.one_finding(),
        FindingKind::FontNotEmbedded {
            subtype: "Type1".to_string()
        },
        "the Q restored the visible mode"
    );

    let mut kept = base;
    kept.content = "q 3 Tr BT /F1 12 Tf 10 10 Td (A) Tj ET".to_string();
    assert_eq!(
        kept.findings(),
        Vec::<FindingKind>::new(),
        "without the Q the mode is still 3 when the text is shown"
    );
}

/// A font a resource dictionary names and no content stream selects is not
/// used for rendering either — which is what an interactive form's `/DR`
/// holds, and what cost the first version of this group twelve false
/// positives.
#[test]
fn a_font_named_in_the_resources_and_never_selected_is_not_judged() {
    let mut fixture = conforming();
    fixture.descriptor = String::new();
    fixture.program = None;
    fixture.font = "/Type /Font /Subtype /Type1 /BaseFont /Helvetica".to_string();
    // A path and no colour operator: the colour group landed beside this one
    // and a `rg` here would fire its rule instead, which would make this test
    // pass or fail for a reason that has nothing to do with fonts.
    fixture.content = "10 10 50 50 re f".to_string();
    assert_eq!(fixture.findings(), Vec::<FindingKind>::new());
}

// ---- 6.3.4 / 6.2.11.4.1 Embedding -----------------------------------------

/// The standard 14 are not an exception, because ISO 19005 has no such list.
#[test]
fn a_standard_font_with_no_descriptor_is_a_font_with_no_program() {
    let mut fixture = conforming();
    fixture.descriptor = String::new();
    fixture.program = None;
    fixture.font = "/Type /Font /Subtype /Type1 /BaseFont /Helvetica".to_string();
    assert_eq!(
        fixture.one_finding(),
        FindingKind::FontNotEmbedded {
            subtype: "Type1".to_string()
        }
    );
}

/// **A font a graphics state selects is judged as the font a `Tf` selects**
/// (8.4.5's `/Font [font size]`): an unembedded font reached only by `gs` is
/// reported as its `Tf` twin is, whether `/Font` names it or only the state
/// does.
#[test]
fn an_unembedded_font_reached_only_by_gs_is_reported_as_its_tf_twin() {
    let findings = |resources: &str, content: &str| {
        let mut fixture = conforming();
        fixture.descriptor = String::new();
        fixture.program = None;
        fixture.font = "/Type /Font /Subtype /Type1 /BaseFont /Helvetica".to_string();
        fixture.resources = resources.to_string();
        fixture.content = content.to_string();
        fixture.findings()
    };
    let twin = findings(
        "<< /Font << /F1 5 0 R >> >>",
        "BT /F1 12 Tf 10 10 Td (A) Tj ET",
    );
    assert_eq!(
        twin,
        vec![FindingKind::FontNotEmbedded {
            subtype: "Type1".to_string()
        }]
    );
    for (label, resources) in [
        (
            "named in /Font",
            "<< /Font << /F1 5 0 R >> /ExtGState << /G << /Font [5 0 R 12] >> >> >>",
        ),
        (
            "named only by the state",
            "<< /ExtGState << /G << /Font [5 0 R 12] >> >> >>",
        ),
    ] {
        assert_eq!(
            findings(resources, "/G gs BT 10 10 Td (A) Tj ET"),
            twin,
            "{label}"
        );
    }
}

// ---- fonts that are no objects of their own -------------------------------

impl Fixture {
    /// This document with its font written where the page's resources name it.
    fn with_its_font_in_place(&self) -> Fixture {
        let mut fixture = self.clone_shallow();
        fixture.resources = format!("<< /Font << /F1 << {} >> >> >>", self.font);
        fixture.font = String::new();
        fixture
    }

    /// Every finding and the number of the object it names.
    fn located(&self) -> Vec<(FindingKind, Option<u32>)> {
        Document::open(self.build())
            .expect("the fixture opens")
            .validate_pdfa()
            .findings
            .into_iter()
            .map(|finding| (finding.kind, finding.object.map(|object| object.num)))
            .collect()
    }
}

/// **Any resource but a stream may stand in the resource dictionary itself**
/// (7.3.10), and a font there is used for rendering as any other: each rule
/// finds in it what it finds in one that is an object, and names the page,
/// whose dictionary it stands in.
#[test]
fn a_font_that_stands_in_the_resources_is_judged_as_one_that_is_an_object() {
    let with = |change: &dyn Fn(&mut Fixture)| {
        let mut fixture = conforming();
        change(&mut fixture);
        fixture
    };
    let unembedded = with(&|fixture| {
        fixture.descriptor = String::new();
        fixture.program = None;
        fixture.font = "/Type /Font /Subtype /Type1 /BaseFont /Helvetica".to_string();
    });
    let unreadable = with(&|fixture| fixture.program = Some((String::new(), b"no".to_vec())));
    let tagged = with(&|fixture| fixture.font = fixture.font.replace("ABCDEF+", "AB+"));
    let encoded = with(&|fixture| {
        fixture.font = fixture.font.replace("WinAnsiEncoding", "StandardEncoding");
    });
    let mut unmapped = Fixture::new("2", Some("U"));
    unmapped.font = composite().font.replace("/ToUnicode 10 0 R", "");
    unmapped.content = composite().content;
    unmapped.extra = composite().extra;

    assert_eq!(conforming().with_its_font_in_place().located(), []);
    for fixture in [
        unembedded,
        unreadable,
        tagged,
        encoded,
        unmapped,
        measured("2", 600, "500"),
    ] {
        let found = fixture.one_finding();
        assert_eq!(
            fixture.with_its_font_in_place().located(),
            [(found, Some(3))]
        );
    }
}

/// A composite font's own dictionary may stand in the resources with its CIDFont
/// an object, and with that one in its array too: what is found in the CIDFont
/// names the object where there is one, and the page where there is none.
#[test]
fn a_cid_font_is_judged_wherever_its_font_and_it_stand() {
    let mut fixture = composite();
    let cid_font = String::from_utf8_lossy(&fixture.extra[0].1).replace("/CIDToGIDMap", "/Other");
    fixture.extra[0].1 = cid_font.clone().into_bytes();
    let missing = FindingKind::CidToGidMapMalformed {
        declared: String::new(),
    };
    assert_eq!(fixture.located(), [(missing.clone(), Some(8))]);
    assert_eq!(
        fixture.with_its_font_in_place().located(),
        [(missing.clone(), Some(8))]
    );
    fixture.font = fixture.font.replace("8 0 R", &cid_font);
    assert_eq!(fixture.located(), [(missing.clone(), Some(5))]);
    assert_eq!(
        fixture.with_its_font_in_place().located(),
        [(missing, Some(3))]
    );
}

/// Each font dictionary there is in the file is judged once: one of each page's
/// own for each page, one in a dictionary that pages share for all of them, the
/// first of which it names, and one that a content stream shows any number of
/// texts in once.
#[test]
fn a_font_in_place_is_judged_once_for_each_dictionary_there_is() {
    let font = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>";
    let found = |own: &str, extra: Vec<(u32, Vec<u8>)>| {
        let mut fixture = conforming();
        fixture.font = String::new();
        fixture.descriptor = String::new();
        fixture.program = None;
        fixture.resources = own.to_string();
        fixture.pages = vec![(20, own.to_string()), (21, own.to_string())];
        fixture.content = "BT /F1 12 Tf (A) Tj (B) Tj /F1 9 Tf (C) Tj ET".to_string();
        fixture.extra = extra;
        let kind = FindingKind::FontNotEmbedded {
            subtype: "Type1".to_string(),
        };
        fixture
            .located()
            .into_iter()
            .map(|(found, object)| {
                assert_eq!(found, kind);
                object
            })
            .collect::<Vec<_>>()
    };

    let own = format!("<< /Font << /F1 {font} >> >>");
    assert_eq!(found(&own, Vec::new()), [Some(3), Some(20), Some(21)]);
    let shared = vec![(22, own.clone().into_bytes())];
    assert_eq!(found("22 0 R", shared), [Some(3)]);
    let names = vec![(22, format!("<< /F1 {font} >>").into_bytes())];
    assert_eq!(found("<< /Font 22 0 R >>", names), [Some(3)]);
    let object = vec![(22, font.as_bytes().to_vec())];
    assert_eq!(found("<< /Font << /F1 22 0 R >> >>", object), [Some(22)]);
}

/// A form's own resources are read as a page's: a font in place in each of two
/// forms is one of each, and one in a dictionary both name is one, whose finding
/// names the form it was met in.
#[test]
fn a_font_in_place_in_a_forms_resources_is_judged() {
    let own = "<< /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >>";
    let found = |resources: &str| {
        let mut fixture = conforming();
        fixture.resources = "<< /XObject << /X1 20 0 R /X2 21 0 R >> >>".to_string();
        fixture.content = "/X1 Do /X2 Do /X1 Do".to_string();
        let entries =
            format!("/Type /XObject /Subtype /Form /BBox [0 0 9 9] /Resources {resources}");
        let form = stream(&entries, b"BT /F1 12 Tf (A) Tj ET");
        fixture.extra = vec![(20, form.clone()), (21, form), (22, own.into())];
        let located = fixture.located();
        located
            .into_iter()
            .map(|(_, object)| object)
            .collect::<Vec<_>>()
    };
    assert_eq!(found(own), [Some(20), Some(21)]);
    assert_eq!(found("22 0 R"), [Some(20)]);
}

impl Fixture {
    /// This document with `forms`, each the number of an object, what its
    /// dictionary has besides being a form's, and its content; and with a
    /// Helvetica that is not embedded, the object 30, and another, the object 31.
    fn with_forms(&self, forms: &[(u32, &str, &str)]) -> Fixture {
        let mut fixture = self.clone_shallow();
        let helvetica = b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>";
        fixture.extra = vec![(30, helvetica.to_vec()), (31, helvetica.to_vec())];
        for (num, entries, content) in forms {
            let entries = format!("/Type /XObject /Subtype /Form /BBox [0 0 9 9] {entries}");
            fixture
                .extra
                .push((*num, stream(&entries, content.as_bytes())));
        }
        fixture
    }

    /// The numbers of the fonts that are found not to be embedded, and nothing
    /// else is found.
    #[track_caller]
    fn unembedded(&self) -> Vec<u32> {
        let mut found: Vec<u32> = self
            .located()
            .into_iter()
            .map(|(kind, object)| {
                let subtype = "Type1".to_string();
                assert_eq!(kind, FindingKind::FontNotEmbedded { subtype });
                object.expect("a font that is an object")
            })
            .collect();
        found.sort_unstable();
        found
    }
}

/// **A form that selects no font shows its text in the font that was selected
/// where it is drawn** (8.10.1), and that is the font it is judged by: the one
/// that the resources of whoever draws it have under the name, whatever the
/// form's own have under it.
#[test]
fn a_form_shows_its_text_in_the_font_it_is_drawn_with() {
    let page = "<< /Font << /F1 5 0 R /H 30 0 R /I 31 0 R >> /XObject << /X 20 0 R >> \
                /ExtGState << /G << /Font [30 0 R 12] >> >> >>";
    let found = |content: &str, forms: &[(u32, &str, &str)]| {
        let mut fixture = conforming().with_forms(forms);
        fixture.resources = page.to_string();
        fixture.content = content.to_string();
        fixture.unembedded()
    };
    let own = "/Resources << /Font << /H 5 0 R /F1 5 0 R >> /XObject << /Y 21 0 R >> >>";
    let shows = "BT (A) Tj ET";
    for (name, content, forms, fonts) in [
        (
            "with the page's resources",
            "/H 12 Tf /X Do",
            vec![(20, "", shows)],
            vec![30],
        ),
        (
            "with resources of its own, which have another by that name",
            "/H 12 Tf /X Do",
            vec![(20, own, shows)],
            vec![30],
        ),
        (
            "by a graphics state",
            "/G gs /X Do",
            vec![(20, own, shows)],
            vec![30],
        ),
        (
            "by way of another form",
            "/H 12 Tf /X Do",
            vec![(20, own, "/Y Do"), (21, "/Resources << >>", shows)],
            vec![30],
        ),
        (
            "once with each of two fonts, and with one of them again",
            "/H 12 Tf /X Do /I 12 Tf /X Do /H 9 Tf /X Do",
            vec![(20, own, "/Y Do"), (21, "/Resources << >>", shows)],
            vec![30, 31],
        ),
        (
            "with what was selected before the state was saved",
            "/H 12 Tf q /F1 12 Tf Q /X Do",
            vec![(20, own, shows)],
            vec![30],
        ),
        (
            "with another once its own is given back",
            "/H 12 Tf /X Do",
            vec![(20, own, "q BT /F1 9 Tf (A) Tj ET Q BT (A) Tj ET")],
            vec![30],
        ),
        (
            "with one that it selects itself, by the name of the page's",
            "/H 12 Tf /X Do",
            vec![(20, own, "BT /H 9 Tf (A) Tj ET")],
            vec![],
        ),
        (
            "with none, which it shows nothing in",
            "/X Do",
            vec![(20, own, shows)],
            vec![],
        ),
        (
            "invisibly",
            "3 Tr /H 12 Tf /X Do",
            vec![(20, own, shows)],
            vec![],
        ),
        (
            "invisibly and then not",
            "/H 12 Tf 3 Tr /X Do 0 Tr /X Do",
            vec![(20, own, shows)],
            vec![30],
        ),
        (
            "with one selected in a form before it, which is over",
            "/X Do /X Do",
            vec![(20, own, "BT /F1 9 Tf (A) Tj ET /H 9 Tf")],
            vec![],
        ),
    ] {
        assert_eq!(found(content, &forms), fonts, "{name}: {content}");
    }

    // On each of two pages by the font that the page has under the name.
    let mut fixture = conforming().with_forms(&[(20, own, shows)]);
    fixture.content = "/N 12 Tf /X Do".to_string();
    let resources = |font: u32| format!("<< /Font << /N {font} 0 R >> /XObject << /X 20 0 R >> >>");
    fixture.resources = resources(5);
    fixture.pages = vec![(40, resources(31)), (41, resources(30))];
    assert_eq!(fixture.unembedded(), [30, 31]);
}

/// A form that shows no text in the font that it is drawn with says the same with
/// every other, and is gone through once: four thousand fonts draw one of a
/// hundred and fifty thousand operators, which is more than a verdict reads of so
/// short a file, and it gets to the end of the document.
#[test]
fn a_form_that_has_its_own_font_is_read_once_whatever_it_is_drawn_with() {
    let content = format!("BT /F1 9 Tf (A) Tj ET {}", "n ".repeat(150_000));
    let own = "/Resources << /Font << /F1 5 0 R >> >>";
    let mut fixture = conforming().with_forms(&[(20, own, &content)]);
    let names: String = (0..4_000).map(|n| format!("/N{n} 30 0 R ")).collect();
    fixture.resources = format!("<< /Font << {names} >> /XObject << /X 20 0 R >> >>");
    fixture.content = (0..4_000).map(|n| format!("/N{n} 9 Tf /X Do ")).collect();
    let verdict = Document::open(fixture.build())
        .expect("it opens")
        .validate_pdfa();
    assert_eq!((verdict.findings, verdict.unreached), (vec![], vec![]));
}

/// A descriptor with no font-file key at all, and the near-miss: a descriptor
/// whose `/FontFile2` is present and **null**, which one corpus fixture
/// writes and which is a key present with no program behind it.
#[test]
fn a_descriptor_without_a_program_is_a_finding_however_the_key_is_written() {
    let mut absent = conforming();
    absent.descriptor = "/Type /FontDescriptor /FontName /ABCDEF+Acme /Flags 32".to_string();
    absent.program = None;
    assert_eq!(
        absent.one_finding(),
        FindingKind::FontNotEmbedded {
            subtype: "TrueType".to_string()
        }
    );

    let mut null = conforming();
    null.descriptor =
        "/Type /FontDescriptor /FontName /ABCDEF+Acme /Flags 32 /FontFile2 null".to_string();
    null.program = None;
    assert_eq!(
        null.one_finding(),
        FindingKind::FontNotEmbedded {
            subtype: "TrueType".to_string()
        }
    );
}

/// ISO 32000-1 9.9 Table 126 pairs the key with the font kind: a TrueType
/// font's program does not live under `/FontFile`.
#[test]
fn a_program_under_a_key_the_font_subtype_does_not_admit_is_a_finding() {
    let mut fixture = conforming();
    fixture.descriptor = "/Type /FontDescriptor /FontName /ABCDEF+Acme /Flags 32 \
                          /FontFile 7 0 R"
        .to_string();
    assert_eq!(
        fixture.one_finding(),
        FindingKind::FontProgramSubtypeMismatch {
            key: "FontFile".to_string(),
            declared: "TrueType".to_string()
        }
    );
}

/// And a `/FontFile3` whose own `/Subtype` is outside Table 126's set. The
/// near-miss is `/OpenType`, which Table 126 admits for every font kind.
#[test]
fn a_font_file3_naming_a_subtype_outside_the_set_is_a_finding() {
    let mut fixture = conforming();
    fixture.descriptor = "/Type /FontDescriptor /FontName /ABCDEF+Acme /Flags 32 \
                          /FontFile3 7 0 R"
        .to_string();
    fixture.program = Some(("/Subtype /Type42C".to_string(), SFNT.to_vec()));
    assert_eq!(
        fixture.one_finding(),
        FindingKind::FontProgramSubtypeMismatch {
            key: "FontFile3".to_string(),
            declared: "Type42C".to_string()
        }
    );

    let mut open_type = conforming();
    open_type.descriptor = "/Type /FontDescriptor /FontName /ABCDEF+Acme /Flags 32 \
                            /FontFile3 7 0 R"
        .to_string();
    open_type.program = Some(("/Subtype /OpenType".to_string(), SFNT.to_vec()));
    assert_eq!(open_type.findings(), Vec::<FindingKind>::new());
}

/// The rule that needs the font machinery: the bytes behind `/FontFile2` must
/// be an `sfnt`. The near-miss twin is the baseline, whose 28 bytes parse.
#[test]
fn a_program_that_is_not_the_format_its_key_names_is_a_finding() {
    let mut fixture = conforming();
    fixture.program = Some((String::new(), b"not a font program at all".to_vec()));
    assert_eq!(
        fixture.one_finding(),
        FindingKind::FontProgramUnreadable {
            key: "FontFile2".to_string()
        }
    );
}

// ---- 6.3.5 / 6.2.11.4.2 Font subsets --------------------------------------

/// Six upper-case letters and a `+`. The near-miss is the baseline's
/// `ABCDEF+Acme`; three ways to get it wrong are asserted here.
#[test]
fn a_subset_tag_that_is_not_six_upper_case_letters_is_a_finding() {
    for name in ["AB+Acme", "abcdef+Acme", "ABCDEF+"] {
        let mut fixture = conforming();
        fixture.font = fixture.font.replace("/ABCDEF+Acme", &format!("/{name}"));
        assert_eq!(
            fixture.one_finding(),
            FindingKind::SubsetTagMalformed {
                declared: name.to_string()
            },
            "for {name}"
        );
    }

    // And a name with no `+` at all is not a subset and is not reported.
    let mut whole = conforming();
    whole.font = whole.font.replace("/ABCDEF+Acme", "/Acme");
    assert_eq!(whole.findings(), Vec::<FindingKind>::new());
}

// ---- 6.3.7 / 6.2.11.6 Character encodings ---------------------------------

/// A symbolic TrueType font's `/Encoding` shall not be present: the program's
/// own `cmap` is the mapping, and a dictionary entry would be a second and
/// disagreeing one.
#[test]
fn a_symbolic_truetype_font_carrying_an_encoding_is_a_finding() {
    let mut fixture = conforming();
    fixture.descriptor = fixture.descriptor.replace("/Flags 32", "/Flags 4");
    assert_eq!(fixture.one_finding(), FindingKind::SymbolicFontHasEncoding);

    // The near-miss: the same symbolic font with no `/Encoding`.
    let mut without = conforming();
    without.descriptor = without.descriptor.replace("/Flags 32", "/Flags 4");
    without.font = without.font.replace("/Encoding /WinAnsiEncoding ", "");
    assert_eq!(without.findings(), Vec::<FindingKind>::new());
}

/// A non-symbolic TrueType font's `/Encoding` shall be one of the two the
/// clause names, and it shall be there.
#[test]
fn a_non_symbolic_truetype_font_outside_the_two_encodings_is_a_finding() {
    let mut named = conforming();
    named.font = named
        .font
        .replace("/Encoding /WinAnsiEncoding", "/Encoding /StandardEncoding");
    assert_eq!(
        named.one_finding(),
        FindingKind::EncodingNotStandard {
            declared: "StandardEncoding".to_string()
        }
    );

    let mut absent = conforming();
    absent.font = absent.font.replace("/Encoding /WinAnsiEncoding ", "");
    assert_eq!(
        absent.one_finding(),
        FindingKind::EncodingNotStandard {
            declared: String::new()
        }
    );

    // The near-miss on the other side: `/MacRomanEncoding` is the second of
    // the two and is clean.
    let mut mac = conforming();
    mac.font = mac
        .font
        .replace("/Encoding /WinAnsiEncoding", "/Encoding /MacRomanEncoding");
    assert_eq!(mac.findings(), Vec::<FindingKind>::new());
}

/// `/Differences` on a non-symbolic TrueType font is a part 1 rule, and the
/// near-miss twin is the same document claiming part 2 — where this build does
/// not read the prohibition as having survived the clause's move.
#[test]
fn differences_on_a_non_symbolic_truetype_font_is_a_part_one_finding() {
    let encoding = "/Encoding << /Type /Encoding /BaseEncoding /WinAnsiEncoding \
                    /Differences [65 /A] >>";

    let mut one = Fixture::new("1", Some("B"));
    one.font = one.font.replace("/Encoding /WinAnsiEncoding", encoding);
    assert_eq!(one.one_finding(), FindingKind::EncodingDifferencesForbidden);

    let mut two = conforming();
    two.font = two.font.replace("/Encoding /WinAnsiEncoding", encoding);
    assert_eq!(two.findings(), Vec::<FindingKind>::new());
}

// ---- 6.3.8 / 6.2.11.7 Unicode character maps ------------------------------

/// A level U TrueType font with no named encoding and no `/ToUnicode` has said
/// nothing about what its codes mean.
///
/// Symbolic, so that the encoding rule above does not fire as well and the
/// single-finding assertion stays about this clause. The near-miss twin is the
/// same document with a `/ToUnicode`, and the second twin is the same document
/// at level B, where the clause does not apply.
#[test]
fn a_level_u_font_with_no_route_to_unicode_is_a_finding() {
    let mut unmapped = Fixture::new("2", Some("U"));
    unmapped.descriptor = unmapped.descriptor.replace("/Flags 32", "/Flags 4");
    unmapped.font = unmapped.font.replace("/Encoding /WinAnsiEncoding ", "");
    assert_eq!(unmapped.one_finding(), FindingKind::ToUnicodeMissing);

    let mut mapped = Fixture::new("2", Some("U"));
    mapped.descriptor = mapped.descriptor.replace("/Flags 32", "/Flags 4");
    mapped.font = mapped
        .font
        .replace("/Encoding /WinAnsiEncoding ", "/ToUnicode 8 0 R ");
    mapped
        .extra
        .push((8, stream("", b"/CIDInit /ProcSet findresource begin end")));
    assert_eq!(mapped.findings(), Vec::<FindingKind>::new());

    let mut level_b = Fixture::new("2", Some("B"));
    level_b.descriptor = level_b.descriptor.replace("/Flags 32", "/Flags 4");
    level_b.font = level_b.font.replace("/Encoding /WinAnsiEncoding ", "");
    assert_eq!(
        level_b.findings(),
        Vec::<FindingKind>::new(),
        "level B does not require the mapping"
    );
}

/// A Type 1 font is exempt: its program is keyed by glyph name, and a glyph
/// name is a route to Unicode through the Adobe Glyph List.
///
/// The corpus is why this exemption exists and the module note names the two
/// fixtures. Here it is asserted directly, so a future change that removed it
/// fails in this file rather than only in the census.
#[test]
fn a_type_one_font_is_exempt_from_the_unicode_rule() {
    let mut fixture = Fixture::new("2", Some("U"));
    fixture.font = "/Type /Font /Subtype /Type1 /BaseFont /ABCDEF+Acme \
                    /FirstChar 65 /LastChar 65 /Widths [500] /FontDescriptor 6 0 R"
        .to_string();
    fixture.descriptor = "/Type /FontDescriptor /FontName /ABCDEF+Acme /Flags 4 \
                          /FontBBox [0 0 1000 1000] /ItalicAngle 0 /Ascent 800 \
                          /Descent -200 /CapHeight 700 /StemV 80 /FontFile3 7 0 R"
        .to_string();
    fixture.program = Some(("/Subtype /OpenType".to_string(), SFNT.to_vec()));
    assert_eq!(fixture.findings(), Vec::<FindingKind>::new());
}

// ---- 6.3.3.2 / 6.2.11.3.2 CIDFonts ----------------------------------------

/// A composite font whose descendant is missing the character-collection
/// identification ISO 32000-1 9.7.3 requires.
#[test]
fn a_cid_font_without_a_complete_cid_system_info_is_a_finding() {
    let mut absent = composite();
    absent.extra = vec![(
        8,
        b"<< /Type /Font /Subtype /CIDFontType2 /BaseFont /ABCDEF+Acme \
          /CIDToGIDMap /Identity /FontDescriptor 6 0 R >>"
            .to_vec(),
    )];
    assert_eq!(
        absent.one_finding(),
        FindingKind::CidSystemInfoIncomplete {
            key: "CIDSystemInfo".to_string()
        }
    );

    // One key at a time, and by type rather than only by presence: a
    // `/Registry` that is a name is as unlookupable as one that is missing.
    let mut wrong_type = composite();
    wrong_type.extra = vec![(
        8,
        b"<< /Type /Font /Subtype /CIDFontType2 /BaseFont /ABCDEF+Acme \
          /CIDToGIDMap /Identity /FontDescriptor 6 0 R \
          /CIDSystemInfo << /Registry /Adobe /Ordering (Identity) /Supplement 0 >> >>"
            .to_vec(),
    )];
    assert_eq!(
        wrong_type.one_finding(),
        FindingKind::CidSystemInfoIncomplete {
            key: "Registry".to_string()
        }
    );
}

/// ISO 19005-1 6.3.3.2 requires the entry even though ISO 32000-1 9.7.4.2
/// defaults it, and the corpus agrees from the other side: the fixture that
/// omits it passes **only** because its font is drawn at rendering mode 3.
#[test]
fn a_cid_font_type2_without_a_cid_to_gid_map_is_a_finding() {
    let mut absent = composite();
    absent.extra = vec![(
        8,
        b"<< /Type /Font /Subtype /CIDFontType2 /BaseFont /ABCDEF+Acme \
          /FontDescriptor 6 0 R \
          /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> >>"
            .to_vec(),
    )];
    assert_eq!(
        absent.one_finding(),
        FindingKind::CidToGidMapMalformed {
            declared: String::new()
        }
    );

    let mut named = composite();
    named.extra = vec![(
        8,
        b"<< /Type /Font /Subtype /CIDFontType2 /BaseFont /ABCDEF+Acme \
          /CIDToGIDMap /Custom /FontDescriptor 6 0 R \
          /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> >>"
            .to_vec(),
    )];
    assert_eq!(
        named.one_finding(),
        FindingKind::CidToGidMapMalformed {
            declared: "Custom".to_string()
        }
    );

    // The near-miss: `/Identity`, which is the baseline of `composite`.
    assert_eq!(composite().findings(), Vec::<FindingKind>::new());
}

/// A conforming composite font: a Type 0 with one CIDFontType2 descendant.
fn composite() -> Fixture {
    let mut fixture = conforming();
    fixture.font = "/Type /Font /Subtype /Type0 /BaseFont /ABCDEF+Acme \
                    /Encoding /Identity-H /DescendantFonts [8 0 R] /ToUnicode 10 0 R"
        .to_string();
    fixture.content = "BT /F1 12 Tf 10 10 Td <0041> Tj ET".to_string();
    fixture.extra = vec![(
        8,
        b"<< /Type /Font /Subtype /CIDFontType2 /BaseFont /ABCDEF+Acme \
          /CIDToGIDMap /Identity /FontDescriptor 6 0 R \
          /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> >>"
            .to_vec(),
    )];
    fixture
        .extra
        .push((10, stream("", b"/CIDInit /ProcSet findresource begin end")));
    fixture
}

// ---- the staged rules are named, not silent -------------------------------

/// Every font rule this build does not run is in `PDFA_STAGED` with a clause
/// and a reason.
///
/// A staged rule that nobody can find is a silent pass with extra steps, which
/// is what the milestone's exit criterion is about. Asserted by clause number
/// so that deleting an entry fails here rather than quietly widening what a
/// clean verdict claims.
#[test]
fn every_staged_font_rule_is_named_with_its_clause_and_its_reason() {
    // `6.3.3` was `6.3.3.3` until the CMap rules ran: what is left of the
    // composite-font clauses is 6.3.3.1's relationship for a predefined CMap,
    // and the entry is filed under the clause both sit in.
    for clause in ["6.3.2", "6.3.3", "6.3.6", "6.3.9"] {
        let found = tinker_pdf::PDFA_STAGED
            .iter()
            .find(|rule| rule.clause == clause)
            .unwrap_or_else(|| panic!("no staged rule names clause {clause}"));
        assert!(
            found.because.len() >= 40,
            "a reason short enough to be a shrug is not a reason: {found:?}"
        );
        assert!(!found.rule.is_empty());
    }
}

impl Fixture {
    /// A copy, for tests that build two documents from one base.
    fn clone_shallow(&self) -> Fixture {
        Fixture {
            part: self.part.clone(),
            level: self.level.clone(),
            resources: self.resources.clone(),
            pages: self.pages.clone(),
            content: self.content.clone(),
            font: self.font.clone(),
            descriptor: self.descriptor.clone(),
            program: self.program.clone(),
            extra: self.extra.clone(),
        }
    }
}

// ---- 6.3.3.1 / 6.3.3.3: the encoding CMap of a composite font ----------------
//
// Each sentence is veraPDF's published statement of the rule (wiki at
// `109b482`): part 1's 6.3.3.1-1, 6.3.3.3-1 and -2, parts 2 and 3's
// 6.2.11.3.1-1 and 6.2.11.3.3-1 to -3. **Part 1 is stricter in one direction
// and laxer in two**, and every test below that crosses the parts asserts
// which.

/// Every finding a full validation reports, as `(clause, kind)`.
fn clauses_of(fixture: &Fixture) -> Vec<(String, FindingKind)> {
    Document::open(fixture.build())
        .expect("the fixture opens")
        .validate_pdfa()
        .findings
        .into_iter()
        .map(|finding| (finding.clause.0, finding.kind))
        .collect()
}

/// [`composite`] under `part`, with its `/Encoding` replaced by `encoding`.
fn composite_in(part: &str, encoding: &str) -> Fixture {
    let mut fixture = composite();
    fixture.part = part.to_string();
    fixture.font = fixture.font.replace("/Identity-H", encoding);
    fixture
}

/// A CMap stream, object 11: `dict` in its dictionary, an identity mapping,
/// and `program_extra` in its program.
fn embedded_cmap(fixture: &mut Fixture, dict: &str, program_extra: &str) {
    let program = format!(
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n\
         {program_extra}\n/CMapName /Acme-H def\n\
         1 begincodespacerange <0000> <FFFF> endcodespacerange\n\
         1 begincidrange <0000> <FFFF> 0 endcidrange\n\
         endcmap CMapName currentdict /CMap defineresource pop end end"
    );
    fixture.font = fixture.font.replace("/Identity-H", "11 0 R");
    fixture.extra.push((
        11,
        stream(
            &format!("/Type /CMap /CMapName /Acme-H {dict}"),
            program.as_bytes(),
        ),
    ));
}

const IDENTITY: &str = "/CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >>";

/// 6.3.3.3-1, part 1: "All CMaps used within a conforming file, except
/// Identity-H and Identity-V, shall be embedded" — a predefined CMap of
/// Table 118 too. Parts 2 and 3 admit Table 118 (6.2.11.3.3-1), so the same
/// bytes claiming part 2 are the twin; a name nobody predefines is a finding
/// under both.
#[test]
fn a_predefined_cmap_must_be_embedded_under_part_one_only() {
    let predefined = |part: &str| composite_in(part, "/UniJIS-UCS2-H");
    assert_eq!(
        clauses_of(&predefined("1")),
        [(
            "6.3.3.3".to_string(),
            FindingKind::CMapNotEmbedded {
                name: "UniJIS-UCS2-H".to_string()
            }
        )]
    );
    assert_eq!(clauses_of(&predefined("2")), []);
    assert_eq!(
        clauses_of(&composite_in("2", "/Acme-H")),
        [(
            "6.2.11.3.3".to_string(),
            FindingKind::CMapNotEmbedded {
                name: "Acme-H".to_string()
            }
        )]
    );
    // `Identity-H`, the baseline's, is admitted under every part.
    assert_eq!(clauses_of(&composite_in("1", "/Identity-H")), []);
}

/// 6.3.3.3-2 / 6.2.11.3.3-2: an embedded CMap's dictionary `/WMode` is
/// identical to its program's. The twin writes 1 in both.
#[test]
fn an_embedded_cmaps_writing_modes_agree() {
    let mut disagreeing = composite_in("1", "/Identity-H");
    embedded_cmap(&mut disagreeing, &format!("{IDENTITY} /WMode 1"), "");
    assert_eq!(
        clauses_of(&disagreeing),
        [(
            "6.3.3.3".to_string(),
            FindingKind::CMapWritingModeMismatch {
                dictionary: 1,
                program: 0
            }
        )]
    );
    let mut agreeing = composite_in("1", "/Identity-H");
    embedded_cmap(
        &mut agreeing,
        &format!("{IDENTITY} /WMode 1"),
        "/WMode 1 def",
    );
    assert_eq!(clauses_of(&agreeing), []);
}

/// 6.2.11.3.3-3: "A CMap shall not reference any other CMap except those
/// listed in … Table 118". Part 1 states no such rule, so the same bytes
/// claiming part 1 are the twin.
#[test]
fn a_cmap_referencing_one_off_the_list_is_a_part_two_finding() {
    let using = |part: &str| {
        let mut fixture = composite_in(part, "/Identity-H");
        embedded_cmap(&mut fixture, &format!("{IDENTITY} /UseCMap /Acme-Base"), "");
        fixture
    };
    assert_eq!(
        clauses_of(&using("2")),
        [(
            "6.2.11.3.3".to_string(),
            FindingKind::CMapReferenceNotStandard {
                name: "Acme-Base".to_string()
            }
        )]
    );
    assert_eq!(clauses_of(&using("1")), []);
}

/// 6.3.3.1-1 / 6.2.11.3.1-1: the CIDFont's collection is the CMap's.
/// `/Registry` and `/Ordering` under both readings; `/Supplement` not
/// exceeding the CMap's only under parts 2 to 4, part 1's sentence having no
/// word on it — so a newer CIDFont supplement is a part 2 finding and the
/// part 1 twin.
#[test]
fn an_embedded_cmaps_collection_is_the_cidfonts() {
    let mut other = composite_in("1", "/Identity-H");
    embedded_cmap(
        &mut other,
        "/CIDSystemInfo << /Registry (Adobe) /Ordering (Japan1) /Supplement 2 >>",
        "",
    );
    assert_eq!(
        clauses_of(&other),
        [(
            "6.3.3.1".to_string(),
            FindingKind::CidSystemInfoMismatch {
                key: "Ordering".to_string()
            }
        )]
    );
    let older_cmap = |part: &str| {
        let mut fixture = composite_in(part, "/Identity-H");
        // Object 8, the descendant, one supplement ahead of the CMap.
        fixture.extra[0].1 = String::from_utf8_lossy(&fixture.extra[0].1)
            .replace("/Supplement 0", "/Supplement 3")
            .into_bytes();
        embedded_cmap(&mut fixture, IDENTITY, "");
        fixture
    };
    assert_eq!(
        clauses_of(&older_cmap("2")),
        [(
            "6.2.11.3.1".to_string(),
            FindingKind::CidSystemInfoMismatch {
                key: "Supplement".to_string()
            }
        )]
    );
    assert_eq!(clauses_of(&older_cmap("1")), []);
}

// ---- 6.3.6 / 6.2.11.5 / 6.2.10.5: font metrics ------------------------------

/// The tables of a TrueType program, assembled: the offset table, a record
/// a table sorted by tag, and each table padded to four bytes.
fn sfnt(mut tables: Vec<(&[u8; 4], Vec<u8>)>) -> Vec<u8> {
    tables.sort_by_key(|(tag, _)| **tag);
    let count = tables.len() as u16;
    let mut out = Vec::new();
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    out.extend_from_slice(&count.to_be_bytes());
    out.extend_from_slice(&[0, 0, 0, 0, 0, 0]); // searchRange and the rest
    let mut offset = 12 + 16 * tables.len();
    let mut body = Vec::new();
    for (tag, data) in &tables {
        out.extend_from_slice(*tag);
        out.extend_from_slice(&0u32.to_be_bytes()); // checksum, unread
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let padded = data.len().div_ceil(4) * 4;
        body.extend_from_slice(data);
        body.resize(body.len() + padded - data.len(), 0);
        offset += padded;
    }
    out.extend_from_slice(&body);
    out
}

/// A symbolic subset as an office suite writes one: `.notdef`, a space 250
/// units wide and a letter 722, empty outlines, and a (1,0) `cmap` keyed by
/// the subset's own codes, code 3 the space and code 32 the letter — so the
/// character U+0020 reaches the letter through it, as every such subset whose
/// space is not code 32 does.
fn symbolic_subset() -> Vec<u8> {
    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes()); // magic
    head[18..20].copy_from_slice(&1000u16.to_be_bytes()); // unitsPerEm
    let mut hhea = vec![0u8; 36];
    hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    hhea[34..36].copy_from_slice(&3u16.to_be_bytes()); // numberOfHMetrics
    let mut maxp = vec![0u8; 6];
    maxp[0..4].copy_from_slice(&0x0000_5000u32.to_be_bytes());
    maxp[4..6].copy_from_slice(&3u16.to_be_bytes()); // numGlyphs
    let hmtx: Vec<u8> = [500u16, 250, 722]
        .iter()
        .flat_map(|advance| [advance.to_be_bytes(), 0u16.to_be_bytes()].concat())
        .collect();
    let loca = vec![0u8; 8]; // four short offsets, every outline empty
    let glyf = vec![0u8; 4];
    let mut cmap = Vec::new();
    cmap.extend_from_slice(&0u16.to_be_bytes()); // version
    cmap.extend_from_slice(&1u16.to_be_bytes()); // numTables
    cmap.extend_from_slice(&1u16.to_be_bytes()); // platformID: Macintosh
    cmap.extend_from_slice(&0u16.to_be_bytes()); // encodingID: Roman
    cmap.extend_from_slice(&12u32.to_be_bytes()); // offset
    cmap.extend_from_slice(&0u16.to_be_bytes()); // format 0
    cmap.extend_from_slice(&262u16.to_be_bytes()); // length
    cmap.extend_from_slice(&0u16.to_be_bytes()); // language
    let mut glyphs = [0u8; 256];
    glyphs[3] = 1;
    glyphs[32] = 2;
    cmap.extend_from_slice(&glyphs);
    sfnt(vec![
        (b"cmap", cmap),
        (b"glyf", glyf),
        (b"head", head),
        (b"hhea", hhea),
        (b"hmtx", hmtx),
        (b"loca", loca),
        (b"maxp", maxp),
    ])
}

/// [`symbolic_subset`] in a symbolic TrueType font that draws codes 3 and 32,
/// its `/ToUnicode` naming code 3 the space and code 32 a `D`, and `space` the
/// dictionary's width for code 3.
fn symbolic(space: u32) -> Fixture {
    let mut fixture = conforming();
    let mut widths = [500u32; 33];
    widths[3] = space;
    widths[32] = 722;
    let widths: Vec<String> = widths.iter().map(u32::to_string).collect();
    fixture.font = format!(
        "/Type /Font /Subtype /TrueType /BaseFont /CAAAAA+Acme /FirstChar 0 \
         /LastChar 32 /Widths [{}] /FontDescriptor 6 0 R /ToUnicode 8 0 R",
        widths.join(" ")
    );
    fixture.descriptor = fixture.descriptor.replace("/Flags 32", "/Flags 4");
    fixture.program = Some((String::new(), symbolic_subset()));
    fixture.content = "BT /F1 12 Tf 10 10 Td <0320> Tj ET".to_string();
    let cmap = "/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n\
                /CMapName /Fixture-UCS def\n\
                1 begincodespacerange <00> <FF> endcodespacerange\n\
                2 beginbfchar <03> <0020> <20> <0044> endbfchar\n\
                endcmap CMapName currentdict /CMap defineresource pop end end";
    fixture.extra.push((8, stream("", cmap.as_bytes())));
    fixture
}

/// **A symbolic subset's codes are read through its own `cmap`** (MS-14): an
/// office suite's subset whose space is code 3 and whose code 32 is a letter
/// is judged at the space's own advance, where reading code 3 as the
/// character U+0020 reached the letter through that `cmap` and called a
/// conforming font's widths inconsistent. A width that does disagree with the
/// space is still a finding, so the rule still reads the program.
#[test]
fn a_symbolic_subset_reads_each_code_through_its_own_cmap() {
    let widths = |fixture: &Fixture| -> Vec<FindingKind> {
        widths_of(fixture)
            .into_iter()
            .map(|(_, kind)| kind)
            .filter(|kind| matches!(kind, FindingKind::GlyphWidthInconsistent { .. }))
            .collect()
    };
    assert_eq!(widths(&symbolic(250)), []);
    assert_eq!(
        widths(&symbolic(600)),
        [FindingKind::GlyphWidthInconsistent {
            code: 3,
            dictionary: 600,
            program: 250
        }]
    );
}

/// [`conforming`]'s TrueType font with a real program: one face covering `A`
/// at 1000 units per em, its `A` `advance` units wide, and `widths` as the
/// dictionary's `/Widths` for code 65.
fn measured(part: &str, advance: u16, widths: &str) -> Fixture {
    let mut fixture = Fixture::new(part, Some("B"));
    let program = typeface::Face::new("Acme", "A")
        .with_advance(advance)
        .build();
    fixture.program = Some((String::new(), program));
    fixture.font = fixture
        .font
        .replace("/Widths [500]", &format!("/Widths [{widths}]"));
    fixture
}

/// Every finding as `(clause, kind)`.
fn widths_of(fixture: &Fixture) -> Vec<(String, FindingKind)> {
    Document::open(fixture.build())
        .expect("the fixture opens")
        .validate_pdfa()
        .findings
        .into_iter()
        .map(|finding| (finding.clause.0, finding.kind))
        .collect()
}

/// ISO 19005-2 6.2.11.5, in veraPDF's statement of rule 6.2.11.5-1: "the
/// glyph width information in the font dictionary and in the embedded font
/// program shall be consistent", with the published test's tolerance of one
/// thousandth of an em. The program's advance is reached through the glyph
/// the engine itself draws for the code — the `cmap`, here — and both parts'
/// numbers are asserted.
#[test]
fn a_width_the_program_disagrees_with_is_a_finding() {
    for (part, clause) in [("1", "6.3.6"), ("2", "6.2.11.5")] {
        assert_eq!(
            widths_of(&measured(part, 600, "500")),
            [(
                clause.to_string(),
                FindingKind::GlyphWidthInconsistent {
                    code: 65,
                    dictionary: 500,
                    program: 600
                }
            )],
            "part {part}"
        );
    }
}

/// The twins: the same width, a width within the tolerance, and the
/// disagreeing font drawn only at rendering mode 3 — veraPDF's test exempts
/// `renderingMode == 3`, and the clause is about fonts used for rendering.
#[test]
fn a_width_within_a_thousandth_or_never_painted_is_not_a_finding() {
    assert_eq!(widths_of(&measured("2", 600, "600")), []);
    assert_eq!(widths_of(&measured("2", 600, "599.5")), []);
    let mut invisible = measured("2", 600, "500");
    invisible.content = "BT 3 Tr /F1 12 Tf 10 10 Td (A) Tj ET".to_string();
    assert_eq!(widths_of(&invisible), []);
}

/// A justified or shaped line's array has a string and an adjustment for each glyph,
/// so the one a width is wrong for stands anywhere in it: here past the first hundred
/// of either, whose code is the space's and has no width of its own to judge.
#[test]
fn every_string_of_a_long_array_is_judged() {
    let long = |last: &str| {
        let mut fixture = measured("2", 600, "500");
        let spaces = "( ) -20 ".repeat(100);
        fixture.content = format!("BT /F1 12 Tf 10 10 Td [{spaces}{last}] TJ ET");
        widths_of(&fixture).len()
    };
    assert_eq!((long("( )"), long("(A)")), (0, 1));
}

/// A code the program reaches only by 9.6.6.4's closing guess is not judged:
/// `Z` is not in this face's `cmap`, so the glyph a reader draws for it is
/// whichever its own guess picks, and a width compared against a guess is a
/// width compared against nothing the font said.
#[test]
fn a_code_reached_by_guess_is_not_judged() {
    // Code 1: no character the `cmap` maps, so the engine's last resort reads
    // the code as the glyph index — glyph 1, which exists and is 600 wide.
    let mut guessed = measured("2", 600, "500");
    guessed.font = guessed
        .font
        .replace("/FirstChar 65 /LastChar 65", "/FirstChar 1 /LastChar 1");
    guessed.content = "BT /F1 12 Tf 10 10 Td <01> Tj ET".to_string();
    assert_eq!(widths_of(&guessed), []);

    // And a width the dictionary does not state — `B` past `/LastChar`,
    // which falls to `/MissingWidth` — is not compared either: veraPDF's
    // `widthFromDictionary == null` exempts it.
    let mut unstated = measured("2", 600, "600");
    unstated.program = Some((
        String::new(),
        typeface::Face::new("Acme", "AB").with_advance(600).build(),
    ));
    unstated.content = "BT /F1 12 Tf 10 10 Td (AB) Tj ET".to_string();
    assert_eq!(widths_of(&unstated), []);
}

/// A composite font's widths written as `/W` range entries are judged CID by
/// CID: a CIDFontType2 over a five-glyph face 600 units wide, its `/W` five
/// `c c 600` triples, is silent under parts 1 and 2, and its twin whose fourth
/// triple says 500 is reported for code 4 alone. Each triple is three values
/// (9.7.4.3); read five at a time, the entries after the first fall out of
/// step and a CID is read where a width belongs.
#[test]
fn a_composite_width_written_as_ranges_is_judged_per_cid() {
    let ranged = |part: &str, fourth: &str| {
        let mut fixture = composite_in(part, "/Identity-H");
        fixture.program = Some((
            String::new(),
            typeface::Face::new("Acme", "ABCDE")
                .with_advance(600)
                .build(),
        ));
        // Object 8, the descendant.
        fixture.extra[0].1 = String::from_utf8_lossy(&fixture.extra[0].1)
            .replace(
                "/CIDToGIDMap",
                &format!("/W [1 1 600 2 2 600 3 3 600 4 4 {fourth} 5 5 600] /CIDToGIDMap"),
            )
            .into_bytes();
        fixture.content = "BT /F1 12 Tf 10 10 Td <00010002000300040005> Tj ET".to_string();
        fixture
    };
    for (part, clause) in [("1", "6.3.6"), ("2", "6.2.11.5")] {
        assert_eq!(widths_of(&ranged(part, "600")), [], "part {part}");
        assert_eq!(
            widths_of(&ranged(part, "500")),
            [(
                clause.to_string(),
                FindingKind::GlyphWidthInconsistent {
                    code: 4,
                    dictionary: 500,
                    program: 600
                }
            )],
            "part {part}"
        );
    }
}
