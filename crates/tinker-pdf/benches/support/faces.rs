//! The faces and font programs the fonts group generates for the
//! capabilities no committed face shows whole.
//!
//! Each is written here byte by byte by formula, in integers and no float, so
//! every target and every revision writes the same bytes, as `inputs.rs`'s
//! column and colour faces are. `inputs.rs` takes this file as a module of its
//! own and re-exports it, so what reaches its generators by path reaches
//! these.

use super::{
    assembled, be16s, charstring_numbers, covering, one_lookup, sfnt_of, thousand, type1_cipher,
};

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

// ---- A paragraph through an AAT face (FT-07c.19) ---------------------------

/// The characters [`aat_face`] maps: the space, the full stop, `a` to `z` and
/// a combining acute, in the order of their glyphs from 1.
const AAT_CHARS: &str = " .abcdefghijklmnopqrstuvwxyz\u{301}";

/// How many glyphs stand after the characters': three swashes, two ligatures,
/// two alternates and the connector the insertion subtable puts in.
const AAT_FORMS: u16 = 8;

/// The words of [`aat_paragraph`], between them met by every subtable of
/// [`aat_face`]'s chain and of its `kerx`. Two hold a ligature, about as often
/// as running English does: each ligature a run forms stays on its component
/// stack, which is sixteen deep.
const AAT_WORDS: [&str; 32] = [
    "the",
    "there",
    "over",
    "own",
    "one",
    "window",
    "tower",
    "grey",
    "yarn",
    "great",
    "green",
    "present",
    "read",
    "true",
    "tree",
    "sum",
    "auto",
    "user",
    "avenue",
    "have",
    "text",
    "box",
    "tomb",
    "ma\u{301}s",
    "o\u{301}pera",
    "this",
    "with",
    "order",
    "string",
    "young",
    "field",
    "flow",
];

/// 1 000 characters of lower-case Latin with combining acutes and full stops,
/// from [`AAT_WORDS`], every one a character [`aat_face`] maps.
pub fn aat_paragraph() -> String {
    thousand(&AAT_WORDS, Some('.'), 7)
}

/// Big-endian `u32`s.
fn be32s(values: &[u32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_be_bytes())
        .collect()
}

/// A length or an offset as the `uint32` a table stores it in.
fn long(n: usize) -> u32 {
    u32::try_from(n).expect("a small table")
}

/// `bytes` padded to a multiple of four.
fn quads(mut bytes: Vec<u8>) -> Vec<u8> {
    bytes.resize(bytes.len().next_multiple_of(4), 0);
    bytes
}

/// An AAT lookup table of format 6: each glyph and its value, sorted, the
/// binary-search fields the format states for them and the `0xFFFF` guard;
/// four-byte values where `wide`.
fn aat_lookup(pairs: &[(u16, u32)], wide: bool) -> Vec<u8> {
    let mut sorted = pairs.to_vec();
    sorted.sort_unstable();
    let unit: u16 = if wide { 6 } else { 4 };
    let units = short(sorted.len());
    let power = 1u16 << units.ilog2();
    let mut out = be16s(&[
        6,
        unit,
        units,
        unit * power,
        short(units.ilog2() as usize),
        unit * (units - power),
    ]);
    for (glyph, value) in sorted.into_iter().chain([(0xFFFF, 0)]) {
        out.extend_from_slice(&glyph.to_be_bytes());
        if wide {
            out.extend_from_slice(&value.to_be_bytes());
        } else {
            out.extend_from_slice(&short(value as usize).to_be_bytes());
        }
    }
    out
}

