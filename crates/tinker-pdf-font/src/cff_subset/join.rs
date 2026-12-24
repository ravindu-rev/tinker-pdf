//! The CFF half of [`crate::unite`]: the glyphs of several programs at the
//! numbers one of them has for their names, or for their CIDs.

use std::collections::{BTreeMap, BTreeSet};

use super::{
    charset_span, encoding_span, flatten, lay_out, read_private, usize_from, width_site,
    with_width, write_index, write_private, Laid, Placed, WidthSite,
};
use crate::cff::{dict_get, parse_dict, read_fd_select, Cff, Index, STANDARD_STRINGS};
use crate::type1_to_cff::charset_table;
use crate::unite::{Part, UnionRefusal};

/// A DICT as it was read: each operator and its operands.
type Dict = Vec<(u16, Vec<f64>)>;

/// The operators of a Private DICT that [`Names`] states itself or has no use
/// for: `Subrs`, `defaultWidthX` and `nominalWidthX`.
const OWN: [u16; 3] = [19, 20, 21];
/// The Top DICT's operators that say how a charstring is read and drawn:
/// `PaintType`, `CharstringType`, `FontMatrix` and `StrokeWidth`.
const DRAWING: [u16; 4] = [0x0C05, 0x0C06, 0x0C07, 0x0C08];
const FONT_BBOX: u16 = 5;
const FONT_MATRIX: u16 = 0x0C07;
const CHARSTRING_TYPE: u16 = 0x0C06;
const CID_COUNT: u16 = 0x0C22;
const FD_ARRAY: u16 = 0x0C24;
const FD_SELECT: u16 = 0x0C25;
/// The operators of a Font DICT that name a string: `version`, `Notice`,
/// `FullName`, `FamilyName`, `Weight`, `Copyright`, `PostScript`,
/// `BaseFontName` and `FontName`.
const NAMING: [u16; 9] = [0, 1, 2, 3, 4, 0x0C00, 0x0C15, 0x0C16, 0x0C26];

/// How long the flattened charstrings of a part may be together, in programs of
/// its length: a program that inlines its subroutines is longer than it was, and
/// one that was made to be is no part (ruling 1).
const MOST_FLATTENED: usize = 8;

/// The most glyphs a program numbers.
const MAX_GLYPHS: usize = 65_535;

/// A glyph with its subroutines inlined and its width apart, so that two of
/// them are one whatever width their programs take for granted.
#[derive(Clone, Debug, PartialEq)]
struct Glyph {
    body: Vec<u8>,
    advance: f64,
    /// Which of [`Names::fonts`] it is of.
    font: usize,
}

/// A Font DICT and its Private DICT; of a program whose glyphs have names, the
/// one Private DICT it has, and no Font DICT.
#[derive(Clone, Debug)]
struct Font {
    dict: Dict,
    private: Option<Dict>,
}

impl Font {
    /// Whether the glyphs of two lean on the same: the matrix and every private
    /// value but the widths, which a glyph here states itself.
    fn leans_as(&self, other: &Font) -> bool {
        let values = |font: &Font| -> Option<Dict> {
            let private = font.private.as_ref()?.iter();
            Some(
                private
                    .filter(|(op, _)| !OWN.contains(op))
                    .cloned()
                    .collect(),
            )
        };
        dict_get(&self.dict, FONT_MATRIX) == dict_get(&other.dict, FONT_MATRIX)
            && values(self) == values(other)
    }

    /// `defaultWidthX` and `nominalWidthX`.
    fn widths(&self) -> (f64, f64) {
        let of = |op: u16| {
            let private = self.private.as_ref()?;
            dict_get(private, op)?.first().copied()
        };
        (of(20).unwrap_or(0.0), of(21).unwrap_or(0.0))
    }
}

