//! The lookups and structures aots has no fixture for, against tables this
//! repository assembles itself.
//!
//! `tests/aots.rs` is the stronger suite and says so: its expectations were
//! written by the people who wrote the specification, so it can catch a
//! misreading. **This file cannot.** The same author wrote the table and the
//! reader, so it can only catch a disagreement between them — which is why
//! every test here is built to fail loudly if the code it exercises were
//! deleted, and why `aots_does_not_reach_these` in the other file names
//! exactly what has to be covered here rather than leaving the division to
//! memory.
//!
//! What that buys, and it is not nothing: a hand-built table is the only way
//! to reach a case no shipped font contains — a lookup that names itself, an
//! extension subtable pointing at another extension, a substitution that
//! would grow a buffer past its ceiling. Those are the cases ruling 1 is
//! about, and no corpus will ever hold one.
//!
//! # What is covered here, and why aots does not reach it
//!
//! | Structure | Why not aots |
//! |---|---|
//! | `GSUB` type 3, alternate substitution | aots reaches it only through three cases that pick a *different* alternate at each position, which needs a feature-value API this milestone does not have |
//! | `GSUB` type 8, reverse chaining | aots has no fixture at all |
//! | `GDEF` `AttachList` | no aots fixture carries one |
//! | `GDEF` `LigCaretList` | no aots fixture carries one |
//! | `GDEF` mark glyph sets, and `USE_MARK_FILTERING_SET` | no aots fixture carries one |
//! | `GDEF` mark attachment classes | three aots fonts carry the table; none has a lookup that filters by it |
//! | Extension depth, self-naming lookups, the two budgets | a conforming font never does any of this |
//! | `FeatureVariations`, its refusals and `rvrn` | aots has no variable face |
//! | `VariationIndex` deltas in value records, anchors and carets | likewise |

use tinker_pdf_shape::{
    Buffer, Caret, Gdef, GlyphClass, Layout, Limits, MarkWidths, Table, Tag, Warning,
};

mod column_face;
mod variation_face;

// --- a very small table assembler ---------------------------------------
//
// Enough of one to write a lookup by hand and no more. Every OpenType Layout
// table is a header of counts and `Offset16`s followed by the things they
// point at, so `assemble` is the whole of it: it appends the parts and
// patches the header slots with where each landed.

