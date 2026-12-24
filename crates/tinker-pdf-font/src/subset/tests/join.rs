//! One face made of several ([`crate::unite`]): cuts of one, and programs that
//! number its glyphs otherwise.

use super::*;
use crate::unite::{Part, Union, UnionRefusal};

const HEAD: u32 = 0x6865_6164;
const HHEA: u32 = 0x6868_6561;
const MAXP: u32 = 0x6D61_7870;
/// A symbolic font's `cmap` subtable.
const SYMBOL: (u16, u16) = (3, 0);

fn glyphs(of: &[u16]) -> BTreeSet<u16> {
    of.iter().copied().collect()
}

/// A part whose glyphs a font finds by their numbers.
fn numbered<'a>(program: &'a [u8], glyphs: &'a BTreeSet<u16>) -> Part<'a> {
    Part {
        program,
        glyphs,
        by_code: false,
    }
}

/// A part whose glyphs a font finds by the codes of its `cmap`.
fn coded<'a>(program: &'a [u8], glyphs: &'a BTreeSet<u16>) -> Part<'a> {
    Part {
        by_code: true,
        ..numbered(program, glyphs)
    }
}

fn drawn(program: &[u8], glyph: u16) -> Vec<Segment> {
    let face = Sfnt::parse(program).expect("a face");
    crate::glyf::outline(&face, glyph)
        .expect("a glyph")
        .segments
}

/// The glyph a code finds, other than `.notdef`.
fn found(program: &[u8], code: u32) -> Option<u16> {
    let face = Sfnt::parse(program).expect("a face");
    let code = char::from_u32(code).expect("a scalar value");
    face.glyph_for_char(code).filter(|glyph| *glyph != 0)
}

fn field(program: &[u8], tag: u32, at: usize) -> u16 {
    let face = Sfnt::parse(program).expect("a face");
    be16(face.table(tag).expect("the table"), at).expect("the field")
}

/// `program` with one of its tables, empty where it has none, as `change`
/// leaves it.
fn changed(program: &[u8], tag: u32, change: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let face = Sfnt::parse(program).expect("a face");
    let mut tables: BTreeMap<u32, Vec<u8>> = BTreeMap::new();
    for &tag in KEEP {
        if let Some(table) = face.table(tag) {
            tables.insert(tag, table.to_vec());
        }
    }
    change(tables.entry(tag).or_default());
    let tables: Vec<(u32, Vec<u8>)> = tables.into_iter().collect();
    assemble(face.version(), &tables)
}

/// `program` with fields of its tables set, each a table, where in it, and the
/// value.
fn with_fields(program: &[u8], fields: &[(u32, usize, i32)]) -> Vec<u8> {
    let mut out = program.to_vec();
    for &(tag, at, value) in fields {
        out = changed(&out, tag, |table| {
            table[at..at + 2].copy_from_slice(&(value as u16).to_be_bytes());
        });
    }
    out
}

/// A cut of `face` by a subsetter that renumbers: its glyph `i` is the face's
/// `picks[i]`, and its one `cmap` subtable, of the platform and the encoding
/// given, has the codes given.
fn renumbered(face: &[u8], picks: &[u16], kind: (u16, u16), codes: &[(u32, u16)]) -> Vec<u8> {
    let from = Sfnt::parse(face).expect("a face");
    let entries = from.table(TAG_GLYF).expect("glyf");
    let (mut glyf, mut loca, mut hmtx) = (Vec::new(), Vec::new(), Vec::new());
    for &pick in picks {
        loca.extend_from_slice(&(glyf.len() as u32).to_be_bytes());
        let (start, end) = glyph_range(&from, pick).expect("a glyph");
        let mut entry = entries[start..end].to_vec();
        for at in component_records(&entry).0 {
            let component = be16(&entry, at).expect("a component");
            let now = picks.iter().position(|pick| *pick == component);
            let now = now.expect("the component is picked") as u16;
            entry[at..at + 2].copy_from_slice(&now.to_be_bytes());
        }
        glyf.extend(entry);
        let bearing = from.left_side_bearing(pick).expect("a bearing");
        hmtx.extend_from_slice(&from.advance(pick).expect("an advance").to_be_bytes());
        hmtx.extend_from_slice(&bearing.to_be_bytes());
    }
    loca.extend_from_slice(&(glyf.len() as u32).to_be_bytes());
    let runs: Vec<Run> = codes
        .iter()
        .map(|(code, glyph)| (*code, 0, *glyph))
        .collect();
    let codes = format_12(&runs).expect("a subtable");

    let count = picks.len() as i32;
    let mut out = with_fields(face, &[(HHEA, 34, count), (MAXP, 4, count)]);
    for (tag, data) in [
        (TAG_GLYF, glyf),
        (TAG_LOCA, loca),
        (0x686D_7478, hmtx),
        (0x636D_6170, cmap_table(&[(kind.0, kind.1, codes)])),
    ] {
        out = changed(&out, tag, |table| *table = data);
    }
    out
}

