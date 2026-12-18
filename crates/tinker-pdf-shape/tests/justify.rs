//! Justification (`docs/design/shaping.md`, *Justification*): a face's
//! `JSTF` table read back as the test assembled it, and runs justified by it
//! through the shaper's justify call.
//!
//! No face this repository carries has a `JSTF`, so every table here is
//! written by `justify_face`'s builder from the chapter's field lists
//! (OpenType 1.9.1's `JSTF` chapter, the text ISO/IEC 14496-22 holds), and
//! every expected value is the one the builder was handed, or one the test
//! computes from the advances and adjustments it wrote and from the
//! design's kashida ranking — never one the reader or the shaper computed.

mod justify_face;
mod variation_face;

use justify_face::*;

use tinker_pdf_font::Sfnt;
use tinker_pdf_shape::bidi::{BaseDirection, Paragraph};
use tinker_pdf_shape::shape::itemize;
use tinker_pdf_shape::{
    Buffer, Change, Jstf, JstfLangSys, JstfPriority, JstfScript, Justified, Layout, Limits,
    MarkWidths, Mode, ShapedRun, Shaper, Table, Tag, Warning,
};

/// The table every test below reads: the chapter's own examples, joined —
/// an Arabic script with two extender glyphs, a default language system of
/// two priorities and a Farsi one of one, and a Latin script with no
/// extenders and no default, whose one language system has a priority that
/// fills every one of the ten offsets.
fn assembled() -> Vec<ScriptSpec> {
    let ligatures = PrioritySpec {
        shrinkage: [Some(vec![46, 53, 99]), None, None, None],
        extension: [None, Some(vec![46, 53, 99]), None, None],
        ..PrioritySpec::default()
    };
    let kerning = PrioritySpec {
        shrinkage: [None, None, None, Some(vec![108, 110, 112])],
        extension: [None, None, Some(vec![108, 110, 112]), None],
        extension_max: Some(vec![single_pos_lookup(0x22, 360)]),
        ..PrioritySpec::default()
    };
    let farsi = PrioritySpec {
        extension: [None, None, None, Some(vec![7])],
        ..PrioritySpec::default()
    };
    let everything = PrioritySpec {
        shrinkage: [Some(vec![1]), Some(vec![2, 3]), Some(vec![4]), Some(vec![])],
        shrinkage_max: Some(vec![single_pos_lookup(5, -40), empty_lookup(7)]),
        extension: [
            Some(vec![9]),
            Some(vec![10]),
            Some(vec![11, 12, 13]),
            Some(vec![14]),
        ],
        extension_max: Some(vec![single_pos_lookup(6, 80)]),
    };
    vec![
        ScriptSpec {
            tag: *b"arab",
            extenders: Some(vec![0x01D3, 0x01D4]),
            default: Some(vec![ligatures, kerning]),
            languages: vec![(*b"FAR ", vec![farsi])],
        },
        ScriptSpec {
            tag: *b"latn",
            extenders: None,
            default: None,
            languages: vec![(*b"ENG ", vec![everything])],
        },
    ]
}

/// A modification list's lookups, read.
fn lookups_of(
    priority: &JstfPriority<'_>,
    mode: Mode,
    table: Table,
    change: Change,
) -> Option<Vec<u16>> {
    let list = priority.mod_list(mode, table, change)?;
    Some(
        (0..list.len())
            .map(|i| list.lookup(i).expect("in range"))
            .collect(),
    )
}

/// The four lists of one mode, in the chapter's order.
fn lists_of(priority: &JstfPriority<'_>, mode: Mode) -> [Option<Vec<u16>>; 4] {
    [
        lookups_of(priority, mode, Table::Gsub, Change::Enable),
        lookups_of(priority, mode, Table::Gsub, Change::Disable),
        lookups_of(priority, mode, Table::Gpos, Change::Enable),
        lookups_of(priority, mode, Table::Gpos, Change::Disable),
    ]
}

/// A `JstfMax`'s lookups as the bytes they stand on: each lookup's type and
/// its first subtable's first eight bytes, which for a `SinglePos` lookup
/// holds the format, the coverage offset, the value format and the value.
fn max_of(priority: &JstfPriority<'_>, mode: Mode) -> Option<Vec<(u16, Option<Vec<u8>>)>> {
    let max = priority.max(mode)?;
    Some(
        (0..max.len())
            .map(|i| {
                let lookup = max.lookup(i).expect("in range");
                let first = lookup
                    .subtable(0)
                    .map(|sub| sub.as_slice().iter().take(8).copied().collect());
                (lookup.kind(), first)
            })
            .collect(),
    )
}

/// The same, from what the test stated.
fn stated_max(lookups: &Option<Vec<Vec<u8>>>) -> Option<Vec<(u16, Option<Vec<u8>>)>> {
    lookups.as_ref().map(|lookups| {
        lookups
            .iter()
            .map(|bytes| {
                let kind = u16::from_be_bytes([bytes[0], bytes[1]]);
                let first = (bytes.len() > 8).then(|| bytes[8..16].to_vec());
                (kind, first)
            })
            .collect()
    })
}

/// A language system's priorities, compared with what was stated.
fn check_lang_sys(read: &JstfLangSys<'_>, stated: &[PrioritySpec], what: &str) {
    assert_eq!(read.len(), stated.len(), "{what}: the priority count");
    for (index, spec) in stated.iter().enumerate() {
        let priority = read.get(index).expect("a priority");
        assert_eq!(
            lists_of(&priority, Mode::Shrinkage),
            spec.shrinkage,
            "{what} {index}"
        );
        assert_eq!(
            lists_of(&priority, Mode::Extension),
            spec.extension,
            "{what} {index}"
        );
        assert_eq!(
            max_of(&priority, Mode::Shrinkage),
            stated_max(&spec.shrinkage_max),
            "{what} {index}: the shrinkage maximum"
        );
        assert_eq!(
            max_of(&priority, Mode::Extension),
            stated_max(&spec.extension_max),
            "{what} {index}: the extension maximum"
        );
    }
    assert!(read.get(stated.len()).is_none(), "{what}: past the count");
}

