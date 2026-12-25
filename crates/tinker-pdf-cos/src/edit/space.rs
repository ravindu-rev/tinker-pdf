//! A page's default user space (8.3.2.3) changed for another, with all the
//! document states in it.
//!
//! A `cm` before a page's content takes along what the content draws. The rest
//! is stated in numbers, on the page and all over the document: the page's
//! boundaries, its annotations, its viewports, the beads of the articles that
//! run over it, the patterns its content paints with, which stand in the space
//! the content began in and not in the one a `cm` makes of it (8.7.2), and,
//! wherever they are, the destinations that lead to the page and what
//! structure elements say of their place on it. All of it is taken along here,
//! so that a page changed shows what it showed, and what named a place on it
//! names that place still.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use super::{without, DocumentEditor};
use crate::appearance::matrix_of;
use crate::lexer::{Token, TokenKind};
use crate::limits;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object, PdfString};
use crate::on_page::is_upright;
use crate::operators::{Next, Operators};
use crate::pages::{PageBoundary, Rect};
use crate::resolve::{integer, integer_at, Resolve};
use crate::write::{
    long_reals, write_object, write_own_real, write_real, written_real, StreamData,
};

/// The matrix that leaves a space as it is.
const IDENTITY: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// The annotations that have a border a unit wide where they state none
/// (12.5.4, 12.5.6).
const BORDERED: [&[u8]; 9] = [
    b"Link",
    b"FreeText",
    b"Line",
    b"Square",
    b"Circle",
    b"Polygon",
    b"PolyLine",
    b"Ink",
    b"Widget",
];

/// The layout attributes that are lengths in default user space, or lists of
/// them (14.8.5.4).
const LENGTHS: [&[u8]; 15] = [
    b"BorderThickness",
    b"Padding",
    b"SpaceBefore",
    b"SpaceAfter",
    b"StartIndent",
    b"EndIndent",
    b"TextIndent",
    b"Width",
    b"Height",
    b"TPadding",
    b"LineHeight",
    b"BaselineShift",
    b"TextDecorationThickness",
    b"ColumnGap",
    b"ColumnWidths",
];

/// `first`, and then `second` (8.3.4).
fn then(first: [f64; 6], second: [f64; 6]) -> [f64; 6] {
    let [a, b, c, d, e, f] = first;
    let [p, q, r, s, t, u] = second;
    [
        a * p + b * r,
        a * q + b * s,
        c * p + d * r,
        c * q + d * s,
        e * p + f * r + t,
        e * q + f * s + u,
    ]
}

/// What undoes `matrix`, or `None` for one that cannot be undone.
fn undone(matrix: [f64; 6]) -> Option<[f64; 6]> {
    let [a, b, c, d, e, f] = matrix;
    let area = a * d - b * c;
    let undone = [
        d / area,
        -b / area,
        -c / area,
        a / area,
        (c * f - d * e) / area,
        (b * e - a * f) / area,
    ];
    let usable = undone.iter().all(|number| number.is_finite());
    usable.then_some(undone)
}

/// The point `x`, `y` through `matrix`.
fn through([x, y]: [f64; 2], [a, b, c, d, e, f]: [f64; 6]) -> [f64; 2] {
    [a * x + c * y + e, b * x + d * y + f]
}

/// The number `token` is.
fn number(token: &Token) -> Option<f64> {
    match token.kind {
        TokenKind::Int(number) => Some(number as f64),
        TokenKind::Real(number) => Some(number),
        _ => None,
    }
}

fn at(place: u64) -> usize {
    usize::try_from(place).unwrap_or(usize::MAX)
}

/// How a stamp stands where the content of its page draws it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Standing {
    /// The space the content has made by then of the one it began in.
    space: [f64; 6],
    /// Whether the content has made a clip by then, which cuts whatever is
    /// drawn there.
    pub(super) cut: bool,
}

/// How what `content` draws where it first draws the XObject `name` stands.
/// `None` where it draws none, or cannot be followed as far.
fn standing_at(content: &[u8], name: &[u8]) -> Option<Standing> {
    let mut operators = Operators::new(content);
    let mut now = Standing {
        space: IDENTITY,
        cut: false,
    };
    let mut saved = Vec::new();
    loop {
        let Next::Operator(operator) = operators.next() else {
            return None;
        };
        let operands = operators.operands();
        match operator.name {
            b"q" if saved.len() < limits::MAX_NEST_DEPTH as usize => saved.push(now),
            b"q" => return None,
            // One with nothing to restore restores nothing.
            b"Q" => now = saved.pop().unwrap_or(now),
            b"cm" => {
                let matrix: Vec<f64> = operands.iter().filter_map(number).collect();
                now.space = then(matrix.try_into().ok()?, now.space);
            }
            b"W" | b"W*" => now.cut = true,
            b"Do" => {
                let drawn = operands.last().map(|operand| &operand.kind);
                if matches!(drawn, Some(TokenKind::Name(drawn)) if drawn == name) {
                    return Some(now);
                }
            }
            _ => {}
        }
    }
}

/// `appearance`, a default appearance string (12.7.3.3), with the lengths in
/// it, of which the size of the type is one, `times` as long. `None` where it
/// states none.
fn sized(appearance: &[u8], times: f64) -> Option<Vec<u8>> {
    let mut operators = Operators::new(appearance);
    let mut out = Vec::with_capacity(appearance.len() + 8);
    let mut from = 0;
    while let Next::Operator(operator) = operators.next() {
        if !matches!(operator.name, b"Tf" | b"Tc" | b"Tw" | b"TL" | b"Ts") {
            continue;
        }
        let Some(token) = operators.operands().last() else {
            continue;
        };
        // A size of nothing is one the reader chooses.
        if let Some(length) = number(token).filter(|length| *length != 0.0) {
            out.extend_from_slice(appearance.get(from..at(token.start))?);
            write_own_real(&mut out, length * times);
            from = at(token.end);
        }
    }
    out.extend_from_slice(appearance.get(from..).filter(|_| from > 0)?);
    Some(out)
}

/// `content` with the box each marked-content sequence in it says it has
/// (14.8.2.2.2), which is in the page's own space whatever the content has
/// made of it, through `change`. `None` where none says one.
fn boxed(content: &[u8], change: &Change) -> Option<Vec<u8>> {
    let mut operators = Operators::new(content);
    let mut out = Vec::new();
    let mut from = 0;
    while let Next::Operator(operator) = operators.next() {
        if !matches!(operator.name, b"BDC" | b"DP") {
            continue;
        }
        let operands = operators.operands();
        for (key, value) in operands.iter().zip(operands.windows(6).skip(1)) {
            let [open, x0, y0, x1, y1, close] = value else {
                continue;
            };
            let bounds = matches!(&key.kind, TokenKind::Name(name) if name == b"BBox")
                && open.kind == TokenKind::ArrayOpen
                && close.kind == TokenKind::ArrayClose;
            let corners = [x0, y0, x1, y1].map(number);
            if let (true, [Some(x0), Some(y0), Some(x1), Some(y1)]) = (bounds, corners) {
                out.extend_from_slice(content.get(from..at(open.end))?);
                let rect = change.rect(ordered([x0, y0, x1, y1]));
                for (nth, side) in [rect.x0, rect.y0, rect.x1, rect.y1].into_iter().enumerate() {
                    out.extend_from_slice(if nth == 0 { b"" } else { b" " });
                    write_own_real(&mut out, side);
                }
                from = at(close.start);
            }
        }
    }
    out.extend_from_slice(content.get(from..).filter(|_| from > 0)?);
    Some(out)
}

/// The rectangle two of whose corners `corners` are.
fn ordered([x0, y0, x1, y1]: [f64; 4]) -> Rect {
    Rect {
        x0: x0.min(x1),
        y0: y0.min(y1),
        x1: x0.max(x1),
        y1: y0.max(y1),
    }
}

fn reals(values: &[f64]) -> Object {
    Object::Array(values.iter().copied().map(Object::Real).collect())
}

fn sides(rect: Rect) -> Object {
    reals(&[rect.x0, rect.y0, rect.x1, rect.y1])
}

/// What becomes of a page's space: it is turned by quarters, made larger or
/// smaller, and moved.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Change {
    matrix: [f64; 6],
    /// How many times as long a length is.
    scale: f64,
    /// How many quarters of a turn, clockwise.
    quarters: usize,
}

impl Change {
    /// The change `matrix` makes, or `None` for one that makes another shape
    /// of what goes through it, or that leaves nothing of it.
    fn of(matrix: [f64; 6]) -> Option<Change> {
        // A zero is a zero, whichever its sign.
        let matrix = matrix.map(|number| number + 0.0);
        let [a, b, c, d, ..] = matrix;
        let mut scales = (0usize..).zip([a, -b, -a, b]);
        let (quarters, scale) = scales.find(|(_, scale)| *scale > 0.0)?;
        let whole = match quarters % 2 {
            0 => b == 0.0 && c == 0.0 && a == d,
            _ => a == 0.0 && d == 0.0 && b == -c,
        };
        let usable = whole && matrix.iter().all(|number| number.is_finite());
        usable.then_some(Change {
            matrix,
            scale,
            quarters,
        })
    }

    /// Whether everything stays where it is.
    fn is_none(&self) -> bool {
        self.matrix == IDENTITY
    }

    fn point(&self, point: [f64; 2]) -> [f64; 2] {
        through(point, self.matrix)
    }

    /// [`Change::point`] for a point one of whose numbers may not be stated:
    /// each of what comes of it is one of its two.
    fn partly(&self, [x, y]: [Option<f64>; 2]) -> [Option<f64>; 2] {
        let [a, b, c, d, e, f] = self.matrix;
        match self.quarters % 2 {
            0 => [x.map(|x| a * x + e), y.map(|y| d * y + f)],
            _ => [y.map(|y| c * y + e), x.map(|x| b * x + f)],
        }
    }

    /// The coordinates of points one after another, each point through the
    /// change.
    fn points(&self, numbers: &[f64]) -> Object {
        let mut moved = Vec::with_capacity(numbers.len());
        for point in numbers.chunks(2) {
            match point {
                [x, y] => moved.extend(self.point([*x, *y])),
                odd => moved.extend(odd),
            }
        }
        reals(&moved)
    }

    fn rect(&self, rect: Rect) -> Rect {
        let [x0, y0] = self.point([rect.x0, rect.y0]);
        let [x1, y1] = self.point([rect.x1, rect.y1]);
        ordered([x0, y0, x1, y1])
    }

    /// The change without what it moves by.
    fn linear(&self) -> [f64; 6] {
        let [a, b, c, d, ..] = self.matrix;
        [a, b, c, d, 0.0, 0.0]
    }

    /// The turn alone.
    fn turn(&self) -> [f64; 6] {
        self.linear().map(|number| number / self.scale)
    }

    /// From the lower left corner of what `rect` becomes to where `rect`'s own
    /// goes, which a turn makes another corner.
    fn slip(&self, rect: Rect) -> [f64; 2] {
        let now = self.rect(rect);
        let [x, y] = self.point([rect.x0, rect.y0]);
        [x - now.x0, y - now.y0]
    }

    /// What becomes of a thing that stands upright however its page is turned
    /// (12.5.3): the point `at` it pivots about goes where the change takes it,
    /// and the thing is as much larger, and not turned.
    fn upright_at(&self, at: [f64; 2]) -> Change {
        let ([x, y], scale) = (self.point(at), self.scale);
        let moved = [x - scale * at[0], y - scale * at[1]];
        Change {
            matrix: [scale, 0.0, 0.0, scale, moved[0], moved[1]],
            scale,
            quarters: 0,
        }
    }

    /// The turn of the unit square that parts of a box are said in, where the
    /// box is said by two opposite corners in any order and is upright
    /// afterwards.
    fn of_square(&self, [x0, y0, x1, y1]: [f64; 4]) -> [f64; 6] {
        let upright = |from: f64, to: f64| match from <= to {
            true => (1.0, 0.0),
            false => (-1.0, 1.0),
        };
        let ((across, e), (up, f)) = (upright(x0, x1), upright(y0, y1));
        let turned = match self.quarters {
            1 => [0.0, -1.0, 1.0, 0.0, 0.0, 1.0],
            2 => [-1.0, 0.0, 0.0, -1.0, 1.0, 1.0],
            3 => [0.0, 1.0, -1.0, 0.0, 1.0, 0.0],
            _ => IDENTITY,
        };
        then([across, 0.0, 0.0, up, e, f], turned)
    }
}

/// A page laid out anew ([`DocumentEditor::lay_out_pages`]).
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub struct PageLayout {
    /// Its place in the document.
    pub page: u32,
    /// What takes a point of the default user space it has to where that is in
    /// the one it gets: quarters of a turn, a uniform scale and a move, one
    /// after another.
    pub matrix: [f64; 6],
    /// Boxes it gets, in its new space, each for what the matrix makes of the
    /// one it has.
    pub boxes: Vec<(PageBoundary, Rect)>,
    /// Where in its new space what it draws is seen: none of it anywhere else.
    /// `None` for wherever it is.
    pub cut: Option<Rect>,
}

/// What becomes of a page.
struct Laid<'a> {
    change: Change,
    boxes: &'a [(PageBoundary, Rect)],
    cut: Option<Rect>,
}

impl Laid<'_> {
    /// Its box `boundary`, where the one it has is `had`.
    fn boundary(&self, boundary: PageBoundary, had: Option<Rect>) -> Option<Rect> {
        let given = self.boxes.iter().find(|(given, _)| *given == boundary);
        let given = given.map(|(_, given)| *given);
        given.or_else(|| Some(self.change.rect(had?)))
    }

    /// Whether the page is on other paper, or another part of it is shown.
    fn is_other(&self) -> bool {
        !self.boxes.is_empty() || self.cut.is_some()
    }
}

/// Changes being made to the spaces of pages.
#[derive(Default)]
struct Moving {
    /// What becomes of each page's, and what the page shows of it then, by the
    /// page's object.
    pages: BTreeMap<u32, (Change, Rect)>,
    /// The objects of the pages changed, by the pages' places.
    places: BTreeMap<u32, u32>,
    /// The streams that go before a page's own, by the matrix of its change
    /// and by where it is cut.
    before: BTreeMap<([u64; 6], Option<[u64; 4]>), ObjRef>,
    /// What was made of the pages' own streams, by what each is and the matrix
    /// of the change; `None` for one that a change leaves as it is.
    told: BTreeMap<(u32, [u64; 6]), Option<ObjRef>>,
    /// The media box of the page being changed, as its change has it and as it
    /// gets it.
    paper: Option<(Rect, Rect)>,
    /// Copies of patterns and forms, by what each is a copy of and what the
    /// `/Matrix` of that is followed by in it.
    placed: BTreeMap<(u32, [u64; 6]), ObjRef>,
    /// The resources made for pages, by those the pages had, as they are
    /// written, and the matrix of the change.
    resources: BTreeMap<(Vec<u8>, [u64; 6]), ObjRef>,
    /// What [`DocumentEditor::scoped`] made of resources, by the same.
    scoped: BTreeMap<Vec<u8>, Dict>,
    /// The annotations changed.
    met: BTreeSet<u32>,
    /// The numbers that stay as they are of what is being written, and are
    /// stated more closely than six decimals ([`long_reals`]): what other
    /// objects stated, and what is a ratio and no length.
    stated: Vec<u64>,
    /// What something named that names it no longer.
    gone: Vec<ObjRef>,
}