fn u16s(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

/// A header, with `slots[i]` patched to the offset of `parts[i]`.
///
/// Slots not listed keep whatever the header put there, which for an
/// `Offset16` is the zero that means "absent".
fn assemble(mut head: Vec<u8>, slots: &[usize], parts: &[Vec<u8>]) -> Vec<u8> {
    assert_eq!(slots.len(), parts.len(), "a slot for every part");
    let mut body: Vec<u8> = Vec::new();
    for (slot, part) in slots.iter().zip(parts) {
        let offset = u16::try_from(head.len() + body.len()).expect("a table under 64 KB");
        head[*slot..*slot + 2].copy_from_slice(&offset.to_be_bytes());
        body.extend_from_slice(part);
    }
    head.extend(body);
    head
}

/// Coverage format 1: the glyphs, in order.
fn coverage(glyphs: &[u16]) -> Vec<u8> {
    let mut out = u16s(&[1, u16::try_from(glyphs.len()).expect("a small coverage")]);
    out.extend(u16s(glyphs));
    out
}

/// ClassDef format 2: `(first, last, class)` ranges, in order.
fn class_def(ranges: &[(u16, u16, u16)]) -> Vec<u8> {
    let mut out = u16s(&[2, u16::try_from(ranges.len()).expect("a small class def")]);
    for (first, last, class) in ranges {
        out.extend(u16s(&[*first, *last, *class]));
    }
    out
}

/// One lookup: a type, flags, its subtables, and a mark filtering set.
fn lookup(kind: u16, flags: u16, subtables: &[Vec<u8>], filtering_set: Option<u16>) -> Vec<u8> {
    let count = u16::try_from(subtables.len()).expect("a small lookup");
    let mut head = u16s(&[kind, flags, count]);
    head.extend(vec![0u8; subtables.len() * 2]);
    if let Some(set) = filtering_set {
        head.extend(u16s(&[set]));
    }
    let slots: Vec<usize> = (0..subtables.len()).map(|i| 6 + i * 2).collect();
    assemble(head, &slots, subtables)
}

/// A `GSUB` or `GPOS` table with one script `latn`, one feature `test`, and
/// every lookup behind it.
fn layout_table(lookups: &[Vec<u8>], variations: Option<Vec<u8>>) -> Vec<u8> {
    let count = u16::try_from(lookups.len()).expect("a small lookup list");

    let lang_sys = u16s(&[0, 0xFFFF, 1, 0]);
    let script = assemble(u16s(&[0, 0]), &[0], &[lang_sys]);
    let mut script_head = u16s(&[1]);
    script_head.extend_from_slice(b"latn");
    script_head.extend(u16s(&[0]));
    let script_list = assemble(script_head, &[6], &[script]);

    let mut feature = u16s(&[0, count]);
    feature.extend(u16s(&(0..count).collect::<Vec<u16>>()));
    let mut feature_head = u16s(&[1]);
    feature_head.extend_from_slice(b"test");
    feature_head.extend(u16s(&[0]));
    let feature_list = assemble(feature_head, &[6], &[feature]);

    let mut list_head = u16s(&[count]);
    list_head.extend(vec![0u8; lookups.len() * 2]);
    let slots: Vec<usize> = (0..lookups.len()).map(|i| 2 + i * 2).collect();
    let lookup_list = assemble(list_head, &slots, lookups);

    match variations {
        None => assemble(
            u16s(&[1, 0, 0, 0, 0]),
            &[4, 6, 8],
            &[script_list, feature_list, lookup_list],
        ),
        Some(variations) => {
            // Version 1.1 adds an `Offset32` at the end, so the three
            // `Offset16`s are patched as usual and the wide one by hand.
            let mut head = u16s(&[1, 1, 0, 0, 0]);
            head.extend(vec![0u8; 4]);
            let mut table = assemble(head, &[4, 6, 8], &[script_list, feature_list, lookup_list]);
            let offset = u32::try_from(table.len()).expect("a table under 4 GB");
            table[10..14].copy_from_slice(&offset.to_be_bytes());
            table.extend(variations);
            table
        }
    }
}

/// `SingleSubstFormat2`: an explicit replacement for each covered glyph.
fn single_subst(map: &[(u16, u16)]) -> Vec<u8> {
    let glyphs: Vec<u16> = map.iter().map(|(from, _)| *from).collect();
    let subs: Vec<u16> = map.iter().map(|(_, to)| *to).collect();
    let mut head = u16s(&[2, 0, u16::try_from(subs.len()).expect("a small subst")]);
    head.extend(u16s(&subs));
    assemble(head, &[2], &[coverage(&glyphs)])
}

/// `MultipleSubstFormat1`, one sequence.
fn multiple_subst(from: u16, to: &[u16]) -> Vec<u8> {
    let mut sequence = u16s(&[u16::try_from(to.len()).expect("a small sequence")]);
    sequence.extend(u16s(to));
    assemble(u16s(&[1, 0, 1, 0]), &[2, 6], &[coverage(&[from]), sequence])
}

/// `AlternateSubstFormat1`, one alternate set.
fn alternate_subst(from: u16, alternates: &[u16]) -> Vec<u8> {
    let mut set = u16s(&[u16::try_from(alternates.len()).expect("a small set")]);
    set.extend(u16s(alternates));
    assemble(u16s(&[1, 0, 1, 0]), &[2, 6], &[coverage(&[from]), set])
}

/// `LigatureSubstFormat1`, one ligature.
fn ligature_subst(first: u16, rest: &[u16], out: u16) -> Vec<u8> {
    let mut ligature = u16s(&[
        out,
        u16::try_from(rest.len() + 1).expect("a small ligature"),
    ]);
    ligature.extend(u16s(rest));
    let ligature_set = assemble(u16s(&[1, 0]), &[2], &[ligature]);
    assemble(
        u16s(&[1, 0, 1, 0]),
        &[2, 6],
        &[coverage(&[first]), ligature_set],
    )
}

/// `SequenceContextFormat3`: one rule, a coverage per position.
fn context_format3(positions: &[Vec<u16>], records: &[(u16, u16)]) -> Vec<u8> {
    let glyphs = u16::try_from(positions.len()).expect("a short rule");
    let count = u16::try_from(records.len()).expect("a short rule");
    let mut head = u16s(&[3, glyphs, count]);
    head.extend(vec![0u8; positions.len() * 2]);
    for (sequence, lookup) in records {
        head.extend(u16s(&[*sequence, *lookup]));
    }
    let slots: Vec<usize> = (0..positions.len()).map(|i| 6 + i * 2).collect();
    let parts: Vec<Vec<u8>> = positions.iter().map(|glyphs| coverage(glyphs)).collect();
    assemble(head, &slots, &parts)
}

/// `ReverseChainSingleSubstFormat1`.
fn reverse_chain(map: &[(u16, u16)], backtrack: &[Vec<u16>], lookahead: &[Vec<u16>]) -> Vec<u8> {
    let glyphs: Vec<u16> = map.iter().map(|(from, _)| *from).collect();
    let subs: Vec<u16> = map.iter().map(|(_, to)| *to).collect();
    let mut head = u16s(&[1, 0, u16::try_from(backtrack.len()).expect("short")]);
    head.extend(vec![0u8; backtrack.len() * 2]);
    head.extend(u16s(&[u16::try_from(lookahead.len()).expect("short")]));
    head.extend(vec![0u8; lookahead.len() * 2]);
    head.extend(u16s(&[u16::try_from(subs.len()).expect("short")]));
    head.extend(u16s(&subs));

    let mut slots = vec![2usize];
    slots.extend((0..backtrack.len()).map(|i| 6 + i * 2));
    let lookahead_at = 6 + backtrack.len() * 2 + 2;
    slots.extend((0..lookahead.len()).map(|i| lookahead_at + i * 2));
    let mut parts = vec![coverage(&glyphs)];
    parts.extend(backtrack.iter().map(|glyphs| coverage(glyphs)));
    parts.extend(lookahead.iter().map(|glyphs| coverage(glyphs)));
    assemble(head, &slots, &parts)
}

/// An extension subtable pointing at `inner`, declaring it to be of type
/// `kind`.
fn extension(kind: u16, inner: Vec<u8>) -> Vec<u8> {
    let mut out = u16s(&[1, kind]);
    out.extend(8u32.to_be_bytes());
    out.extend(inner);
    out
}

/// `depth` nested extension subtables around one single substitution.
///
/// The innermost declares the real type; every one outside it declares the
/// extension type, which is what 14496-22 forbids and what
/// [`Warning::ExtensionChained`] reports.
fn extension_chain(depth: usize, inner: Vec<u8>) -> Vec<u8> {
    let mut table = inner;
    let mut kind = 1;
    for _ in 0..depth {
        table = extension(kind, table);
        kind = 7;
    }
    table
}

/// A `GDEF` 1.2 with whichever of the five structures are wanted.
fn gdef(
    classes: Option<Vec<u8>>,
    attachments: Option<Vec<u8>>,
    carets: Option<Vec<u8>>,
    mark_attach: Option<Vec<u8>>,
    mark_sets: Option<Vec<u8>>,
) -> Vec<u8> {
    let head = u16s(&[1, 2, 0, 0, 0, 0, 0]);
    let mut slots = Vec::new();
    let mut parts = Vec::new();
    for (slot, part) in [
        (4usize, classes),
        (6, attachments),
        (8, carets),
        (10, mark_attach),
        (12, mark_sets),
    ] {
        if let Some(part) = part {
            slots.push(slot);
            parts.push(part);
        }
    }
    assemble(head, &slots, &parts)
}

/// A `MarkGlyphSetsDef`, whose coverage offsets are 32 bits wide where every
/// other offset in `GDEF` is 16 — the one place in the table where reading
/// the wrong width silently halves every offset in the array.
fn mark_glyph_sets(sets: &[Vec<u16>]) -> Vec<u8> {
    let mut head = u16s(&[1, u16::try_from(sets.len()).expect("a few sets")]);
    head.extend(vec![0u8; sets.len() * 4]);
    let mut body: Vec<u8> = Vec::new();
    for (index, set) in sets.iter().enumerate() {
        let offset = u32::try_from(head.len() + body.len()).expect("a small table");
        let at = 4 + index * 4;
        head[at..at + 4].copy_from_slice(&offset.to_be_bytes());
        body.extend(coverage(set));
    }
    head.extend(body);
    head
}

/// An `AttachList`: per glyph, the outline points a mark may attach at.
fn attach_list(entries: &[(u16, Vec<u16>)]) -> Vec<u8> {
    let glyphs: Vec<u16> = entries.iter().map(|(glyph, _)| *glyph).collect();
    let mut head = u16s(&[0, u16::try_from(entries.len()).expect("a few glyphs")]);
    head.extend(vec![0u8; entries.len() * 2]);
    let mut slots = vec![0usize];
    let mut parts = vec![coverage(&glyphs)];
    for (index, (_, points)) in entries.iter().enumerate() {
        slots.push(4 + index * 2);
        let mut part = u16s(&[u16::try_from(points.len()).expect("a few points")]);
        part.extend(u16s(points));
        parts.push(part);
    }
    assemble(head, &slots, &parts)
}

/// A `LigCaretList` whose carets are given in the three formats the table
/// allows: a coordinate, an outline point, and a coordinate with a device
/// table.
fn lig_caret_list(glyph: u16) -> Vec<u8> {
    let device = u16s(&[11, 12, 1, 0b1100_0000_0000_0000]);
    let format1 = u16s(&[1, 250]);
    let format2 = u16s(&[2, 7]);
    let format3 = assemble(u16s(&[3, 500, 0]), &[4], &[device]);

    let mut lig_head = u16s(&[3]);
    lig_head.extend(vec![0u8; 6]);
    let lig = assemble(lig_head, &[2, 4, 6], &[format1, format2, format3]);

    let mut head = u16s(&[0, 1]);
    head.extend(vec![0u8; 2]);
    assemble(head, &[0, 4], &[coverage(&[glyph]), lig])
}

// --- the harness --------------------------------------------------------

fn substitute(gdef: Option<&[u8]>, gsub: &[u8], input: &[u16]) -> (Vec<u16>, Vec<Warning>) {
    substitute_with(gdef, gsub, input, Limits::DEFAULT)
}

fn substitute_with(
    gdef: Option<&[u8]>,
    gsub: &[u8],
    input: &[u16],
    limits: Limits,
) -> (Vec<u16>, Vec<Warning>) {
    let layout = Layout::from_tables(gdef, Some(gsub), None);
    let table = layout.gsub().expect("a readable GSUB");
    let lookups = table.lookups_for(Tag::new(b"latn"), None, &[Tag::new(b"test")]);
    let mut buffer = Buffer::from_glyphs(input);
    let warnings = layout.substitute(&mut buffer, &lookups, limits);
    (
        buffer.glyphs().iter().map(|glyph| glyph.glyph).collect(),
        warnings,
    )
}

// --- GSUB type 3: alternate substitution --------------------------------

#[test]
fn an_alternate_substitution_takes_the_first_alternate() {
    let gsub = layout_table(
        &[lookup(3, 0, &[alternate_subst(10, &[20, 21, 22])], None)],
        None,
    );
    let (glyphs, warnings) = substitute(None, &gsub, &[9, 10, 11]);
    assert_eq!(
        glyphs,
        vec![9, 20, 11],
        "the first alternate is the default"
    );
    assert!(warnings.is_empty());
}

#[test]
fn an_alternate_set_that_is_empty_substitutes_nothing() {
    let gsub = layout_table(&[lookup(3, 0, &[alternate_subst(10, &[])], None)], None);
    let (glyphs, warnings) = substitute(None, &gsub, &[9, 10, 11]);
    assert_eq!(glyphs, vec![9, 10, 11]);
    assert!(warnings.is_empty(), "an empty set is legal, not malformed");
}

// --- GSUB type 8: reverse chaining single substitution ------------------

/// The test that separates a reverse chaining lookup from a forward one.
///
/// The rule replaces glyph 1 with glyph 2 when a glyph 1 follows it. Run from
/// the end, the last glyph has nothing after it and is left alone, the middle
/// one sees an untouched glyph 1 and is replaced, and the first then sees the
/// glyph 2 the middle one became and is *not*. Run from the front — which is
/// what a shaper that treated this as an ordinary lookup would do — the first
/// two are both replaced and the answer is different.
///
/// This is the whole reason 14496-22 makes this lookup type run backwards,
/// and it is why the assertion below is `[1, 2, 1]` rather than `[2, 2, 1]`.
#[test]
fn a_reverse_chaining_lookup_reads_a_lookahead_it_has_not_rewritten() {
    let gsub = layout_table(
        &[lookup(
            8,
            0,
            &[reverse_chain(&[(1, 2)], &[], &[vec![1]])],
            None,
        )],
        None,
    );
    let (glyphs, warnings) = substitute(None, &gsub, &[1, 1, 1]);
    assert_eq!(
        glyphs,
        vec![1, 2, 1],
        "a forward pass would have produced [2, 2, 1]"
    );
    assert!(warnings.is_empty());
}

#[test]
fn a_reverse_chaining_lookup_honours_its_backtrack() {
    let gsub = layout_table(
        &[lookup(
            8,
            0,
            &[reverse_chain(&[(1, 2)], &[vec![5]], &[])],
            None,
        )],
        None,
    );
    let (matched, _) = substitute(None, &gsub, &[5, 1]);
    assert_eq!(matched, vec![5, 2], "the backtrack was there");
    let (missed, _) = substitute(None, &gsub, &[6, 1]);
    assert_eq!(missed, vec![6, 1], "the backtrack was not");
}

// --- GDEF: the two lists nothing in this crate reads --------------------

#[test]
fn attachment_points_come_back_in_order() {
    let bytes = gdef(
        None,
        Some(attach_list(&[(3, vec![1, 4, 9]), (7, vec![2])])),
        None,
        None,
        None,
    );
    let gdef = Gdef::parse(&bytes).expect("a version 1 table");
    let attachments = gdef.attachments().expect("an attach list");
    assert_eq!(attachments.len(), 2);
    assert_eq!(attachments.points(3), vec![1, 4, 9]);
    assert_eq!(attachments.points(7), vec![2]);
    assert!(
        attachments.points(4).is_empty(),
        "a glyph outside the coverage has no points"
    );
}

#[test]
fn ligature_carets_come_back_in_all_three_formats() {
    let bytes = gdef(None, None, Some(lig_caret_list(12)), None, None);
    let gdef = Gdef::parse(&bytes).expect("a version 1 table");
    let carets = gdef.ligature_carets().expect("a caret list");
    assert_eq!(carets.len(), 1);
    let found = carets.carets(12);
    assert_eq!(
        found.len(),
        3,
        "a three-component ligature has three carets"
    );
    match found[0] {
        Caret::Coordinate { x, device } => {
            assert_eq!(x, 250);
            assert!(device.is_none(), "format 1 carries no device table");
        }
        Caret::Point { .. } => panic!("format 1 is a coordinate"),
    }
    match found[1] {
        Caret::Point { point } => assert_eq!(point, 7),
        Caret::Coordinate { .. } => panic!("format 2 is an outline point"),
    }
    match found[2] {
        Caret::Coordinate { x, device } => {
            assert_eq!(x, 500);
            let device = device.expect("format 3 carries a device table");
            assert_eq!(device.delta(11), -1, "the hinted correction at 11 ppem");
            assert_eq!(device.delta(20), 0, "and nothing outside the range");
        }
        Caret::Point { .. } => panic!("format 3 is a coordinate"),
    }
    assert!(carets.carets(13).is_empty());
}

// --- GDEF: the two filters that make a lookup flag mean something -------

/// Glyphs 5 and 6 are both marks; 5 is in mark glyph set 0 and 6 is not.
fn mark_gdef() -> Vec<u8> {
    gdef(
        Some(class_def(&[(5, 6, GlyphClass::Mark.value())])),
        None,
        None,
        Some(class_def(&[(5, 5, 1), (6, 6, 2)])),
        Some(mark_glyph_sets(&[vec![5]])),
    )
}

#[test]
fn a_mark_filtering_set_hides_the_marks_outside_it() {
    let classes = mark_gdef();
    let gsub = layout_table(
        &[lookup(
            4,
            0x0010, // USE_MARK_FILTERING_SET
            &[ligature_subst(1, &[2], 9)],
            Some(0),
        )],
        None,
    );
    // Glyph 5 is *in* the set, so the lookup can see it and the two
    // components are not adjacent.
    let (blocked, _) = substitute(Some(&classes), &gsub, &[1, 5, 2]);
    assert_eq!(blocked, vec![1, 5, 2], "a mark inside the set is visible");
    // Glyph 6 is outside it, so the lookup steps over it and ligates.
    let (ligated, _) = substitute(Some(&classes), &gsub, &[1, 6, 2]);
    assert_eq!(ligated, vec![9, 6], "a mark outside the set is skipped");
}

#[test]
fn a_mark_attachment_class_hides_the_marks_of_other_classes() {
    let classes = mark_gdef();
    let gsub = layout_table(
        &[lookup(
            4,
            0x0100, // markAttachmentType 1, in the high byte
            &[ligature_subst(1, &[2], 9)],
            None,
        )],
        None,
    );
    let (blocked, _) = substitute(Some(&classes), &gsub, &[1, 5, 2]);
    assert_eq!(blocked, vec![1, 5, 2], "class 1 is the class asked for");
    let (ligated, _) = substitute(Some(&classes), &gsub, &[1, 6, 2]);
    assert_eq!(ligated, vec![9, 6], "class 2 is not, so it is skipped");
}

#[test]
fn a_mark_glyph_set_is_read_with_thirty_two_bit_offsets() {
    let bytes = mark_gdef();
    let gdef = Gdef::parse(&bytes).expect("a version 1.2 table");
    assert_eq!(gdef.mark_glyph_set_count(), 1);
    let set = gdef.mark_glyph_set(0).expect("set 0");
    assert!(set.covers(5));
    assert!(!set.covers(6));
    assert!(gdef.mark_glyph_set(1).is_none());
    assert_eq!(gdef.mark_attach_class(5), 1);
    assert_eq!(gdef.mark_attach_class(6), 2);
    assert_eq!(gdef.glyph_class(5), GlyphClass::Mark);
}

// --- what a conforming font never does ----------------------------------

#[test]
fn an_extension_resolves_transparently() {
    let gsub = layout_table(
        &[lookup(
            7,
            0,
            &[extension_chain(1, single_subst(&[(1, 2)]))],
            None,
        )],
        None,
    );
    let (glyphs, warnings) = substitute(None, &gsub, &[1]);
    assert_eq!(glyphs, vec![2]);
    assert!(warnings.is_empty(), "one hop is what the format is for");
}

#[test]
fn an_extension_that_names_the_extension_type_is_followed_and_reported() {
    let gsub = layout_table(
        &[lookup(
            7,
            0,
            &[extension_chain(2, single_subst(&[(1, 2)]))],
            None,
        )],
        None,
    );
    let (glyphs, warnings) = substitute(None, &gsub, &[1]);
    assert_eq!(glyphs, vec![2], "followed, because refusing would be worse");
    assert_eq!(
        warnings,
        vec![Warning::ExtensionChained {
            table: Table::Gsub,
            lookup: 0
        }],
        "and reported, because 14496-22 forbids it"
    );
}

#[test]
fn an_extension_chain_stops_at_the_cap() {
    let gsub = layout_table(
        &[lookup(
            7,
            0,
            &[extension_chain(6, single_subst(&[(1, 2)]))],
            None,
        )],
        None,
    );
    let (glyphs, warnings) = substitute(None, &gsub, &[1]);
    assert_eq!(glyphs, vec![1], "the subtable was never reached");
    assert!(
        warnings.contains(&Warning::ExtensionTooDeep {
            table: Table::Gsub,
            lookup: 0
        }),
        "got {warnings:?}"
    );
}

/// A contextual lookup whose rule names itself.
///
/// Nothing in the table says this is wrong and nothing can: a lookup naming
/// itself at a *different* position is a legitimate and common construction,
/// so the only thing that ends this is the depth cap.
#[test]
fn a_lookup_that_names_itself_terminates() {
    let gsub = layout_table(
        &[lookup(
            5,
            0,
            &[context_format3(&[vec![1]], &[(0, 0)])],
            None,
        )],
        None,
    );
    let (glyphs, warnings) = substitute(None, &gsub, &[1, 1]);
    assert_eq!(
        glyphs,
        vec![1, 1],
        "nothing was substituted, and it stopped"
    );
    assert!(
        warnings.contains(&Warning::NestingTooDeep {
            table: Table::Gsub,
            lookup: 0
        }),
        "got {warnings:?}"
    );
}

#[test]
fn a_rule_that_names_a_lookup_that_is_not_there_is_reported() {
    let gsub = layout_table(
        &[lookup(
            5,
            0,
            &[context_format3(&[vec![1]], &[(0, 9)])],
            None,
        )],
        None,
    );
    let (glyphs, warnings) = substitute(None, &gsub, &[1]);
    assert_eq!(glyphs, vec![1]);
    assert_eq!(
        warnings,
        vec![Warning::MissingLookup {
            table: Table::Gsub,
            lookup: 9
        }]
    );
}

#[test]
fn the_glyph_budget_refuses_growth_rather_than_growing() {
    let gsub = layout_table(
        &[lookup(2, 0, &[multiple_subst(1, &[7, 8, 9, 10])], None)],
        None,
    );
    let roomy = substitute(None, &gsub, &[1]).0;
    assert_eq!(roomy, vec![7, 8, 9, 10], "the substitution itself works");

    let limits = Limits {
        max_glyphs: 3,
        ..Limits::DEFAULT
    };
    let (glyphs, warnings) = substitute_with(None, &gsub, &[1], limits);
    assert_eq!(glyphs, vec![1], "the buffer was left as it stood");
    assert!(
        warnings.contains(&Warning::GlyphBudgetExceeded { table: Table::Gsub }),
        "got {warnings:?}"
    );
}

#[test]
fn the_operation_budget_stops_the_run() {
    let gsub = layout_table(&[lookup(1, 0, &[single_subst(&[(1, 2)])], None)], None);
    let limits = Limits {
        max_operations: 1,
        ..Limits::DEFAULT
    };
    let (glyphs, warnings) = substitute_with(None, &gsub, &[1, 1, 1], limits);
    assert_eq!(
        glyphs,
        vec![2, 1, 1],
        "the first application ran and the rest were refused"
    );
    assert!(
        warnings.contains(&Warning::OperationBudgetExceeded { table: Table::Gsub }),
        "got {warnings:?}"
    );
}

#[test]
fn the_operation_budget_counts_subtables_and_not_only_attempts() {
    // Eight subtables, none of which covers the glyphs in the run, so every
    // one of them is searched and none applies. `subTableCount` is a 16-bit
    // field the font writes, so this is the cheap half of a lookup list that
    // can make one attempt cost sixty-five thousand searches.
    let never: Vec<Vec<u8>> = (0..8).map(|_| single_subst(&[(9, 10)])).collect();
    let gsub = layout_table(&[lookup(1, 0, &never, None)], None);
    let limits = Limits {
        max_operations: 4,
        ..Limits::DEFAULT
    };
    let (glyphs, warnings) = substitute_with(None, &gsub, &[1, 1, 1], limits);
    assert_eq!(glyphs, vec![1, 1, 1], "no subtable covers glyph 1");
    assert!(
        warnings.contains(&Warning::OperationBudgetExceeded { table: Table::Gsub }),
        "a ceiling that counted only attempts would see three operations \
         here and stop nothing: got {warnings:?}"
    );
}

/// `fuzz/corpus/shape/lookup-list-subtable-storm`, the input the first `shape`
/// session timed out on: 1 158 bytes that cost more than 28 seconds against
/// libFuzzer's 25-second limit.
///
/// **There is no clock in this test, deliberately.** A test that asserted
/// "it finished in under a second" would pass on a fast machine with the
/// defect still present and fail on a loaded one with it fixed, which is why
/// `crates/tinker-pdf/tests/bounds_ledger.rs` refuses `Instant::now` for
/// exactly this class of assertion. What is asserted instead is the thing
/// that actually changed: the ceiling is reached and *says so*, and the call
/// returns. Before the fix it was never reached at all — the budget bounded
/// how many times a lookup was tried while the font chose what each try cost.
#[test]
fn the_lookup_list_storm_reaches_the_operation_ceiling_and_returns() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fuzz/corpus/shape/lookup-list-subtable-storm");
    let bytes = std::fs::read(&path).expect("the seed is committed");
    assert_eq!(bytes.len(), 1_158, "the minimised input, verbatim");

    // What the seed's two control bytes — `ef 1b` — decode to in the target:
    // three glyphs, and the loosest ceilings any of the knobs offer.
    let limits = Limits {
        max_nesting_depth: 3,
        max_extension_depth: 3,
        max_context_length: 64,
        max_operations: 500_000,
        max_glyphs: 65_536,
        max_index_bytes: Limits::DEFAULT.max_index_bytes,
        max_table_bytes: Limits::DEFAULT.max_table_bytes,
        max_attribute_runs: Limits::DEFAULT.max_attribute_runs,
        max_passes: Limits::DEFAULT.max_passes,
        max_rule_candidates: Limits::DEFAULT.max_rule_candidates,
        max_transitions: Limits::DEFAULT.max_transitions,
        max_subtables: Limits::DEFAULT.max_subtables,
        max_feature_entries: Limits::DEFAULT.max_feature_entries,
        max_collision_work: Limits::DEFAULT.max_collision_work,
        max_attachment_depth: Limits::DEFAULT.max_attachment_depth,
        max_stack_depth: Limits::DEFAULT.max_stack_depth,
        max_instructions: Limits::DEFAULT.max_instructions,
        max_variation_reads: Limits::DEFAULT.max_variation_reads,
        max_jstf_priorities: Limits::DEFAULT.max_jstf_priorities,
    };
    let glyphs = [1u16, 1, 1];
    let face = &bytes[2 + glyphs.len() * 2..];

    // The face parses and carries no layout table at all, so the whole cost
    // is the second pass: the same bytes read *as* a lookup list.
    let sfnt = tinker_pdf_font::Sfnt::parse(face).expect("a readable directory");
    let by_directory = Layout::parse(&sfnt);
    assert!(by_directory.gsub().is_none() && by_directory.gpos().is_none());

    let layout = Layout::from_tables(Some(face), Some(face), Some(face));
    let features = [
        Tag::new(b"test"),
        Tag::new(b"liga"),
        Tag::new(b"ccmp"),
        Tag::new(b"kern"),
        Tag::new(b"mark"),
        Tag::new(b"mkmk"),
    ];
    // Both tables over one buffer, in that order, which is what the target
    // does and what makes `GPOS`'s share of the cost what it is: `GSUB` grows
    // the run before `GPOS` walks it.
    let gsub = layout.gsub().expect("the bytes read as a lookup list");
    let gpos = layout.gpos().expect("and as the other one");
    let substitutions = gsub.lookups_for(Tag::new(b"latn"), None, &features);
    let positionings = gpos.lookups_for(Tag::new(b"latn"), None, &features);
    assert_eq!(substitutions.len(), 174, "the lookups the features select");
    assert_eq!(positionings.len(), 174);

    let mut buffer = Buffer::from_glyphs(&glyphs);
    let mut warnings = layout.substitute(&mut buffer, &substitutions, limits);
    warnings.extend(layout.position(&mut buffer, &positionings, limits, MarkWidths::ZeroByGdef));

    for table in [Table::Gsub, Table::Gpos] {
        assert!(
            warnings.contains(&Warning::OperationBudgetExceeded { table }),
            "{table:?}: the ceiling has to be what stops this, and it has to \
             say so: got {warnings:?}"
        );
    }
    assert!(
        buffer.len() <= limits.max_glyphs,
        "the glyph ceiling was exceeded rather than refused"
    );
}