/// A script compared with what was stated.
fn check_script(read: &JstfScript<'_>, spec: &ScriptSpec) {
    let what = String::from_utf8_lossy(&spec.tag).to_string();
    let extenders = read.extender_glyphs().map(|glyphs| {
        (0..glyphs.len())
            .map(|i| glyphs.get(i).expect("in range"))
            .collect::<Vec<_>>()
    });
    assert_eq!(extenders, spec.extenders, "{what}: the extender glyphs");
    match (&spec.default, read.default_lang_sys()) {
        (Some(stated), Some(lang)) => check_lang_sys(&lang, stated, &format!("{what} default")),
        (None, None) => {}
        (stated, read) => panic!("{what}: the default is {stated:?} and read {read:?}"),
    }
    assert_eq!(read.len(), spec.languages.len());
    for (index, (tag, stated)) in spec.languages.iter().enumerate() {
        assert_eq!(read.tag(index), Some(Tag::new(tag)));
        let lang = read.get(index).expect("a language system");
        check_lang_sys(
            &lang,
            stated,
            &format!("{what} {}", String::from_utf8_lossy(tag)),
        );
        let by_tag = read
            .lang_sys(Some(Tag::new(tag)))
            .expect("found by its tag");
        check_lang_sys(&by_tag, stated, &format!("{what} by tag"));
    }
    // A language the script has no record for takes the default.
    match (&spec.default, read.lang_sys(Some(Tag::new(b"ZZZ ")))) {
        (Some(stated), Some(lang)) => check_lang_sys(&lang, stated, "the default by fallback"),
        (None, None) => {}
        (stated, read) => panic!("{what}: fallback {stated:?} read {read:?}"),
    }
}

#[test]
fn a_jstf_table_reads_back_as_assembled() {
    let scripts = assembled();
    let table = jstf(&scripts);
    let read = Jstf::parse(&table).expect("the table reads");
    assert_eq!(read.minor_version(), 0);
    assert_eq!(read.len(), scripts.len());
    assert!(!read.is_empty());
    for (index, spec) in scripts.iter().enumerate() {
        assert_eq!(read.tag(index), Some(Tag::new(&spec.tag)));
        check_script(&read.get(index).expect("a script"), spec);
        check_script(&read.find(Tag::new(&spec.tag)).expect("found by tag"), spec);
    }
    assert!(read.find(Tag::new(b"cyrl")).is_none());
    assert!(read.get(scripts.len()).is_none() && read.tag(scripts.len()).is_none());

    // The chapter's Example 4, through the lookup reader: the space widened
    // by up to 360 units.
    let arab = read.find(Tag::new(b"arab")).expect("arab");
    let kerning = arab
        .default_lang_sys()
        .and_then(|lang| lang.get(1))
        .expect("the second priority");
    let max = kerning.max(Mode::Extension).expect("a JstfMax");
    assert_eq!(max.len(), 1);
    let lookup = max.lookup(0).expect("its lookup");
    assert_eq!((lookup.kind(), lookup.flags(), lookup.len()), (1, 0, 1));
    let subtable = lookup.subtable(0).expect("its subtable");
    assert_eq!(subtable.u16(0), Some(1), "SinglePosFormat1");
    assert_eq!(subtable.u16(4), Some(0x0004), "XAdvance only");
    assert_eq!(subtable.i16(6), Some(360));
    assert!(kerning.max(Mode::Shrinkage).is_none(), "a NULL offset");

    // A face carries it beside the other three, and a Layout made from loose
    // tables takes it from `with_jstf`.
    let layout = Layout::from_tables(None, None, None).with_jstf(Some(&table));
    assert_eq!(layout.jstf().map(Jstf::len), Some(2));
    assert!(Layout::from_tables(None, None, None).jstf().is_none());
    assert!(Layout::from_tables(None, None, None)
        .with_jstf(None)
        .jstf()
        .is_none());
    let face = sfnt(&[(*b"JSTF", table.clone())]);
    let parsed = tinker_pdf_font::Sfnt::parse(&face).expect("a face");
    assert_eq!(Layout::parse(&parsed).jstf().map(Jstf::len), Some(2));
}

/// An sfnt holding the tables given, in the order given.
fn sfnt(tables: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    push16(&mut out, u16::try_from(tables.len()).expect("few"));
    out.extend_from_slice(&[0; 6]);
    let mut at = 12 + 16 * tables.len();
    for (tag, bytes) in tables {
        out.extend_from_slice(tag);
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&u32::try_from(at).expect("small").to_be_bytes());
        out.extend_from_slice(&u32::try_from(bytes.len()).expect("small").to_be_bytes());
        at += bytes.len().div_ceil(4) * 4;
    }
    for (_, bytes) in tables {
        out.extend_from_slice(bytes);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    }
    out
}

/// `table` with the `u16` at `at` replaced.
fn with_u16(mut table: Vec<u8>, at: usize, value: u16) -> Vec<u8> {
    table[at..at + 2].copy_from_slice(&value.to_be_bytes());
    table
}