impl Moving {
    /// Puts `value` under `key` of `dict` for what is there, which resolves to
    /// `had`.
    fn replace(&mut self, dict: &mut Dict, key: Name, had: &Object, value: Object) {
        long_reals(had, &mut self.stated);
        self.gone.extend(dict.get_ref(key));
        dict.insert(key, value);
    }

    /// `ratio`, which is written to every digit: it is multiplied by lengths,
    /// and six decimals of one are off by as many times as much.
    fn ratio(&mut self, ratio: Object) -> Object {
        long_reals(&ratio, &mut self.stated);
        ratio
    }
}

/// Where a page's resources name something that draws with them, having none
/// of its own (7.8.3).
struct Bare {
    category: Name,
    name: Name,
    /// The entry of the graphics state dictionary there it is in: the group of
    /// its soft mask, or its font.
    within: Option<Name>,
    drawn: ObjRef,
}

impl DocumentEditor {
    /// Lays pages out anew: in another default user space, on other paper, or
    /// with another part of them shown.
    ///
    /// A page draws what it drew, through the matrix of its layout, and what
    /// the document states in the page's space it states in the new one: the
    /// page's boundaries, but for those the layout has for it; its annotations,
    /// with their lengths, the size of their type and, where the space is
    /// turned, their looks; its viewports, whose measures measure what they
    /// did; the boxes its marked-content sequences say; the beads on it; every
    /// destination that leads to it; and the boxes and the lengths of the
    /// structure elements on it. An annotation that does not turn with its page
    /// (12.5.3) is not turned here either, and a watermark annotation stands on
    /// paper as large as the page is by then (12.5.6.22) where it stands on the
    /// page. `/Rotate`, `/UserUnit` and what a producer keeps there of its own
    /// (14.5) stay as they are, and a thumbnail (12.3.4) goes with what it was
    /// one of: a page that stood another way, or on other paper.
    ///
    /// Of what a page draws no more is seen than its layout says. That is no
    /// rule for what is drawn on it afterwards, nor for its annotations, which
    /// are no part of its content.
    ///
    /// Returns false, having changed nothing, for a page that does not exist,
    /// for one page given twice, by its place or because the document has it at
    /// two ([`DocumentEditor::part_page`]), and for a matrix that does anything
    /// but what a layout's may.
    ///
    /// Plumbing, hidden as [`DocumentEditor::record_copy`] is: the facade's
    /// page geometry is made of it.
    #[doc(hidden)]
    pub fn lay_out_pages(&mut self, layouts: &[PageLayout]) -> bool {
        let _entry = self.enter("lay_out_pages");
        let mut moving = Moving::default();
        let mut pages = Vec::with_capacity(layouts.len());
        for layout in layouts {
            let page = self.page_ref(layout.page);
            let dict = page.and_then(|page| self.dict_of(page));
            let change = Change::of(layout.matrix);
            let (Some(page), Some(dict), Some(change)) = (page, dict, change) else {
                return false;
            };
            let laid = Laid {
                change,
                boxes: &layout.boxes,
                cut: layout.cut,
            };
            let (media, crop) = self.outer_boxes(&dict);
            let media = laid.boundary(PageBoundary::MediaBox, Some(media));
            let crop = laid.boundary(PageBoundary::CropBox, crop);
            let shown = crop
                .zip(media)
                .and_then(|(crop, media)| crop.intersect(&media));
            let shown = shown.or(media).unwrap_or(Rect::US_LETTER);
            if moving.pages.insert(page.num, (change, shown)).is_some() {
                return false;
            }
            moving.places.insert(layout.page, page.num);
            pages.push((page, laid));
        }
        pages.retain(|(_, laid)| !laid.change.is_none() || laid.is_other());
        if pages.is_empty() {
            return true;
        }
        for (page, laid) in pages {
            self.change_page(page, &laid, &mut moving);
        }
        // What is said of a page that stays in its space stays said.
        moving.pages.retain(|_, (change, _)| !change.is_none());
        if !moving.pages.is_empty() {
            self.change_mentions(&mut moving);
        }
        self.delete_unreached(&moving.gone);
        true
    }

    /// How the XObject `name` stands where the content of `page` draws it.
    pub(super) fn standing_of(&self, page: ObjRef, name: &[u8]) -> Option<Standing> {
        standing_at(&self.joined_contents(page).bytes, name)
    }

    /// `form` as a page is to draw it where what it draws stands like `at`, so
    /// that it stands there in the page's default user space, whatever the
    /// content has made of that by then: `form` itself, or a copy whose
    /// `/Matrix` takes back what the content did.
    pub(super) fn stood(&mut self, form: ObjRef, at: Option<Standing>) -> ObjRef {
        let form = self.object_named(&Object::Ref(form)).unwrap_or(form);
        let space = at.map(|at| at.space).filter(|space| *space != IDENTITY);
        let (Some(back), Some(mut dict)) = (space.and_then(undone), self.dict_of(form)) else {
            return form;
        };
        self.place(&mut dict, back);
        // One page after another may ask for the same.
        let made = self.copies.iter().filter(|(_, of)| **of == form);
        let made: Vec<ObjRef> = made.map(|(copy, _)| ObjRef::new(copy, 0)).collect();
        let known = made.into_iter().find(|copy| {
            let same = self.dict_of(*copy).is_some_and(|copy| copy == dict);
            same && matches!(
                (self.stored_data(*copy), self.stored_data(form)),
                (Ok(Some(copy)), Ok(Some(form))) if copy == form
            )
        });
        known.or_else(|| self.second(form, dict)).unwrap_or(form)
    }

    /// The dictionary that `r` names, which may be a stream's.
    pub(super) fn dict_of(&self, r: ObjRef) -> Option<Dict> {
        let (_, object) = self.object_behind(r)?;
        object.as_dict().cloned()
    }

    /// The rectangle `dict` has under `key`.
    fn rect_of(&self, dict: &Dict, key: Name) -> Option<Rect> {
        Rect::read(self, dict, key)
    }

    /// The media box and the crop box of a page whose dictionary is `page`, its
    /// own or the ones it inherits, neither held to the other: US Letter for
    /// the media box of one that has none, which is how it is read.
    pub(super) fn outer_boxes(&self, page: &Dict) -> (Rect, Option<Rect>) {
        let rect = |value: &Object| Rect::of(self, value);
        let media = self.inherited(page, Name::MEDIA_BOX, rect);
        let media = media.filter(|media| !media.is_empty());
        let crop = self.inherited(page, self.intern(b"CropBox"), rect);
        (media.unwrap_or(Rect::US_LETTER), crop)
    }

    /// The numbers `value` is a list of, or `None` where it is no list, or one
    /// of anything else too.
    fn numbers(&self, value: &Object) -> Option<Vec<f64>> {
        let items = value.as_array()?.iter();
        items.map(|item| self.resolve(item).as_number()).collect()
    }

    /// `value` with every number in it, or in the lists in it, `times` as much.
    fn times(&self, value: &Object, times: f64, depth: u32) -> Object {
        match &*self.resolve(value) {
            Object::Array(items) if depth < limits::MAX_NEST_DEPTH => {
                let items = items.iter().map(|item| self.times(item, times, depth + 1));
                Object::Array(items.collect())
            }
            Object::Array(_) => Object::Null,
            other => match other.as_number() {
                Some(number) => Object::Real(number * times),
                None => other.clone(),
            },
        }
    }

    /// Writes `object` at `at`, whose data stays what it was where that is a
    /// stream.
    fn restate(&mut self, at: ObjRef, object: Object, moving: &mut Moving) {
        let stated = std::mem::take(&mut moving.stated);
        match (self.stored_data(at), object) {
            (Ok(Some(data)), Object::Dict(dict)) => self.put_stream(at, StreamData { dict, data }),
            (Ok(Some(_)), _) => {}
            (_, object) => self.put_among(at, object, stated),
        }
    }

    /// An object of its own that is `at` with the dictionary `dict`, every
    /// number of which is to stay as it is.
    fn second(&mut self, at: ObjRef, dict: Dict) -> Option<ObjRef> {
        let data = self.stored_data(at).ok()?;
        let copy = self.allocate();
        match data {
            Some(data) => self.put_stream_stated(copy, StreamData { dict, data }),
            None => self.put_stated(copy, Object::Dict(dict)),
        }
        self.record_copy(copy, at);
        Some(copy)
    }

    /// Has the `/Matrix` of `dict`, a pattern or a form, followed by `by`: to
    /// six decimals in what it moves by, and to every digit in the rest, as the
    /// `cm` is that it has to agree with.
    fn place(&self, dict: &mut Dict, by: [f64; 6]) {
        let key = self.intern(b"Matrix");
        let had = matrix_of(self, dict).unwrap_or(IDENTITY);
        let [a, b, c, d, e, f] = then(had, by);
        dict.insert(key, reals(&[a, b, c, d, written_real(e), written_real(f)]));
    }

    /// A copy of the pattern or the form that `named` leads to whose `/Matrix` is
    /// followed by `by`. `None` where that is what it is itself, or nothing is there.
    fn placed_by(&mut self, named: ObjRef, by: [f64; 6], moving: &mut Moving) -> Option<ObjRef> {
        if by == IDENTITY {
            return None;
        }
        let at = self.object_named(&Object::Ref(named))?;
        let key = (at.num, by.map(f64::to_bits));
        if let Some(copy) = moving.placed.get(&key) {
            return Some(*copy);
        }
        let mut dict = self.dict_of(at)?;
        self.place(&mut dict, by);
        let copy = self.second(at, dict)?;
        moving.placed.insert(key, copy);
        moving.gone.push(named);
        Some(copy)
    }

    /// Lays `page` out as `laid` says, with what is on it.
    fn change_page(&mut self, page: ObjRef, laid: &Laid<'_>, moving: &mut Moving) {
        let Some(mut dict) = self.dict_of(page) else {
            return;
        };
        let change = &laid.change;
        let (media, crop) = self.outer_boxes(&dict);
        let paper = laid.boundary(PageBoundary::MediaBox, Some(media));
        let paper = paper.unwrap_or(media);
        moving.paper = Some((change.rect(media), paper));
        for boundary in PageBoundary::ALL {
            let key = self.intern(boundary.key());
            let had = match boundary {
                PageBoundary::MediaBox => Some(media),
                PageBoundary::CropBox => crop,
                _ => self.rect_of(&dict, key),
            };
            let Some(now) = laid.boundary(boundary, had) else {
                continue;
            };
            // A page that says of no part of it that it is shown shows it all.
            let said = had.is_some() || boundary != PageBoundary::CropBox || now != paper;
            if said {
                moving.gone.extend(dict.get_ref(key));
                dict.insert(key, sides(now));
            }
        }
        let stays = change.is_none();
        let content = self.page_contents(page);
        if !content.is_empty() && (!stays || laid.cut.is_some()) {
            let mut parts = vec![Object::Ref(self.before(laid, moving))];
            for part in content {
                let told = match stays {
                    true => None,
                    false => self.part_through(part, change, moving),
                };
                if told.is_some() {
                    moving.gone.push(part);
                }
                parts.push(Object::Ref(told.unwrap_or(part)));
            }
            moving.gone.extend(dict.get_ref(Name::CONTENTS));
            dict.insert(Name::CONTENTS, Object::Array(parts));
        }
        if change.quarters != 0 || laid.is_other() {
            let thumbnail = self.intern(b"Thumb");
            moving.gone.extend(dict.get_ref(thumbnail));
            dict = without(&dict, thumbnail);
        }
        if !stays {
            self.change_resources(&mut dict, change, moving);
            self.change_viewports(&mut dict, change, moving);
        }
        // An annotation that is an object of its own is written by itself.
        self.change_annotations(&mut dict, change, moving);
        self.restate(page, Object::Dict(dict), moving);
    }

    /// `part`, one of a page's content streams, with the boxes it states of its
    /// marked content through `change`: one stream however often it is named by
    /// the pages that are changed so. `None` where it states none.
    fn part_through(
        &mut self,
        part: ObjRef,
        change: &Change,
        moving: &mut Moving,
    ) -> Option<ObjRef> {
        let key = (part.num, change.matrix.map(f64::to_bits));
        if let Some(told) = moving.told.get(&key) {
            return *told;
        }
        let content = self.stream_bytes(part);
        let told = content.and_then(|content| boxed(&content, change));
        let told = told.map(|told| self.new_content(told));
        moving.told.insert(key, told);
        told
    }

    /// The content stream that cuts what comes after it and takes it through a
    /// change, as `laid` says: one for all the pages that are laid out so.
    ///
    /// It saves no state, so that content with a `Q` more than it has `q`s
    /// restores what it did.
    fn before(&mut self, laid: &Laid<'_>, moving: &mut Moving) -> ObjRef {
        let bounds = laid
            .cut
            .map(|cut| [cut.x0, cut.y0, cut.width(), cut.height()]);
        let matrix = laid.change.matrix;
        let key = (
            matrix.map(f64::to_bits),
            bounds.map(|of| of.map(f64::to_bits)),
        );
        if let Some(before) = moving.before.get(&key) {
            return *before;
        }
        let mut data = Vec::new();
        if let Some(bounds) = bounds {
            for number in bounds {
                write_own_real(&mut data, number);
                data.push(b' ');
            }
            data.extend_from_slice(b"re W n\n");
        }
        if matrix != IDENTITY {
            for number in matrix {
                write_real(&mut data, number);
                data.push(b' ');
            }
            data.extend_from_slice(b"cm\n");
        }
        let before = self.new_content(data);
        moving.before.insert(key, before);
        before
    }

    /// Takes what stands in the page's own space of what the resources of
    /// `page` hold through `change`: the patterns its content paints with, and
    /// the boxes of its property lists. The page then has resources made of
    /// its own, with every page that had the same and is changed the same.
    fn change_resources(&mut self, page: &mut Dict, change: &Change, moving: &mut Moving) {
        let resources = self.effective_resources(page);
        let bounds = self.intern(b"BBox");
        let lists = self.resource_table(&resources, Name::PROPERTIES);
        let boxed = lists.iter().any(|(_, list)| {
            let list = self.resolve(list);
            let list = list.as_dict();
            list.is_some_and(|list| self.rect_of(list, bounds).is_some())
        });
        let painted = self.resource_table(&resources, Name::PATTERN);
        if !boxed && painted.is_empty() {
            return;
        }
        let mut said = Vec::new();
        let whole = Object::Dict(resources.clone());
        write_object(&mut said, &whole, self.doc.names_table());
        let key = (said, change.matrix.map(f64::to_bits));
        let made = match moving.resources.get(&key) {
            Some(made) => *made,
            None => {
                let resources = self.scoped(resources, &key.0, moving);
                let made = self.resources_through(resources, change, moving);
                moving.resources.insert(key, made);
                made
            }
        };
        moving.gone.extend(page.get_ref(Name::RESOURCES));
        page.insert(Name::RESOURCES, Object::Ref(made));
    }

