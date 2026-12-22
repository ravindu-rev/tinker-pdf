//! The faces and font programs the fonts group generates for the
//! capabilities no committed face shows whole.
//!
//! Each is written here byte by byte by formula, in integers and no float, so
//! every target and every revision writes the same bytes, as `inputs.rs`'s
//! column and colour faces are. `inputs.rs` takes this file as a module of its
//! own and re-exports it, so what reaches its generators by path reaches
//! these.

use super::{assembled, be16s, covering, one_lookup, sfnt_of, thousand};

/// A header, with `slots[i]` patched to the `Offset32` of `parts[i]`, which
/// follow it in order.
fn assembled32(mut head: Vec<u8>, slots: &[usize], parts: &[Vec<u8>]) -> Vec<u8> {
    let mut body: Vec<u8> = Vec::new();
    for (slot, part) in slots.iter().zip(parts) {
        let offset = u32::try_from(head.len() + body.len()).expect("a small table");
        head[*slot..*slot + 4].copy_from_slice(&offset.to_be_bytes());
        body.extend_from_slice(part);
    }
    head.extend(body);
    head
}

/// Big-endian `i16`s.
fn signed(values: &[i16]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_be_bytes())
        .collect()
}

/// A count as the `uint16` a table stores it in.
fn short(n: usize) -> u16 {
    u16::try_from(n).expect("a small table")
}

/// The tables every face here carries whatever it is for: `cmap` mapping
/// `chars`, each to its glyph, `head` at 1000 units per em, `hhea`, `hmtx` of
/// `advances`, one a glyph from `.notdef`, and `maxp`.
fn plain_tables(chars: &[(char, u16)], advances: &[u16]) -> Vec<([u8; 4], Vec<u8>)> {
    let glyphs = short(advances.len());
    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    let mut hhea = vec![0u8; 36];
    hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    hhea[34..36].copy_from_slice(&glyphs.to_be_bytes());
    let hmtx: Vec<u8> = advances
        .iter()
        .flat_map(|&advance| be16s(&[advance, 0]))
        .collect();
    let mut maxp = 0x0000_5000u32.to_be_bytes().to_vec();
    maxp.extend_from_slice(&glyphs.to_be_bytes());

    let mut sorted = chars.to_vec();
    sorted.sort_unstable();
    let groups = u32::try_from(sorted.len()).expect("a small cmap");
    let mut cmap = be16s(&[0, 1, 3, 10]);
    cmap.extend_from_slice(&12u32.to_be_bytes());
    cmap.extend(be16s(&[12, 0]));
    for value in [16 + groups * 12, 0, groups] {
        cmap.extend_from_slice(&value.to_be_bytes());
    }
    for (c, glyph) in sorted {
        for value in [u32::from(c), u32::from(c), u32::from(glyph)] {
            cmap.extend_from_slice(&value.to_be_bytes());
        }
    }
    vec![
        (*b"cmap", cmap),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (*b"maxp", maxp),
    ]
}

/// A `ClassDef` of format 2 giving each glyph listed its class.
fn classes(of: &[(u16, u16)]) -> Vec<u8> {
    let mut sorted = of.to_vec();
    sorted.sort_unstable();
    let mut out = be16s(&[2, short(sorted.len())]);
    for (glyph, class) in sorted {
        out.extend(be16s(&[glyph, glyph, class]));
    }
    out
}

// ---- A paragraph at a variable instance (FT-07a.7a) ------------------------

/// The characters [`varied_face`] maps: the space, the full stop, `a` to `z`
/// and two combining marks, in the order of their glyphs from 1.
const VARIED_CHARS: &str = " .abcdefghijklmnopqrstuvwxyz\u{301}\u{308}";