/// An extended state table: its header — the class count and the offsets of
/// its three parts — and `words` more for the subtable to fill, then its class
/// lookup, its lines of entry indices, one a state, and its entries. Class 4
/// is `first`'s glyphs, 5 `second`'s, and a class the lookup does not name is
/// out of bounds; states 0 and 1 are the start of the text and of a line.
fn machine(
    words: usize,
    first: &[u16],
    second: &[u16],
    lines: &[[u16; 6]],
    entries: &[&[u16]],
) -> Vec<u8> {
    let classes: Vec<(u16, u32)> = first
        .iter()
        .map(|&glyph| (glyph, 4))
        .chain(second.iter().map(|&glyph| (glyph, 5)))
        .collect();
    let mut out = vec![0u8; 16 + 4 * words];
    let class_at = long(out.len());
    out.extend(quads(aat_lookup(&classes, false)));
    let line_at = long(out.len());
    out.extend(quads(lines.iter().flat_map(|line| be16s(line)).collect()));
    let entry_at = long(out.len());
    out.extend(quads(
        entries.iter().flat_map(|entry| be16s(entry)).collect(),
    ));
    out[..16].copy_from_slice(&be32s(&[6, class_at, line_at, entry_at]));
    out
}

/// `body`, a [`machine`] of at least one more header word, with `part` after
/// it and that part's offset in word `word` after the header's four, `flags`
/// in the bits above it.
fn with_part(mut body: Vec<u8>, word: usize, flags: u32, part: &[u8]) -> Vec<u8> {
    let at = 16 + 4 * word;
    let offset = flags | long(body.len());
    body[at..at + 4].copy_from_slice(&offset.to_be_bytes());
    body.extend_from_slice(part);
    body
}

/// The lines of a machine that acts where a class 5 glyph follows a class 4
/// one: entry 1 in every state at class 4, which goes to state 2, and entry 2
/// at class 5 in state 2.
const PAIRING: [[u16; 6]; 3] = [[0, 0, 0, 0, 1, 0], [0, 0, 0, 0, 1, 0], [0, 0, 0, 0, 1, 2]];

/// No substitution, no list: the index an entry names for none.
const NONE: u16 = 0xFFFF;

/// The numbers [`aat_face`]'s `kerx` moves pairs by, a subtable a value: the
/// ordered pairs of format 0, the classes of format 2, the index array of
/// format 6, and the two values format 1's context gives `t` and `h`.
const AAT_KERNS: [i16; 5] = [-60, -45, -25, -12, -8];

