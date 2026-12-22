//! Mathematics read off a born-digital page
//! (`docs/design/math-extraction.md`).
//!
//! A formula on a page is glyphs placed in two dimensions, and the page's
//! text reads it as lines of characters that have lost all of that.
//! [`Page::math`] finds the formulas ([`MathZone`]) from what the page draws.
//!
//! # Zones
//!
//! A zone starts at a **seed**, a glyph that says there is mathematics here: a
//! letter of the Mathematical Alphanumeric Symbols, a character with
//! Unicode's `Math` property that prose has no use for, a part of a tall
//! delimiter, or a glyph of a face whose program carries an OpenType `MATH`
//! table and that the page does not set its words in. It holds what the seed
//! touches as a formula's glyphs touch — along the row, as a script, over or
//! under a bar, between two tall fences — and stops at a word. A page with no
//! seed has no zone, however much `x = 1 + 2` it says in a text face: nothing
//! on it tells that from a sentence.
//!
//! It is an inference from geometry, labelled as one
//! ([`MathSource::Inferred`]), and is never made of a formula the page's
//! structure tree states.
//!
//! # Trees
//!
//! A zone's [`MathZone::tree`] is the formula as Presentation MathML,
//! [`MathZone::mathml`] its markup and [`MathZone::latex`] the same written as
//! LaTeX. For an inferred zone it is what the glyphs' sizes and places say:
//! tokens, the rows they stand on, the scripts and the limits that hang on them,
//! the fractions, radicals and marks that stand about them, and the rows and
//! columns between two tall delimiters. [`canonical`] is the form in which such a
//! reading is compared with the markup a formula was written in.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use tinker_pdf_content::{Quad, TextChar, TextPage, TextPosition};
use tinker_pdf_font::base14::Standard14;
use tinker_pdf_font::math_table::MathTable;
use tinker_pdf_font::Sfnt;

use crate::fontlist;
use crate::observe::{read_inked, Inked};
use crate::structure::{self, StructElement, StructKid};
use crate::Page;

mod element;
mod frames;
mod grids;
mod latex;
mod stated;
mod tree;
mod units;
mod zones;

pub use element::{canonical, MathElement};
use units::Stated;

/// The most glyphs, bars among them, a formula is read from.
///
/// | | glyphs |
/// | --- | --- |
/// | The most any fixture in this repository spends: the one built to spend it | 4 096 |
/// | An aligned derivation that is the whole of its page: forty rows of sixty | 2 400 |
/// | A page of prose set solid | 3 000 to 4 000 |
/// | **This cap** | **4 096** |
///
/// Reading a formula compares its parts with one another, so what one costs
/// grows with the square of its glyphs, and a content stream shows a glyph a
/// byte. Past the cap the zone is reported and not read
/// ([`MathWarning::ZoneTooLarge`]).
pub const MAX_MATH_GLYPHS: usize = 1 << 12;

/// The deepest a formula's elements nest, its `math` element the first of them.
///
/// | | elements |
/// | --- | --- |
/// | The deepest any fixture in this repository goes: the one built to pass it | 128 |
/// | A continued fraction twenty levels deep, an `mfrac` and an `mrow` each | 41 |
/// | A script of a script of a script, in a matrix in fences | 12 |
/// | **This cap** | **128** |
///
/// Whoever reads the elements goes down them, so how deep they go is how much of
/// a stack a page may ask for. What nests deeper is answered as its tokens side
/// by side, and the zone says so ([`MathWarning::NestedTooDeep`]).
pub const MAX_MATH_DEPTH: usize = 128;

/// How [`crate::Page::math`] reads the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MathOptions {
    /// Read every formula from what the page draws, the ones its structure
    /// tree states among them.
    ///
    /// For **measuring** the inference against the formulas it hid.
    pub hide_structure: bool,
}

/// Where a [`MathZone`] comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MathSource {
    /// The page's structure tree states it: a `Formula` element holding its
    /// MathML by namespace (ISO 32000-2 14.8.6.3).
    Stated,
    /// This engine inferred it from the page's geometry.
    Inferred,
}

/// One formula of a page.
#[derive(Clone, Debug, PartialEq)]
pub struct MathZone {
    /// Whether it stands alone on its lines, or its `math` element says so,
    /// rather than in a line of text.
    pub display: bool,
    /// The box of everything it draws, its bars among it.
    pub quad: Quad,
    /// Its characters, by their places in [`crate::Page::text`]'s page, in
    /// the order the page reads them, white space aside: each with its box,
    /// its size and its baseline there.
    pub chars: Vec<TextPosition>,
    /// Where it comes from.
    pub source: MathSource,
    /// The formula as Presentation MathML: its `math` element. `None` where it
    /// was refused, and for one inferred that is several rows with no delimiter
    /// about them, or that holds a bar no part of it explains.
    pub tree: Option<MathElement>,
    /// What reading it had to tolerate.
    pub warnings: Vec<MathWarning>,
}