    /// `resources`, written with their patterns and the boxes of their property
    /// lists through `change`.
    fn resources_through(
        &mut self,
        mut resources: Dict,
        change: &Change,
        moving: &mut Moving,
    ) -> ObjRef {
        let mut patterns = self.resource_table(&resources, Name::PATTERN);
        for pattern in patterns.values_mut() {
            match pattern {
                Object::Ref(at) => {
                    if let Some(copy) = self.placed_by(*at, change.matrix, moving) {
                        *pattern = Object::Ref(copy);
                    }
                }
                Object::Dict(pattern) => self.place(pattern, change.matrix),
                _ => {}
            }
        }
        let bounds = self.intern(b"BBox");
        let mut lists = self.resource_table(&resources, Name::PROPERTIES);
        let mut stated = Vec::new();
        for list in lists.values_mut() {
            let said = self.resolve(list);
            let Some(said) = said.as_dict() else {
                continue;
            };
            if let Some(had) = self.rect_of(said, bounds) {
                let mut said = said.clone();
                long_reals(&Object::Dict(said.clone()), &mut stated);
                said.insert(bounds, sides(change.rect(had)));
                *list = Object::Dict(said);
            }
        }
        for (category, table) in [(Name::PATTERN, patterns), (Name::PROPERTIES, lists)] {
            if !table.is_empty() {
                resources.insert(category, Object::Dict(table));
            }
        }
        // All but the boxes is as something states it, or a matrix.
        for (category, table) in resources.iter() {
            if *category != Name::PROPERTIES {
                long_reals(table, &mut stated);
            }
        }
        let made = self.allocate();
        self.put_among(made, Object::Dict(resources), stated);
        made
    }

    /// `resources`, which are written `said`, for a page whose patterns are
    /// about to be others: what they name that has none of its own, and so
    /// draws with the page's, is given them as they are. The patterns it paints
    /// with stand in its own space, which goes along with the content that
    /// draws it.
    fn scoped(&mut self, resources: Dict, said: &[u8], moving: &mut Moving) -> Dict {
        if let Some(scoped) = moving.scoped.get(said) {
            return scoped.clone();
        }
        let bare = self.bare(&resources);
        if bare.is_empty() {
            return resources;
        }
        let scope = self.allocate();
        let mut scoped = resources;
        let mut copies: BTreeMap<u32, ObjRef> = BTreeMap::new();
        for bare in bare {
            let copy = match copies.get(&bare.drawn.num) {
                Some(copy) => Some(*copy),
                None => self.dict_of(bare.drawn).and_then(|mut dict| {
                    dict.insert(Name::RESOURCES, Object::Ref(scope));
                    self.second(bare.drawn, dict)
                }),
            };
            let Some(copy) = copy else {
                continue;
            };
            copies.insert(bare.drawn.num, copy);
            let mut table = self.resource_table(&scoped, bare.category);
            moving.gone.push(bare.drawn);
            moving.gone.extend(table.get_ref(bare.name));
            let named = match bare.within {
                None => Object::Ref(copy),
                Some(within) => {
                    let state = table.get(bare.name).cloned().unwrap_or(Object::Null);
                    self.state_with(&state, within, copy)
                }
            };
            table.insert(bare.name, named);
            scoped.insert(bare.category, Object::Dict(table));
        }
        let mut stated = Vec::new();
        for (_, value) in scoped.iter() {
            long_reals(value, &mut stated);
        }
        self.put_among(scope, Object::Dict(scoped.clone()), stated);
        moving.scoped.insert(said.to_vec(), scoped.clone());
        scoped
    }

    /// What `resources` name that draws with them: forms, the groups of soft
    /// masks (11.6.5.2), Type 3 fonts (9.6.5) and the cells of patterns that
    /// have no resources of their own.
    fn bare(&self, resources: &Dict) -> Vec<Bare> {
        let [mask, group, kind] =
            [&b"SMask"[..], b"G", b"PatternType"].map(|name| self.intern(name));
        let [form, glyphs] = [&b"Form"[..], b"Type3"].map(|name| self.intern(name));
        let draws = |at: ObjRef, is: &dyn Fn(&Dict) -> bool| {
            let (at, drawn) = self.object_behind(at)?;
            let dict = drawn.as_dict()?;
            let own = self.resolve_key(dict, Name::RESOURCES);
            (own.as_dict().is_none() && is(dict)).then_some(at)
        };
        let of = |subtype: Name| {
            move |dict: &Dict| self.resolve_key(dict, Name::SUBTYPE).as_name() == Some(subtype)
        };
        let mut bare = Vec::new();
        for category in [Name::XOBJECT, Name::FONT, Name::PATTERN, Name::EXT_G_STATE] {
            for (name, named) in self.resource_table(resources, category).iter() {
                let mut found = |within, drawn: Option<ObjRef>| {
                    bare.extend(drawn.map(|drawn| Bare {
                        category,
                        name: *name,
                        within,
                        drawn,
                    }));
                };
                if category == Name::EXT_G_STATE {
                    let state = self.resolve(named);
                    let Some(state) = state.as_dict() else {
                        continue;
                    };
                    let masks = self.resolve_key(state, mask);
                    let masked = masks.as_dict().and_then(|mask| mask.get(group));
                    let masked = masked.and_then(|group| self.stream_named(group));
                    found(Some(mask), masked.and_then(|at| draws(at, &|_| true)));
                    let font = self.resolve_key(state, Name::FONT);
                    let font = font.as_array().and_then(|font| font.first()?.as_objref());
                    let font = font.and_then(|at| draws(at, &of(glyphs)));
                    found(Some(Name::FONT), font);
                    continue;
                }
                let drawn = named.as_objref().and_then(|at| match category {
                    Name::XOBJECT => draws(at, &of(form)),
                    Name::FONT => draws(at, &of(glyphs)),
                    _ => draws(at, &|dict| integer_at(self, dict, kind) == Some(1)),
                });
                found(None, drawn);
            }
        }
        bare
    }

    /// `state`, a graphics state dictionary, with `drawn` as the group of its
    /// soft mask or as its font, whichever `within` is the key of.
    fn state_with(&self, state: &Object, within: Name, drawn: ObjRef) -> Object {
        let state = self.resolve(state);
        let mut state = state.as_dict().cloned().unwrap_or_default();
        let had = self.resolve_key(&state, within);
        let now = match (*had).clone() {
            Object::Array(mut font) => {
                if let Some(first) = font.first_mut() {
                    *first = Object::Ref(drawn);
                }
                Object::Array(font)
            }
            Object::Dict(mut mask) => {
                mask.insert(self.intern(b"G"), Object::Ref(drawn));
                Object::Dict(mask)
            }
            other => other,
        };
        state.insert(within, now);
        Object::Dict(state)
    }

    /// Takes the annotations of `page` through `change`, and the pop-ups of
    /// those that have one.
    ///
    /// One that several pages list, which no page may do with another's
    /// (12.5.2), goes with the first of them.
    fn change_annotations(&mut self, page: &mut Dict, change: &Change, moving: &mut Moving) {
        let [key, popup] = [&b"Annots"[..], b"Popup"].map(|key| self.intern(key));
        let had = self.resolve_key(page, key);
        let mut listed = had.as_array().unwrap_or_default().to_vec();
        // A page that stays in its space may be on other paper, which is all
        // that one of the annotations says anything of.
        let print = self.intern(b"FixedPrint");
        let goes = |annotation: &Dict| !change.is_none() || annotation.contains_key(print);
        let (mut open, mut direct) = (Vec::new(), false);
        for entry in &mut listed {
            match entry {
                Object::Ref(annotation) => open.push(*annotation),
                Object::Dict(annotation) if goes(annotation) => {
                    direct = true;
                    open.extend(annotation.get_ref(popup));
                    self.change_annotation(annotation, change, moving);
                }
                _ => {}
            }
        }
        if direct {
            moving.replace(page, key, &had, Object::Array(listed));
        }
        // What the page is written with is no other object's.
        let of_page = std::mem::take(&mut moving.stated);
        while let Some(at) = open.pop() {
            let Some((at, mut annotation)) = self.dictionary_at(at) else {
                continue;
            };
            if goes(&annotation) && moving.met.insert(at.num) {
                open.extend(annotation.get_ref(popup));
                self.change_annotation(&mut annotation, change, moving);
                self.restate(at, Object::Dict(annotation), moving);
            }
        }
        moving.stated = of_page;
    }

    /// Takes what `annotation` states in the space of its page (12.5.2, 12.5.6)
    /// through `change`.
    fn change_annotation(&mut self, annotation: &mut Dict, change: &Change, moving: &mut Moving) {
        let rect = self.intern(b"Rect");
        let kind = self.resolve_key(annotation, Name::SUBTYPE).as_name();
        let kind = kind.and_then(|kind| self.doc.name_bytes(kind));
        let kind = kind.as_deref().unwrap_or_default();
        let had = self.rect_of(annotation, rect);
        let upright = had.filter(|_| change.quarters != 0 && is_upright(self, annotation));
        let upright = upright.map(|had| change.upright_at([had.x0, had.y1]));
        let change = upright.as_ref().unwrap_or(change);
        if let Some(had) = had {
            moving.gone.extend(annotation.get_ref(rect));
            annotation.insert(rect, sides(change.rect(had)));
        }
        for key in [
            &b"QuadPoints"[..],
            b"L",
            b"Vertices",
            b"CL",
            b"InkList",
            b"Path",
        ] {
            let key = self.intern(key);
            let had = self.resolve_key(annotation, key);
            let Some(items) = had.as_array() else {
                continue;
            };
            let moved = match self.numbers(&had) {
                Some(numbers) => change.points(&numbers),
                None => {
                    let lists = items.iter().map(|list| {
                        let numbers = self.numbers(&self.resolve(list));
                        numbers.map_or_else(|| list.clone(), |numbers| change.points(&numbers))
                    });
                    Object::Array(lists.collect())
                }
            };
            moving.replace(annotation, key, &had, moved);
        }
        self.change_measure(annotation, change, moving);
        if change.scale != 1.0 {
            self.change_lengths(annotation, kind, change.scale, moving);
        }
        if change.scale != 1.0 || change.quarters != 0 {
            self.change_sides(annotation, kind, (had, change), moving);
        }
        if let (b"Watermark", Some(rect)) = (kind, had) {
            self.change_print(annotation, rect, change, moving);
        }
        self.change_looks(annotation, change, moving);
    }

    /// Has the lengths `annotation`, one of `kind`, is drawn with `times` as
    /// long.
    fn change_lengths(&self, annotation: &mut Dict, kind: &[u8], times: f64, moving: &mut Moving) {
        let [border, style] = [&b"Border"[..], b"BS"].map(|key| self.intern(key));
        let bordered = !self.resolve_key(annotation, border).is_null();
        for key in [&b"LL"[..], b"LLE", b"LLO", b"CO", b"Border"] {
            let key = self.intern(key);
            let had = self.resolve_key(annotation, key);
            if !had.is_null() {
                let longer = self.times(&had, times, 0);
                moving.replace(annotation, key, &had, longer);
            }
        }
        let styled = self.resolve_key(annotation, style);
        if let Some(had) = styled.as_dict() {
            let [width, dashes, drawn] = [&b"W"[..], b"D", b"S"].map(|key| self.intern(key));
            let mut wider = had.clone();
            // Table 166: a unit wide where it says nothing, and dashes of
            // three.
            let one = self.resolve_key(had, width).as_number().unwrap_or(1.0);
            wider.insert(width, Object::Real(one * times));
            let dashed = self.resolve_key(had, dashes);
            if !dashed.is_null() {
                wider.insert(dashes, self.times(&dashed, times, 0));
            } else if self.resolve_key(had, drawn).as_name() == Some(dashes) {
                wider.insert(dashes, reals(&[3.0 * times]));
            }
            moving.replace(annotation, style, &styled, Object::Dict(wider));
        } else if !bordered && BORDERED.contains(&kind) {
            annotation.insert(border, reals(&[0.0, 0.0, times]));
        }

        // The size of its type, which a widget may have of the field it is one
        // of, or of the form (12.7.3.3).
        let key = self.intern(b"DA");
        let string = |value: &Object| value.as_string().map(|string| string.bytes.clone());
        let had = self.resolve_key(annotation, key);
        let mut appearance = string(&had);
        if appearance.is_none() && kind == b"Widget" {
            appearance = self.inherited(annotation, key, string).or_else(|| {
                let form = self.resolve_key(&self.catalog()?, self.intern(b"AcroForm"));
                string(&self.resolve_key(form.as_dict()?, key))
            });
        }
        if let Some(larger) = appearance.and_then(|appearance| sized(&appearance, times)) {
            let larger = Object::String(PdfString::literal(larger));
            moving.replace(annotation, key, &had, larger);
        }
    }

    /// Takes what `annotation`, one of `kind` whose rectangle was `rect`, says
    /// of its sides and of its turn through `change`.
    fn change_sides(
        &mut self,
        annotation: &mut Dict,
        kind: &[u8],
        (rect, change): (Option<Rect>, &Change),
        moving: &mut Moving,
    ) {
        let quarters = change.quarters;
        // How far what it draws is within each side of its rectangle: the left
        // one, the top, the right and the bottom (12.5.6.6).
        let key = self.intern(b"RD");
        let had = self.resolve_key(annotation, key);
        let within = self.numbers(&had).map(<[f64; 4]>::try_from);
        if let Some(Ok(mut within)) = within {
            within.rotate_right(quarters);
            let within = within.map(|side| side * change.scale);
            moving.replace(annotation, key, &had, reals(&within));
        }
        // The radii of its corners, across and up.
        let key = self.intern(b"Border");
        let had = self.resolve_key(annotation, key);
        if let (1, [across, up, rest @ ..]) = (quarters % 2, had.as_array().unwrap_or_default()) {
            let turned = [up, across].into_iter().chain(rest).cloned().collect();
            moving.replace(annotation, key, &had, Object::Array(turned));
        }
        // The part of it a 3D view is in, about its middle (13.6.2).
        let key = self.intern(b"3DB");
        if let Some(had) = self.rect_of(annotation, key) {
            let matrix = change.linear();
            let about = Change { matrix, ..*change };
            moving.gone.extend(annotation.get_ref(key));
            annotation.insert(key, sides(about.rect(had)));
        }
        if quarters != 0 && matches!(kind, b"Widget" | b"Screen") {
            let [key, turned] = [&b"MK"[..], b"R"].map(|key| self.intern(key));
            let had = self.resolve_key(annotation, key);
            let mut looks = had.as_dict().cloned().unwrap_or_default();
            // Counterclockwise, where the space is turned clockwise.
            let was = self.resolve_key(&looks, turned).as_int().unwrap_or(0);
            let now = was.rem_euclid(360) - 90 * quarters as i64;
            looks.insert(turned, Object::Int(now.rem_euclid(360)));
            moving.replace(annotation, key, &had, Object::Dict(looks));
        }
        let Some(rect) = rect else {
            return;
        };
        if kind == b"Redact" {
            // What is drawn over what it takes out, from its lower left corner.
            let key = self.intern(b"RO");
            let [x, y] = change.slip(rect);
            let by = then(change.linear(), [1.0, 0.0, 0.0, 1.0, x, y]);
            let form = annotation.get_ref(key);
            if let Some(copy) = form.and_then(|form| self.placed_by(form, by, moving)) {
                annotation.insert(key, Object::Ref(copy));
            }
        }
    }

