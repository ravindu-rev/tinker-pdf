//! **The fallback faces are the census's, the files `THIRDPARTY.md` records,
//! and every table of each is the published face's** (FT-02.4; ruling 23's
//! FT-01.8 rows; `docs/design/fallback-faces.md`, "The storage form, and where
//! the faces live").
//!
//! Each face is a Noto face as its upstream publishes it, made WOFF2 by the
//! reference encoder. No outside program vouches for the bytes:
//! [`each_fallback_face_holds_every_table_of_the_published_face`] unpacks each
//! file with the engine's own `woff.rs` and holds what it gives back to the
//! published face, through `fallback_tables.tsv` beside this file — each
//! published table's tag, length and SHA-256, each published face's version,
//! table count and the two `head` fields WOFF2 §5 has a coder rewrite, and a
//! digest of every glyph as the engine's `glyf` reader reads it. Every table
//! but `glyf` and `loca` is held byte for byte, and those two by the glyphs
//! they give: §5.1 transforms them, and the `glyf` a decoder reconstructs
//! need not be the published bytes. Two things differ, each by §5, and
//! nothing else: bit 11 of `head`'s flags, which an encoder MUST set, is set;
//! and `head`'s `checkSumAdjustment` is the one a decoder MUST recalculate for
//! the font it assembles. §5 also has an encoder remove a `DSIG` table, and
//! the hold expects one gone, but no published face here carries one. The
//! font data are the published faces' apart from the compression.
//!
//! [`each_group_carries_the_census_faces`] holds the faces each group's
//! feature carries to FT-02.2's census, `fallback_coverage.tsv`: its faces,
//! their stored bytes, and the bytes its `group` row says the group adds.
//! [`each_fallback_face_hashes_to_the_sha256_thirdparty_records`] holds each
//! compiled-in file to the SHA-256 `THIRDPARTY.md` records for it.
//!
//! The record is the published faces', and
//! [`the_record_is_the_published_faces`] holds it to them wherever
//! `TINKER_FALLBACK_FACES` names a directory holding them — the census's
//! directory (`docs/design/fallback-faces.md`, "The census") — each published
//! file first held to the SHA-256 `THIRDPARTY.md` records for it. It prints
//! [`RAN`], or [`SKIPPED`] where the variable names no directory.
//! [`fallback_face_tables`], ignored, prints the record's rows from the
//! published faces:
//!
//! ```text
//! TINKER_FALLBACK_FACES=<directory> cargo test -p tinker-pdf --features fallback-fonts --test fallback_tables -- --ignored fallback_face_tables --exact --nocapture
//! ```
//!
//! The file compiles to nothing without a fallback group's feature: a build
//! without the faces has nothing here to hold. With some of the seven, it
//! holds the faces those carry.

#![cfg(any(
    feature = "fallback-scripts",
    feature = "fallback-scripts-limited",
    feature = "fallback-scripts-historic",
    feature = "fallback-emoji",
    feature = "fallback-math",
    feature = "fallback-music",
    feature = "fallback-symbols",
))]

use std::path::{Path, PathBuf};

use tinker_pdf_crypto::sha2::sha256;
use tinker_pdf_font::bundled::{fallback_faces, FallbackFace};
use tinker_pdf_font::{glyf, woff, Segment, Sfnt};

/// Printed when the record was held to the published faces: a skipped
/// check exits 0 and reads like a pass, so a run without this line proves
/// nothing about them.
const RAN: &str = "fallback-tables: RAN";

/// Printed when there were no published faces to hold the record to.
const SKIPPED: &str = "fallback-tables: SKIPPED";

/// The published faces' record, beside this file.
const RECORD: &str = include_str!("fallback_tables.tsv");

/// FT-02.2's census, beside this file: its `storage` rows name each
/// candidate's file, family, group, bytes and upstream, and its `group` rows
/// each group's faces and bytes.
const CENSUS: &str = include_str!("fallback_coverage.tsv");

/// The head of the record's `face` rows.
const FACE_HEAD: &str = "face\tfile\tsfnt_version\ttables\tchecksum_adjustment\tflags";

/// The head of the record's `table` rows.
const TABLE_HEAD: &str = "table\tfile\ttag\tlength\tsha256";

