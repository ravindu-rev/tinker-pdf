//! One program made of several subsets of one face
//! (`docs/design/optimisation.md`, *One face, several programs*).
//!
//! Documents that were each cut from one face and then merged hold a program
//! for each of them, and no two are alike. [`Union`] begins with one such
//! program and takes others one at a time: of each, the glyphs that are drawn
//! through it and, where a font finds glyphs by them, the codes of its own
//! `cmap` or encoding. It says where each of those glyphs is in what it makes.
//! What it cannot take without a change to something that is drawn it refuses
//! by name, and is what it was.
//!
//! **Nothing here asks where a program came from.** Two are joined where what
//! a glyph leans on beside its own description is the same in both — the
//! units, the line metrics and the hinting programs of a `glyf` face, the font
//! matrix, the collection and the private values of a CFF — and each glyph is
//! taken as it is described, byte for byte. [`Union::finish`] reads what it
//! made and compares every glyph of every part once more.
//!
//! **Where a glyph goes.** In a `glyf` face at its own number, which is so for
//! every part cut by a subsetter that renumbers nothing ([`crate::subset()`] is
//! one). Another glyph that is drawn at one of the numbers moves the whole
//! part: each of its glyphs then goes where the union has the same one, or to a
//! number past all others, and only `.notdef` cannot. A CFF's glyph goes where
//! the union has its name or its CID, since that is what a font finds it by.

use std::collections::{BTreeMap, BTreeSet};

use crate::cff::Cff;
use crate::cff_subset::join::Names;
use crate::glyf;
use crate::sfnt::Sfnt;
use crate::subset::join::Numbers;
use crate::subset::{assemble, KEEP_CFF, TAG_CFF, TAG_GLYF, TAG_HEAD};

/// One of the programs of a [`Union`].
#[derive(Clone, Copy, Debug)]
pub struct Part<'a> {
    /// The program: a `glyf` face, a bare CFF, or an `OpenType` face holding a
    /// CFF.
    pub program: &'a [u8],
    /// The glyphs that are drawn through it, by their numbers in it.
    pub glyphs: &'a BTreeSet<u16>,
    /// Whether a font finds glyphs by the program's own codes: those of its
    /// `cmap`, as a simple TrueType font does (ISO 32000-2 9.6.5.4), or those
    /// of its built-in encoding, where the font dictionary names no glyph for
    /// one (9.6.5.2). Each code of such a part that finds a glyph drawn in it
    /// finds that glyph in the union.
    pub by_code: bool,
}

/// Why a program does not join a [`Union`].
///
/// Remedy: none is needed: the font stays by itself, and the document is right.
///
/// ```
/// use std::collections::BTreeSet;
/// use tinker_pdf_font::box_drawing::{face, Cell};
/// use tinker_pdf_font::{Part, Union, UnionRefusal};
///
/// // Two faces whose lines are of two heights.
/// let [high, low] = [800, 700].map(|ascent| face(Cell { width: 500, ascent, descent: 200 }));
/// let glyphs = BTreeSet::from([1, 2]);
/// let mut union = Union::of(Part { program: &high, glyphs: &glyphs, by_code: false })?;
/// let refused = union.join(Part { program: &low, glyphs: &glyphs, by_code: false });
/// assert_eq!(refused, Err(UnionRefusal::Unlike));
/// # Ok::<(), UnionRefusal>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum UnionRefusal {
    /// It is in no format that is joined, or in another than the union's, or
    /// one of the glyphs asked for is not in it whole.
    Format,
    /// Something a glyph leans on beside its own description is not what it is
    /// in the union: the units per em, the line metrics or the hinting programs
    /// of a `glyf` face; the font matrix, the collection or the private values
    /// of a CFF; a table beside the CFF of an `OpenType` face.
    Unlike,
    /// A glyph of one name or one CID, or `.notdef`, is drawn through both and is
    /// not the same one.
    Glyph,
    /// A code finds one glyph in the program and another in the union, or finds
    /// it in a kind of `cmap` subtable that not both have.
    Code,
    /// A glyph would go to another number in an `OpenType` face that holds a
    /// CFF, whose other tables go by the numbers the glyphs have.
    Moved,
    /// The glyphs, the codes or the Font DICTs are more than one program holds.
    TooLarge,
    /// What was made does not read back as its parts do.
    NotRebuildable,
}

