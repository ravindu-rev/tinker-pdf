//! What each limit stops of what is read of a document for what it says, of its searches and
//! of its artworks in three dimensions.

use tinker_pdf::verdict::{SignatureCheck, Unchecked};
use tinker_pdf::{
    CompareWarning, DocumentSearchOptions, IndexError, IndexOptions, MathOptions, MathWarning,
    ModelOptions, ModelWarning, OpenOptions, Page, RenderOptions, RenderWarning, StructureWarning,
    TableOptions, TableWarning, TextIndex, TrustAnchors, UnsearchedReason,
};

use super::artworks::{cube, group, model, moved, Matrix, HERE};
use super::files::{object, one_page, stream};
use super::{artworks, opened, Case};

/// The first page of `file`.
fn page(file: &[u8], options: &OpenOptions) -> Page {
    opened(file, options).page(0).expect("it has a page")
}

/// A page of this content, in three of the faces that everybody has.
fn drawn(content: &str) -> Vec<u8> {
    let face = |name: &str| format!("<< /Type /Font /Subtype /Type1 /BaseFont /{name} >>");
    let fonts = format!(
        "/F1 {} /I {} /S {}",
        face("Helvetica"),
        face("Times-Italic"),
        face("Symbol")
    );
    let entries = format!("/Resources << /Font << {fonts} >> >> /Contents 4 0 R");
    one_page("", &entries, vec![stream("", content.as_bytes())])
}

/// So many bytes of a text.
fn long(bytes: usize) -> String {
    "n".repeat(bytes)
}

// ---- what a listing copies ------------------------------------------------------------------

/// A page with a note.
fn noted() -> Vec<u8> {
    let says = long(1_000);
    let note = format!("<< /Type /Annot /Subtype /Text /Rect [0 0 9 9] /Contents ({says}) >>");
    one_page("", &format!("/Annots [{note}]"), Vec::new())
}

/// A document of a file that says what it is.
fn associated() -> Vec<u8> {
    let says = long(1_000);
    let file = format!(
        "<< /Type /Filespec /F (a.csv) /UF (a.csv) /Desc ({says}) /AFRelationship /Data \
         /EF << /F 5 0 R >> >>"
    );
    let data = stream("/Type /EmbeddedFile", b"1");
    one_page("/AF [4 0 R]", "", vec![object(file), data])
}

/// A document that is for a press whose name is long.
fn intended() -> Vec<u8> {
    let press = long(1_000);
    let intent = format!(
        "<< /Type /OutputIntent /S /GTS_PDFX /OutputConditionIdentifier (none) \
         /OutputCondition ({press}) >>"
    );
    one_page(&format!("/OutputIntents [{intent}]"), "", Vec::new())
}

/// A page with a part of it that is a drawing of some name.
fn measured() -> Vec<u8> {
    let name = long(1_000);
    let part = format!("<< /Type /Viewport /BBox [0 0 100 100] /Name ({name}) >>");
    one_page("", &format!("/VP [{part}]"), Vec::new())
}

// ---- structure ------------------------------------------------------------------------------

/// A page of one paragraph, `elements` in number, each with `own` among its entries.
fn structured(elements: usize, own: &str, more: Vec<Vec<u8>>) -> Vec<u8> {
    let element = format!("<< /Type /StructElem /S /P /P 4 0 R /Pg 3 0 R {own} >>");
    let kids = format!("{element} ").repeat(elements);
    let root = format!("<< /Type /StructTreeRoot /K [{kids}] >>");
    let mut objects = vec![object(root)];
    objects.extend(more);
    let catalog = "/MarkInfo << /Marked true >> /StructTreeRoot 4 0 R";
    one_page(catalog, "", objects)
}

fn structure_says(file: &[u8], options: &OpenOptions, one: fn(&StructureWarning) -> bool) -> bool {
    let tree = opened(file, options).structure();
    tree.expect("it is tagged").warnings.iter().any(one)
}

fn values_capped(file: &[u8], options: &OpenOptions) -> bool {
    structure_says(file, options, |warning| {
        matches!(warning, StructureWarning::ValuesCapped)
    })
}

fn bytes_capped(file: &[u8], options: &OpenOptions) -> bool {
    structure_says(file, options, |warning| {
        matches!(warning, StructureWarning::BytesCapped { .. })
    })
}