/// The head of the record's `outlines` rows.
const OUTLINES_HEAD: &str = "outlines\tfile\tglyphs\tsha256";

/// `head`.
const HEAD: [u8; 4] = *b"head";

/// `glyf`, which WOFF2 §5.1 transforms.
const GLYF: [u8; 4] = *b"glyf";

/// `loca`, which WOFF2 §5.1 transforms with `glyf`.
const LOCA: [u8; 4] = *b"loca";

/// `DSIG`, which WOFF2 §5 has an encoder remove: "the compliant WOFF2
/// encoder MUST remove the DSIG table from an input font data".
const DSIG: [u8; 4] = *b"DSIG";

/// Bit 11 of `head`'s flags, which WOFF2 §5 has an encoder set "to indicate
/// that a recreated font file was subjected to lossless modifying
/// transform".
const LOSSLESS_TRANSFORM: u16 = 1 << 11;

/// The sfnt whole-font checksum every font sums to, `checkSumAdjustment`
/// included.
const WHOLE_FONT_SUM: u32 = 0xB1B0_AFBA;

/// A simple glyph's point flags that say what the point is, rather than how
/// its coordinates are packed: `ON_CURVE_POINT` and `OVERLAP_SIMPLE`.
const POINT_FLAGS: u8 = 0x01 | 0x40;

/// A bound on a face unpacked, above every face the build carries.
const MAX_FACE: usize = 64 << 20;

/// One published face, as the record states it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Face {
    /// The published file, as its upstream names it.
    file: String,
    /// The sfnt version: `0x00010000` for these TrueType faces.
    version: u32,
    /// How many tables its directory lists.
    tables: usize,
    /// `head`'s `checkSumAdjustment`.
    adjustment: u32,
    /// `head`'s flags.
    flags: u16,
}

/// One published table, as the record states it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Table {
    /// The published face's file.
    file: String,
    /// The table's tag.
    tag: [u8; 4],
    /// Its length, as the face's directory states it.
    length: usize,
    /// The SHA-256 of its bytes, in lower-case hex.
    sha256: String,
}

/// One published face's glyphs, as the record states them.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Outlines {
    /// The published face's file.
    file: String,
    /// How many glyphs its `maxp` counts.
    glyphs: usize,
    /// The SHA-256 of [`glyph_stream`] over them, in lower-case hex.
    sha256: String,
}

/// A census `storage` row: one candidate face.
#[derive(Clone, Debug)]
struct Candidate {
    /// The published file.
    file: String,
    /// Its family.
    family: String,
    /// The group whose candidate it is.
    group: String,
    /// Its bytes as published.
    bytes: usize,
    /// Its bytes as WOFF2.
    woff2_bytes: usize,
}

/// A census `group` row.
#[derive(Clone, Debug)]
struct GroupRow {
    /// The group's feature.
    name: String,
    /// How many faces it carries.
    faces: usize,
    /// Their bytes as published, together.
    bytes: usize,
    /// Their bytes as WOFF2, together: what the group adds to a native build.
    woff2_bytes: usize,
}

fn be16(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn be32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn is_digest(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// A tag as the record spells it: its four characters, a trailing space
/// kept.
fn tag_text(tag: [u8; 4]) -> String {
    tag.iter().map(|&byte| char::from(byte)).collect()
}

/// One table of an sfnt's directory: its tag and its bytes.
type Tagged<'a> = ([u8; 4], &'a [u8]);

/// An sfnt's version and its tables, each a tag and its bytes, in its
/// directory's order. `None` where the directory reaches past the font.
fn tables(font: &[u8]) -> Option<(u32, Vec<Tagged<'_>>)> {
    let version = be32(font, 0)?;
    let count = usize::from(be16(font, 4)?);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let at = 12 + i * 16;
        let tag: [u8; 4] = font.get(at..at + 4)?.try_into().ok()?;
        let offset = usize::try_from(be32(font, at + 8)?).ok()?;
        let length = usize::try_from(be32(font, at + 12)?).ok()?;
        out.push((tag, font.get(offset..offset.checked_add(length)?)?));
    }
    Some((version, out))
}

/// `head`'s `checkSumAdjustment` and flags.
fn head_fields(head: &[u8]) -> Option<(u32, u16)> {
    Some((be32(head, 8)?, be16(head, 16)?))
}