impl core::fmt::Display for UnionRefusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            UnionRefusal::Format => "the programs are not in one format that is joined",
            UnionRefusal::Unlike => "what their glyphs lean on is not the same in both",
            UnionRefusal::Glyph => "one name or CID is another glyph in each",
            UnionRefusal::Code => "one code finds another glyph in each",
            UnionRefusal::Moved => "a glyph would get another number, which its tables forbid",
            UnionRefusal::TooLarge => "they hold more than one program can",
            UnionRefusal::NotRebuildable => {
                "the program made of them does not read back as they do"
            }
        })
    }
}

impl std::error::Error for UnionRefusal {}

/// A program being made of several (see the module's documentation).
#[derive(Clone, Debug)]
pub struct Union<'a> {
    held: Held<'a>,
    /// Each part's program, and where each glyph drawn through it is.
    parts: Vec<(&'a [u8], BTreeMap<u16, u16>)>,
}

#[derive(Clone, Debug)]
enum Held<'a> {
    /// A `glyf` face.
    Glyf(Box<Numbers<'a>>),
    /// A bare CFF, or one in the `OpenType` face beside it.
    Cff(Box<Names<'a>>, Option<Sfnt<'a>>),
}

/// The CFF of a program, and the `OpenType` face it is in where it is in one.
fn cff_of(program: &[u8]) -> Option<(&[u8], Option<Sfnt<'_>>)> {
    let Some(sfnt) = Sfnt::parse(program) else {
        return Some((program, None));
    };
    Some((sfnt.table(TAG_CFF)?, Some(sfnt)))
}

/// Whether two `OpenType` faces are the same but for their `CFF `, and for the
/// sum over the file that `head` states.
fn same_but_for_the_cff(a: &Sfnt<'_>, b: &Sfnt<'_>) -> bool {
    KEEP_CFF
        .iter()
        .all(|&tag| match (a.table(tag), b.table(tag)) {
            _ if tag == TAG_CFF => true,
            (Some(a), Some(b)) if tag == TAG_HEAD => {
                a.len() == b.len() && a.get(..8) == b.get(..8) && a.get(12..) == b.get(12..)
            }
            (a, b) => a == b,
        })
}

