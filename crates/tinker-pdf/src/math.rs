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
use tinker_pdf_cos::ObjRef;
use tinker_pdf_font::base14::Standard14;
use tinker_pdf_font::math_table::MathTable;
use tinker_pdf_font::Sfnt;

use crate::fontlist;
use crate::observe::{read_inked, Inked};
use crate::structure::{self, StructElement, StructKid, StructureTree};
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
///
/// What to do with a formula that is too large to be read:
///
/// ```
/// use tinker_pdf::math::{MathWarning, MAX_MATH_GLYPHS};
///
/// let told = |warning: MathWarning| match warning {
///     MathWarning::ZoneTooLarge { glyphs } => format!("Drawn, not read: {glyphs} signs."),
///     _ => "Read.".to_string(),
/// };
/// let glyphs = MAX_MATH_GLYPHS + 1;
/// assert_eq!(told(MathWarning::ZoneTooLarge { glyphs }), "Drawn, not read: 4097 signs.");
/// ```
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
///
/// Whether a formula that a program is to write will be read back as it was written:
///
/// ```
/// use tinker_pdf::math::{MathElement, MAX_MATH_DEPTH};
///
/// fn depth(element: &MathElement) -> usize {
///     1 + element.children.iter().map(depth).max().unwrap_or(0)
/// }
/// let token =
///     |text: &str| MathElement { name: "mi".into(), text: text.into(), ..Default::default() };
/// let children = vec![token("x"), token("y")];
/// let row = MathElement { name: "mrow".into(), children, ..MathElement::default() };
/// assert!(depth(&row) == 2 && depth(&row) <= MAX_MATH_DEPTH);
/// ```
pub const MAX_MATH_DEPTH: usize = 128;

/// How [`crate::Page::math`] reads the page.
///
/// Whether a document's own word for a formula is what the page shows, for whoever checks it:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, FromHtml, PageBox};
/// use tinker_pdf::math::{canonical, MathOptions, MathSource};
///
/// # let html = "<p>So <math><msup><mi>x</mi><mn>2</mn></msup></math> it is.</p>";
/// # let (builder, _) = DocumentBuilder::from_html(html, "", PageBox::new(300.0, 200.0))?;
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let stated = page.math(&MathOptions::default());
/// assert!(stated.iter().all(|zone| zone.source == MathSource::Stated));
/// let shown = page.math(&MathOptions { hide_structure: true });
/// let mut pairs = stated.iter().zip(&shown);
/// let form = |zone: &tinker_pdf::math::MathZone| canonical(&zone.mathml()?);
/// assert!(pairs.all(|(stated, shown)| form(stated) == form(shown)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MathOptions {
    /// Read every formula from what the page draws, the ones its structure
    /// tree states among them.
    ///
    /// For **measuring** the inference against the formulas it hid.
    pub hide_structure: bool,
}

/// Where a [`MathZone`] comes from.
///
/// How far a formula is to be trusted, for whoever reads it out:
///
/// ```
/// use tinker_pdf::math::MathSource;
///
/// let is_the_writers_own = |source: MathSource| source == MathSource::Stated;
/// assert!(is_the_writers_own(MathSource::Stated));
/// assert!(!is_the_writers_own(MathSource::Inferred), "it was read off the page");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MathSource {
    /// The page's structure tree states it: a `Formula` element holding its
    /// MathML by namespace (ISO 32000-2 14.8.6.3). A label, a caption or a note
    /// beside that in the element, as an equation's number is, is none of it.
    Stated,
    /// This engine inferred it from the page's geometry.
    Inferred,
}

