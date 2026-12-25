//! The Graphite face assembler the Graphite tests share: `graphite.rs`,
//! which holds the readers and the passes to the descriptions written here,
//! and `fingerprints.rs`, which hashes runs shaped through such faces on
//! every target (`docs/design/shaping.md`, *Graphite shaping*).
//!
//! A face is described by what it carries and written byte by byte
//! ([`Face`]); a `Silf` is written from descriptions as tests state them —
//! each pass its ranges, states, transitions and rules ([`PassSpec`]),
//! compiled from rules ([`compile`]) — and a `Glat` and `Gloc` from each
//! glyph's attribute map ([`glat_and_gloc`]). Every face is written here, so
//! the `wasm32-wasip1` run, which has no filesystem, builds the same faces
//! as every other target.

#![allow(
    dead_code,
    reason = "shared by two test binaries; each uses a different subset"
)]

use std::collections::{BTreeMap, VecDeque};

use tinker_pdf_shape::graphite::{GlatVersion, Octabox};
use tinker_pdf_shape::ShapedGlyph;

pub fn u16s(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

/// A face described by what it carries; [`Face::build`] writes the sfnt.
#[derive(Clone, Debug, Default)]
pub struct Face {
    /// Units per em.
    pub em: u16,
    /// Each glyph's horizontal advance, glyph 0 being `.notdef`.
    pub advances: Vec<u16>,
    /// Each character's glyph.
    pub cmap: Vec<(char, u16)>,
    /// Every further table, by its tag.
    pub tables: Vec<([u8; 4], Vec<u8>)>,
}

impl Face {
    /// A face of `glyphs` glyphs at 1000 units per em, glyph `n` `500 + n`
    /// units wide so that every advance says which glyph it is, mapping
    /// `cmap`, with no other table.
    pub fn new(glyphs: u16, cmap: &[(char, u16)]) -> Face {
        Face {
            em: 1000,
            advances: (0..glyphs).map(|glyph| 500 + glyph).collect(),
            cmap: cmap.to_vec(),
            tables: Vec::new(),
        }
    }

    /// The same face with `table` added, or put in place of one of its tag.
    pub fn with(mut self, tag: &[u8; 4], table: Vec<u8>) -> Face {
        self.tables.retain(|(t, _)| t != tag);
        self.tables.push((*tag, table));
        self
    }

    /// The same face without the table of `tag`.
    pub fn without(mut self, tag: &[u8; 4]) -> Face {
        self.tables.retain(|(t, _)| t != tag);
        self
    }

    pub fn glyph(&self, c: char) -> u16 {
        self.cmap
            .iter()
            .find(|(of, _)| *of == c)
            .map(|(_, glyph)| *glyph)
            .expect("a character the face maps")
    }

    /// The glyph as a face with no layout tables gives it: its `hmtx`
    /// advance and nothing else.
    pub fn plain(&self, glyph: u16, cluster: u32) -> ShapedGlyph {
        ShapedGlyph {
            glyph,
            cluster,
            x_advance: i32::from(self.advances[usize::from(glyph)]),
            ..ShapedGlyph::default()
        }
    }

    pub fn build(&self) -> Vec<u8> {
        let glyphs = u16::try_from(self.advances.len()).expect("a small face");
        let mut tables: Vec<([u8; 4], Vec<u8>)> = Vec::new();

        let mut head = vec![0u8; 54];
        head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
        head[18..20].copy_from_slice(&self.em.to_be_bytes());
        tables.push((*b"head", head));

        let mut hhea = vec![0u8; 36];
        hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        hhea[34..36].copy_from_slice(&glyphs.to_be_bytes());
        tables.push((*b"hhea", hhea));
        let hmtx: Vec<u8> = self
            .advances
            .iter()
            .flat_map(|advance| [advance.to_be_bytes(), 0u16.to_be_bytes()].concat())
            .collect();
        tables.push((*b"hmtx", hmtx));

        let mut maxp = vec![0u8; 6];
        maxp[0..4].copy_from_slice(&0x0000_5000u32.to_be_bytes());
        maxp[4..6].copy_from_slice(&glyphs.to_be_bytes());
        tables.push((*b"maxp", maxp));

        let mut sorted = self.cmap.clone();
        sorted.sort_unstable();
        let groups = u32::try_from(sorted.len()).expect("a small cmap");
        let mut sub = u16s(&[12, 0]);
        sub.extend((16 + groups * 12).to_be_bytes());
        sub.extend(0u32.to_be_bytes());
        sub.extend(groups.to_be_bytes());
        for (c, glyph) in &sorted {
            sub.extend(u32::from(*c).to_be_bytes());
            sub.extend(u32::from(*c).to_be_bytes());
            sub.extend(u32::from(*glyph).to_be_bytes());
        }
        let mut cmap = u16s(&[0, 1, 3, 10]);
        cmap.extend(12u32.to_be_bytes());
        cmap.extend(sub);
        tables.push((*b"cmap", cmap));

        tables.extend(self.tables.iter().cloned());
        tables.sort_by_key(|(tag, _)| *tag);
        directory(&tables)
    }
}

/// An sfnt table directory of `tables`, in the order given, each table
/// padded to four bytes as the format asks.
pub fn directory(tables: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend(0x0001_0000u32.to_be_bytes());
    out.extend(u16s(&[
        u16::try_from(tables.len()).expect("a small directory"),
        0,
        0,
        0,
    ]));
    let mut offset = 12 + tables.len() * 16;
    let mut body = Vec::new();
    for (tag, table) in tables {
        out.extend_from_slice(tag);
        out.extend(0u32.to_be_bytes());
        out.extend(u32::try_from(offset).expect("a small face").to_be_bytes());
        out.extend(
            u32::try_from(table.len())
                .expect("a small table")
                .to_be_bytes(),
        );
        body.extend_from_slice(table);
        while body.len() % 4 != 0 {
            body.push(0);
        }
        offset = 12 + tables.len() * 16 + body.len();
    }
    out.extend(body);
    out
}

/// `Silf` 4.0: its version, a compiler version, and no descriptions.
pub fn empty_silf() -> Vec<u8> {
    let mut out = 0x0004_0000u32.to_be_bytes().to_vec();
    out.extend(0x0004_0002u32.to_be_bytes());
    out.extend(u16s(&[0, 0]));
    out
}

/// The four Graphite tables beside `Silf`: a `Glat` and a `Gloc` of no
/// attributes for `glyphs` glyphs, a `Feat` of no features and a `Sill` of
/// no languages.
pub fn graphite_companions(glyphs: u16) -> Vec<([u8; 4], Vec<u8>)> {
    let glat = 0x0001_0000u32.to_be_bytes().to_vec();
    let mut gloc = 0x0001_0000u32.to_be_bytes().to_vec();
    gloc.extend(u16s(&[0, 0]));
    gloc.extend(u16s(&vec![4; usize::from(glyphs) + 1]));
    let mut feat = 0x0002_0000u32.to_be_bytes().to_vec();
    feat.extend(u16s(&[0, 0, 0, 0]));
    let mut sill = 0x0001_0000u32.to_be_bytes().to_vec();
    sill.extend(u16s(&[0, 0, 0, 0]));
    sill.extend(*b"\0\0\0\0");
    sill.extend(u16s(&[0, 20]));
    vec![
        (*b"Glat", glat),
        (*b"Gloc", gloc),
        (*b"Feat", feat),
        (*b"Sill", sill),
    ]
}

/// The Graphite face's `f`.
pub const GF: u16 = 1;

/// Its `i`.
pub const GI: u16 = 2;

/// Its `x`.
pub const GX: u16 = 3;

/// Its `fi`.
pub const GFI: u16 = 4;

/// Its Greek alpha.
pub const GALPHA: u16 = 5;

/// Its Greek beta.
pub const GBETA: u16 = 6;

/// A Latin face with an `f`, an `i`, an `x`, an `fi` and a Greek alpha and
/// beta, carrying a Graphite description of no subtables and no OpenType
/// Layout table.
pub fn graphite_face() -> Face {
    let mut face = Face::new(
        7,
        &[('f', GF), ('i', GI), ('x', GX), ('α', GALPHA), ('β', GBETA)],
    )
    .with(b"Silf", empty_silf());
    for (tag, table) in graphite_companions(7) {
        face = face.with(&tag, table);
    }
    face
}

/// The `x` the positioning pass shifts: 30 units along and 100 up.
pub const SHIFT: (i16, i16) = (30, 100);

/// FT-07d.2's face given passes: a `Silf` 4.0 description whose substitution
/// pass ligates `f i` into `fi` — `clsF clsI > clsFi:(1 2) _`, the second
/// slot deleted into the first — and makes an alpha a beta, and whose
/// positioning pass shifts `x` by [`SHIFT`].
pub fn passes_face() -> Face {
    graphite_face().with(b"Silf", silf_table(4, &[passes_description()]))
}

/// [`passes_face`]'s description.
pub fn passes_description() -> DescriptionSpec {
    let ligate = RuleSpec {
        pre: 0,
        slots: vec![vec![GF], vec![GI]],
        action: vec![0x1C, 0, 0x21, 2, 0, 1, 0x19, 0x20, 0x19, 0x31],
        ..RuleSpec::default()
    };
    let beta = put_rule(0, &[&[GALPHA]], 1);
    DescriptionSpec {
        class_map: class_map(&[vec![GFI], vec![GBETA]], &[], true),
        passes: vec![
            compile(&[ligate, beta], 7, 5, 0),
            compile(&[shift_rule(GX, SHIFT.0, SHIFT.1)], 7, 5, 0),
        ],
        order: [0, 1, 1, 255],
        ..DescriptionSpec::default()
    }
}

/// How a test writes its `Gloc`.
#[derive(Clone, Copy, Debug)]
pub struct Index {
    /// Offsets of four bytes rather than two.
    pub long: bool,
    /// The name array at the end, each attribute given `1000 + n`.
    pub names: bool,
}

/// The `Glat` and `Gloc` storing `glyphs`' maps in `version`, each block
/// opening with `octaboxes[glyph]` where the version carries octaboxes.
pub fn glat_and_gloc(
    version: GlatVersion,
    glyphs: &[BTreeMap<u16, i16>],
    octaboxes: &[Option<Octabox>],
    index: Index,
    count: u16,
) -> (Vec<u8>, Vec<u8>) {
    let mut glat: Vec<u8> = match version {
        GlatVersion::One => 0x0001_0000u32.to_be_bytes().to_vec(),
        GlatVersion::Two => 0x0002_0000u32.to_be_bytes().to_vec(),
        GlatVersion::Three { octaboxes } => {
            let mut out = 0x0003_0000u32.to_be_bytes().to_vec();
            out.extend(u32::from(octaboxes).to_be_bytes());
            out
        }
    };
    let mut offsets = vec![glat.len()];
    for (glyph, map) in glyphs.iter().enumerate() {
        if let (GlatVersion::Three { octaboxes: true }, Some(Some(octabox))) =
            (version, octaboxes.get(glyph))
        {
            glat.extend(octabox.cells.to_be_bytes());
            glat.extend(octabox.diagonals);
            for sub in &octabox.subboxes {
                glat.extend([sub.left, sub.right, sub.bottom, sub.top]);
                glat.extend(sub.diagonals);
            }
        }
        // Runs of consecutive numbers, in order.
        let mut runs: Vec<(u16, Vec<i16>)> = Vec::new();
        for (number, value) in map {
            match runs.last_mut() {
                Some((first, values))
                    if usize::from(*first) + values.len() == usize::from(*number) =>
                {
                    values.push(*value);
                }
                _ => runs.push((*number, vec![*value])),
            }
        }
        for (first, values) in runs {
            if version == GlatVersion::One {
                glat.push(u8::try_from(first).expect("a byte attribute number"));
                glat.push(u8::try_from(values.len()).expect("a byte count"));
            } else {
                glat.extend(first.to_be_bytes());
                glat.extend(u16::try_from(values.len()).expect("a count").to_be_bytes());
            }
            for value in values {
                glat.extend(value.to_be_bytes());
            }
        }
        offsets.push(glat.len());
    }
    let flags = u16::from(index.long) | (u16::from(index.names) << 1);
    let mut gloc = 0x0001_0000u32.to_be_bytes().to_vec();
    gloc.extend(u16s(&[flags, count]));
    for offset in offsets {
        if index.long {
            gloc.extend(u32::try_from(offset).expect("small").to_be_bytes());
        } else {
            gloc.extend(u16::try_from(offset).expect("small").to_be_bytes());
        }
    }
    if index.names {
        gloc.extend(u16s(&(0..count).map(|n| 1000 + n).collect::<Vec<u16>>()));
    }
    (glat, gloc)
}

/// `table` as GTF compression scheme 1 stores it: its version, the scheme
/// and size word, and an LZ4 block of literals alone holding the table.
pub fn lz4_literals(table: &[u8]) -> Vec<u8> {
    let size = u32::try_from(table.len()).expect("small");
    let mut out = table[0..4].to_vec();
    out.extend(((1u32 << 27) | size).to_be_bytes());
    out.extend(lz4_literal_token(table.len()));
    out.extend_from_slice(table);
    out
}

/// An LZ4 token for `literals` literals and no match, with the literal
/// count's continuation bytes after it.
pub fn lz4_literal_token(literals: usize) -> Vec<u8> {
    let mut out = Vec::new();
    if literals < 15 {
        out.push(u8::try_from(literals).expect("short") << 4);
    } else {
        out.push(0xF0);
        let mut left = literals - 15;
        while left >= 255 {
            out.push(255);
            left -= 255;
        }
        out.push(u8::try_from(left).expect("under 255"));
    }
    out
}

/// A pass as a test states it.
#[derive(Clone, Debug, Default)]
pub struct PassSpec {
    pub flags: u8,
    pub max_rule_loop: u8,
    pub max_rule_context: u8,
    pub max_backup: u8,
    /// `(first, last, column)`.
    pub ranges: Vec<(u16, u16, u16)>,
    pub columns: u16,
    pub rows: u16,
    pub transitional: u16,
    pub success: u16,
    /// Each success state's rules, from state `rows - success` on.
    pub rule_lists: Vec<Vec<u16>>,
    pub min_pre: u8,
    pub max_pre: u8,
    pub start_states: Vec<u16>,
    /// Each rule's sort key, pre-context, constraint and action.
    pub rules: Vec<(u16, u8, Vec<u8>, Vec<u8>)>,
    /// One row a transitional state, one entry a column.
    pub transitions: Vec<Vec<u16>>,
    pub pass_constraint: Vec<u8>,
    pub collision_threshold: u8,
}

/// The pass `spec` as a `Silf` of major version `major` stores it, its code
/// offsets counted from `base`, the pass's offset in its description.
pub fn pass_bytes(spec: &PassSpec, major: u32, base: usize) -> Vec<u8> {
    let rule_count = u16::try_from(spec.rules.len()).expect("a few rules");
    let mut fixed: Vec<u8> = vec![
        spec.flags,
        spec.max_rule_loop,
        spec.max_rule_context,
        spec.max_backup,
    ];
    fixed.extend(rule_count.to_be_bytes());
    // The offsets of the code are patched once the fixed part's length is
    // known; their places are remembered here.
    let code_slot = fixed.len();
    if major >= 2 {
        fixed.extend([0u8; 2 + 4]);
    }
    fixed.extend([0u8; 4 + 4 + 4]);
    fixed.extend(u16s(&[
        spec.rows,
        spec.transitional,
        spec.success,
        spec.columns,
        u16::try_from(spec.ranges.len()).expect("a few"),
        0,
        0,
        0,
    ]));
    for (first, last, column) in &spec.ranges {
        fixed.extend(u16s(&[*first, *last, *column]));
    }
    let mut offset = 0u16;
    let mut rule_map: Vec<u16> = Vec::new();
    fixed.extend(offset.to_be_bytes());
    for list in &spec.rule_lists {
        offset += u16::try_from(list.len()).expect("a few");
        fixed.extend(offset.to_be_bytes());
        rule_map.extend(list);
    }
    fixed.extend(u16s(&rule_map));
    fixed.extend([spec.min_pre, spec.max_pre]);
    fixed.extend(u16s(&spec.start_states));
    fixed.extend(u16s(
        &spec
            .rules
            .iter()
            .map(|(key, ..)| *key)
            .collect::<Vec<u16>>(),
    ));
    fixed.extend(spec.rules.iter().map(|(_, pre, ..)| *pre));
    if major >= 2 {
        fixed.push(spec.collision_threshold);
        fixed.extend(
            u16::try_from(spec.pass_constraint.len())
                .expect("short")
                .to_be_bytes(),
        );
    }
    // As the compiled faces store them: `ruleConstraints` opens with a byte
    // no rule's code starts at, a rule with no constraint stores 0, and the
    // last offset ends the block.
    let mut constraints: Vec<u8> = vec![0];
    let mut constraint_offsets: Vec<u16> = Vec::new();
    let mut actions: Vec<u8> = Vec::new();
    let mut action_offsets = vec![0u16];
    for (_, _, constraint, action) in &spec.rules {
        if constraint.is_empty() {
            constraint_offsets.push(0);
        } else {
            constraint_offsets.push(u16::try_from(constraints.len()).expect("short"));
            constraints.extend(constraint);
        }
        actions.extend(action);
        action_offsets.push(u16::try_from(actions.len()).expect("short"));
    }
    constraint_offsets.push(u16::try_from(constraints.len()).expect("short"));
    fixed.extend(u16s(&constraint_offsets));
    fixed.extend(u16s(&action_offsets));
    for row in &spec.transitions {
        assert_eq!(row.len(), usize::from(spec.columns), "a cell a column");
        fixed.extend(u16s(row));
    }
    if major >= 2 {
        fixed.push(0);
    }
    let pass_code = base + fixed.len();
    let rule_code = pass_code + spec.pass_constraint.len();
    let action_code = rule_code + constraints.len();
    let mut at = code_slot;
    if major >= 2 {
        // `fsmOffset`: the offset of the state counts in the pass.
        let fsm = u16::try_from(code_slot + 2 + 4 + 12).expect("small");
        fixed[at..at + 2].copy_from_slice(&fsm.to_be_bytes());
        at += 2;
        fixed[at..at + 4].copy_from_slice(&u32::try_from(pass_code).expect("small").to_be_bytes());
        at += 4;
    }
    fixed[at..at + 4].copy_from_slice(&u32::try_from(rule_code).expect("small").to_be_bytes());
    fixed[at + 4..at + 8]
        .copy_from_slice(&u32::try_from(action_code).expect("small").to_be_bytes());
    let mut out = fixed;
    out.extend(&spec.pass_constraint);
    out.extend(constraints);
    out.extend(actions);
    out
}

/// A description as a test states it.
#[derive(Clone, Debug, Default)]
pub struct DescriptionSpec {
    pub script_tags: Vec<[u8; 4]>,
    /// `(code point, glyph)`, in the order stored.
    pub pseudos: Vec<(u32, u16)>,
    pub class_map: Vec<u8>,
    pub passes: Vec<PassSpec>,
    /// `iSubst`, `iPos`, `iJust`, `iBidi`.
    pub order: [u8; 4],
    /// The description's flags; bit 5 a collision pass.
    pub flags: u8,
    /// How many user attributes it counts.
    pub user_attributes: u8,
    /// The first glyph attribute of its collision settings.
    pub attr_collisions: u8,
    /// Its justification levels, from `Silf` 2: the glyph attributes of each
    /// one's stretch, shrink, step and weight.
    pub levels: Vec<[u8; 4]>,
}

/// A class map of `linear` classes and then `lookups`, its offsets `ULONG`s
/// where `wide`.
pub fn class_map(linear: &[Vec<u16>], lookups: &[Vec<(u16, u16)>], wide: bool) -> Vec<u8> {
    let count = linear.len() + lookups.len();
    let head = 4 + (count + 1) * if wide { 4 } else { 2 };
    let mut body: Vec<u8> = Vec::new();
    let mut offsets = vec![head];
    for class in linear {
        body.extend(u16s(class));
        offsets.push(head + body.len());
    }
    for class in lookups {
        let n = u16::try_from(class.len()).expect("a few");
        let range = if n == 0 {
            0
        } else {
            1u16 << (15 - n.leading_zeros())
        };
        let selector = if range == 0 {
            0
        } else {
            15 - range.leading_zeros()
        };
        body.extend(u16s(&[
            n,
            range,
            u16::try_from(selector).expect("small"),
            n - range,
        ]));
        for (glyph, index) in class {
            body.extend(u16s(&[*glyph, *index]));
        }
        offsets.push(head + body.len());
    }
    let mut out = u16s(&[
        u16::try_from(count).expect("a few"),
        u16::try_from(linear.len()).expect("a few"),
    ]);
    for offset in offsets {
        if wide {
            out.extend(u32::try_from(offset).expect("small").to_be_bytes());
        } else {
            out.extend(u16::try_from(offset).expect("small").to_be_bytes());
        }
    }
    out.extend(body);
    out
}

/// The description `spec` as a `Silf` of major version `major` stores it.
pub fn description_bytes(spec: &DescriptionSpec, major: u32) -> Vec<u8> {
    let mut head: Vec<u8> = Vec::new();
    if major >= 3 {
        head.extend(0x0004_0000u32.to_be_bytes());
        head.extend([0u8; 4]);
    }
    let passes = u8::try_from(spec.passes.len()).expect("a few passes");
    head.extend(u16s(&[500, 0, 0]));
    head.extend([passes]);
    head.extend(spec.order);
    // flags, the cross-line contexts, and the pseudo, break weight and
    // directionality attributes.
    head.extend([spec.flags, 0, 0, 0, 1, 2]);
    if major >= 2 {
        // Mirroring and skip-pass attributes, and the justification levels,
        // each its four attributes, the level that starts the next stage and
        // three reserved bytes.
        head.extend([3, 4, u8::try_from(spec.levels.len()).expect("a few")]);
        for level in &spec.levels {
            head.extend(level);
            head.extend([0u8; 4]);
        }
    }
    head.extend(u16s(&[0]));
    // User attributes, components a ligature, direction, collisions, and
    // two reserved bytes.
    head.extend([spec.user_attributes, 0, 1, spec.attr_collisions, 0, 0]);
    if major >= 2 {
        // The third reserved byte, no critical features, a reserved byte.
        head.extend([0, 0, 0]);
    }
    head.push(u8::try_from(spec.script_tags.len()).expect("a few"));
    for tag in &spec.script_tags {
        head.extend_from_slice(tag);
    }
    head.extend(u16s(&[499]));
    let pass_offset = head.len();
    head.extend(vec![0u8; (spec.passes.len() + 1) * 4]);
    let pseudos_offset = head.len();
    head.extend(u16s(&[
        u16::try_from(spec.pseudos.len()).expect("a few"),
        0,
        0,
        0,
    ]));
    for (code, glyph) in &spec.pseudos {
        head.extend(code.to_be_bytes());
        head.extend(glyph.to_be_bytes());
    }
    head.extend(&spec.class_map);
    if major >= 3 {
        head[4..6].copy_from_slice(&u16::try_from(pass_offset).expect("small").to_be_bytes());
        head[6..8].copy_from_slice(&u16::try_from(pseudos_offset).expect("small").to_be_bytes());
    }
    let mut offsets = Vec::new();
    let mut body: Vec<u8> = Vec::new();
    for pass in &spec.passes {
        let at = head.len() + body.len();
        offsets.push(at);
        body.extend(pass_bytes(pass, major, at));
    }
    offsets.push(head.len() + body.len());
    for (n, offset) in offsets.iter().enumerate() {
        let at = pass_offset + n * 4;
        head[at..at + 4].copy_from_slice(&u32::try_from(*offset).expect("small").to_be_bytes());
    }
    head.extend(body);
    head
}

/// A `Silf` of major version `major` holding `descriptions`.
pub fn silf_table(major: u32, descriptions: &[DescriptionSpec]) -> Vec<u8> {
    let mut out = (major << 16).to_be_bytes().to_vec();
    if major >= 3 {
        out.extend(0x0004_0002u32.to_be_bytes());
    }
    out.extend(u16s(&[
        u16::try_from(descriptions.len()).expect("a few"),
        0,
    ]));
    let mut at = out.len() + descriptions.len() * 4;
    let mut bodies: Vec<Vec<u8>> = Vec::new();
    for spec in descriptions {
        out.extend(u32::try_from(at).expect("small").to_be_bytes());
        let body = description_bytes(spec, major);
        at += body.len();
        bodies.push(body);
    }
    for body in bodies {
        out.extend(body);
    }
    out
}

/// A rule as a test states it.
#[derive(Clone, Debug, Default)]
pub struct RuleSpec {
    /// How many of its slots come before the scan position.
    pub pre: u8,
    /// Each slot's glyphs; an empty slot is `ANY`.
    pub slots: Vec<Vec<u16>>,
    /// Its constraint's code.
    pub constraint: Vec<u8>,
    /// Its action's code.
    pub action: Vec<u8>,
}

/// A machine state: each rule a subset construction is part way through,
/// and how many of its padded slots it has matched.
pub type MachineState = Vec<(usize, usize)>;

/// The pass `rules` compile to over glyphs `0..glyphs`, under the pass's
/// own loop and back-up counts.
pub fn compile(rules: &[RuleSpec], glyphs: u16, max_rule_loop: u8, max_backup: u8) -> PassSpec {
    let max_pre = rules.iter().map(|rule| rule.pre).max().unwrap_or(0);
    let min_pre = rules.iter().map(|rule| rule.pre).min().unwrap_or(0);
    let padded: Vec<Vec<Vec<u16>>> = rules
        .iter()
        .map(|rule| {
            let mut slots = vec![Vec::new(); usize::from(max_pre - rule.pre)];
            slots.extend(rule.slots.iter().cloned());
            slots
        })
        .collect();
    let takes = |slot: &Vec<u16>, glyph: u16| slot.is_empty() || slot.contains(&glyph);
    // The start state for each count of pre-context slots the stream lacks:
    // every rule, that many of its slots passed over.
    let starts: Vec<MachineState> = (0..=usize::from(max_pre - min_pre))
        .map(|skipped| (0..rules.len()).map(|rule| (rule, skipped)).collect())
        .collect();
    let mut found: Vec<MachineState> = Vec::new();
    let mut rows: BTreeMap<MachineState, Vec<Option<MachineState>>> = BTreeMap::new();
    let mut queue: VecDeque<MachineState> = starts.iter().cloned().collect();
    while let Some(state) = queue.pop_front() {
        if rows.contains_key(&state) {
            continue;
        }
        let row: Vec<Option<MachineState>> = (0..glyphs)
            .map(|glyph| {
                let next: MachineState = state
                    .iter()
                    .filter(|(rule, at)| {
                        padded[*rule]
                            .get(*at)
                            .is_some_and(|slot| takes(slot, glyph))
                    })
                    .map(|(rule, at)| (*rule, at + 1))
                    .collect();
                (!next.is_empty()).then_some(next)
            })
            .collect();
        for next in row.iter().flatten() {
            queue.push_back(next.clone());
        }
        rows.insert(state.clone(), row);
        found.push(state);
    }
    let accepts = |state: &MachineState| state.iter().any(|(rule, at)| *at == padded[*rule].len());
    let moves = |state: &MachineState| rows[state].iter().any(Option::is_some);
    // The GTF's order, the first start state first.
    let mut order: Vec<MachineState> = vec![starts[0].clone()];
    let groups = [
        |accepting: bool, transitional: bool| !accepting && transitional,
        |accepting: bool, transitional: bool| accepting && transitional,
        |accepting: bool, transitional: bool| accepting && !transitional,
    ];
    for group in groups {
        for state in &found {
            if !order.contains(state) && group(accepts(state), moves(state)) {
                order.push(state.clone());
            }
        }
    }
    // A state that neither accepts nor moves is a dead end: a row of zeros.
    for state in &found {
        if !order.contains(state) {
            order.insert(1, state.clone());
        }
    }
    let id = |state: &MachineState| -> u16 {
        u16::try_from(order.iter().position(|s| s == state).expect("a state")).expect("a few")
    };
    let success: Vec<&MachineState> = order.iter().filter(|state| accepts(state)).collect();
    let transitional =
        u16::try_from(order.len() - success.iter().filter(|s| !moves(s)).count()).expect("a few");
    PassSpec {
        max_rule_loop,
        max_backup,
        ranges: (0..glyphs).map(|glyph| (glyph, glyph, glyph)).collect(),
        columns: glyphs,
        rows: u16::try_from(order.len()).expect("a few"),
        transitional,
        success: u16::try_from(success.len()).expect("a few"),
        rule_lists: success
            .iter()
            .map(|state| {
                let mut accepted: Vec<u16> = state
                    .iter()
                    .filter(|(rule, at)| *at == padded[*rule].len())
                    .map(|(rule, _)| u16::try_from(*rule).expect("a few"))
                    .collect();
                accepted.sort_unstable();
                accepted
            })
            .collect(),
        min_pre,
        max_pre,
        start_states: starts.iter().map(id).collect(),
        rules: rules
            .iter()
            .map(|rule| {
                let key = u16::try_from(rule.slots.len()).expect("a short rule");
                (key, rule.pre, rule.constraint.clone(), rule.action.clone())
            })
            .collect(),
        transitions: order[..usize::from(transitional)]
            .iter()
            .map(|state| {
                rows[state]
                    .iter()
                    .map(|next| next.as_ref().map_or(0, id))
                    .collect()
            })
            .collect(),
        ..PassSpec::default()
    }
}

/// A face of `glyphs` glyphs, glyph `n` `500 + n` wide, whose `Silf` of
/// version `major` holds `description`, with glyph attributes `maps` and a
/// `Feat` where one is given.
pub fn passing_face(
    glyphs: u16,
    major: u32,
    description: DescriptionSpec,
    maps: &[BTreeMap<u16, i16>],
    feat: Option<Vec<u8>>,
) -> Vec<u8> {
    passing_face_of(glyphs, major, description, maps, feat).build()
}

/// [`passing_face`], unbuilt, for a test to map characters in.
pub fn passing_face_of(
    glyphs: u16,
    major: u32,
    description: DescriptionSpec,
    maps: &[BTreeMap<u16, i16>],
    feat: Option<Vec<u8>>,
) -> Face {
    let silf = silf_table(major, &[description]);
    let mut all = maps.to_vec();
    all.resize(usize::from(glyphs), BTreeMap::new());
    let index = Index {
        long: false,
        names: false,
    };
    let (glat, gloc) = glat_and_gloc(GlatVersion::Two, &all, &[], index, 8);
    let mut face = Face::new(glyphs, &[])
        .with(b"Silf", silf)
        .with(b"Glat", glat)
        .with(b"Gloc", gloc);
    if let Some(feat) = feat {
        face = face.with(b"Feat", feat);
    }
    face
}

/// A description of `passes`, its classes `linear` then `lookups`, its
/// positioning from pass 10, for a `Silf` of `major`.
pub fn passing_description(
    passes: Vec<PassSpec>,
    linear: &[Vec<u16>],
    lookups: &[Vec<(u16, u16)>],
    major: u32,
) -> DescriptionSpec {
    DescriptionSpec {
        class_map: class_map(linear, lookups, major >= 4),
        passes,
        order: [0, 10, 10, 255],
        user_attributes: 2,
        ..DescriptionSpec::default()
    }
}

/// A rule of slots `slots`, `pre` of them before the scan position, whose
/// action puts class `class`'s glyph in its first modified slot and moves
/// on: `X > Y / …`, the scan position moving to the slot after it.
pub fn put_rule(pre: u8, slots: &[&[u16]], class: u8) -> RuleSpec {
    RuleSpec {
        pre,
        slots: slots.iter().map(|slot| slot.to_vec()).collect(),
        action: vec![0x1C, class, 0x19, 0x31],
        ..RuleSpec::default()
    }
}

/// A rule over `slots`, `pre` of them before the scan position, running
/// `action`, its constraint `constraint`.
pub fn rule_of(pre: u8, slots: &[&[u16]], constraint: Vec<u8>, action: Vec<u8>) -> RuleSpec {
    RuleSpec {
        pre,
        slots: slots.iter().map(|slot| slot.to_vec()).collect(),
        constraint,
        action,
    }
}

/// The glyph attribute collision settings start at.
pub const COLLISIONS: u16 = 20;

/// A face of 16 glyphs with the boxes, advances and collision settings the
/// tests give, and positioning passes `passes`.
pub fn colliding_face(
    advances: &[(u16, u16)],
    boxes: &[(u16, [i16; 4])],
    settings: &[(u16, &[(u16, i16)])],
    passes: Vec<PassSpec>,
) -> Vec<u8> {
    colliding_face_of(advances, boxes, settings, passes).build()
}

/// [`colliding_face`], unbuilt, for a test to map characters in.
pub fn colliding_face_of(
    advances: &[(u16, u16)],
    boxes: &[(u16, [i16; 4])],
    settings: &[(u16, &[(u16, i16)])],
    passes: Vec<PassSpec>,
) -> Face {
    let mut description = passing_description(passes, &[vec![0]], &[], 4);
    description.order = [0, 0, 0, 255];
    description.flags = 0x20;
    description.attr_collisions = u8::try_from(COLLISIONS).expect("small");
    let silf = silf_table(4, &[description]);
    let mut maps = vec![BTreeMap::new(); 16];
    for (glyph, values) in settings {
        maps[usize::from(*glyph)] = values
            .iter()
            .map(|(offset, value)| (COLLISIONS + offset, *value))
            .collect();
    }
    let index = Index {
        long: false,
        names: false,
    };
    let (glat, gloc) = glat_and_gloc(GlatVersion::Two, &maps, &[], index, 8);
    let mut face = Face::new(16, &[]);
    for (glyph, advance) in advances {
        face.advances[usize::from(*glyph)] = *advance;
    }
    let mut glyf: Vec<u8> = Vec::new();
    let mut loca: Vec<u8> = Vec::new();
    for glyph in 0..16u16 {
        loca.extend(u16::try_from(glyf.len() / 2).expect("short").to_be_bytes());
        let edges = boxes
            .iter()
            .find(|(g, _)| *g == glyph)
            .map_or([0; 4], |(_, edges)| *edges);
        glyf.extend(0i16.to_be_bytes());
        for edge in edges {
            glyf.extend(edge.to_be_bytes());
        }
    }
    loca.extend(u16::try_from(glyf.len() / 2).expect("short").to_be_bytes());
    face.with(b"Silf", silf)
        .with(b"Glat", glat)
        .with(b"Gloc", gloc)
        .with(b"glyf", glyf)
        .with(b"loca", loca)
}

/// A pass of `rules` whose flags give `fix` collision runs, and kerning
/// where `kern`, its threshold `threshold`.
pub fn collision_pass(rules: &[RuleSpec], fix: u8, kern: bool, threshold: u8) -> PassSpec {
    let mut pass = compile(rules, 16, 5, 0);
    pass.flags = fix | if kern { 0x08 } else { 0 };
    pass.collision_threshold = threshold;
    pass
}

/// A rule over one glyph setting `mask` of its `collision.flags`.
pub fn flag_rule(glyphs: &[u16], mask: u8) -> RuleSpec {
    rule_of(
        0,
        &[glyphs],
        vec![],
        vec![
            0x1E, 0, 0x28, 57, 0, 0x41, 0, mask, 0, mask, 0x23, 57, 0x19, 0x31,
        ],
    )
}

/// A rule over one glyph setting its `shift.x` and `shift.y`.
pub fn shift_rule(glyph: u16, x: i16, y: i16) -> RuleSpec {
    let [xh, xl] = x.to_be_bytes();
    let [yh, yl] = y.to_be_bytes();
    rule_of(
        0,
        &[&[glyph]],
        vec![],
        vec![
            0x1E, 0, 0x03, xh, xl, 0x23, 20, 0x03, yh, yl, 0x23, 21, 0x19, 0x31,
        ],
    )
}

/// The glyph attribute the justification attributes of [`justifying_face`]
/// start at.
pub const JUSTIFY: u8 = 100;

/// What a glyph states of a line's justification at one level. A weight of 0
/// is one not stated.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stated {
    pub stretch: i32,
    pub shrink: i16,
    pub step: i16,
    pub weight: i16,
}

