//! The `MATH` table reader over the committed mathematics face, Noto Sans
//! Math (`crates/tinker-pdf-font-fallback-math`), held to the table's bytes as
//! this file decodes them.
//!
//! The decoder here walks the table front to back with one function that reads
//! two bytes, from the field tables of OpenType 1.9.1's MATH chapter, and
//! builds every map whole; the reader under test looks one glyph up at a time
//! by binary search and builds nothing. So the two agree about a value because
//! the face says it, and not because one was written from the other. What the
//! face does not state, corner kerning, has a hand-made table beside the reader.

use std::collections::BTreeMap;

use tinker_pdf_font::math_table::{GlyphPart, GrowthAxis, KernCorner, MathConstant, MathTable};
use tinker_pdf_font::Sfnt;

const FACE: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../tinker-pdf-font-fallback-math/data/noto/NotoSansMath-Regular.woff2"
));

fn face() -> Vec<u8> {
    tinker_pdf_font::woff::decode(FACE, 16 << 20).expect("the committed face unpacks")
}

/// Big-endian fields of one table, read by absolute offset.
struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn u(&self, at: usize) -> usize {
        usize::from(u16::from_be_bytes([self.0[at], self.0[at + 1]]))
    }

    fn i(&self, at: usize) -> i32 {
        i32::from(i16::from_be_bytes([self.0[at], self.0[at + 1]]))
    }

    /// The glyphs a coverage table lists, in its order.
    fn coverage(&self, at: usize) -> Vec<u16> {
        match self.u(at) {
            1 => (0..self.u(at + 2))
                .map(|n| self.u(at + 4 + n * 2) as u16)
                .collect(),
            2 => (0..self.u(at + 2))
                .flat_map(|n| {
                    let range = at + 4 + n * 6;
                    (self.u(range)..=self.u(range + 2)).map(|glyph| glyph as u16)
                })
                .collect(),
            other => panic!("coverage format {other}"),
        }
    }

    /// A table of value records by coverage: glyph to value.
    fn values(&self, at: usize) -> BTreeMap<u16, i32> {
        let glyphs = self.coverage(at + self.u(at));
        assert_eq!(glyphs.len(), self.u(at + 2), "one value a covered glyph");
        glyphs
            .into_iter()
            .enumerate()
            .map(|(n, glyph)| (glyph, self.i(at + 4 + n * 4)))
            .collect()
    }
}

/// The `MATH` table's bytes, found in the sfnt's table directory.
fn math(sfnt: &[u8]) -> &[u8] {
    let file = Bytes(sfnt);
    let long = |at: usize| (file.u(at) << 16) | file.u(at + 2);
    let record = (0..file.u(4))
        .map(|n| 12 + n * 16)
        .find(|at| &sfnt[*at..*at + 4] == b"MATH")
        .expect("the face has a MATH table");
    let start = long(record + 8);
    &sfnt[start..start + long(record + 12)]
}