// ---- what a page draws ----------------------------------------------------------------------

/// A table of four cells, six lines.
fn ruled() -> Vec<u8> {
    let mut content = String::new();
    for at in [20, 60, 100] {
        content += &format!("20 {at} m 100 {at} l S {at} 20 m {at} 100 l S ");
    }
    drawn(&content)
}

/// So many lines, one over the other.
fn lined(lines: usize) -> Vec<u8> {
    let line = |at: usize| format!("20 {:.3} m 180 {0:.3} l S\n", at as f64 / 100.0);
    drawn(&(0..lines).map(line).collect::<String>())
}

fn has_too_many_rules(file: &[u8], options: &OpenOptions) -> bool {
    let found = page(file, options).inferred_tables(&TableOptions::default());
    let is_one = |warning: &TableWarning| matches!(warning, TableWarning::TooManyRules { .. });
    found.warnings.iter().any(is_one)
}

/// A table of two cells in the first cell of another.
fn nested_tables() -> Vec<u8> {
    let mut content = String::from("0.5 w\n");
    for (x0, line, x1, y0, y1) in [(10, 150, 190, 10, 190), (20, 80, 140, 20, 180)] {
        content += &format!("{x0} {y0} {} {} re S\n", x1 - x0, y1 - y0);
        content += &format!("{line} {y0} m {line} {y1} l S\n");
        content += &format!("BT /F1 10 Tf {} 100 Td (r) Tj ET\n", line + 10);
    }
    drawn(&(content + "BT /F1 10 Tf 30 100 Td (l) Tj ET\n"))
}

fn has_one_too_deep(file: &[u8], options: &OpenOptions) -> bool {
    let found = page(file, options).inferred_tables(&TableOptions::default());
    let cells = found.tables.iter().flat_map(|table| &table.warnings);
    let mut said = found.warnings.iter().chain(cells);
    said.any(|warning| *warning == TableWarning::NestedLattice)
}

/// So many squares, none beside another.
fn squares(count: usize) -> Vec<u8> {
    let square = |at: usize| format!("{} {} 0.5 0.5 re f\n", at % 200, at / 200 * 2);
    drawn(&(0..count).map(square).collect::<String>())
}

fn has_too_many_blocks(file: &[u8], options: &OpenOptions) -> bool {
    let model = page(file, options).text_model(&ModelOptions::default());
    let is_one = |said: &ModelWarning| matches!(said, ModelWarning::TooManyVectorBlocks { .. });
    model.warnings.iter().any(is_one)
}

/// A formula of so many glyphs: a letter in one, a sign, a letter, and so on.
fn formula(glyphs: usize) -> Vec<u8> {
    let glyph = |at: usize| match at % 2 {
        0 => "/I 0.05 Tf (x) Tj ",
        _ => "/S 0.05 Tf (\\316) Tj ",
    };
    let row: String = (0..glyphs).map(glyph).collect();
    drawn(&format!("BT 1 0 0 1 5 100 Tm {row}ET"))
}

/// `x∈y` in so many brackets.
fn bracketed(times: usize) -> Vec<u8> {
    let (open, close) = ("\\(".repeat(times), "\\)".repeat(times));
    let inside = "/I 1 Tf (x) Tj /S 1 Tf (\\316) Tj /I 1 Tf (y) Tj";
    drawn(&format!(
        "BT 1 0 0 1 5 100 Tm /F1 1 Tf ({open}) Tj {inside} /F1 1 Tf ({close}) Tj ET"
    ))
}

fn mathematics_says(file: &[u8], options: &OpenOptions, one: fn(&MathWarning) -> bool) -> bool {
    let zones = page(file, options).math(&MathOptions::default());
    assert!(!zones.is_empty(), "it has a formula");
    zones.iter().flat_map(|zone| &zone.warnings).any(one)
}

fn is_not_read(file: &[u8], options: &OpenOptions) -> bool {
    mathematics_says(file, options, |said| {
        matches!(said, MathWarning::ZoneTooLarge { .. })
    })
}

fn is_too_deep(file: &[u8], options: &OpenOptions) -> bool {
    mathematics_says(file, options, |said| {
        matches!(said, MathWarning::NestedTooDeep)
    })
}

// ---- verdicts -------------------------------------------------------------------------------