#[test]
fn an_offset_past_the_jstf_answers_none() {
    let table = jstf(&assembled());
    // Nothing to read, a header cut short, and a version the chapter does
    // not define.
    assert!(Jstf::parse(&[]).is_none());
    assert!(Jstf::parse(&table[..5]).is_none());
    assert!(Jstf::parse(&with_u16(table.clone(), 0, 2)).is_none());
    assert!(Jstf::parse(&with_u16(table.clone(), 0, 0)).is_none());
    assert!(Jstf::parse(&table[..6]).is_some(), "the header alone reads");

    // A script record whose offset passes the table, and a count past the
    // records.
    let past = with_u16(table.clone(), 10, 0xFFFF);
    let read = Jstf::parse(&past).expect("the header reads");
    assert_eq!(read.tag(0), Some(Tag::new(b"arab")));
    assert!(read.get(0).is_none());
    assert!(read.find(Tag::new(b"arab")).is_none());
    let counted = with_u16(table.clone(), 4, 0xFFFF);
    let read = Jstf::parse(&counted).expect("the header reads");
    assert_eq!(read.len(), 0xFFFF);
    assert!(read.tag(0xFFFE).is_none() && read.get(0xFFFE).is_none());
    assert!(
        read.find(Tag::new(b"cyrl")).is_none(),
        "a scan past the records stops"
    );
    let short = Jstf::parse(&table[..8]).expect("the header reads");
    assert!(short.tag(0).is_none() && short.get(0).is_none());

    // Inside the Arabic script: the extender table, the default language
    // system and the Farsi record each pointed past the table.
    let script_at = usize::from(u16::from_be_bytes([table[10], table[11]]));
    for (field, what) in [(0usize, "extender"), (2, "default"), (10, "FAR record")] {
        let bad = with_u16(table.clone(), script_at + field, 0xFFF0);
        let read = Jstf::parse(&bad).expect("the header reads");
        let arab = read.find(Tag::new(b"arab")).expect("the script reads");
        match what {
            "extender" => assert!(arab.extender_glyphs().is_none()),
            "default" => {
                assert!(arab.default_lang_sys().is_none());
                assert!(arab.lang_sys(None).is_none());
            }
            _ => {
                assert!(arab.get(0).is_none());
                assert!(arab.lang_sys(Some(Tag::new(b"FAR "))).is_none());
            }
        }
    }

    // The default language system's first priority pointed past the table,
    // and one cut short of its ten offsets.
    let arab = Jstf::parse(&table)
        .and_then(|t| t.find(Tag::new(b"arab")))
        .expect("arab");
    let default_at = script_at
        + usize::from(u16::from_be_bytes([
            table[script_at + 2],
            table[script_at + 3],
        ]));
    let bad = with_u16(table.clone(), default_at + 2, 0xFFF0);
    let read = Jstf::parse(&bad)
        .and_then(|t| t.find(Tag::new(b"arab")))
        .expect("arab");
    assert!(read.default_lang_sys().expect("reads").get(0).is_none());
    assert!(read.default_lang_sys().expect("reads").get(1).is_some());
    assert_eq!(arab.default_lang_sys().map(|lang| lang.len()), Some(2));
    let truncated = &table[..default_at + 2 + 2 * 2 + 10];
    let read = Jstf::parse(truncated)
        .and_then(|t| t.find(Tag::new(b"arab")))
        .expect("arab");
    assert!(
        read.default_lang_sys().expect("reads").get(0).is_none(),
        "a priority without its ten offsets"
    );

    // A priority's modification list and its JstfMax pointed past the
    // table, and a JstfMax lookup pointed past it.
    let priority_at = default_at
        + usize::from(u16::from_be_bytes([
            table[default_at + 4],
            table[default_at + 5],
        ]));
    let bad = with_u16(table.clone(), priority_at + 14, 0xFFF0);
    let read = Jstf::parse(&bad)
        .and_then(|t| t.find(Tag::new(b"arab")))
        .and_then(|s| s.default_lang_sys())
        .and_then(|l| l.get(1))
        .expect("the kerning priority");
    assert!(read
        .mod_list(Mode::Extension, Table::Gpos, Change::Enable)
        .is_none());
    assert!(
        read.mod_list(Mode::Shrinkage, Table::Gpos, Change::Disable)
            .is_some(),
        "the other lists still read"
    );
    let max_field = priority_at + 18;
    let bad = with_u16(table.clone(), max_field, 0xFFF0);
    let read = Jstf::parse(&bad)
        .and_then(|t| t.find(Tag::new(b"arab")))
        .and_then(|s| s.default_lang_sys())
        .and_then(|l| l.get(1))
        .expect("the kerning priority");
    assert!(read.max(Mode::Extension).is_none());
    let max_at =
        priority_at + usize::from(u16::from_be_bytes([table[max_field], table[max_field + 1]]));
    let bad = with_u16(table.clone(), max_at + 2, 0xFFF0);
    let read = Jstf::parse(&bad)
        .and_then(|t| t.find(Tag::new(b"arab")))
        .and_then(|s| s.default_lang_sys())
        .and_then(|l| l.get(1))
        .and_then(|p| p.max(Mode::Extension))
        .expect("the JstfMax reads");
    assert_eq!(read.len(), 1);
    assert!(read.lookup(0).is_none());

    // A modification list reads no lookup past its count.
    let everything_count = Jstf::parse(&table)
        .and_then(|t| t.find(Tag::new(b"latn")))
        .and_then(|s| s.get(0))
        .and_then(|l| l.get(0))
        .and_then(|p| p.mod_list(Mode::Shrinkage, Table::Gsub, Change::Enable))
        .expect("a list");
    assert_eq!(everything_count.len(), 1);
    assert!(everything_count.lookup(1).is_none(), "past its count");

    // Every truncation and every single-byte change of the table reads or
    // answers None, and never panics.
    for cut in 0..table.len() {
        walk(&table[..cut]);
    }
    for at in 0..table.len() {
        for value in [0x00, 0x01, 0x7F, 0x80, 0xFF] {
            let mut changed = table.clone();
            changed[at] = value;
            walk(&changed);
        }
    }
}

/// Reads every structure of a table's bytes, as the `shape` fuzz target
/// does, and counts the scripts and priorities it reached.
fn walk(bytes: &[u8]) -> usize {
    Jstf::parse(bytes).map_or(0, |jstf| walk_table(&jstf))
}

