//! The fields a flat form leaves to be filled in by hand: its boxes, its lines to write
//! on, its combs and its squares to tick, found in what the page draws.
//!
//! Feature documentation: `docs/features/forms.md`, "Finding the fields of a flat form".
//! Design: `docs/design/form-detection.md`, which gives the reason for each threshold
//! below and the floor that generated forms hold them to.
//!
//! [`Page::detected_fields`] reads a page and changes nothing. Everything it answers is
//! inferred from ink: nothing in the file says that a rectangle is there to be written
//! in. [`create_fields`] makes form fields of what a caller takes of it.
//!
//! # How a page is read
//!
//! Its text is read as an untagged reader sees it, with its images, and its paths as
//! [`Page::vector_data`] has them. Both are carried into one frame, in which lines run
//! to the right and follow each other downwards whichever way they do on the page
//! (`frame`), and what is painted is sorted into lines, grounds and marks (`ink`). Lines
//! that meet are a net, and what a net closes in is a box (`net`), as is a ground that is
//! seen on its four sides (`grounds`); what is in a box, and in those beside it, tells one
//! that is to be filled in from a cell of a table (`boxes`). The lines that are left are
//! written on where the page says so beside them (`lines`). Some forms draw the same lines
//! and squares with characters, which are read as what they draw (`text`). The text beside
//! a place, over it or in it says what it is for (`labels`), and makes a name for a field
//! there (`names`), which `create` makes of it.
//!
//! No two things are compared but those an index finds near each other (`sweep`), and
//! no arithmetic is done that a target may round otherwise, so a page gives the same
//! fields everywhere (ruling 4).

mod boxes;
mod create;
mod frame;
mod grounds;
mod ink;
mod labels;
mod lines;
mod names;
mod net;
mod sweep;
mod text;

use tinker_pdf_content::WritingMode;

use crate::observe::Observed;
use crate::{annots, DocumentEditor, Page, VectorOptions};

pub use create::{create_fields, CreatedField};

use boxes::Holds;
use frame::Frame;
use ink::{middle, Ink};
use names::Names;
use net::{Cell, Part, Tray};
use sweep::{last_holding, Rect};
use text::{Glyphs, Phrases};

/// The height of a box, in ems, from which on it is for more than one line.
const LINES: f64 = 2.5;

/// How many slots the lines of a page are read to divide it into, for each that is read
/// ([`crate::ReadingLimits::max_table_rules`]): a sheet of millimetre paper has as many,
/// and what is found in one slot is held for each.
const SLOTS_A_RULE: usize = 4;