/// The sum of a font's big-endian 32-bit words, its last partial word
/// zero-padded: the sfnt checksum of the whole file.
fn whole_sum(font: &[u8]) -> u32 {
    font.chunks(4).fold(0u32, |sum, chunk| {
        let mut word = [0u8; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

/// Every glyph of `face` as the engine's `glyf` reader reads it, in glyph
/// order, as the bytes the record's `outlines` digest is taken over. For each
/// glyph: the box its header states; for a simple glyph its contour ends, its
/// points as stored with the flags that say what each point is (on or off the
/// curve, and `OVERLAP_SIMPLE`), and its instructions; for a composite its
/// component records, each its flags, glyph, arguments and 2×2, and its
/// instructions; and then the outline drawn from them, each segment its kind
/// and its coordinates' bits. Integers big-endian, a list led by its length.
///
/// What a glyph *is*, and not how its bytes pack it: WOFF2 §5.1 rebuilds
/// `glyf` and `loca` from a transformed stream, and the flags that say how a
/// coordinate is packed, a glyph's padding and `loca`'s offsets may come back
/// otherwise than published while every glyph is the same.
fn glyph_stream(face: &Sfnt<'_>) -> Vec<u8> {
    let mut out = Vec::new();
    let count = face.glyph_count().unwrap_or(0);
    let list = |out: &mut Vec<u8>, length: usize| {
        out.extend_from_slice(
            &u32::try_from(length)
                .expect("a list's length")
                .to_be_bytes(),
        );
    };
    for glyph in 0..count {
        match glyf::bounds(face, glyph) {
            Some(bounds) => {
                out.push(1);
                for value in [bounds.x_min, bounds.y_min, bounds.x_max, bounds.y_max] {
                    out.extend_from_slice(&value.to_be_bytes());
                }
            }
            None => out.push(0),
        }
        if let Some(simple) = glyf::simple_glyph(face, glyph) {
            out.push(1);
            list(&mut out, simple.ends.len());
            for end in &simple.ends {
                out.extend_from_slice(&end.to_be_bytes());
            }
            let points = simple.contour_points();
            list(&mut out, points);
            for (flag, point) in simple.flags.iter().zip(&simple.points) {
                out.push(flag & POINT_FLAGS);
                out.extend_from_slice(&point[0].to_be_bytes());
                out.extend_from_slice(&point[1].to_be_bytes());
            }
            list(&mut out, simple.instructions.len());
            out.extend_from_slice(simple.instructions);
        } else if let Some(composite) = glyf::composite_glyph(face, glyph) {
            out.push(2);
            list(&mut out, composite.components.len());
            for component in &composite.components {
                out.extend_from_slice(&component.flags.to_be_bytes());
                out.extend_from_slice(&component.glyph.to_be_bytes());
                for argument in component.arguments {
                    out.extend_from_slice(&argument.to_be_bytes());
                }
                for value in component.transform {
                    out.extend_from_slice(&value.to_be_bytes());
                }
            }
            list(&mut out, composite.instructions.len());
            out.extend_from_slice(composite.instructions);
        } else {
            out.push(0);
        }
        let outline = glyf::outline(face, glyph).unwrap_or_default();
        list(&mut out, outline.segments.len());
        for segment in &outline.segments {
            let (kind, values): (u8, &[f64]) = match segment {
                Segment::MoveTo { x, y } => (1, &[*x, *y]),
                Segment::LineTo { x, y } => (2, &[*x, *y]),
                Segment::QuadTo { cx, cy, x, y } => (3, &[*cx, *cy, *x, *y]),
                Segment::CurveTo {
                    c1x,
                    c1y,
                    c2x,
                    c2y,
                    x,
                    y,
                } => (4, &[*c1x, *c1y, *c2x, *c2y, *x, *y]),
                Segment::Close => (5, &[]),
            };
            out.push(kind);
            for value in values {
                out.extend_from_slice(&value.to_bits().to_be_bytes());
            }
        }
    }
    out
}

/// The record's rows for a published face, `file` its name and `font` its
/// bytes: the `face` row, a `table` row a table in its directory's order, and
/// the `outlines` row.
fn published_rows(file: &str, font: &[u8]) -> (Face, Vec<Table>, Outlines) {
    let (version, found) = tables(font).unwrap_or_else(|| panic!("{file} is an sfnt"));
    let head = found
        .iter()
        .find(|(tag, _)| *tag == HEAD)
        .and_then(|(_, bytes)| head_fields(bytes))
        .unwrap_or_else(|| panic!("{file} has a head"));
    let face = Face {
        file: file.to_string(),
        version,
        tables: found.len(),
        adjustment: head.0,
        flags: head.1,
    };
    let rows = found
        .iter()
        .map(|(tag, bytes)| Table {
            file: file.to_string(),
            tag: *tag,
            length: bytes.len(),
            sha256: hex(&sha256(bytes)),
        })
        .collect();
    (face, rows, outlines_of(file, font))
}

/// The `outlines` row of the face `font`, under the name `file`.
fn outlines_of(file: &str, font: &[u8]) -> Outlines {
    let sfnt = Sfnt::parse(font).unwrap_or_else(|| panic!("{file} is an sfnt"));
    Outlines {
        file: file.to_string(),
        glyphs: usize::from(sfnt.glyph_count().unwrap_or(0)),
        sha256: hex(&sha256(&glyph_stream(&sfnt))),
    }
}

fn face_line(face: &Face) -> String {
    format!(
        "face\t{}\t0x{:08x}\t{}\t0x{:08x}\t0x{:04x}",
        face.file, face.version, face.tables, face.adjustment, face.flags
    )
}

fn table_line(table: &Table) -> String {
    format!(
        "table\t{}\t{}\t{}\t{}",
        table.file,
        tag_text(table.tag),
        table.length,
        table.sha256
    )
}

fn outlines_line(outlines: &Outlines) -> String {
    format!(
        "outlines\t{}\t{}\t{}",
        outlines.file, outlines.glyphs, outlines.sha256
    )
}

fn number(cell: &str, what: &str) -> u32 {
    let parsed = match cell.strip_prefix("0x") {
        Some(digits) => u32::from_str_radix(digits, 16).ok(),
        None => cell.parse().ok(),
    };
    parsed.unwrap_or_else(|| panic!("{what}: `{cell}` is no number"))
}

/// The record, read: its `face`, `table` and `outlines` rows, in its order,
/// each kind under the head the record states for it.
fn record() -> (Vec<Face>, Vec<Table>, Vec<Outlines>) {
    let mut faces = Vec::new();
    let mut rows = Vec::new();
    let mut outlines = Vec::new();
    let mut heads = Vec::new();
    for line in RECORD.lines().filter(|line| !line.starts_with('#')) {
        let cells: Vec<&str> = line.split('\t').collect();
        match cells.as_slice() {
            ["face", "file", ..] | ["table", "file", ..] | ["outlines", "file", ..] => {
                heads.push(line);
            }
            ["face", file, version, count, adjustment, flags] => faces.push(Face {
                file: (*file).to_string(),
                version: number(version, "a face's version"),
                tables: number(count, "a face's table count") as usize,
                adjustment: number(adjustment, "a face's checkSumAdjustment"),
                flags: u16::try_from(number(flags, "a face's flags")).expect("sixteen bits"),
            }),
            ["table", file, tag, length, digest] => rows.push(Table {
                file: (*file).to_string(),
                tag: tag
                    .as_bytes()
                    .try_into()
                    .unwrap_or_else(|_| panic!("`{tag}` is a tag of four characters")),
                length: number(length, "a table's length") as usize,
                sha256: (*digest).to_string(),
            }),
            ["outlines", file, glyphs, digest] => outlines.push(Outlines {
                file: (*file).to_string(),
                glyphs: number(glyphs, "a face's glyph count") as usize,
                sha256: (*digest).to_string(),
            }),
            [] | [""] => {}
            _ => panic!("fallback_tables.tsv: a row the record does not hold: {line:?}"),
        }
    }
    assert_eq!(
        heads,
        [FACE_HEAD, TABLE_HEAD, OUTLINES_HEAD],
        "the record's heads"
    );
    (faces, rows, outlines)
}

/// The census's `storage` rows of FT-02's groups and its `group` rows, in
/// its order.
fn census() -> (Vec<Candidate>, Vec<GroupRow>) {
    let mut candidates = Vec::new();
    let mut groups = Vec::new();
    for line in CENSUS.lines().filter(|line| !line.starts_with('#')) {
        let cells: Vec<&str> = line.split('\t').collect();
        match cells.as_slice() {
            ["storage", "file", ..] | ["group", "name", ..] => {}
            ["storage", file, family, group, bytes, woff2_bytes, ..]
                if group.starts_with("fallback-") =>
            {
                candidates.push(Candidate {
                    file: (*file).to_string(),
                    family: (*family).to_string(),
                    group: (*group).to_string(),
                    bytes: number(bytes, "a candidate's bytes") as usize,
                    woff2_bytes: number(woff2_bytes, "a candidate's WOFF2 bytes") as usize,
                });
            }
            ["group", name, faces, bytes, woff2_bytes] if name.starts_with("fallback-") => {
                groups.push(GroupRow {
                    name: (*name).to_string(),
                    faces: number(faces, "a group's faces") as usize,
                    bytes: number(bytes, "a group's bytes") as usize,
                    woff2_bytes: number(woff2_bytes, "a group's WOFF2 bytes") as usize,
                });
            }
            _ => {}
        }
    }
    (candidates, groups)
}

/// The published file a stored face was made from: its stored file's stem,
/// with the census's `.ttf`.
fn published_file(face: &FallbackFace) -> String {
    let stem = face
        .file
        .strip_suffix(".woff2")
        .unwrap_or_else(|| panic!("{} is stored as a .woff2", face.family));
    format!("{stem}.ttf")
}

/// `THIRDPARTY.md`, read from the repository.
fn thirdparty() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../THIRDPARTY.md");
    std::fs::read_to_string(&path).expect("THIRDPARTY.md")
}

/// The SHA-256 `text`, `THIRDPARTY.md`, records for the file `name`: the line
/// of its sections that names it beside a digest.
fn recorded_sha256(text: &str, name: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (digest, file) = line.trim().split_once("  ")?;
        (file.trim() == name && is_digest(digest)).then(|| digest.to_string())
    })
}

/// **Each group carries the census's faces** (FT-02.4, FT-02.2): for each
/// group the build's features turn on, its faces are, in order, those of the
/// census's candidates for it that its `group` row counts — every candidate,
/// but of the mathematics candidates the one the census's rule chooses —
/// each with the candidate's family, stored as its file's stem in WOFF2 in
/// exactly the census's WOFF2 bytes, and together the bytes the `group` row
/// says the group adds, published and as WOFF2.
#[test]
fn each_group_carries_the_census_faces() {
    let (candidates, groups) = census();
    let carried: Vec<FallbackFace> = fallback_faces().collect();
    let mut named: Vec<&str> = carried.iter().map(|face| face.group).collect();
    named.dedup();
    assert!(!named.is_empty(), "the build carries a group");
    for group in named {
        let row = groups
            .iter()
            .find(|row| row.name == group)
            .unwrap_or_else(|| panic!("the census prices {group}"));
        let own: Vec<&FallbackFace> = carried.iter().filter(|face| face.group == group).collect();
        assert_eq!(own.len(), row.faces, "{group}: the faces its row counts");
        let mut after = 0usize;
        let (mut bytes, mut woff2_bytes) = (0usize, 0usize);
        for face in own {
            let file = published_file(face);
            let at = candidates
                .iter()
                .position(|candidate| candidate.file == file && candidate.group == group)
                .unwrap_or_else(|| panic!("{group}: {file} is a candidate of the census's"));
            assert!(at >= after, "{group}: {file} in the census's order");
            after = at + 1;
            let candidate = &candidates[at];
            assert_eq!(face.family, candidate.family, "{file}'s family");
            assert_eq!(
                face.stored.len(),
                candidate.woff2_bytes,
                "{file}: the WOFF2 bytes the census priced"
            );
            bytes += candidate.bytes;
            woff2_bytes += face.stored.len();
        }
        assert_eq!(bytes, row.bytes, "{group}: its faces' bytes as published");
        assert_eq!(
            woff2_bytes, row.woff2_bytes,
            "{group}: the bytes the census says it adds to a native build"
        );
    }
}

/// **Each face is the file `THIRDPARTY.md` records** (FT-02.4): the bytes
/// each group's crate compiles in hash to the SHA-256 its section records
/// beside the WOFF2 file's name, so the provenance written there — the
/// upstream, its commit, the encoder and its version — is the provenance of
/// what a build carries.
#[test]
fn each_fallback_face_hashes_to_the_sha256_thirdparty_records() {
    let text = thirdparty();
    for face in fallback_faces() {
        let recorded = recorded_sha256(&text, face.file)
            .unwrap_or_else(|| panic!("THIRDPARTY.md records {}", face.file));
        assert_eq!(
            hex(&sha256(face.stored)),
            recorded,
            "{}, as {}'s crate compiles it in",
            face.file,
            face.group
        );
    }
}

/// **Every table of each face is the published face's** (FT-02.4, ruling 23):
/// each face's file, unpacked by `woff.rs`, is a font of the published face's
/// version whose every table is one of the published face's, with the
/// published face's every table but a `DSIG` among them. Each but `glyf` and
/// `loca` is of its length and its SHA-256; those two give every glyph the
/// published face's do, as the engine's `glyf` reader reads them. `head` is
/// held whole, with the two fields WOFF2 §5 has a coder rewrite put back as
/// the record states them: its flags are the published face's with bit 11
/// set, as §5 has an encoder set it, and its `checkSumAdjustment` is the
/// decoder's, which makes the whole font sum to the sfnt's constant.
#[test]
fn each_fallback_face_holds_every_table_of_the_published_face() {
    let (faces, rows, outlines) = record();
    for stored in fallback_faces() {
        let file = published_file(&stored);
        let name = stored.family;
        let face = faces
            .iter()
            .find(|face| face.file == file)
            .unwrap_or_else(|| panic!("the record holds {file}"));
        let published: Vec<&Table> = rows.iter().filter(|row| row.file == file).collect();
        let decoded = woff::decode(stored.stored, MAX_FACE)
            .unwrap_or_else(|error| panic!("{name} unpacks: {error}"));
        let (version, found) =
            tables(&decoded).unwrap_or_else(|| panic!("{name} unpacks to an sfnt"));
        assert_eq!(
            version, face.version,
            "{name}: the published face's version"
        );
        assert_eq!(
            whole_sum(&decoded),
            WHOLE_FONT_SUM,
            "{name}: the decoder's checkSumAdjustment sums the font it assembled"
        );

        for table in &published {
            let shown = tag_text(table.tag);
            let ours = found.iter().find(|(tag, _)| *tag == table.tag);
            if table.tag == DSIG {
                assert!(ours.is_none(), "{name}: WOFF2 §5 has DSIG removed");
                continue;
            }
            let (_, bytes) = ours.unwrap_or_else(|| panic!("{name} holds {shown}"));
            if table.tag == GLYF || table.tag == LOCA {
                // Held by the glyphs they give, below: WOFF2 §5.1 rebuilds
                // them from a transformed stream.
                continue;
            }
            assert_eq!(bytes.len(), table.length, "{name}: {shown}'s length");
            let mut held = bytes.to_vec();
            if table.tag == HEAD {
                let (_, flags) =
                    head_fields(bytes).unwrap_or_else(|| panic!("{name}: head's fields"));
                assert_eq!(
                    flags,
                    face.flags | LOSSLESS_TRANSFORM,
                    "{name}: head's flags are the published face's, bit 11 set"
                );
                held[8..12].copy_from_slice(&face.adjustment.to_be_bytes());
                held[16..18].copy_from_slice(&face.flags.to_be_bytes());
            }
            assert_eq!(
                hex(&sha256(&held)),
                table.sha256,
                "{name}: {shown} is the published face's"
            );
        }
        for (tag, _) in &found {
            assert!(
                published.iter().any(|table| table.tag == *tag),
                "{name}: {} is no table of the published face",
                tag_text(*tag)
            );
        }
        let removed = usize::from(published.iter().any(|table| table.tag == DSIG));
        assert_eq!(
            found.len() + removed,
            face.tables,
            "{name}: the published face's tables, DSIG aside"
        );

        let recorded = outlines
            .iter()
            .find(|row| row.file == file)
            .unwrap_or_else(|| panic!("the record holds {file}'s glyphs"));
        assert_eq!(
            &outlines_of(&file, &decoded),
            recorded,
            "{name}: every glyph is the published face's"
        );
    }
}

/// **The record is whole**: a `face` row for each face FT-02's groups carry
/// by the census — as many as its `group` rows count, each a candidate of
/// the census's, in the order the build lists them: the groups in the
/// census's order, each group's faces in its — and for each as many `table`
/// rows as it lists tables, in the order its directory gives them, `head`,
/// `glyf` and `loca` among them, and one `outlines` row, each digest
/// sixty-four hex digits; `THIRDPARTY.md` records the SHA-256 of each
/// published face; and every face this build carries has its rows.
#[test]
fn the_record_is_whole() {
    let (faces, rows, outlines) = record();
    let (candidates, groups) = census();
    let files: Vec<&str> = faces.iter().map(|face| face.file.as_str()).collect();
    assert_eq!(
        files.len(),
        groups.iter().map(|group| group.faces).sum::<usize>(),
        "a face row for each face the census's groups carry"
    );
    // The census's candidates by its `group` rows' order, each group's in its
    // `storage` rows' order: the order the build lists its faces in.
    let mut ordered: Vec<&Candidate> = candidates.iter().collect();
    ordered.sort_by_key(|candidate| {
        groups
            .iter()
            .position(|group| group.name == candidate.group)
            .unwrap_or(usize::MAX)
    });
    let mut after = 0usize;
    for file in &files {
        let at = ordered
            .iter()
            .position(|candidate| candidate.file == *file)
            .unwrap_or_else(|| panic!("{file} is a candidate of the census's"));
        assert!(
            at >= after,
            "{file}: the record is in the groups' order and each group's in the census's"
        );
        after = at + 1;
    }
    let text = thirdparty();
    for face in &faces {
        let own: Vec<&Table> = rows.iter().filter(|row| row.file == face.file).collect();
        assert_eq!(own.len(), face.tables, "{}: a row a table", face.file);
        for tag in [HEAD, GLYF, LOCA] {
            assert!(
                own.iter().any(|row| row.tag == tag),
                "{} has a {}",
                face.file,
                tag_text(tag)
            );
        }
        for pair in own.windows(2) {
            assert!(
                pair[0].tag < pair[1].tag,
                "{}: the rows are in its directory's order, ascending by tag",
                face.file
            );
        }
        for row in own {
            assert!(
                is_digest(&row.sha256),
                "{}: {}'s digest",
                face.file,
                tag_text(row.tag)
            );
        }
        let glyphs: Vec<&Outlines> = outlines
            .iter()
            .filter(|row| row.file == face.file)
            .collect();
        assert_eq!(glyphs.len(), 1, "{}: one outlines row", face.file);
        assert!(
            glyphs[0].glyphs > 1 && is_digest(&glyphs[0].sha256),
            "{}: its glyphs and their digest",
            face.file
        );
        assert!(
            recorded_sha256(&text, &face.file).is_some(),
            "THIRDPARTY.md records {}",
            face.file
        );
    }
    let mut seen: Vec<(&str, [u8; 4])> = rows
        .iter()
        .map(|row| (row.file.as_str(), row.tag))
        .collect();
    seen.sort();
    let before = seen.len();
    seen.dedup();
    assert_eq!(seen.len(), before, "no table is recorded twice");
    let mut unique = files.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), files.len(), "no face is recorded twice");
    assert!(
        rows.iter().all(|row| files.contains(&row.file.as_str()))
            && outlines
                .iter()
                .all(|row| files.contains(&row.file.as_str())),
        "every table and outlines row is a recorded face's"
    );
    for face in fallback_faces() {
        let file = published_file(&face);
        assert!(files.contains(&file.as_str()), "the record holds {file}");
    }
}