/// **Cuts of one face are the cut to the glyphs of all**, to the byte, whether
/// a font finds its glyphs by their numbers or by the codes of the `cmap`: so
/// what is made has nothing that a cut would take.
#[test]
fn cuts_of_one_face_are_the_cut_to_the_glyphs_of_all() {
    // Glyph 6 of the one is built of its glyph 3, and the last glyphs of the
    // other share an advance.
    for face in [composite_font(), compressed(&font(8), 3, &[500, 610, 700])] {
        for cuts in [
            vec![glyphs(&[2, 5]), glyphs(&[5, 7])],
            vec![glyphs(&[1]), glyphs(&[6]), glyphs(&[4, 2])],
            vec![glyphs(&[6]), glyphs(&[])],
        ] {
            let programs: Vec<Vec<u8>> = cuts
                .iter()
                .map(|glyphs| subset(&face, glyphs).expect("the cut"))
                .collect();
            for by_code in [false, true] {
                let mut parts = programs.iter().zip(&cuts).map(|(program, glyphs)| Part {
                    program,
                    glyphs,
                    by_code,
                });
                let first = parts.next().expect("a part");
                let mut union = Union::of(first).expect("a face");
                for part in parts {
                    let places = union.join(part).expect("a cut of the same");
                    let mut glyphs = part.glyphs.iter();
                    assert!(glyphs.all(|glyph| places.contains_key(glyph)));
                }
                assert!(union.places().flatten().all(|(from, to)| from == to));
                let all = cuts.iter().flatten().copied().collect();
                let made = union.finish().expect("it reads back");
                assert_eq!(made, subset(&face, &all).expect("the cut"), "{cuts:?}");
            }
        }
    }
}

/// **A glyph whose number is another's gets one of its own**, or the one the
/// same glyph has; and a composite then names its component where that went,
/// whichever of the two is numbered first.
#[test]
fn glyphs_whose_numbers_are_taken_get_others() {
    let face = composite_font();
    let first = renumbered(&face, &[0, 2, 5], SYMBOL, &[]);
    // 1 is the composite, 2 what it is built of, and 3 the first's 1.
    let second = renumbered(&face, &[0, 6, 3, 2], SYMBOL, &[]);
    let (one, two) = (glyphs(&[1, 2]), glyphs(&[1, 3]));
    let mut union = Union::of(numbered(&first, &one)).expect("a face");
    let places = union.join(numbered(&second, &two)).expect("the same face");
    assert_eq!(places, [(1, 4), (2, 3), (3, 1)].into_iter().collect());

    let made = union.finish().expect("it reads back");
    let after = Sfnt::parse(&made).expect("a face");
    assert_eq!(after.glyph_count(), Some(5));
    assert_eq!(components(&after, 4), [3]);
    let before = Sfnt::parse(&face).expect("a face");
    for (place, pick) in [(0u16, 0u16), (1, 2), (2, 5), (3, 3), (4, 6)] {
        assert_eq!(drawn(&made, place), drawn(&face, pick), "glyph {pick}");
        assert_eq!(after.advance(place), before.advance(pick), "glyph {pick}");
    }
}

/// **`.notdef` stands for itself alone**: a glyph that looks as it does keeps a
/// number of its own, since a font that finds glyph 0 has found nothing, and a
/// program whose own `.notdef` is drawn and looks otherwise stays apart, since a
/// reader draws the one there is for whatever a font finds no glyph for.
#[test]
fn notdef_stands_for_itself_alone() {
    let face = font(8);
    let first = renumbered(&face, &[0, 2], SYMBOL, &[]);
    let one = glyphs(&[1]);
    let (all, but_notdef) = (glyphs(&[0, 1, 2]), glyphs(&[1, 2]));
    for (picks, drawn_through, places) in [
        ([0, 0, 3], &all, vec![(0, 0), (1, 2), (2, 3)]),
        ([4, 5, 0], &but_notdef, vec![(1, 2), (2, 3)]),
    ] {
        let second = renumbered(&face, &picks, SYMBOL, &[]);
        let mut union = Union::of(numbered(&first, &one)).expect("a face");
        let got = union.join(numbered(&second, drawn_through));
        let got = got.expect("the same face");
        assert_eq!(got, places.into_iter().collect(), "{picks:?}");
        let made = union.finish().expect("it reads back");
        for (from, to) in got {
            let pick = picks[usize::from(from)];
            assert_eq!(drawn(&made, to), drawn(&face, pick), "glyph {pick}");
        }
    }
    let other = renumbered(&face, &[4, 5, 0], SYMBOL, &[]);
    let mut union = Union::of(numbered(&first, &one)).expect("a face");
    let refused = union.join(numbered(&other, &all));
    assert_eq!(refused, Err(UnionRefusal::Glyph));
}