/// The records of `count` justification levels, their attributes in the
/// order the compiler gives them (`tests/graphite_compiled/README.md`): from
/// [`JUSTIFY`], each level's stretch, then the high words of the stretches,
/// the shrinks, the steps and the weights.
pub fn justify_levels(count: u8) -> Vec<[u8; 4]> {
    (0..count)
        .map(|level| [0, 2, 3, 4].map(|kind| JUSTIFY + kind * count + level))
        .collect()
}

/// `stated` as the glyph attributes [`justify_levels`] names for `level` of
/// `count`.
pub fn justify_attributes(count: u8, level: u8, stated: Stated) -> Vec<(u16, i16)> {
    let [low_high, low_low] = {
        let [a, b, c, d] = stated.stretch.to_be_bytes();
        [i16::from_be_bytes([a, b]), i16::from_be_bytes([c, d])]
    };
    [
        (0, low_low),
        (1, low_high),
        (2, stated.shrink),
        (3, stated.step),
        (4, stated.weight),
    ]
    .into_iter()
    .map(|(kind, value)| (u16::from(JUSTIFY + kind * count + level), value))
    .collect()
}

/// A glyph of a face a line is justified in.
#[derive(Clone, Debug, Default)]
pub struct LineGlyph {
    /// The character it is mapped from, where one is.
    pub character: Option<char>,
    pub advance: u16,
    /// What it states at each level it states anything at.
    pub stated: Vec<(u8, Stated)>,
    /// Its further attributes, by number.
    pub attributes: Vec<(u16, i16)>,
}