#[test]
fn a_lookup_of_an_unknown_type_is_named_rather_than_ignored() {
    let gsub = layout_table(&[lookup(11, 0, &[u16s(&[1, 0])], None)], None);
    let (glyphs, warnings) = substitute(None, &gsub, &[1]);
    assert_eq!(glyphs, vec![1]);
    assert_eq!(
        warnings,
        vec![Warning::UnknownLookupType {
            table: Table::Gsub,
            lookup: 0,
            kind: 11
        }]
    );
}

// --- feature selection, and the table that is parsed but not applied ----

#[test]
fn a_feature_nobody_asked_for_contributes_no_lookups() {
    let gsub = layout_table(&[lookup(1, 0, &[single_subst(&[(1, 2)])], None)], None);
    let layout = Layout::from_tables(None, Some(&gsub), None);
    let table = layout.gsub().expect("a readable GSUB");
    assert_eq!(
        table.lookups_for(Tag::new(b"latn"), None, &[Tag::new(b"liga")]),
        Vec::<u16>::new()
    );
    assert_eq!(
        table.lookups_for(Tag::new(b"latn"), None, &[Tag::new(b"test")]),
        vec![0]
    );
    // A script the face does not declare falls back to `DFLT`, and this face
    // declares no `DFLT` either, so nothing runs.
    assert_eq!(
        table.lookups_for(Tag::new(b"arab"), None, &[Tag::new(b"test")]),
        Vec::<u16>::new()
    );
}

// --- feature variations (FT-07a.2) ------------------------------------------

/// The lookups and records `feature_variations_substitute_where_their_
/// conditions_hold` runs, written for `GSUB` by `single` and for `GPOS` by
/// `single` too: lookup 0 is feature `test`'s default, lookups 1, 2 and 3
/// what records 0, 1 and 3 replace it with. Record 0 holds where axis 0 is
/// from a half to one; record 1 where axis 1 is from minus one to minus a
/// half and axis 0 anywhere; record 2 everywhere, substituting nothing; and
/// record 3 everywhere, replacing `test` — which record 2 keeps it from ever
/// doing.
fn varied_table(single: fn(i16) -> Vec<u8>) -> Vec<u8> {
    use variation_face::{axis_range, feature_variations, layout_table, Record};
    let records = [
        Record::new(&[axis_range(0, 0x2000, 0x4000)], &[(0, vec![1])]),
        Record::new(
            &[
                axis_range(1, -0x4000, -0x2000),
                axis_range(0, -0x4000, 0x4000),
            ],
            &[(0, vec![2])],
        ),
        Record::default(),
        Record {
            conditions: None,
            substitutions: Some(variation_face::substitution(1, &[(0, vec![3])])),
        },
    ];
    layout_table(
        &[*b"DFLT"],
        &[(*b"test", vec![0])],
        &[single(0), single(1), single(2), single(3)],
        Some(feature_variations(&records)),
    )
}