/// **A code finds the glyph it found**, wherever that is now, and one that finds
/// another glyph in each part keeps them apart, as does a part whose codes are
/// in another kind of subtable: which one a reader asks turns on which there
/// are. The codes of a part whose glyphs are found by number are nobody's.
#[test]
fn a_code_finds_the_glyph_it_found() {
    let face = font(10);
    let first = renumbered(&face, &[0, 2, 5], SYMBOL, &[(0xF041, 1), (0xF042, 2)]);
    let second = renumbered(&face, &[0, 3, 5], SYMBOL, &[(0xF043, 1), (0xF044, 2)]);
    let both = glyphs(&[1, 2]);
    let mut union = Union::of(coded(&first, &both)).expect("a face");
    union.join(coded(&second, &both)).expect("the same face");
    let made = union.finish().expect("it reads back");
    for (code, glyph) in [(0xF041, 1), (0xF042, 2), (0xF043, 3), (0xF044, 2)] {
        assert_eq!(found(&made, code), Some(glyph), "{code:#X}");
    }
    assert_eq!(found(&made, 0xF045), None);

    let one = glyphs(&[1]);
    let clash = renumbered(&face, &[0, 4], SYMBOL, &[(0xF041, 1)]);
    let other = renumbered(&face, &[0, 4], (3, 1), &[(0x45, 1)]);
    for program in [&clash, &other] {
        let refused = union.join(coded(program, &one));
        assert_eq!(refused, Err(UnionRefusal::Code));
        assert_eq!(union.finish().as_ref(), Ok(&made), "it is what it was");
    }
    union.join(numbered(&clash, &one)).expect("found by number");
    let made = union.finish().expect("it reads back");
    assert_eq!(found(&made, 0xF041), Some(1));
}

/// Each kind of subtable is in the form its readers know it in: a Macintosh one
/// trimmed, one past the basic plane in groups, another in segments.
#[test]
fn a_subtable_is_written_in_the_form_of_its_kind() {
    let face = font(10);
    let one = glyphs(&[1]);
    for (kind, code, now, format) in [
        ((1, 0), 0x41, (1, 0), 6),
        ((3, 0), 0xF041, (3, 0), 4),
        ((3, 1), 0x2022, (3, 1), 4),
        ((3, 10), 0x1_F600, (3, 10), 12),
        ((0, 1), 0x2022, (0, 3), 4),
        ((0, 4), 0x1_F600, (0, 4), 12),
    ] {
        let first = renumbered(&face, &[0, 2], kind, &[(code, 1)]);
        let second = renumbered(&face, &[0, 3], kind, &[(code + 1, 1), (code + 9, 1)]);
        let mut union = Union::of(coded(&first, &one)).expect("a face");
        union.join(coded(&second, &one)).expect("the same face");
        let made = union.finish().expect("it reads back");
        for (code, glyph) in [
            (code, Some(1)),
            (code + 1, Some(2)),
            (code + 2, None),
            (code + 9, Some(2)),
        ] {
            assert_eq!(found(&made, code), glyph, "{kind:?} {code:#X}");
        }
        let is = [2, 4, 6, 12].map(|at| field(&made, 0x636D_6170, at));
        assert_eq!(is, [1, now.0, now.1, format], "{kind:?}");
    }
}

