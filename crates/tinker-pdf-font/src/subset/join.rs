//! The `glyf` half of [`crate::unite`]: the glyphs of several faces at the
//! numbers of one.

use std::collections::{BTreeMap, BTreeSet};

use super::{
    assemble, be16, close_over_components, cmap_table, component_records, format_12, format_4,
    format_6, glyph_range, Run, KEEP, TAG_GLYF, TAG_HEAD, TAG_LOCA,
};
use crate::sfnt::Sfnt;
use crate::unite::{Part, UnionRefusal};

const TAG_MAXP: u32 = 0x6D61_7870;
const TAG_HHEA: u32 = 0x6868_6561;
const TAG_HMTX: u32 = 0x686D_7478;
const TAG_CMAP: u32 = 0x636D_6170;
const TAG_OS2: u32 = 0x4F53_2F32;
/// `cvt `, `fpgm` and `prep`: what a glyph's instructions run on.
const HINTING: [u32; 3] = [0x6376_7420, 0x6670_676D, 0x7072_6570];

/// The most codes of glyphs that are drawn a subtable may have (ruling 1): as
/// many as there are glyphs to find.
const MAX_CODES: usize = 1 << 16;

/// A glyph as a face describes it: its `glyf` entry and its `hmtx` one. Two are
/// one where they differ in nothing but the zeros an entry is padded with.
#[derive(Clone, Debug)]
struct Glyph {
    entry: Vec<u8>,
    advance: u16,
    bearing: i16,
}

impl Glyph {
    /// The entry less up to three zeros at its end, which is what it may be
    /// padded with, and the metrics.
    fn key(&self) -> (&[u8], u16, i16) {
        let zeros = self.entry.iter().rev().take(3);
        let padded = zeros.take_while(|byte| **byte == 0).count();
        let entry = self.entry.get(..self.entry.len() - padded);
        (entry.unwrap_or_default(), self.advance, self.bearing)
    }

    /// The same glyph where its components are at other numbers; `None` where
    /// one of them has no place yet.
    fn built_of(&self, places: &BTreeMap<u16, u16>) -> Option<Glyph> {
        let mut built = self.clone();
        for at in component_records(&self.entry).0 {
            let place = places.get(&be16(&self.entry, at)?)?;
            let number = built.entry.get_mut(at..at + 2)?;
            number.copy_from_slice(&place.to_be_bytes());
        }
        Some(built)
    }
}

impl PartialEq for Glyph {
    fn eq(&self, other: &Glyph) -> bool {
        self.key() == other.key()
    }
}

impl Eq for Glyph {}

impl PartialOrd for Glyph {
    fn partial_cmp(&self, other: &Glyph) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Glyph {
    fn cmp(&self, other: &Glyph) -> core::cmp::Ordering {
        self.key().cmp(&other.key())
    }
}

/// The codes of a `cmap`, by the platform and the encoding of its subtables.
type Codes = BTreeMap<(u16, u16), BTreeMap<u32, u16>>;

#[derive(Clone, Debug)]
enum Cmap<'a> {
    /// The table of this face, which is that of every part read by code, and
    /// none of whose glyphs has moved.
    Of(Sfnt<'a>),
    /// The codes of the parts read by code that find a glyph drawn in them.
    Joined(Codes),
}

/// The glyphs of a `glyf` face that is being made of several.
#[derive(Clone, Debug)]
pub(crate) struct Numbers<'a> {
    first: Sfnt<'a>,
    /// How many glyphs there are, those nothing draws among them.
    count: u16,
    drawn: BTreeMap<u16, Glyph>,
    /// Where each glyph is that is drawn, `.notdef` aside: a font that finds
    /// it has found nothing.
    at: BTreeMap<Glyph, u16>,
    cmap: Cmap<'a>,
    /// The numbers of the glyphs that are drawn through a part read by code.
    coded: BTreeSet<u16>,
    extent: Vec<Bound>,
}