/// The directory `TINKER_FALLBACK_FACES` names, when it names one.
fn faces_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("TINKER_FALLBACK_FACES")?);
    dir.is_dir().then_some(dir)
}

/// **The record is the published faces'**: where `TINKER_FALLBACK_FACES`
/// names a directory, each recorded face in it hashes to the SHA-256
/// `THIRDPARTY.md` records for it — its upstream's own file — and its rows,
/// read from it, are the record's. A directory missing one fails, naming it,
/// since a record held to part of the faces is not held.
#[test]
fn the_record_is_the_published_faces() {
    let Some(dir) = faces_dir() else {
        println!(
            "{SKIPPED} the_record_is_the_published_faces (set TINKER_FALLBACK_FACES to a \
             directory holding the published faces docs/design/fallback-faces.md names)"
        );
        return;
    };
    let (faces, rows, outlines) = record();
    let text = thirdparty();
    for recorded in &faces {
        let file = recorded.file.as_str();
        let font = std::fs::read(dir.join(file))
            .unwrap_or_else(|error| panic!("{} holds {file}: {error}", dir.display()));
        assert_eq!(
            Some(hex(&sha256(&font))),
            recorded_sha256(&text, file),
            "{file} is the upstream's file THIRDPARTY.md records"
        );
        let (face, own, glyphs) = published_rows(file, &font);
        assert_eq!(&face, recorded, "{file}'s face row");
        let tabled: Vec<&Table> = rows.iter().filter(|row| row.file == file).collect();
        assert_eq!(
            tabled,
            own.iter().collect::<Vec<_>>(),
            "{file}'s table rows"
        );
        assert_eq!(
            outlines.iter().find(|row| row.file == file),
            Some(&glyphs),
            "{file}'s outlines row"
        );
    }
    println!(
        "{RAN} the_record_is_the_published_faces ({}, {} faces)",
        dir.display(),
        faces.len()
    );
}