/// What a face states of all its glyphs together holds for those of every part:
/// the limits of `maxp`, the box, the widest advance and the least bearing.
#[test]
fn the_extent_is_that_of_every_part() {
    let face = font(8);
    let (one, two) = (glyphs(&[1]), glyphs(&[2]));
    let least_and_most = [
        (HEAD, 36, -5, 3, -5),
        (HEAD, 42, 700, 900, 900),
        (HHEA, 10, 800, 750, 800),
        (HHEA, 12, 2, -20, -20),
        (HHEA, 16, 10, 40_000 - 65_536, 10),
        (MAXP, 6, 4, 40, 40),
    ];
    let with = |glyphs: &BTreeSet<u16>, which: fn(&(u32, usize, i32, i32, i32)) -> i32| {
        let cut = subset(&face, glyphs).expect("the cut");
        let fields = least_and_most
            .each_ref()
            .map(|row| (row.0, row.1, which(row)));
        with_fields(&cut, &fields)
    };
    let (first, second) = (with(&one, |row| row.2), with(&two, |row| row.3));
    let mut union = Union::of(numbered(&first, &one)).expect("a face");
    union.join(numbered(&second, &two)).expect("the same face");
    let made = union.finish().expect("it reads back");
    for (tag, at, _, _, value) in least_and_most {
        assert_eq!(field(&made, tag, at), value as u16, "{tag:#X} at {at}");
    }
}

/// **What glyphs lean on beside their outlines is the same or they stay
/// apart**, and a program that is refused leaves the union as it was.
#[test]
fn what_is_not_alike_stays_apart() {
    let face = composite_font();
    let (one, two) = (glyphs(&[2, 5]), glyphs(&[3, 7]));
    let (missing, itself) = (glyphs(&[40]), glyphs(&[2]));
    let first = subset(&face, &one).expect("the cut");
    let second = subset(&face, &two).expect("the cut");
    let looped = {
        let from = Sfnt::parse(&face).expect("a face");
        let (start, _) = glyph_range(&from, 6).expect("the composite");
        let looped = changed(&face, TAG_GLYF, |glyf| {
            glyf[start + 12..start + 14].copy_from_slice(&6u16.to_be_bytes());
        });
        renumbered(&looped, &[0, 1, 6], SYMBOL, &[])
    };
    let (cff, _) = cff_face(100);
    let unlike = UnionRefusal::Unlike;
    let format = UnionRefusal::Format;
    let cases = [
        (
            "another em",
            with_fields(&second, &[(HEAD, 18, 2048)]),
            &two,
            unlike,
        ),
        (
            "another ascent",
            with_fields(&second, &[(HHEA, 4, 900)]),
            &two,
            unlike,
        ),
        (
            "a program run before its glyphs",
            changed(&second, 0x7072_6570, |prep| prep.push(0x2D)),
            &two,
            unlike,
        ),
        ("a CFF", cff, &two, format),
        ("no program", b"%!PS".to_vec(), &two, format),
        ("a glyph it has not", second.clone(), &missing, format),
        ("a glyph built of itself", looped, &itself, format),
    ];
    let mut union = Union::of(numbered(&first, &one)).expect("a face");
    let before = union.finish().expect("it reads back");
    for (what, program, glyphs, refusal) in &cases {
        let refused = union.join(numbered(program, glyphs));
        assert_eq!(refused, Err(*refusal), "{what}");
        assert_eq!(union.finish().as_ref(), Ok(&before), "{what}");
    }
    union.join(numbered(&second, &two)).expect("the same face");
}

/// A face numbers 65 535 glyphs, and one more is refused.
#[test]
fn a_glyph_past_the_last_number_is_refused() {
    let face = font(4);
    let one = glyphs(&[1]);
    let full = renumbered(&face, &[0; 65_535], SYMBOL, &[]);
    let other = renumbered(&face, &[0, 2], SYMBOL, &[]);
    let mut union = Union::of(numbered(&full, &one)).expect("a face");
    let refused = union.join(numbered(&other, &one));
    assert_eq!(refused, Err(UnionRefusal::TooLarge));
}

/// A program that is damaged is refused or joined as what it now is, first and
/// second, and nothing is read or written where nothing is.
#[test]
fn a_damaged_program_is_no_panic() {
    let face = composite_font();
    let codes = [(0xF041, 1), (0xF042, 2), (0xF043, 3)];
    let whole = renumbered(&face, &[0, 6, 3, 2], SYMBOL, &codes);
    let other = renumbered(&face, &[0, 2, 5, 6, 3], (3, 0), &codes);
    let some = glyphs(&[1, 2, 3]);
    let try_with = |damaged: &[u8]| {
        for (first, second) in [(damaged, &other[..]), (&other[..], damaged)] {
            if let Ok(mut union) = Union::of(coded(first, &some)) {
                let _ = union.join(coded(second, &some));
                let _ = union.finish();
            }
        }
    };
    for at in 0..whole.len() {
        for value in [0, 0x7F, 0xFF] {
            let mut damaged = whole.clone();
            damaged[at] = value;
            try_with(&damaged);
        }
        try_with(&whole[..at]);
    }
}