/// A number that a face states of all its glyphs together, and that is the
/// least of what they have, or the most.
#[derive(Clone, Copy, Debug)]
struct Bound {
    table: u32,
    at: usize,
    value: i32,
    is_least: bool,
}

/// What a face states of its glyphs together: the limits of `maxp` past the
/// count, the box of `head`, and `hhea`'s widest advance, its least bearings and
/// how far right a glyph reaches.
fn extent_of(face: &Sfnt<'_>) -> Option<Vec<Bound>> {
    let limits = face.table(TAG_MAXP)?.len() / 2;
    // (table, field, whether it may be below 0, whether it is the least)
    let mut fields: Vec<(u32, usize, bool, bool)> = vec![
        (TAG_HEAD, 36, true, true),
        (TAG_HEAD, 38, true, true),
        (TAG_HEAD, 40, true, false),
        (TAG_HEAD, 42, true, false),
        (TAG_HHEA, 10, false, false),
        (TAG_HHEA, 12, true, true),
        (TAG_HHEA, 14, true, true),
        (TAG_HHEA, 16, true, false),
    ];
    fields.extend((3..limits).map(|field| (TAG_MAXP, field * 2, false, false)));
    let mut out = Vec::with_capacity(fields.len());
    for (table, at, is_signed, is_least) in fields {
        let value = be16(face.table(table)?, at)?;
        let value = if is_signed {
            i32::from(value as i16)
        } else {
            i32::from(value)
        };
        out.push(Bound {
            table,
            at,
            value,
            is_least,
        });
    }
    Some(out)
}

/// Whether the glyphs of two faces lean on the same: `head`'s flags and units
/// per em, the version of `maxp`, the line metrics of `hhea` and `OS/2`, and
/// the tables that hinting runs on.
fn leans_alike(a: &Sfnt<'_>, b: &Sfnt<'_>) -> bool {
    let same = |tag: u32, from: usize, to: usize| {
        let field = |face: &Sfnt<'_>| face.table(tag)?.get(from..to).map(<[u8]>::to_vec);
        field(a) == field(b)
    };
    same(TAG_HEAD, 16, 20)
        && same(TAG_MAXP, 0, 4)
        && same(TAG_HHEA, 4, 10)
        && same(TAG_OS2, 68, 78)
        && HINTING.iter().all(|&tag| a.table(tag) == b.table(tag))
}

/// The glyphs asked for and what they are built of, or `None` where one of them
/// is not there whole.
fn described(face: &Sfnt<'_>, glyphs: &BTreeSet<u16>) -> Option<BTreeMap<u16, Glyph>> {
    let glyf = face.table(TAG_GLYF)?;
    let count = face.glyph_count()?;
    let mut all = glyphs.clone();
    close_over_components(face, &mut all);
    let mut out = BTreeMap::new();
    for &number in &all {
        let (start, end) = glyph_range(face, number).filter(|_| number < count)?;
        let entry = glyf.get(start..end)?.to_vec();
        let (records, ended) = component_records(&entry);
        let has = |at: &usize| be16(&entry, *at).is_some_and(|component| all.contains(&component));
        if !(ended && records.iter().all(has)) {
            return None;
        }
        let glyph = Glyph {
            entry,
            advance: face.advance(number)?,
            bearing: face.left_side_bearing(number)?,
        };
        out.insert(number, glyph);
    }
    Some(out)
}

/// The codes of `face`'s `cmap` whose glyphs have a `place`, at those: of the
/// subtables a font's codes are looked up in, the first of each kind.
fn codes_of(face: &Sfnt<'_>, place: impl Fn(u16) -> Option<u16>) -> Result<Codes, UnionRefusal> {
    let mut codes = Codes::new();
    for ((platform, encoding), subtable) in face.text_subtables() {
        // The encodings of the Unicode platform differ in how old they are.
        let kind = (platform, if platform == 0 { 3 } else { encoding });
        let of = crate::sfnt::codes_of(subtable).into_iter();
        let of = crate::sort::map(of.filter_map(|(code, glyph)| Some((code, place(glyph)?))));
        if of.len() > MAX_CODES {
            return Err(UnionRefusal::TooLarge);
        }
        codes.insert(kind, of);
    }
    Ok(codes)
}