/// `GSUB` lookup `n`: glyph 1 becomes glyph `n + 2`.
fn substitution_of(n: i16) -> Vec<u8> {
    let to = u16::try_from(n + 2).expect("small");
    variation_face::lookup(1, &[variation_face::single_subst(&[(1, to)])])
}

/// `GPOS` lookup `n`: glyph 1 advances `10 × (n + 1)` units further.
fn adjustment_of(n: i16) -> Vec<u8> {
    let value = variation_face::Value {
        values: [0, 0, 10 * (n + 1), 0],
        format: 0x0004,
        ..variation_face::Value::default()
    };
    variation_face::lookup(1, &[variation_face::single_pos(&[1], &value)])
}

/// What glyph 1 becomes through `test` in a `GSUB` placed at `coordinates`
/// in a design space of `axes` axes, the record the table selected, and what
/// placing it and running it refused.
fn substituted_at(
    gsub: &[u8],
    axes: u16,
    coordinates: Option<&[i16]>,
    limits: Limits,
) -> (u16, Option<u32>, Vec<Warning>) {
    let (layout, mut warnings) = Layout::from_tables(None, Some(gsub), None)
        .with_axes(axes)
        .at(coordinates, &limits);
    let table = layout.gsub().expect("a readable GSUB");
    let lookups = table.lookups_for(Tag::new(b"DFLT"), None, &[Tag::new(b"test")]);
    let mut buffer = Buffer::from_glyphs(&[1]);
    warnings.extend(layout.substitute(&mut buffer, &lookups, limits));
    let glyph = buffer.glyph(0).expect("one glyph").glyph;
    (glyph, table.variation_record(), warnings)
}

/// How far glyph 1 advances through `test` in a `GPOS` placed at
/// `coordinates`, and the record the table selected.
fn advanced_at(gpos: &[u8], axes: u16, coordinates: Option<&[i16]>) -> (i32, Option<u32>) {
    let (layout, warnings) = Layout::from_tables(None, None, Some(gpos))
        .with_axes(axes)
        .at(coordinates, &Limits::DEFAULT);
    assert!(warnings.is_empty(), "{warnings:?}");
    let table = layout.gpos().expect("a readable GPOS");
    let lookups = table.lookups_for(Tag::new(b"DFLT"), None, &[Tag::new(b"test")]);
    let mut buffer = Buffer::from_glyphs(&[1]);
    let refused = layout.position(
        &mut buffer,
        &lookups,
        Limits::DEFAULT,
        MarkWidths::AsSupplied,
    );
    assert!(refused.is_empty(), "{refused:?}");
    (
        buffer.glyph(0).expect("one glyph").x_advance,
        table.variation_record(),
    )
}

/// FT-07a.2: at a position in the design space, the record its
/// `FeatureVariations` selects replaces the feature tables it names, in
/// `GSUB` and in `GPOS` (`docs/design/shaping.md`, *Which record a position
/// selects*): inside a record's ranges its alternate feature runs, on either
/// bound of a range too — the chapter's `≥` and `≤` — outside them the
/// default feature, records are tried in order and the first that matches is
/// used, a universal record and one that substitutes nothing end the walk,
/// and a coordinate past those given is the default's. A face with no
/// variations is unchanged at any coordinates, and so is one whose `fvar`
/// names no axis.
#[test]
fn feature_variations_substitute_where_their_conditions_hold() {
    let gsub = varied_table(substitution_of);
    let gpos = varied_table(adjustment_of);
    // (coordinates, the record selected, glyph 1's substitute, its advance)
    let cases: [(Option<&[i16]>, u32, u16, i32); 13] = [
        // With no coordinates the face's default instance selects, and only
        // record 2, which substitutes nothing, holds there.
        (None, 2, 2, 10),
        (Some(&[0, 0]), 2, 2, 10),
        (Some(&[0x2000, 0]), 0, 3, 20),
        (Some(&[0x3000, 0]), 0, 3, 20),
        (Some(&[0x4000, 0]), 0, 3, 20),
        (Some(&[0x1FFF, 0]), 2, 2, 10),
        (Some(&[0, -0x4000]), 1, 4, 30),
        (Some(&[0, -0x2000]), 1, 4, 30),
        (Some(&[0, -0x1FFF]), 2, 2, 10),
        (Some(&[-0x4000, -0x3000]), 1, 4, 30),
        // Both records 0 and 1 hold: the first is used.
        (Some(&[0x3000, -0x4000]), 0, 3, 20),
        // Axis 1 past the coordinates given reads its default.
        (Some(&[0x3000]), 0, 3, 20),
        (Some(&[]), 2, 2, 10),
    ];
    for (coordinates, record, glyph, advance) in cases {
        assert_eq!(
            substituted_at(&gsub, 2, coordinates, Limits::DEFAULT),
            (glyph, Some(record), Vec::new()),
            "GSUB at {coordinates:?}"
        );
        assert_eq!(
            advanced_at(&gpos, 2, coordinates),
            (advance, Some(record)),
            "GPOS at {coordinates:?}"
        );
    }

    // No variations: the same lookups and feature at version 1.0.
    let plain = variation_face::layout_table(
        &[*b"DFLT"],
        &[(*b"test", vec![0])],
        &[
            substitution_of(0),
            substitution_of(1),
            substitution_of(2),
            substitution_of(3),
        ],
        None,
    );
    for coordinates in [None, Some([0x3000i16, -0x4000].as_slice()), Some(&[0x4000])] {
        assert_eq!(
            substituted_at(&plain, 2, coordinates, Limits::DEFAULT),
            (2, None, Vec::new()),
            "a table with no variations at {coordinates:?}"
        );
        // A face whose `fvar` names no axis does not vary, whatever its
        // tables carry.
        assert_eq!(
            substituted_at(&gsub, 0, coordinates, Limits::DEFAULT),
            (2, None, Vec::new()),
            "a face of no axes at {coordinates:?}"
        );
    }
}

/// FT-07a.2: a condition this crate cannot read — a format the edition does
/// not define, an axis past the face's — fails its set, and a matching record
/// whose substitution table is of another major version, or out of order,
/// is rejected; the walk goes on to the next record, and the first such
/// record of the selection is named. A condition that fails before one that
/// cannot be read fails its set unnamed. A table of another major version, or
/// past its table, is not read and named; a record count past the table ends
/// the walk at the first record that is not there; and the reading allowance
/// spent selects nothing, named. A face whose `fvar` the reader refuses does
/// not vary, named.
#[test]
fn a_condition_this_crate_cannot_read_fails_its_set_and_is_named() {
    use variation_face::{
        axis_range, condition_of_format, feature_variations, feature_variations_of, layout_table,
        substitution, Record,
    };
    let lookups = [substitution_of(0), substitution_of(1), substitution_of(2)];
    let table = |variations: Vec<u8>| {
        layout_table(
            &[*b"DFLT"],
            &[(*b"test", vec![0])],
            &lookups,
            Some(variations),
        )
    };
    let refused = |record| Warning::VariationRecordRefused {
        table: Table::Gsub,
        record,
    };

    let walked = table(feature_variations(&[
        Record::new(&[condition_of_format(2)], &[(0, vec![1])]),
        Record::new(&[axis_range(5, -0x4000, 0x4000)], &[(0, vec![1])]),
        Record {
            conditions: None,
            substitutions: Some(substitution(2, &[(0, vec![1])])),
        },
        Record {
            conditions: None,
            substitutions: Some(substitution(1, &[(1, vec![1]), (0, vec![1])])),
        },
        Record::new(&[axis_range(0, -0x4000, 0x4000)], &[(0, vec![2])]),
    ]));
    assert_eq!(
        substituted_at(&walked, 2, Some(&[0, 0]), Limits::DEFAULT),
        (4, Some(4), vec![refused(0)]),
        "four records refused, the first named, the fifth used"
    );

    let failed_first = table(feature_variations(&[
        Record::new(
            &[axis_range(0, 0x4000, 0x4000), condition_of_format(2)],
            &[(0, vec![1])],
        ),
        Record::new(&[], &[(0, vec![2])]),
    ]));
    assert_eq!(
        substituted_at(&failed_first, 2, Some(&[0, 0]), Limits::DEFAULT),
        (4, Some(1), Vec::new()),
        "a set failing at a condition this crate reads is not a refusal"
    );

    let not_read = Warning::FeatureVariationsNotRead { table: Table::Gsub };
    let version_two = table(feature_variations_of(
        2,
        &[Record::new(&[], &[(0, vec![1])])],
    ));
    assert_eq!(
        substituted_at(&version_two, 2, None, Limits::DEFAULT),
        (2, None, vec![not_read])
    );
    let mut past = table(feature_variations(&[Record::new(&[], &[(0, vec![1])])]));
    past[10..14].copy_from_slice(&0x00FF_FFFFu32.to_be_bytes());
    assert_eq!(
        substituted_at(&past, 2, None, Limits::DEFAULT),
        (2, None, vec![not_read])
    );

    // One record written, three claimed: the walk tries the first, which
    // does not hold, and ends at the second, which is not there.
    let mut short = feature_variations(&[Record::new(
        &[axis_range(0, 0x4000, 0x4000)],
        &[(0, vec![1])],
    )]);
    short[4..8].copy_from_slice(&3u32.to_be_bytes());
    assert_eq!(
        substituted_at(&table(short), 2, None, Limits::DEFAULT),
        (2, None, vec![refused(1)])
    );

    // Record 0 reads its record and its first condition, and the second
    // condition finds the allowance spent: nothing is selected.
    let spent = table(feature_variations(&[
        Record::new(
            &[
                axis_range(0, -0x4000, 0x4000),
                axis_range(1, 0x4000, 0x4000),
            ],
            &[(0, vec![1])],
        ),
        Record::new(&[], &[(0, vec![2])]),
    ]));
    let tight = Limits {
        max_variation_reads: 2,
        ..Limits::DEFAULT
    };
    assert_eq!(
        substituted_at(&spent, 2, None, tight),
        (
            2,
            None,
            vec![Warning::VariationBudgetExceeded {
                table: Tag::new(b"GSUB")
            }]
        )
    );
    assert_eq!(
        substituted_at(&spent, 2, None, Limits::DEFAULT),
        (4, Some(1), Vec::new()),
        "the same table, read whole"
    );

    // An `fvar` whose axis records are smaller than the chapter's twenty
    // bytes: the reader refuses it, and the face does not vary.
    let mut fvar = variation_face::fvar(&[(*b"wght", 100, 400, 900)], &[]);
    fvar[10..12].copy_from_slice(&10u16.to_be_bytes());
    let face = variation_face::Face {
        fvar: Some(fvar),
        gsub: Some(table(feature_variations(&[Record::new(
            &[],
            &[(0, vec![1])],
        )]))),
        ..variation_face::Face::new(2, &[('a', 1)])
    }
    .build();
    let sfnt = tinker_pdf_font::Sfnt::parse(&face).expect("the face is an sfnt");
    let (layout, warnings) = Layout::parse(&sfnt).at(None, &Limits::DEFAULT);
    assert!(!layout.is_variable());
    assert_eq!(
        warnings,
        vec![Warning::VariationDataRefused {
            table: Tag::new(b"fvar"),
            error: tinker_pdf_font::variation::VariationError::AxisSize { size: 10 },
        }]
    );
    assert_eq!(layout.gsub().and_then(|gsub| gsub.variation_record()), None);
}

