//! Flat forms, drawn here from a list of what is on them
//! (`docs/design/form-detection.md`, "How it is measured, and the floor").
//!
//! A **sheet** is a list of boxes, lines, texts and pictures in a frame of its own,
//! where a line of text runs to the right and the next is under it, with the places it
//! leaves to be filled in and the things on it that are no place. It says nothing of
//! how a box is drawn or which way the page is turned: a **form** is a sheet drawn in
//! one combination of construction, turn and script, and knows how to carry a rectangle
//! of its page back to the sheet. So what a detection should find is what this module put
//! there, and is never read back from a page.
//!
//! The test of the detection, its fingerprint and its row of the benchmark set draw the
//! same forms.

#![allow(dead_code)]

mod sheets;
mod words;

use words::Words;

/// A rectangle, `(x0, y0, x1, y1)`.
pub type Rect = (f64, f64, f64, f64);

/// How the boxes of a form are drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Construction {
    /// One stroked rectangle.
    Stroked,
    /// Four lines, each stroked by itself.
    FourLines,
    /// Four thin filled rectangles.
    FourFills,
    /// Stroked rectangles inside a form XObject.
    InForm,
    /// A light rectangle on a tinted ground.
    Ground,
    /// A stroked rectangle with rounded corners.
    Rounded,
}

/// The way a form's lines run and follow each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Script {
    LeftToRight,
    RightToLeft,
    /// Down the page, the next line to the left.
    DownThePage,
}

/// What a sheet is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Sort {
    BoxesAndCombs,
    LinesAndSquares,
    Grids,
    NoPlaces,
}

pub const CONSTRUCTIONS: [Construction; 6] = [
    Construction::Stroked,
    Construction::FourLines,
    Construction::FourFills,
    Construction::InForm,
    Construction::Ground,
    Construction::Rounded,
];

pub const SCRIPTS: [Script; 3] = [
    Script::LeftToRight,
    Script::RightToLeft,
    Script::DownThePage,
];

pub const SORTS: [Sort; 4] = [
    Sort::BoxesAndCombs,
    Sort::LinesAndSquares,
    Sort::Grids,
    Sort::NoPlaces,
];

/// What goes in a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Text,
    Comb(u32),
    Check,
}

/// A place a sheet leaves to be filled in.
#[derive(Clone, Debug)]
pub struct Place {
    pub kind: Kind,
    /// What is inside the lines of a box. Of a line, its ends and its upper edge; its own
    /// upper edge says nothing there.
    pub rect: Rect,
    /// Of a line, how far up it may be written: to what is printed over it.
    pub under: Option<f64>,
    /// What it is for, as the sheet has it printed.
    pub label: Option<String>,
}

/// A thing on a sheet that is no place.
#[derive(Clone, Copy, Debug)]
pub struct Trap {
    pub sort: &'static str,
    pub rect: Rect,
}

/// What is drawn.
#[derive(Clone, Debug)]
enum Op {
    /// A box, by what is inside its lines.
    Box(Rect),
    /// A line from one point to another, by its middle, and its weight.
    Line((f64, f64), (f64, f64), f64),
    /// A text, by where its em box begins and its foot, and its size.
    Text(f64, f64, f64, String),
    /// A filled rectangle and its colour.
    Fill(Rect, [f64; 3]),
    /// A curve through the four points.
    Curve([(f64, f64); 4]),
    /// A picture.
    Image(Rect),
    /// A box in a layer that is not shown.
    Hidden(Rect),
    /// A box that a clip cuts away.
    Clipped(Rect),
    /// A box, and a field on it.
    Taken(Rect),
}

/// Numbers that look like nothing in particular, the same on every run.
#[derive(Clone, Debug)]
struct Numbers(u64);

impl Numbers {
    /// One from `lo` to `hi`, in a hundredth part of the way between them.
    fn next(&mut self, lo: f64, hi: f64) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let part = u32::try_from((self.0 >> 33) % 101).expect("below 101");
        lo + (hi - lo) * f64::from(part) / 100.0
    }
}