/// A program read for its parts.
#[derive(Clone, Debug)]
struct Program<'a> {
    data: &'a [u8],
    cff: Cff<'a>,
    /// The Name INDEX, as it is in the program.
    names: &'a [u8],
    top: Dict,
    strings: Vec<Vec<u8>>,
    fonts: Vec<Font>,
    /// Which of `fonts` each glyph is of, in a CID-keyed program.
    select: Vec<u8>,
}

impl<'a> Program<'a> {
    fn read(data: &'a [u8]) -> Option<Program<'a>> {
        let cff = Cff::parse(data)?;
        let header = usize::from(*data.get(2)?);
        let (_, names_end) = Index::parse(data, header)?;
        let (tops, top_end) = Index::parse(data, names_end)?;
        let (strings, _) = Index::parse(data, top_end)?;
        let top = parse_dict(tops.get(0)?);
        let first = |op: u16| dict_get(&top, op).and_then(<[f64]>::first).copied();
        if first(CHARSTRING_TYPE).is_some_and(|kind| kind != 2.0) {
            return None;
        }
        let private = |dict: &Dict| read_private(data, dict).map(|private| private.dict);

        let (mut fonts, mut select) = (Vec::new(), Vec::new());
        if cff.is_cid() {
            let (dicts, _) = Index::parse(data, usize_from(first(FD_ARRAY)?)?)?;
            for at in 0..dicts.len() {
                let dict = parse_dict(dicts.get(at)?);
                fonts.push(Font {
                    private: private(&dict),
                    dict,
                });
            }
            select = read_fd_select(data, first(FD_SELECT)?, cff.glyph_count());
        } else {
            fonts.push(Font {
                private: private(&top),
                dict: Dict::new(),
            });
        }
        let strings = (0..strings.len()).map(|at| strings.get(at).map(<[u8]>::to_vec));
        Some(Program {
            names: data.get(header..names_end)?,
            strings: strings.collect::<Option<_>>()?,
            data,
            cff,
            top,
            fonts,
            select,
        })
    }

    /// Which of its fonts a glyph is of.
    fn font_of(&self, glyph: u16) -> Option<usize> {
        if !self.cff.is_cid() {
            return Some(0);
        }
        let font = usize::from(*self.select.get(usize::from(glyph))?);
        (font < self.fonts.len()).then_some(font)
    }

    /// The string a SID names.
    fn string(&self, sid: f64) -> Option<&[u8]> {
        let sid = usize_from(sid)?;
        match STANDARD_STRINGS.get(sid) {
            Some(standard) => Some(standard.as_bytes()),
            None => Some(self.strings.get(sid - STANDARD_STRINGS.len())?),
        }
    }

    /// Whether the glyphs of two programs lean on the same, but for the fonts
    /// that each of them is of.
    fn leans_as(&self, other: &Program<'_>) -> bool {
        self.cff.is_cid() == other.cff.is_cid()
            && self.cff.registry_ordering() == other.cff.registry_ordering()
            && DRAWING
                .iter()
                .all(|op| dict_get(&self.top, *op) == dict_get(&other.top, *op))
    }

    /// Each glyph asked for and those it is built of, its calls inlined and its
    /// width apart: by its number, with the name or the CID a font finds it by.
    fn drawn(&self, glyphs: &BTreeSet<u16>) -> Option<Vec<(u16, Id, Glyph)>> {
        let count = self.cff.glyph_count();
        if glyphs.iter().any(|glyph| usize::from(*glyph) >= count) {
            return None;
        }
        let most = self.data.len().saturating_mul(MOST_FLATTENED);
        let flat = flatten(&self.cff, most, glyphs).ok()?;
        // One the program has no charstring for is passed over there.
        if flat.charstrings.len() != flat.keep.len() {
            return None;
        }
        let mut out = Vec::with_capacity(flat.charstrings.len());
        for (number, mut body) in flat.charstrings {
            // Flattened along with any, and drawn by nothing unless it is asked for.
            if number == 0 && !glyphs.contains(&0) {
                continue;
            }
            if let WidthSite::Stated(start, end) = width_site(&body)? {
                body.drain(start..end);
            }
            let id = match self.cff.cid_for_gid(number) {
                Some(cid) => Id::Cid(cid),
                None => Id::Name(self.cff.glyph_name(number)?.as_bytes().to_vec()),
            };
            let glyph = Glyph {
                body,
                advance: self.cff.advance(number)?,
                font: self.font_of(number)?,
            };
            out.push((number, id, glyph));
        }
        Some(out)
    }
}

/// What a font finds a glyph by.
enum Id {
    Name(Vec<u8>),
    Cid(u16),
}

/// The strings of a program, and those added to it: a SID each.
#[derive(Clone, Debug)]
struct Strings {
    own: Vec<Vec<u8>>,
    at: BTreeMap<Vec<u8>, u16>,
}

impl Strings {
    fn of(own: Vec<Vec<u8>>) -> Strings {
        let mut at = BTreeMap::new();
        let standard = STANDARD_STRINGS.iter().map(|name| name.as_bytes());
        for (sid, name) in standard.chain(own.iter().map(Vec::as_slice)).enumerate() {
            if let Ok(sid) = u16::try_from(sid) {
                at.entry(name.to_vec()).or_insert(sid);
            }
        }
        Strings { own, at }
    }