    /// Takes how `annotation`, a watermark whose rectangle was `rect`, is
    /// placed on paper (12.5.6.22) through `change`: from its lower left corner
    /// and by parts of the paper across and up. On paper as large as the page
    /// then is it stands as far from where it is on the page as it did.
    fn change_print(
        &self,
        annotation: &mut Dict,
        rect: Rect,
        change: &Change,
        moving: &mut Moving,
    ) {
        let [key, matrix, across, up] =
            [&b"FixedPrint"[..], b"Matrix", b"H", b"V"].map(|key| self.intern(key));
        let had = self.resolve_key(annotation, key);
        let (Some(print), Some(back)) = (had.as_dict(), undone(change.linear())) else {
            return;
        };
        // What the paper is wider and higher by, and how far its corner is from
        // the one it had.
        let (moved, paper) = moving.paper.unwrap_or((rect, rect));
        let wider = [
            paper.width() - moved.width(),
            paper.height() - moved.height(),
        ];
        let corner = [paper.x0 - moved.x0, paper.y0 - moved.y0];
        let turned = change.scale != 1.0 || change.quarters != 0;
        if !turned && wider == [0.0; 2] && corner == [0.0; 2] {
            return;
        }
        let part = |key| self.resolve_key(print, key).as_number().unwrap_or(0.0);
        let parts = [part(across), part(up)];
        let [now, above] = through(parts, change.of_square([0.0, 0.0, 1.0, 1.0]));
        let mut print = print.clone();
        let placed = matrix_of(self, &print).unwrap_or(IDENTITY);
        let [x, y] = change.slip(rect);
        let placed = then(then(back, placed), change.linear());
        let [a, b, c, d, e, f] = then([1.0, 0.0, 0.0, 1.0, -x, -y], placed);
        let e = written_real(e - corner[0] - now * wider[0]);
        let f = written_real(f - corner[1] - above * wider[1]);
        print.insert(matrix, moving.ratio(reals(&[a, b, c, d, e, f])));
        print.insert(across, moving.ratio(Object::Real(now)));
        print.insert(up, moving.ratio(Object::Real(above)));
        moving.replace(annotation, key, &had, Object::Dict(print));
    }

    /// Takes the looks of `annotation` (12.5.5) through `change`. A form that
    /// has a box is fitted to the rectangle of its annotation, whose place and
    /// size it follows, so that a turn alone is its own to make; one that has
    /// none is drawn where its matrix puts it.
    fn change_looks(&mut self, annotation: &mut Dict, change: &Change, moving: &mut Moving) {
        let key = self.intern(b"AP");
        let had = self.resolve_key(annotation, key);
        let Some(looks) = had.as_dict() else {
            return;
        };
        let mut looks = looks.clone();
        let mut changed = false;
        for look in looks.values_mut() {
            if self.stream_named(look).is_some() {
                changed |= self.change_look(look, change, moving);
                continue;
            }
            // A look for each of its states.
            let had = self.resolve(look);
            let Some(states) = had.as_dict() else {
                continue;
            };
            let mut states = states.clone();
            let mut other = false;
            for state in states.values_mut() {
                other |= self.change_look(state, change, moving);
            }
            if other {
                moving.gone.extend(look.as_objref());
                *look = Object::Dict(states);
                changed = true;
            }
        }
        if changed {
            moving.replace(annotation, key, &had, Object::Dict(looks));
        }
    }

    /// Has `look`, where that is a form, one that is turned by `change`, and
    /// returns whether it is another than it was.
    fn change_look(&mut self, look: &mut Object, change: &Change, moving: &mut Moving) -> bool {
        let form = self.stream_named(look);
        let form = form.and_then(|form| Some((form, self.dict_of(form)?)));
        let Some((form, dict)) = form else {
            return false;
        };
        let by = match self.rect_of(&dict, self.intern(b"BBox")) {
            Some(_) => change.turn(),
            None => change.matrix,
        };
        let copy = self.placed_by(form, by, moving);
        if let Some(copy) = copy {
            *look = Object::Ref(copy);
        }
        copy.is_some()
    }

    /// Takes the viewports of `page` (12.9 Table 260) through `change`. Each is
    /// the page's own afterwards.
    fn change_viewports(&mut self, page: &mut Dict, change: &Change, moving: &mut Moving) {
        let [key, bounds, measure] = [&b"VP"[..], b"BBox", b"Measure"].map(|key| self.intern(key));
        let had = self.resolve_key(page, key);
        let Some(listed) = had.as_array() else {
            return;
        };
        let mut listed = listed.to_vec();
        for entry in &mut listed {
            let viewport = self.resolve(entry);
            let Some(mut dict) = viewport.as_dict().cloned() else {
                continue;
            };
            let corners = self.numbers(&self.resolve_key(&dict, bounds));
            let Some(Ok(corners)) = corners.map(<[f64; 4]>::try_from) else {
                continue;
            };
            long_reals(&viewport, &mut moving.stated);
            self.change_measure(&mut dict, change, moving);
            let had = self.resolve_key(&dict, measure);
            let geographic = self.intern(b"GEO");
            let map = had.as_dict();
            let is_map =
                |map: &&Dict| self.resolve_key(map, Name::SUBTYPE).as_name() == Some(geographic);
            let map = map.filter(is_map);
            // The first is the lower left one of the axes that are measured
            // along, and the second their upper right, which is how those are
            // turned. A map has its own turn in its positions.
            let mut now = change.points(&corners);
            if let Some(map) = map.filter(|_| change.quarters != 0) {
                let map = self.turned_map(map.clone(), change.of_square(corners));
                let map = moving.ratio(Object::Dict(map));
                moving.replace(&mut dict, measure, &had, map);
                now = sides(change.rect(ordered(corners)));
            }
            dict.insert(bounds, now);
            moving.gone.extend(entry.as_objref());
            *entry = Object::Dict(dict);
        }
        moving.replace(page, key, &had, Object::Array(listed));
    }

    /// `map` (12.9 Table 269) with its positions, which are in the unit square,
    /// through `square`.
    fn turned_map(&self, mut map: Dict, square: [f64; 6]) -> Dict {
        for key in [&b"LPTS"[..], b"Bounds"] {
            let key = self.intern(key);
            let numbers = self.numbers(&self.resolve_key(&map, key));
            if let Some(mut numbers) = numbers {
                for position in numbers.chunks_exact_mut(2) {
                    if let [x, y] = position {
                        [*x, *y] = through([*x, *y], square);
                    }
                }
                map.insert(key, reals(&numbers));
            }
        }
        // Three numbers for each of a position's two and its height, and for
        // one, whose sum over the four says where the position is.
        let key = self.intern(b"PCSM");
        let matrix = self.numbers(&self.resolve_key(&map, key));
        if let (Some(mut matrix), Some(back)) = (matrix, undone(square)) {
            let [a, b, c, d, e, f] = back;
            if let [x0, x1, x2, y0, y1, y2, _, _, _, w0, w1, w2] = matrix.as_mut_slice() {
                for (x, y, w) in [(x0, y0, w0), (x1, y1, w1), (x2, y2, w2)] {
                    let (across, up) = (*x, *y);
                    *x = across * a + up * b;
                    *y = across * c + up * d;
                    *w += across * e + up * f;
                }
                map.insert(key, reals(&matrix));
            }
        }
        map
    }

    /// Takes the measure `dict` has (12.9 Table 262), a viewport or an
    /// annotation, through `change`: where it starts, and what a unit of the
    /// space stands for along its axes.
    fn change_measure(&self, dict: &mut Dict, change: &Change, moving: &mut Moving) {
        let key = self.intern(b"Measure");
        let had = self.resolve_key(dict, key);
        let Some(measure) = had.as_dict() else {
            return;
        };
        let mut measure = measure.clone();
        let mut changed = false;
        let origin = self.intern(b"O");
        let from = self.numbers(&self.resolve_key(&measure, origin));
        if let Some(from) = from.filter(|from| from.len() == 2) {
            measure.insert(origin, change.points(&from));
            changed = true;
        }
        let factor = self.intern(b"C");
        for axis in [&b"X"[..], b"Y"].iter().filter(|_| change.scale != 1.0) {
            let axis = self.intern(axis);
            let formats = self.resolve_key(&measure, axis);
            let Some([first, rest @ ..]) = formats.as_array() else {
                continue;
            };
            let first = self.resolve(first);
            let unit = first.as_dict().map(|first| self.resolve_key(first, factor));
            let unit = unit.and_then(|unit| unit.as_number());
            let (Some(unit), Some(mut largest)) = (unit, first.as_dict().cloned()) else {
                continue;
            };
            long_reals(&formats, &mut moving.stated);
            long_reals(&first, &mut moving.stated);
            largest.insert(factor, moving.ratio(Object::Real(unit / change.scale)));
            let formats = std::iter::once(Object::Dict(largest)).chain(rest.iter().cloned());
            measure.insert(axis, Object::Array(formats.collect()));
            changed = true;
        }
        if changed {
            moving.replace(dict, key, &had, Object::Dict(measure));
        }
    }

    /// Takes what everything else in the document states in the space of a page
    /// that is changed along: destinations, the beads of articles, and the
    /// structure.
    fn change_mentions(&mut self, moving: &mut Moving) {
        let live = crate::sort::set(self.reached(&self.merged_trailer(), &BTreeMap::new()));
        let telling = Telling::new(self, moving);
        let mut told = Vec::new();
        for number in live {
            let at = ObjRef::new(number, 0);
            let mut left = Left::default();
            let object = Resolve::get(self, at).ok();
            if let Some(object) = object.and_then(|object| telling.retold(&object, &mut left, 0)) {
                told.push((at, object, left));
            }
        }
        for (at, object, left) in told {
            moving.stated = left.stated;
            moving.gone.extend(left.gone);
            self.restate(at, object, moving);
        }
    }
}

/// What saying an object anew leaves behind: the numbers other objects stated
/// that it states now ([`long_reals`]), and those it named and names no longer.
#[derive(Default)]
struct Left {
    stated: Vec<u64>,
    gone: Vec<ObjRef>,
}

/// What an object says of the pages that are changed, said anew.
struct Telling<'a> {
    on: &'a DocumentEditor,
    pages: &'a BTreeMap<u32, (Change, Rect)>,
    places: &'a BTreeMap<u32, u32>,
    /// The classes structure elements may be of (14.7.5.2).
    classes: Dict,
    /// The first page that something in a structure element names, or in what
    /// it has as `/K`, as far as that has been asked.
    found: RefCell<BTreeMap<u32, Option<ObjRef>>>,
    /// The kinds of destination that say where, in the order
    /// [`Telling::destination`] knows them by.
    kinds: [Name; 6],
    elsewhere: [Name; 2],
    named: Name,
    data: Name,
    page: Name,
    kids: Name,
    on_page: Name,
    bead: [Name; 3],
    attributes: Name,
    class: Name,
    owner: Name,
    owners: [Name; 2],
    bounds: Name,
    lengths: [Name; 15],
}