/// A sheet while it is drawn up.
struct Sheet {
    script: Script,
    construction: Construction,
    words: &'static Words,
    numbers: Numbers,
    /// The size of its text and the weight of its lines.
    em: f64,
    weight: f64,
    ops: Vec<Op>,
    places: Vec<Place>,
    traps: Vec<Trap>,
    /// How many of each list of words are used.
    field: usize,
    question: usize,
    option: usize,
    item: usize,
}

/// The size of a sheet.
pub const WIDTH: f64 = 560.0;
pub const HEIGHT: f64 = 790.0;

/// The tint a light ground lies on, and the light one.
const TINT: [f64; 3] = [0.86, 0.9, 0.94];
const LIGHT: [f64; 3] = [1.0, 1.0, 1.0];

/// How wide a character is, in ems: each of a script is as wide as every other.
fn advance(script: Script) -> f64 {
    match script {
        Script::DownThePage => 1.0,
        _ => 0.5,
    }
}

/// How wide a ballot square's character is.
fn ballot(script: Script) -> f64 {
    match script {
        Script::DownThePage => 1.0,
        _ => 0.9,
    }
}

const BALLOT: char = '\u{2610}';

/// How far the em box of a character set down the page begins after the pen, in ems: a
/// vertical glyph's origin is 0.88 of an em over its horizontal one (9.7.4.3), whose em
/// box ends 0.8 over it.
const PEN: f64 = 0.08;

/// A form, drawn.
pub struct Form {
    pub construction: Construction,
    /// The quarter turns, clockwise, that it is shown at.
    pub turn: usize,
    /// Whether the page says so in its `/Rotate`, or its content is set sideways.
    pub rotate: bool,
    pub script: Script,
    pub sort: Sort,
    /// The size of its text, in points.
    pub em: f64,
    pub bytes: Vec<u8>,
    pub places: Vec<Place>,
    pub traps: Vec<Trap>,
    /// Points in a unit of the page, and where its crop box begins.
    unit: f64,
    crop: (f64, f64),
}

impl Form {
    /// What it is, for a message.
    pub fn name(&self) -> String {
        format!(
            "{:?}, {:?}, {:?}, turned {}{}",
            self.sort,
            self.construction,
            self.script,
            self.turn * 90,
            if self.rotate { " by the page" } else { "" }
        )
    }

    /// The size of the sheet as it is shown upright.
    fn upright(&self) -> (f64, f64) {
        upright(self.script)
    }

    /// Where a point of the sheet is on the page, in units of the page.
    pub fn on_page(&self, point: (f64, f64)) -> (f64, f64) {
        let (x, y) = self.turned(to_upright(self.script, point));
        (x / self.unit + self.crop.0, y / self.unit + self.crop.1)
    }

    /// A point of the sheet shown upright, on the page before its units and crop box.
    fn turned(&self, (u, v): (f64, f64)) -> (f64, f64) {
        let (w, h) = self.upright();
        match self.turn {
            0 => (u, v),
            1 => (h - v, u),
            2 => (w - u, h - v),
            _ => (v, w - u),
        }
    }

    /// Where a point of the page is on the sheet.
    pub fn on_sheet(&self, (x, y): (f64, f64)) -> (f64, f64) {
        let (x, y) = ((x - self.crop.0) * self.unit, (y - self.crop.1) * self.unit);
        let (w, h) = self.upright();
        let (u, v) = match self.turn {
            0 => (x, y),
            1 => (y, h - x),
            2 => (w - x, h - y),
            _ => (w - y, x),
        };
        match self.script {
            Script::LeftToRight => (u, v),
            Script::RightToLeft => (WIDTH - u, v),
            Script::DownThePage => (WIDTH - v, u),
        }
    }