/// FT-07a.2: `rvrn`, the registry's required variation alternates, runs in a
/// stage of its own before every other `GSUB` feature, and runs only its
/// single substitutions (`docs/design/shaping.md`, *`rvrn`*): a face whose
/// feature variations at the default replace `rvrn` with a ligature lookup
/// and a single substitution turns `aa` into the single substitution's glyphs
/// — which `liga`, after it, substitutes again — and never into the
/// ligature, which the registry has passed over. Every plan takes it, the
/// one a caller names included, and no setting removes it; where the run's
/// language system names no `rvrn`, the first feature record tagged `rvrn`
/// is the one run; and a face that does not vary runs none.
#[test]
fn rvrn_runs_first_and_only_its_single_substitutions() {
    use tinker_pdf_font::Sfnt;
    use tinker_pdf_shape::bidi::BaseDirection;
    use tinker_pdf_shape::Shaper;
    use variation_face::{
        axis_range, feature_variations, layout_table, layout_table_with, ligature_subst, lookup,
        single_subst, u16s, Record,
    };

    let lookups = [
        lookup(4, &[ligature_subst(1, &[1], 7)]),
        lookup(1, &[single_subst(&[(1, 2)])]),
        lookup(1, &[single_subst(&[(2, 5)])]),
    ];
    let features = [(*b"rvrn", vec![]), (*b"liga", vec![2])];
    let variations = || {
        Some(feature_variations(&[Record::new(
            &[axis_range(0, -0x4000, 0)],
            &[(0, vec![0, 1])],
        )]))
    };
    let face = |gsub: Vec<u8>, varies: bool| {
        variation_face::Face {
            fvar: varies.then(|| variation_face::fvar(&[(*b"wght", 100, 400, 900)], &[])),
            gsub: Some(gsub),
            ..variation_face::Face::new(8, &[('a', 1)])
        }
        .build()
    };
    let rvrn = [(Tag::new(b"rvrn"), 0u32)];
    let none: [Tag; 0] = [];
    // `how`: 0 the default plan, 1 a plan of no features the caller names,
    // 2 the default plan with `rvrn` set to 0.
    let glyphs = |bytes: &[u8], how: u8| -> Vec<u16> {
        let sfnt = Sfnt::parse(bytes).expect("the face is an sfnt");
        let shaper = match how {
            0 => Shaper::new(&sfnt),
            1 => Shaper::new(&sfnt).with_features(&none, &none),
            _ => Shaper::new(&sfnt).with_settings(&rvrn),
        };
        let (_, runs) = shaper.shape_text("aa", BaseDirection::LeftToRight);
        runs.iter()
            .flat_map(|run| run.glyphs().iter().map(|glyph| glyph.glyph))
            .collect()
    };

    let varied = face(
        layout_table(&[*b"DFLT"], &features, &lookups, variations()),
        true,
    );
    assert_eq!(glyphs(&varied, 0), vec![5, 5]);
    assert_eq!(
        glyphs(&varied, 1),
        vec![2, 2],
        "a plan the caller names takes rvrn"
    );
    assert_eq!(glyphs(&varied, 2), vec![5, 5], "no setting removes it");

    // A language system naming `liga` alone: the first record tagged
    // `rvrn` is run all the same.
    let mut lang_sys = u16s(&[0, 0xFFFF, 1]);
    lang_sys.extend(u16s(&[1]));
    let unnamed = face(
        layout_table_with(&[*b"DFLT"], &lang_sys, &features, &lookups, variations()),
        true,
    );
    assert_eq!(glyphs(&unnamed, 0), vec![5, 5]);

    let still = face(
        layout_table(&[*b"DFLT"], &features, &lookups, variations()),
        false,
    );
    assert_eq!(
        glyphs(&still, 0),
        vec![1, 1],
        "a face that does not vary runs no rvrn"
    );
}

// --- variation deltas (FT-07a.3) --------------------------------------------

/// The store `variation_deltas_move_values_anchors_and_carets` reads: two
/// axes, a region at axis 0's maximum, one at axis 1's minimum and one
/// peaking at axis 0's half, and one data subtable of seven rows — a single
/// adjustment's, a pair's, a mark anchor's x and y, a base anchor's x and y,
/// and a caret's.
fn varied_store() -> (Vec<variation_face::Region>, variation_face::Data) {
    let regions = vec![
        vec![(0, 0x4000, 0x4000), (0, 0, 0)],
        vec![(0, 0, 0), (-0x4000, -0x4000, 0)],
        vec![(0, 0x2000, 0x4000), (0, 0, 0)],
    ];
    let data = variation_face::Data {
        regions: vec![0, 1, 2],
        rows: vec![
            vec![100, -40, 25],
            vec![-60, 30, 7],
            vec![13, 0, 0],
            vec![0, 21, 0],
            vec![0, 0, 50],
            vec![-9, 17, 3],
            vec![33, -11, 5],
        ],
    };
    (regions, data)
}

/// A `GDEF` and a `GPOS` over [`varied_store`]: glyph 1 advancing 200 by
/// row 0; the pair 2, 3, the first advancing −50 by row 1; mark 5 on base 4,
/// the mark's anchor at (10, 500) by rows 2 and 3 and the base's at
/// (300, 700) by rows 4 and 5; and ligature 6's caret at 400 by row 6. Each
/// `VariationIndex` is the one `devices` makes of its row, so a test can hand
/// a hinting table or a delta set past the store in its place.
fn varied_gpos(devices: impl Fn(u16) -> Vec<u8>) -> (Vec<u8>, Vec<u8>) {
    use variation_face::{
        anchor3, caret_list, gdef, item_variation_store, layout_table, lookup, mark_base_pos,
        pair_pos, single_pos, Value,
    };
    let (regions, data) = varied_store();
    let store = item_variation_store(2, &regions, &[Some(data)]);
    let gdef = gdef(
        &[(4, 1), (5, 3), (6, 2)],
        Some(caret_list(6, 400, devices(6))),
        Some(store),
    );
    let advance = |value: i16, row: u16| Value {
        values: [0, 0, value, 0],
        devices: [None, None, Some(devices(row)), None],
        format: 0x0004 | 0x0040,
    };
    let gpos = layout_table(
        &[*b"DFLT"],
        &[(*b"test", vec![0, 1, 2])],
        &[
            lookup(1, &[single_pos(&[1], &advance(200, 0))]),
            lookup(2, &[pair_pos(2, 3, &advance(-50, 1))]),
            lookup(
                4,
                &[mark_base_pos(
                    5,
                    anchor3(10, 500, Some(devices(2)), Some(devices(3))),
                    4,
                    anchor3(300, 700, Some(devices(4)), Some(devices(5))),
                )],
            ),
        ],
        None,
    );
    (gdef, gpos)
}

/// What [`varied_gpos`]'s tables give at `coordinates`: glyph 1's advance,
/// glyph 2's beside 3, mark 5's offset on base 4, ligature 6's caret, and
/// what positioning and the caret refused.
fn varied_values(
    gdef: &[u8],
    gpos: &[u8],
    axes: u16,
    coordinates: Option<&[i16]>,
    limits: Limits,
) -> ([i32; 5], Vec<Warning>) {
    let (layout, mut warnings) = Layout::from_tables(Some(gdef), None, Some(gpos))
        .with_axes(axes)
        .at(coordinates, &limits);
    let table = layout.gpos().expect("a readable GPOS");
    let lookups = table.lookups_for(Tag::new(b"DFLT"), None, &[Tag::new(b"test")]);
    let mut run = |glyphs: &[u16]| {
        let mut buffer = Buffer::from_glyphs(glyphs);
        let refused = layout.position(&mut buffer, &lookups, limits, MarkWidths::AsSupplied);
        for warning in refused {
            if !warnings.contains(&warning) {
                warnings.push(warning);
            }
        }
        buffer
    };
    let single = run(&[1]).glyph(0).expect("a glyph").x_advance;
    let pair = run(&[2, 3]).glyph(0).expect("a glyph").x_advance;
    let marked = run(&[4, 5]);
    let mark = marked.glyph(1).expect("the mark");
    let carets = layout
        .gdef()
        .and_then(|gdef| gdef.ligature_carets())
        .expect("a caret list")
        .carets(6);
    let mut deltas = layout.deltas(&limits);
    let caret = carets
        .first()
        .and_then(|caret| caret.at(&mut deltas))
        .expect("a caret");
    for warning in deltas.warnings() {
        if !warnings.contains(warning) {
            warnings.push(*warning);
        }
    }
    (
        [single, pair, mark.x_offset, mark.y_offset, caret],
        warnings,
    )
}

/// FT-07a.3: `GDEF`'s item variation store moves every value a
/// `VariationIndex` names, at the coordinates a layout is placed at
/// (`docs/design/shaping.md`, *Where a delta applies*): a single adjustment's
/// and a pair's advance, a mark's and a base's format 3 anchors — and with
/// them the mark's offset — and a ligature's format 3 caret, each by the
/// delta the test computes from the store's regions and rows, rounded once,
/// at three instances; and none of them at the default instance, with no
/// coordinates, or in a face of no axes.
#[test]
fn variation_deltas_move_values_anchors_and_carets() {
    use variation_face::{moved_by, variation_index};
    let (gdef, gpos) = varied_gpos(|row| variation_index(0, row));
    let (regions, data) = varied_store();
    let unmoved = [200, -50, 300 - 10, 700 - 500, 400];
    for coordinates in [None, Some([0i16, 0].as_slice())] {
        assert_eq!(
            varied_values(&gdef, &gpos, 2, coordinates, Limits::DEFAULT),
            (unmoved, Vec::new()),
            "at {coordinates:?}"
        );
    }
    assert_eq!(
        varied_values(&gdef, &gpos, 0, Some(&[0x4000, 0]), Limits::DEFAULT),
        (unmoved, Vec::new()),
        "a face of no axes"
    );
    for coordinates in [[0x4000i16, 0], [0x2000, -0x4000], [0x1555, -0x1800]] {
        let by = |row| moved_by(&regions, &data, row, &coordinates);
        let expected = [
            200 + by(0),
            -50 + by(1),
            (300 + by(4)) - (10 + by(2)),
            (700 + by(5)) - (500 + by(3)),
            400 + by(6),
        ];
        assert_ne!(expected, unmoved, "the instance moves something");
        assert_eq!(
            varied_values(&gdef, &gpos, 2, Some(&coordinates), Limits::DEFAULT),
            (expected, Vec::new()),
            "at {coordinates:?}"
        );
    }
}

/// FT-07a.3: a hinting `Device` table — a correction at a pixel size, which
/// this crate's font units have none of — moves nothing, at any instance, in
/// a value record, an anchor and a caret alike; and the delta set
/// `0xFFFF`/`0xFFFF`, "no variation", adds nothing either.
#[test]
fn a_hinting_device_table_moves_nothing() {
    use variation_face::{hinting_device, variation_index};
    let unmoved = [200, -50, 300 - 10, 700 - 500, 400];
    for devices in [
        &(|_| hinting_device(9, &[3, -2, 4])) as &dyn Fn(u16) -> Vec<u8>,
        &|_| variation_index(0xFFFF, 0xFFFF),
    ] {
        let (gdef, gpos) = varied_gpos(devices);
        for coordinates in [[0x4000i16, 0], [0x2000, -0x4000]] {
            assert_eq!(
                varied_values(&gdef, &gpos, 2, Some(&coordinates), Limits::DEFAULT),
                (unmoved, Vec::new()),
                "at {coordinates:?}"
            );
        }
    }
}