/// The words of [`varied_paragraph`]: lower-case Latin with `fi` to ligate,
/// letters to kern and, in one word in three, a combining acute or diaeresis
/// to stand on its base.
const VARIED_WORDS: [&str; 30] = [
    "the",
    "weight",
    "of",
    "a",
    "variable",
    "face",
    "moves",
    "every",
    "stem",
    "and",
    "its",
    "kerning",
    "with",
    "it",
    "finest",
    "office",
    "figure",
    "wavy",
    "vowel",
    "toward",
    "e\u{301}tude",
    "cafe\u{301}",
    "nai\u{308}ve",
    "o\u{308}ver",
    "fiance\u{301}",
    "pa\u{301}te",
    "re\u{301}sume\u{301}",
    "u\u{308}ber",
    "de\u{301}ja\u{301}",
    "sen\u{301}or",
];

/// 1 000 characters of lower-case Latin with combining marks and full stops,
/// from [`VARIED_WORDS`], every one a character [`varied_face`] maps.
pub fn varied_paragraph() -> String {
    thousand(&VARIED_WORDS, Some('.'), 6)
}

/// The user coordinates the varied paragraph is shaped at, by axis tag: no
/// instance [`varied_face`] names, and off both axes' defaults, past the half
/// way at which its `FeatureVariations` take heavier letters.
pub const VARIED_AT: [([u8; 4], f64); 2] = [(*b"wght", 710.0), (*b"wdth", 87.0)];

/// The regions every item variation store of [`varied_face`] interpolates
/// over its two axes, `wght` then `wdth`, each `(start, peak, end)` in 2.14:
/// towards the heaviest, towards the lightest, towards the widest, towards
/// the narrowest, and heavy and narrow together.
const VARIED_REGIONS: [[(i16, i16, i16); 2]; 5] = [
    [(0, 0x4000, 0x4000), (0, 0, 0)],
    [(-0x4000, -0x4000, 0), (0, 0, 0)],
    [(0, 0, 0), (0, 0x4000, 0x4000)],
    [(0, 0, 0), (-0x4000, -0x4000, 0)],
    [(0, 0x4000, 0x4000), (-0x4000, -0x4000, 0)],
];

/// An item variation store of format 1 over [`VARIED_REGIONS`], its one data
/// subtable holding `rows` delta sets, each delta a word by formula within 30
/// units either way.
fn varied_store(rows: u16, seed: u16) -> Vec<u8> {
    let regions = short(VARIED_REGIONS.len());
    let mut list = be16s(&[2, regions]);
    for region in VARIED_REGIONS {
        for (start, peak, end) in region {
            list.extend(signed(&[start, peak, end]));
        }
    }
    let mut data = be16s(&[rows, regions, regions]);
    data.extend(be16s(&(0..regions).collect::<Vec<u16>>()));
    for row in 0..rows {
        for region in 0..regions {
            let step = (row * 17 + region * 23 + seed) % 61;
            data.extend(signed(&[i16::try_from(step).expect("under 61") - 30]));
        }
    }
    assembled32(be16s(&[1, 0, 0, 1, 0, 0]), &[2, 8], &[list, data])
}

/// A `VariationIndex` table naming delta set `inner` of a store's one data
/// subtable.
fn varies(inner: u16) -> Vec<u8> {
    be16s(&[0, inner, 0x8000])
}

/// A `Feature` table naming `lookups` by index.
fn feature(lookups: &[u16]) -> Vec<u8> {
    let mut out = be16s(&[0, short(lookups.len())]);
    out.extend(be16s(lookups));
    out
}