    /// A rectangle of the page, on the sheet.
    pub fn rect_on_sheet(&self, r: Rect) -> Rect {
        ordered(self.on_sheet((r.0, r.1)), self.on_sheet((r.2, r.3)))
    }

    /// A rectangle of the sheet, on the page.
    pub fn rect_on_page(&self, r: Rect) -> Rect {
        ordered(self.on_page((r.0, r.1)), self.on_page((r.2, r.3)))
    }

    /// How far its lines are turned from the page's `x` axis, counter-clockwise, in
    /// degrees.
    pub fn rotation(&self) -> u16 {
        let along = match self.script {
            Script::DownThePage => 3,
            _ => 0,
        };
        u16::try_from((self.turn + along) % 4 * 90).expect("below 360")
    }
}

fn ordered(a: (f64, f64), b: (f64, f64)) -> Rect {
    (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1))
}

/// The size of a sheet as it is shown upright.
fn upright(script: Script) -> (f64, f64) {
    match script {
        Script::DownThePage => (HEIGHT, WIDTH),
        _ => (WIDTH, HEIGHT),
    }
}

/// Where a point of the sheet is as the form is shown upright.
fn to_upright(script: Script, (x, y): (f64, f64)) -> (f64, f64) {
    match script {
        Script::LeftToRight => (x, y),
        Script::RightToLeft => (WIDTH - x, y),
        Script::DownThePage => (y, WIDTH - x),
    }
}

/// Every form: each sheet in every construction, turn and script.
pub fn forms() -> Vec<Form> {
    let mut out = Vec::new();
    for sort in SORTS {
        for construction in CONSTRUCTIONS {
            for turn in 0..4 {
                for script in SCRIPTS {
                    out.push(form(sort, construction, turn, script, out.len()));
                }
            }
        }
    }
    out
}

/// One sheet drawn one way, `number` choosing its sizes and distances.
pub fn form(
    sort: Sort,
    construction: Construction,
    turn: usize,
    script: Script,
    number: usize,
) -> Form {
    let mut numbers = Numbers(0x5DEE_CE66 + number as u64 * 0x9E37_79B9);
    for _ in 0..4 {
        numbers.next(0.0, 1.0);
    }
    let em = numbers.next(9.0, 11.5);
    let weight = match construction {
        // What shows between two light grounds.
        Construction::Ground => numbers.next(1.0, 2.0),
        _ => numbers.next(0.4, 1.4),
    };
    let mut sheet = Sheet {
        script,
        construction,
        words: match script {
            Script::LeftToRight => &words::LATIN,
            Script::RightToLeft => &words::HEBREW,
            Script::DownThePage => &words::JAPANESE,
        },
        numbers,
        em,
        weight,
        ops: Vec::new(),
        places: Vec::new(),
        traps: Vec::new(),
        field: 0,
        question: 0,
        option: 0,
        item: 0,
    };
    if construction == Construction::Ground {
        sheet
            .ops
            .push(Op::Fill((6.0, 6.0, WIDTH - 6.0, HEIGHT - 6.0), TINT));
    }
    match sort {
        Sort::BoxesAndCombs => sheet.boxes_and_combs(),
        Sort::LinesAndSquares => sheet.lines_and_squares(),
        Sort::Grids => sheet.grids(),
        Sort::NoPlaces => sheet.no_places(),
    }
    let mut form = Form {
        construction,
        turn,
        rotate: number % 2 == 0,
        script,
        sort,
        em,
        bytes: Vec::new(),
        places: sheet.places,
        traps: sheet.traps,
        unit: if number % 3 == 0 { 2.0 } else { 1.0 },
        crop: if number % 4 < 2 {
            (0.0, 0.0)
        } else {
            (31.0, 17.0)
        },
    };
    form.bytes = draw(&form, &sheet.ops, weight);
    form
}

// ---------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------

/// The operators that draw the ops of a sheet.
struct Pen<'a> {
    form: &'a Form,
    weight: f64,
    out: String,
    /// The boxes a form XObject draws.
    boxes: String,
    fields: Vec<Rect>,
}

