//! One CFF made of several ([`crate::unite`]): cuts of one, and programs that
//! have its glyphs in another order.

use super::*;
use crate::cff::STANDARD_STRINGS;
use crate::sfnt::Sfnt;
use crate::subset::{assemble, TAG_CFF, TAG_HEAD};
use crate::unite::{Part, Union, UnionRefusal};

fn glyphs(of: &[u16]) -> BTreeSet<u16> {
    of.iter().copied().collect()
}

fn part<'a>(program: &'a [u8], glyphs: &'a BTreeSet<u16>) -> Part<'a> {
    Part {
        program,
        glyphs,
        by_code: false,
    }
}

/// The places as a map, in the order given.
fn places(of: &[(u16, u16)]) -> BTreeMap<u16, u16> {
    of.iter().copied().collect()
}

/// The program made of the parts and where the glyphs of each are in it, each
/// of them drawn as wide and as it was, and found by the name or the CID it
/// had.
#[track_caller]
fn joined(parts: &[Part<'_>]) -> (Vec<u8>, Vec<BTreeMap<u16, u16>>) {
    let (first, others) = parts.split_first().expect("a part");
    let mut union = Union::of(*first).expect("a program");
    for part in others {
        union.join(*part).expect("it joins");
    }
    let made = union.finish().expect("it reads back");
    let after = Cff::parse(&made).expect("it parses");
    let places: Vec<BTreeMap<u16, u16>> = union.places().cloned().collect();
    for (part, places) in parts.iter().zip(&places) {
        let before = Cff::parse(part.program).expect("a program");
        assert!(part.glyphs.iter().all(|glyph| places.contains_key(glyph)));
        for (&from, &to) in places {
            let (a, b) = (before.outline(from), after.outline(to));
            let (a, b) = (a.expect("a glyph"), b.expect("a glyph"));
            assert_eq!(a.segments, b.segments, "glyph {from}");
            assert_eq!(before.advance(from), after.advance(to), "glyph {from}");
            assert_eq!(before.glyph_name(from), after.glyph_name(to));
            assert_eq!(before.cid_for_gid(from), after.cid_for_gid(to));
        }
    }
    (made, places)
}

/// **Cuts of one program are one**: every glyph of every cut at the number it
/// had, drawn as it was, and nothing else drawn; its subroutines inlined.
#[test]
fn cuts_of_one_program_are_one() {
    let face = subr_font();
    let (one, two) = (glyphs(&[1, 3]), glyphs(&[3, 8]));
    let cut = |glyphs| subset_cff(&face, glyphs).expect("the cut");
    let (first, second) = (cut(&one), cut(&two));
    let (made, places) = joined(&[part(&first, &one), part(&second, &two)]);
    assert!(places.iter().flatten().all(|(from, to)| from == to));
    outlines_agree(&face, &made, &[0, 1, 3, 8]);
    let after = Cff::parse(&made).expect("it parses");
    for left in [2u16, 4, 5, 6, 7] {
        let outline = after.outline(left).expect("a glyph");
        assert!(outline.segments.is_empty(), "glyph {left}");
    }
    assert_eq!((local_subr_count(&made), global_subr_count(&made)), (0, 0));
}

/// An accent and its letter come with the glyph that is built of them, and are
/// found by their names in what is made.
#[test]
fn what_a_glyph_is_built_of_comes_with_it() {
    let face = accented_font();
    let (one, two) = (glyphs(&[1]), glyphs(&[3]));
    let cut = |glyphs| subset_cff(&face, glyphs).expect("the cut");
    let (first, second) = (cut(&one), cut(&two));
    let (made, _) = joined(&[part(&first, &one), part(&second, &two)]);
    outlines_agree(&face, &made, &[1, 2, 3]);
}

/// **A glyph goes where its name is**, and one whose name the first part has
/// not goes past its last, its name with it.
#[test]
fn a_glyph_goes_where_its_name_is() {
    // `A` and `B`; then `C`, the same `A`, and a name of the program's own.
    let first = Font {
        charset: vec![34, 35],
        charstrings: vec![vec![14], box_glyph(600), box_glyph(300)],
        ..Font::default()
    }
    .build();
    let second = Font {
        strings: vec![b"unused".to_vec(), b"longs_t".to_vec()],
        charset: vec![36, 34, 392],
        charstrings: vec![vec![14], box_glyph(450), box_glyph(600), box_glyph(90)],
        ..Font::default()
    }
    .build();
    let (one, two) = (glyphs(&[1, 2]), glyphs(&[1, 2, 3]));
    let (made, got) = joined(&[part(&first, &one), part(&second, &two)]);
    assert_eq!(got[1], places(&[(1, 3), (2, 1), (3, 4)]));
    let after = Cff::parse(&made).expect("it parses");
    assert_eq!(after.glyph_count(), 5);
    for (name, glyph) in [("A", 1), ("B", 2), ("C", 3), ("longs_t", 4)] {
        assert_eq!(after.gid_for_name(name), Some(glyph), "{name}");
    }
}

/// The width a program takes for granted is its own: a glyph that states none
/// is as wide in what is made as it was, and so is one that states how far
/// from another number it is.
#[test]
fn a_glyph_is_as_wide_as_it_was() {
    let with = |widths, sid, charstring: Vec<u8>| {
        Font {
            charset: vec![sid],
            charstrings: vec![vec![14], charstring],
            values: Values {
                widths,
                ..Values::default()
            },
            ..Font::default()
        }
        .build()
    };
    let first = with((500, 600), 34, box_glyph(600));
    let second = with((700, 650), 35, box_glyph(300));
    let stated = with_width(&box_glyph(90), 25.5).expect("a width");
    let third = with((700, 650), 36, stated);
    let one = glyphs(&[1]);
    let (made, _) = joined(&[part(&first, &one), part(&second, &one), part(&third, &one)]);
    let after = Cff::parse(&made).expect("it parses");
    let widths = [1u16, 2, 3].map(|glyph| after.advance(glyph));
    assert_eq!(widths, [Some(500.0), Some(700.0), Some(675.5)]);
}

/// **A CID-keyed glyph goes where its CID is**, under the Font DICT whose
/// private values are its own, one that has them or one that is added with the
/// strings it names.
#[test]
fn a_cid_keyed_glyph_keeps_its_font_dict() {
    let zones = |zone: i32| Values {
        more: entry(6, &[zone, 12]),
        ..Values::default()
    };
    let font = |strings: &[&[u8]], charset: Vec<u16>, sizes: &[i32], fds, fd_of| {
        let mut charstrings = vec![vec![14]];
        charstrings.extend(sizes.iter().map(|size| box_glyph(*size)));
        Font {
            strings: strings.iter().map(|name| name.to_vec()).collect(),
            charset,
            charstrings,
            cid: true,
            fds,
            fd_of,
            ..Font::default()
        }
        .build()
    };
    let first = font(
        &[b"Adobe", b"Identity", b"Latin"],
        vec![5, 9],
        &[100, 200],
        vec![Fd {
            name: Some(393),
            values: zones(-12),
            ..Fd::default()
        }],
        vec![0, 0, 0],
    );
    let second = font(
        &[b"Adobe", b"Identity", b"unused", b"Kana"],
        vec![9, 12, 3],
        &[200, 300, 50],
        vec![
            Fd {
                name: Some(394),
                values: zones(-20),
                ..Fd::default()
            },
            Fd {
                name: Some(393),
                values: zones(-12),
                ..Fd::default()
            },
        ],
        vec![1, 1, 0, 1],
    );
    let (one, two) = (glyphs(&[1, 2]), glyphs(&[1, 2, 3]));
    let (made, got) = joined(&[part(&first, &one), part(&second, &two)]);
    assert_eq!(got[1], places(&[(1, 2), (2, 3), (3, 4)]));
    let after = Cff::parse(&made).expect("it parses");
    assert!(after.is_cid());
    assert_eq!(after.registry_ordering(), Some(("Adobe", "Identity")));
    for (cid, glyph) in [(5, 1), (9, 2), (12, 3), (3, 4)] {
        assert_eq!(after.gid_for_cid(cid), Some(glyph), "CID {cid}");
    }

    let top = top_of(&made);
    let of = |dict: &[(u16, Vec<f64>)], op| dict_get(dict, op).expect("the entry")[0];
    let select = read_fd_select(&made, of(&top, 0x0C25), after.glyph_count());
    assert_eq!(select, [0, 0, 0, 1, 0]);
    let (dicts, _) = Index::parse(&made, of(&top, 0x0C24) as usize).expect("an FDArray");
    assert_eq!(dicts.len(), 2);
    let added = parse_dict(dicts.get(1).expect("the second"));
    let private = read_private(&made, &added).expect("a Private DICT").dict;
    assert_eq!(dict_get(&private, 6), Some(&[-20.0, 12.0][..]));
    let (_, names_end) = Index::parse(&made, 4).expect("a Name INDEX");
    let (_, top_end) = Index::parse(&made, names_end).expect("a Top DICT INDEX");
    let (strings, _) = Index::parse(&made, top_end).expect("a String INDEX");
    let name = of(&added, 0x0C26) as usize - STANDARD_STRINGS.len();
    assert_eq!(strings.get(name), Some(&b"Kana"[..]));
}

/// **A code finds the glyph it found** by the encoding a program has of its
/// own, and one that finds another glyph in each keeps the two apart.
#[test]
fn a_code_finds_the_glyph_it_found() {
    let font = |charset: Vec<u16>, sizes: &[i32], codes: &[u8]| {
        let mut charstrings = vec![vec![14]];
        charstrings.extend(sizes.iter().map(|size| box_glyph(*size)));
        // Format 0: a code for each glyph, in order.
        let mut encoding = vec![0, codes.len() as u8];
        encoding.extend_from_slice(codes);
        Font {
            charset,
            charstrings,
            encoding: Some(encoding),
            ..Font::default()
        }
        .build()
    };
    let first = font(vec![34, 35], &[600, 300], &[0x43, 0x41]);
    let second = font(vec![36, 34], &[450, 600], &[0x42, 0x43]);
    let clash = font(vec![37], &[90], &[0x41]);
    let (one, both) = (glyphs(&[1]), glyphs(&[1, 2]));
    let coded = |program, glyphs| Part {
        by_code: true,
        ..part(program, glyphs)
    };
    let (made, _) = joined(&[coded(&first, &both), coded(&second, &both)]);
    let after = Cff::parse(&made).expect("it parses");
    for (code, glyph) in [
        (0x41, Some(2)),
        (0x42, Some(3)),
        (0x43, Some(1)),
        (0x44, None),
    ] {
        assert_eq!(after.gid_for_code(code), glyph, "{code:#X}");
    }

    let mut union = Union::of(coded(&first, &both)).expect("a program");
    let refused = union.join(coded(&clash, &one));
    assert_eq!(refused, Err(UnionRefusal::Code));
    // Found by its name, the glyph has no code to keep, and the encoding is
    // the first part's as it was.
    union.join(part(&clash, &one)).expect("found by name");
    let made = union.finish().expect("it reads back");
    let after = Cff::parse(&made).expect("it parses");
    assert_eq!(after.gid_for_code(0x41), Some(2));
}

/// **What is not the same in both stays apart**, and a program that is refused
/// leaves the union as it was.
#[test]
fn what_is_not_alike_stays_apart() {
    let plain = |change: &dyn Fn(&mut Font)| {
        let mut font = Font {
            charset: vec![34, 35],
            charstrings: vec![vec![14], box_glyph(600), box_glyph(300)],
            ..Font::default()
        };
        change(&mut font);
        font.build()
    };
    let first = plain(&|_| {});
    let (one, two, missing) = (glyphs(&[1]), glyphs(&[1, 2]), glyphs(&[3]));
    let glyph = UnionRefusal::Glyph;
    let unlike = UnionRefusal::Unlike;
    let format = UnionRefusal::Format;
    let cases = [
        (
            "another glyph of the name",
            plain(&|font| font.charstrings[1] = box_glyph(601)),
            &two,
            glyph,
        ),
        (
            "the glyph of the name, wider",
            plain(&|font| font.values.widths = (610, 600)),
            &two,
            glyph,
        ),
        (
            "other zones",
            plain(&|font| font.values.more = entry(6, &[-20, 20])),
            &two,
            unlike,
        ),
        (
            "outlines that are stroked",
            plain(&|font| font.top = entry(0x0C05, &[2])),
            &two,
            unlike,
        ),
        (
            "a CID-keyed program",
            plain(&|font| {
                font.strings = vec![b"Adobe".to_vec(), b"Identity".to_vec()];
                font.cid = true;
                font.fds = vec![Fd::default()];
            }),
            &two,
            unlike,
        ),
        ("no program", b"%!PS".to_vec(), &two, format),
        ("a glyph it has not", first.clone(), &missing, format),
    ];
    let mut union = Union::of(part(&first, &one)).expect("a program");
    let before = union.finish().expect("it reads back");
    for (what, program, glyphs, refusal) in &cases {
        let refused = union.join(part(program, glyphs));
        assert_eq!(refused, Err(*refusal), "{what}");
        assert_eq!(union.finish().as_ref(), Ok(&before), "{what}");
    }
    union.join(part(&first, &two)).expect("the same program");
}

/// **An `OpenType` face is joined with cuts of it**, whose other tables are the
/// same and go by the numbers of the glyphs; one that would have a glyph at
/// another number is refused.
#[test]
fn a_cff_in_a_face_keeps_its_numbers() {
    let wrapped = |cff: Vec<u8>, units: u16| {
        let mut head = vec![0u8; 54];
        head[18..20].copy_from_slice(&units.to_be_bytes());
        assemble(0x4F54_544F, &[(TAG_CFF, cff), (TAG_HEAD, head)])
    };
    let face = wrapped(plain_font(), 1000);
    let (one, two) = (glyphs(&[1]), glyphs(&[3]));
    let cut = |glyphs| crate::subset(&face, glyphs).expect("the cut");
    let (first, second) = (cut(&one), cut(&two));
    let swapped = Font {
        charset: vec![35, 34],
        charstrings: vec![vec![14], box_glyph(300), box_glyph(600)],
        ..Font::default()
    }
    .build();
    let last = glyphs(&[2]);
    let cases = [
        (
            "another em",
            wrapped(plain_font(), 2048),
            &two,
            UnionRefusal::Unlike,
        ),
        (
            "another order",
            wrapped(swapped, 1000),
            &last,
            UnionRefusal::Moved,
        ),
        ("a bare CFF", plain_font(), &two, UnionRefusal::Format),
    ];
    let mut union = Union::of(part(&first, &one)).expect("a face");
    for (what, program, glyphs, refusal) in &cases {
        let refused = union.join(part(program, glyphs));
        assert_eq!(refused, Err(*refusal), "{what}");
    }

    let got = union.join(part(&second, &two)).expect("a cut of the same");
    assert_eq!(got, places(&[(3, 3)]));
    let made = union.finish().expect("it reads back");
    let made = Sfnt::parse(&made).expect("a face");
    let before = Sfnt::parse(&first).expect("a face");
    assert_eq!(made.version(), before.version());
    let head = |face: &Sfnt<'_>| face.table(TAG_HEAD).expect("head")[12..].to_vec();
    assert_eq!(head(&made), head(&before));
    let cff = made.table(TAG_CFF).expect("a CFF");
    outlines_agree(&plain_font(), cff, &[0, 1, 3]);
}

/// A program that is damaged is refused or joined as what it now is, first and
/// second, and nothing is read or written where nothing is.
#[test]
fn a_damaged_program_is_no_panic() {
    let some = glyphs(&[1, 2]);
    let try_with = |damaged: &[u8], other: &[u8]| {
        for (first, second) in [(damaged, other), (other, damaged)] {
            let [first, second] = [first, second].map(|program| Part {
                by_code: true,
                ..part(program, &some)
            });
            if let Ok(mut union) = Union::of(first) {
                let _ = union.join(second);
                let _ = union.finish();
            }
        }
    };
    let named = |charset: Vec<u16>, first: i32| {
        Font {
            strings: vec![b"alpha".to_vec()],
            charset,
            charstrings: vec![vec![14], box_glyph(first), box_glyph(300), box_glyph(90)],
            encoding: Some(vec![0, 3, 0x43, 0x41, 0x42]),
            ..Font::default()
        }
        .build()
    };
    let keyed = |charset: Vec<u16>| {
        Font {
            strings: vec![b"Adobe".to_vec(), b"Identity".to_vec()],
            charset,
            charstrings: vec![vec![14], box_glyph(600), box_glyph(300), box_glyph(90)],
            cid: true,
            fds: vec![Fd::default(), Fd::default()],
            fd_of: vec![0, 1, 0, 1],
            ..Font::default()
        }
        .build()
    };
    for (whole, other) in [
        (named(vec![34, 35, 391], 600), named(vec![36, 391, 37], 300)),
        (keyed(vec![5, 9, 12]), keyed(vec![3, 9, 12])),
    ] {
        for at in 0..whole.len() {
            for value in [0, 0x7F, 0xFF] {
                let mut damaged = whole.clone();
                damaged[at] = value;
                try_with(&damaged, &other);
            }
            try_with(&whole[..at], &other);
        }
    }
}
