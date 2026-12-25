//! The variable faces the variation tests share: `synthetic.rs`, which holds
//! feature variations and deltas to tables a test wrote, `variations.rs`,
//! which shapes whole variable faces at instances, and `fingerprints.rs`,
//! which hashes such runs on every target (`docs/design/shaping.md`,
//! *Variation-aware shaping*); `column_face`, which writes the variable faces
//! `vertical.rs` and `fingerprints.rs` set columns in (*A column's metrics*);
//! `aat.rs`, whose `kerx` vectors are kerned at the instances of an `fvar`
//! written here, by scalars computed here (*AAT shaping*, *Variation
//! vectors*); and `justify_face`, which writes the faces `justify.rs` and
//! `fingerprints.rs` justify runs through, a `JSTF` among their tables
//! (*Justification*).
//!
//! Every table is written here byte by byte from OpenType 1.9.1's layouts —
//! *OpenType Layout Common Table Formats*' `FeatureVariations`, the item
//! variation store of *OpenType Font Variations Common Table Formats*, `fvar`,
//! `gvar`, `HVAR`, `VVAR` and the `GDEF` and `GPOS` structures that name a
//! delta set — so the `wasm32-wasip1` run, which has no filesystem, builds the
//! same faces as every other target, and a test computes what it expects from
//! the numbers it wrote.

#![allow(
    dead_code,
    reason = "shared by six test binaries; each uses a different subset"
)]

use tinker_pdf_font::variation::{DesignSpace, Instance, UserCoordinate};
use tinker_pdf_font::Sfnt;