/// A `GSUB` or `GPOS` of version 1.1 whose `DFLT` and `latn` scripts' default
/// language systems name every feature, each feature the lookups given by
/// index, with `variations` its `FeatureVariations`.
fn varied_layout(
    features: &[([u8; 4], &[u16])],
    lookups: &[Vec<u8>],
    variations: &[u8],
) -> Vec<u8> {
    let count = short(features.len());
    let mut lang_sys = be16s(&[0, 0xFFFF, count]);
    lang_sys.extend(be16s(&(0..count).collect::<Vec<u16>>()));
    let script = assembled(be16s(&[0, 0]), &[0], &[lang_sys]);
    let mut scripts = be16s(&[2]);
    scripts.extend_from_slice(b"DFLT\0\0latn\0\0");
    let scripts = assembled(scripts, &[6, 12], &[script.clone(), script]);

    let mut list = be16s(&[count]);
    let mut slots = Vec::new();
    for (tag, _) in features {
        list.extend_from_slice(tag);
        slots.push(list.len());
        list.extend(be16s(&[0]));
    }
    let tables: Vec<Vec<u8>> = features.iter().map(|(_, named)| feature(named)).collect();
    let features = assembled(list, &slots, &tables);

    let mut list = be16s(&[short(lookups.len())]);
    list.extend(vec![0u8; lookups.len() * 2]);
    let slots: Vec<usize> = (0..lookups.len()).map(|at| 2 + at * 2).collect();
    let lookups = assembled(list, &slots, lookups);

    let mut head = be16s(&[1, 1, 0, 0, 0]);
    head.extend_from_slice(&[0; 4]);
    let mut table = assembled(head, &[4, 6, 8], &[scripts, features, lookups]);
    let at = u32::try_from(table.len()).expect("a small table");
    table[10..14].copy_from_slice(&at.to_be_bytes());
    table.extend_from_slice(variations);
    table
}

/// One record of a `FeatureVariations`: the axis, by index, and the 2.14
/// range of it the record holds over, and the lookups feature 0 names there.
struct Over<'a> {
    axis: u16,
    range: [i16; 2],
    lookups: &'a [u16],
}