/// A face whose layout is Apple's: a `morx` of one chain that runs a subtable
/// of every type the manual defines, a `kerx` of one subtable of every format,
/// and a `trak`; no `GSUB` and no `GPOS`, so every run of it is shaped through
/// them.
///
/// The chain, in order: a contextual subtable (type 1) that swashes `v`, `w`
/// and `n` after `o`; a ligature subtable (type 2) that joins `f` with `i` and
/// with `l`; a noncontextual one (type 4) that takes `g` and `y` to an
/// alternate; a rearrangement (type 0) that turns `re` about; and an insertion
/// (type 5) that puts a connector after `u`. The `kerx` kerns `av` by ordered
/// pairs (format 0), `t` before a round letter by classes (format 2), `ox`
/// through an index array (format 6) and `th` by context (format 1), and
/// stands the acute on `a` and `o` by coordinates (format 4). The `trak`'s
/// normal track is 20 units at 12 points and 8 at 24.
///
/// It draws nothing: shaping reads no outline here. Every number is an
/// integer, so every target writes the same bytes.
pub fn aat_face() -> Vec<u8> {
    let chars: Vec<char> = AAT_CHARS.chars().collect();
    let glyph_of = |c: char| -> u16 {
        let at = chars.iter().position(|&of| of == c);
        short(at.expect("a character the face maps") + 1)
    };
    let of = |letters: &str| -> Vec<u16> { letters.chars().map(glyph_of).collect() };
    let mapped: Vec<(char, u16)> = chars.iter().map(|&c| (c, glyph_of(c))).collect();
    let form = |n: u16| short(chars.len()) + 1 + n;
    let glyphs = form(AAT_FORMS);
    let acute = glyph_of('\u{301}');
    let advances: Vec<u16> = (0..glyphs)
        .map(|glyph| match glyph {
            _ if glyph == acute => 0,
            _ if glyph == glyph_of(' ') => 250,
            _ => 400 + (glyph * 37) % 220,
        })
        .collect();

    // One `morx` subtable: its length, its coverage — for text either way up,
    // of type `kind` — the chain's one flag, and its body.
    let subtable = |kind: u32, body: Vec<u8>| -> Vec<u8> {
        let body = quads(body);
        let mut out = be32s(&[long(12 + body.len()), 0x2000_0000 | kind, 1]);
        out.extend(body);
        out
    };
    let swash = {
        let forms: Vec<(u16, u32)> = of("vwn")
            .into_iter()
            .zip(0..)
            .map(|(glyph, n)| (glyph, u32::from(form(n))))
            .collect();
        let entries: [&[u16]; 3] = [&[0, 0, NONE, NONE], &[2, 0, NONE, NONE], &[0, 0, NONE, 0]];
        let table = machine(1, &of("o"), &of("vwn"), &PAIRING, &entries);
        // The array of per-glyph tables' offsets, one of them, and the table.
        let mut tables = be32s(&[4]);
        tables.extend(aat_lookup(&forms, false));
        subtable(1, with_part(table, 0, 0, &tables))
    };
    let ligature = {
        let entries: [&[u16]; 3] = [&[0, 0, 0], &[2, 0x8000, 0], &[0, 0xA000, 0]];
        let table = machine(3, &of("f"), &of("il"), &PAIRING, &entries);
        // A component's action adds the glyph's index to a 30-bit offset for
        // its place in the component table: `f` at 0, `i` to `l` from 1. The
        // last popped, `f`, ends the list and stores.
        let place = |at: u32, glyph: char| at.wrapping_sub(u32::from(glyph_of(glyph)));
        let actions = be32s(&[
            place(1, 'i') & 0x3FFF_FFFF,
            0x8000_0000 | (place(0, 'f') & 0x3FFF_FFFF),
        ]);
        let table = with_part(table, 0, 0, &actions);
        let table = with_part(table, 1, 0, &be16s(&[0, 0, 0, 0, 1]));
        subtable(2, with_part(table, 2, 0, &be16s(&[form(3), form(4)])))
    };
    let alternate = subtable(
        4,
        aat_lookup(
            &[
                (glyph_of('g'), u32::from(form(5))),
                (glyph_of('y'), u32::from(form(6))),
            ],
            false,
        ),
    );
    let rearranged = {
        // `r` marks the first glyph, `e` after it the last under verb 3,
        // `AxD` to `DxA`.
        let entries: [&[u16]; 3] = [&[0, 0], &[2, 0x8000], &[0, 0x2003]];
        subtable(0, machine(0, &of("r"), &of("e"), &PAIRING, &entries))
    };
    let inserted = {
        // One glyph after the current one, kashida-like.
        let entries: [&[u16]; 2] = [&[0, 0, NONE, NONE], &[0, 0x2020, 0, NONE]];
        let lines = [[0, 0, 0, 0, 1, 0]; 2];
        let table = machine(1, &of("u"), &[], &lines, &entries);
        subtable(5, with_part(table, 0, 0, &be16s(&[form(7)])))
    };
    let chain = [swash, ligature, alternate, rearranged, inserted];
    let subtables = long(chain.len());
    let chain = chain.concat();
    let mut morx = be16s(&[2, 0]);
    morx.extend(be32s(&[1, 1, long(16 + chain.len()), 0, subtables]));
    morx.extend(chain);

    // One `kerx` subtable of `format`, for a horizontal line and kerning
    // along it, with no variation tuples.
    let kerx_subtable = |format: u32, body: Vec<u8>| -> Vec<u8> {
        let body = quads(body);
        let mut out = be32s(&[long(12 + body.len()), format, 0]);
        out.extend(body);
        out
    };
    let ordered = {
        let mut out = be32s(&[2, 12, 1, 0]);
        for (left, right) in [('a', 'v'), ('v', 'e')] {
            out.extend(be16s(&[glyph_of(left), glyph_of(right)]));
            out.extend(signed(&[AAT_KERNS[0]]));
        }
        kerx_subtable(0, out)
    };
    let classed = {
        // A row and a column a class as byte offsets in the array, every
        // offset from the subtable's start: row 0 and column 0 are no class.
        let rows = aat_lookup(&[(glyph_of('t'), 4)], false);
        let columns: Vec<(u16, u32)> = of("eo").into_iter().map(|glyph| (glyph, 2)).collect();
        let columns = aat_lookup(&columns, false);
        let rows_at = 12 + 16;
        let columns_at = rows_at + rows.len();
        let mut out = be32s(&[
            4,
            long(rows_at),
            long(columns_at),
            long(columns_at + columns.len()),
        ]);
        out.extend(rows);
        out.extend(columns);
        out.extend(signed(&[0, 0, 0, AAT_KERNS[1]]));
        kerx_subtable(2, out)
    };
    let indexed = {
        // Four-byte values, a row's index multiplied by the column count.
        let rows = aat_lookup(&[(glyph_of('o'), 2)], true);
        let columns = aat_lookup(&[(glyph_of('x'), 1)], true);
        let rows_at = 12 + 20;
        let columns_at = rows_at + rows.len();
        let mut out = be32s(&[1]);
        out.extend(be16s(&[2, 2]));
        out.extend(be32s(&[
            long(rows_at),
            long(columns_at),
            long(columns_at + columns.len()),
        ]));
        out.extend(rows);
        out.extend(columns);
        for value in [0, 0, 0, i32::from(AAT_KERNS[2])] {
            out.extend_from_slice(&value.to_be_bytes());
        }
        kerx_subtable(6, out)
    };
    let contextual = {
        // `t` clears the stack and pushes itself; `h` after it pushes itself
        // and pops both.
        let entries: [&[u16]; 3] = [&[0, 0, NONE], &[2, 0xA000, NONE], &[0, 0x8000, 0]];
        let table = machine(1, &of("t"), &of("h"), &PAIRING, &entries);
        let mut values = signed(&AAT_KERNS[3..]);
        values.extend(be16s(&[0xFFFF]));
        kerx_subtable(1, with_part(table, 0, 0, &values))
    };
    let attached = {
        // The base marks itself; the acute after it stands its point (60, 520)
        // on the base's (230, 540), action type 2 in the offset's top bits.
        let entries: [&[u16]; 3] = [&[0, 0, NONE], &[2, 0x8000, NONE], &[0, 0, 0]];
        let table = machine(1, &of("ao"), &[acute], &PAIRING, &entries);
        let points = signed(&[230, 540, 60, 520]);
        kerx_subtable(4, with_part(table, 0, 2 << 30, &points))
    };
    let kerns = [ordered, classed, indexed, contextual, attached];
    let mut kerx = be16s(&[2, 0]);
    kerx.extend(be32s(&[long(kerns.len())]));
    kerx.extend(kerns.concat());

    // The normal track, 0, at its two sizes.
    let mut trak = be32s(&[0x0001_0000]);
    trak.extend(be16s(&[0, 12, 0, 0, 1, 2]));
    trak.extend(be32s(&[28, 0]));
    trak.extend(be16s(&[256, 36]));
    trak.extend(be32s(&[12 << 16, 24 << 16]));
    trak.extend(signed(&[20, 8]));

    let mut tables = plain_tables(&mapped, &advances);
    tables.extend([(*b"kerx", kerx), (*b"morx", morx), (*b"trak", trak)]);
    sfnt_of(tables)
}