    fn sid(&mut self, name: &[u8]) -> Result<u16, UnionRefusal> {
        if let Some(sid) = self.at.get(name) {
            return Ok(*sid);
        }
        let sid = u16::try_from(STANDARD_STRINGS.len() + self.own.len());
        let sid = sid.map_err(|_| UnionRefusal::TooLarge)?;
        self.own.push(name.to_vec());
        self.at.insert(name.to_vec(), sid);
        Ok(sid)
    }
}

/// The glyphs of a CFF that is being made of several.
#[derive(Clone, Debug)]
pub(crate) struct Names<'a> {
    first: Program<'a>,
    strings: Strings,
    /// The SID or the CID of each glyph.
    ids: Vec<u16>,
    /// The first glyph of each of those.
    at: BTreeMap<u16, u16>,
    drawn: BTreeMap<u16, Glyph>,
    fonts: Vec<Font>,
    /// The codes of the parts read by code that find a glyph drawn in them.
    codes: BTreeMap<u8, u16>,
    /// `FontBBox`, and `CIDCount`, the most of any part's.
    bbox: Option<Vec<f64>>,
    cids: Option<f64>,
}

impl<'a> Names<'a> {
    /// One program, whose glyphs stay at their numbers. `is_fixed` as in
    /// [`Names::join`].
    pub(crate) fn of(
        part: Part<'a>,
        is_fixed: bool,
    ) -> Result<(Names<'a>, BTreeMap<u16, u16>), UnionRefusal> {
        let format = UnionRefusal::Format;
        let first = Program::read(part.program).ok_or(format)?;
        let mut strings = Strings::of(first.strings.clone());
        let (mut ids, mut at) = (Vec::new(), BTreeMap::new());
        for glyph in 0..first.cff.glyph_count() {
            let number = u16::try_from(glyph).map_err(|_| UnionRefusal::TooLarge)?;
            let id = match first.cff.cid_for_gid(number) {
                Some(cid) => cid,
                None => {
                    let name = first.cff.glyph_name(number).ok_or(format)?;
                    strings.sid(name.as_bytes())?
                }
            };
            ids.push(id);
            at.entry(id).or_insert(number);
        }
        let mut held = Names {
            strings,
            ids,
            at,
            drawn: BTreeMap::new(),
            fonts: first.fonts.clone(),
            codes: BTreeMap::new(),
            bbox: dict_get(&first.top, FONT_BBOX).map(<[f64]>::to_vec),
            cids: dict_get(&first.top, CID_COUNT)
                .and_then(<[f64]>::first)
                .copied(),
            first,
        };
        // `.notdef` is what a reader draws for whatever a font has no glyph
        // for, so it is taken whether a page shows it or not.
        let mut glyphs = part.glyphs.clone();
        glyphs.insert(0);
        let places = held.take(part.program, &glyphs, part.by_code, is_fixed)?;
        Ok((held, places))
    }