impl<'a> Numbers<'a> {
    /// One face, whose glyphs stay at their numbers.
    pub(crate) fn of(part: Part<'a>) -> Result<(Numbers<'a>, BTreeMap<u16, u16>), UnionRefusal> {
        let format = UnionRefusal::Format;
        let first = Sfnt::parse(part.program).ok_or(format)?;
        if first.table(TAG_LOCA).is_none() || first.table(TAG_HMTX).is_none() {
            return Err(format);
        }
        // `.notdef` is what a reader draws for whatever a font has no glyph
        // for, so it is taken whether a page shows it or not.
        let mut glyphs = part.glyphs.clone();
        glyphs.insert(0);
        let drawn = described(&first, &glyphs).ok_or(format)?;
        let places = crate::sort::map(drawn.keys().map(|number| (*number, *number)));
        let mut at = BTreeMap::new();
        for (number, glyph) in drawn.iter().filter(|(number, _)| **number != 0) {
            at.entry(glyph.clone()).or_insert(*number);
        }
        let held = Numbers {
            count: first.glyph_count().ok_or(format)?,
            extent: extent_of(&first).ok_or(format)?,
            cmap: Cmap::Of(first.clone()),
            coded: match part.by_code {
                true => crate::sort::set(drawn.keys().copied()),
                false => BTreeSet::new(),
            },
            first,
            drawn,
            at,
        };
        Ok((held, places))
    }

    /// Takes the glyphs of one more face, and says where each is.
    pub(crate) fn join(&mut self, part: Part<'a>) -> Result<BTreeMap<u16, u16>, UnionRefusal> {
        let format = UnionRefusal::Format;
        let face = Sfnt::parse(part.program).ok_or(format)?;
        let drawn = described(&face, part.glyphs).ok_or(format)?;
        let extent = extent_of(&face).ok_or(format)?;
        if !leans_alike(&self.first, &face) || extent.len() != self.extent.len() {
            return Err(UnionRefusal::Unlike);
        }
        // Every glyph at its own number, where none of those is another glyph's.
        let is_free = |(number, glyph): (&u16, &Glyph)| {
            let held = self.drawn.get(number);
            held.is_none_or(|held| held == glyph)
        };
        let (places, count) = if drawn.iter().all(is_free) {
            let count = face.glyph_count().ok_or(format)?;
            let places = crate::sort::map(drawn.keys().map(|number| (*number, *number)));
            (places, self.count.max(count))
        } else {
            self.places_of(&drawn)?
        };
        let cmap = match part.by_code {
            true => self.codes_with(&face, &places)?,
            false => None,
        };

        // Nothing is refused from here on.
        for (number, glyph) in &drawn {
            let (Some(&place), Some(glyph)) = (places.get(number), glyph.built_of(&places)) else {
                continue;
            };
            if place != 0 {
                self.at.entry(glyph.clone()).or_insert(place);
            }
            self.drawn.entry(place).or_insert(glyph);
        }
        if let Some(cmap) = cmap {
            self.cmap = cmap;
        }
        if part.by_code {
            self.coded.extend(places.values().copied());
        }
        for (held, other) in self.extent.iter_mut().zip(extent) {
            held.value = if held.is_least {
                held.value.min(other.value)
            } else {
                held.value.max(other.value)
            };
        }
        self.count = count;
        Ok(places)
    }