/// A document that is signed.
fn signed() -> Vec<u8> {
    include_bytes!("../signature_support/ecdsa-p256.pdf").to_vec()
}

/// The same with an update that has `count` signatures besides, each over a range that begins
/// as the first one's does and ends in a place of its own.
fn signed_often(count: usize) -> Vec<u8> {
    let alone = signed();
    let find = |what: &[u8]| {
        let mut windows = alone.windows(what.len());
        windows.rposition(|at| at == what).expect("it is there") + what.len()
    };
    let open = find(b"/Contents <") - 1;
    let close = alone[open..].iter().position(|byte| *byte == b'>');
    let close = open + close.expect("its end") + 1;
    let before = String::from_utf8_lossy(&alone[find(b"startxref")..]).into_owned();
    let before = before.split_whitespace().next().expect("an offset");
    let fields: String = (0..count)
        .map(|at| format!("{} 0 R ", 7 + 2 * at))
        .collect();

    let written = |length: usize| {
        let mut out = alone.clone();
        let mut table = String::from("xref\n1 1\n");
        let mut add = |table: &mut String, number: usize, object: &str| {
            *table += &format!("{:010} 00000 n \n", out.len());
            out.extend(format!("{number} 0 obj\n<< {object} >>\nendobj\n").into_bytes());
        };
        let form = format!("<< /Fields [4 0 R {fields}] /SigFlags 3 >>");
        let catalog = format!("/Type /Catalog /Pages 2 0 R /AcroForm {form}");
        add(&mut table, 1, &catalog);
        table += &format!("7 {}\n", 2 * count);
        for at in 0..count {
            let (field, last) = (7 + 2 * at, length.saturating_sub(close + at));
            let value = format!("/FT /Sig /T (S{at}) /V {} 0 R", field + 1);
            add(&mut table, field, &value);
            let range = format!("[0000000000 {open:010} {close:010} {last:010}]");
            let signature = format!(
                "/Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached \
                 /ByteRange {range} /Contents <00>"
            );
            add(&mut table, field + 1, &signature);
        }
        let (at, size) = (out.len(), 7 + 2 * count);
        out.extend(table.into_bytes());
        let trailer = format!("trailer\n<< /Size {size} /Root 1 0 R /Prev {before} >>\n");
        out.extend(format!("{trailer}startxref\n{at}\n%%EOF\n").into_bytes());
        out
    };
    // Every number is of ten digits, so that what it is moves nothing.
    written(written(0).len())
}

/// Whether there is a signature that nothing was left to verify by.
fn is_not_verified(file: &[u8], options: &OpenOptions) -> bool {
    let verdicts = opened(file, options).verify_signatures(&TrustAnchors::new(), None);
    let left = SignatureCheck::NotChecked(Unchecked::TooMuchToVerify);
    verdicts.iter().any(|verdict| verdict.signature == left)
}

// ---- words ----------------------------------------------------------------------------------

/// `files` attached to a document of one page.
fn attached(files: &[Vec<u8>]) -> Vec<u8> {
    let mut names = String::new();
    let mut objects = Vec::new();
    for (at, file) in files.iter().enumerate() {
        let own = 5 + 2 * at;
        names += &format!("(f{at:04}) {own} 0 R ");
        objects.push(object(format!(
            "<< /Type /Filespec /F (f{at:04}.pdf) /EF << /F {} 0 R >> >>",
            own + 1
        )));
        objects.push(stream("/Type /EmbeddedFile", file));
    }
    objects.insert(0, object(format!("<< /Names [{names}] >>")));
    one_page("/Names << /EmbeddedFiles 4 0 R >>", "", objects)
}

/// A document in a document, so many of them.
fn within_one_another(levels: usize) -> Vec<u8> {
    let inmost = drawn("BT /F1 12 Tf 20 100 Td (word) Tj ET");
    (0..levels).fold(inmost, |file, _| attached(&[file]))
}

fn leaves_out(file: &[u8], options: &OpenOptions, why: UnsearchedReason) -> bool {
    let wanted = DocumentSearchOptions::default();
    let mut search = opened(file, options).search("word", &wanted);
    let _ = search.by_ref().count();
    search.unsearched().iter().any(|left| left.reason == why)
}