impl LineGlyph {
    /// The glyph of `character`, `advance` wide, stating nothing.
    pub fn of(character: char, advance: u16) -> LineGlyph {
        LineGlyph {
            character: Some(character),
            advance,
            ..LineGlyph::default()
        }
    }

    /// A glyph only a rule gives, `advance` wide.
    pub fn unmapped(advance: u16) -> LineGlyph {
        LineGlyph {
            advance,
            ..LineGlyph::default()
        }
    }

    /// The same glyph stating `stated` at `level`.
    pub fn states(mut self, level: u8, stated: Stated) -> LineGlyph {
        self.stated.push((level, stated));
        self
    }

    /// The same glyph with attribute `number` `value`.
    pub fn with(mut self, number: u16, value: i16) -> LineGlyph {
        self.attributes.push((number, value));
        self
    }
}

/// The passes of a face a line is justified in, by the table each is of.
#[derive(Clone, Debug, Default)]
pub struct LinePasses {
    pub substitution: Vec<PassSpec>,
    pub justification: Vec<PassSpec>,
    pub positioning: Vec<PassSpec>,
}

/// A face of `glyphs` from glyph 1 on, glyph 0 a `.notdef` 500 wide, whose
/// `Silf` 4 states `levels` justification levels, runs `passes` and selects
/// from the classes `linear`.
pub fn justifying_face(
    glyphs: &[LineGlyph],
    levels: u8,
    passes: LinePasses,
    linear: &[Vec<u16>],
) -> Face {
    let count = u16::try_from(glyphs.len() + 1).expect("a small face");
    let first = u8::try_from(passes.substitution.len()).expect("a few passes");
    let second = first + u8::try_from(passes.justification.len()).expect("a few passes");
    let all = [
        passes.substitution,
        passes.justification,
        passes.positioning,
    ]
    .concat();
    let mut description = passing_description(all, linear, &[], 4);
    description.order = [0, second, first, 255];
    description.levels = justify_levels(levels);
    let maps: Vec<BTreeMap<u16, i16>> = std::iter::once(BTreeMap::new())
        .chain(glyphs.iter().map(|glyph| {
            let stated = glyph
                .stated
                .iter()
                .flat_map(|(level, stated)| justify_attributes(levels, *level, *stated));
            stated.chain(glyph.attributes.iter().copied()).collect()
        }))
        .collect();
    let mut face = passing_face_of(count, 4, description, &maps, None);
    face.advances[0] = 500;
    for (at, glyph) in glyphs.iter().enumerate() {
        let id = u16::try_from(at + 1).expect("a small face");
        face.advances[at + 1] = glyph.advance;
        if let Some(character) = glyph.character {
            face.cmap.push((character, id));
        }
    }
    face
}