/// FT-07a.3: a delta set past the store — an outer index past its
/// subtables, an inner one past a subtable's rows — adds nothing, and the
/// first of a run is named with the reader's reason; a store whose region
/// list has another axis count than the face's is refused and named, and
/// moves nothing; and a run that reads past `Limits::max_variation_reads`
/// adds nothing more, named.
#[test]
fn a_delta_set_past_the_store_adds_nothing_and_is_named() {
    use tinker_pdf_font::variation::VariationError;
    use variation_face::{gdef, item_variation_store, variation_index};
    let gdef_tag = Tag::new(b"GDEF");
    let unmoved = [200, -50, 300 - 10, 700 - 500, 400];
    let at = [0x4000i16, 0];

    let (gdef_table, gpos) = varied_gpos(|row| {
        if row == 0 {
            variation_index(5, 0)
        } else {
            variation_index(0, 99)
        }
    });
    // One run meets both: the single adjustment's set first, then the
    // pair's. Each adds nothing, and the first is named.
    let (layout, _) = Layout::from_tables(Some(&gdef_table), None, Some(&gpos))
        .with_axes(2)
        .at(Some(&at), &Limits::DEFAULT);
    let table = layout.gpos().expect("a readable GPOS");
    let lookups = table.lookups_for(Tag::new(b"DFLT"), None, &[Tag::new(b"test")]);
    let mut buffer = Buffer::from_glyphs(&[1, 2, 3]);
    let refused = layout.position(
        &mut buffer,
        &lookups,
        Limits::DEFAULT,
        MarkWidths::AsSupplied,
    );
    let advances: Vec<i32> = buffer
        .glyphs()
        .iter()
        .map(|glyph| glyph.x_advance)
        .collect();
    assert_eq!(advances, vec![200, -50, 0]);
    assert_eq!(
        refused,
        vec![Warning::VariationDataRefused {
            table: gdef_tag,
            error: VariationError::DeltaSetIndex { outer: 5, inner: 0 },
        }],
        "the first refusal named, the rest adding nothing"
    );
    // A caret whose set's row is past the subtable adds nothing.
    assert_eq!(
        varied_values(&gdef_table, &gpos, 2, Some(&at), Limits::DEFAULT).0,
        unmoved
    );

    let (_, gpos) = varied_gpos(|row| variation_index(0, row));
    let (regions, data) = varied_store();
    let one_axis: Vec<variation_face::Region> = regions.iter().map(|r| vec![r[0]]).collect();
    let mismatched = gdef(
        &[(4, 1), (5, 3), (6, 2)],
        None,
        Some(item_variation_store(1, &one_axis, &[Some(data)])),
    );
    let (layout, _) = Layout::from_tables(Some(&mismatched), None, Some(&gpos))
        .with_axes(2)
        .at(Some(&at), &Limits::DEFAULT);
    let table = layout.gpos().expect("a readable GPOS");
    let lookups = table.lookups_for(Tag::new(b"DFLT"), None, &[Tag::new(b"test")]);
    let mut buffer = Buffer::from_glyphs(&[1]);
    let refused = layout.position(
        &mut buffer,
        &lookups,
        Limits::DEFAULT,
        MarkWidths::AsSupplied,
    );
    assert_eq!(buffer.glyph(0).expect("a glyph").x_advance, 200);
    assert_eq!(
        refused,
        vec![Warning::VariationDataRefused {
            table: gdef_tag,
            error: VariationError::AxisCount {
                table: *b"GDEF",
                found: 1,
                expected: 2,
            },
        }]
    );

    // Three regions of two axes are six reads, the subtable's region indices
    // three more and a row three: nine reaches the subtable and not its row.
    let (gdef_table, gpos) = varied_gpos(|row| variation_index(0, row));
    let tight = Limits {
        max_variation_reads: 9,
        ..Limits::DEFAULT
    };
    let (values, warnings) = varied_values(&gdef_table, &gpos, 2, Some(&at), tight);
    assert_eq!(values[0], 200, "the single adjustment's row was not read");
    assert!(
        warnings.contains(&Warning::VariationBudgetExceeded { table: gdef_tag }),
        "{warnings:?}"
    );
}

// --- the fuzz corpus ----------------------------------------------------

/// Writes the seeds `fuzz/corpus/shape/` carries, so the seeds and the tables
/// the tests above assert against cannot drift apart.
///
/// Run with `--ignored` when a fixture changes; the corpus is committed, and a
/// run that rewrites it is a diff to look at rather than to apply blindly.
/// This is the arrangement `crypt`, `cff` and `pki_der` already use, and the
/// reason is the one those files record: a hand-laid corpus that no longer
/// reaches what it was chosen for looks exactly like one that does.
///
/// # The layout a seed has to have
///
/// `fuzz/fuzz_targets/shape.rs` reads two control bytes, then a glyph run,
/// then the face. The control bytes here choose **roomy** ceilings on purpose:
/// a seed exists to reach the code, and the mutator will find the small
/// ceilings on its own within a few hundred iterations by flipping two bits.
///
/// Ten seeds, each chosen for a region a mutation is unlikely to reach on
/// its own — four real faces from the aots corpus, four tables assembled here
/// for the cases no conforming font contains, a variable face whose `GSUB`
/// and `GPOS` select their features by `FeatureVariations`, and one whose
/// `GPOS` values, anchors and caret move by `GDEF`'s item variation store.
#[test]
#[ignore = "writes into fuzz/corpus/, which is committed"]
fn write_the_fuzz_seeds() {
    /// Roomy limits: nesting 3, extensions 3, context 64, 500 000 operations.
    const KNOBS: u8 = 3 | (3 << 2) | (2 << 4) | (3 << 6);

    fn seed(glyphs: &[u16], face: &[u8]) -> Vec<u8> {
        let count = u8::try_from(glyphs.len()).expect("at most 31 glyphs");
        assert!(count < 32, "the glyph count is five bits wide");
        let mut out = vec![KNOBS, 3 | (count << 3)];
        out.extend(u16s(glyphs));
        out.extend_from_slice(face);
        out
    }

    fn aots(name: &str) -> Vec<u8> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("data/aots/fonts")
            .join(format!("{name}.otf"));
        std::fs::read(&path).expect("an aots fixture")
    }

    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/shape");
    std::fs::create_dir_all(&base).expect("the corpus directory is creatable");

    let seeds: Vec<(&str, Vec<u8>)> = vec![
        // Four real faces, one per region of the executor: a ligature that
        // steps over marks, a mark attached to a base, a chaining rule with
        // backtrack and lookahead, and an extension subtable.
        (
            "aots-ligature",
            seed(
                &[17, 18, 19, 20, 17, 18, 19, 22, 20],
                &aots("gsub4_1_simple_f1"),
            ),
        ),
        (
            "aots-mark-to-base",
            seed(&[17, 18, 19, 17], &aots("gpos4_simple_1")),
        ),
        (
            "aots-chaining-context",
            seed(&[0, 20, 21, 22, 23, 0], &aots("gsub_chaining3_simple_f1")),
        ),
        (
            "aots-extension",
            seed(&[17, 18, 19, 20, 21], &aots("gsub7_font1")),
        ),
        // Four tables no conforming font would contain.
        (
            "extension-chain",
            seed(
                &[1],
                &layout_table(
                    &[lookup(
                        7,
                        0,
                        &[extension_chain(6, single_subst(&[(1, 2)]))],
                        None,
                    )],
                    None,
                ),
            ),
        ),
        (
            "self-naming-lookup",
            seed(
                &[1, 1],
                &layout_table(
                    &[lookup(
                        5,
                        0,
                        &[context_format3(&[vec![1]], &[(0, 0)])],
                        None,
                    )],
                    None,
                ),
            ),
        ),
        (
            "multiple-substitution",
            seed(
                &[1, 1, 1],
                &layout_table(
                    &[lookup(2, 0, &[multiple_subst(1, &[7, 8, 9, 10])], None)],
                    None,
                ),
            ),
        ),
        (
            "gdef-every-structure",
            seed(
                &[3, 5, 6, 12],
                &gdef(
                    Some(class_def(&[(5, 6, GlyphClass::Mark.value())])),
                    Some(attach_list(&[(3, vec![1, 4, 9])])),
                    Some(lig_caret_list(12)),
                    Some(class_def(&[(5, 5, 1), (6, 6, 2)])),
                    Some(mark_glyph_sets(&[vec![5]])),
                ),
            ),
        ),
        // FT-07a.2: a face of two axes whose `GSUB` and `GPOS` each select
        // `test`'s lookups through the records
        // `feature_variations_substitute_where_their_conditions_hold` walks,
        // so the target's positions at each axis's minimum, default and
        // maximum select a different record each.
        (
            "feature-variations",
            seed(
                &[1, 1, 2],
                &variation_face::Face {
                    fvar: Some(variation_face::fvar(
                        &[(*b"wght", 100, 400, 900), (*b"wdth", 75, 100, 125)],
                        &[vec![900, 75]],
                    )),
                    gsub: Some(varied_table(substitution_of)),
                    gpos: Some(varied_table(adjustment_of)),
                    ..variation_face::Face::new(8, &[('a', 1), ('b', 2)])
                }
                .build(),
            ),
        ),
        // FT-07a.3: a face of two axes whose single and pair adjustments,
        // mark and base anchors and ligature caret each name a delta set of
        // `GDEF`'s store, the tables
        // `variation_deltas_move_values_anchors_and_carets` reads.
        (
            "variation-deltas",
            seed(&[1, 2, 3, 4, 5, 6], &{
                let (gdef, gpos) = varied_gpos(|row| variation_face::variation_index(0, row));
                variation_face::Face {
                    fvar: Some(variation_face::fvar(
                        &[(*b"wght", 100, 400, 900), (*b"wdth", 75, 100, 125)],
                        &[vec![900, 75]],
                    )),
                    gdef: Some(gdef),
                    gpos: Some(gpos),
                    ..variation_face::Face::new(8, &[('a', 1), ('b', 2)])
                }
                .build()
            }),
        ),
    ];

    for (name, bytes) in &seeds {
        // A seed that reaches nothing looks exactly like one that reaches
        // everything, so each one is checked here for the thing it was chosen
        // for before it is written.
        let face = &bytes[2 + usize::from(bytes[1] >> 3) * 2..];
        let by_directory = tinker_pdf_font::Sfnt::parse(face).map(|sfnt| Layout::parse(&sfnt));
        let by_table = Layout::from_tables(Some(face), Some(face), Some(face));
        let reached = by_directory.is_some_and(|layout| {
            layout.gsub().is_some_and(|t| !t.lookups().is_empty())
                || layout.gpos().is_some_and(|t| !t.lookups().is_empty())
        }) || by_table.gsub().is_some_and(|t| !t.lookups().is_empty())
            || by_table.gdef().is_some();
        assert!(reached, "the seed {name} reaches no lookup and no GDEF");
        std::fs::write(base.join(name), bytes).expect("the seed is writable");
    }
    assert_eq!(seeds.len(), 10, "the seed count moved");
}