/// **The record's rows, printed from the published faces** in
/// `TINKER_FALLBACK_FACES`, for the faces this build carries in the order it
/// lists them — the face rows, then the table rows, then the outlines rows —
/// and, beside each table, how the face's stored file unpacks it: `same`,
/// `absent`, `glyphs same` or `glyphs differ` for `glyf` and `loca`, or for
/// `head` its flags and `checkSumAdjustment`. Holds nothing.
#[test]
#[ignore = "prints the record from the published faces, and holds nothing"]
fn fallback_face_tables() {
    let Some(dir) = faces_dir() else {
        println!(
            "{SKIPPED} fallback_face_tables (set TINKER_FALLBACK_FACES to a directory \
             holding the published faces)"
        );
        return;
    };
    println!("{RAN} fallback_face_tables ({})", dir.display());
    let mut faces = Vec::new();
    let mut rows = Vec::new();
    let mut glyphs = Vec::new();
    let mut unpacked = Vec::new();
    for stored in fallback_faces() {
        let file = published_file(&stored);
        let Ok(font) = std::fs::read(dir.join(&file)) else {
            println!("absent\t{file}");
            continue;
        };
        println!("sha256\t{file}\t{}", hex(&sha256(&font)));
        let (face, own, outlines) = published_rows(&file, &font);
        faces.push(face);
        let decoded = woff::decode(stored.stored, MAX_FACE).ok();
        let found = decoded.as_deref().and_then(tables);
        let same_glyphs = decoded
            .as_deref()
            .is_some_and(|decoded| outlines_of(&file, decoded) == outlines);
        for table in &own {
            let bytes = found.as_ref().and_then(|(_, found)| {
                found
                    .iter()
                    .find(|(tag, _)| *tag == table.tag)
                    .map(|(_, bytes)| bytes.to_vec())
            });
            let note = match bytes {
                None => "absent".to_string(),
                Some(bytes) if hex(&sha256(&bytes)) == table.sha256 => "same".to_string(),
                Some(bytes) if table.tag == GLYF || table.tag == LOCA => format!(
                    "{} bytes, glyphs {}",
                    bytes.len(),
                    if same_glyphs { "same" } else { "differ" }
                ),
                Some(bytes) => match head_fields(&bytes) {
                    Some((adjustment, flags)) if table.tag == HEAD => {
                        format!("checkSumAdjustment 0x{adjustment:08x} flags 0x{flags:04x}")
                    }
                    _ => format!("differs: {} bytes", bytes.len()),
                },
            };
            unpacked.push(format!("unpacked\t{file}\t{}\t{note}", tag_text(table.tag)));
        }
        rows.extend(own);
        glyphs.push(outlines);
    }
    println!("{FACE_HEAD}");
    for face in &faces {
        println!("{}", face_line(face));
    }
    println!("{TABLE_HEAD}");
    for row in &rows {
        println!("{}", table_line(row));
    }
    println!("{OUTLINES_HEAD}");
    for row in &glyphs {
        println!("{}", outlines_line(row));
    }
    for line in unpacked {
        println!("{line}");
    }
}