// ---- A Type 42 and a multiple-master program (FT-10.6) ---------------------

/// The most of a face's bytes one `/sfnts` string of [`type42_program`]
/// carries: even, as Technical Note #5012 has a string's face data be, and
/// under PostScript's 65 535 with the padding byte after it.
const SFNTS_PIECE: usize = 32_000;

/// A Type 42 program around `face`, of `glyphs` glyphs, as Technical Note
/// #5012 lays one out: the face in hexadecimal `/sfnts` strings, sixteen
/// bytes a line and a padding byte at each string's end, `/Encoding
/// StandardEncoding`, and `/CharStrings` naming every glyph `g` and its index
/// but the first, `.notdef`.
pub fn type42_program(face: &[u8], glyphs: u16) -> Vec<u8> {
    let mut out = b"%!PS-TrueTypeFont-65536-65536-1\n\
        11 dict begin\n\
        /FontName /BenchType42 def\n\
        /Encoding StandardEncoding def\n\
        /PaintType 0 def\n\
        /FontMatrix [1 0 0 1 0 0] def\n\
        /FontBBox [-1 -1 2 2] def\n\
        /FontType 42 def\n\
        /sfnts [\n"
        .to_vec();
    let mut whole = face.to_vec();
    whole.resize(whole.len().next_multiple_of(2), 0);
    for piece in whole.chunks(SFNTS_PIECE) {
        out.push(b'<');
        for (at, byte) in piece.iter().chain([&0]).enumerate() {
            if at > 0 && at % 16 == 0 {
                out.push(b'\n');
            }
            out.extend([byte >> 4, byte & 15].map(|digit| b"0123456789ABCDEF"[usize::from(digit)]));
        }
        out.extend_from_slice(b">\n");
    }
    out.extend_from_slice(
        format!("] def\n/CharStrings {glyphs} dict dup begin\n/.notdef 0 def\n").as_bytes(),
    );
    for glyph in 1..glyphs {
        out.extend_from_slice(format!("/g{glyph} {glyph} def\n").as_bytes());
    }
    out.extend_from_slice(b"end readonly def\nFontName currentdict end definefont pop\n");
    out
}