impl<'a> Telling<'a> {
    fn new(on: &'a DocumentEditor, moving: &'a Moving) -> Telling<'a> {
        let name = |name: &[u8]| on.intern(name);
        let catalog = on.catalog().unwrap_or_default();
        let structure = on.resolve_key(&catalog, name(b"StructTreeRoot"));
        let classes = structure
            .as_dict()
            .map(|root| on.resolve_key(root, name(b"ClassMap")));
        let classes = classes.and_then(|classes| classes.as_dict().cloned());
        Telling {
            on,
            pages: &moving.pages,
            places: &moving.places,
            classes: classes.unwrap_or_default(),
            found: RefCell::default(),
            kinds: [&b"XYZ"[..], b"FitH", b"FitBH", b"FitV", b"FitBV", b"FitR"].map(name),
            elsewhere: [&b"GoToR"[..], b"GoToE"].map(name),
            named: name(b"S"),
            data: name(b"D"),
            page: name(b"Pg"),
            kids: name(b"K"),
            on_page: name(b"P"),
            bead: [&b"N"[..], b"V", b"R"].map(name),
            attributes: name(b"A"),
            class: name(b"C"),
            owner: name(b"O"),
            owners: [&b"Layout"[..], b"Artifact"].map(name),
            bounds: name(b"BBox"),
            lengths: LENGTHS.map(name),
        }
    }

    /// `value` with what is in it about a page that is changed as it is then,
    /// or `None` where there is nothing.
    fn retold(&self, value: &Object, left: &mut Left, depth: u32) -> Option<Object> {
        if depth > limits::MAX_NEST_DEPTH {
            return None;
        }
        match value {
            Object::Array(items) => {
                if let Some(told) = self.destination(items) {
                    return Some(told);
                }
                let mut told: Option<Vec<Object>> = None;
                for (at, item) in items.iter().enumerate() {
                    if let Some(item) = self.retold(item, left, depth + 1) {
                        let told = told.get_or_insert_with(|| items.clone());
                        if let Some(was) = told.get_mut(at) {
                            *was = item;
                        }
                    }
                }
                told.map(Object::Array)
            }
            Object::Dict(dict) => self.retold_dict(dict, left, depth),
            Object::Stream(stream) => self.retold_dict(&stream.dict, left, depth),
            _ => None,
        }
    }

    fn retold_dict(&self, dict: &Dict, left: &mut Left, depth: u32) -> Option<Object> {
        // Where an action goes in another document is no place in this one
        // (12.6.4.3, 12.6.4.4).
        let kind = self.on.resolve_key(dict, self.named).as_name();
        let elsewhere = kind.is_some_and(|kind| self.elsewhere.contains(&kind));
        let mut told: Option<Dict> = None;
        for (key, value) in dict.iter() {
            if elsewhere && *key == self.data {
                continue;
            }
            if let Some(value) = self.retold(value, left, depth + 1) {
                told.get_or_insert_with(|| dict.clone()).insert(*key, value);
            }
        }
        let now = told.as_ref().unwrap_or(dict);
        let itself = self.bead(now).or_else(|| self.element(now, left));
        itself.or(told).map(Object::Dict)
    }

    /// The change to the page a destination names as `target`: by its object,
    /// by a structure element on it (ISO 32000-2 12.3.2.3), or, as some
    /// writers have it where the standard does not, by its place.
    fn target(&self, target: &Object) -> Option<&(Change, Rect)> {
        let page = target.as_objref().and_then(|at| {
            self.pages.get(&at.num).or_else(|| {
                let element = self.on.dict_of(at)?;
                self.on.resolve_key(&element, self.named).as_name()?;
                self.pages.get(&self.page_of(&element)?.num)
            })
        });
        page.or_else(|| {
            let place = u32::try_from(integer(self.on, target)?).ok()?;
            self.pages.get(self.places.get(&place)?)
        })
    }

    /// `items`, where they are a destination (12.3.2.2) on a page that is
    /// changed.
    fn destination(&self, items: &[Object]) -> Option<Object> {
        let [target, kind, ..] = items else {
            return None;
        };
        let kind = self.on.resolve(kind).as_name()?;
        let kind = self.kinds.iter().position(|known| *known == kind)?;
        let (change, shown) = self.target(target)?;
        let number = |at: usize| self.on.resolve(items.get(at)?).as_number();
        let level = change.quarters % 2 == 0;
        let told = match kind {
            0 => change.partly([number(2), number(3)]).to_vec(),
            // How high the top of the window is. What was level and is upright
            // now is no height, and what is shown is the top of the page.
            1 | 2 if level => vec![change.partly([None, number(2)])[1]],
            1 | 2 => vec![number(2).map(|_| shown.y1)],
            // How far across its left side is.
            3 | 4 if level => vec![change.partly([number(2), None])[0]],
            3 | 4 => vec![number(2).map(|_| shown.x0)],
            _ => {
                let corners = [number(2)?, number(3)?, number(4)?, number(5)?];
                let rect = change.rect(Rect::between(corners)?);
                [rect.x0, rect.y0, rect.x1, rect.y1].map(Some).to_vec()
            }
        };
        let mut items = items.to_vec();
        for (at, told) in (2..).zip(told) {
            let told = told.map_or(Object::Null, Object::Real);
            match items.get_mut(at) {
                Some(said) => *said = told,
                None if told.is_null() => {}
                None => {
                    items.resize(at, Object::Null);
                    items.push(told);
                }
            }
        }
        Some(Object::Array(items))
    }

    /// `dict`, where it is a bead (12.4.3 Table 162) on a page that is changed.
    fn bead(&self, dict: &Dict) -> Option<Dict> {
        let [next, before, rect] = self.bead;
        dict.get_ref(next).and(dict.get_ref(before))?;
        let (change, _) = self.pages.get(&dict.get_ref(self.on_page)?.num)?;
        let had = self.on.rect_of(dict, rect)?;
        let mut told = dict.clone();
        told.insert(rect, sides(change.rect(had)));
        Some(told)
    }

    /// `dict`, where it is a structure element on a page that is changed whose
    /// attributes (14.8.5.4) say where on the page it is or how large something
    /// of it is.
    fn element(&self, dict: &Dict, left: &mut Left) -> Option<Dict> {
        dict.get_ref(self.on_page)?;
        self.on.resolve_key(dict, self.named).as_name()?;
        let listed = self.on.resolve_key(dict, self.attributes);
        let mut own = match &*listed {
            Object::Array(items) => items.clone(),
            Object::Dict(_) => dict.get(self.attributes).cloned().into_iter().collect(),
            _ => Vec::new(),
        };
        let placing = own.iter().map(|item| self.placing(item));
        let placing: Vec<Option<Dict>> = placing.collect();
        let classes = self.classes_of(dict);
        if placing.iter().all(Option::is_none) && classes.is_empty() {
            return None;
        }
        let (change, _) = self.pages.get(&self.page_of(dict)?.num)?;

        let mut changed = false;
        for (item, had) in own.iter_mut().zip(&placing) {
            let Some(had) = had else {
                continue;
            };
            let moved = self.moved(had, change);
            if moved.is_empty() {
                continue;
            }
            let mut told = had.clone();
            for (key, value) in moved.iter() {
                told.insert(*key, value.clone());
            }
            long_reals(&Object::Dict(had.clone()), &mut left.stated);
            left.gone.extend(item.as_objref());
            *item = Object::Dict(told);
            changed = true;
        }
        // Of a class, which other elements may be of too, what the element does
        // not say itself, which counts before it.
        for class in &classes {
            let mut moved = self.moved(class, change);
            for own in placing.iter().flatten() {
                if own.get(self.owner) == class.get(self.owner) {
                    for (key, _) in own.iter() {
                        moved = without(&moved, *key);
                    }
                }
            }
            if !moved.is_empty() {
                let owner = class.get(self.owner).cloned().unwrap_or(Object::Null);
                moved.insert(self.owner, owner);
                own.push(Object::Dict(moved));
                // As new as the element is (14.7.5.3).
                let [.., revision] = self.bead;
                own.extend(integer_at(self.on, dict, revision).map(Object::Int));
                changed = true;
            }
        }
        if !changed {
            return None;
        }
        left.gone.extend(dict.get_ref(self.attributes));
        let mut told = dict.clone();
        let alone = own.len() == 1 && listed.as_array().is_none();
        let alone = alone.then(|| own.pop()).flatten();
        told.insert(self.attributes, alone.unwrap_or(Object::Array(own)));
        Some(told)
    }

    /// What `attributes` say in default user space, through `change`.
    fn moved(&self, attributes: &Dict, change: &Change) -> Dict {
        let mut moved = Dict::new();
        if let Some(had) = self.on.rect_of(attributes, self.bounds) {
            moved.insert(self.bounds, sides(change.rect(had)));
        }
        for length in self.lengths.iter().filter(|_| change.scale != 1.0) {
            if let Some(had) = attributes.get(*length) {
                let longer = self.on.times(had, change.scale, 0);
                if longer != *had {
                    moved.insert(*length, longer);
                }
            }
        }
        moved
    }

    /// The attributes `item` is, where it is an object of them that says where
    /// an element is.
    fn placing(&self, item: &Object) -> Option<Dict> {
        let item = self.on.resolve(item);
        let Object::Dict(attributes) = &*item else {
            return None;
        };
        let owner = self.on.resolve_key(attributes, self.owner).as_name()?;
        self.owners.contains(&owner).then(|| attributes.clone())
    }

    /// Such attributes of the classes `element` is of (14.7.5.2).
    fn classes_of(&self, element: &Dict) -> Vec<Dict> {
        let named = self.on.resolve_key(element, self.class);
        let mut of = Vec::new();
        let name = |class: &Object| self.on.resolve(class).as_name();
        for class in listed(&named).iter().filter_map(name) {
            let class = self.on.resolve_key(&self.classes, class);
            of.extend(listed(&class).iter().filter_map(|item| self.placing(item)));
        }
        of
    }

    /// The page `element` is on (14.7.2, 14.7.4): the one it names, or else the
    /// first that something in it does, or the nearest above it.
    fn page_of(&self, element: &Dict) -> Option<ObjRef> {
        let itself = Object::Dict(element.clone());
        self.page_in(&itself, 0)
            .or_else(|| self.on.page_of_element(element, self.page))
    }

    /// The first page that `item`, a structure element or what one has as
    /// `/K`, or something in it names.
    fn page_in(&self, item: &Object, depth: u32) -> Option<ObjRef> {
        if depth > limits::MAX_NEST_DEPTH {
            return None;
        }
        match item {
            Object::Array(items) => items.iter().find_map(|item| self.page_in(item, depth + 1)),
            Object::Dict(item) => item
                .get_ref(self.page)
                .or_else(|| self.page_in(item.get(self.kids)?, depth + 1)),
            Object::Ref(at) => {
                // One that is in itself is asked once.
                let known = self.found.borrow_mut().insert(at.num, None);
                let found = known.unwrap_or_else(|| {
                    let object = Resolve::get(self.on, *at).ok()?;
                    self.page_in(&object, depth + 1)
                });
                self.found.borrow_mut().insert(at.num, found);
                found
            }
            _ => None,
        }
    }
}

/// `value`, which is one thing or a list of them, as a list.
fn listed(value: &Object) -> &[Object] {
    value.as_array().unwrap_or(std::slice::from_ref(value))
}