/// What a place on a flat form is.
///
/// ```
/// # use tinker_pdf::form_detect::DetectedKind;
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(300.0, 200.0, |page| {
/// #     for at in 0..6 {
/// #         page.raw(format!("{} 150 18 18 re S\n", 100 + 18 * at).as_bytes());
/// #     }
/// # });
/// # let document = Document::open(builder.finish())?;
/// // Six cells beside each other, for a date.
/// let place = document.page(0).ok_or("no page")?.detected_fields().fields.remove(0);
/// let room = match place.kind {
///     DetectedKind::Comb { cells } => cells,
///     _ => u32::MAX,
/// };
/// assert_eq!(room, 6);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DetectedKind {
    /// A box or a line to write a text in or on.
    Text {
        /// Whether it is high enough for more than one line.
        multiline: bool,
    },
    /// A run of equal cells, for a character in each.
    Comb {
        /// How many there are.
        cells: u32,
    },
    /// A square to tick.
    CheckBox,
}

/// A place a page leaves to be filled in, as [`Page::detected_fields`] finds it.
///
/// ```
/// # use tinker_pdf::form_detect::{create_fields, DetectedField};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_base_font(b"F", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F", 10.0, 20.0, 156.0, "First name:");
/// #     page.raw(b"100 150 180 18 re S\n");
/// #     page.raw(b"20 100 10 10 re S\n");
/// #     page.text(b"F", 10.0, 36.0, 101.0, "Married");
/// # });
/// # let document = Document::open(builder.finish())?;
/// // What was found is called as the program would have it, and the square is left out.
/// let page = document.page(0).ok_or("no page")?;
/// let mut places: Vec<DetectedField> = page.detected_fields().fields;
/// places.retain(|place| place.label.as_deref() == Some("First name"));
/// places[0].name = "applicant.first".to_string();
/// let mut editor = document.editor();
/// create_fields(&mut editor, 0, &places)?;
/// assert_eq!(editor.fields()[0].name, "applicant.first");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct DetectedField {
    /// What it is.
    pub kind: DetectedKind,
    /// Where it is, `(x0, y0, x1, y1)` in default user space: what is inside the lines of
    /// a box, and the room over a line. A comb's is as wide as its cells are from the
    /// middle of one line between them to the next, so that each cell has an equal part
    /// of it.
    pub rect: (f64, f64, f64, f64),
    /// The way it is written in: how far its lines are turned from the page's `x` axis,
    /// counter-clockwise, in degrees. 0, 90, 180 or 270.
    pub rotation: u16,
    /// The text of the page that says what it is for, read whole where it goes on over
    /// several lines and without the colon at its end: *First name*, or *Married? Yes* of a
    /// square that answers a question. `None` where nothing says it.
    pub label: Option<String>,
    /// A name for a field made of it, from its label: the letters and digits of that in lower
    /// case, each run of anything else between them one `_`. `text` or `check` without a
    /// label. No field of the document has it, and no other place of the page. A caller may
    /// have it be any other before [`create_fields`] makes the field.
    pub name: String,
}

impl DetectedField {
    /// A place a caller says is to be filled in, upright and with no label: for
    /// a field that [`create_fields`] is to make where nothing was found.
    ///
    /// ```
    /// # use tinker_pdf::form_detect::{create_fields, DetectedField, DetectedKind};
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(300.0, 200.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// // Somebody draws a box on a page where a text is to be typed.
    /// let kind = DetectedKind::Text { multiline: true };
    /// let drawn = DetectedField::new(kind, (40.0, 40.0, 260.0, 120.0), "remarks");
    /// create_fields(&mut editor, 0, &[drawn])?;
    /// editor.fill_field("remarks", "Two lines\nof text")?;
    /// assert_eq!(editor.fields()[0].value.as_text(), "Two lines\nof text");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn new(
        kind: DetectedKind,
        rect: (f64, f64, f64, f64),
        name: impl Into<String>,
    ) -> DetectedField {
        DetectedField {
            kind,
            rect,
            rotation: 0,
            label: None,
            name: name.into(),
        }
    }
}

/// Why a page, or part of one, was not read for fields (ruling 10).
///
/// Remedy: raise `reading.max_table_rules`, of `OpenOptions::limits`, or add
/// the fields by hand with `DocumentEditor::add_field`.
///
/// ```
/// # use tinker_pdf::form_detect::DetectionWarning;
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(300.0, 200.0, |page| {
/// #     let line = |at: u32| format!("{} {} m {} {} l S\n", at % 300, at / 300, at % 300, 199);
/// #     let lines: String = (0..20_000).map(line).collect();
/// #     page.raw(lines.as_bytes());
/// # });
/// # let document = Document::open(builder.finish())?;
/// // A drawing of twenty thousand lines, which nobody fills in.
/// let found = document.page(0).ok_or("no page")?.detected_fields();
/// assert!(found.fields.is_empty());
/// assert_eq!(found.warnings, [DetectionWarning::TooMuchDrawn]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DetectionWarning {
    /// It draws more lines, more filled rectangles, more shapes of another sort or more
    /// images than the [`crate::tables::MAX_TABLE_RULES`] of each that are read, or more than
    /// [`crate::MAX_VECTOR_BYTES`] of paths, so nothing was looked for on it.
    TooMuchDrawn,
    /// Its lines divide it into more slots than four times
    /// [`crate::tables::MAX_TABLE_RULES`], as many as
    /// a sheet of millimetre paper has, so the boxes that some of them make were not looked
    /// for.
    TooManySlots,
}

impl core::fmt::Display for DetectionWarning {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::TooMuchDrawn => "it draws more than is read, so no places were looked for",
            Self::TooManySlots => {
                "its lines divide it too finely, so the boxes of some were not looked for"
            }
        })
    }
}