/// How far a form XObject's own space is from the page's.
const SHIFT: (f64, f64) = (13.0, -7.0);

impl Pen<'_> {
    fn point(&self, p: (f64, f64)) -> String {
        let (x, y) = self.form.on_page(p);
        format!("{x:.4} {y:.4}")
    }

    fn rect(&self, r: Rect) -> String {
        let (x0, y0, x1, y1) = self.form.rect_on_page(r);
        format!("{x0:.4} {y0:.4} {:.4} {:.4} re", x1 - x0, y1 - y0)
    }

    fn width(&self, weight: f64) -> String {
        format!("{:.4} w", weight / self.form.unit)
    }

    fn line(&mut self, a: (f64, f64), b: (f64, f64), weight: f64) {
        if self.form.construction == Construction::FourFills {
            let half = weight / 2.0;
            let r = ordered(a, b);
            let r = if r.2 - r.0 > r.3 - r.1 {
                (r.0, r.1 - half, r.2, r.3 + half)
            } else {
                (r.0 - half, r.1, r.2 + half, r.3)
            };
            self.out += &format!("0 g {} f\n", self.rect(r));
        } else {
            let (a, b) = (self.point(a), self.point(b));
            self.out += &format!("0 G {} {a} m {b} l S\n", self.width(weight));
        }
    }

    /// A box, by what is inside its lines.
    fn boxed(&mut self, r: Rect) {
        let half = self.weight / 2.0;
        let middle = (r.0 - half, r.1 - half, r.2 + half, r.3 + half);
        match self.form.construction {
            Construction::Stroked => {
                self.out += &format!("0 G {} {} S\n", self.width(self.weight), self.rect(middle));
            }
            Construction::FourLines | Construction::FourFills => {
                let (x0, y0, x1, y1) = middle;
                self.line((x0 - half, y0), (x1 + half, y0), self.weight);
                self.line((x0 - half, y1), (x1 + half, y1), self.weight);
                self.line((x0, y0 - half), (x0, y1 + half), self.weight);
                self.line((x1, y0 - half), (x1, y1 + half), self.weight);
            }
            Construction::InForm => {
                let (x0, y0, x1, y1) = self.form.rect_on_page(middle);
                self.boxes += &format!(
                    "{:.4} {:.4} {:.4} {:.4} re S\n",
                    x0 - SHIFT.0,
                    y0 - SHIFT.1,
                    x1 - x0,
                    y1 - y0
                );
            }
            Construction::Ground => {
                let [r_, g, b] = LIGHT;
                self.out += &format!("{r_} {g} {b} rg {} f\n", self.rect(r));
            }
            Construction::Rounded => {
                let (x0, y0, x1, y1) = middle;
                let radius = (3.0f64).min((x1 - x0).min(y1 - y0) / 4.0);
                let pull = radius * 0.4477;
                let p = |x: f64, y: f64| self.point((x, y));
                let path = [
                    format!("{} m {} l", p(x0 + radius, y0), p(x1 - radius, y0)),
                    format!(
                        "{} {} {} c {} l",
                        p(x1 - pull, y0),
                        p(x1, y0 + pull),
                        p(x1, y0 + radius),
                        p(x1, y1 - radius)
                    ),
                    format!(
                        "{} {} {} c {} l",
                        p(x1, y1 - pull),
                        p(x1 - pull, y1),
                        p(x1 - radius, y1),
                        p(x0 + radius, y1)
                    ),
                    format!(
                        "{} {} {} c {} l",
                        p(x0 + pull, y1),
                        p(x0, y1 - pull),
                        p(x0, y1 - radius),
                        p(x0, y0 + radius)
                    ),
                    format!(
                        "{} {} {} c h",
                        p(x0, y0 + pull),
                        p(x0 + pull, y0),
                        p(x0 + radius, y0)
                    ),
                ];
                self.out += &format!("0 G {} {} S\n", self.width(self.weight), path.join(" "));
            }
        }
    }

    fn text(&mut self, x: f64, y: f64, size: f64, text: &str) {
        let form = self.form;
        // The way the glyphs stand: along the upright sheet's own axes.
        let axis = |u: f64, v: f64| {
            let (a, b) = (form.turned((0.0, 0.0)), form.turned((u, v)));
            (
                (b.0 - a.0) * size / form.unit,
                (b.1 - a.1) * size / form.unit,
            )
        };
        let (along, up) = (axis(1.0, 0.0), axis(0.0, 1.0));
        let wide: f64 = text.chars().map(|c| width_of(form.script, c) * size).sum();
        let (point, text) = match form.script {
            Script::LeftToRight => ((x, y + 0.2 * size), text.to_owned()),
            // From the left, where its last character is.
            Script::RightToLeft => ((x + wide, y + 0.2 * size), text.chars().rev().collect()),
            Script::DownThePage => ((x - PEN * size, y + size / 2.0), text.to_owned()),
        };
        let (e, f) = form.on_page(point);
        let mut font = ' ';
        let mut shown = String::new();
        for c in text.chars() {
            let next = if c == BALLOT { 'S' } else { 'T' };
            if next != font {
                if font != ' ' {
                    shown += "> Tj ";
                }
                shown += &format!("/{next} 1 Tf <");
                font = next;
            }
            shown += &format!("{:04X}", u32::from(c));
        }
        self.out += &format!(
            "BT 0 g {:.5} {:.5} {:.5} {:.5} {e:.4} {f:.4} Tm {shown}> Tj ET\n",
            along.0, along.1, up.0, up.1
        );
    }

    fn op(&mut self, op: &Op) {
        match op {
            Op::Box(r) => self.boxed(*r),
            Op::Taken(r) => {
                self.boxed(*r);
                self.fields.push(*r);
            }
            Op::Line(a, b, weight) => self.line(*a, *b, *weight),
            Op::Text(x, y, size, text) => self.text(*x, *y, *size, text),
            Op::Fill(r, [red, green, blue]) => {
                self.out += &format!("{red} {green} {blue} rg {} f\n", self.rect(*r));
            }
            Op::Curve(points) => {
                let [a, b, c, d] = points.map(|p| self.point(p));
                self.out += &format!("0 G {} {a} m {b} {c} {d} c S\n", self.width(1.0));
            }
            Op::Image(r) => {
                let (x0, y0, x1, y1) = self.form.rect_on_page(*r);
                self.out += &format!(
                    "q {:.4} 0 0 {:.4} {x0:.4} {y0:.4} cm BI /W 2 /H 2 /CS /G /BPC 8 ID \u{1}aZ\u{7F} EI Q\n",
                    x1 - x0,
                    y1 - y0
                );
            }
            Op::Hidden(r) => {
                self.out += &format!(
                    "/OC /Off BDC 0 G {} {} S EMC\n",
                    self.width(1.0),
                    self.rect(*r)
                );
            }
            Op::Clipped(r) => {
                let beside = (r.2 + 5.0, r.1, r.2 + 9.0, r.3);
                self.out += &format!(
                    "q {} W n 0 G {} {} S Q\n",
                    self.rect(beside),
                    self.width(1.0),
                    self.rect(*r)
                );
            }
        }
    }
}