/// One formula of a page.
///
/// The formulas of a page as they are written in a text of the program's own:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::math::{MathOptions, MathZone};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_base_font(b"S", b"Symbol");
/// # builder.add_base_font(b"F", b"Helvetica");
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.raw(b"BT /S 12 Tf 20 40 Td <E5> Tj ET");
/// #     page.text(b"F", 12.0, 30.0, 40.0, "x");
/// #     page.text(b"F", 7.0, 37.0, 45.0, "2");
/// # });
/// let document = Document::open(builder.finish())?;
/// let page = document.page(0).ok_or("no page")?;
/// let formulas: Vec<MathZone> = page.math(&MathOptions::default());
/// let sum = formulas.first().ok_or("it has none")?;
/// assert!(sum.display, "it stands on a line of its own");
/// assert_eq!(sum.latex().as_deref(), Some(r"\[ \sum \mathrm{x}^{2} \]"));
/// assert_eq!((sum.chars.len(), sum.warnings.len()), (3, 0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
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
    ///
    /// A formula out of a document, to be set on a page of the web:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, FromHtml, PageBox};
    /// use tinker_pdf::math::MathOptions;
    ///
    /// # let html = "<p>So <math><msup><mi>x</mi><mn>2</mn></msup></math> it is.</p>";
    /// # let (builder, _) = DocumentBuilder::from_html(html, "", PageBox::new(300.0, 200.0))?;
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let formula = page.math(&MathOptions::default()).remove(0);
    /// let markup = formula.mathml().ok_or("it was not read")?;
    /// assert!(markup.ends_with("<msup><mi>x</mi><mn>2</mn></msup></math>"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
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
///
/// Whether a formula was read whole, or is to be shown as a picture instead:
///
/// ```
/// use tinker_pdf::math::MathWarning;
///
/// let is_to_be_drawn = |warnings: &[MathWarning]| {
///     let is_unread = |warning: &MathWarning| !matches!(warning, MathWarning::NestedTooDeep);
///     warnings.iter().any(is_unread)
/// };
/// assert!(!is_to_be_drawn(&[MathWarning::NestedTooDeep]), "every sign of it is there");
/// assert!(is_to_be_drawn(&[MathWarning::RulesUnread { rules: 2 }]));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MathWarning {
    /// The zone holds more than [`MAX_MATH_GLYPHS`] glyphs and bars, or
    /// stands on a page that heaps so many on one another that its zones
    /// cannot be told apart. It was not read.
    ///
    /// Remedy: raise `reading.max_math_glyphs`, of `OpenOptions::limits`, or
    /// read the zone as a picture: render the part of the page that it is on.
    ZoneTooLarge {
        /// How many it holds.
        glyphs: usize,
    },
    /// Some of it nests deeper than [`MAX_MATH_DEPTH`], and is answered as its
    /// tokens side by side.
    ///
    /// Remedy: none is needed for the characters: they are all there.
    NestedTooDeep,
    /// The page draws rules that were not read: more of them than
    /// [`crate::tables::MAX_TABLE_RULES`], or some under a clip that is no
    /// rectangle. A fraction whose bar is one of them reads as two lines.
    ///
    /// Remedy: read the zone as a picture: render the part of the page that it
    /// is on. Where there are too many rules, raise `reading.max_table_rules`,
    /// of `OpenOptions::limits`.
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
    ///
    /// How many pages of a document have formulas on them:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, FromHtml, PageBox};
    /// use tinker_pdf::math::MathOptions;
    ///
    /// # let html = "<p>So <math><msup><mi>x</mi><mn>2</mn></msup></math> it is.</p>";
    /// # let (builder, _) = DocumentBuilder::from_html(html, "", PageBox::new(300.0, 200.0))?;
    /// # let document = Document::open(builder.finish())?;
    /// let mut pages = document.pages();
    /// pages.retain(|page| !page.math(&MathOptions::default()).is_empty());
    /// assert_eq!(pages.len(), 1);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn math(&self, options: &MathOptions) -> Vec<MathZone> {
        let tree = if options.hide_structure {
            None
        } else {
            structure::bind(&self.doc)
        };
        Formulas::of(tree.as_ref()).read(self).0
    }
}

/// The formulas of a document's pages, with what every page of it would read
/// again held once.
pub(crate) struct Formulas<'t> {
    tree: Option<&'t StructureTree>,
    /// Each `Formula` element of the tree that holds a `math` element of the
    /// MathML namespace and is no part of another, with that element, by the
    /// pages its content is on, in the tree's order.
    stated: BTreeMap<u32, Vec<(&'t StructElement, &'t StructElement)>>,
    /// Whether each font program read carries a `MATH` table.
    programs: BTreeMap<ObjRef, bool>,
}

