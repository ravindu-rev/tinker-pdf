//! The native provider over a root it is handed (FT-13.4,
//! `docs/design/system-fonts.md`, "The provider"): the table's faces written
//! out as font files — lone faces in nested directories, a collection, a WOFF
//! container — beside a damaged face and a file that is no font by its name,
//! searched, described and answered through the policy.
//!
//! Each test reads only the root it writes under the system's temporary
//! directory, never the machine's fonts.

mod table;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tinker_pdf::{describe_faces, FaceDescription, FontProvider, FontRequest};
use tinker_pdf_sysfonts::{Query, SkipReason, Skipped, SystemFontProvider};

/// A table of big-endian `u16`s.
fn words(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

/// A table's tag and its bytes.
type Table = ([u8; 4], Vec<u8>);

/// An sfnt of TrueType outlines holding `tables`, in tag order, each four-byte
/// aligned.
fn sfnt(tables: &[Table]) -> Vec<u8> {
    let mut sorted = tables.to_vec();
    sorted.sort_by_key(|(tag, _)| *tag);
    let mut out = 0x0001_0000u32.to_be_bytes().to_vec();
    out.extend(words(&[sorted.len() as u16, 0, 0, 0]));
    let start = 12 + 16 * sorted.len();
    let mut body = Vec::new();
    for (tag, data) in &sorted {
        out.extend_from_slice(tag);
        out.extend(0u32.to_be_bytes());
        out.extend(((start + body.len()) as u32).to_be_bytes());
        out.extend((data.len() as u32).to_be_bytes());
        body.extend_from_slice(data);
        while body.len() % 4 != 0 {
            body.push(0);
        }
    }
    out.extend(body);
    out
}

/// A `name` table of Windows US English records, `(name ID, text)`.
fn names(records: &[(u16, &str)]) -> Vec<u8> {
    let count = records.len() as u16;
    let mut out = words(&[0, count, 6 + 12 * count]);
    let mut strings = Vec::new();
    for (id, text) in records {
        let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
        out.extend(words(&[
            3,
            1,
            0x0409,
            *id,
            bytes.len() as u16,
            strings.len() as u16,
        ]));
        strings.extend(bytes);
    }
    out.extend(strings);
    out
}

/// The `OS/2`, version 4, that states what `face` does: its weight, family
/// class, PANOSE, ranges and italic bit.
fn os2(face: &FaceDescription) -> Vec<u8> {
    let mut os2 = vec![0u8; 96];
    os2[0..2].copy_from_slice(&4u16.to_be_bytes());
    os2[4..6].copy_from_slice(&face.weight_class.unwrap_or(400).to_be_bytes());
    os2[30..32].copy_from_slice(&face.family_class.unwrap_or(0).to_be_bytes());
    os2[32..42].copy_from_slice(&face.panose.unwrap_or([0; 10]));
    for (n, range) in face.unicode_ranges.unwrap_or([0; 4]).iter().enumerate() {
        os2[42 + 4 * n..46 + 4 * n].copy_from_slice(&range.to_be_bytes());
    }
    let selection: u16 = if face.italic == Some(true) { 1 } else { 0x40 };
    os2[62..64].copy_from_slice(&selection.to_be_bytes());
    for (n, range) in face.code_page_ranges.unwrap_or([0; 2]).iter().enumerate() {
        os2[78 + 4 * n..82 + 4 * n].copy_from_slice(&range.to_be_bytes());
    }
    os2
}

/// The tables of the face `face` describes: glyph 1 a triangle, drawn by
/// every character its description names, and glyph 2 blank, which a face
/// that draws nothing maps the emoticons to, as a colour face whose emoji
/// live only in its colour tables does; its names, `OS/2` and `post`.
fn tables(face: &FaceDescription) -> Vec<Table> {
    let mut glyf = words(&[1, 0, 0, 500, 700, 2]);
    glyf.extend(words(&[0]));
    glyf.extend([1, 1, 1]);
    for coordinate in [0i16, 500, -250, 0, 700, -700] {
        glyf.extend(coordinate.to_be_bytes());
    }
    glyf.push(0);
    let half = (glyf.len() / 2) as u16;

    let mut groups: Vec<(u32, u32, u32)> = face
        .drawn
        .iter()
        .map(|&(first, last)| (u32::from(first), u32::from(last), 1))
        .collect();
    if groups.is_empty() {
        groups.push((0x1F600, 0x1F64F, 2));
    }
    // A (3,10) subtable of format 13: each group's characters all one glyph.
    let mut cmap = words(&[0, 1, 3, 10, 0, 12]);
    cmap.extend(words(&[13, 0]));
    cmap.extend((16 + 12 * groups.len() as u32).to_be_bytes());
    cmap.extend(0u32.to_be_bytes());
    cmap.extend((groups.len() as u32).to_be_bytes());
    for (first, last, glyph) in groups {
        cmap.extend(first.to_be_bytes());
        cmap.extend(last.to_be_bytes());
        cmap.extend(glyph.to_be_bytes());
    }

    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    let mut hhea = vec![0u8; 36];
    hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    hhea[34..36].copy_from_slice(&3u16.to_be_bytes());
    let mut maxp = 0x0000_5000u32.to_be_bytes().to_vec();
    maxp.extend(3u16.to_be_bytes());
    let mut post = vec![0u8; 32];
    post[0..4].copy_from_slice(&0x0003_0000u32.to_be_bytes());
    post[12..16].copy_from_slice(&u32::from(face.fixed_pitch == Some(true)).to_be_bytes());

    let mut records = Vec::new();
    for (id, name) in [
        (1, &face.family),
        (2, &face.subfamily),
        (4, &face.full_name),
        (6, &face.postscript_name),
    ] {
        if let Some(name) = name {
            records.push((id, name.as_str()));
        }
    }
    vec![
        (*b"OS/2", os2(face)),
        (*b"cmap", cmap),
        (*b"glyf", glyf),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", words(&[500, 0, 500, 0, 500, 0])),
        (*b"loca", words(&[0, 0, half, half])),
        (*b"maxp", maxp),
        (*b"name", names(&records)),
        (*b"post", post),
    ]
}

/// A collection of `members`: the `ttcf` header, then each member, its
/// table offsets moved by where it now stands.
fn collection(members: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"ttcf".to_vec();
    out.extend(0x0001_0000u32.to_be_bytes());
    out.extend((members.len() as u32).to_be_bytes());
    let mut at = 12 + 4 * members.len();
    let mut placed = Vec::new();
    for member in members {
        out.extend((at as u32).to_be_bytes());
        let mut moved = member.clone();
        let count = usize::from(u16::from_be_bytes([moved[4], moved[5]]));
        for record in 0..count {
            let field = 12 + 16 * record + 8;
            let offset = u32::from_be_bytes(moved[field..field + 4].try_into().expect("four"));
            moved[field..field + 4].copy_from_slice(&(offset + at as u32).to_be_bytes());
        }
        at += moved.len();
        placed.push(moved);
    }
    for member in placed {
        out.extend(member);
    }
    out
}

/// `tables` as a WOFF 1.0 container that stores them as they are (WOFF 1.0
/// §5: a `compLength` equal to the `origLength`).
fn woff(tables: &[Table]) -> Vec<u8> {
    let mut sorted = tables.to_vec();
    sorted.sort_by_key(|(tag, _)| *tag);
    let checksum = |tag: &[u8; 4], data: &[u8]| -> u32 {
        let mut data = data.to_vec();
        if tag == b"head" {
            data[8..12].fill(0);
        }
        data.chunks(4).fold(0u32, |sum, word| {
            let mut padded = [0u8; 4];
            padded[..word.len()].copy_from_slice(word);
            sum.wrapping_add(u32::from_be_bytes(padded))
        })
    };
    let data_at = 44 + 20 * sorted.len();
    let mut entries = Vec::new();
    let mut body = Vec::new();
    let mut total = 12 + 16 * sorted.len();
    for (tag, data) in &sorted {
        entries.extend_from_slice(tag);
        entries.extend(((data_at + body.len()) as u32).to_be_bytes());
        entries.extend((data.len() as u32).to_be_bytes());
        entries.extend((data.len() as u32).to_be_bytes());
        entries.extend(checksum(tag, data).to_be_bytes());
        body.extend_from_slice(data);
        while body.len() % 4 != 0 {
            body.push(0);
        }
        total += (data.len() + 3) & !3;
    }
    let mut out = b"wOFF".to_vec();
    out.extend(0x0001_0000u32.to_be_bytes());
    out.extend(((data_at + body.len()) as u32).to_be_bytes());
    out.extend(words(&[sorted.len() as u16, 0]));
    out.extend((total as u32).to_be_bytes());
    out.extend([0u8; 24]);
    out.extend(entries);
    out.extend(body);
    out
}

/// A fresh directory under the system's temporary one, for the test `name`.
fn fresh_root(name: &str) -> PathBuf {
    let root =
        std::env::temp_dir().join(format!("tinker-pdf-sysfonts-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("the root is made");
    root
}

/// `path`, its directories made, holding `bytes`.
fn write(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("the directory is made");
    std::fs::write(path, bytes).expect("the file is written");
}

/// What [`write_root`] wrote: each face's file by its full name, and what
/// the provider is to pass over, sorted by path.
struct Written {
    files: BTreeMap<String, PathBuf>,
    skipped: Vec<Skipped>,
}

/// Writes the table's faces under `root`, checking that each file is
/// described as the table describes its face: Arial's four faces as one
/// collection, Gadugi as a WOFF container whose extension is in capitals,
/// and the rest as lone faces, a directory or more below the root; and
/// beside them two damaged files — a face cut inside its table directory,
/// whose one face then reads no table and draws nothing, and a WOFF
/// container cut short, which describes no face — and a note whose name is
/// no font's. The table's colour emoji face, which draws nothing, is passed
/// over as the first damaged file is.
fn write_root(root: &Path) -> Written {
    let faces = table::faces();
    let mut files = BTreeMap::new();
    let full = |face: &FaceDescription| face.full_name.clone().expect("a full name");

    let arial: Vec<&FaceDescription> = faces
        .iter()
        .filter(|face| face.family.as_deref() == Some("Arial"))
        .collect();
    assert_eq!(arial.len(), 4, "the table's four Arial faces");
    let members: Vec<Vec<u8>> = arial.iter().map(|face| sfnt(&tables(face))).collect();
    let ttc = collection(&members);
    let described = describe_faces(&ttc);
    for (member, face) in arial.iter().enumerate() {
        let expected = FaceDescription {
            index: member as u32,
            ..(*face).clone()
        };
        assert_eq!(described.get(member), Some(&expected), "member {member}");
    }
    let path = root.join("arial.ttc");
    write(&path, &ttc);
    for face in &arial {
        files.insert(full(face), path.clone());
    }

    let nested = ["latin", "more/deeper", "a/b/c/d", "."];
    for (at, face) in faces
        .iter()
        .filter(|face| face.family.as_deref() != Some("Arial"))
        .enumerate()
    {
        let postscript = face.postscript_name.clone().expect("a PostScript name");
        let (bytes, path) = if face.family.as_deref() == Some("Gadugi") {
            (woff(&tables(face)), root.join(format!("{postscript}.WOFF")))
        } else {
            (
                sfnt(&tables(face)),
                root.join(nested[at % nested.len()])
                    .join(format!("{postscript}.ttf")),
            )
        };
        assert_eq!(describe_faces(&bytes), vec![face.clone()], "{postscript}");
        write(&path, &bytes);
        files.insert(full(face), path);
    }

    let cut = sfnt(&tables(&faces[0]))[..40].to_vec();
    let described = describe_faces(&cut);
    assert!(
        described.len() == 1 && described[0].drawn.is_empty(),
        "one face, drawing nothing"
    );
    write(&root.join("latin/Damaged.ttf"), &cut);
    let container = woff(&tables(&faces[0]));
    let short = &container[..container.len() / 2];
    assert!(describe_faces(short).is_empty(), "no face");
    write(&root.join("latin/Damaged.woff"), short);
    write(
        &root.join("latin/README.txt"),
        b"faces for the provider's test",
    );

    let mut skipped = vec![
        Skipped {
            path: root.join("latin/Damaged.ttf"),
            reason: SkipReason::DrawsNothing,
        },
        Skipped {
            path: root.join("latin/Damaged.woff"),
            reason: SkipReason::NoFace,
        },
        Skipped {
            path: files["Noto Color Emoji"].clone(),
            reason: SkipReason::DrawsNothing,
        },
    ];
    skipped.sort_by(|a, b| a.path.cmp(&b.path));
    Written { files, skipped }
}

/// What `provider` passed over, sorted by path.
fn skipped(provider: &SystemFontProvider) -> Vec<Skipped> {
    let mut skipped = provider.skipped();
    skipped.sort_by(|a, b| a.path.cmp(&b.path));
    skipped
}

/// What `bytes` describe as: its one face, which must be a lone face.
fn lone_face(bytes: &[u8]) -> FaceDescription {
    let mut described = describe_faces(bytes);
    assert_eq!(described.len(), 1, "a lone face");
    described.pop().expect("one face")
}

/// **A root of faces answers as the policy table does** (FT-13.4): over a
/// root holding the table's faces as font files — lone faces in nested
/// directories, a collection, a WOFF container — two damaged files and a file
/// that is no font by its name, the provider answers every row of
/// `policy_table.rs` with the face the row names, as a lone face whose
/// bytes describe as that face, a collection's member written out whole;
/// names the damaged files and the face that draws nothing, and nothing
/// else; and answers a document's request through `FontProvider`, a face
/// read once and kept.
#[test]
fn a_root_of_faces_answers_as_the_policy_table_does() {
    let root = fresh_root("table");
    let written = write_root(&root);
    let faces = table::faces();
    let provider = SystemFontProvider::new(vec![root.clone()]);

    let rows = table::rows();
    let mut wrong = Vec::new();
    for (what, query, expected) in &rows {
        let got = provider.answer(query).map(|bytes| lone_face(&bytes));
        let want = expected.map(|name| {
            let face = faces
                .iter()
                .find(|face| face.full_name.as_deref() == Some(name))
                .expect("the row's face is the table's");
            FaceDescription {
                index: 0,
                ..face.clone()
            }
        });
        if got != want {
            wrong.push(format!(
                "{what}: {query:?} answered {:?}, not {expected:?}",
                got.map(|face| face.full_name)
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {} rows:\n{}",
        wrong.len(),
        rows.len(),
        wrong.join("\n")
    );

    assert_eq!(skipped(&provider), written.skipped);

    // A document's request, through the trait the engine asks: a face read
    // once and kept, and the same answer for the same request.
    let request = FontRequest {
        base_font: "Arial,Bold".to_string(),
        ..FontRequest::default()
    };
    let first = provider.substitute(&request).expect("Arial Bold");
    assert_eq!(
        lone_face(&first).full_name.as_deref(),
        Some("Arial Bold"),
        "{}",
        written.files["Arial Bold"].display()
    );
    let again = provider.substitute(&request).expect("again");
    assert!(Arc::ptr_eq(&first, &again), "kept, not read again");
    let symbol = FontRequest {
        base_font: "UnknownDingbats".to_string(),
        symbolic: true,
        ..FontRequest::default()
    };
    assert_eq!(provider.substitute(&symbol), None, "declined");
    let _ = std::fs::remove_dir_all(&root);
}

/// **The search waits for the first request, and a face gone from its file
/// is passed over**: a provider made before its root holds anything finds
/// what the root holds at the first request; a face whose file is removed
/// after the search is dropped when it is first chosen, its file named, and
/// the request answered as though it had never been found.
#[test]
fn a_face_gone_from_its_file_is_passed_over_and_named() {
    let root = fresh_root("gone");
    std::fs::remove_dir_all(&root).expect("the root is removed");
    let provider = SystemFontProvider::new(vec![root.clone()]);
    let written = write_root(&root);

    let regular = Query {
        name: "TimesNewRomanPSMT".to_string(),
        ..Query::default()
    };
    let times = written.files["Times New Roman"].clone();
    assert_eq!(
        skipped(&provider),
        written.skipped,
        "the first request searches"
    );
    std::fs::remove_file(&times).expect("the face is removed");
    let answer = provider.answer(&regular).expect("the family's other face");
    assert_eq!(
        lone_face(&answer).full_name.as_deref(),
        Some("Times New Roman Bold")
    );
    let gone = Skipped {
        path: times,
        reason: SkipReason::Unreadable(std::io::ErrorKind::NotFound),
    };
    assert_eq!(
        provider.skipped().last(),
        Some(&gone),
        "named after what the search passed over"
    );
    assert_eq!(skipped(&provider).len(), written.skipped.len() + 1);
    let _ = std::fs::remove_dir_all(&root);
}

/// A page drawing one code in `/F0`, the font dictionary `font` as object 5
/// and `more` as objects 6 on, written by hand: the builder embeds every font
/// it writes, and these fonts are a document's own that embed nothing.
fn font_page(font: &str, more: &[String]) -> Vec<u8> {
    let content = "BT /F0 24 Tf 20 40 Td <0001> Tj ET";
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

/// A font descriptor of `flags`, stating the PANOSE `panose` (twelve bytes,
/// the family class first, in hexadecimal) where there is one.
fn descriptor(flags: u32, panose: Option<&str>) -> String {
    let style = panose.map_or(String::new(), |panose| {
        format!(" /Style << /Panose <{panose}> >>")
    });
    format!(
        "<< /Type /FontDescriptor /FontName /UnknownFace /Flags {flags} \
         /FontBBox [0 -200 1000 800] /ItalicAngle 0 /Ascent 800 /Descent -200 \
         /CapHeight 700 /StemV 80{style} >>"
    )
}

/// A page of a Type 0 font of `/Identity-H`, embedding nothing, over a
/// CIDFontType2 in `Adobe`-`ordering` whose descriptor is `descriptor`, and
/// whose `/ToUnicode` maps codes 1 on to `text`, one UTF-16BE unit each,
/// where there is any text.
fn composite_page(ordering: &str, descriptor: String, text: &[&str]) -> Vec<u8> {
    let mapped = if text.is_empty() {
        ""
    } else {
        " /ToUnicode 8 0 R"
    };
    let mut more = vec![
        format!(
            "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /UnknownFace \
             /CIDSystemInfo << /Registry (Adobe) /Ordering ({ordering}) /Supplement 0 >> \
             /FontDescriptor 7 0 R /DW 1000 >>"
        ),
        descriptor,
    ];
    if !text.is_empty() {
        let mut body = format!(
            "/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n\
             1 begincodespacerange <0000> <FFFF> endcodespacerange\n\
             {} beginbfchar\n",
            text.len()
        );
        for (at, unit) in text.iter().enumerate() {
            body.push_str(&format!("<{:04X}> <{unit}>\n", at + 1));
        }
        body.push_str("endbfchar\nendcmap CMapName currentdict /CMap defineresource pop end end");
        more.push(format!(
            "<< /Length {} >>\nstream\n{body}\nendstream",
            body.len()
        ));
    }
    font_page(
        &format!(
            "<< /Type /Font /Subtype /Type0 /BaseFont /UnknownFace /Encoding /Identity-H \
             /DescendantFonts [6 0 R]{mapped} >>"
        ),
        &more,
    )
}

/// A page of a simple TrueType font named `name`, embedding nothing, in
/// WinAnsiEncoding, stating widths for codes 65 to 90, whose descriptor is
/// `descriptor`.
fn simple_page(name: &str, descriptor: String) -> Vec<u8> {
    font_page(
        &format!(
            "<< /Type /Font /Subtype /TrueType /BaseFont /{name} /Encoding /WinAnsiEncoding \
             /FirstChar 65 /LastChar 90 /Widths [{}] /FontDescriptor 6 0 R >>",
            ["600"; 26].join(" ")
        ),
        &[descriptor],
    )
}

/// A host provider that answers as the system's provider answers and notes
/// the full name of each face it hands over, `None` for a request it
/// declines.
struct Noted {
    provider: SystemFontProvider,
    answers: std::sync::Mutex<Vec<Option<String>>>,
}

impl FontProvider for Noted {
    fn substitute(&self, request: &FontRequest) -> Option<Arc<Vec<u8>>> {
        let answer = self.provider.substitute(request);
        let name = answer.as_ref().and_then(|bytes| lone_face(bytes).full_name);
        if let Ok(mut answers) = self.answers.lock() {
            answers.push(name);
        }
        answer
    }
}

/// **A document's font resolves through its collection, its script and its
/// PANOSE** (FT-13.6): over a root holding the table's faces, each page's
/// font, which embeds nothing, is drawn with the face the policy finds from
/// what its dictionary says — a Japan1 font's collection, sans and serif, to
/// its region's defaults; an `Identity` font's `/ToUnicode` text to its
/// script's chain; a font whose text is digits and stops, no script's, and a
/// simple Latin font that states its style, to the face its PANOSE or its
/// flags are likest, and a simple Latin font that states none to the Latin
/// chain. An `Identity` font with no `/ToUnicode`, whose face the engine
/// could read only by CID, is declined. The provider is the host's, asked
/// before any bundled face, so the default and the `bundled-fonts` builds
/// answer alike.
#[test]
fn a_document_font_resolves_through_its_collection_script_and_panose() {
    let root = fresh_root("documents");
    write_root(&root);
    let noted = Arc::new(Noted {
        provider: SystemFontProvider::new(vec![root.clone()]),
        answers: std::sync::Mutex::new(Vec::new()),
    });
    // `sFamilyClass`, then the ten PANOSE digits: the table's Times New
    // Roman's and Courier New's.
    let times = "010502020603050405020304";
    let courier = "020502070309020205020404";
    let cases: Vec<(&str, Vec<u8>, Option<&str>)> = vec![
        (
            "a Japan1 font, sans serif",
            composite_page("Japan1", descriptor(4, None), &["3042", "4E2D"]),
            Some("Noto Sans CJK JP"),
        ),
        (
            "a Japan1 font, serif",
            composite_page("Japan1", descriptor(6, None), &["3042", "4E2D"]),
            Some("MS Mincho"),
        ),
        (
            "Thai text in an Identity font",
            composite_page("Identity", descriptor(32, None), &["0E01", "0E02"]),
            Some("Noto Sans Thai"),
        ),
        (
            "Hebrew text in an Identity font",
            composite_page("Identity", descriptor(4, None), &["05D0", "05D1"]),
            Some("Noto Sans Hebrew"),
        ),
        (
            "digits and stops in an Identity font, by its PANOSE",
            composite_page(
                "Identity",
                descriptor(32, Some(times)),
                &["0030", "0031", "002E"],
            ),
            Some("Times New Roman"),
        ),
        (
            "a simple Latin font by its PANOSE, not the Latin chain",
            simple_page("UnknownSerif", descriptor(34, Some(times))),
            Some("Times New Roman"),
        ),
        (
            "a simple Latin font by its fixed-pitch and serif flags",
            simple_page("UnknownMono", descriptor(35, None)),
            Some("Courier New"),
        ),
        (
            "a simple Latin font by a monospaced PANOSE",
            simple_page("UnknownCode", descriptor(33, Some(courier))),
            Some("Courier New"),
        ),
        (
            "a simple Latin font that states no style, by the Latin chain",
            simple_page("UnknownSans", descriptor(32, None)),
            Some("Segoe UI"),
        ),
        (
            "an Identity font with no text, which only a CID could read",
            composite_page("Identity", descriptor(32, None), &[]),
            None,
        ),
    ];
    let mut wrong = Vec::new();
    for (what, bytes, expected) in &cases {
        if let Ok(mut answers) = noted.answers.lock() {
            answers.clear();
        }
        let doc = tinker_pdf::Document::open(bytes.clone())
            .expect("it opens")
            .with_fonts(noted.clone());
        let _ = doc
            .page(0)
            .expect("a page")
            .render(&tinker_pdf::RenderOptions::default());
        let answers = noted.answers.lock().expect("not poisoned").clone();
        if answers != [expected.map(str::to_string)] {
            wrong.push(format!("{what}: answered {answers:?}, not {expected:?}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {} documents:\n{}",
        wrong.len(),
        cases.len(),
        wrong.join("\n")
    );
    let _ = std::fs::remove_dir_all(&root);
}