/// How wide a character is, in ems.
fn width_of(script: Script, c: char) -> f64 {
    if c == BALLOT {
        ballot(script)
    } else {
        advance(script)
    }
}

/// A `/ToUnicode` that says that each code is the character of that number.
fn to_unicode(ops: &[Op]) -> String {
    let mut high: Vec<u32> = vec![0, 0x26];
    for op in ops {
        if let Op::Text(_, _, _, text) = op {
            high.extend(text.chars().map(|c| u32::from(c) >> 8));
        }
    }
    high.sort_unstable();
    high.dedup();
    let ranges: String = high
        .iter()
        .map(|h| format!("<{h:02X}00> <{h:02X}FF> <{h:02X}00>\n"))
        .collect();
    format!(
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n/CMapName /Forms def\n\
         1 begincodespacerange <0000> <FFFF> endcodespacerange\n\
         {} beginbfrange\n{ranges}endbfrange\n\
         endcmap CMapName currentdict /CMap defineresource pop end end",
        high.len()
    )
}

/// The document of `form`, which draws `ops`.
fn draw(form: &Form, ops: &[Op], weight: f64) -> Vec<u8> {
    let mut pen = Pen {
        form,
        weight,
        out: String::new(),
        boxes: String::new(),
        fields: Vec::new(),
    };
    let ground = form.construction == Construction::Ground;
    for (at, op) in ops.iter().enumerate() {
        // What a form XObject draws lies on the page's own tint, where it has one.
        if at == usize::from(ground) && form.construction == Construction::InForm {
            pen.out += "/Boxes Do\n";
        }
        pen.op(op);
    }
    let (w, h) = {
        let (w, h) = form.upright();
        if form.turn % 2 == 0 {
            (w / form.unit, h / form.unit)
        } else {
            (h / form.unit, w / form.unit)
        }
    };
    let crop = [form.crop.0, form.crop.1, form.crop.0 + w, form.crop.1 + h];
    let crop = crop.map(|v| format!("{v:.4}")).join(" ");
    let (media_w, media_h) = (form.crop.0 * 2.0 + w, form.crop.1 * 2.0 + h);
    let mut objects: Vec<String> = Vec::new();
    let stream = |dict: &str, content: &str| {
        format!(
            "<< {dict} /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        )
    };
    let (encoding, wide) = match form.script {
        Script::DownThePage => ("Identity-V", 1000.0),
        script => ("Identity-H", advance(script) * 1000.0),
    };
    let widgets: Vec<String> = (0..pen.fields.len())
        .map(|at| format!("{} 0 R", 12 + at))
        .collect();
    let widgets = widgets.join(" ");
    objects.push(format!(
        "<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [11 0 R] /D << /OFF [11 0 R] >> >> \
         /AcroForm << /Fields [{widgets}] >> >>"
    ));
    objects.push("<< /Type /Pages /Count 1 /Kids [3 0 R] >>".into());
    let rotate = if form.rotate { form.turn * 90 } else { 0 };
    objects.push(format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {media_w:.4} {media_h:.4}] /CropBox [{crop}] \
         /Rotate {rotate} /UserUnit {} /Contents 4 0 R /Annots [{widgets}] /Resources << \
         /Font << /T 5 0 R /S 7 0 R >> /XObject << /Boxes 10 0 R >> \
         /Properties << /Off 11 0 R >> >> >>",
        form.unit
    ));
    objects.push(stream("", &pen.out));
    for (name, wide) in [("Text", wide), ("Signs", ballot(form.script) * 1000.0)] {
        let next = objects.len() + 2;
        objects.push(format!(
            "<< /Type /Font /Subtype /Type0 /BaseFont /{name} /Encoding /{encoding} \
             /DescendantFonts [{next} 0 R] /ToUnicode 9 0 R >>"
        ));
        objects.push(format!(
            "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{name} /CIDSystemInfo \
             << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /DW {wide} \
             /CIDToGIDMap /Identity >>"
        ));
    }
    objects.push(stream("", &to_unicode(ops)));
    let bbox = format!(
        "[{:.4} {:.4} {:.4} {:.4}]",
        -SHIFT.0,
        -SHIFT.1,
        media_w - SHIFT.0,
        media_h - SHIFT.1
    );
    objects.push(stream(
        &format!(
            "/Type /XObject /Subtype /Form /BBox {bbox} /Matrix [1 0 0 1 {} {}]",
            SHIFT.0, SHIFT.1
        ),
        &format!("0 G {}\n{}", pen.width(weight), pen.boxes),
    ));
    objects.push("<< /Type /OCG /Name (Off) >>".into());
    for (at, r) in pen.fields.iter().enumerate() {
        let (x0, y0, x1, y1) = form.rect_on_page(*r);
        objects.push(format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (taken{at}) /F 4 /P 3 0 R \
             /Rect [{x0:.4} {y0:.4} {x1:.4} {y1:.4}] >>"
        ));
    }
    document(&objects)
}