    /// Where glyphs go that cannot stay at their numbers: where the same one
    /// is, or past the last number there is. `.notdef` stays or is refused: a
    /// reader draws glyph 0 for what a font finds no glyph for, and another there
    /// is none. A composite waits for the glyphs it is built of, whose places are
    /// part of what it says.
    fn places_of(
        &self,
        drawn: &BTreeMap<u16, Glyph>,
    ) -> Result<(BTreeMap<u16, u16>, u16), UnionRefusal> {
        let mut places = BTreeMap::new();
        let mut added: BTreeMap<Glyph, u16> = BTreeMap::new();
        let mut count = self.count;
        let mut waiting: Vec<(u16, &Glyph)> = Vec::with_capacity(drawn.len());
        waiting.extend(drawn.iter().map(|(number, glyph)| (*number, glyph)));
        while !waiting.is_empty() {
            let mut left = Vec::new();
            for &(number, glyph) in &waiting {
                let Some(built) = glyph.built_of(&places) else {
                    left.push((number, glyph));
                    continue;
                };
                let held = match number {
                    0 if self.drawn.get(&0) != Some(&built) => return Err(UnionRefusal::Glyph),
                    0 => Some(&0),
                    _ => self.at.get(&built).or_else(|| added.get(&built)),
                };
                let place = match held {
                    Some(place) => *place,
                    None => {
                        let place = count;
                        count = count.checked_add(1).ok_or(UnionRefusal::TooLarge)?;
                        added.insert(built, place);
                        place
                    }
                };
                places.insert(number, place);
            }
            // Glyphs that are built of one another are none.
            if left.len() == waiting.len() {
                return Err(UnionRefusal::Format);
            }
            waiting = left;
        }
        Ok((places, count))
    }