#[test]
fn every_value_equals_the_tables_bytes() {
    let sfnt = face();
    let face = Sfnt::parse(&sfnt).expect("a face");
    let table = MathTable::of(&face).expect("its MATH table");
    let glyphs = face.glyph_count().expect("a glyph count");
    let bytes = Bytes(math(&sfnt));
    assert_eq!((bytes.u(0), bytes.u(2)), (1, 0), "version 1.0");
    let (constants, info, variants) = (bytes.u(4), bytes.u(6), bytes.u(8));

    // MathConstants: two percentages, two heights without a sign, fifty-one
    // records of a value and a device offset, and a percentage.
    let mut stated = vec![
        bytes.i(constants),
        bytes.i(constants + 2),
        bytes.u(constants + 4) as i32,
        bytes.u(constants + 6) as i32,
    ];
    stated.extend((0..51).map(|n| bytes.i(constants + 8 + n * 4)));
    stated.push(bytes.i(constants + 8 + 51 * 4));
    let read: Vec<i32> = MathConstant::ALL
        .into_iter()
        .map(|constant| table.constant(constant).expect("every constant is stated"))
        .collect();
    assert_eq!(read, stated);
    // The table in the order the names are in: three of its constants are
    // where another table says the same number.
    let style = face.style();
    assert_eq!(
        table.constant(MathConstant::AccentBaseHeight),
        Some(556),
        "above the x-height, {:?}",
        style.x_height
    );
    assert_eq!(
        table.constant(MathConstant::FlattenedAccentBaseHeight),
        style.cap_height.map(i32::from)
    );
    assert_eq!(
        table.constant(MathConstant::FractionRuleThickness),
        style.underline_thickness.map(i32::from)
    );

    // MathGlyphInfo: a value for every covered glyph and none for the rest.
    let italics = bytes.values(info + bytes.u(info));
    let accents = bytes.values(info + bytes.u(info + 2));
    let extended = bytes.coverage(info + bytes.u(info + 4));
    assert!(!italics.is_empty() && !accents.is_empty() && !extended.is_empty());
    assert_eq!(bytes.u(info + 6), 0, "this face states no kerning");
    for glyph in 0..glyphs {
        assert_eq!(
            table.italics_correction(glyph).map(i32::from),
            italics.get(&glyph).copied(),
            "the italics correction of glyph {glyph}"
        );
        assert_eq!(
            table.top_accent_attachment(glyph).map(i32::from),
            accents.get(&glyph).copied(),
            "the top accent attachment of glyph {glyph}"
        );
        assert_eq!(
            table.is_extended_shape(glyph),
            extended.contains(&glyph),
            "glyph {glyph} as an extended shape"
        );
        assert_eq!(table.kern(glyph, KernCorner::TopRight, 0), None);
    }

    // MathVariants: the two coverages' constructions, each with its variants
    // and its assembly.
    assert_eq!(
        table.min_connector_overlap().map(usize::from),
        Some(bytes.u(variants))
    );
    let vertical = bytes.u(variants + 6);
    for (axis, coverage, count, offsets) in [
        (GrowthAxis::Vertical, 2, vertical, 10),
        (
            GrowthAxis::Horizontal,
            4,
            bytes.u(variants + 8),
            10 + vertical * 2,
        ),
    ] {
        let covered = bytes.coverage(variants + bytes.u(variants + coverage));
        assert_eq!(covered.len(), count);
        let mut assemblies = 0;
        for glyph in 0..glyphs {
            let place = covered.iter().position(|covered| *covered == glyph);
            let read = table.construction(glyph, axis);
            let Some(place) = place else {
                assert!(read.is_none(), "glyph {glyph} does not grow {axis:?}");
                continue;
            };
            let read = read.unwrap_or_else(|| panic!("glyph {glyph} grows {axis:?}"));
            let at = variants + bytes.u(variants + offsets + place * 2);
            let sizes: Vec<(usize, usize)> = (0..bytes.u(at + 2))
                .map(|n| (bytes.u(at + 4 + n * 4), bytes.u(at + 6 + n * 4)))
                .collect();
            assert_eq!(
                read.variants()
                    .map(|size| (usize::from(size.glyph), usize::from(size.advance)))
                    .collect::<Vec<_>>(),
                sizes,
                "the sizes of glyph {glyph}"
            );
            let assembly = bytes.u(at);
            let Some(parts) = read.assembly() else {
                assert_eq!(assembly, 0, "glyph {glyph} has an assembly");
                continue;
            };
            assert_ne!(assembly, 0, "glyph {glyph} has no assembly");
            assemblies += 1;
            let at = at + assembly;
            assert_eq!(i32::from(parts.italics_correction()), bytes.i(at));
            let stated: Vec<GlyphPart> = (0..bytes.u(at + 4))
                .map(|n| at + 6 + n * 10)
                .map(|part| GlyphPart {
                    glyph: bytes.u(part) as u16,
                    start_connector: bytes.u(part + 2) as u16,
                    end_connector: bytes.u(part + 4) as u16,
                    full_advance: bytes.u(part + 6) as u16,
                    extender: bytes.u(part + 8) & 1 == 1,
                })
                .collect();
            assert_eq!(parts.parts().collect::<Vec<_>>(), stated);
            assert_eq!(parts.parts().len(), stated.len());
        }
        assert!(assemblies > 0, "an assembly {axis:?}");
    }
}