impl MathZone {
    /// The formula written as Presentation MathML: a `math` element with its
    /// namespace. `None` where [`MathZone::tree`] is.
    #[must_use]
    pub fn mathml(&self) -> Option<String> {
        let mut out = String::new();
        self.tree.as_ref()?.write(true, &mut out);
        Some(out)
    }

    /// The formula written as LaTeX in mathematics mode: between `\[` and `\]`
    /// where it is displayed, and between `\(` and `\)` where it stands in a
    /// line. `None` where [`MathZone::tree`] is.
    ///
    /// Every command in it is one the LaTeX format defines by itself, so it
    /// needs no package, and a character that has none is written as itself: it is
    /// read as UTF-8. Formulas that [`canonical`] holds alike are one string,
    /// but for how the columns of a table are set.
    #[must_use]
    pub fn latex(&self) -> Option<String> {
        self.tree.as_ref().map(latex::write)
    }
}

/// What reading a formula had to tolerate, or would not do (ruling 10).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MathWarning {
    /// The zone holds more than [`MAX_MATH_GLYPHS`] glyphs and bars, or
    /// stands on a page that heaps so many on one another that its zones
    /// cannot be told apart. It was not read.
    ZoneTooLarge {
        /// How many it holds.
        glyphs: usize,
    },
    /// Some of it nests deeper than [`MAX_MATH_DEPTH`], and is answered as its
    /// tokens side by side.
    NestedTooDeep,
    /// The page draws rules that were not read: more of them than
    /// [`crate::tables::MAX_TABLE_RULES`], or some under a clip that is no
    /// rectangle. A fraction whose bar is one of them reads as two lines.
    RulesUnread {
        /// How many.
        rules: usize,
    },
}

impl Page {
    /// The formulas of this page, in the order the page reads them.
    ///
    /// A formula the page's structure tree states is answered from the tree
    /// ([`MathSource::Stated`]) unless [`MathOptions::hide_structure`] is
    /// set; the rest are inferred from what the page draws
    /// ([`MathSource::Inferred`]). See the module documentation for what is
    /// read as mathematics.
    #[must_use]
    pub fn math(&self, options: &MathOptions) -> Vec<MathZone> {
        let inked = read_inked(self);
        let mut zones = if options.hide_structure {
            Vec::new()
        } else {
            self.stated_math(&inked)
        };
        let stated: BTreeSet<TextPosition> = zones
            .iter()
            .flat_map(|zone| zone.chars.iter().copied())
            .collect();
        let sheets = units::sheets(&inked.text, &inked.boxes, &inked.bars, &stated, |named| {
            self.stated_faces(named)
        });
        for sheet in &sheets {
            for found in zones::find(sheet) {
                zones.push(inferred(sheet, found, inked.bars_unread));
            }
        }
        crate::sort::by(&mut zones, |a, b| a.chars.first().cmp(&b.chars.first()));
        zones
    }

    /// What the page's font dictionaries say of the faces `named`, each by
    /// the name its characters carry.
    fn stated_faces(&self, named: &BTreeSet<Arc<str>>) -> BTreeMap<Arc<str>, Stated> {
        let mut programs: BTreeMap<tinker_pdf_cos::ObjRef, bool> = BTreeMap::new();
        let mut found: BTreeMap<Arc<str>, Stated> = BTreeMap::new();
        fontlist::each_of_page(&self.doc, &self.inner, &mut |font, dict| {
            let Some(name) = named.get(font.base_font.as_str()) else {
                return;
            };
            let stated = found.entry(Arc::clone(name)).or_default();
            stated.style.leans |= crate::fonts::states_italic(&self.doc, dict);
            stated.style.bold |= crate::fonts::states_bold(&self.doc, dict);
            stated.symbol = Standard14::from_base_font(name) == Some(Standard14::Symbol);
            if let Some(program) = font.program {
                stated.table |= *programs.entry(program.stream).or_insert_with(|| {
                    self.doc
                        .stream_decoded_unrecorded(program.stream)
                        .is_ok_and(|bytes| {
                            Sfnt::parse(&bytes).is_some_and(|face| MathTable::of(&face).is_some())
                        })
                });
            }
        });
        found
    }