/// Two pages of three words each.
fn worded() -> Vec<u8> {
    let page = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R \
                /Resources << /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica \
                >> >> >> >>";
    super::files::pdf(&[
        object("<< /Type /Catalog /Pages 2 0 R >>"),
        object("<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>"),
        object(page),
        stream("", b"BT /F1 12 Tf 20 100 Td (one two three) Tj ET"),
        object(page),
    ])
}

fn is_not_indexed(file: &[u8], options: &OpenOptions) -> bool {
    let mut index = TextIndex::new(&IndexOptions::default());
    let added = index.add(&opened(file, options));
    added == Err(IndexError::TooManyWords)
}

fn is_not_compared_whole(file: &[u8], options: &OpenOptions) -> bool {
    let document = opened(file, options);
    let compared = document.compare_text(&document).expect("it is read");
    let is_one = |said: &CompareWarning| matches!(said, CompareWarning::TooManyWords { .. });
    compared.warnings.iter().any(is_one)
}

// ---- artworks -------------------------------------------------------------------------------

/// A page with this artwork, whose stream has `own` among its entries.
fn artwork(own: &str, scene: &[u8]) -> Vec<u8> {
    let annotation = "<< /Type /Annot /Subtype /3D /Rect [20 20 180 180] /3DD 5 0 R \
                      /3DA << /A /PO >> >>";
    let entries = format!("/Type /3D /Subtype /U3D {own}");
    let more = vec![object(annotation), stream(&entries, scene)];
    one_page("", "/Annots [4 0 R]", more)
}

/// A cube.
fn cubed() -> Vec<u8> {
    let mut blocks = vec![model("Cube", &[("", HERE)], "Cube")];
    blocks.extend(cube("Cube", 2.0, &[&["Red"]]).blocks());
    blocks.extend(artworks::paint("Red", [1.0, 0.0, 0.0]));
    artwork("", &artworks::file(&blocks))
}

/// A mesh that is told a corner after another, which takes steps to put together, and a node
/// that shows it.
fn meshed() -> Vec<u8> {
    let alone: &[u8] = include_bytes!("../../../../fuzz/corpus/u3d/mesh-not-compressed");
    let header = u32::from_le_bytes([alone[4], alone[5], alone[6], alone[7]]);
    let blocks = alone[12 + header as usize..].to_vec();
    let node = model("Mesh", &[("", HERE)], "Mesh");
    artwork("", &artworks::file(&[node, blocks]))
}

/// A node that hangs from another twice, that from a third, and so on.
fn doubled(levels: u32) -> Vec<u8> {
    let name = |level: u32| format!("Group {level}");
    let mut blocks = vec![group(name(0), &[("", HERE)])];
    for level in 1..=levels {
        let above = name(level - 1);
        let beside: Matrix = moved([0.0, 0.0, 1.0]);
        blocks.push(group(name(level), &[(&*above, HERE), (&*above, beside)]));
    }
    artwork("", &artworks::file(&blocks))
}

/// An artwork with a view of a long name.
fn viewed() -> Vec<u8> {
    let name = long(1_000);
    artwork(
        &format!("/VA [<< /Type /3DView /XN ({name}) >>]"),
        &artworks::file(&[]),
    )
}

/// Whether the page tells of an artwork that is not there, or not whole, for this reason.
fn artwork_wants(file: &[u8], options: &OpenOptions, why: &str) -> bool {
    let warnings = page(file, options)
        .render(&RenderOptions::default())
        .warnings;
    warnings.iter().any(|warning| match warning {
        RenderWarning::IncompleteArtwork { reason, .. } => reason == why,
        RenderWarning::UndrawnArtwork { reason, .. } => reason == why,
        _ => false,
    })
}