/// Everything a table says about a few glyphs, so that a damaged copy can be
/// asked the same.
fn everything(table: &MathTable<'_>, glyphs: &[u16]) -> usize {
    let mut said = MathConstant::ALL
        .into_iter()
        .filter(|constant| table.constant(*constant).is_some())
        .count();
    said += usize::from(table.min_connector_overlap().is_some());
    for &glyph in glyphs {
        said += usize::from(table.italics_correction(glyph).is_some());
        said += usize::from(table.top_accent_attachment(glyph).is_some());
        said += usize::from(table.is_extended_shape(glyph));
        for corner in [
            KernCorner::TopRight,
            KernCorner::TopLeft,
            KernCorner::BottomRight,
            KernCorner::BottomLeft,
        ] {
            said += usize::from(table.kern(glyph, corner, 100).is_some());
        }
        for axis in [GrowthAxis::Vertical, GrowthAxis::Horizontal] {
            if let Some(construction) = table.construction(glyph, axis) {
                said += construction.variants().count();
                if let Some(assembly) = construction.assembly() {
                    said += assembly.parts().count() + 1;
                    let _ = assembly.italics_correction();
                }
            }
        }
    }
    said
}

/// A table cut short says less and never something else, and one with any
/// offset, count or coverage overwritten is read to the end of what it says
/// and no further.
#[test]
fn a_damaged_table_reads_as_absent() {
    let sfnt = face();
    let whole = math(&sfnt).to_vec();
    let face = Sfnt::parse(&sfnt).expect("a face");
    let glyphs: Vec<u16> = "(\u{221A}\u{2211}\u{222B}{\u{2192}\u{1D453}x"
        .chars()
        .map(|c| {
            face.glyph_for_unicode(c)
                .expect("a mathematics face has it")
        })
        .collect();
    let table = MathTable::parse(&whole).expect("a table");
    let said = everything(&table, &glyphs);
    assert!(said > 100, "{said} things to lose");

    let mut last = 0;
    for end in (0..whole.len()).step_by(37) {
        let Some(cut) = MathTable::parse(&whole[..end]) else {
            assert!(end < 10, "the header is there from ten bytes on");
            continue;
        };
        let here = everything(&cut, &glyphs);
        assert!(here >= last && here <= said, "{here} things at {end} bytes");
        last = here;
    }

    // Every two bytes of the header, the variants and the first of each
    // table's records, set to three values a reader has to survive.
    let mut hurt = whole.clone();
    for at in (0..whole.len()).step_by(2).take(3_000) {
        for value in [[0xFF, 0xFF], [0x00, 0x00], [0x00, 0x02]] {
            hurt[at..at + 2].copy_from_slice(&value);
            if let Some(table) = MathTable::parse(&hurt) {
                let _ = everything(&table, &glyphs[..2]);
            }
        }
        hurt[at..at + 2].copy_from_slice(&whole[at..at + 2]);
    }
}

// ---- a table that says one of everything -----------------------------------

/// A table under construction: big-endian fields, and offsets filled in once
/// what they point to is written.
#[derive(Default)]
struct Table(Vec<u8>);

impl Table {
    fn put(&mut self, fields: &[i32]) -> usize {
        let at = self.0.len();
        for field in fields {
            self.0.extend_from_slice(&(*field as u16).to_be_bytes());
        }
        at
    }