/// How many glyphs [`multiple_master_program`] holds, `.notdef` first: about
/// a text face's.
pub const MULTIPLE_MASTER_GLYPHS: usize = 229;

/// The design vector the program is instanced at, `Weight` then `Width`:
/// between its masters on both axes and off its default instance.
pub const MULTIPLE_MASTER_AT: [f64; 2] = [500.0, 700.0];

/// One group of a multiple-master charstring, as the *Type 1 Font Format
/// Supplement* writes it in section 3.11: each quantity's value in the first
/// master, then each quantity's difference in every other master, then a call
/// of the subroutine that blends as many quantities as the group holds.
/// `quantity` answers the `q`th quantity's value in master `m`.
fn blended(quantities: usize, quantity: &dyn Fn(usize, i32) -> i32) -> Vec<u8> {
    let mut out: Vec<i32> = (0..quantities).map(|q| quantity(q, 0)).collect();
    for q in 0..quantities {
        out.extend((1..4).map(|m| quantity(q, m) - quantity(q, 0)));
    }
    // Subroutines 4 to 8 blend 1, 2, 3, 4 and 6 quantities.
    let subroutine = match quantities {
        1..=4 => quantities + 3,
        6 => 8,
        other => panic!("no blend subroutine takes {other} quantities"),
    };
    out.push(i32::try_from(subroutine).expect("under nine"));
    let mut bytes = charstring_numbers(&out);
    bytes.push(10); // callsubr
    bytes
}