impl<'t> Formulas<'t> {
    /// The formulas of the document whose structure tree is `tree`, or of one
    /// whose formulas are all to be inferred.
    pub(crate) fn of(tree: Option<&'t StructureTree>) -> Formulas<'t> {
        let mut stated: BTreeMap<u32, Vec<(&StructElement, &StructElement)>> = BTreeMap::new();
        let unpaged = tree.and_then(StructureTree::unpaged);
        let mut left: Vec<&StructKid> = tree.iter().flat_map(|t| t.kids.iter().rev()).collect();
        while let Some(kid) = left.pop() {
            let StructKid::Element(element) = kid else {
                continue;
            };
            match math_of(element) {
                Some(math) => {
                    let mut pages = BTreeSet::new();
                    pages_of(element, unpaged, &mut pages);
                    for page in pages {
                        stated.entry(page).or_default().push((&**element, math));
                    }
                    texts_beside(&element.kids, &mut left);
                }
                None => left.extend(element.kids.iter().rev()),
            }
        }
        Formulas {
            tree,
            stated,
            programs: BTreeMap::new(),
        }
    }

    /// The formulas of `page`, whose text is `text`, as [`Page::math`] reads
    /// them, each with the glyphs that draw it, by their places among the
    /// page's ([`TextChar::glyph`]); a page that states none and draws nothing
    /// a formula could start at is not read again.
    pub(crate) fn on(&mut self, page: &Page, text: &TextPage) -> Vec<(MathZone, Vec<u32>)> {
        let stated = self.stated.contains_key(&page.inner.index);
        if !(stated || units::may_seed(text) || self.has_math_face(page)) {
            return Vec::new();
        }
        let (zones, text) = self.read(page);
        let glyph = |at: &TextPosition| char_at(&text, *at)?.glyph;
        let zones = zones.into_iter().map(|zone| {
            let glyphs = zone.chars.iter().filter_map(glyph).collect();
            (zone, glyphs)
        });
        zones.collect()
    }

    /// The formulas of `page`, and its text, which they give their characters'
    /// places in.
    fn read(&mut self, page: &Page) -> (Vec<MathZone>, TextPage) {
        let inked = read_inked(page);
        let mut zones = self.stated_on(page, &inked);
        let stated: BTreeSet<TextPosition> = zones
            .iter()
            .flat_map(|zone| zone.chars.iter().copied())
            .collect();
        let held = crate::limits::of(&page.doc).reading;
        let faces = |named: &BTreeSet<Arc<str>>| self.faces(page, named);
        let boxes = &inked.boxes;
        let sheets = units::sheets(&inked.text, boxes, &inked.bars, &stated, held, faces);
        for sheet in &sheets {
            for found in zones::find(sheet) {
                zones.push(inferred(sheet, found, inked.bars_unread));
            }
        }
        crate::sort::by(&mut zones, |a, b| a.chars.first().cmp(&b.chars.first()));
        (zones, inked.text)
    }

    /// Whether `page` names a face whose program carries a `MATH` table.
    fn has_math_face(&mut self, page: &Page) -> bool {
        let mut found = false;
        fontlist::each_of_page(&page.doc, &page.inner, &mut |font, _| {
            if let Some(program) = font.program {
                found |= self.has_table(page, program.stream);
            }
        });
        found
    }

    fn has_table(&mut self, page: &Page, program: ObjRef) -> bool {
        *self.programs.entry(program).or_insert_with(|| {
            page.doc
                .stream_decoded_unrecorded(program)
                .is_ok_and(|bytes| {
                    Sfnt::parse(&bytes).is_some_and(|face| MathTable::of(&face).is_some())
                })
        })
    }

    /// What `page`'s font dictionaries say of the faces `named`, each by the
    /// name its characters carry.
    fn faces(&mut self, page: &Page, named: &BTreeSet<Arc<str>>) -> BTreeMap<Arc<str>, Stated> {
        let mut found: BTreeMap<Arc<str>, Stated> = BTreeMap::new();
        fontlist::each_of_page(&page.doc, &page.inner, &mut |font, dict| {
            let Some(name) = named.get(font.base_font.as_str()) else {
                return;
            };
            let stated = found.entry(Arc::clone(name)).or_default();
            stated.style.leans |= crate::fonts::states_italic(&*page.doc, dict);
            stated.style.bold |= crate::fonts::states_bold(&page.doc, dict);
            stated.symbol = Standard14::from_base_font(name) == Some(Standard14::Symbol);
            if let Some(program) = font.program {
                stated.table |= self.has_table(page, program.stream);
            }
        });
        found
    }

    /// The formulas the structure tree states on `page`: each that draws
    /// something there.
    fn stated_on(&self, page: &Page, inked: &Inked) -> Vec<MathZone> {
        let formulas = self.stated.get(&page.inner.index);
        let Some((tree, formulas)) = self.tree.zip(formulas) else {
            return Vec::new();
        };
        let deepest = crate::limits::of(&page.doc).reading.max_math_depth;
        let mut claims = tree.claims(page.inner.index, &inked.text);
        formulas
            .iter()
            .filter_map(|(formula, math)| {
                let stated::Statement {
                    math,
                    mut chars,
                    deep,
                } = stated::read(formula, math, &inked.text, &mut claims, deepest);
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

/// The pages the content references in `element` are on, one that names none on
/// `unpaged`.
fn pages_of(element: &StructElement, unpaged: Option<u32>, out: &mut BTreeSet<u32>) {
    for kid in &element.kids {
        match kid {
            StructKid::Content { page, .. } => out.extend(page.or(unpaged)),
            StructKid::Element(inner) => pages_of(inner, unpaged, out),
            StructKid::Object(_) => {}
        }
    }
}

/// The `math` element that `element` holds, where it is a `Formula` that states
/// its MathML (ISO 32000-2 14.8.6.3).
pub(crate) fn math_of(element: &StructElement) -> Option<&StructElement> {
    if element.standard_type != "Formula" {
        return None;
    }
    element.kids.iter().find_map(|kid| match kid {
        StructKid::Element(kid) if is_math(kid) => Some(&**kid),
        _ => None,
    })
}

/// Whether `element` is a `math` element of the MathML namespace.
pub(crate) fn is_math(element: &StructElement) -> bool {
    element.raw_type == "math" && element.namespace.as_deref() == Some(crate::MATHML_NAMESPACE)
}

/// Whether `element`, which stands in a `Formula` beside its `math` element, is
/// a text of its own and no part of the formula: its number, which is a label,
/// its caption, or a note on it.
pub(crate) fn is_beside(element: &StructElement) -> bool {
    let kind = element.standard_type.as_str();
    matches!(kind, "Lbl" | "Caption" | "Note" | "FENote")
}

/// Adds the texts that stand beside the `math` element of the `Formula` whose
/// kids are `kids` to `out`, the last of them first.
fn texts_beside<'t>(kids: &'t [StructKid], out: &mut Vec<&'t StructKid>) {
    for kid in kids.iter().rev() {
        match kid {
            StructKid::Element(element) if is_beside(element) => out.push(kid),
            StructKid::Element(element) if !is_math(element) => texts_beside(&element.kids, out),
            _ => {}
        }
    }
}

/// The character of `text` at `at`.
pub(crate) fn char_at(text: &TextPage, at: TextPosition) -> Option<&TextChar> {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A page drawing `content` in a face whose letters `a` and `b` read as an
    /// integral sign and as the integral a font builds of parts.
    fn page(content: &str) -> Page {
        let stream =
            |data: &str| format!("<< /Length {} >>\nstream\n{data}\nendstream", data.len());
        let reads = "2 beginbfchar\n<61> <222B>\n<62> <F8F5>\nendbfchar";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 6 0 R \
             /Resources << /Font << /F0 4 0 R >> >> >>"
                .to_string(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /ToUnicode 5 0 R >>".to_string(),
            stream(reads),
            stream(content),
        ];
        let mut file = String::from("%PDF-1.7\n");
        for (number, body) in (1..).zip(objects) {
            file.push_str(&format!("{number} 0 obj\n{body}\nendobj\n"));
        }
        file.push_str("trailer\n<< /Size 7 /Root 1 0 R >>\n%%EOF\n");
        let doc = crate::Document::open(file.into_bytes()).expect("it opens");
        doc.page(0).expect("a page")
    }

    /// A page's formulas read by what its text says are the ones
    /// [`Page::math`] reads: where a sign only mathematics has, the parts of a
    /// tall one or a stated fence starts one, and where nothing does.
    #[test]
    fn a_page_is_read_again_where_a_formula_may_start() {
        let text = |x: u32, y: u32, text: &str| format!("BT /F0 12 Tf {x} {y} Td ({text}) Tj ET\n");
        let fence = "/Span << /ActualText (\\() >> BDC BT /F0 12 Tf 20 56 Td (|) Tj \
                     0 -11 Td (|) Tj ET EMC\n";
        let starts = [
            text(20, 50, "a x = 1"),
            text(20, 50, "b x = 1"),
            [text(20, 56, "|"), text(20, 47, "|"), text(26, 50, "x + 1")].concat(),
            [fence.to_string(), text(26, 50, "x + 1")].concat(),
        ];
        let read = |content: &str| {
            let page = page(content);
            let zones = Formulas::of(None).on(&page, &page.text());
            let zones: Vec<MathZone> = zones.into_iter().map(|(zone, _)| zone).collect();
            assert_eq!(zones, page.math(&MathOptions::default()), "{content}");
            zones.len()
        };
        for content in starts {
            assert_eq!(read(&content), 1, "{content}");
        }
        assert_eq!(read(&text(20, 50, "x = 1 | one post, \\(two\\)")), 0);
        assert_eq!(read(""), 0);
    }
}