/// A `FeatureVariations` of `records`, in order, each a condition set of one
/// condition and a substitution of feature 0.
fn feature_variations(records: &[Over<'_>]) -> Vec<u8> {
    let mut head = be16s(&[1, 0, 0, short(records.len())]);
    let (mut slots, mut parts) = (Vec::new(), Vec::new());
    for record in records {
        let mut condition = be16s(&[1, record.axis]);
        condition.extend(signed(&record.range));
        slots.push(head.len());
        parts.push(assembled32(be16s(&[1, 0, 0]), &[2], &[condition]));
        head.extend_from_slice(&[0; 4]);
        slots.push(head.len());
        parts.push(assembled32(
            be16s(&[1, 0, 1, 0, 0, 0]),
            &[8],
            &[feature(record.lookups)],
        ));
        head.extend_from_slice(&[0; 4]);
    }
    assembled32(head, &slots, &parts)
}

/// The letters `rvrn` takes to a heavier or a narrower form, whose glyphs
/// follow the characters'.
const VARIED_ALTERNATES: &str = "aegr";

/// The classes [`varied_face`] kerns by: a first letter's and a second's.
const VARIED_KERNED: [&str; 4] = ["aeo", "vwy", "ft", "rg"];

/// A face of two axes, `wght` from 100 by 400 to 900 and `wdth` from 75 by
/// 100 to 125, for [`varied_paragraph`]: everything a shaped run reads at an
/// instance varies, each by a delta set of its own.
///
/// - `GSUB`'s `FeatureVariations` give the required `rvrn` its lookup, four
///   letters' alternates, at the heavy half of `wght` and at the narrow half
///   of `wdth`; `liga` joins `f` and `i` at every instance.
/// - `GPOS` kerns by a class matrix whose every advance names a
///   `VariationIndex`, adds a second adjustment through `FeatureVariations` at
///   the light half, and stands the two marks on every letter by anchors that
///   move on both axes.
/// - `GDEF`'s item variation store holds the deltas, and `HVAR`'s an advance's
///   for every glyph.
///
/// It draws nothing: shaping reads no outline where `HVAR` states the
/// advances. Every number is an integer, so every target writes the same
/// bytes.
pub fn varied_face() -> Vec<u8> {
    let chars: Vec<char> = VARIED_CHARS.chars().collect();
    let glyph_of = |c: char| -> u16 {
        let at = chars.iter().position(|&of| of == c);
        short(at.expect("a character the face maps") + 1)
    };
    let of = |letters: &str| -> Vec<u16> { letters.chars().map(glyph_of).collect() };
    let mapped: Vec<(char, u16)> = chars.iter().map(|&c| (c, glyph_of(c))).collect();
    let alternate = |n: usize| short(chars.len() + 1 + n);
    let ligature = short(chars.len() + 1 + VARIED_ALTERNATES.len());
    let glyphs = ligature + 1;
    let marks = [glyph_of('\u{301}'), glyph_of('\u{308}')];
    let letters: Vec<u16> = ('a'..='z')
        .map(glyph_of)
        .chain((0..VARIED_ALTERNATES.len()).map(alternate))
        .collect();

    let advances: Vec<u16> = (0..glyphs)
        .map(|glyph| {
            if marks.contains(&glyph) {
                0
            } else if glyph == glyph_of(' ') {
                250
            } else {
                420 + (glyph * 29) % 180
            }
        })
        .collect();

    // SingleSubstFormat2: each alternated letter to its alternate, in the
    // order of the letters' glyphs, which is the alphabet's.
    let mut single = be16s(&[2, 0, short(VARIED_ALTERNATES.len())]);
    single.extend((0..VARIED_ALTERNATES.len()).flat_map(|n| alternate(n).to_be_bytes()));
    let single = assembled(single, &[2], &[covering(&of(VARIED_ALTERNATES))]);
    // LigatureSubstFormat1: `f` then `i`.
    let set = assembled(
        be16s(&[1, 0]),
        &[2],
        &[be16s(&[ligature, 2, glyph_of('i')])],
    );
    let joined = assembled(
        be16s(&[1, 0, 1, 0]),
        &[2, 6],
        &[covering(&[glyph_of('f')]), set],
    );
    let gsub = varied_layout(
        &[(*b"rvrn", &[]), (*b"liga", &[1])],
        &[one_lookup(1, single), one_lookup(4, joined)],
        &feature_variations(&[
            Over {
                axis: 0,
                range: [0x2000, 0x4000],
                lookups: &[0],
            },
            Over {
                axis: 1,
                range: [-0x4000, -0x2000],
                lookups: &[0],
            },
        ]),
    );

    // PairPosFormat2: every pair of the four classes and class 0, an XAdvance
    // and its VariationIndex, the index tables after the matrix.
    let width = VARIED_KERNED.len() + 1;
    let mut classed = Vec::new();
    for (n, letters) in VARIED_KERNED.iter().enumerate() {
        classed.extend(of(letters).into_iter().map(|glyph| (glyph, short(n + 1))));
    }
    let class_def = classes(&classed);
    let first: Vec<u16> = classed.iter().map(|&(glyph, _)| glyph).collect();
    let matrix_at = 16;
    let varies_at = matrix_at + 4 * width * width;
    let mut pairs = be16s(&[2, 0, 0x0044, 0, 0, 0, short(width), short(width)]);
    let mut indices = Vec::new();
    for cell in 0..width * width {
        let row = short(cell);
        let kerned = cell / width > 0 && cell % width > 0;
        let value = if kerned {
            -10 - (row * 7) as i16 % 60
        } else {
            0
        };
        pairs.extend(signed(&[value]));
        pairs.extend(be16s(&[short(varies_at + indices.len())]));
        indices.extend(varies(row));
    }
    pairs.extend(indices);
    let pairs = assembled(
        pairs,
        &[2, 8, 10],
        &[covering(&first), class_def.clone(), class_def],
    );
    let cells = short(width * width);

    // SinglePosFormat1: a letter's advance widened at the light half.
    let mut widened = be16s(&[1, 0, 0x0044, 12, 10]);
    widened.extend(varies(cells));
    let widened = assembled(widened, &[2], &[covering(&of("mnuh"))]);

    // MarkBasePosFormat1: each mark its class, every letter an anchor a class,
    // each anchor's x and y moved by a delta set of its own.
    let anchor = |x: i16, y: i16, inner: u16| -> Vec<u8> {
        let mut out = be16s(&[3]);
        out.extend(signed(&[x, y]));
        out.extend(be16s(&[0, 0]));
        assembled(out, &[6, 8], &[varies(inner), varies(inner + 1)])
    };
    let mut mark_array = be16s(&[2]);
    mark_array.extend(be16s(&[0, 0, 1, 0]));
    let mark_array = assembled(
        mark_array,
        &[4, 8],
        &[anchor(0, 500, cells + 1), anchor(10, 520, cells + 3)],
    );
    let mut base_array = be16s(&[short(letters.len())]);
    let (mut slots, mut anchors) = (Vec::new(), Vec::new());
    for (n, &glyph) in letters.iter().enumerate() {
        for class in 0..2u16 {
            slots.push(base_array.len());
            base_array.extend(be16s(&[0]));
            let x = i16::try_from(advances[usize::from(glyph)] / 2).expect("a small advance");
            let y = 520 + (glyph * 11 % 40) as i16;
            let inner = cells + 5 + 4 * short(n) + 2 * class;
            anchors.push(anchor(x, y, inner));
        }
    }
    let base_array = assembled(base_array, &slots, &anchors);
    let attached = assembled(
        be16s(&[1, 0, 0, 2, 0, 0]),
        &[2, 4, 8, 10],
        &[covering(&marks), covering(&letters), mark_array, base_array],
    );
    let gpos = varied_layout(
        &[(*b"kern", &[0]), (*b"mark", &[1])],
        &[
            one_lookup(2, pairs),
            one_lookup(4, attached),
            one_lookup(1, widened),
        ],
        &feature_variations(&[Over {
            axis: 0,
            range: [-0x4000, -0x2000],
            lookups: &[0, 2],
        }]),
    );

    // GDEF 1.3: letters, the ligature and the marks by class, and the store.
    let mut glyph_classes: Vec<(u16, u16)> = letters.iter().map(|&glyph| (glyph, 1)).collect();
    glyph_classes.push((ligature, 2));
    glyph_classes.extend(marks.map(|mark| (mark, 3)));
    let mut gdef = be16s(&[1, 3, 0, 0, 0, 0, 0, 0, 0]);
    gdef = assembled(gdef, &[4], &[classes(&glyph_classes)]);
    let at = u32::try_from(gdef.len()).expect("a small table");
    gdef[14..18].copy_from_slice(&at.to_be_bytes());
    gdef.extend(varied_store(cells + 5 + 4 * short(letters.len()), 0));

    // HVAR with no map: glyph `n`'s advance takes the store's delta set `n`.
    let mut hvar = be16s(&[1, 0]);
    hvar.extend_from_slice(&20u32.to_be_bytes());
    hvar.extend_from_slice(&[0; 12]);
    hvar.extend(varied_store(glyphs, 11));

    // fvar: the two axes and one instance each side of the default, neither
    // the one the paragraph is shaped at.
    let mut fvar = be16s(&[1, 0, 16, 2, 2, 20, 2, 12]);
    for (n, (tag, stops)) in [(b"wght", [100i32, 400, 900]), (b"wdth", [75, 100, 125])]
        .into_iter()
        .enumerate()
    {
        fvar.extend_from_slice(tag);
        for stop in stops {
            fvar.extend_from_slice(&(stop << 16).to_be_bytes());
        }
        fvar.extend(be16s(&[0, 256 + short(n)]));
    }
    for (n, at) in [[300i32, 100], [900, 75]].into_iter().enumerate() {
        fvar.extend(be16s(&[258 + short(n), 0]));
        for coordinate in at {
            fvar.extend_from_slice(&(coordinate << 16).to_be_bytes());
        }
    }

    let mut tables = plain_tables(&mapped, &advances);
    tables.extend([
        (*b"GDEF", gdef),
        (*b"GPOS", gpos),
        (*b"GSUB", gsub),
        (*b"HVAR", hvar),
        (*b"fvar", fvar),
    ]);
    sfnt_of(tables)
}