/// Drives every committed fuzz seed through the crate, under ceilings small
/// enough that each of them fires.
///
/// The fuzz target itself cannot run here: libFuzzer is unsupported on
/// `x86_64-pc-windows-msvc`, so `cargo fuzz run` is a Linux job. This is the
/// part of it that does not need a fuzzer — the seeds, the two entry paths and
/// the determinism assertion — so a seed that starts panicking is caught by
/// `cargo test` on every platform rather than only in a fuzzing session.
#[test]
fn every_fuzz_seed_shapes_without_panicking() {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/shape");
    let mut count = 0usize;
    for entry in std::fs::read_dir(&base).expect("the seed corpus is committed") {
        let path = entry.expect("a readable entry").path();
        let bytes = std::fs::read(&path).expect("a readable seed");
        let glyph_count = usize::from(bytes[1] >> 3);
        let glyphs: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .take(glyph_count)
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
            .collect();
        let face = &bytes[2 + glyph_count * 2..];

        for limits in [
            Limits::DEFAULT,
            Limits {
                max_nesting_depth: 0,
                max_extension_depth: 0,
                max_context_length: 1,
                max_operations: 1,
                max_glyphs: 1,
                max_index_bytes: 0,
                max_table_bytes: 0,
                max_attribute_runs: 0,
                max_passes: 0,
                max_rule_candidates: 0,
                max_transitions: 0,
                max_subtables: 0,
                max_feature_entries: 0,
                max_collision_work: 0,
                max_attachment_depth: 0,
                max_stack_depth: 0,
                max_instructions: 0,
                max_variation_reads: 0,
                max_jstf_priorities: 0,
            },
        ] {
            for unplaced in [
                tinker_pdf_font::Sfnt::parse(face).map(|sfnt| Layout::parse(&sfnt)),
                Some(Layout::from_tables(Some(face), Some(face), Some(face)).with_axes(3)),
            ]
            .into_iter()
            .flatten()
            {
                // At each axis's minimum, default and maximum, as the target
                // places its layouts.
                let axes = unplaced.axes();
                for coordinates in [vec![-0x4000i16; axes], vec![0; axes], vec![0x4000; axes]] {
                    let (layout, _) = unplaced.at(Some(&coordinates), &limits);
                    let run = |limits| {
                        let mut buffer = Buffer::from_glyphs(&glyphs);
                        let mut warnings = Vec::new();
                        if let Some(gsub) = layout.gsub() {
                            let lookups =
                                gsub.lookups_for(Tag::new(b"latn"), None, &[Tag::new(b"test")]);
                            warnings.extend(layout.substitute(&mut buffer, &lookups, limits));
                        }
                        if let Some(gpos) = layout.gpos() {
                            let lookups =
                                gpos.lookups_for(Tag::new(b"latn"), None, &[Tag::new(b"test")]);
                            warnings.extend(layout.position(
                                &mut buffer,
                                &lookups,
                                limits,
                                MarkWidths::ZeroByGdef,
                            ));
                        }
                        (buffer.glyphs().to_vec(), warnings)
                    };
                    let once = run(limits);
                    let twice = run(limits);
                    assert!(once == twice, "shaping is not deterministic");
                    for glyph in &once.0 {
                        assert!(
                            usize::try_from(glyph.cluster).is_ok_and(|at| at < glyphs.len()),
                            "a cluster that was never in the input"
                        );
                    }
                }
            }
        }
        count += 1;
    }
    // Ten written by `write_the_fuzz_seeds` above, one the first `shape`
    // session found, `lookup-list-subtable-storm`, the `JSTF` seed
    // `tests/justify.rs` writes, `jstf-every-structure`, the fifteen AAT
    // seeds `tests/aat.rs` writes, `aat-*`, and the eleven Graphite seeds
    // `tests/graphite.rs` writes, `graphite-*`.
    assert_eq!(count, 38, "the seed corpus changed size");
}

// --- positioning, end to end on a hand-built GPOS -----------------------

#[test]
fn positioning_leaves_the_advances_it_was_given_where_no_lookup_touches_them() {
    let gsub = layout_table(&[lookup(1, 0, &[single_subst(&[(1, 2)])], None)], None);
    let layout = Layout::from_tables(None, Some(&gsub), None);
    let mut buffer = Buffer::from_glyphs(&[1, 3]);
    buffer.glyph_mut(0).expect("in range").x_advance = 500;
    buffer.glyph_mut(1).expect("in range").x_advance = 600;
    let warnings = layout.position(&mut buffer, &[0], Limits::DEFAULT, MarkWidths::ZeroByGdef);
    assert!(warnings.is_empty(), "a face with no GPOS positions nothing");
    assert_eq!(buffer.glyph(0).expect("in range").x_advance, 500);
    assert_eq!(buffer.glyph(1).expect("in range").x_advance, 600);
}

// --- per-cluster confinement, end to end on a face this file builds -------

/// FT-08.6: a feature the Universal Shaping Engine applies one cluster at a
/// time does not reach across a cluster, and one it applies to the whole run
/// does (`docs/design/shaping.md`, *What a cluster confines*).
///
/// Balinese, which the published grammar cuts: `KA PA` is two bases and two
/// clusters, `KA ULU` one. Each face carries a ligature over a pair under
/// the feature named; with the confinement off, `blwf`'s ligature over two
/// clusters would be made and the first assertion would fail.
#[test]
fn a_confined_feature_does_not_reach_across_a_cluster() {
    use tinker_pdf_font::Sfnt;
    use tinker_pdf_shape::bidi::BaseDirection;
    use tinker_pdf_shape::Shaper;

    const KA: char = '\u{1B13}';
    const PA: char = '\u{1B27}';
    const ULU: char = '\u{1B36}';
    let cmap = [(KA, 1), (PA, 2), (ULU, 3)];
    let shaped = |features: &[([u8; 4], Vec<u16>)], lookups: &[Vec<u8>], text: &str| {
        let mut face = column_face::Face::new(7, &cmap);
        face.gsub = Some(column_face::layout_table(&[*b"bali"], features, lookups));
        let bytes = face.build();
        let sfnt = Sfnt::parse(&bytes).expect("an assembled face");
        let (_, runs) = Shaper::new(&sfnt).shape_text(text, BaseDirection::LeftToRight);
        runs.iter()
            .flat_map(|run| run.glyphs())
            .map(|glyph| glyph.glyph)
            .collect::<Vec<u16>>()
    };
    let across =
        |into: u16| column_face::lookup(4, 0, &[column_face::ligature_subst(1, &[2], into)]);
    let inside = column_face::lookup(4, 0, &[column_face::ligature_subst(1, &[3], 6)]);
    let two_clusters: String = [KA, PA].iter().collect();
    let one_cluster: String = [KA, ULU].iter().collect();

    // `blwf`, of the orthographic unit group: refused across two clusters...
    assert_eq!(
        shaped(&[(*b"blwf", vec![0])], &[across(4)], &two_clusters),
        [1, 2],
        "a confined feature's ligature reached across a cluster"
    );
    // ...and made inside one.
    assert_eq!(shaped(&[(*b"blwf", vec![0])], &[inside], &one_cluster), [6]);
    // `abvs`, of the presentation group: made across the same two.
    assert_eq!(
        shaped(&[(*b"abvs", vec![0])], &[across(5)], &two_clusters),
        [5],
        "a presentation feature's ligature was confined to a cluster"
    );
    // Both in one face: `blwf`'s stage runs first and is refused, and the
    // presentation stage after it reaches across.
    assert_eq!(
        shaped(
            &[(*b"blwf", vec![0]), (*b"abvs", vec![1])],
            &[across(4), across(5)],
            &two_clusters
        ),
        [5]
    );
    // `rlig`, of the presentation group too, in the last stage.
    assert_eq!(
        shaped(&[(*b"rlig", vec![0])], &[across(5)], &two_clusters),
        [5]
    );
    // `ccmp`, of the pre-processing group, refused in both the stages that
    // run it.
    assert_eq!(
        shaped(&[(*b"ccmp", vec![0])], &[across(4)], &two_clusters),
        [1, 2]
    );
}

// --- dotted circles, end to end on faces this file builds -----------------

/// Each glyph of `text` shaped through the face `cmap` and `gsub` describe,
/// at `limits`: its index, its cluster and whether the shaper inserted it,
/// and whether any run said a glyph was refused for the ceiling.
fn circled(
    cmap: &[(char, u16)],
    gsub: Option<Vec<u8>>,
    limits: Limits,
    text: &str,
) -> (Vec<(u16, u32, bool)>, bool) {
    use tinker_pdf_font::Sfnt;
    use tinker_pdf_shape::bidi::BaseDirection;
    use tinker_pdf_shape::Shaper;

    let mut face = column_face::Face::new(8, cmap);
    face.gsub = gsub;
    let bytes = face.build();
    let sfnt = Sfnt::parse(&bytes).expect("an assembled face");
    let (_, runs) = Shaper::new(&sfnt)
        .with_limits(limits)
        .shape_text(text, BaseDirection::LeftToRight);
    let glyphs = runs
        .iter()
        .flat_map(|run| run.glyphs())
        .map(|glyph| (glyph.glyph, glyph.cluster, glyph.inserted))
        .collect();
    let refused = runs.iter().any(|run| {
        run.warnings()
            .contains(&Warning::GlyphBudgetExceeded { table: Table::Gsub })
    });
    (glyphs, refused)
}

/// Balinese `KA`, `ULU`, `TALING` and a space, and U+25CC, as glyphs 1 to 5.
const BALINESE_AND_CIRCLE: [(char, u16); 5] = [
    ('\u{1B13}', 1),
    ('\u{1B36}', 2),
    ('\u{1B3E}', 3),
    ('\u{25CC}', 4),
    (' ', 5),
];

/// A `GSUB` that declares Balinese and has no lookup: what a face needs for
/// the stages, and with them the reordering pause, to run at all.
fn no_lookups() -> Option<Vec<u8>> {
    Some(column_face::layout_table(&[*b"bali"], &[], &[]))
}

/// FT-08.7: a cluster the published grammar calls broken stands on the
/// face's dotted circle, put in front of its mark as its base, carrying the
/// mark's cluster offset and marked inserted; a cluster with a base of its
/// own takes none (`docs/design/shaping.md`, *Dotted circles*).
#[test]
fn a_broken_cluster_stands_on_the_faces_dotted_circle() {
    let shaped = |text: &str| circled(&BALINESE_AND_CIRCLE, no_lookups(), Limits::DEFAULT, text).0;
    // A mark with nothing before it.
    assert_eq!(shaped("\u{1B36}"), [(4, 0, true), (2, 0, false)]);
    // Two, each a broken cluster of its own and each on its own circle.
    assert_eq!(
        shaped("\u{1B36}\u{1B36}"),
        [(4, 0, true), (2, 0, false), (4, 3, true), (2, 3, false)]
    );
    // `SHBALI-1/14`'s text: the pre-base vowel after a whole cluster is a
    // broken one, and the reordering pause puts it in front of its circle,
    // the two sharing the vowel's offset.
    assert_eq!(
        shaped("\u{1B13}\u{1B36}\u{1B3E}"),
        [(1, 0, false), (2, 3, false), (3, 6, false), (4, 6, true)]
    );
    // After a space, which is a cluster of its own and no base.
    assert_eq!(
        shaped("\u{1B13} \u{1B36}"),
        [(1, 0, false), (5, 3, false), (4, 4, true), (2, 4, false)]
    );
    // A mark on its base is a whole cluster, and takes none.
    assert_eq!(shaped("\u{1B13}\u{1B36}"), [(1, 0, false), (2, 3, false)]);
}

/// A face that does not map U+25CC gets no circle, and the mark is drawn as
/// it stands.
#[test]
fn a_face_without_a_dotted_circle_draws_the_mark_as_it_stands() {
    let cmap = [('\u{1B13}', 1), ('\u{1B36}', 2), ('\u{1B3E}', 3)];
    let shaped = |text: &str| circled(&cmap, None, Limits::DEFAULT, text).0;
    assert_eq!(shaped("\u{1B36}"), [(2, 0, false)]);
    assert_eq!(
        shaped("\u{1B13}\u{1B36}\u{1B3E}"),
        [(1, 0, false), (2, 3, false), (3, 6, false)]
    );
}