/// The same over a table already read.
fn walk_table(jstf: &Jstf<'_>) -> usize {
    let mut reached = 0usize;
    for index in 0..jstf.len().min(64) {
        let _ = jstf.tag(index);
        let Some(script) = jstf.get(index) else {
            continue;
        };
        reached += 1;
        if let Some(extenders) = script.extender_glyphs() {
            for at in 0..extenders.len().min(64) {
                let _ = extenders.get(at);
            }
        }
        let mut systems: Vec<JstfLangSys<'_>> = script.default_lang_sys().into_iter().collect();
        for lang in 0..script.len().min(64) {
            let _ = script.tag(lang);
            systems.extend(script.get(lang));
        }
        let _ = script.lang_sys(Some(Tag::new(b"FAR ")));
        for system in systems {
            for at in 0..system.len().min(64) {
                let Some(priority) = system.get(at) else {
                    continue;
                };
                reached += 1;
                for mode in [Mode::Shrinkage, Mode::Extension] {
                    for table in [Table::Gsub, Table::Gpos] {
                        for change in [Change::Enable, Change::Disable] {
                            if let Some(list) = priority.mod_list(mode, table, change) {
                                for lookup in 0..list.len().min(64) {
                                    let _ = list.lookup(lookup);
                                }
                            }
                        }
                    }
                    if let Some(max) = priority.max(mode) {
                        for lookup in 0..max.len().min(64) {
                            if let Some(lookup) = max.lookup(lookup) {
                                let _ = (lookup.kind(), lookup.flags());
                                for sub in 0..lookup.len().min(64) {
                                    let _ = lookup.subtable(sub);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    reached
}

/// The `shape` fuzz target's seeds that carry a `JSTF`: two control bytes,
/// a glyph run whose length is the second byte's top five bits, and the
/// rest, read by the target as a face and as each table.
fn jstf_seeds() -> Vec<(String, Vec<u8>)> {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/shape");
    let mut seeds = Vec::new();
    for entry in std::fs::read_dir(&base).expect("the seed corpus is committed") {
        let path = entry.expect("a readable entry").path();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if name.starts_with("jstf-") {
            seeds.push((name, std::fs::read(&path).expect("a readable seed")));
        }
    }
    seeds.sort();
    seeds
}

/// Writes the `JSTF` seed of `fuzz/corpus/shape/`, so that the seed and the
/// table the tests above read cannot drift apart: the assembled table after
/// the target's two control bytes — roomy ceilings — and a run of four
/// glyphs, the first two the extender glyphs.
///
/// Run with `--ignored` when the table changes; the corpus is committed, and
/// a run that rewrites it is a diff to look at.
#[test]
#[ignore = "writes into fuzz/corpus/, which is committed"]
fn write_the_jstf_fuzz_seed() {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/shape");
    std::fs::write(base.join("jstf-every-structure"), jstf_seed()).expect("the seed is writable");
}

/// The seed's bytes.
fn jstf_seed() -> Vec<u8> {
    // Roomy limits, as `synthetic.rs`'s seeds choose them: nesting 3,
    // extensions 3, context 64, 500 000 operations, 65 536 glyphs.
    const KNOBS: u8 = 3 | (3 << 2) | (2 << 4) | (3 << 6);
    let glyphs: [u16; 4] = [0x01D3, 0x01D4, 0x22, 5];
    let mut out = vec![KNOBS, 3 | (4 << 3)];
    for glyph in glyphs {
        push16(&mut out, glyph);
    }
    out.extend(jstf(&assembled()));
    out
}

#[test]
fn every_jstf_fuzz_seed_shapes_without_panicking() {
    let seeds = jstf_seeds();
    assert_eq!(
        seeds
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>(),
        ["jstf-every-structure"],
        "the JSTF seeds changed"
    );
    for (name, bytes) in &seeds {
        let glyph_count = usize::from(bytes[1] >> 3);
        let glyphs: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .take(glyph_count)
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
            .collect();
        let face = &bytes[2 + glyph_count * 2..];
        // It reaches the table it was written for: every script and every
        // priority of it.
        assert!(
            walk(face) >= 6,
            "the seed {name} reaches the JSTF it carries"
        );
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
            let layouts = [
                tinker_pdf_font::Sfnt::parse(face).map(|sfnt| Layout::parse(&sfnt)),
                Some(Layout::from_tables(Some(face), Some(face), Some(face)).with_jstf(Some(face))),
            ];
            for layout in layouts.into_iter().flatten() {
                if let Some(jstf) = layout.jstf() {
                    let _ = walk_table(jstf);
                }
                let run = || {
                    let mut buffer = Buffer::from_glyphs(&glyphs);
                    let mut warnings = Vec::new();
                    if let Some(gsub) = layout.gsub() {
                        let lookups =
                            gsub.lookups_for(Tag::new(b"arab"), None, &[Tag::new(b"liga")]);
                        warnings.extend(layout.substitute(&mut buffer, &lookups, limits));
                    }
                    if let Some(gpos) = layout.gpos() {
                        let lookups =
                            gpos.lookups_for(Tag::new(b"arab"), None, &[Tag::new(b"kern")]);
                        warnings.extend(layout.position(
                            &mut buffer,
                            &lookups,
                            limits,
                            MarkWidths::ZeroByGdef,
                        ));
                    }
                    (buffer.glyphs().to_vec(), warnings)
                };
                assert!(run() == run(), "{name}: shaping is not deterministic");
            }
        }
    }
    // The committed seed is the one the writer above writes.
    assert_eq!(
        seeds.first().map(|(_, bytes)| bytes.clone()),
        Some(jstf_seed()),
        "the committed JSTF seed is not the writer's: run write_the_jstf_fuzz_seed"
    );
}

/// `text` shaped as one run through `face` and justified by `width` font
/// units, with `limits` where they are given: the run as shaped, and the
/// call's answer.
fn justify_with(
    face: &[u8],
    text: &str,
    width: i32,
    limits: Option<Limits>,
) -> (ShapedRun, Justified) {
    let sfnt = Sfnt::parse(face).expect("a face built here is a valid sfnt");
    let shaper = match limits {
        Some(limits) => Shaper::new(&sfnt).with_limits(limits),
        None => Shaper::new(&sfnt),
    };
    let paragraph = Paragraph::new(text, BaseDirection::Auto);
    let runs = itemize(text, &paragraph);
    assert_eq!(runs.len(), 1, "{text:?} is one run");
    let shaped = shaper.shape(text, &runs[0]);
    let justified = shaper.justify(text, &runs[0], &shaped, width);
    (shaped, justified)
}

/// [`justify_with`] under the shaper's own limits.
fn justify(face: &[u8], text: &str, width: i32) -> (ShapedRun, Justified) {
    justify_with(face, text, width, None)
}

/// A run's glyph ids.
fn glyph_ids(run: &ShapedRun) -> Vec<u16> {
    run.glyphs().iter().map(|glyph| glyph.glyph).collect()
}

/// A run's advances.
fn advances_of(run: &ShapedRun) -> Vec<i32> {
    run.glyphs().iter().map(|glyph| glyph.x_advance).collect()
}

/// What "office office" shapes to with no priority: `o`, the ligature, `c`
/// kerned before `e`, and the same again after the space.
fn office_office() -> (Vec<u16>, i32) {
    let word = [O, FFI, C, E];
    let glyphs: Vec<u16> = word.iter().chain(&[SPACE]).chain(&word).copied().collect();
    let advance = |glyph: u16| i32::from(ADVANCES[usize::from(glyph)]);
    let total = glyphs.iter().map(|glyph| advance(*glyph)).sum::<i32>() + 2 * KERN;
    (glyphs, total)
}

/// **A priority extends a run by enabling its lookups**: the priority's
/// extension-enable lists put `GSUB`'s wide `o` and `GPOS`'s widened space,
/// which no feature of the plan reaches, into the run re-shaped from its
/// text, and its gain is what the two add. A width that gain passes takes
/// nothing; and an enabled lookup the plan already runs changes nothing.
#[test]
fn a_priority_extends_a_run_by_enabling_its_lookups() {
    let face = justified_face(Some(latin_jstf(vec![PrioritySpec {
        extension: [Some(vec![1]), None, Some(vec![1]), None],
        ..PrioritySpec::default()
    }])));
    let (plain, total) = office_office();
    let (shaped, justified) = justify(&face, "office office", 1_000);
    assert_eq!(glyph_ids(&shaped), plain, "the run as shaped");
    assert_eq!(shaped.advance(), total);

    // Two wide `o`s and a space 100 wider: 2 × 100 + 100.
    let wide: Vec<u16> = plain
        .iter()
        .map(|glyph| if *glyph == O { O_WIDE } else { *glyph })
        .collect();
    assert_eq!(glyph_ids(justified.run()), wide);
    assert_eq!(justified.taken(), 300);
    assert_eq!(justified.priority(), Some(0));
    assert_eq!(justified.run().advance(), total + 300);
    let space = justified
        .run()
        .glyphs()
        .iter()
        .find(|glyph| glyph.glyph == SPACE)
        .expect("the space");
    assert_eq!(space.x_advance, 350);
    // The clusters are the text's, the ligature's its first letter's.
    let clusters: Vec<u32> = justified.run().glyphs().iter().map(|g| g.cluster).collect();
    assert_eq!(clusters, [0, 1, 4, 5, 6, 7, 8, 11, 12]);

    // A width the priority's lookups alone pass takes nothing.
    let (_, short) = justify(&face, "office office", 299);
    assert_eq!(short.taken(), 0);
    assert_eq!(short.priority(), None);
    assert_eq!(glyph_ids(short.run()), plain);
    assert_eq!(short.run().advance(), total);

    // Enabling the kerning the plan already runs changes nothing.
    let already = justified_face(Some(latin_jstf(vec![PrioritySpec {
        extension: [None, None, Some(vec![0]), None],
        ..PrioritySpec::default()
    }])));
    let (_, same) = justify(&already, "office office", 1_000);
    assert_eq!(same.taken(), 0);
    assert_eq!(glyph_ids(same.run()), plain);
    assert_eq!(advances_of(same.run()), advances_of(&shaped));
}

/// **Justification stops at the first priority that fits**: three
/// priorities — the ligature disabled (150 a word), the kerning disabled
/// (40 a word) and the space widened (100) — each re-shaping the run alone,
/// none adding to another; the first whose gain meets the width is taken and
/// the search ends there, a priority whose gain passes the width is passed
/// over, and with none that meets it the one that took the most. Shrinkage is
/// the same over the shrinkage lists for a negative width; and a language
/// system of more priorities than the ceiling tries the ceiling's worth and
/// says so.
#[test]
fn justification_stops_at_the_first_priority_that_fits() {
    let ligature = PrioritySpec {
        extension: [None, Some(vec![0]), None, None],
        // Shrinking, it narrows the space by 100.
        shrinkage: [None, None, Some(vec![3]), None],
        ..PrioritySpec::default()
    };
    let kerning = PrioritySpec {
        extension: [None, None, None, Some(vec![0])],
        ..PrioritySpec::default()
    };
    let space = PrioritySpec {
        extension: [None, None, Some(vec![1]), None],
        ..PrioritySpec::default()
    };
    let face = justified_face(Some(latin_jstf(vec![ligature, kerning, space.clone()])));
    let (plain, total) = office_office();
    let unligated: Vec<u16> = [O, F, F, I, C, E, SPACE, O, F, F, I, C, E].to_vec();

    // The first priority meets 300 exactly: both words unligated.
    let (_, met) = justify(&face, "office office", 300);
    assert_eq!(met.priority(), Some(0));
    assert_eq!(met.taken(), 300);
    assert_eq!(glyph_ids(met.run()), unligated);
    assert_eq!(met.run().advance(), total + 300);

    // The first passes 100; the second takes 80 and does not meet it; the
    // third meets it.
    let (_, third) = justify(&face, "office office", 100);
    assert_eq!(third.priority(), Some(2));
    assert_eq!(third.taken(), 100);
    assert_eq!(glyph_ids(third.run()), plain);

    // At 90 the first and the third pass it, and the second's 80 is the most
    // any took.
    let (_, most) = justify(&face, "office office", 90);
    assert_eq!(most.priority(), Some(1));
    assert_eq!(most.taken(), 80);
    assert_eq!(most.run().advance(), total + 80);
    let kerned: Vec<i32> = most
        .run()
        .glyphs()
        .iter()
        .filter(|glyph| glyph.glyph == C)
        .map(|glyph| glyph.x_advance)
        .collect();
    assert_eq!(kerned, [450, 450], "the kerning is off in both words");

    // None meets 1 000: the one that took the most, the first's 300.
    let (_, none) = justify(&face, "office office", 1_000);
    assert_eq!(none.priority(), Some(0));
    assert_eq!(none.taken(), 300);

    // A tie goes to the earlier: two priorities that both widen the space.
    let tied = justified_face(Some(latin_jstf(vec![space.clone(), space.clone()])));
    let (_, earlier) = justify(&tied, "office office", 500);
    assert_eq!((earlier.priority(), earlier.taken()), (Some(0), 100));

    // Shrinking by the shrinkage lists: -100 is the first priority's space.
    let (_, shrunk) = justify(&face, "office office", -100);
    assert_eq!(shrunk.priority(), Some(0));
    assert_eq!(shrunk.taken(), -100);
    assert_eq!(glyph_ids(shrunk.run()), plain);
    assert_eq!(shrunk.run().advance(), total - 100);
    // -50 is passed by it, and nothing else shrinks.
    let (_, kept) = justify(&face, "office office", -50);
    assert_eq!((kept.priority(), kept.taken()), (None, 0));
    assert_eq!(kept.run().advance(), total);

    // Sixty-five priorities, only the last of which suggests anything: the
    // ceiling of sixty-four leaves it untried, and says so once.
    let mut many = vec![PrioritySpec::default(); 64];
    many.push(space);
    let crowded = justified_face(Some(latin_jstf(many)));
    let (_, ceiling) = justify(&crowded, "office office", 100);
    assert_eq!((ceiling.priority(), ceiling.taken()), (None, 0));
    let named = ceiling
        .run()
        .warnings()
        .iter()
        .filter(|warning| **warning == Warning::JstfPriorityBudgetExceeded)
        .count();
    assert_eq!(named, 1);
    let wider = Limits {
        max_jstf_priorities: 65,
        ..Limits::DEFAULT
    };
    let (_, reached) = justify_with(&crowded, "office office", 100, Some(wider));
    assert_eq!((reached.priority(), reached.taken()), (Some(64), 100));
    assert!(!reached
        .run()
        .warnings()
        .contains(&Warning::JstfPriorityBudgetExceeded));
}

/// **A `JstfMax` lookup bounds the extension**: a priority whose `JstfMax`
/// widens the space by up to 360 and each `o` by up to 200 takes all 760 of
/// it where the width is more, the run then 760 short of the width, and
/// where the width is less, each glyph's adjustment scaled to it, rounded
/// toward zero and the unit the rounding lost given to the first adjusted
/// glyph. The acute on the first `o` stays on it as the `o` widens. A
/// contextual lookup in the `JstfMax`, which the chapter excludes, is not
/// run and is named.
#[test]
fn a_jstf_max_lookup_bounds_the_extension() {
    let face = justified_face(Some(latin_jstf(vec![PrioritySpec {
        extension_max: Some(vec![
            single_pos_lookup(SPACE, 360),
            empty_lookup(7),
            single_pos_lookup(O, 200),
        ]),
        ..PrioritySpec::default()
    }])));
    let text = "o\u{301} o";
    let (shaped, whole) = justify(&face, text, 1_000);
    assert_eq!(glyph_ids(&shaped), [O, ACUTE, SPACE, O]);
    assert_eq!(advances_of(&shaped), [500, 0, 250, 500]);
    // Bounded: 360 + 2 × 200 of the 1 000 asked for.
    assert_eq!(whole.taken(), 760);
    assert_eq!(whole.priority(), Some(0));
    assert_eq!(advances_of(whole.run()), [700, 0, 610, 700]);
    assert!(whole
        .run()
        .warnings()
        .contains(&Warning::JstfMaxLookupNotRun {
            priority: 0,
            lookup: 1,
        }));

    // The acute is drawn where the base's anchor is, 250 into the `o`,
    // however wide the `o` has become: its pen is past the `o`, and its
    // offset takes the `o`'s advance back.
    let acute_at = |run: &ShapedRun| {
        let glyphs = run.glyphs();
        glyphs[0].x_advance + glyphs[1].x_offset
    };
    assert_eq!(acute_at(&shaped), 250);
    assert_eq!(acute_at(whole.run()), 250);

    // 380 of 760 is half of each adjustment, exactly.
    let (_, half) = justify(&face, text, 380);
    assert_eq!(half.taken(), 380);
    assert_eq!(advances_of(half.run()), [600, 0, 430, 600]);
    assert_eq!(acute_at(half.run()), 250);

    // 301 of 760: 200 × 301 / 760 is 79 and 360 × 301 / 760 is 142, which
    // sum to 300, and the unit lost goes to the first adjusted glyph.
    let (_, scaled) = justify(&face, text, 301);
    assert_eq!(scaled.taken(), 301);
    assert_eq!(advances_of(scaled.run()), [580, 0, 392, 579]);
    assert_eq!(scaled.run().advance(), shaped.advance() + 301);
}

/// **A face without `JSTF` returns the run unchanged**, glyph for glyph and
/// warning for warning, taking nothing — and so does one whose `JSTF` has no
/// record for the run's script, one whose only priority suggests nothing,
/// and a width of zero.
#[test]
fn a_face_without_jstf_returns_the_run_unchanged() {
    let without = justified_face(None);
    let arabic_only = justified_face(Some(jstf(&[ScriptSpec {
        tag: *b"arab",
        extenders: None,
        default: Some(vec![PrioritySpec {
            extension: [None, None, Some(vec![1]), None],
            ..PrioritySpec::default()
        }]),
        languages: Vec::new(),
    }])));
    let silent = justified_face(Some(latin_jstf(vec![PrioritySpec::default()])));
    let widening = justified_face(Some(latin_jstf(vec![PrioritySpec {
        extension: [None, None, Some(vec![1]), None],
        ..PrioritySpec::default()
    }])));
    for (face, width, what) in [
        (&without, 500, "no JSTF"),
        (&arabic_only, 500, "no record for latn"),
        (&silent, 500, "a priority suggesting nothing"),
        (&widening, 0, "a width of zero"),
    ] {
        let (shaped, justified) = justify(face, "office office", width);
        assert_eq!(justified.taken(), 0, "{what}");
        assert_eq!(justified.priority(), None, "{what}");
        assert_eq!(justified.run().glyphs(), shaped.glyphs(), "{what}");
        assert_eq!(justified.run().warnings(), shaped.warnings(), "{what}");
        assert_eq!(justified.run().text(), shaped.text(), "{what}");
    }
}

// --- kashida (FT-07e.4) -------------------------------------------------------

/// `text` shaped as one run through the Arabic face `carries` describes and
/// justified by `width` font units.
fn arabic(carries: &ArabicFace, text: &str, width: i32) -> (ShapedRun, Justified) {
    justify(&arabic_face(carries), text, width)
}

/// `glyphs` with `count` tatweels put in before position `at`.
fn with_tatweels(glyphs: &[u16], at: usize, count: usize) -> Vec<u16> {
    let mut out = glyphs.to_vec();
    out.splice(at..at, std::iter::repeat_n(TATWEEL, count));
    out
}

/// Where each glyph of a right-to-left run is drawn, by its place in the
/// run's logical order: the run drawn from its last glyph, each at the pen
/// plus its offset.
fn drawn_at(run: &ShapedRun) -> Vec<i32> {
    let glyphs = run.glyphs();
    let mut at = vec![0; glyphs.len()];
    let mut pen = 0;
    for index in (0..glyphs.len()).rev() {
        at[index] = pen + glyphs[index].x_offset;
        pen += glyphs[index].x_advance;
    }
    at
}

/// **Kashidas fill the width at the ranked opportunities**: one elongation a
/// word at its best join, the words in their best joins' order — a word of
/// four letters before one of three, of two words alike the one nearest the
/// run's end, and Beh's skeleton before tah, which the rules approve, before
/// every other — each word taking tatweels up to an em before the next is
/// elongated, and the width never passed. A face whose `JSTF` lists extender
/// glyphs takes the longest that fits first.
#[test]
fn kashidas_fill_the_width_at_the_ranked_opportunities() {
    let plain = ArabicFace::default();
    // سلام كتب: the four-letter word's best join is lam–alef, after its
    // second letter, and the three-letter word's teh–beh.
    let text = "\u{0633}\u{0644}\u{0627}\u{0645} \u{0643}\u{062A}\u{0628}";
    let letters = [SEEN, LAM, ALEF, MEEM, ARABIC_SPACE, KAF, TEH, BEH];
    for (width, first, second, taken) in [
        (600, 3, 0, 600),
        // An em of tatweel in the first word, which is then full, and the
        // rest in the second.
        (1_400, 5, 2, 1_400),
        // A second tatweel in the second word would pass 1 300.
        (1_300, 5, 1, 1_200),
    ] {
        let (shaped, justified) = arabic(&plain, text, width);
        assert_eq!(glyph_ids(&shaped), letters, "the run as shaped");
        let expected = with_tatweels(&with_tatweels(&letters, 7, second), 2, first);
        assert_eq!(glyph_ids(justified.run()), expected, "at {width}");
        assert_eq!(justified.taken(), taken, "at {width}");
        assert_eq!(justified.inserted(), first + second, "at {width}");
        assert_eq!(justified.priority(), None, "the face has no JSTF");
        assert_eq!(
            justified.run().advance(),
            shaped.advance() + taken,
            "at {width}"
        );
    }

    // سلام سلام: of two words alike, the one nearest the run's end.
    let twice = "\u{0633}\u{0644}\u{0627}\u{0645} \u{0633}\u{0644}\u{0627}\u{0645}";
    let (shaped, justified) = arabic(&plain, twice, 400);
    assert_eq!(
        glyph_ids(justified.run()),
        with_tatweels(&glyph_ids(&shaped), 7, 2)
    );

    // تطبيق سلام: teh before tah is approved, and comes first wherever its
    // word is.
    let approved = "\u{062A}\u{0637}\u{0628}\u{064A}\u{0642} \u{0633}\u{0644}\u{0627}\u{0645}";
    let (shaped, justified) = arabic(&plain, approved, 200);
    assert_eq!(
        glyph_ids(justified.run()),
        with_tatweels(&glyph_ids(&shaped), 1, 1)
    );

    // A `JSTF` listing two extenders, the short one first: the long one while
    // it fits the em, then the short one.
    let listed = ArabicFace {
        jstf: Some(arabic_extenders(vec![SHORT_EXTENDER, LONG_EXTENDER])),
        ..ArabicFace::default()
    };
    let word = "\u{0633}\u{0644}\u{0627}\u{0645}";
    let (_, extended) = arabic(&listed, word, 1_000);
    assert_eq!(
        glyph_ids(extended.run()),
        [
            SEEN,
            LAM,
            LONG_EXTENDER,
            LONG_EXTENDER,
            LONG_EXTENDER,
            SHORT_EXTENDER,
            ALEF,
            MEEM
        ]
    );
    assert_eq!(extended.taken(), 3 * LONG_ADVANCE + SHORT_ADVANCE);
}

/// **An inserted kashida carries its letter's cluster**: each tatweel after
/// lam carries lam's cluster, takes its advance and no offset and is marked
/// inserted, the letters keeping theirs; after a letter written with a mark,
/// the tatweels go after the mark, carry the mark's cluster — the cluster of
/// the glyph before them, so the run's clusters stay in logical order and
/// that glyph takes the text they stand for — and the mark stays where it
/// was drawn on its letter.
#[test]
fn an_inserted_kashida_carries_its_letters_cluster() {
    let plain = ArabicFace::default();
    let (shaped, justified) = arabic(&plain, "\u{0633}\u{0644}\u{0627}\u{0645}", 400);
    let glyphs = justified.run().glyphs();
    assert_eq!(glyphs.len(), shaped.glyphs().len() + 2);
    for inserted in &glyphs[2..4] {
        assert_eq!(inserted.glyph, TATWEEL);
        assert_eq!(inserted.cluster, 2, "lam's cluster");
        assert!(inserted.inserted);
        assert_eq!(inserted.x_advance, TATWEEL_ADVANCE);
        assert_eq!(
            (inserted.x_offset, inserted.y_offset, inserted.y_advance),
            (0, 0, 0)
        );
    }
    let kept: Vec<_> = [0usize, 1, 4, 5].iter().map(|at| glyphs[*at]).collect();
    assert_eq!(kept, shaped.glyphs(), "the letters as they were shaped");

    // سلَام: the fatha on lam.
    let pointed = "\u{0633}\u{0644}\u{064E}\u{0627}\u{0645}";
    let (shaped, justified) = arabic(&plain, pointed, 400);
    assert_eq!(glyph_ids(&shaped), [SEEN, LAM, FATHA, ALEF, MEEM]);
    let glyphs = justified.run().glyphs();
    assert_eq!(
        glyph_ids(justified.run()),
        [SEEN, LAM, FATHA, TATWEEL, TATWEEL, ALEF, MEEM]
    );
    let clusters: Vec<u32> = glyphs.iter().map(|glyph| glyph.cluster).collect();
    assert_eq!(clusters, [0, 2, 4, 4, 4, 6, 8]);
    assert!(glyphs[3].inserted && glyphs[4].inserted && !glyphs[2].inserted);
    // Drawn from the right: the fatha keeps its place over lam.
    let mark_on_lam = |run: &ShapedRun, mark: usize| {
        let at = drawn_at(run);
        at[mark] - at[1]
    };
    assert_eq!(mark_on_lam(justified.run(), 2), mark_on_lam(&shaped, 2));
}

/// **A word with no opportunity is left to the spaces**: a word of two
/// letters, one whose letters join nothing forward, a join the rules
/// prohibit — Beh's skeleton before kaf — a join a ligature makes one glyph
/// of, and joins a cursive attachment makes, take no kashida, and what the
/// call does not take is the line's to spread over its spaces.
#[test]
fn a_word_with_no_opportunity_is_left_to_the_spaces() {
    let plain = ArabicFace::default();
    // في دار: two letters, and three that join nothing forward.
    let (shaped, nothing) = arabic(&plain, "\u{0641}\u{064A} \u{062F}\u{0627}\u{0631}", 500);
    assert_eq!((nothing.taken(), nothing.inserted()), (0, 0));
    assert_eq!(nothing.run().glyphs(), shaped.glyphs());

    // تبكم: beh before kaf is never elongated, which leaves teh–beh and
    // kaf–meem alike, and the earlier is taken.
    let (shaped, prohibited) = arabic(&plain, "\u{062A}\u{0628}\u{0643}\u{0645}", 200);
    assert_eq!(
        glyph_ids(prohibited.run()),
        with_tatweels(&glyph_ids(&shaped), 1, 1)
    );

    // سلام with lam and alef one glyph: seen–lam is what is left.
    let ligating = ArabicFace {
        ligature: true,
        ..ArabicFace::default()
    };
    let (shaped, ligated) = arabic(&ligating, "\u{0633}\u{0644}\u{0627}\u{0645}", 200);
    assert_eq!(glyph_ids(&shaped), [SEEN, LAM_ALEF, MEEM]);
    assert_eq!(glyph_ids(ligated.run()), [SEEN, TATWEEL, LAM_ALEF, MEEM]);

    // Every letter joined by `curs`: no join is elongated.
    let cursive = ArabicFace {
        cursive: true,
        ..ArabicFace::default()
    };
    let (shaped, joined) = arabic(&cursive, "\u{0633}\u{0644}\u{0627}\u{0645}", 200);
    assert_eq!((joined.taken(), joined.inserted()), (0, 0));
    assert_eq!(joined.run().glyphs(), shaped.glyphs());
}

/// **A kashida past the glyph ceiling is refused and named**: under a
/// ceiling of six glyphs a run of four takes two tatweels, and the third is
/// not inserted, nor any after it, the warning naming the extender and the
/// cluster it would have carried, once.
#[test]
fn a_kashida_past_the_glyph_ceiling_is_refused_and_named() {
    let face = arabic_face(&ArabicFace::default());
    let word = "\u{0633}\u{0644}\u{0627}\u{0645}";
    let ceiling = Limits {
        max_glyphs: 6,
        ..Limits::DEFAULT
    };
    let (shaped, capped) = justify_with(&face, word, 1_000, Some(ceiling));
    assert_eq!(
        glyph_ids(capped.run()),
        with_tatweels(&glyph_ids(&shaped), 2, 2)
    );
    assert_eq!((capped.taken(), capped.inserted()), (400, 2));
    let refused = Warning::KashidaBudgetExceeded {
        glyph: TATWEEL,
        cluster: 2,
    };
    let named = capped
        .run()
        .warnings()
        .iter()
        .filter(|warning| **warning == refused)
        .count();
    assert_eq!(named, 1);
    // Under the shaper's own ceiling the em is the bound.
    let (_, whole) = justify(&face, word, 1_000);
    assert_eq!((whole.taken(), whole.inserted()), (1_000, 5));
    assert!(!whole.run().warnings().contains(&refused));
}

/// `text` shaped as one run through `face` and justified by `width` font
/// units within the byte range `within` of it: the run as shaped, and the
/// call's answer.
fn justify_in(
    face: &[u8],
    text: &str,
    width: i32,
    within: std::ops::Range<usize>,
) -> (ShapedRun, Justified) {
    let sfnt = Sfnt::parse(face).expect("a face built here is a valid sfnt");
    let shaper = Shaper::new(&sfnt);
    let paragraph = Paragraph::new(text, BaseDirection::Auto);
    let runs = itemize(text, &paragraph);
    assert_eq!(runs.len(), 1, "{text:?} is one run");
    let shaped = shaper.shape(text, &runs[0]);
    let justified = shaper.justify_within(text, &runs[0], &shaped, width, within);
    (shaped, justified)
}

/// **A run justified within part of its text leaves the rest as shaped**:
/// a run shaped with a context either side that another run draws gains
/// only in its own glyphs. Kashida elongates a word of the range and not the
/// word nearest the run's end outside it, and takes no more than that word's
/// em; a `JstfMax` lookup widens the glyphs in the range and moves no other;
/// and a range that covers the run is the call without one.
#[test]
fn a_run_justified_within_part_of_its_text_leaves_the_rest_as_shaped() {
    let face = arabic_face(&ArabicFace::default());
    // سلام سلام, within the first word: its lam–alef join, not the second's.
    let twice = "\u{0633}\u{0644}\u{0627}\u{0645} \u{0633}\u{0644}\u{0627}\u{0645}";
    let first = 0..8;
    let (shaped, own) = justify_in(&face, twice, 400, first.clone());
    assert_eq!(
        glyph_ids(own.run()),
        with_tatweels(&glyph_ids(&shaped), 2, 2)
    );
    assert_eq!((own.taken(), own.inserted()), (400, 2));
    // An em of the range's one word, where the whole run would fill two.
    let (_, capped) = justify_in(&face, twice, 1_400, first);
    assert_eq!((capped.taken(), capped.inserted()), (1_000, 5));
    assert_eq!(
        glyph_ids(capped.run()),
        with_tatweels(&glyph_ids(&shaped), 2, 5)
    );
    let (_, whole) = justify(&face, twice, 1_400);
    assert_eq!(whole.taken(), 1_400);
    let (_, covering) = justify_in(&face, twice, 1_400, 0..twice.len());
    assert_eq!(glyph_ids(covering.run()), glyph_ids(whole.run()));
    assert_eq!(covering.taken(), whole.taken());

    // A space widened by up to 360 and an `o` by up to 200: within the first
    // `o`, only it widens; within the `o` and the space, both.
    let latin = justified_face(Some(latin_jstf(vec![PrioritySpec {
        extension_max: Some(vec![
            single_pos_lookup(SPACE, 360),
            single_pos_lookup(O, 200),
        ]),
        ..PrioritySpec::default()
    }])));
    let (shaped, letter) = justify_in(&latin, "o o", 1_000, 0..1);
    assert_eq!(advances_of(&shaped), [500, 250, 500]);
    assert_eq!(letter.taken(), 200);
    assert_eq!(advances_of(letter.run()), [700, 250, 500]);
    let (_, spaced) = justify_in(&latin, "o o", 1_000, 0..2);
    assert_eq!(spaced.taken(), 560);
    assert_eq!(advances_of(spaced.run()), [700, 610, 500]);
    // Scaled to what is left, the glyphs outside still as shaped: 280 of
    // 560 is half of each.
    let (_, half) = justify_in(&latin, "o o", 280, 0..2);
    assert_eq!(half.taken(), 280);
    assert_eq!(advances_of(half.run()), [600, 430, 500]);
}