#[cfg(test)]
impl DocumentEditor {
    /// [`DocumentEditor::lay_out_pages`] for pages that stay on their paper,
    /// each by its place and the matrix of its change.
    pub(super) fn change_spaces(&mut self, changes: &[(u32, [f64; 6])]) -> bool {
        let layouts = changes.iter().map(|(page, matrix)| PageLayout {
            page: *page,
            matrix: *matrix,
            boxes: Vec::new(),
            cut: None,
        });
        self.lay_out_pages(&layouts.collect::<Vec<_>>())
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::doc::CosDocument;

    /// Three changes of a page of 100 by 200 whose lower left corner is at
    /// 10, 20 that leave the corner of what it is then at the origin: moved,
    /// twice as large, and turned clockwise.
    const MOVED: [f64; 6] = [1.0, 0.0, 0.0, 1.0, -10.0, -20.0];
    const LARGER: [f64; 6] = [2.0, 0.0, 0.0, 2.0, -20.0, -40.0];
    const TURNED: [f64; 6] = [0.0, -1.0, 1.0, 0.0, -20.0, 110.0];

    /// A form XObject, or what is read as one where it is named as one.
    const FORM: &str = "<< /Subtype /Form /BBox [0 0 40 20] /Length 1 >>\nstream\nf\nendstream";

    /// A document of `objects`, the first of them its catalog, whose next
    /// object is 40.
    pub(in crate::edit) fn editor(objects: &[(u32, &str)]) -> DocumentEditor {
        let mut bytes = String::from("%PDF-1.7\n");
        for (number, object) in objects {
            bytes.push_str(&format!("{number} 0 obj\n{object}\nendobj\n"));
        }
        // What says something of the document is named, since the file has no
        // table of its objects: one with a title would be taken for that.
        bytes.push_str("39 0 obj\nnull\nendobj\n");
        bytes.push_str("trailer\n<< /Size 40 /Root 1 0 R /Info 39 0 R >>\n%%EOF\n");
        let doc = CosDocument::open(bytes.into_bytes()).expect("it opens");
        DocumentEditor::new(Arc::new(doc))
    }

    /// A document of two pages such as the changes are of, the first, object
    /// 3, with `entries`, and with `catalog` in its catalog and `more` objects.
    fn document(catalog: &str, entries: &str, more: &[(u32, &str)]) -> DocumentEditor {
        let catalog = format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>");
        let page = format!("<< /Type /Page /Parent 2 0 R {entries} >>");
        let mut objects = vec![
            (1, catalog.as_str()),
            (
                2,
                "<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] /MediaBox [10 20 110 220] >>",
            ),
            (3, page.as_str()),
            (4, "<< /Type /Page /Parent 2 0 R >>"),
        ];
        objects.extend_from_slice(more);
        editor(&objects)
    }

    pub(in crate::edit) fn at(number: u32) -> ObjRef {
        ObjRef::new(number, 0)
    }

    /// `object` as it is written, with the entries of every dictionary in the
    /// order of their names.
    fn said(editor: &DocumentEditor, object: &Object) -> String {
        match object {
            Object::Array(items) => {
                let items: Vec<String> = items.iter().map(|item| said(editor, item)).collect();
                format!("[{}]", items.join(" "))
            }
            Object::Stream(stream) => said(editor, &Object::Dict(stream.dict.clone())),
            Object::Dict(dict) => {
                let entries = dict.iter().map(|(key, value)| {
                    let key = editor.document().name_bytes(*key).expect("a name");
                    let key = String::from_utf8_lossy(&key);
                    format!("/{key} {}", said(editor, value))
                });
                let mut entries: Vec<String> = entries.collect();
                entries.sort();
                format!("<<{}>>", entries.join(" "))
            }
            other => {
                let mut out = Vec::new();
                match other.as_number() {
                    Some(number) => write_real(&mut out, number),
                    None => write_object(&mut out, other, editor.document().names_table()),
                }
                String::from_utf8(out).expect("it is text")
            }
        }
    }

    /// Holds the object `number` of `editor`'s document to `expected`.
    #[track_caller]
    pub(in crate::edit) fn holds(editor: &DocumentEditor, number: u32, expected: &str) {
        let object = editor.get(at(number)).expect("an object");
        let other = document("", "", &[(9, expected)]);
        let expected = other.get(at(9)).expect("an object");
        assert_eq!(said(editor, &object), said(&other, &expected));
    }

    fn is_gone(editor: &DocumentEditor, number: u32) -> bool {
        let object = editor.get(at(number));
        object.is_none_or(|object| object.is_null())
    }

    /// What is under `keys`, one in another, of the object `number`.
    fn under(editor: &DocumentEditor, number: u32, keys: &[&str]) -> Object {
        let mut object = editor.get(at(number)).expect("an object");
        for key in keys {
            let held = editor.resolve(&object);
            let held = held.as_dict().expect("a dictionary");
            object = held
                .get(editor.intern(key.as_bytes()))
                .cloned()
                .expect("an entry");
        }
        object
    }

    #[test]
    fn a_change_is_quarters_a_scale_and_a_move() {
        for (matrix, expected) in [
            (MOVED, Some((1.0, 0))),
            (LARGER, Some((2.0, 0))),
            (TURNED, Some((1.0, 1))),
            ([-0.5, 0.0, 0.0, -0.5, 1.0, 2.0], Some((0.5, 2))),
            ([0.0, 3.0, -3.0, 0.0, 0.0, 0.0], Some((3.0, 3))),
            // Another shape, a mirror image, another angle, nothing, and what
            // is no number.
            ([2.0, 0.0, 0.0, 1.0, 0.0, 0.0], None),
            ([1.0, 0.0, 0.0, -1.0, 0.0, 0.0], None),
            ([1.0, 1.0, -1.0, 1.0, 0.0, 0.0], None),
            ([0.0; 6], None),
            ([1.0, 0.0, 0.0, 1.0, f64::NAN, 0.0], None),
            ([f64::INFINITY, 0.0, 0.0, f64::INFINITY, 0.0, 0.0], None),
        ] {
            let change = Change::of(matrix).map(|change| (change.scale, change.quarters));
            assert_eq!(change, expected, "{matrix:?}");
        }
        let turned = Change::of(TURNED).expect("a quarter");
        assert_eq!(turned.point([10.0, 20.0]), [0.0, 100.0]);
        assert_eq!(turned.point([110.0, 220.0]), [200.0, 0.0]);
        assert_eq!(turned.partly([Some(10.0), None]), [None, Some(100.0)]);
        assert_eq!(turned.partly([None, Some(20.0)]), [Some(0.0), None]);
        let back = undone(TURNED).expect("it can be undone");
        assert_eq!(then(TURNED, back), IDENTITY);
        assert_eq!(undone([0.0; 6]), None);
    }

    /// The boxes a page has, its own and the ones it inherits, and the content
    /// streams, of which only one that says where something is on the page is
    /// another.
    #[test]
    fn a_page_goes_with_its_boxes_and_its_content() {
        let drawn = |content: &str| {
            let length = content.len();
            format!("<< /Length {length} >>\nstream\n{content}\nendstream")
        };
        let tag = |bounds: &str| {
            format!("/Artifact <</Type /Pagination /BBox [{bounds}]>> BDC\n0 0 5 5 re f\nEMC")
        };
        let (plain, tagged) = (drawn("0 0 5 5 re f Q"), drawn(&tag("20 30 60 50")));
        let mut editor = editor(&[
            (1, "<< /Type /Catalog /Pages 2 0 R >>"),
            (
                2,
                "<< /Type /Pages /Count 3 /Kids [3 0 R 4 0 R 5 0 R] \
                 /MediaBox [10 20 110 220] /CropBox [20 30 200 200] >>",
            ),
            (
                3,
                "<< /Type /Page /Parent 2 0 R /Contents [6 0 R 7 0 R] \
                 /TrimBox [30 40 50 60] /Thumb 8 0 R >>",
            ),
            (4, "<< /Type /Page /Parent 2 0 R /Contents 6 0 R >>"),
            (5, "<< /Type /Page /Parent 2 0 R >>"),
            (6, &plain),
            (7, &tagged),
            (8, &plain),
        ]);
        assert!(editor.change_spaces(&[(0, TURNED), (1, TURNED), (2, LARGER)]));

        let parts = |page: u32| editor.page_contents(at(page));
        let read = |part: &ObjRef| {
            let read = editor.stream_bytes(*part).expect("it is read");
            String::from_utf8(read).expect("it is text")
        };
        let [before, had, told] = parts(3)[..] else {
            panic!("{:?}", parts(3));
        };
        assert_eq!(read(&before), "0 -1 1 0 -20 110 cm\n");
        assert_eq!(had, at(6));
        assert_eq!(read(&told), tag("10 50 30 90"));
        // One stream takes every page through that is changed the same.
        assert_eq!(parts(4), [before, at(6)]);
        assert_eq!(parts(5), []);
        let contents = format!("[{} 0 R 6 0 R {} 0 R]", before.num, told.num);
        holds(
            &editor,
            3,
            &format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /CropBox [10 -90 180 90] \
                 /TrimBox [20 60 40 80] /Contents {contents} >>"
            ),
        );
        holds(
            &editor,
            5,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 400] /CropBox [20 20 380 360] >>",
        );
        // What nothing names is gone, and the thumbnail of a page that stands
        // on its side.
        assert!(is_gone(&editor, 7) && is_gone(&editor, 8) && !is_gone(&editor, 6));
    }

    /// A stream that pages name several times over is another one once for each
    /// change that is made of it, and not one of its own at every place.
    #[test]
    fn a_stream_named_again_is_changed_once() {
        let tagged = |bounds: &str| {
            let content = format!("/Artifact <</BBox [{bounds}]>> BDC\nEMC");
            let length = content.len();
            format!("<< /Length {length} >>\nstream\n{content}\nendstream")
        };
        let mut editor = editor(&[
            (1, "<< /Type /Catalog /Pages 2 0 R >>"),
            (
                2,
                "<< /Type /Pages /Count 3 /Kids [3 0 R 4 0 R 5 0 R] \
                 /MediaBox [10 20 110 220] >>",
            ),
            (
                3,
                "<< /Type /Page /Parent 2 0 R /Contents [6 0 R 6 0 R 7 0 R 6 0 R] >>",
            ),
            (4, "<< /Type /Page /Parent 2 0 R /Contents 6 0 R >>"),
            (5, "<< /Type /Page /Parent 2 0 R /Contents 6 0 R >>"),
            (6, &tagged("20 30 60 50")),
            (7, &tagged("20 30 40 40")),
        ]);
        assert!(editor.change_spaces(&[(0, TURNED), (1, TURNED), (2, LARGER)]));
        let parts = |page: u32| editor.page_contents(at(page));
        let [_, first, again, other, last] = parts(3)[..] else {
            panic!("{:?}", parts(3));
        };
        assert_eq!([again, last], [first; 2]);
        assert_ne!(other, first);
        assert_eq!(
            parts(4)[1..],
            [first],
            "another page that is turned as it is"
        );
        let larger = parts(5)[1];
        assert!(![first, other].contains(&larger), "and one that is not");
        assert!(is_gone(&editor, 6) && is_gone(&editor, 7));
        assert!([first, other, larger]
            .iter()
            .all(|part| !is_gone(&editor, part.num)));
    }

    /// The boxes a layout has for a page, which are not taken through its
    /// change, and the cut before it, which is.
    #[test]
    fn a_page_is_laid_out_on_other_paper() {
        let thumbnail = "<< /Length 1 >>\nstream\nf\nendstream";
        let laid = |entries: &str, layout: PageLayout| {
            let more = [(6, thumbnail), (8, thumbnail)];
            let entries = format!("/Contents 6 0 R /Thumb 8 0 R {entries}");
            let mut editor = document("", &entries, &more);
            assert!(editor.lay_out_pages(&[layout]));
            let content = editor.page_contents(at(3));
            let read = content.iter().map(|part| editor.stream_bytes(*part));
            let read = read.map(|read| String::from_utf8(read.expect("it is read")));
            let read: Vec<String> = read.map(|read| read.expect("it is text")).collect();
            let boxes = PageBoundary::ALL.map(|boundary| {
                let page = editor.get(at(3)).expect("a page");
                let page = page.as_dict().expect("a dictionary");
                let stated = page.get(editor.intern(boundary.key()));
                stated.map(|stated| said(&editor, stated))
            });
            (read, boxes.to_vec(), is_gone(&editor, 8))
        };
        let rect = |x0: f64, y0: f64, x1: f64, y1: f64| Rect { x0, y0, x1, y1 };
        let wide = rect(10.0, 20.0, 150.0, 220.0);
        let stated = |boxes: [&str; 5]| -> Vec<Option<String>> {
            let stated = boxes.iter().map(|stated| match stated.is_empty() {
                true => None,
                false => Some((*stated).to_owned()),
            });
            stated.collect()
        };

        // On larger paper, all of which it shows, so that it says of no part of
        // it that it is shown, and cut to where it was.
        let layout = PageLayout {
            page: 0,
            matrix: [1.0, 0.0, 0.0, 1.0, 40.0, 0.0],
            boxes: vec![
                (PageBoundary::MediaBox, wide),
                (PageBoundary::CropBox, wide),
            ],
            cut: Some(rect(50.0, -180.0, 290.0, 420.0)),
        };
        let trimmed = laid("/TrimBox [20 30 60 50]", layout.clone());
        let before = "50 -180 240 600 re W n\n1 0 0 1 40 0 cm\n";
        let boxes = stated(["[10 20 150 220]", "", "", "[60 30 100 50]", ""]);
        assert_eq!(trimmed, (vec![before.into(), "f".into()], boxes, true));
        // A crop box it had is what the page shows.
        let (_, boxes, _) = laid("/CropBox [20 30 60 50]", layout);
        assert_eq!(
            boxes,
            stated(["[10 20 150 220]", "[10 20 150 220]", "", "", ""])
        );

        // On the paper it is on, where nothing is written anew that says
        // nothing else: no content, and no destination.
        let layout = PageLayout {
            page: 0,
            matrix: IDENTITY,
            boxes: vec![(PageBoundary::CropBox, rect(20.0, 30.0, 60.0, 50.0))],
            cut: None,
        };
        let part = laid("", layout.clone());
        let boxes = stated(["[10 20 110 220]", "[20 30 60 50]", "", "", ""]);
        assert_eq!(part, (vec!["f".into()], boxes, true));
        let cut = PageLayout {
            cut: Some(rect(20.0, 30.0, 60.0, 50.0)),
            ..layout.clone()
        };
        let (content, ..) = laid("", cut);
        assert_eq!(content, ["20 30 40 20 re W n\n", "f"]);
        let note = "<< /Subtype /Square /Rect [20 30 60 50] >>";
        let action = "<< /S /GoTo /D [3 0 R /XYZ 20 30 0] >>";
        let more = [(9, note), (10, action)];
        let mut editor = document("/OpenAction 10 0 R", "/Annots [9 0 R]", &more);
        assert!(editor.lay_out_pages(&[layout]));
        assert!(!editor.overlay.contains_key(&9) && !editor.overlay.contains_key(&10));
        assert!(editor.overlay.contains_key(&3));

        // One stream goes before all the pages that are laid out so.
        let mut editor = document("", "/Contents 6 0 R", &[(6, thumbnail)]);
        let mut second = editor.get(at(4)).expect("a page");
        if let Object::Dict(second) = &mut second {
            second.insert(Name::CONTENTS, Object::Ref(at(6)));
        }
        editor.put(at(4), second);
        let both = [0, 1].map(|page| PageLayout {
            page,
            matrix: MOVED,
            boxes: Vec::new(),
            cut: Some(rect(0.0, 0.0, 50.0, 50.0)),
        });
        assert!(editor.lay_out_pages(&both));
        assert_eq!(editor.page_contents(at(3)), editor.page_contents(at(4)));
    }

    /// On paper as large as the page is then, a watermark is where the change
    /// takes it on the page.
    #[test]
    fn a_watermark_is_placed_on_other_paper() {
        let had = "<< /Subtype /Watermark /Rect [20 30 60 50] /FixedPrint \
                   << /Type /FixedPrint /Matrix [1 0 0 1 5 7] /H 0.25 /V 0.1 >> >>";
        // The paper it was on was 100 by 200, its corner at 10, 20, a quarter of
        // which and 5 is 40, and a tenth and 7 is 47.
        for (matrix, paper, rect, print) in [
            // 100 wider, of which it is a quarter less from there, and with its
            // corner 3 to the left.
            (
                [1.0, 0.0, 0.0, 1.0, 30.0, 0.0],
                [7.0, 20.0, 207.0, 220.0],
                "[50 30 90 50]",
                "/Matrix [1 0 0 1 13 7] /H 0.25 /V 0.1",
            ),
            // Twice as large, on the paper it was on: 100 of the 200 its paper
            // would be wide are gone, and 200 of the 400.
            (
                LARGER,
                [0.0, 0.0, 100.0, 200.0],
                "[20 20 100 60]",
                "/Matrix [1 0 0 1 35 34] /H 0.25 /V 0.1",
            ),
            // Where it is, on other paper.
            (
                IDENTITY,
                [10.0, 20.0, 210.0, 220.0],
                "[20 30 60 50]",
                "/Matrix [1 0 0 1 -20 7] /H 0.25 /V 0.1",
            ),
        ] {
            let mut editor = document("", "/Annots [9 0 R]", &[(9, had)]);
            let [x0, y0, x1, y1] = paper;
            let paper = Rect { x0, y0, x1, y1 };
            let layout = PageLayout {
                page: 0,
                matrix,
                boxes: vec![(PageBoundary::MediaBox, paper)],
                cut: None,
            };
            assert!(editor.lay_out_pages(&[layout]));
            let print = format!("<< /Type /FixedPrint {print} >>");
            let now = format!("<< /Subtype /Watermark /Rect {rect} /FixedPrint {print} >>");
            holds(&editor, 9, &now);
        }
    }

    /// Whatever an annotation states of where it is and how large.
    #[test]
    fn annotations_go_along() {
        let cases: [(&str, [&str; 3]); 10] = [
            (
                "<< /Subtype /Square /Rect [20 30 60 50] /RD [1 2 3 4] /Border [5 6 1 [3 2]] >>",
                [
                    "<< /Subtype /Square /Rect [10 10 50 30] /RD [1 2 3 4] \
                     /Border [5 6 1 [3 2]] >>",
                    "<< /Subtype /Square /Rect [20 20 100 60] /RD [2 4 6 8] \
                     /Border [10 12 2 [6 4]] >>",
                    // The left side is the top one, and the top the right.
                    "<< /Subtype /Square /Rect [10 50 30 90] /RD [4 1 2 3] \
                     /Border [6 5 1 [3 2]] >>",
                ],
            ),
            (
                "<< /Subtype /Line /Rect [20 30 60 50] /L [20 30 60 50] /LL 10 /LLE 4 /LLO 2 \
                 /CO [1 3] /BS << /W 3 /S /S >> >>",
                [
                    "<< /Subtype /Line /Rect [10 10 50 30] /L [10 10 50 30] /LL 10 /LLE 4 /LLO 2 \
                     /CO [1 3] /BS << /W 3 /S /S >> >>",
                    "<< /Subtype /Line /Rect [20 20 100 60] /L [20 20 100 60] /LL 20 /LLE 8 \
                     /LLO 4 /CO [2 6] /BS << /W 6 /S /S >> >>",
                    "<< /Subtype /Line /Rect [10 50 30 90] /L [10 90 30 50] /LL 10 /LLE 4 /LLO 2 \
                     /CO [1 3] /BS << /W 3 /S /S >> >>",
                ],
            ),
            // Dashes of three, a unit wide, where it does not say so.
            (
                "<< /Subtype /Ink /Rect [20 30 60 50] /InkList [[20 30 60 50] [20 20]] \
                 /BS << /S /D >> >>",
                [
                    "<< /Subtype /Ink /Rect [10 10 50 30] /InkList [[10 10 50 30] [10 0]] \
                     /BS << /S /D >> >>",
                    "<< /Subtype /Ink /Rect [20 20 100 60] /InkList [[20 20 100 60] [20 0]] \
                     /BS << /S /D /W 2 /D [6] >> >>",
                    "<< /Subtype /Ink /Rect [10 50 30 90] /InkList [[10 90 30 50] [0 90]] \
                     /BS << /S /D >> >>",
                ],
            ),
            // A border a unit wide, where it does not say so either.
            (
                "<< /Subtype /Link /Rect [20 30 60 50] /QuadPoints [20 30 60 30 60 50 20 50] >>",
                [
                    "<< /Subtype /Link /Rect [10 10 50 30] \
                     /QuadPoints [10 10 50 10 50 30 10 30] >>",
                    "<< /Subtype /Link /Rect [20 20 100 60] \
                     /QuadPoints [20 20 100 20 100 60 20 60] /Border [0 0 2] >>",
                    "<< /Subtype /Link /Rect [10 50 30 90] \
                     /QuadPoints [10 90 10 50 30 50 30 90] >>",
                ],
            ),
            (
                "<< /Subtype /FreeText /Rect [20 30 60 50] /DA (/Helv 12 Tf 0 g 1.5 Tc) \
                 /CL [20 30 40 40 60 50] /Border [0 0 0] >>",
                [
                    "<< /Subtype /FreeText /Rect [10 10 50 30] /DA (/Helv 12 Tf 0 g 1.5 Tc) \
                     /CL [10 10 30 20 50 30] /Border [0 0 0] >>",
                    "<< /Subtype /FreeText /Rect [20 20 100 60] /DA (/Helv 24 Tf 0 g 3 Tc) \
                     /CL [20 20 60 40 100 60] /Border [0 0 0] >>",
                    "<< /Subtype /FreeText /Rect [10 50 30 90] /DA (/Helv 12 Tf 0 g 1.5 Tc) \
                     /CL [10 90 20 70 30 50] /Border [0 0 0] >>",
                ],
            ),
            // What it measures stays what it was: a unit is half as much where
            // the page is twice as large.
            (
                "<< /Subtype /PolyLine /Rect [20 30 60 50] /Vertices [20 30 60 50] \
                 /Path [[20 30] [20 30 40 40 60 50]] /BS << /W 0 >> /Measure << /Subtype /RL \
                 /O [20 30] /X [<< /C 0.5 /U (m) >> << /C 100 /U (cm) >>] >> >>",
                [
                    "<< /Subtype /PolyLine /Rect [10 10 50 30] /Vertices [10 10 50 30] \
                     /Path [[10 10] [10 10 30 20 50 30]] /BS << /W 0 >> /Measure << /Subtype /RL \
                     /O [10 10] /X [<< /C 0.5 /U (m) >> << /C 100 /U (cm) >>] >> >>",
                    "<< /Subtype /PolyLine /Rect [20 20 100 60] /Vertices [20 20 100 60] \
                     /Path [[20 20] [20 20 60 40 100 60]] /BS << /W 0 >> /Measure << /Subtype /RL \
                     /O [20 20] /X [<< /C 0.25 /U (m) >> << /C 100 /U (cm) >>] >> >>",
                    "<< /Subtype /PolyLine /Rect [10 50 30 90] /Vertices [10 90 30 50] \
                     /Path [[10 90] [10 90 20 70 30 50]] /BS << /W 0 >> /Measure << /Subtype /RL \
                     /O [10 90] /X [<< /C 0.5 /U (m) >> << /C 100 /U (cm) >>] >> >>",
                ],
            ),
            // About its middle.
            (
                "<< /Subtype /3D /Rect [20 30 60 50] /3DB [-20 -10 20 10] >>",
                [
                    "<< /Subtype /3D /Rect [10 10 50 30] /3DB [-20 -10 20 10] >>",
                    "<< /Subtype /3D /Rect [20 20 100 60] /3DB [-40 -20 40 20] >>",
                    "<< /Subtype /3D /Rect [10 50 30 90] /3DB [-10 -20 10 20] >>",
                ],
            ),
            // One that does not turn hangs from its upper left corner, and so does a
            // text annotation, which never does.
            (
                "<< /Subtype /Stamp /F 16 /Rect [20 30 40 60] >>",
                [
                    "<< /Subtype /Stamp /F 16 /Rect [10 10 30 40] >>",
                    "<< /Subtype /Stamp /F 16 /Rect [20 20 60 80] >>",
                    "<< /Subtype /Stamp /F 16 /Rect [40 60 60 90] >>",
                ],
            ),
            (
                "<< /Subtype /Text /Rect [20 30 40 60] >>",
                [
                    "<< /Subtype /Text /Rect [10 10 30 40] >>",
                    "<< /Subtype /Text /Rect [20 20 60 80] >>",
                    "<< /Subtype /Text /Rect [40 60 60 90] >>",
                ],
            ),
            // On paper of the page's size its corner is a quarter across and a
            // tenth up, and 5, 7 from there: at 40, 47 of the page.
            (
                "<< /Subtype /Watermark /Rect [20 30 60 50] /FixedPrint << /Type /FixedPrint \
                 /Matrix [1 0 0 1 5 7] /H 0.25 /V 0.1 >> >>",
                [
                    "<< /Subtype /Watermark /Rect [10 10 50 30] /FixedPrint << /Type /FixedPrint \
                     /Matrix [1 0 0 1 5 7] /H 0.25 /V 0.1 >> >>",
                    "<< /Subtype /Watermark /Rect [20 20 100 60] /FixedPrint << /Type /FixedPrint \
                     /Matrix [1 0 0 1 10 14] /H 0.25 /V 0.1 >> >>",
                    "<< /Subtype /Watermark /Rect [10 50 30 90] /FixedPrint << /Type /FixedPrint \
                     /Matrix [1 0 0 1 7 -45] /H 0.1 /V 0.75 >> >>",
                ],
            ),
        ];
        for (annotation, expected) in cases {
            for (matrix, expected) in [MOVED, LARGER, TURNED].into_iter().zip(expected) {
                let mut editor = document("", "/Annots [9 0 R]", &[(9, annotation)]);
                assert!(editor.change_spaces(&[(0, matrix)]));
                holds(&editor, 9, expected);
            }
        }
    }

    /// The type of a widget is as much larger as the widget, whoever says how
    /// large it is, and what is in one that is turned with its page is turned.
    #[test]
    fn widgets_go_with_what_they_are_filled_with() {
        let form = "/AcroForm << /Fields [8 0 R 11 0 R 12 0 R] /DA (/Helv 10 Tf) >>";
        let widgets = [
            (
                8,
                "<< /T (a) /FT /Tx /DA (/Helv 8 Tf) /Kids [9 0 R 10 0 R] >>",
            ),
            (
                9,
                "<< /Subtype /Widget /Parent 8 0 R /Rect [20 30 60 50] >>",
            ),
            (
                10,
                "<< /Subtype /Widget /Parent 8 0 R /Rect [20 30 60 50] /MK << /R 90 /BC [0] >> >>",
            ),
            (
                11,
                "<< /Subtype /Widget /T (b) /FT /Tx /Rect [20 30 60 50] /BS << /W 2 >> >>",
            ),
            // As large as there is room for.
            (
                12,
                "<< /Subtype /Widget /T (c) /FT /Tx /Rect [20 30 60 50] /BS << /W 2 >> \
                 /DA (0 g /Helv 0 Tf) >>",
            ),
        ];
        let page = "/Annots [9 0 R 10 0 R 11 0 R 12 0 R]";
        let mut larger = document(form, page, &widgets);
        assert!(larger.change_spaces(&[(0, LARGER)]));
        let mut turned = document(form, page, &widgets);
        assert!(turned.change_spaces(&[(0, TURNED)]));
        for (number, of_larger, of_turned) in [
            (
                9,
                "<< /Subtype /Widget /Parent 8 0 R /Rect [20 20 100 60] /Border [0 0 2] \
                 /DA (/Helv 16 Tf) >>",
                "<< /Subtype /Widget /Parent 8 0 R /Rect [10 50 30 90] /MK << /R 270 >> >>",
            ),
            (
                10,
                "<< /Subtype /Widget /Parent 8 0 R /Rect [20 20 100 60] /Border [0 0 2] \
                 /DA (/Helv 16 Tf) /MK << /R 90 /BC [0] >> >>",
                "<< /Subtype /Widget /Parent 8 0 R /Rect [10 50 30 90] /MK << /R 0 /BC [0] >> >>",
            ),
            (
                11,
                "<< /Subtype /Widget /T (b) /FT /Tx /Rect [20 20 100 60] /BS << /W 4 >> \
                 /DA (/Helv 20 Tf) >>",
                "<< /Subtype /Widget /T (b) /FT /Tx /Rect [10 50 30 90] /BS << /W 2 >> \
                 /MK << /R 270 >> >>",
            ),
            (
                12,
                "<< /Subtype /Widget /T (c) /FT /Tx /Rect [20 20 100 60] /BS << /W 4 >> \
                 /DA (0 g /Helv 0 Tf) >>",
                "<< /Subtype /Widget /T (c) /FT /Tx /Rect [10 50 30 90] /BS << /W 2 >> \
                 /DA (0 g /Helv 0 Tf) /MK << /R 270 >> >>",
            ),
        ] {
            holds(&larger, number, of_larger);
            holds(&turned, number, of_turned);
        }
    }

    /// Each once: a pop-up that is an annotation of the page as well, and one
    /// that only what it belongs to names, which may be no object of its own.
    #[test]
    fn pop_ups_go_with_what_they_belong_to() {
        let page = "/Annots [9 0 R 10 0 R << /Subtype /Square /Rect [20 30 60 50] \
                    /Popup 11 0 R >>]";
        let mut editor = document(
            "",
            page,
            &[
                (9, "<< /Subtype /Text /Rect [20 30 60 50] /Popup 10 0 R >>"),
                (
                    10,
                    "<< /Subtype /Popup /Parent 9 0 R /Rect [20 30 60 50] >>",
                ),
                (11, "<< /Subtype /Popup /Rect [20 30 60 50] >>"),
            ],
        );
        assert!(editor.change_spaces(&[(0, MOVED)]));
        holds(
            &editor,
            3,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 200] /Annots [9 0 R 10 0 R \
             << /Subtype /Square /Rect [10 10 50 30] /Popup 11 0 R >>] >>",
        );
        holds(
            &editor,
            10,
            "<< /Subtype /Popup /Parent 9 0 R /Rect [10 10 50 30] >>",
        );
        holds(&editor, 11, "<< /Subtype /Popup /Rect [10 10 50 30] >>");
    }

    /// A look follows its annotation's rectangle, and turns by its own matrix;
    /// one with no box to fit, and what is drawn over what a redaction takes
    /// out, go by it alone.
    #[test]
    fn looks_go_along() {
        const UNBOXED: &str = "<< /Subtype /Form /Length 1 >>\nstream\nf\nendstream";
        const PLACED: &str = "<< /Subtype /Form /BBox [0 0 40 20] /Matrix [1 0 0 1 3 4] \
                              /Length 1 >>\nstream\nf\nendstream";
        let looks = "/AP << /N 6 0 R /D << /On 7 0 R /Off 8 0 R >> >>";
        let square = format!("<< /Subtype /Square /Rect [20 30 60 50] /BS << /W 0 >> {looks} >>");
        let redact = "<< /Subtype /Redact /Rect [20 30 60 50] /RO 11 0 R >>";
        let changed = |matrix: [f64; 6]| {
            let page = "/Annots [9 0 R 10 0 R 12 0 R]";
            let more = [
                (6, FORM),
                (7, PLACED),
                (8, UNBOXED),
                (9, square.as_str()),
                (10, square.as_str()),
                (11, FORM),
                (12, redact),
            ];
            let mut editor = document("", page, &more);
            assert!(editor.change_spaces(&[(0, matrix)]));
            let look = |keys: &[&str]| {
                let look = under(&editor, 9, keys);
                // One for both of them.
                assert_eq!(look, under(&editor, 10, keys));
                look.as_objref().expect("a form").num
            };
            let forms = [
                look(&["AP", "N"]),
                look(&["AP", "D", "On"]),
                look(&["AP", "D", "Off"]),
                under(&editor, 12, &["RO"]).as_objref().expect("a form").num,
            ];
            (editor, forms)
        };
        let with = |form: &str, matrix: &str| {
            let dict = form.split("\nstream").next().expect("a dictionary");
            let had = dict.replace("/Matrix [1 0 0 1 3 4]", "");
            had.replace("/Length 1", &format!("/Length 1 /Matrix [{matrix}]"))
        };

        let (editor, [normal, on, off, over]) = changed(MOVED);
        assert_eq!([normal, on, over], [6, 7, 11]);
        holds(&editor, off, &with(UNBOXED, "1 0 0 1 -10 -20"));

        let (editor, [normal, on, off, over]) = changed(LARGER);
        assert_eq!([normal, on], [6, 7]);
        holds(&editor, off, &with(UNBOXED, "2 0 0 2 -20 -40"));
        holds(&editor, over, &with(FORM, "2 0 0 2 0 0"));

        let (editor, [normal, on, off, over]) = changed(TURNED);
        holds(&editor, normal, &with(FORM, "0 -1 1 0 0 0"));
        holds(&editor, on, &with(PLACED, "0 -1 1 0 4 -3"));
        holds(&editor, off, &with(UNBOXED, "0 -1 1 0 -20 110"));
        // From the lower left corner, 10, 50, to where its own goes, 10, 90.
        holds(&editor, over, &with(FORM, "0 -1 1 0 0 40"));
        assert!([6, 7, 8, 11].iter().all(|form| is_gone(&editor, *form)));
        assert_eq!(editor.stream_bytes(at(normal)).as_deref(), Some(&b"f"[..]));
    }

    /// A viewport says its corners in the order its axes run in, and a map its
    /// positions in the unit square: here from the upper right corner down.
    #[test]
    fn viewports_measure_what_they_did() {
        const SCALE: &str =
            "<< /Subtype /RL /O [20 30] /X [<< /C 0.0138888888888889 /U (ft) >>] >>";
        const MAP: &str = "<< /Subtype /GEO /LPTS [0 0 0 1 1 1 1 0.25] \
                           /GPTS [1 2 3 4 5 6 7 8] /PCSM [2 3 0 5 7 0 0 0 0 11 13 0] >>";
        let page = "/VP [<< /BBox [20 30 60 50] /Measure 9 0 R >> \
                    << /BBox [60 50 20 30] /Measure 10 0 R >>]";
        for (matrix, size, viewports) in [
            (
                MOVED,
                "100 200",
                "<< /BBox [10 10 50 30] /Measure << /Subtype /RL /O [10 10] \
                 /X [<< /C 0.0138888888888889 /U (ft) >>] >> >> \
                 << /BBox [50 30 10 10] /Measure 10 0 R >>",
            ),
            (
                LARGER,
                "200 400",
                "<< /BBox [20 20 100 60] /Measure << /Subtype /RL /O [20 20] \
                 /X [<< /C 0.00694444444444445 /U (ft) >>] >> >> \
                 << /BBox [100 60 20 20] /Measure 10 0 R >>",
            ),
            (
                TURNED,
                "200 100",
                "<< /BBox [10 90 30 50] /Measure << /Subtype /RL /O [10 90] \
                 /X [<< /C 0.0138888888888889 /U (ft) >>] >> >> \
                 << /BBox [10 50 30 90] /Measure << /Subtype /GEO /LPTS [1 0 0 0 0 1 0.75 1] \
                 /GPTS [1 2 3 4 5 6 7 8] /PCSM [-5 -7 0 2 3 0 0 0 0 16 20 0] >> >>",
            ),
        ] {
            let mut editor = document("", page, &[(9, SCALE), (10, MAP)]);
            assert!(editor.change_spaces(&[(0, matrix)]));
            holds(
                &editor,
                3,
                &format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {size}] /VP [{viewports}] >>"
                ),
            );
        }
    }

    /// The patterns of the page's own content are placed in the space it began
    /// in, and those of what it draws in that one's: a form, a font and a mask
    /// that draw with the page's resources go on with the ones there were.
    #[test]
    fn a_page_paints_with_its_patterns_where_it_did() {
        const TILES: &str = "/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 5 5] /XStep 5 \
                             /YStep 5 /Resources << >> /Length 1";
        let tiles = format!("<< {TILES} /Matrix [0.123456789 0 0 0.123456789 1 2] >>");
        let tiling = format!("{tiles}\nstream\nf\nendstream");
        let own = FORM.replace("/Length", "/Resources << >> /Length");
        let mut editor = editor(&[
            (1, "<< /Type /Catalog /Pages 2 0 R >>"),
            (
                2,
                "<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] /MediaBox [10 20 110 220] >>",
            ),
            (3, "<< /Type /Page /Parent 2 0 R /Resources 5 0 R >>"),
            (4, "<< /Type /Page /Parent 2 0 R /Resources 5 0 R >>"),
            (
                5,
                "<< /Pattern << /P 10 0 R /Q << /PatternType 2 /Shading 11 0 R \
                 /Matrix [1 0 0 1 3 4] >> >> /XObject << /Bare 12 0 R /Own 13 0 R >> \
                 /Font << /T 14 0 R >> /ExtGState << /G 15 0 R >> \
                 /Properties << /M << /BBox [20 30 60 50] >> /L 16 0 R >> >>",
            ),
            (10, &tiling),
            (11, "<< /ShadingType 2 >>"),
            (12, FORM),
            (13, &own),
            (14, "<< /Subtype /Type3 >>"),
            (
                15,
                "<< /SMask << /S /Luminosity /G 17 0 R >> /Font [14 0 R 12] >>",
            ),
            (16, "<< /Type /OCG /Name (l) >>"),
            (17, FORM),
        ]);
        assert!(editor.change_spaces(&[(0, MOVED), (1, MOVED)]));

        let number = |of: u32, keys: &[&str]| {
            let named = under(&editor, of, keys).as_objref();
            named.expect("an object of its own").num
        };
        let made = number(3, &["Resources"]);
        assert_eq!(number(4, &["Resources"]), made, "one for both pages");
        let pattern = number(made, &["Pattern", "P"]);
        let bare = number(made, &["XObject", "Bare"]);
        let glyphs = number(made, &["Font", "T"]);
        let group = number(made, &["ExtGState", "G", "SMask", "G"]);
        let scope = number(bare, &["Resources"]);
        let resources = |pattern: u32, shading: &str, bounds: &str| {
            format!(
                "<< /Pattern << /P {pattern} 0 R /Q << /PatternType 2 /Shading 11 0 R \
                 /Matrix [{shading}] >> >> /XObject << /Bare {bare} 0 R /Own 13 0 R >> \
                 /Font << /T {glyphs} 0 R >> /ExtGState << /G << /SMask << /S /Luminosity \
                 /G {group} 0 R >> /Font [{glyphs} 0 R 12] >> >> \
                 /Properties << /M << /BBox [{bounds}] >> /L 16 0 R >> >>"
            )
        };
        holds(
            &editor,
            made,
            &resources(pattern, "1 0 0 1 -7 -16", "10 10 50 30"),
        );
        holds(&editor, scope, &resources(10, "1 0 0 1 3 4", "20 30 60 50"));
        // Every digit of its scale, which the space of the page has no say in.
        holds(
            &editor,
            pattern,
            &format!("<< {TILES} /Matrix [0.123456789 0 0 0.123456789 -9 -18] >>"),
        );
        let form =
            format!("<< /Subtype /Form /BBox [0 0 40 20] /Length 1 /Resources {scope} 0 R >>");
        holds(&editor, bare, &form);
        holds(&editor, group, &form);
        holds(
            &editor,
            glyphs,
            &format!("<< /Subtype /Type3 /Resources {scope} 0 R >>"),
        );
        assert!([5, 12, 14, 15, 17].iter().all(|had| is_gone(&editor, *had)));
        assert!(![10, 11, 13, 16].iter().any(|had| is_gone(&editor, *had)));

        // A page that paints with none keeps the resources it has.
        let page = "/Resources << /XObject << /Bare 12 0 R >> >>";
        let mut editor = document("", page, &[(12, FORM)]);
        assert!(editor.change_spaces(&[(0, MOVED)]));
        holds(
            &editor,
            3,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 200] \
             /Resources << /XObject << /Bare 12 0 R >> >> >>",
        );
    }

    /// Wherever a destination stands, and however it names its page; but for
    /// one in another document.
    #[test]
    fn destinations_lead_where_they_did() {
        const HALF: [f64; 6] = [-1.0, 0.0, 0.0, -1.0, 110.0, 220.0];
        let catalog = |[xyz, across, up]: [&str; 3]| {
            format!(
                "/OpenAction [3 0 R /XYZ {xyz} 1.5] /Dests << /A [3 0 R /FitH {across}] \
                 /B << /D [3 0 R /FitV {up}] >> /C [4 0 R /XYZ 20 50 1] >> \
                 /Names << /Dests 8 0 R >>"
            )
        };
        let names = |[region, partly, up]: [&str; 3]| {
            format!(
                "<< /Names [(a) [0 /FitR {region}] (b) [1 /FitBH 50] (c) [3 0 R /XYZ {partly}] \
                 (d) [3 0 R /Fit] (e) [3 0 R /XYZ] (f) [3 0 R /FitBV {up}]] >>"
            )
        };
        let away = "/A << /S /GoToR /F (x.pdf) /D [0 /XYZ 20 50 1] >>";
        let near = |xyz: &str| {
            format!("/A << /S /GoTo /D [3 0 R /XYZ {xyz} 0] /SD [11 0 R /XYZ {xyz} 0] >>")
        };
        let link = |rect: &str, action: &str| {
            format!("<< /Subtype /Link /BS << /W 0 >> /Rect [{rect}] {action} >>")
        };
        let had = "20 30 60 50";
        for (matrix, rect, in_catalog, in_names) in [
            (
                MOVED,
                "10 10 50 30",
                ["10 30", "30", "10"],
                ["10 10 50 30", "null 30 null", "10"],
            ),
            (
                LARGER,
                "20 20 100 60",
                ["20 60", "60", "20"],
                ["20 20 100 60", "null 60 null", "20"],
            ),
            // What was how high is how far across, and a window that is placed
            // by the one it has no more is at the page's own edge.
            (
                TURNED,
                "10 50 30 90",
                ["30 90", "100", "0"],
                ["10 50 30 90", "30 null null", "0"],
            ),
            (
                HALF,
                "50 170 90 190",
                ["90 170", "170", "90"],
                ["50 170 90 190", "null 170 null", "90"],
            ),
        ] {
            let mut editor = document(
                &catalog(["20 50", "50", "20"]),
                "/Annots [9 0 R 10 0 R]",
                &[
                    (8, &names([had, "null 50 null", "20"])),
                    (9, &link(had, away)),
                    (10, &link(had, &near("20 50"))),
                    (11, "<< /S /P /P 12 0 R /Pg 3 0 R >>"),
                    (12, "<< /Type /StructTreeRoot /K 11 0 R >>"),
                ],
            );
            assert!(editor.change_spaces(&[(0, matrix)]));
            let [xyz, ..] = in_catalog;
            let expected = catalog(in_catalog);
            holds(
                &editor,
                1,
                &format!("<< /Type /Catalog /Pages 2 0 R {expected} >>"),
            );
            holds(&editor, 8, &names(in_names));
            holds(&editor, 9, &link(rect, away));
            holds(&editor, 10, &link(rect, &near(xyz)));
        }
    }

    /// 7.3.10: what a destination says of the view may be objects of their own,
    /// which stay as they are for what else has them.
    #[test]
    fn a_destination_said_by_objects_of_their_own_goes_along() {
        let catalog = |kind: &str, view: &str| format!("/OpenAction [3 0 R {kind} {view}]");
        for (kind, had, has) in [
            ("8 0 R", "10 0 R 11 0 R 1.5", "10 30 1.5"),
            ("9 0 R", "10 0 R 30 60 11 0 R", "10 10 50 30"),
        ] {
            let objects = [(8, "/XYZ"), (9, "/FitR"), (10, "20"), (11, "50")];
            let mut editor = document(&catalog(kind, had), "", &objects);
            assert!(editor.change_spaces(&[(0, MOVED)]));
            let has = catalog(kind, has);
            holds(
                &editor,
                1,
                &format!("<< /Type /Catalog /Pages 2 0 R {has} >>"),
            );
            holds(&editor, 10, "20");
        }
    }

    /// An article's beads, and what the structure says of where its elements
    /// are and how large: each on the page it names, or that something in it
    /// does.
    #[test]
    fn beads_and_structure_elements_go_along() {
        const CLASSED: &str = "/S /Sect /P 21 0 R /C /Wide /R 2";
        const INNER: &str = "/S /P /P 23 0 R /K << /Type /MCR /Pg 3 0 R /MCID 1 >>";
        let bead = |beside: u32, page: u32, rect: &str| {
            format!("<< /N {beside} 0 R /V {beside} 0 R /P {page} 0 R /R [{rect}] >>")
        };
        let whole = |rect: &str| {
            format!(
                "<< /S /Document /P 20 0 R /K [22 0 R 23 0 R 24 0 R] \
                 /A << /O /Artifact /BBox [{rect}] >> >>"
            )
        };
        let figure =
            |attributes: &str| format!("<< /S /Figure /P 21 0 R /Pg 3 0 R /K 0 /A {attributes} >>");
        let of_figure = |rect: &str, width: u32| {
            format!("<< /O /Layout /BBox [{rect}] /Width {width} /Height /Auto >>")
        };
        let section = |attributes: &str, indent: u32| {
            format!(
                "<< {CLASSED} /A [{attributes}] \
                 /K [<< {INNER} /A << /O /Layout /StartIndent {indent} >> >>] >>"
            )
        };
        let had = "20 30 60 50";
        let plain = "<< /O /Layout /Width 20 >> 0";
        let apart = "<< /S /Figure /P 21 0 R /Pg 4 0 R /K 0 \
                     /A << /O /Layout /BBox [20 30 60 50] /Width 9 >> >>";
        let changed = |matrix: [f64; 6]| {
            let mut editor = document(
                "/Threads [29 0 R] /StructTreeRoot 20 0 R",
                "",
                &[
                    (
                        20,
                        "<< /Type /StructTreeRoot /K 21 0 R /ClassMap << /Wide << /O /Layout \
                         /SpaceBefore 6 /Width 40 >> >> >>",
                    ),
                    (21, &whole(had)),
                    (22, &figure("25 0 R")),
                    (23, &section(plain, 5)),
                    (24, apart),
                    (25, &of_figure(had, 40)),
                    (29, "<< /F 30 0 R >>"),
                    (30, &bead(31, 3, had)),
                    (31, &bead(30, 4, had)),
                ],
            );
            assert!(editor.change_spaces(&[(0, matrix)]));
            holds(&editor, 24, apart);
            holds(&editor, 31, &bead(30, 4, had));
            assert!(is_gone(&editor, 25));
            editor
        };

        let editor = changed(TURNED);
        let rect = "10 50 30 90";
        holds(&editor, 30, &bead(31, 3, rect));
        holds(&editor, 21, &whole(rect));
        holds(&editor, 22, &figure(&of_figure(rect, 40)));
        holds(&editor, 23, &section(plain, 5));

        let editor = changed(LARGER);
        let rect = "20 20 100 60";
        holds(&editor, 30, &bead(31, 3, rect));
        holds(&editor, 21, &whole(rect));
        holds(&editor, 22, &figure(&of_figure(rect, 80)));
        // Its class says how much is before it, and other elements are of that
        // too; how wide it is it says itself.
        let longer = "<< /O /Layout /Width 40 >> 0 << /O /Layout /SpaceBefore 12 >> 2";
        holds(&editor, 23, &section(longer, 10));
    }

    #[test]
    fn what_cannot_be_changed_is_refused_whole() {
        let mut editor = editor(&[
            (1, "<< /Type /Catalog /Pages 2 0 R >>"),
            (
                2,
                "<< /Type /Pages /Count 2 /Kids [3 0 R 3 0 R] /MediaBox [0 0 9 9] >>",
            ),
            (3, "<< /Type /Page /Parent 2 0 R >>"),
        ]);
        let refused: [&[(u32, [f64; 6])]; 4] = [
            &[(0, MOVED), (2, MOVED)],
            &[(0, MOVED), (0, LARGER)],
            // One page at two places.
            &[(0, MOVED), (1, MOVED)],
            &[(0, [1.0, 0.0, 0.0, 2.0, 0.0, 0.0])],
        ];
        for changes in refused {
            assert!(!editor.change_spaces(changes), "{changes:?}");
            assert!(!editor.is_dirty(), "{changes:?}");
        }
        // Nothing to do is done.
        assert!(editor.change_spaces(&[]));
        assert!(editor.change_spaces(&[(0, IDENTITY)]));
        assert!(!editor.is_dirty());
    }

    #[test]
    fn content_is_followed_to_where_a_form_is_drawn() {
        for (content, standing) in [
            ("/Fm Do", Some((IDENTITY, false))),
            (
                "q 2 0 0 2 0 0 cm Q 1 0 0 1 5 6 cm /Other Do /Fm Do",
                Some(([1.0, 0.0, 0.0, 1.0, 5.0, 6.0], false)),
            ),
            (
                "q 2 0 0 2 1 1 cm 1 0 0 1 3 4 cm /Fm Do Q",
                Some(([2.0, 0.0, 0.0, 2.0, 7.0, 9.0], false)),
            ),
            (
                "Q 1 0 0 1 5 6 cm Q /Fm Do",
                Some(([1.0, 0.0, 0.0, 1.0, 5.0, 6.0], false)),
            ),
            ("0 0 9 9 re W n q /Fm Do", Some((IDENTITY, true))),
            ("q 0 0 9 9 re W* n Q /Fm Do", Some((IDENTITY, false))),
            ("/Other Do", None),
            ("1 0 0 1 5 cm /Fm Do", None),
            ("ID /Fm Do", None),
        ] {
            let found = standing_at(content.as_bytes(), b"Fm");
            let found = found.map(|found| (found.space, found.cut));
            assert_eq!(found, standing, "{content}");
        }
    }

    #[test]
    fn a_default_appearance_is_sized() {
        for (had, times, now) in [
            ("/Helv 12 Tf 0 g", 2.0, Some("/Helv 24 Tf 0 g")),
            (
                "/F 9.5 Tf 14 TL 2 Ts 0.5 Tw 1 w",
                0.5,
                Some("/F 4.75 Tf 7 TL 1 Ts 0.25 Tw 1 w"),
            ),
            ("0 g /Helv 0 Tf", 2.0, None),
            ("", 2.0, None),
        ] {
            let sized = sized(had.as_bytes(), times);
            assert_eq!(sized.as_deref(), now.map(str::as_bytes), "{had}");
        }
    }
}