    /// Takes the glyphs of one more program, and says where each is: where its
    /// name or its CID is, or past the last glyph there is. `is_fixed` where
    /// none may be anywhere but at its own number.
    pub(crate) fn join(
        &mut self,
        part: Part<'a>,
        is_fixed: bool,
    ) -> Result<BTreeMap<u16, u16>, UnionRefusal> {
        self.take(part.program, part.glyphs, part.by_code, is_fixed)
    }

    fn take(
        &mut self,
        program: &'a [u8],
        glyphs: &BTreeSet<u16>,
        by_code: bool,
        is_fixed: bool,
    ) -> Result<BTreeMap<u16, u16>, UnionRefusal> {
        let other = Program::read(program).ok_or(UnionRefusal::Format)?;
        if !self.first.leans_as(&other) {
            return Err(UnionRefusal::Unlike);
        }
        let drawn = other.drawn(glyphs).ok_or(UnionRefusal::Format)?;

        // What is added, apart from what there is until nothing is refused any more.
        let mut strings = Added::of(&self.strings);
        let mut fonts: Vec<Font> = Vec::new();
        let mut font_at: BTreeMap<usize, usize> = BTreeMap::new();
        let mut ids: Vec<u16> = Vec::new();
        let mut at: BTreeMap<u16, u16> = BTreeMap::new();
        let mut taken: BTreeMap<u16, Glyph> = BTreeMap::new();
        let mut places: BTreeMap<u16, u16> = BTreeMap::new();
        for (number, id, mut glyph) in drawn {
            let font = match font_at.get(&glyph.font) {
                Some(font) => *font,
                None => {
                    let own = other.fonts.get(glyph.font).ok_or(UnionRefusal::Format)?;
                    let mut held = self.fonts.iter().chain(&fonts);
                    let font = match held.position(|held| held.leans_as(own)) {
                        Some(font) => font,
                        None if !self.first.cff.is_cid() => return Err(UnionRefusal::Unlike),
                        None => {
                            fonts.push(strings.font(own, &other)?);
                            self.fonts.len() + fonts.len() - 1
                        }
                    };
                    font_at.insert(glyph.font, font);
                    font
                }
            };
            // An FDSelect has a byte for it.
            if font > usize::from(u8::MAX) {
                return Err(UnionRefusal::TooLarge);
            }
            glyph.font = font;
            let id = match id {
                Id::Cid(cid) => cid,
                Id::Name(name) => strings.sid(&name)?,
            };
            let place = match self.at.get(&id).or_else(|| at.get(&id)) {
                Some(place) => *place,
                None => {
                    let place = self.ids.len() + ids.len();
                    if place >= MAX_GLYPHS {
                        return Err(UnionRefusal::TooLarge);
                    }
                    let place = place as u16;
                    ids.push(id);
                    at.insert(id, place);
                    place
                }
            };
            if is_fixed && place != number {
                return Err(UnionRefusal::Moved);
            }
            match self.drawn.get(&place).or_else(|| taken.get(&place)) {
                Some(held) if *held != glyph => return Err(UnionRefusal::Glyph),
                Some(_) => {}
                None => {
                    taken.insert(place, glyph);
                }
            }
            places.insert(number, place);
        }
        let mut codes = BTreeMap::new();
        for code in (0..=u8::MAX).filter(|_| by_code) {
            let glyph = other.cff.gid_for_code(code);
            let Some(place) = glyph.and_then(|glyph| places.get(&glyph)) else {
                continue;
            };
            if self.codes.get(&code).is_some_and(|held| held != place) {
                return Err(UnionRefusal::Code);
            }
            codes.insert(code, *place);
        }

        // Nothing is refused from here on.
        let (own, named) = strings.done();
        self.strings.own.extend(own);
        self.strings.at.extend(named);
        self.fonts.extend(fonts);
        self.ids.extend(ids);
        self.at.extend(at);
        self.drawn.extend(taken);
        self.codes.extend(codes);
        if let (Some(held), Some(bbox)) = (&mut self.bbox, dict_get(&other.top, FONT_BBOX)) {
            for (at, (held, bound)) in held.iter_mut().zip(bbox).enumerate() {
                *held = if at < 2 {
                    held.min(*bound)
                } else {
                    held.max(*bound)
                };
            }
        }
        let cids = dict_get(&other.top, CID_COUNT).and_then(<[f64]>::first);
        if let Some(cids) = cids {
            self.cids = Some(self.cids.map_or(*cids, |held| held.max(*cids)));
        }
        Ok(places)
    }