pub fn cases() -> Vec<Case> {
    vec![
        Case::lower(
            "reading.max_annotation_bytes",
            100,
            noted,
            |file, options| page(file, options).annotation_list().incomplete > 0,
        ),
        Case::lower(
            "reading.max_structure_values",
            2,
            || structured(1, "/A [0 0 0]", Vec::new()),
            values_capped,
        ),
        // One array of 65 536, which is read for each of seventeen elements: past a million.
        Case::higher(
            "reading.max_structure_values",
            1 << 21,
            || {
                structured(
                    17,
                    "/A 5 0 R",
                    vec![object(format!("[{}]", "0 ".repeat(1 << 16)))],
                )
            },
            values_capped,
        ),
        Case::lower(
            "reading.max_structure_bytes",
            100,
            || structured(1, &format!("/Alt ({})", long(1_000)), Vec::new()),
            bytes_capped,
        ),
        Case::lower(
            "reading.max_associated_file_bytes",
            100,
            associated,
            |file, options| {
                opened(file, options)
                    .associated_files()
                    .iter()
                    .any(|file| file.incomplete)
            },
        ),
        Case::lower(
            "reading.max_output_intent_bytes",
            100,
            intended,
            |file, options| {
                opened(file, options)
                    .output_intents()
                    .iter()
                    .any(|intent| intent.incomplete)
            },
        ),
        Case::lower(
            "reading.max_measure_bytes",
            100,
            measured,
            |file, options| {
                page(file, options)
                    .viewports()
                    .iter()
                    .any(|part| part.incomplete)
            },
        ),
        Case::lower("reading.max_table_rules", 5, ruled, has_too_many_rules),
        Case::higher(
            "reading.max_table_rules",
            1 << 15,
            || lined((1 << 14) + 1),
            has_too_many_rules,
        ),
        Case::lower(
            "reading.max_table_depth",
            1,
            nested_tables,
            has_one_too_deep,
        ),
        Case::lower(
            "reading.max_vector_blocks",
            2,
            || squares(3),
            has_too_many_blocks,
        ),
        Case::higher(
            "reading.max_vector_blocks",
            1 << 15,
            || squares((1 << 14) + 1),
            has_too_many_blocks,
        ),
        Case::lower("reading.max_math_glyphs", 4, || formula(5), is_not_read),
        Case::higher(
            "reading.max_math_glyphs",
            1 << 13,
            || formula((1 << 12) + 1),
            is_not_read,
        ),
        Case::lower("reading.max_math_depth", 3, || bracketed(5), is_too_deep),
        Case::lower("reading.max_judged_multiple", 0, noted, |file, options| {
            !opened(file, options).validate_pdfa().unreached.is_empty()
        }),
        Case::lower(
            "reading.max_signature_work_multiple",
            0,
            signed,
            is_not_verified,
        ),
        Case::higher(
            "reading.max_signature_work_multiple",
            1 << 10,
            || signed_often(100),
            is_not_verified,
        ),
        Case::lower(
            "search.max_attachment_depth",
            1,
            || within_one_another(2),
            |file, options| leaves_out(file, options, UnsearchedReason::TooDeep),
        ),
        Case::higher(
            "search.max_attachment_depth",
            5,
            || within_one_another(5),
            |file, options| leaves_out(file, options, UnsearchedReason::TooDeep),
        ),
        Case::lower(
            "search.max_attachment_bytes",
            100,
            || within_one_another(1),
            |file, options| leaves_out(file, options, UnsearchedReason::TooLarge),
        ),
        Case::lower(
            "search.max_searched_attachments",
            1,
            || attached(&[drawn(""), drawn("")]),
            |file, options| leaves_out(file, options, UnsearchedReason::TooMany),
        ),
        Case::higher(
            "search.max_searched_attachments",
            257,
            || attached(&vec![drawn(""); 257]),
            |file, options| leaves_out(file, options, UnsearchedReason::TooMany),
        ),
        Case::lower("search.max_document_words", 5, worded, is_not_indexed),
        Case::lower(
            "search.max_compared_words",
            3,
            worded,
            is_not_compared_whole,
        ),
        Case::lower("artwork.max_artwork_bytes", 100, viewed, |file, options| {
            page(file, options)
                .artworks()
                .iter()
                .any(|artwork| artwork.incomplete)
        }),
        Case::lower(
            "artwork.max_instances",
            3,
            || doubled(2),
            |file, options| artwork_wants(file, options, "TooManyPlaces"),
        ),
        Case::higher(
            "artwork.max_instances",
            1 << 20,
            || doubled(18),
            |file, options| artwork_wants(file, options, "TooManyPlaces"),
        ),
        Case::lower("artwork.max_decoded_bytes", 16, cubed, |file, options| {
            artwork_wants(file, options, "TooLarge")
        }),
        Case::lower("artwork.max_decode_steps", 1, meshed, |file, options| {
            artwork_wants(file, options, "TooLong")
        }),
        Case::lower("artwork.max_drawn_samples", 0, cubed, |file, options| {
            artwork_wants(file, options, "TooLong")
        }),
    ]
}