pub fn u16s(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

pub fn i16s(values: &[i16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

/// A header, with `slots[i]` patched to the `Offset16` of `parts[i]`.
pub fn assemble(mut head: Vec<u8>, slots: &[usize], parts: &[Vec<u8>]) -> Vec<u8> {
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

/// A header, with `slots[i]` patched to the `Offset32` of `parts[i]`; a
/// `None` part leaves its slot NULL.
pub fn assemble32(mut head: Vec<u8>, slots: &[usize], parts: &[Option<Vec<u8>>]) -> Vec<u8> {
    assert_eq!(slots.len(), parts.len(), "a slot for every part");
    let mut body: Vec<u8> = Vec::new();
    for (slot, part) in slots.iter().zip(parts) {
        let Some(part) = part else {
            continue;
        };
        let offset = u32::try_from(head.len() + body.len()).expect("a table under 4 GB");
        head[*slot..*slot + 4].copy_from_slice(&offset.to_be_bytes());
        body.extend_from_slice(part);
    }
    head.extend(body);
    head
}

/// Coverage format 1: the glyphs, sorted, as the format requires.
pub fn coverage(glyphs: &[u16]) -> Vec<u8> {
    let mut sorted = glyphs.to_vec();
    sorted.sort_unstable();
    let mut out = u16s(&[1, u16::try_from(sorted.len()).expect("a small coverage")]);
    out.extend(u16s(&sorted));
    out
}

/// One lookup of `kind`, its subtables in order.
pub fn lookup(kind: u16, subtables: &[Vec<u8>]) -> Vec<u8> {
    let count = u16::try_from(subtables.len()).expect("a small lookup");
    let mut head = u16s(&[kind, 0, count]);
    head.extend(vec![0u8; subtables.len() * 2]);
    let slots: Vec<usize> = (0..subtables.len()).map(|i| 6 + i * 2).collect();
    assemble(head, &slots, subtables)
}

/// `SingleSubstFormat2`: each covered glyph's replacement.
pub fn single_subst(map: &[(u16, u16)]) -> Vec<u8> {
    let mut sorted = map.to_vec();
    sorted.sort_unstable();
    let glyphs: Vec<u16> = sorted.iter().map(|(from, _)| *from).collect();
    let subs: Vec<u16> = sorted.iter().map(|(_, to)| *to).collect();
    let mut head = u16s(&[2, 0, u16::try_from(subs.len()).expect("a small subst")]);
    head.extend(u16s(&subs));
    assemble(head, &[2], &[coverage(&glyphs)])
}

/// `LigatureSubstFormat1` of one ligature: `first` then `rest` become `into`.
pub fn ligature_subst(first: u16, rest: &[u16], into: u16) -> Vec<u8> {
    let components = u16::try_from(rest.len() + 1).expect("a small ligature");
    let mut ligature = u16s(&[into, components]);
    ligature.extend(u16s(rest));
    let set = assemble(u16s(&[1, 0]), &[2], &[ligature]);
    assemble(u16s(&[1, 0, 1, 0]), &[2, 6], &[coverage(&[first]), set])
}

/// A `GSUB` or `GPOS` whose scripts' default language systems each name
/// every feature, each feature naming the lookups given by index, at version
/// 1.1 with `variations` as its `FeatureVariations` where there is one, and
/// at version 1.0 where there is none.
pub fn layout_table(
    scripts: &[[u8; 4]],
    features: &[([u8; 4], Vec<u16>)],
    lookups: &[Vec<u8>],
    variations: Option<Vec<u8>>,
) -> Vec<u8> {
    let feature_count = u16::try_from(features.len()).expect("a small feature list");
    let mut lang_sys = u16s(&[0, 0xFFFF, feature_count]);
    lang_sys.extend(u16s(&(0..feature_count).collect::<Vec<u16>>()));
    layout_table_with(scripts, &lang_sys, features, lookups, variations)
}

/// [`layout_table`] with the scripts' default language system given as its
/// bytes: a `LangSys` that names some of the features, or none.
pub fn layout_table_with(
    scripts: &[[u8; 4]],
    lang_sys: &[u8],
    features: &[([u8; 4], Vec<u16>)],
    lookups: &[Vec<u8>],
    variations: Option<Vec<u8>>,
) -> Vec<u8> {
    let script = assemble(u16s(&[0, 0]), &[0], &[lang_sys.to_vec()]);
    let mut script_head = u16s(&[u16::try_from(scripts.len()).expect("a small script list")]);
    let mut script_slots = Vec::new();
    for tag in scripts {
        script_head.extend_from_slice(tag);
        script_slots.push(script_head.len());
        script_head.extend(u16s(&[0]));
    }
    let script_list = assemble(script_head, &script_slots, &vec![script; scripts.len()]);

    let feature_count = u16::try_from(features.len()).expect("a small feature list");
    let mut feature_head = u16s(&[feature_count]);
    let mut feature_slots = Vec::new();
    let mut feature_tables = Vec::new();
    for (tag, indices) in features {
        feature_head.extend_from_slice(tag);
        feature_slots.push(feature_head.len());
        feature_head.extend(u16s(&[0]));
        feature_tables.push(feature_table(indices));
    }
    let feature_list = assemble(feature_head, &feature_slots, &feature_tables);

    let mut list_head = u16s(&[u16::try_from(lookups.len()).expect("a small lookup list")]);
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

/// A `Feature` table: no parameters, the lookups by index.
pub fn feature_table(lookups: &[u16]) -> Vec<u8> {
    let mut out = u16s(&[0, u16::try_from(lookups.len()).expect("a small feature")]);
    out.extend(u16s(lookups));
    out
}

// --- FeatureVariations ------------------------------------------------------

/// `ConditionTableFormat1`: axis `axis` holding from `min` to `max`, in 2.14.
pub fn axis_range(axis: u16, min: i16, max: i16) -> Vec<u8> {
    let mut out = u16s(&[1, axis]);
    out.extend(i16s(&[min, max]));
    out
}

/// A condition table of `format`, which the edition does not define past 1:
/// its format and six bytes no reader is told the meaning of.
pub fn condition_of_format(format: u16) -> Vec<u8> {
    u16s(&[format, 0, 0, 0])
}

/// A `ConditionSet` of the condition tables given, in order.
pub fn condition_set(conditions: &[Vec<u8>]) -> Vec<u8> {
    let count = u16::try_from(conditions.len()).expect("a small set");
    let mut head = u16s(&[count]);
    head.extend(vec![0u8; conditions.len() * 4]);
    let slots: Vec<usize> = (0..conditions.len()).map(|i| 2 + i * 4).collect();
    let parts: Vec<Option<Vec<u8>>> = conditions.iter().cloned().map(Some).collect();
    assemble32(head, &slots, &parts)
}

/// A `FeatureTableSubstitution` of major version `major`: each record a
/// feature index and the lookups its alternate feature table names, in the
/// order given.
pub fn substitution(major: u16, records: &[(u16, Vec<u16>)]) -> Vec<u8> {
    let count = u16::try_from(records.len()).expect("a small table");
    let mut head = u16s(&[major, 0, count]);
    let mut slots = Vec::new();
    for (feature, _) in records {
        head.extend(u16s(&[*feature]));
        slots.push(head.len());
        head.extend(vec![0u8; 4]);
    }
    let parts: Vec<Option<Vec<u8>>> = records
        .iter()
        .map(|(_, lookups)| Some(feature_table(lookups)))
        .collect();
    assemble32(head, &slots, &parts)
}

/// One `FeatureVariationRecord`: its condition set's bytes, or `None` for a
/// NULL offset, the universal condition; and its substitution table's bytes,
/// or `None` for a NULL offset, which substitutes nothing.
#[derive(Clone, Debug, Default)]
pub struct Record {
    pub conditions: Option<Vec<u8>>,
    pub substitutions: Option<Vec<u8>>,
}

impl Record {
    /// A record whose set holds `conditions` and whose substitution table
    /// replaces each feature given.
    pub fn new(conditions: &[Vec<u8>], replaced: &[(u16, Vec<u16>)]) -> Record {
        Record {
            conditions: Some(condition_set(conditions)),
            substitutions: Some(substitution(1, replaced)),
        }
    }
}

/// A `FeatureVariations` table of major version `major` holding `records`.
pub fn feature_variations_of(major: u16, records: &[Record]) -> Vec<u8> {
    let count = u32::try_from(records.len()).expect("a small table");
    let mut head = u16s(&[major, 0]);
    head.extend(count.to_be_bytes());
    let mut slots = Vec::new();
    let mut parts = Vec::new();
    for record in records {
        slots.push(head.len());
        parts.push(record.conditions.clone());
        head.extend(vec![0u8; 4]);
        slots.push(head.len());
        parts.push(record.substitutions.clone());
        head.extend(vec![0u8; 4]);
    }
    assemble32(head, &slots, &parts)
}

/// A `FeatureVariations` table of version 1.0 holding `records`.
pub fn feature_variations(records: &[Record]) -> Vec<u8> {
    feature_variations_of(1, records)
}

// --- the item variation store ------------------------------------------------

/// One region: each axis's `(start, peak, end)`, in 2.14.
pub type Region = Vec<(i16, i16, i16)>;

/// One item variation data subtable: the regions its columns name, by index,
/// and its rows, each a delta a column, every delta a 16-bit word.
#[derive(Clone, Debug, Default)]
pub struct Data {
    pub regions: Vec<u16>,
    pub rows: Vec<Vec<i16>>,
}

/// An item variation store of format 1 over `axes` axes: its region list and
/// its data subtables, a `None` subtable a NULL offset.
pub fn item_variation_store(axes: u16, regions: &[Region], data: &[Option<Data>]) -> Vec<u8> {
    let count = u16::try_from(data.len()).expect("a small store");
    let mut head = u16s(&[1]);
    head.extend(vec![0u8; 4]);
    head.extend(u16s(&[count]));
    let mut slots = vec![2usize];
    for index in 0..data.len() {
        slots.push(8 + index * 4);
        head.extend(vec![0u8; 4]);
    }
    let mut list = u16s(&[axes, u16::try_from(regions.len()).expect("a small list")]);
    for region in regions {
        assert_eq!(region.len(), usize::from(axes), "an entry an axis");
        for (start, peak, end) in region {
            list.extend(i16s(&[*start, *peak, *end]));
        }
    }
    let mut parts = vec![Some(list)];
    for subtable in data {
        parts.push(subtable.as_ref().map(|subtable| {
            let columns = u16::try_from(subtable.regions.len()).expect("a small row");
            let items = u16::try_from(subtable.rows.len()).expect("a small subtable");
            let mut out = u16s(&[items, columns, columns]);
            out.extend(u16s(&subtable.regions));
            for row in &subtable.rows {
                assert_eq!(row.len(), subtable.regions.len(), "a delta a column");
                out.extend(i16s(row));
            }
            out
        }));
    }
    assemble32(head, &slots, &parts)
}

/// `n / d` rounded to the nearest integer, a half rounding up: the
/// overview's rounding, written here for the test's own arithmetic.
fn rounded_div(n: i64, d: i64) -> i64 {
    (2 * n + d).div_euclid(2 * d)
}

/// A region's scalar at `coordinates`, in 16.16, by the overview's
/// 'Algorithm for Interpolation of Instance Values' — each axis's factor
/// rounded to 16.16 and the factors multiplied in order, each product
/// rounded — computed here from the region's numbers, so a test's expected
/// value is not the code under test's.
pub fn region_scalar(region: &Region, coordinates: &[i16]) -> i64 {
    let mut scalar: i64 = 1 << 16;
    for (axis, (start, peak, end)) in region.iter().enumerate() {
        let (start, peak, end) = (i64::from(*start), i64::from(*peak), i64::from(*end));
        let c = i64::from(coordinates.get(axis).copied().unwrap_or(0));
        // Not valid for the axis, or no peak on it: the axis is ignored.
        let ignored = start > peak || peak > end || (start < 0 && end > 0 && peak != 0);
        let factor = if ignored || peak == 0 {
            1 << 16
        } else if c < start || c > end {
            0
        } else if c == peak {
            1 << 16
        } else if c < peak {
            rounded_div((c - start) << 16, peak - start)
        } else {
            rounded_div((end - c) << 16, end - peak)
        };
        if factor == 0 {
            return 0;
        }
        scalar = (scalar * factor + (1 << 15)) >> 16;
    }
    scalar
}

/// What a row of deltas adds at `coordinates`, in whole units: each delta
/// times its column's region's scalar, summed, and the sum rounded once, a
/// half rounding up.
pub fn moved_by(regions: &[Region], data: &Data, row: usize, coordinates: &[i16]) -> i32 {
    let net: i64 = data
        .regions
        .iter()
        .zip(&data.rows[row])
        .map(|(region, delta)| {
            region_scalar(&regions[usize::from(*region)], coordinates) * i64::from(*delta)
        })
        .sum();
    i32::try_from((net + (1 << 15)) >> 16).expect("a small adjustment")
}

/// A `VariationIndex` table naming delta set `outer`/`inner`.
pub fn variation_index(outer: u16, inner: u16) -> Vec<u8> {
    u16s(&[outer, inner, 0x8000])
}

/// A hinting `Device` table of format 3, eight-bit deltas, correcting sizes
/// `start` to `start + deltas.len() - 1` by `deltas` pixels.
pub fn hinting_device(start: u16, deltas: &[i8]) -> Vec<u8> {
    let end = start + u16::try_from(deltas.len()).expect("a few sizes") - 1;
    let mut out = u16s(&[start, end, 3]);
    let mut bytes: Vec<u8> = deltas.iter().map(|d| *d as u8).collect();
    if bytes.len() % 2 == 1 {
        bytes.push(0);
    }
    out.extend(bytes);
    out
}

/// A `GDEF` of version 1.3: its glyph classes, each glyph listed with its
/// class, its ligature caret list where there is one, and its item variation
/// store.
pub fn gdef(classes: &[(u16, u16)], carets: Option<Vec<u8>>, store: Option<Vec<u8>>) -> Vec<u8> {
    let mut sorted = classes.to_vec();
    sorted.sort_unstable();
    let mut class_def = u16s(&[2, u16::try_from(sorted.len()).expect("a small class def")]);
    for (glyph, class) in sorted {
        class_def.extend(u16s(&[glyph, glyph, class]));
    }
    let mut head = u16s(&[1, 3, 0, 0, 0, 0, 0]);
    head.extend(vec![0u8; 4]);
    let mut slots16 = vec![4usize];
    let mut parts16 = vec![class_def];
    if let Some(carets) = carets {
        slots16.push(8);
        parts16.push(carets);
    }
    let mut table = assemble(head, &slots16, &parts16);
    if let Some(store) = store {
        let offset = u32::try_from(table.len()).expect("a small table");
        table[14..18].copy_from_slice(&offset.to_be_bytes());
        table.extend(store);
    }
    table
}

/// A `LigCaretList` of one ligature, `glyph`, with one caret of format 3:
/// `coordinate`, and the device or variation index table given.
pub fn caret_list(glyph: u16, coordinate: i16, device: Vec<u8>) -> Vec<u8> {
    let mut caret = u16s(&[3]);
    caret.extend(i16s(&[coordinate]));
    caret.extend(u16s(&[0]));
    let caret = assemble(caret, &[4], &[device]);
    let lig_glyph = assemble(u16s(&[1, 0]), &[2], &[caret]);
    assemble(u16s(&[0, 1, 0]), &[0, 4], &[coverage(&[glyph]), lig_glyph])
}

// --- GPOS --------------------------------------------------------------------

/// A value record's fields — the values the format's low bits name — and the
/// device tables its high bits name, each placed after the record's
/// subtable: what [`single_pos`] and [`pair_pos`] lay out.
#[derive(Clone, Debug, Default)]
pub struct Value {
    /// `XPlacement`, `YPlacement`, `XAdvance` and `YAdvance`, each written
    /// where the format names it.
    pub values: [i16; 4],
    /// The device or variation index table of each of the four, where the
    /// format names it.
    pub devices: [Option<Vec<u8>>; 4],
    /// The format: bits 0 to 3 the values, 4 to 7 the devices.
    pub format: u16,
}

impl Value {
    /// An `XAdvance` of `advance` moved by delta set `outer`/`inner`.
    pub fn advance(advance: i16, outer: u16, inner: u16) -> Value {
        Value {
            values: [0, 0, advance, 0],
            devices: [None, None, Some(variation_index(outer, inner)), None],
            format: 0x0004 | 0x0040,
        }
    }

    /// The record's bytes, its device offsets measured from the start of a
    /// parent that lays the devices out from `devices_at`, in the order of
    /// the format's bits; and the devices' bytes, to be placed there.
    fn bytes(&self, devices_at: usize) -> (Vec<u8>, Vec<u8>) {
        let mut record = Vec::new();
        for (bit, value) in self.values.iter().enumerate() {
            if self.format & (1 << bit) != 0 {
                record.extend(value.to_be_bytes());
            }
        }
        let mut devices = Vec::new();
        for (bit, device) in self.devices.iter().enumerate() {
            if self.format & (1 << (bit + 4)) != 0 {
                let device = device.as_ref().expect("a device the format names");
                let offset = u16::try_from(devices_at + devices.len()).expect("a small subtable");
                record.extend(offset.to_be_bytes());
                devices.extend_from_slice(device);
            }
        }
        (record, devices)
    }

    /// How many bytes the record occupies.
    fn size(&self) -> usize {
        usize::try_from(self.format.count_ones()).expect("small") * 2
    }
}

/// `SinglePosFormat1`: one value record for every glyph covered, its devices
/// after the record and its coverage after them.
pub fn single_pos(glyphs: &[u16], value: &Value) -> Vec<u8> {
    let devices_at = 6 + value.size();
    let (record, devices) = value.bytes(devices_at);
    let mut head = u16s(&[1, 0, value.format]);
    head.extend(record);
    head.extend(devices);
    let at = u16::try_from(head.len()).expect("a small subtable");
    head[2..4].copy_from_slice(&at.to_be_bytes());
    head.extend(coverage(glyphs));
    head
}

/// `PairPosFormat1`: one pair, `first` then `second`, the first glyph's
/// record `one` and the second's empty; the devices placed in the `PairSet`,
/// whose start their offsets are measured from.
pub fn pair_pos(first: u16, second: u16, one: &Value) -> Vec<u8> {
    let devices_at = 2 + 2 + one.size();
    let (record, devices) = one.bytes(devices_at);
    let mut pair_set = u16s(&[1, second]);
    pair_set.extend(record);
    pair_set.extend(devices);
    assemble(
        u16s(&[1, 0, one.format, 0, 1, 0]),
        &[2, 10],
        &[coverage(&[first]), pair_set],
    )
}

/// An anchor of format 3 at `(x, y)`, its x moved by the device given and
/// its y by the other.
pub fn anchor3(x: i16, y: i16, x_device: Option<Vec<u8>>, y_device: Option<Vec<u8>>) -> Vec<u8> {
    let mut head = u16s(&[3]);
    head.extend(i16s(&[x, y]));
    head.extend(u16s(&[0, 0]));
    let mut slots = Vec::new();
    let mut parts = Vec::new();
    if let Some(device) = x_device {
        slots.push(6);
        parts.push(device);
    }
    if let Some(device) = y_device {
        slots.push(8);
        parts.push(device);
    }
    assemble(head, &slots, &parts)
}

/// `MarkBasePosFormat1`: one mark of class 0 on one base, each anchor given
/// as its table's bytes.
pub fn mark_base_pos(mark: u16, mark_anchor: Vec<u8>, base: u16, base_anchor: Vec<u8>) -> Vec<u8> {
    let mark_array = assemble(u16s(&[1, 0, 0]), &[4], &[mark_anchor]);
    let base_array = assemble(u16s(&[1, 0]), &[2], &[base_anchor]);
    assemble(
        u16s(&[1, 0, 0, 1, 0, 0]),
        &[2, 4, 8, 10],
        &[coverage(&[mark]), coverage(&[base]), mark_array, base_array],
    )
}

// --- the face ----------------------------------------------------------------

/// An `fvar` of `axes`, each its tag and its minimum, default and maximum in
/// whole user units, and `instances`, each one user coordinate an axis.
pub fn fvar(axes: &[([u8; 4], i32, i32, i32)], instances: &[Vec<i32>]) -> Vec<u8> {
    let count = u16::try_from(axes.len()).expect("a few axes");
    let instance_size = count * 4 + 4;
    let mut out = u16s(&[1, 0, 16, 2, count, 20]);
    out.extend(u16s(&[
        u16::try_from(instances.len()).expect("a few instances"),
        instance_size,
    ]));
    for (index, (tag, min, default, max)) in axes.iter().enumerate() {
        out.extend_from_slice(tag);
        for value in [min, default, max] {
            out.extend((value << 16).to_be_bytes());
        }
        out.extend(u16s(&[0, 256 + u16::try_from(index).expect("few")]));
    }
    for (index, coordinates) in instances.iter().enumerate() {
        assert_eq!(coordinates.len(), axes.len(), "a coordinate an axis");
        out.extend(u16s(&[300 + u16::try_from(index).expect("few"), 0]));
        for value in coordinates {
            out.extend((value << 16).to_be_bytes());
        }
    }
    out
}

/// An `HVAR` holding `store`, with no advance map: a glyph's advance takes
/// the delta set of its glyph id in the store's first data subtable.
pub fn hvar(store: Vec<u8>) -> Vec<u8> {
    let mut out = u16s(&[1, 0]);
    out.extend(20u32.to_be_bytes());
    out.extend(vec![0u8; 12]);
    out.extend(store);
    out
}

/// A `DeltaSetIndexMap` of format 0: each entry's delta set, four bytes an
/// entry, its inner index in the low sixteen bits.
pub fn delta_set_index_map(entries: &[(u16, u16)]) -> Vec<u8> {
    // The format, and `entryFormat`: four bytes less one in bits 4 and 5,
    // sixteen bits less one in the low four.
    let mut out = vec![0u8, 0x3F];
    out.extend(u16s(&[u16::try_from(entries.len()).expect("a small map")]));
    for (outer, inner) in entries {
        out.extend(u16s(&[*outer, *inner]));
    }
    out
}

/// A `VVAR` holding `store`, its advance heights through the map `advance` —
/// with none, a glyph's height takes the delta set of its glyph id in the
/// store's first data subtable — and its `VORG` origins through `origin`; no
/// top or bottom side bearing map.
pub fn vvar(store: Vec<u8>, advance: Option<Vec<u8>>, origin: Option<Vec<u8>>) -> Vec<u8> {
    let mut head = u16s(&[1, 0]);
    head.extend(vec![0u8; 20]);
    assemble32(head, &[4, 8, 20], &[Some(store), advance, origin])
}

/// The region a tuple variation table with no intermediate region has from
/// its peak: from zero to the peak on its side of an axis, and an axis whose
/// peak is zero not spanned.
pub fn peak_region(peak: &[i16]) -> Region {
    peak.iter()
        .map(|peak| match *peak {
            p if p > 0 => (0, p, p),
            p if p < 0 => (p, p, 0),
            _ => (0, 0, 0),
        })
        .collect()
}

/// A `gvar` of `axes` axes whose shared tuples are the peaks `shared`, and
/// whose glyphs' variation data `glyphs` gives, `None` an empty range; its
/// offsets long (`gvar`, 'gvar header' and 'Shared tuples records').
pub fn gvar_table(axes: u16, shared: &[&[i16]], glyphs: &[Option<Vec<u8>>]) -> Vec<u8> {
    let count = |n: usize| u16::try_from(n).expect("a small table");
    let offset = |n: usize| u32::try_from(n).expect("a small table").to_be_bytes();
    let shared_at = 20 + (glyphs.len() + 1) * 4;
    let array_at = shared_at + shared.len() * usize::from(axes) * 2;
    let mut out = u16s(&[1, 0, axes, count(shared.len())]);
    out.extend(offset(shared_at));
    out.extend(u16s(&[count(glyphs.len()), 1]));
    out.extend(offset(array_at));
    let mut array: Vec<u8> = Vec::new();
    out.extend(offset(0));
    for glyph in glyphs {
        if let Some(data) = glyph {
            array.extend_from_slice(data);
        }
        out.extend(offset(array.len()));
    }
    for peak in shared {
        assert_eq!(peak.len(), usize::from(axes), "a coordinate an axis");
        out.extend(i16s(peak));
    }
    out.extend(array);
    out
}

/// One tuple variation table of a glyph: the shared tuple it names, the
/// points it moves, and their X and Y deltas.
pub type GlyphTuple<'t> = (u16, &'t [u16], &'t [i16], &'t [i16]);

/// One glyph's `GlyphVariationData`: each table names a shared tuple, lists
/// the points it moves as private point numbers — one run of byte
/// differences — and gives their X and Y deltas, each axis one run of words.
pub fn glyph_variation(tuples: &[GlyphTuple<'_>]) -> Vec<u8> {
    let mut headers: Vec<u8> = Vec::new();
    let mut data: Vec<u8> = Vec::new();
    for (shared, points, x, y) in tuples {
        let count = u8::try_from(points.len()).expect("a few points");
        let mut serialized = vec![count, count - 1];
        let mut last = 0u16;
        for point in points.iter() {
            serialized.push(u8::try_from(point - last).expect("a near point"));
            last = *point;
        }
        for deltas in [x, y] {
            let run = u8::try_from(deltas.len() - 1).expect("a few deltas");
            serialized.push(0x40 | run);
            serialized.extend(i16s(deltas));
        }
        let size = u16::try_from(serialized.len()).expect("a small table");
        // PRIVATE_POINT_NUMBERS, and the shared tuple's index.
        headers.extend(u16s(&[size, 0x2000 | *shared]));
        data.extend(serialized);
    }
    let mut out = u16s(&[
        u16::try_from(tuples.len()).expect("a few tables"),
        u16::try_from(4 + headers.len()).expect("small headers"),
    ]);
    out.extend(headers);
    out.extend(data);
    out
}

/// The normalised coordinates of `instance` in `face`'s design space, as
/// FT-05 draws the face there.
pub fn coordinates_of(face: &[u8], instance: &Instance) -> Vec<i16> {
    let sfnt = Sfnt::parse(face).expect("the face is an sfnt");
    let space = DesignSpace::read(&sfnt).expect("a design space FT-05 reads");
    let location = space.location(instance).expect("an instance of the face");
    location.coordinates().to_vec()
}

/// A user instance of the axes given, each a tag and a value in the axis's
/// user scale.
pub fn user(coordinates: &[([u8; 4], f64)]) -> Instance {
    Instance::User(
        coordinates
            .iter()
            .map(|(tag, value)| UserCoordinate::new(*tag, *value))
            .collect(),
    )
}

/// `face` with the tables `dropped` taken out and `added` put in, its sfnt
/// version its own.
pub fn rebuilt(face: &[u8], dropped: &[[u8; 4]], added: Vec<([u8; 4], Vec<u8>)>) -> Vec<u8> {
    let parsed = Sfnt::parse(face).expect("the committed face is an sfnt");
    let mut tables: Vec<([u8; 4], Vec<u8>)> = parsed
        .tags()
        .into_iter()
        .filter(|tag| !dropped.contains(tag))
        .map(|tag| {
            let table = parsed
                .table(u32::from_be_bytes(tag))
                .expect("a table the directory lists");
            (tag, table.to_vec())
        })
        .collect();
    tables.extend(added);
    let mut out = sfnt(tables);
    out[0..4].copy_from_slice(&face[0..4]);
    out
}

/// An sfnt of the tables given, sorted by tag, each table's checksum left
/// zero, which no reader in this repository checks.
pub fn sfnt(mut tables: Vec<([u8; 4], Vec<u8>)>) -> Vec<u8> {
    tables.sort_by_key(|(tag, _)| *tag);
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
    for (tag, table) in &tables {
        out.extend_from_slice(tag);
        out.extend(0u32.to_be_bytes());
        out.extend(u32::try_from(offset).expect("a small face").to_be_bytes());
        out.extend(
            u32::try_from(table.len())
                .expect("a small table")
                .to_be_bytes(),
        );
        let padded = (table.len() + 3) & !3;
        offset += padded;
        body.extend_from_slice(table);
        body.extend(vec![0u8; padded - table.len()]);
    }
    out.extend(body);
    out
}

/// A face for a variable run, described by what it carries; [`Face::build`]
/// writes it.
#[derive(Clone, Debug, Default)]
pub struct Face {
    /// Units per em.
    pub em: u16,
    /// Each glyph's `hmtx` advance, glyph 0 being `.notdef`.
    pub advances: Vec<u16>,
    /// Each character's glyph.
    pub cmap: Vec<(char, u16)>,
    /// The `fvar`, where the face carries one.
    pub fvar: Option<Vec<u8>>,
    pub hvar: Option<Vec<u8>>,
    pub gsub: Option<Vec<u8>>,
    pub gpos: Option<Vec<u8>>,
    pub gdef: Option<Vec<u8>>,
    /// The `JSTF`, where the face carries one.
    pub jstf: Option<Vec<u8>>,
}

impl Face {
    /// A face of `glyphs` glyphs at 1000 units per em, each 500 wide,
    /// mapping `cmap`, with no variation and no layout tables.
    pub fn new(glyphs: u16, cmap: &[(char, u16)]) -> Face {
        Face {
            em: 1000,
            advances: vec![500; usize::from(glyphs)],
            cmap: cmap.to_vec(),
            ..Face::default()
        }
    }

    pub fn glyph(&self, c: char) -> u16 {
        self.cmap
            .iter()
            .find(|(of, _)| *of == c)
            .map(|(_, glyph)| *glyph)
            .expect("a character the face maps")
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

        for (tag, table) in [
            (*b"fvar", &self.fvar),
            (*b"HVAR", &self.hvar),
            (*b"GDEF", &self.gdef),
            (*b"GSUB", &self.gsub),
            (*b"GPOS", &self.gpos),
            (*b"JSTF", &self.jstf),
        ] {
            if let Some(table) = table {
                tables.push((tag, table.clone()));
            }
        }
        sfnt(tables)
    }
}