/// A document of one page, 600 by 800, that draws `content` and has no text.
pub fn page_of(content: &str) -> Vec<u8> {
    document(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 4 0 R >>".into(),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
    ])
}

/// The file of `objects`, numbered from 1, the first of them its catalog.
fn document(objects: &[String]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (at, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", at + 1).as_bytes());
    }
    let start = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

// ---------------------------------------------------------------------------
// Drawing up a sheet
// ---------------------------------------------------------------------------

impl Sheet {
    fn vary(&mut self, lo: f64, hi: f64) -> f64 {
        self.numbers.next(lo, hi)
    }

    /// How wide `text` is at `size`.
    fn wide(&self, text: &str, size: f64) -> f64 {
        text.chars().map(|c| width_of(self.script, c) * size).sum()
    }

    fn next_field(&mut self) -> String {
        self.field += 1;
        self.words.fields[self.field - 1].to_owned()
    }

    fn next_question(&mut self) -> String {
        self.question += 1;
        self.words.questions[self.question - 1].to_owned()
    }

    fn next_option(&mut self) -> String {
        self.option += 1;
        self.words.options[(self.option - 1) % 24].to_owned()
    }

    fn next_item(&mut self) -> String {
        self.item += 1;
        self.words.items[(self.item - 1) % 24].to_owned()
    }

    fn colon(&self, text: &str) -> String {
        format!("{text}{}", self.words.colon)
    }

    /// Prints `text` from `x` on, its em box's foot at `y`, and says where it ends.
    fn print(&mut self, x: f64, y: f64, text: &str) -> f64 {
        let size = self.em;
        self.print_at(x, y, size, text)
    }

    fn print_at(&mut self, x: f64, y: f64, size: f64, text: &str) -> f64 {
        self.ops.push(Op::Text(x, y, size, text.to_owned()));
        x + self.wide(text, size)
    }

    fn line(&mut self, from: f64, to: f64, y: f64) {
        let weight = self.line_weight();
        self.ops.push(Op::Line((from, y), (to, y), weight));
    }

    /// How heavy a line that is no side of a box is: a light ground has none to give it.
    fn line_weight(&self) -> f64 {
        self.weight.min(1.2)
    }

    /// A box that is filled in with `kind`, for `label`.
    fn place(&mut self, kind: Kind, r: Rect, label: Option<&str>) {
        self.ops.push(Op::Box(r));
        self.placed(kind, r, label);
    }

    /// Says that `r`, which is drawn already, is filled in with `kind`.
    fn placed(&mut self, kind: Kind, r: Rect, label: Option<&str>) {
        self.places.push(Place {
            kind,
            rect: r,
            under: None,
            label: label.map(str::to_owned),
        });
    }

    /// A line to write on, its upper edge at `y`.
    fn writing(&mut self, from: f64, to: f64, y: f64, label: Option<&str>) {
        let half = self.line_weight() / 2.0;
        self.line(from, to, y - half);
        self.written(Kind::Text, (from, y, to, y), label);
    }

    /// Says that the line under `r`, which is drawn already, is written on: how far up is
    /// said when all that is over it is printed ([`Sheet::ceilings`]).
    fn written(&mut self, kind: Kind, r: Rect, label: Option<&str>) {
        self.places.push(Place {
            kind,
            rect: r,
            under: Some(HEIGHT),
            label: label.map(str::to_owned),
        });
    }

    fn trap(&mut self, sort: &'static str, rect: Rect) {
        self.traps.push(Trap { sort, rect });
    }
}