impl<'a> Union<'a> {
    /// The union of one program, which keeps its numbers and its names.
    ///
    /// # Errors
    ///
    /// [`UnionRefusal::Format`] for a program that is not joined to any.
    pub fn of(part: Part<'a>) -> Result<Union<'a>, UnionRefusal> {
        let is_glyf = Sfnt::parse(part.program).is_some_and(|face| face.table(TAG_GLYF).is_some());
        let (held, places) = if is_glyf {
            let (held, places) = Numbers::of(part)?;
            (Held::Glyf(Box::new(held)), places)
        } else {
            let (cff, face) = cff_of(part.program).ok_or(UnionRefusal::Format)?;
            let bare = Part {
                program: cff,
                ..part
            };
            let (held, places) = Names::of(bare, face.is_some())?;
            (Held::Cff(Box::new(held), face), places)
        };
        Ok(Union {
            held,
            parts: vec![(part.program, places)],
        })
    }

    /// Takes the glyphs that are drawn through one more program, and says where
    /// each is. The numbers of the glyphs taken before stay.
    ///
    /// # Errors
    ///
    /// A [`UnionRefusal`] naming why not; the union is then what it was.
    pub fn join(&mut self, part: Part<'a>) -> Result<BTreeMap<u16, u16>, UnionRefusal> {
        let places = match &mut self.held {
            Held::Glyf(held) => held.join(part)?,
            Held::Cff(held, face) => {
                let (cff, other) = cff_of(part.program).ok_or(UnionRefusal::Format)?;
                let is_wrapped = match (face, &other) {
                    (Some(a), Some(b)) if same_but_for_the_cff(a, b) => true,
                    (Some(_), Some(_)) => return Err(UnionRefusal::Unlike),
                    (None, None) => false,
                    _ => return Err(UnionRefusal::Format),
                };
                let part = Part {
                    program: cff,
                    ..part
                };
                held.join(part, is_wrapped)?
            }
        };
        self.parts.push((part.program, places.clone()));
        Ok(places)
    }

    /// Where each glyph drawn through a part is, the parts in the order they
    /// were taken in.
    pub fn places(&self) -> impl Iterator<Item = &BTreeMap<u16, u16>> {
        self.parts.iter().map(|(_, places)| places)
    }

    /// The program, which holds the glyphs taken and no others, in the format of
    /// its parts.
    ///
    /// # Errors
    ///
    /// [`UnionRefusal::NotRebuildable`] where what is made does not read back as
    /// its parts do, glyph by glyph.
    pub fn finish(&self) -> Result<Vec<u8>, UnionRefusal> {
        let made = match &self.held {
            Held::Glyf(held) => held.finish(),
            Held::Cff(held, face) => held.finish().map(|cff| match face {
                None => cff,
                Some(face) => around(face, cff),
            }),
        };
        made.filter(|made| self.reads_back(made))
            .ok_or(UnionRefusal::NotRebuildable)
    }

    /// Whether every glyph of every part draws and advances in `made` as it does
    /// in the part.
    fn reads_back(&self, made: &[u8]) -> bool {
        let is_same = |program: &[u8], places: &BTreeMap<u16, u16>| {
            if let Held::Glyf(_) = &self.held {
                let (a, b) = (Sfnt::parse(program)?, Sfnt::parse(made)?);
                let outline = |face: &Sfnt<'_>, glyph: u16| {
                    glyf::outline(face, glyph).map(|outline| outline.segments)
                };
                let same = |from: u16, to: u16| {
                    a.advance(from) == b.advance(to)
                        && a.left_side_bearing(from) == b.left_side_bearing(to)
                        && outline(&a, from) == outline(&b, to)
                };
                return Some(places.iter().all(|(from, to)| same(*from, *to)));
            }
            let (a, b) = (cff_of(program)?.0, cff_of(made)?.0);
            let (a, b) = (Cff::parse(a)?, Cff::parse(b)?);
            let same = |from: u16, to: u16| {
                a.advance(from) == b.advance(to)
                    && a.font_matrix_for(from) == b.font_matrix_for(to)
                    && a.glyph_name(from) == b.glyph_name(to)
                    && a.cid_for_gid(from) == b.cid_for_gid(to)
                    && a.outline(from).map(|a| a.segments) == b.outline(to).map(|b| b.segments)
            };
            Some(places.iter().all(|(from, to)| same(*from, *to)))
        };
        self.parts
            .iter()
            .all(|(program, places)| is_same(program, places) == Some(true))
    }
}

/// `face` with another CFF in it.
fn around(face: &Sfnt<'_>, cff: Vec<u8>) -> Vec<u8> {
    let mut tables: Vec<(u32, Vec<u8>)> = Vec::new();
    for &tag in KEEP_CFF {
        let data = match face.table(tag) {
            _ if tag == TAG_CFF => cff.clone(),
            Some(table) => {
                let mut table = table.to_vec();
                // `assemble` states the sum over the file, over this left at 0.
                if let Some(sum) = table.get_mut(8..12).filter(|_| tag == TAG_HEAD) {
                    sum.fill(0);
                }
                table
            }
            None => continue,
        };
        tables.push((tag, data));
    }
    crate::sort::by_key(&mut tables, |(tag, _)| *tag);
    assemble(face.version(), &tables)
}