/// The number of `justify.X.width` in compiled code.
pub const fn justify_width(level: u8) -> u8 {
    29 + 5 * level
}

/// `JustifyMode == mode` alone, as a constraint's code: 0 is
/// `JMODE_NORMAL` and 2 `JMODE_JUSTIFY`.
pub fn mode_is(mode: u8) -> Vec<u8> {
    vec![0x36, 1, 0x01, mode, 0x13, 0x30]
}

/// The rule of the GDL's justification by kerning (6.5.5), `glyphs {adv.x +=
/// justify.width; justify.width = 0}`, at `level` and for a justified line
/// alone.
pub fn kern_by_width(glyphs: &[u16], level: u8) -> RuleSpec {
    let width = justify_width(level);
    rule_of(
        0,
        &[glyphs],
        mode_is(2),
        vec![
            0x1E, 0, 0x28, width, 0, 0x24, 0, 0x01, 0, 0x23, width, 0x19, 0x31,
        ],
    )
}

/// The rule of the GDL's kashidas (6.5.6.1), at level 0: after each of
/// `letters` whose `justify.width` is `kashida` or more, the glyph of class
/// `class` inserted, `kashida` taken from the width, and the scan position
/// put back before the letter.
pub fn insert_by_width(letters: &[u16], class: u8, kashida: u8) -> RuleSpec {
    let width = justify_width(0);
    rule_of(
        0,
        &[letters],
        vec![0x22, 0, 6, 0x28, width, 0, 0x02, kashida, 0x18, 0x30],
        vec![
            0x1E, 0, 0x02, kashida, 0x25, width, 0x19, 0x1F, 0x1C, class, 0x21, 1, 0, 0x19, 0x01,
            0xFE, 0x30,
        ],
    )
}