    /// The program: its glyphs without subroutines, its strings and its DICTs
    /// the first part's with what the others add.
    pub(crate) fn finish(&self) -> Option<Vec<u8>> {
        let first = &self.first;
        let mut charstrings: Vec<Vec<u8>> = Vec::with_capacity(self.ids.len());
        for number in 0..self.ids.len() {
            let glyph = self.drawn.get(&u16::try_from(number).ok()?);
            charstrings.push(match glyph {
                // Nothing draws it: a charstring that ends.
                None => vec![14],
                Some(glyph) => {
                    let (default, nominal) = self.fonts.get(glyph.font)?.widths();
                    if glyph.advance == default {
                        glyph.body.clone()
                    } else {
                        with_width(&glyph.body, glyph.advance - nominal)?
                    }
                }
            });
        }

        let mut top = first.top.clone();
        for (op, operands) in &mut top {
            match (*op, &self.bbox, self.cids) {
                (FONT_BBOX, Some(bbox), _) => operands.clone_from(bbox),
                (CID_COUNT, _, Some(cids)) => *operands = vec![cids],
                _ => {}
            }
        }
        if let (None, Some(cids)) = (dict_get(&top, CID_COUNT), self.cids) {
            top.push((CID_COUNT, vec![cids]));
        }

        let stated = |op: u16| dict_get(&top, op).and_then(<[f64]>::first).copied();
        let count = first.cff.glyph_count();
        let charset;
        let charset = if self.ids.len() == count {
            match usize_from(stated(15).unwrap_or(0.0))? {
                at @ 0..=2 => Placed::Predefined(at as i32),
                at => Placed::Table(
                    first
                        .data
                        .get(at..at + charset_span(first.data, at, count)?)?,
                ),
            }
        } else {
            charset = charset_table(self.ids.get(1..)?);
            Placed::Table(&charset)
        };
        let encoding;
        let is_as_it_was =
            |(code, glyph): (&u8, &u16)| first.cff.gid_for_code(*code) == Some(*glyph);
        let encoding = if first.cff.is_cid() || self.codes.iter().all(is_as_it_was) {
            match usize_from(stated(16).unwrap_or(0.0))? {
                at @ (0 | 1) => Placed::Predefined(at as i32),
                at => Placed::Table(first.data.get(at..at + encoding_span(first.data, at)?)?),
            }
        } else {
            encoding = self.encoding()?;
            Placed::Table(&encoding)
        };

        let is_cid = first.cff.is_cid();
        let mut select = Vec::with_capacity(self.ids.len());
        for number in (0..self.ids.len()).filter(|_| is_cid) {
            let number = u16::try_from(number).ok()?;
            let font = match self.drawn.get(&number) {
                Some(glyph) => glyph.font,
                None => first.font_of(number).unwrap_or(0),
            };
            select.push(u8::try_from(font).ok()?);
        }
        let select = fd_select(&select);

        let mut privates = Vec::with_capacity(self.fonts.len() + 1);
        for font in &self.fonts {
            privates.push(match &font.private {
                Some(private) => Some((write_private(private, false)?, Vec::new())),
                None => None,
            });
        }
        // The last is the Top DICT's own, which a CID-keyed program has none of.
        let mut dicts: Vec<Dict> = Vec::new();
        if is_cid {
            dicts.extend(self.fonts.iter().map(|font| font.dict.clone()));
            privates.push(None);
        }
        lay_out(&Laid {
            names: first.names,
            top: &top,
            is_cid,
            strings: &write_index(&self.strings.own)?,
            gsubrs: &write_index(&[])?,
            charset,
            encoding,
            fd_select: is_cid.then_some(&select),
            charstrings: &write_index(&charstrings)?,
            privates: &privates,
            font_dicts: &dicts,
        })
    }