/// The places [`Page::detected_fields`] found on a page.
///
/// ```
/// # use tinker_pdf::form_detect::DetectedFields;
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_base_font(b"F", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F", 10.0, 20.0, 156.0, "First name:");
/// #     page.raw(b"100 150 180 18 re S\n");
/// #     page.raw(b"20 100 10 10 re S\n");
/// #     page.text(b"F", 10.0, 36.0, 101.0, "Married");
/// # });
/// # let document = Document::open(builder.finish())?;
/// let page = document.page(0).ok_or("no page")?;
/// let DetectedFields { fields, warnings, .. } = page.detected_fields();
/// assert_eq!((fields.len(), warnings.len()), (2, 0));
/// // From the top of the page down.
/// assert!(fields[0].rect.1 > fields[1].rect.1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct DetectedFields {
    /// The places, in rows down the page, each row in the direction the page is read.
    pub fields: Vec<DetectedField>,
    /// What was not read.
    pub warnings: Vec<DetectionWarning>,
}

impl Page {
    /// The places the page leaves to be filled in by hand, inferred from what it draws:
    /// boxes, lines to write on, combs and squares to tick, each with the text that says what
    /// it is for (see the module documentation of [`form_detect`](crate::form_detect)).
    ///
    /// A place that a widget annotation of the page already stands on is not among them,
    /// nor is one with anything in it.
    ///
    /// A form that was made to be printed, and what somebody could fill in on it:
    ///
    /// ```
    /// # use tinker_pdf::form_detect::DetectedKind;
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F", b"Helvetica");
    /// # builder.add_page(300.0, 200.0, |page| {
    /// #     page.text(b"F", 10.0, 20.0, 156.0, "First name:");
    /// #     page.raw(b"100 150 180 18 re S\n");
    /// #     page.raw(b"20 100 10 10 re S\n");
    /// #     page.text(b"F", 10.0, 36.0, 101.0, "Married");
    /// # });
    /// # let document = Document::open(builder.finish())?;
    /// let page = document.page(0).ok_or("no page")?;
    /// let places = page.detected_fields().fields;
    /// let told = places.iter().map(|place| (place.name.as_str(), place.kind));
    /// assert_eq!(told.collect::<Vec<_>>(), [
    ///     ("first_name", DetectedKind::Text { multiline: false }),
    ///     ("married", DetectedKind::CheckBox),
    /// ]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn detected_fields(&self) -> DetectedFields {
        let mut out = DetectedFields::default();
        let sheet = match Sheet::read(self) {
            Ok(sheet) => sheet,
            Err(warning) => {
                out.warnings.push(warning);
                return out;
            }
        };
        if sheet.too_many_slots {
            out.warnings.push(DetectionWarning::TooManySlots);
        }
        let taken = annots::widget_rects(&self.doc, &self.inner);
        let taken = taken.iter().map(|r| (r.x0, r.y0, r.x1, r.y1));
        let taken: Vec<Rect> = taken.map(|rect| sheet.frame.rect(rect)).collect();
        let spots = sheet.spots(&taken);
        if spots.is_empty() {
            return out;
        }
        // The names in use at the root of the form, where those of the places go.
        let in_use = DocumentEditor::new(self.doc.clone()).names_in_use("");
        let mut names = Names::beside(in_use);
        for (spot, label) in spots {
            let kind = sheet.kind(&spot);
            out.fields.push(DetectedField {
                kind,
                rect: sheet.frame.rect_back(spot.rect),
                rotation: u16::from(sheet.frame.quarters) * 90,
                name: names.give(label.as_deref(), without_label(kind)),
                label,
            });
        }
        out
    }
}

/// The name of a place that nothing on the page names.
fn without_label(kind: DetectedKind) -> &'static str {
    match kind {
        DetectedKind::CheckBox => "check",
        DetectedKind::Text { .. } | DetectedKind::Comb { .. } => "text",
    }
}