    /// The `cmap` with the codes of one more part, whose glyphs are at `places`;
    /// `None` where it is the one there is.
    fn codes_with(
        &self,
        face: &Sfnt<'a>,
        places: &BTreeMap<u16, u16>,
    ) -> Result<Option<Cmap<'a>>, UnionRefusal> {
        let stay = places.iter().all(|(number, place)| number == place);
        let held = match &self.cmap {
            _ if self.coded.is_empty() && stay => return Ok(Some(Cmap::Of(face.clone()))),
            _ if self.coded.is_empty() => None,
            Cmap::Of(held) if stay && held.table(TAG_CMAP) == face.table(TAG_CMAP) => {
                return Ok(None)
            }
            Cmap::Of(held) => Some(codes_of(held, |glyph| self.coded.get(&glyph).copied())?),
            Cmap::Joined(held) => Some(held.clone()),
        };
        let codes = codes_of(face, |glyph| places.get(&glyph).copied())?;
        let Some(mut joined) = held else {
            return Ok(Some(Cmap::Joined(codes)));
        };
        // Which subtable a reader asks turns on which there are.
        if !joined.keys().eq(codes.keys()) {
            return Err(UnionRefusal::Code);
        }
        for (kind, codes) in codes {
            let held = joined.entry(kind).or_default();
            for (code, glyph) in codes {
                if *held.entry(code).or_insert(glyph) != glyph {
                    return Err(UnionRefusal::Code);
                }
            }
        }
        Ok(Some(Cmap::Joined(joined)))
    }

    /// The face.
    pub(crate) fn finish(&self) -> Option<Vec<u8>> {
        let mut glyf: Vec<u8> = Vec::new();
        let mut loca: Vec<u8> = Vec::with_capacity((usize::from(self.count) + 1) * 4);
        for number in 0..self.count {
            loca.extend_from_slice(&u32::try_from(glyf.len()).ok()?.to_be_bytes());
            if let Some(glyph) = self.drawn.get(&number) {
                glyf.extend_from_slice(&glyph.entry);
                glyf.resize(glyf.len().next_multiple_of(4), 0);
            }
        }
        loca.extend_from_slice(&u32::try_from(glyf.len()).ok()?.to_be_bytes());
        let (hmtx, long) = self.metrics()?;

        let mut tables: Vec<(u32, Vec<u8>)> = Vec::new();
        for &tag in KEEP {
            let own = self.first.table(tag);
            let mut data = match (tag, &self.cmap) {
                (TAG_GLYF, _) => glyf.clone(),
                (TAG_LOCA, _) => loca.clone(),
                (TAG_HMTX, _) => hmtx.clone(),
                (TAG_CMAP, Cmap::Joined(codes)) => written(codes)?,
                (TAG_CMAP, Cmap::Of(face)) => match face.table(TAG_CMAP) {
                    Some(table) => table.to_vec(),
                    None => continue,
                },
                _ => match own {
                    Some(table) => table.to_vec(),
                    None => continue,
                },
            };
            let mut set = |at: usize, value: u16| {
                let field = data.get_mut(at..at + 2)?;
                field.copy_from_slice(&value.to_be_bytes());
                Some(())
            };
            for bound in self.extent.iter().filter(|bound| bound.table == tag) {
                set(bound.at, bound.value as u16)?;
            }
            match tag {
                TAG_HHEA => set(34, long)?,
                TAG_MAXP => set(4, self.count)?,
                TAG_HEAD => {
                    // `assemble` states the sum over the file, over this at 0.
                    set(8, 0)?;
                    set(10, 0)?;
                    // `loca` above is of the long form.
                    set(50, 1)?;
                }
                _ => {}
            }
            tables.push((tag, data));
        }
        crate::sort::by_key(&mut tables, |(tag, _)| *tag);
        Some(assemble(self.first.version(), &tables))
    }

    /// `hmtx`, and how many of its entries have an advance of their own: the
    /// first face's where that has the metrics of every glyph.
    fn metrics(&self) -> Option<(Vec<u8>, u16)> {
        let had = self.first.glyph_count()?;
        let own = |number: u16| {
            let advance = self.first.advance(number).filter(|_| number < had);
            (
                advance.unwrap_or(0),
                self.first.left_side_bearing(number).unwrap_or(0),
            )
        };
        let of = |glyph: &Glyph| (glyph.advance, glyph.bearing);
        if self.count == had
            && self
                .drawn
                .iter()
                .all(|(number, glyph)| own(*number) == of(glyph))
        {
            let long = be16(self.first.table(TAG_HHEA)?, 34)?;
            return Some((self.first.table(TAG_HMTX)?.to_vec(), long));
        }
        let mut metrics: Vec<(u16, i16)> = Vec::with_capacity(usize::from(self.count));
        for number in 0..self.count {
            metrics.push(self.drawn.get(&number).map_or_else(|| own(number), of));
        }
        // The advances past the last full entry are that entry's.
        let mut long = metrics.len();
        while long > 1 && metrics.get(long - 1)?.0 == metrics.get(long - 2)?.0 {
            long -= 1;
        }
        let mut hmtx: Vec<u8> = Vec::with_capacity(metrics.len() * 4);
        for (at, (advance, bearing)) in metrics.iter().enumerate() {
            if at < long {
                hmtx.extend_from_slice(&advance.to_be_bytes());
            }
            hmtx.extend_from_slice(&bearing.to_be_bytes());
        }
        Some((hmtx, u16::try_from(long).ok()?))
    }
}

/// A `cmap` of `codes`, each kind's in the form of subtable it is written in: a
/// Macintosh one trimmed to its codes, one that reaches past the basic plane in
/// groups, and another in segments. `None` where the form does not hold them.
fn written(codes: &Codes) -> Option<Vec<u8>> {
    let mut subtables = Vec::new();
    for (&(platform, encoding), codes) in codes {
        // The codes that follow one another and whose glyphs do.
        let mut runs: Vec<Run> = Vec::new();
        for (&code, &glyph) in codes {
            match runs.last_mut() {
                Some((first, more, of))
                    if code == *first + *more + 1
                        && u32::from(glyph) == u32::from(*of) + *more + 1 =>
                {
                    *more += 1;
                }
                _ => runs.push((code, 0, glyph)),
            }
        }
        let is_past = runs
            .last()
            .is_some_and(|(first, more, _)| first + more > 0xFFFF);
        let (encoding, subtable) = match platform {
            1 => (encoding, format_6(codes)?),
            0 if is_past => (4, format_12(&runs)?),
            3 if encoding == 10 => (encoding, format_12(&runs)?),
            _ => (encoding, format_4(&runs)?),
        };
        subtables.push((platform, encoding, subtable));
    }
    Some(cmap_table(&subtables))
}