/// A multiple-master Type 1 program of two axes, `Weight` and `Width`, and
/// four masters at the corners of its blend space, by formula: every glyph
/// but the first a contour of eight to fifteen pieces — lines, horizontal,
/// vertical and free, and curves — whose every operand is blended, and whose
/// blends go through the subroutines the supplement gives them, each calling
/// one of its othersubrs 14 to 18.
pub fn multiple_master_program() -> Vec<u8> {
    let n = charstring_numbers;
    let mut subrs: Vec<Vec<u8>> = vec![
        [n(&[3, 0]), vec![12, 16, 12, 17, 12, 17, 12, 33, 11]].concat(),
        [n(&[0, 1]), vec![12, 16, 11]].concat(),
        [n(&[0, 2]), vec![12, 16, 11]].concat(),
        vec![11],
    ];
    for (othersubr, quantities) in [(14, 1), (15, 2), (16, 3), (17, 4), (18, 6)] {
        // The operands the group pushed, the othersubr, and a pop a quantity.
        let mut code = n(&[4 * quantities, othersubr]);
        code.extend_from_slice(&[12, 16]);
        for _ in 0..quantities {
            code.extend_from_slice(&[12, 17]);
        }
        code.push(11);
        subrs.push(code);
    }

    let glyphs: Vec<Vec<u8>> = (0..MULTIPLE_MASTER_GLYPHS)
        .map(|glyph| {
            let g = i32::try_from(glyph).expect("a few hundred");
            if glyph == 0 {
                return [n(&[0, 500]), vec![13, 14]].concat();
            }
            // Heavier masters are wider, wider ones wider still.
            let grown = |m: i32, by: i32| (m % 2) * by + (m / 2) * 2 * by;
            let mut code = blended(2, &|q, m| match q {
                0 => 20 + g % 40 + grown(m, 6),
                _ => 420 + g * 37 % 260 + grown(m, 45),
            });
            code.push(13); // hsbw
            code.extend(blended(2, &|q, m| match q {
                0 => g % 30 + grown(m, 3),
                _ => g % 50 - 10,
            }));
            code.push(21); // rmoveto
            for piece in 0..8 + g % 8 {
                // Each piece turns the pen a quarter on, so a contour closes
                // about where it opened.
                let (along, up) = [(1, 0), (0, 1), (-1, 0), (0, -1)][(piece % 4) as usize];
                let length = move |m: i32| 60 + (g * 13 + piece * 29) % 90 + grown(m, 9);
                match (g + piece) % 3 {
                    0 if along != 0 => {
                        code.extend(blended(1, &|_, m| along * length(m)));
                        code.push(6); // hlineto
                    }
                    0 => {
                        code.extend(blended(1, &|_, m| up * length(m)));
                        code.push(7); // vlineto
                    }
                    1 => {
                        code.extend(blended(2, &|q, m| match q {
                            0 => along * length(m) + 7 * up,
                            _ => up * length(m) - 7 * along,
                        }));
                        code.push(5); // rlineto
                    }
                    _ => {
                        code.extend(blended(6, &|q, m| {
                            let third = length(m) / 3;
                            match q {
                                0 => along * third,
                                1 => up * third + 11 * along,
                                2 => along * third + 9 * up,
                                3 => up * third,
                                4 => along * third,
                                _ => up * third - 11 * along,
                            }
                        }));
                        code.push(8); // rrcurveto
                    }
                }
            }
            code.extend_from_slice(&[9, 14]); // closepath, endchar
            code
        })
        .collect();

    let mut out = b"%!PS-AdobeFont-1.0: BenchMM 001.000\n\
        /FontInfo 5 dict dup begin\n\
        /BlendAxisTypes [/Weight /Width ] def\n\
        /BlendDesignPositions [[0 0] [1 0] [0 1] [1 1]] def\n\
        /BlendDesignMap [[[100 0][900 1]] [[0 0][400 0.5][1000 1]]] def\n\
        end readonly def\n\
        /FontName /BenchMM def\n\
        /WeightVector [0.125 0.375 0.125 0.375 ] def\n\
        /FontMatrix [0.001 0 0 0.001 0 0] readonly def\n\
        /Encoding StandardEncoding def\n\
        currentfile eexec\n"
        .to_vec();
    let lead = [0x55u8; 4];
    let mut private = b"dup /Private 8 dict dup begin\n/lenIV 4 def\n".to_vec();
    private.extend_from_slice(format!("/Subrs {} array\n", subrs.len()).as_bytes());
    for (index, code) in subrs.iter().enumerate() {
        let encrypted = type1_cipher(code, 4330, &lead);
        private.extend_from_slice(format!("dup {index} {} RD ", encrypted.len()).as_bytes());
        private.extend_from_slice(&encrypted);
        private.extend_from_slice(b" NP\n");
    }
    private.extend_from_slice(
        format!("ND\n/CharStrings {} dict dup begin\n", glyphs.len()).as_bytes(),
    );
    for (index, code) in glyphs.iter().enumerate() {
        let encrypted = type1_cipher(code, 4330, &lead);
        let name = if index == 0 {
            ".notdef".to_string()
        } else {
            format!("g{index}")
        };
        private.extend_from_slice(format!("/{name} {} RD ", encrypted.len()).as_bytes());
        private.extend_from_slice(&encrypted);
        private.extend_from_slice(b" ND\n");
    }
    private.extend_from_slice(b"end\nend\n");
    out.extend(type1_cipher(&private, 55_665, &lead));
    out
}