/// What a place is, before how high it is for the page's text is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Text,
    Comb(u32),
    Square,
}

/// A place found, in the frame.
#[derive(Clone, Debug)]
struct Spot {
    kind: Kind,
    /// Where it is written in.
    rect: Rect,
    /// What the page draws for it: the box it is in, or its line.
    drawn: Rect,
    /// Whether that is a line, with the place over it.
    line: bool,
    /// The cells whose texts name it, where a grid or its own box says so.
    named: Vec<usize>,
    /// Whether only a text that names it tells it from a panel: nothing but its colour
    /// bounds it, and it stands alone in it.
    panel: bool,
}

/// A page as detection reads it, in its frame.
struct Sheet {
    frame: Frame,
    /// A point, in units of the page.
    pt: f64,
    /// The size of its text.
    em: f64,
    crop: Rect,
    ink: Ink,
    /// The images, and the bars of its charts.
    images: Vec<Rect>,
    bars: Vec<Rect>,
    glyphs: Glyphs,
    cells: Vec<Cell>,
    trays: Vec<Tray>,
    /// What each line of the ink is to the cells, and how long the longest upright is
    /// that each flat one meets.
    flat: Vec<Part>,
    upright: Vec<Part>,
    meets: Vec<f64>,
    text: Phrases,
    holds: Vec<Holds>,
    too_many_slots: bool,
}

impl Sheet {
    /// Reads `page`, or says why it is not.
    fn read(page: &Page) -> Result<Sheet, DetectionWarning> {
        let observed = Observed::read(page, true);
        let vector = page.vector_data(&VectorOptions::default());
        let most = observed.held.max_table_rules;
        if observed.images_drawn > most || !vector.warnings.is_empty() {
            return Err(DetectionWarning::TooMuchDrawn);
        }
        let unit = page.user_unit();
        let pt = if unit.is_finite() && unit > 0.0 {
            1.0 / unit
        } else {
            1.0
        };
        let lines = observed.text.blocks().iter().flat_map(|block| &block.lines);
        let modes: Vec<WritingMode> = lines.map(|line| line.wmode).collect();
        let frame = Frame::of(&observed.text, page.rotation());
        let turned = frame.turned(&observed);
        let order = crate::reading_order::order_alone(&turned, frame.rect(page.crop_box()));
        let frame = frame.read_from_the_right(&turned.text);

        let crop = frame.rect(page.crop_box());
        let ink = Ink::of(&vector, frame, crop, pt, most);
        let ink = ink.map_err(|_| DetectionWarning::TooMuchDrawn)?;
        let mut glyphs = Glyphs::of(&turned.text, &modes, frame, pt);
        let mut slots = most.saturating_mul(SLOTS_A_RULE);
        let mut nets = net::nets(&ink, pt, &mut slots);
        let bars = grounds::bars(&ink, pt);
        nets.add_grounds(&ink, &bars, crop, &mut slots, pt);
        let mut cells = nets.cells;
        cells.append(&mut glyphs.squares);

        let bars = ink.grounds.iter().zip(&bars).filter(|(_, bar)| **bar);
        let mut sheet = Sheet {
            frame,
            pt,
            em: glyphs.em,
            crop,
            images: observed.images.iter().map(|r| frame.rect(*r)).collect(),
            bars: bars.map(|(ground, _)| ground.rect).collect(),
            ink,
            glyphs,
            cells,
            trays: nets.trays,
            flat: nets.flat,
            upright: nets.upright,
            meets: nets.meets,
            text: Phrases::default(),
            holds: Vec::new(),
            too_many_slots: nets.too_large,
        };
        let of_glyphs = sheet.cells_of_glyphs();
        sheet.text = Phrases::of(
            &order,
            &sheet.glyphs,
            &of_glyphs,
            &sheet.ink.upright,
            |points| sheet.cell_at(points),
        );
        sheet.holds = sheet.contents();
        Ok(sheet)
    }