    /// Points the offset at `at` to `table`, written at the end.
    fn point(&mut self, at: usize, table: Vec<u8>) {
        let offset = (self.0.len() as u16).to_be_bytes();
        self.0[at..at + 2].copy_from_slice(&offset);
        self.0.extend(table);
    }
}

fn fields(values: &[i32]) -> Vec<u8> {
    let mut table = Table::default();
    table.put(values);
    table.0
}

/// A `MATH` table over eight glyphs with a value in every one of its tables:
/// the constants 1 to 56 in order, both coverage formats, kerning at two
/// corners of glyph 3, a glyph that grows by two variants and an assembly, and
/// one that grows sideways by a variant alone.
fn one_of_everything() -> Vec<u8> {
    let mut math = Table::default();
    math.put(&[1, 0, 0, 0, 0]);

    let mut constants = Table::default();
    constants.put(&[1, 2, 3, 4]);
    for value in 5..=55 {
        constants.put(&[value, 0]);
    }
    constants.put(&[56]);
    math.point(4, constants.0);

    let listed = |glyphs: &[i32]| {
        let mut coverage = fields(&[1, glyphs.len() as i32]);
        coverage.extend(fields(glyphs));
        coverage
    };
    let values = |coverage: Vec<u8>, values: &[i32]| {
        let mut table = Table::default();
        table.put(&[0, values.len() as i32]);
        for value in values {
            table.put(&[*value, 0]);
        }
        table.point(0, coverage);
        table.0
    };
    let mut info = Table::default();
    info.put(&[0, 0, 0, 0]);
    info.point(0, values(listed(&[1, 3]), &[40, -7]));
    // Glyphs 2 to 4 and 6, as ranges.
    let ranges = fields(&[2, 2, 2, 4, 0, 6, 6, 3]);
    info.point(2, values(ranges, &[10, 20, 30, 40]));
    info.point(4, listed(&[5]));
    let mut kerns = Table::default();
    kerns.put(&[0, 1, 0, 0, 0, 0]);
    kerns.point(0, listed(&[3]));
    // Two heights and three values; then none and one.
    kerns.point(4, fields(&[2, -50, 0, 150, 0, 1, 0, 2, 0, 3, 0]));
    kerns.point(8, fields(&[0, -9, 0]));
    info.point(6, kerns.0);
    math.point(6, info.0);

    let mut variants = Table::default();
    variants.put(&[25, 0, 0, 1, 1, 0, 0]);
    variants.point(2, listed(&[1]));
    variants.point(4, listed(&[7]));
    let mut tall = Table::default();
    tall.put(&[0, 2, 1, 900, 2, 1_400]);
    let mut assembly = fields(&[12, 0, 3]);
    assembly.extend(fields(&[4, 0, 100, 500, 0]));
    assembly.extend(fields(&[5, 200, 200, 400, 1]));
    assembly.extend(fields(&[6, 100, 0, 500, 0]));
    tall.point(0, assembly);
    variants.point(10, tall.0);
    variants.point(12, fields(&[0, 1, 2, 700]));
    math.point(8, variants.0);
    math.0
}

/// A face of eight glyphs with that table: `fuzz/corpus/sfnt/math.ttf`.
fn seed() -> Vec<u8> {
    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    let tables: [(&[u8; 4], Vec<u8>); 3] = [
        (b"MATH", one_of_everything()),
        (b"head", head),
        (b"maxp", fields(&[0, 0x5000, 8])),
    ];
    let mut out = fields(&[1, 0, tables.len() as i32, 0, 0, 0]);
    let mut body: Vec<u8> = Vec::new();
    let start = 12 + 16 * tables.len();
    for (tag, table) in &tables {
        out.extend_from_slice(*tag);
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&((start + body.len()) as u32).to_be_bytes());
        out.extend_from_slice(&(table.len() as u32).to_be_bytes());
        body.extend_from_slice(table);
        body.resize(body.len().next_multiple_of(4), 0);
    }
    out.extend(body);
    out
}