/// Only a cluster the published grammar cut takes a circle: a Tai Tham run
/// keeps milestone 5's cluster, a Kannada one waits for its own model
/// (FT-08.11), and a Latin run is in no cluster at all, whatever marks they
/// hold and however the face maps U+25CC.
#[test]
fn only_a_cluster_the_published_grammar_breaks_takes_a_dotted_circle() {
    let cmap = [
        ('\u{1A63}', 1),
        ('\u{0CBE}', 2),
        ('a', 3),
        ('\u{0301}', 6),
        ('\u{25CC}', 4),
    ];
    let shaped = |text: &str| circled(&cmap, None, Limits::DEFAULT, text).0;
    // TAI THAM VOWEL SIGN AA, a broken cluster to milestone 5's model too.
    assert_eq!(shaped("\u{1A63}"), [(1, 0, false)]);
    // KANNADA VOWEL SIGN AA.
    assert_eq!(shaped("\u{0CBE}"), [(2, 0, false)]);
    // A combining acute after a Latin letter.
    assert_eq!(shaped("a\u{0301}"), [(3, 0, false), (6, 1, false)]);
}

/// The circle is a glyph like any other to the face's lookups: substituted,
/// it is still the one the shaper inserted, and joined to its mark by a
/// ligature it is the mark, which stands for the mark's text.
#[test]
fn a_dotted_circle_joined_to_its_mark_stands_for_the_mark() {
    let ccmp = |lookup: Vec<u8>| {
        Some(column_face::layout_table(
            &[*b"bali"],
            &[(*b"ccmp", vec![0])],
            &[lookup],
        ))
    };
    let ligature = column_face::lookup(4, 0, &[column_face::ligature_subst(4, &[2], 6)]);
    assert_eq!(
        circled(
            &BALINESE_AND_CIRCLE,
            ccmp(ligature),
            Limits::DEFAULT,
            "\u{1B36}"
        )
        .0,
        [(6, 0, false)]
    );
    let single = column_face::lookup(1, 0, &[column_face::single_subst(&[(4, 7)])]);
    assert_eq!(
        circled(
            &BALINESE_AND_CIRCLE,
            ccmp(single),
            Limits::DEFAULT,
            "\u{1B36}"
        )
        .0,
        [(7, 0, true), (2, 0, false)]
    );
}

/// The circles are spent from `Limits::max_glyphs`, the ceiling `GSUB`'s own
/// growth is: once the buffer has reached it a broken cluster goes without,
/// and the run says so, as it does of a substitution refused there.
#[test]
fn the_dotted_circles_are_spent_from_the_glyph_ceiling() {
    let at = |max_glyphs: usize| {
        circled(
            &BALINESE_AND_CIRCLE,
            None,
            Limits {
                max_glyphs,
                ..Limits::DEFAULT
            },
            "\u{1B36}\u{1B36}",
        )
    };
    let glyphs = |shaped: &(Vec<(u16, u32, bool)>, bool)| -> Vec<u16> {
        shaped.0.iter().map(|(glyph, _, _)| *glyph).collect()
    };
    // Room for both.
    let both = at(4);
    assert_eq!((glyphs(&both), both.1), (vec![4, 2, 4, 2], false));
    // Room for one: the first broken cluster takes it and the second goes
    // without.
    let one = at(3);
    assert_eq!((glyphs(&one), one.1), (vec![4, 2, 2], true));
    // A ceiling below the run's own length leaves room for none.
    let none = at(1);
    assert_eq!((glyphs(&none), none.1), (vec![2, 2], true));
}

// --- the would-substitute query (FT-08.12) --------------------------------

/// `ChainedSequenceContextFormat3`: one rule, a coverage per position of its
/// backtrack, its input and its lookahead.
fn chain_context_format3(
    backtrack: &[Vec<u16>],
    input: &[Vec<u16>],
    lookahead: &[Vec<u16>],
    records: &[(u16, u16)],
) -> Vec<u8> {
    let count = |n: usize| u16::try_from(n).expect("a short rule");
    let mut head = u16s(&[3]);
    let mut slots = Vec::new();
    for part in [backtrack, input, lookahead] {
        head.extend(u16s(&[count(part.len())]));
        for _ in part {
            slots.push(head.len());
            head.extend(u16s(&[0]));
        }
    }
    head.extend(u16s(&[count(records.len())]));
    for (sequence, lookup) in records {
        head.extend(u16s(&[*sequence, *lookup]));
    }
    let parts: Vec<Vec<u8>> = backtrack
        .iter()
        .chain(input)
        .chain(lookahead)
        .map(|glyphs| coverage(glyphs))
        .collect();
    assemble(head, &slots, &parts)
}

/// FT-08.12: whether the lookups a feature names would substitute a
/// sequence standing alone, as the OpenType Indic model asks a face to find a
/// syllable's base, answered without substituting anything.
///
/// Glyph 1 is a halant, 2 and 3 consonants, 4 the below-base form `blwf`
/// ligates the halant and 2 into, 5 a glyph a rule wants in context.
#[test]
fn would_substitute_answers_without_substituting() {
    let blwf = Tag::new(b"blwf");
    let pstf = Tag::new(b"pstf");
    let half = Tag::new(b"half");
    let knd2 = Tag::new(b"knd2");
    let ligature = column_face::lookup(4, 0, &[column_face::ligature_subst(1, &[2], 4)]);
    // A chaining rule over the same pair, whose record names the ligature.
    let chained = column_face::lookup(
        6,
        0,
        &[chain_context_format3(
            &[],
            &[vec![1], vec![2]],
            &[],
            &[(0, 0)],
        )],
    );
    // One that wants glyph 5 before the pair: it ligates the halant and 3,
    // and only where glyph 5 stands in front of them.
    let in_context = column_face::lookup(
        6,
        0,
        &[chain_context_format3(
            &[vec![5]],
            &[vec![1], vec![3]],
            &[],
            &[(0, 3)],
        )],
    );
    let other_ligature = column_face::lookup(4, 0, &[column_face::ligature_subst(1, &[3], 6)]);
    let gsub = column_face::layout_table(
        &[*b"knd2"],
        &[
            (*b"blwf", vec![0]),
            (*b"pstf", vec![1]),
            (*b"half", vec![2]),
        ],
        &[ligature, chained, in_context, other_ligature],
    );
    let layout = Layout::from_tables(None, Some(&gsub), None);
    let asks = |features: &[Tag], glyphs: &[u16]| {
        layout.would_substitute(knd2, None, features, glyphs, Limits::DEFAULT)
    };

    // The ligature answers yes for its pair, and no for another pair, for
    // the pair the other way round and for the halant alone.
    assert!(asks(&[blwf], &[1, 2]));
    assert!(!asks(&[blwf], &[1, 3]));
    assert!(!asks(&[blwf], &[2, 1]));
    assert!(!asks(&[blwf], &[1]));
    // A chaining rule is answered through the lookup its record names.
    assert!(asks(&[pstf], &[1, 2]));
    assert!(!asks(&[pstf], &[1, 3]));
    // A rule whose context is not in the sequence answers no: nothing else
    // stands in context.
    assert!(!asks(&[half], &[1, 3]));
    // A feature the face does not declare names no lookup, and a script it
    // does not declare falls back to `DFLT`, which it does not declare
    // either.
    assert!(!asks(&[Tag::new(b"pref")], &[1, 2]));
    assert!(!layout.would_substitute(Tag::new(b"latn"), None, &[blwf], &[1, 2], Limits::DEFAULT));

    // Nothing is substituted to answer: the buffer the glyphs are read from
    // still holds them, and substituting it does what the answer said.
    let ids =
        |buffer: &Buffer| -> Vec<u16> { buffer.glyphs().iter().map(|glyph| glyph.glyph).collect() };
    let mut buffer = Buffer::from_glyphs(&[1, 2]);
    assert!(asks(&[blwf], &ids(&buffer)));
    assert_eq!(ids(&buffer), [1, 2]);
    let lookups = layout
        .gsub()
        .expect("the table parses")
        .lookups_for(knd2, None, &[blwf]);
    let warnings = layout.substitute(&mut buffer, &lookups, Limits::DEFAULT);
    assert!(warnings.is_empty());
    assert_eq!(ids(&buffer), [4]);
}

/// **A part of a run is drawn in the forms the whole of it has.** A word set
/// in two parts, as a font that lacks one of its letters or a line that ends
/// inside it sets it, is joined as it is in one, and no ligature is made
/// across the cut. A part beside a space joins to nothing there, and a run
/// that is no more than the part joins to nothing beyond it.
#[test]
fn a_part_of_a_run_has_the_joining_forms_of_the_whole() {
    use tinker_pdf_font::Sfnt;
    use tinker_pdf_shape::bidi::{BaseDirection, Paragraph};
    use tinker_pdf_shape::shape::{itemize, Run};
    use tinker_pdf_shape::Shaper;
    use variation_face::{layout_table, ligature_subst, lookup, single_subst, Face};

    // Beh, yeh and alef are glyphs 1 to 3, their initial, medial and final
    // forms the threes after them; 13 is an initial beh and a final yeh in
    // one, and 14 the space.
    let forms = |block: u16| -> Vec<(u16, u16)> { (1..=3).map(|g| (g, g + 3 * block)).collect() };
    let gsub = layout_table(
        &[*b"arab"],
        &[
            (*b"init", vec![0]),
            (*b"medi", vec![1]),
            (*b"fina", vec![2]),
            (*b"rlig", vec![3]),
        ],
        &[
            lookup(1, &[single_subst(&forms(1))]),
            lookup(1, &[single_subst(&forms(2))]),
            lookup(1, &[single_subst(&forms(3))]),
            lookup(4, &[ligature_subst(4, &[11], 13)]),
        ],
        None,
    );
    let letters = [('\u{628}', 1), ('\u{64A}', 2), ('\u{627}', 3), (' ', 14)];
    let bytes = Face {
        gsub: Some(gsub),
        ..Face::new(15, &letters)
    }
    .build();
    let sfnt = Sfnt::parse(&bytes).expect("the face is an sfnt");
    let shaper = Shaper::new(&sfnt);
    // Beh, yeh, a space, beh, yeh, alef.
    let text = "\u{628}\u{64A} \u{628}\u{64A}\u{627}";
    let paragraph = Paragraph::new(text, BaseDirection::Auto);
    let runs = itemize(text, &paragraph);
    let [run] = &runs[..] else {
        panic!("one run: {runs:?}");
    };
    // Each glyph by the byte its cluster starts at.
    let part = |part: std::ops::Range<usize>| -> Vec<(u32, u16)> {
        let shaped = shaper.shape_part(text, run, part);
        let glyphs = shaped.glyphs().iter();
        glyphs.map(|glyph| (glyph.cluster, glyph.glyph)).collect()
    };
    let whole = [(0, 13), (4, 14), (5, 4), (7, 8), (9, 12)];
    assert_eq!(part(0..text.len()), whole);
    // No part is outside its run.
    assert_eq!(part(0..usize::MAX), whole);
    assert_eq!(part(20..30), []);

    assert_eq!(part(0..2), [(0, 4)], "initial: a yeh is after it");
    assert_eq!(part(2..5), [(2, 11), (4, 14)], "final, before the space");
    assert_eq!(part(5..7), [(5, 4)]);
    assert_eq!(part(7..9), [(7, 8)], "medial, between two letters");
    assert_eq!(part(5..9), [(5, 4), (7, 8)]);
    assert_eq!(part(9..11), [(9, 12)]);

    let alone = Run {
        text: 7..9,
        ..run.clone()
    };
    let shaped = shaper.shape(text, &alone);
    assert_eq!(shaped.glyphs()[0].glyph, 2, "a run is all there is of it");
}