    /// The smallest cell over each of `points`.
    fn cell_at(&self, points: &[(f64, f64)]) -> Vec<Option<usize>> {
        net::smallest_around(&self.cells, points)
    }

    /// The places of the page that none of `taken` stands on, each with its label, in the
    /// order they are filled in.
    fn spots(&self, taken: &[Rect]) -> Vec<(Spot, Option<String>)> {
        let mut out = self.box_spots();
        if out.iter().any(|spot| spot.panel) {
            let mut labels = self.labels(&out).into_iter();
            out.retain(|spot| labels.next().flatten().is_some() || !spot.panel);
        }
        // A line in a box that is a place itself, or on the edge of one, is no other.
        let boxes: Vec<Rect> = out.iter().map(|spot| spot.rect).collect();
        let lines = self.line_spots();
        let free = apart(&lines, &boxes).into_iter();
        out.extend(
            lines
                .into_iter()
                .zip(free)
                .filter(|(_, free)| *free)
                .map(|(line, _)| line),
        );
        // A place with a field names the next line of its answer all the same.
        let labels = self.labels(&out);
        let free = apart(&out, taken).into_iter();
        let out = out.into_iter().zip(labels).zip(free);
        in_rows(
            out.filter(|(_, free)| *free)
                .map(|(spot, _)| spot)
                .collect(),
        )
    }

    fn kind(&self, spot: &Spot) -> DetectedKind {
        match spot.kind {
            Kind::Text => DetectedKind::Text {
                multiline: spot.rect.3 - spot.rect.1 >= LINES * self.em,
            },
            Kind::Comb(cells) => DetectedKind::Comb { cells },
            Kind::Square => DetectedKind::CheckBox,
        }
    }
}

/// Whether each of `spots` has its middle in none of `others`, and holds the middle of
/// none.
fn apart(spots: &[Spot], others: &[Rect]) -> Vec<bool> {
    let rects: Vec<Rect> = spots.iter().map(|spot| spot.rect).collect();
    let holding = |rects: &[Rect], points: &[Rect]| {
        let points = points.iter().map(|rect| {
            let (x, y) = middle(*rect);
            (x, y, rects.len())
        });
        last_holding(rects, &points.collect::<Vec<_>>())
    };
    let mut free: Vec<bool> = holding(others, &rects)
        .iter()
        .map(Option::is_none)
        .collect();
    // Of the places that hold one middle, any may be the last, so each is asked for again
    // without those that are out already.
    let mut left: Vec<Rect> = others.to_vec();
    while !left.is_empty() {
        let within: Vec<usize> = (0..rects.len())
            .filter(|at| free.get(*at) == Some(&true))
            .collect();
        let still: Vec<Rect> = within
            .iter()
            .filter_map(|at| rects.get(*at))
            .copied()
            .collect();
        let found = holding(&still, &left);
        let mut next = Vec::new();
        for (other, at) in left.iter().zip(found) {
            let at = at.and_then(|at| within.get(at));
            if let Some(slot) = at.and_then(|at| free.get_mut(*at)) {
                *slot = false;
                next.push(*other);
            }
        }
        left = next;
    }
    free
}

/// `spots`, with what belongs to each, in rows down the page, each row along it.
fn in_rows<T: Clone>(mut spots: Vec<(Spot, T)>) -> Vec<(Spot, T)> {
    crate::sort::by(&mut spots, |(a, _), (b, _)| {
        let down = middle(b.rect).1.total_cmp(&middle(a.rect).1);
        down.then(a.rect.0.total_cmp(&b.rect.0))
    });
    let rows = net::runs(&spots, |(first, _), (spot, _)| {
        middle(spot.rect).1 >= first.rect.1
    });
    let mut out = Vec::with_capacity(spots.len());
    for row in rows {
        let mut row = row.to_vec();
        crate::sort::by(&mut row, |(a, _), (b, _)| {
            let along = a.rect.0.total_cmp(&b.rect.0);
            along.then(b.rect.3.total_cmp(&a.rect.3))
        });
        out.append(&mut row);
    }
    out
}