    /// The formulas the structure tree states on this page: each `Formula`
    /// element that holds a `math` element of the MathML namespace, is in no
    /// other, and draws something here.
    fn stated_math(&self, inked: &Inked) -> Vec<MathZone> {
        let Some(tree) = structure::bind(&self.doc) else {
            return Vec::new();
        };
        let mut formulas: Vec<(&StructElement, &StructElement)> = Vec::new();
        let mut left: Vec<&StructKid> = tree.kids.iter().rev().collect();
        while let Some(kid) = left.pop() {
            let StructKid::Element(element) = kid else {
                continue;
            };
            match math_of(element) {
                Some(math) if element.standard_type == "Formula" => formulas.push((element, math)),
                _ => left.extend(element.kids.iter().rev()),
            }
        }
        if formulas.is_empty() {
            return Vec::new();
        }
        let mut claims = tree.claims(self.index(), &inked.text);
        formulas
            .into_iter()
            .filter_map(|(formula, math)| {
                let stated::Statement {
                    math,
                    mut chars,
                    deep,
                } = stated::read(formula, math, &inked.text, &mut claims);
                chars.retain(|at| {
                    char_at(&inked.text, *at).is_some_and(|c| !c.text.trim().is_empty())
                });
                crate::sort::ascending(&mut chars);
                let quad = enclosing(&inked.text, &inked.boxes, &chars)?;
                Some(MathZone {
                    display: math.is_displayed(),
                    quad,
                    chars,
                    source: MathSource::Stated,
                    tree: Some(math),
                    warnings: Vec::from_iter(deep.then_some(MathWarning::NestedTooDeep)),
                })
            })
            .collect()
    }
}

/// The `math` element of the MathML namespace a `Formula` holds.
fn math_of(formula: &StructElement) -> Option<&StructElement> {
    formula.kids.iter().find_map(|kid| match kid {
        StructKid::Element(element)
            if element.raw_type == "math"
                && element.namespace.as_deref() == Some(crate::MATHML_NAMESPACE) =>
        {
            Some(&**element)
        }
        _ => None,
    })
}

/// The character of `text` at `at`.
fn char_at(text: &TextPage, at: TextPosition) -> Option<&TextChar> {
    text.blocks()
        .get(at.block)
        .and_then(|block| block.lines.get(at.line))
        .and_then(|line| line.chars.get(at.char))
}

/// The box round the ink of the characters at `chars`.
fn enclosing(
    text: &TextPage,
    boxes: &tinker_pdf_content::HeldBoxes,
    chars: &[TextPosition],
) -> Option<Quad> {
    let mut bounds: Option<(f64, f64, f64, f64)> = None;
    for at in chars {
        let c = char_at(text, *at)?;
        let own = match c.stated.and_then(|span| boxes.of_span(span)) {
            Some(whole) => whole,
            None => boxes.of(c).unwrap_or(c.quad),
        }
        .bounds();
        bounds = Some(match bounds {
            Some(b) => (
                b.0.min(own.0),
                b.1.min(own.1),
                b.2.max(own.2),
                b.3.max(own.3),
            ),
            None => own,
        });
    }
    let (x0, y0, x1, y1) = bounds?;
    Some(Quad {
        ul: (x0, y1),
        ur: (x1, y1),
        ll: (x0, y0),
        lr: (x1, y0),
    })
}

/// A zone found on `sheet`, as the page has it.
fn inferred(sheet: &units::Sheet, mut found: zones::Found, rules: usize) -> MathZone {
    let mut chars: Vec<TextPosition> = found
        .units
        .iter()
        .flat_map(|at| sheet.units[*at].chars.iter().copied())
        .collect();
    crate::sort::ascending(&mut chars);
    let units = found.units.iter().map(|at| sheet.units[*at].ink);
    let bars = found.bars.iter().map(|at| zones::stretch(&sheet.bars[*at]));
    let ink = units
        .chain(bars)
        .fold(units::Rect::EMPTY, units::Rect::union);
    let mut reading = tree::Reading::default();
    if !found.refused {
        match tree::read(sheet, &found) {
            Ok(read) => reading = read,
            Err(zones::Overrun) => found.refused = true,
        }
    }
    let mut warnings = Vec::new();
    if found.refused {
        warnings.push(MathWarning::ZoneTooLarge {
            glyphs: chars.len() + found.bars.len(),
        });
    }
    if reading.deep {
        warnings.push(MathWarning::NestedTooDeep);
    }
    if rules > 0 {
        warnings.push(MathWarning::RulesUnread { rules });
    }
    MathZone {
        display: found.display,
        quad: sheet.turn.on_page(ink),
        chars,
        source: MathSource::Inferred,
        tree: reading.row.map(|row| {
            let math = MathElement::holding("math", row);
            if found.display {
                math.with("display", "block")
            } else {
                math
            }
        }),
        warnings,
    }
}