fn seed_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/sfnt/math.ttf")
}

/// The seed the `sfnt` fuzz target starts from is the face above, and reads
/// back as what was written into it.
#[test]
fn the_fuzz_seed_says_one_of_everything() {
    let file = std::fs::read(seed_path()).expect("the committed seed");
    assert_eq!(file, seed(), "write_the_fuzz_seed writes it");
    let face = Sfnt::parse(&file).expect("a face");
    let table = MathTable::of(&face).expect("its MATH table");
    let constants: Vec<i32> = MathConstant::ALL
        .into_iter()
        .map(|constant| table.constant(constant).expect("stated"))
        .collect();
    assert_eq!(constants, (1..=56).collect::<Vec<_>>());
    let all = |read: &dyn Fn(u16) -> Option<i32>| (0..8).map(read).collect::<Vec<_>>();
    let none = None;
    assert_eq!(
        all(&|glyph| table.italics_correction(glyph).map(i32::from)),
        [none, Some(40), none, Some(-7), none, none, none, none]
    );
    assert_eq!(
        all(&|glyph| table.top_accent_attachment(glyph).map(i32::from)),
        [
            none,
            none,
            Some(10),
            Some(20),
            Some(30),
            none,
            Some(40),
            none
        ]
    );
    assert_eq!(
        (0..8)
            .filter(|glyph| table.is_extended_shape(*glyph))
            .collect::<Vec<_>>(),
        [5]
    );
    let kern = |corner, height| table.kern(3, corner, height);
    assert_eq!(kern(KernCorner::TopRight, -51), Some(1));
    assert_eq!(kern(KernCorner::TopRight, 0), Some(2));
    assert_eq!(kern(KernCorner::TopRight, 150), Some(3));
    assert_eq!(kern(KernCorner::TopLeft, 0), None);
    assert_eq!(kern(KernCorner::BottomRight, 0), Some(-9));
    assert_eq!(kern(KernCorner::BottomLeft, 0), None);

    assert_eq!(table.min_connector_overlap(), Some(25));
    let tall = table
        .construction(1, GrowthAxis::Vertical)
        .expect("glyph 1 grows taller");
    assert!(table.construction(1, GrowthAxis::Horizontal).is_none());
    assert_eq!(
        tall.variants()
            .map(|size| (size.glyph, size.advance))
            .collect::<Vec<_>>(),
        [(1, 900), (2, 1_400)]
    );
    let assembly = tall.assembly().expect("an assembly");
    assert_eq!(assembly.italics_correction(), 12);
    assert_eq!(
        assembly
            .parts()
            .map(|part| (part.glyph, part.full_advance, part.extender))
            .collect::<Vec<_>>(),
        [(4, 500, false), (5, 400, true), (6, 500, false)]
    );
    let wide = table
        .construction(7, GrowthAxis::Horizontal)
        .expect("glyph 7 grows wider");
    assert_eq!(wide.variants().count(), 1);
    assert!(wide.assembly().is_none(), "the null offset");

    // One byte or two wrong anywhere is survived, whatever is asked.
    let whole = one_of_everything();
    let glyphs: Vec<u16> = (0..8).collect();
    let mut hurt = whole.clone();
    for at in 0..whole.len() {
        for value in [0x00, 0x01, 0x7F, 0xFF] {
            hurt[at] = value;
            if let Some(table) = MathTable::parse(&hurt) {
                let _ = everything(&table, &glyphs);
            }
        }
        hurt[at] = whole[at];
    }
}

/// Writes the seed: `cargo test -p tinker-pdf-font --test math_table --
/// --ignored write_the_fuzz_seed`.
#[test]
#[ignore = "writes fuzz/corpus/sfnt/math.ttf"]
fn write_the_fuzz_seed() {
    std::fs::write(seed_path(), seed()).expect("written");
}