    /// A built-in encoding of the codes of the parts read by code, each a
    /// supplement: what an encoding lists without one are the glyphs of the
    /// first numbers, in order. `None` for all of the 256 there can be, which are
    /// more than it can say how many of there are.
    fn encoding(&self) -> Option<Vec<u8>> {
        // The high bit of the format says that supplements follow the glyphs
        // listed, which are none.
        let mut out = vec![0x80, 0, u8::try_from(self.codes.len()).ok()?];
        for (code, glyph) in &self.codes {
            out.push(*code);
            out.extend_from_slice(&self.ids.get(usize::from(*glyph))?.to_be_bytes());
        }
        Some(out)
    }
}

/// Strings and Font DICTs that a part adds, before it is taken.
struct Added<'s> {
    held: &'s Strings,
    own: Vec<Vec<u8>>,
    at: BTreeMap<Vec<u8>, u16>,
}

impl<'s> Added<'s> {
    fn of(held: &'s Strings) -> Added<'s> {
        Added {
            held,
            own: Vec::new(),
            at: BTreeMap::new(),
        }
    }

    fn sid(&mut self, name: &[u8]) -> Result<u16, UnionRefusal> {
        if let Some(sid) = self.held.at.get(name).or_else(|| self.at.get(name)) {
            return Ok(*sid);
        }
        let sid = STANDARD_STRINGS.len() + self.held.own.len() + self.own.len();
        let sid = u16::try_from(sid).map_err(|_| UnionRefusal::TooLarge)?;
        self.own.push(name.to_vec());
        self.at.insert(name.to_vec(), sid);
        Ok(sid)
    }

    /// A Font DICT of `program`, its strings named here.
    fn font(&mut self, font: &Font, program: &Program<'_>) -> Result<Font, UnionRefusal> {
        let mut dict = Dict::new();
        for (op, operands) in &font.dict {
            let mut operands = operands.clone();
            if let Some(sid) = operands.first_mut().filter(|_| NAMING.contains(op)) {
                let name = program.string(*sid).ok_or(UnionRefusal::Format)?;
                *sid = f64::from(self.sid(name)?);
            }
            dict.push((*op, operands));
        }
        Ok(Font {
            dict,
            private: font.private.clone(),
        })
    }

    fn done(self) -> (Vec<Vec<u8>>, BTreeMap<Vec<u8>, u16>) {
        (self.own, self.at)
    }
}

/// An FDSelect of a Font DICT for each glyph: a byte each, or a range for each
/// run of them where that is shorter.
fn fd_select(fonts: &[u8]) -> Vec<u8> {
    let mut each = vec![0u8];
    each.extend_from_slice(fonts);
    let mut ranges: Vec<(usize, u8)> = Vec::new();
    for (glyph, font) in fonts.iter().enumerate() {
        if ranges.last().is_none_or(|(_, last)| last != font) {
            ranges.push((glyph, *font));
        }
    }
    let mut runs = vec![3u8];
    runs.extend_from_slice(&(ranges.len() as u16).to_be_bytes());
    for (first, font) in &ranges {
        runs.extend_from_slice(&(*first as u16).to_be_bytes());
        runs.push(*font);
    }
    runs.extend_from_slice(&(fonts.len() as u16).to_be_bytes());
    if runs.len() < each.len() && ranges.len() <= usize::from(u16::MAX) {
        runs
    } else {
        each
    }
}
