//! A line's caption (12.5.6.7 Table 175) and a dimension's (12.5.6.9 Table 178), by
//! the designs `docs/design/annotation-looks.md` states.

use crate::object::Dict;
use crate::pages::Rect;
use crate::resolve::Resolve;

use super::entries::{flag_in, name_of, numbers_of, text_in, Entry, Malformed};
use super::paint::{op, unit, Point};
use super::rich::{Laid, RichText};
use super::text::{block_of, style_of, Quadding, Setting, CAPITAL, FALL, LEADING, RISE};
use super::typeface::{Text, Typeface};
use super::Look;

/// The size of a caption whose line has no `/DA` that says one.
const SIZE: f64 = 9.0;

/// How far a caption is kept from its line, at its sides and under it, in sizes.
const CLEAR: f64 = 0.25;

/// How far across a line goes for each unit it is long, at most, for its caption
/// to read up it whichever way it was drawn.
const UPRIGHT: f64 = 1e-3;

/// A caption, read.
pub(super) struct Caption<'d> {
    words: Words<'d>,
    /// How large its letters are: the largest on its first line, and those on its last.
    size: f64,
    size_of_last: f64,
    /// `/CP /Top`.
    on_top: bool,
    /// `/CO`: how far it is moved, to the right and up as it reads.
    moved: Point,
}

/// What a caption says, its lines each centred over the one below.
enum Words<'d> {
    /// Lines of one style.
    Plain {
        face: Box<Typeface<'d>>,
        color: [f64; 3],
        lines: Vec<Text>,
    },
    /// A rich text in lines of its own.
    Rich(Box<Laid>),
}

/// A caption where its line has it.
pub(super) struct Placed<'c, 'd> {
    caption: &'c Caption<'d>,
    /// The point of the line its middle is over, and the unit vector it reads
    /// along.
    origin: Point,
    reading: Point,
    /// The box its lines are written in, about `origin` and turned with it.
    frame: Rect,
    /// From where to where, along the line from its first point, the line is left
    /// out for it.
    pub(super) gap: Option<(f64, f64)>,
}

impl<'d> Caption<'d> {
    /// The caption `/Cap` asks for, in the colour its `/DA` says or in `ink`, the
    /// line's.
    ///
    /// `None` for a line that has none: `/Cap` is absent or false, or there is
    /// nothing to write ([`Caption::said`]). [`Malformed`]: a `/Cap` that is not a
    /// boolean, and under one that is true, a `/CP` Table 175 does not name and a
    /// `/CO` that is not two finite numbers.
    pub(super) fn of(
        doc: &'d dyn Resolve,
        annotation: &Dict,
        ink: Option<[f64; 3]>,
    ) -> Entry<Self> {
        if !flag_in(doc, annotation, b"Cap")? {
            return Ok(None);
        }
        let on_top = match name_of(doc, annotation, b"CP")?.as_deref() {
            None | Some(b"Inline") => false,
            Some(b"Top") => true,
            Some(_) => return Err(Malformed),
        };
        let moved = match numbers_of(doc, annotation, b"CO", 2)?.as_deref() {
            None => (0.0, 0.0),
            Some(&[across, up]) => (across, up),
            Some(_) => return Err(Malformed),
        };
        let caption = Self::said(doc, annotation, ink)?;
        Ok(caption.map(|caption| Self {
            on_top,
            moved,
            ..caption
        }))
    }

    /// The caption of a polyline or a polygon that its `/IT` makes a dimension, which
    /// shows its measurement as a line's caption does, or in `ink`; `None` for any
    /// other.
    pub(super) fn of_dimension(
        doc: &'d dyn Resolve,
        annotation: &Dict,
        ink: Option<[f64; 3]>,
    ) -> Entry<Self> {
        match is_dimension(doc, annotation) {
            true => Self::said(doc, annotation, ink),
            false => Ok(None),
        }
    }

    /// The words of `/RC` over what `/DA` says, or in `ink` where neither has a colour, or
    /// where there are none, or none that can be set, those of `/Contents` in the style of the
    /// `/DA`; to stand on top of a line.
    ///
    /// `None` where there are none in either, where there is no colour to write them in, and
    /// where the face of `/Contents` has no character for one of them.
    fn said(doc: &'d dyn Resolve, annotation: &Dict, ink: Option<[f64; 3]>) -> Entry<Self> {
        let text = text_in(doc, annotation, b"Contents")?.unwrap_or_default();
        let rich = RichText::of(doc, annotation, b"RC").filter(|rich| !rich.is_plain(&text, ""));
        let lines = block_of(&text);
        let has_words = !lines.is_empty() || rich.is_some();
        let Some(style) = style_of(doc, annotation).filter(|_| has_words) else {
            return Ok(None);
        };
        let Some(color) = style.color.or(ink) else {
            return Ok(None);
        };
        let size = if style.size > 0.0 { style.size } else { SIZE };
        let setting = Setting {
            face: &style.face,
            size,
            color,
            quadding: Quadding::Centred,
        };
        let rich = rich.and_then(|rich| rich.in_its_own_lines(&text, &setting));
        let (words, size, size_of_last) = match rich {
            Some(laid) => {
                let sizes = (laid.first.size, laid.last.size);
                (Words::Rich(Box::new(laid)), sizes.0, sizes.1)
            }
            None => {
                let lines = lines.into_iter().map(|line| style.face.text(line));
                let lines: Option<Vec<Text>> = lines.collect();
                let Some(lines) = lines.filter(|lines| !lines.is_empty()) else {
                    return Ok(None);
                };
                let face = Box::new(style.face);
                (Words::Plain { face, color, lines }, size, size)
            }
        };
        Ok(Some(Self {
            words,
            size,
            size_of_last,
            on_top: true,
            moved: (0.0, 0.0),
        }))
    }

    /// How wide its widest line is.
    fn width(&self) -> f64 {
        match &self.words {
            Words::Plain { face, lines, .. } => {
                let lines = lines.iter().filter_map(|line| face.line(line, self.size));
                lines.map(|line| line.length).fold(0.0, f64::max)
            }
            Words::Rich(laid) => laid.size().0,
        }
    }

    /// How far its last baseline is under its first.
    fn under(&self) -> f64 {
        match &self.words {
            Words::Plain { lines, .. } => {
                lines.len().saturating_sub(1) as f64 * LEADING * self.size
            }
            Words::Rich(laid) => laid.first.baseline - laid.last.baseline,
        }
    }

    /// The box `wide` that its lines are written in, about a point that the first of
    /// their baselines is `first` over.
    fn frame(&self, wide: f64, first: f64) -> Rect {
        let (y0, y1) = match &self.words {
            Words::Plain { .. } => (
                first - self.under() - FALL * self.size,
                first + RISE * self.size,
            ),
            Words::Rich(laid) => {
                let foot = first - laid.first.baseline;
                (foot, foot + laid.size().1)
            }
        };
        Rect {
            x0: -wide / 2.0,
            y0,
            x1: wide / 2.0,
            y1,
        }
    }

    /// Where the caption is on a line `width` wide from `from`, `length` along the
    /// unit vector `along`, of which its endings take `ends`: in the line, or on
    /// top of it where that is asked for or where what the endings leave has no
    /// room for it.
    pub(super) fn on(
        &self,
        from: Point,
        along: Point,
        length: f64,
        width: f64,
        ends: f64,
    ) -> Placed<'_, 'd> {
        let (wide, clear) = (self.width(), CLEAR * self.size);
        let on_top = self.on_top || wide + 2.0 * clear >= length - ends;
        let turn = if reads_back(along) { -1.0 } else { 1.0 };

        // How far the first baseline is over the line.
        let first = if on_top {
            self.over_a_line(width)
        } else {
            self.about_a_line()
        } + self.moved.1;
        let frame = self.frame(wide, first);
        let middle = length / 2.0 + turn * self.moved.0;
        let crosses = frame.y0 < width / 2.0 && frame.y1 > -width / 2.0;
        let half = wide / 2.0 + clear;
        Placed {
            caption: self,
            origin: (from.0 + middle * along.0, from.1 + middle * along.1),
            reading: (turn * along.0, turn * along.1),
            frame,
            gap: (!on_top && crosses).then_some((middle - half, middle + half)),
        }
    }

    /// How far over a line `width` wide the first baseline of a caption on top of it is.
    fn over_a_line(&self, width: f64) -> f64 {
        width / 2.0 + CLEAR * self.size_of_last + self.under()
    }

    /// How far over a line the first baseline of a caption about it is: the capitals of
    /// a single one are half above the line and half below.
    fn about_a_line(&self) -> f64 {
        (self.under() - CAPITAL * self.size) / 2.0
    }

    /// Where the caption is on a side of a path `width` wide, which `points` go along
    /// from its start to its end: on top of the middle of it, over as much of a curved
    /// one as is under the words.
    pub(super) fn over(&self, points: &[Point], width: f64) -> Placed<'_, 'd> {
        let from = points.first().copied().unwrap_or_default();
        let to = points.last().copied().unwrap_or_default();
        // One that ends where it starts reads as one that goes to the right.
        let along = unit(to.0 - from.0, to.1 - from.1).unwrap_or((1.0, 0.0));
        let turn = if reads_back(along) { -1.0 } else { 1.0 };
        let reading = (turn * along.0, turn * along.1);
        let origin = ((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0);

        let (wide, clear) = (self.width(), CLEAR * self.size);
        let seen = points.iter().map(|(x, y)| {
            let (dx, dy) = (x - origin.0, y - origin.1);
            (
                dx * reading.0 + dy * reading.1,
                dy * reading.0 - dx * reading.1,
            )
        });
        let lift = height_within(wide / 2.0 + clear, seen);
        Placed {
            caption: self,
            origin,
            reading,
            frame: self.frame(wide, self.over_a_line(width) + lift),
            gap: None,
        }
    }

    /// Where the caption is about `middle`, level and centred on it.
    pub(super) fn about(&self, middle: Point) -> Placed<'_, 'd> {
        Placed {
            caption: self,
            origin: middle,
            reading: (1.0, 0.0),
            frame: self.frame(self.width(), self.about_a_line()),
            gap: None,
        }
    }
}

/// Whether what reads along a line drawn in the direction `along` reads the other way: it
/// reads from left to right, and up a line that is upright.
fn reads_back(along: Point) -> bool {
    if along.0.abs() < UPRIGHT {
        along.1 < 0.0
    } else {
        along.0 < 0.0
    }
}

/// How high the straight lines from each of `points` to the next go, no further than
/// `half` across from where the axes meet, and no lower than there.
fn height_within(half: f64, points: impl Iterator<Item = Point>) -> f64 {
    let (mut highest, mut before) = (0.0f64, None);
    for to in points {
        let from: Point = before.replace(to).unwrap_or(to);
        let across = to.0 - from.0;
        // From where to where of the way it is above the words.
        let (start, end) = if across == 0.0 {
            (0.0, if to.0.abs() > half { -1.0 } else { 1.0 })
        } else {
            let (one, other) = ((-half - from.0) / across, (half - from.0) / across);
            (one.min(other).max(0.0), one.max(other).min(1.0))
        };
        if start <= end {
            let at = |part: f64| from.1 + part * (to.1 - from.1);
            highest = highest.max(at(start)).max(at(end));
        }
    }
    highest
}

/// Whether the `/IT` of `annotation` makes it a dimension that shows what it measures
/// though no entry asks for a caption, as a line's `/Cap` does: a polygon's or a
/// polyline's own (Table 178).
pub(super) fn is_dimension(doc: &dyn Resolve, annotation: &Dict) -> bool {
    let name = |key| name_of(doc, annotation, key).ok().flatten();
    let (subtype, intent) = (name(b"Subtype"), name(b"IT"));
    matches!(
        (subtype.as_deref(), intent.as_deref()),
        (Some(b"PolyLine"), Some(b"PolyLineDimension"))
            | (Some(b"Polygon"), Some(b"PolygonDimension"))
    )
}

impl Placed<'_, '_> {
    /// The corners of the box its lines are written in.
    pub(super) fn corners(&self) -> [Point; 4] {
        let (cos, sin) = self.reading;
        let Rect { x0, y0, x1, y1 } = self.frame;
        [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| {
            (
                self.origin.0 + x * cos - y * sin,
                self.origin.1 + x * sin + y * cos,
            )
        })
    }

    /// Writes the caption, turned with its line.
    ///
    /// `None` where some of it is joined into a glyph that no font of its text's draws.
    pub(super) fn write(&self, doc: &dyn Resolve, look: &mut Look) -> Option<()> {
        let caption = self.caption;
        let (cos, sin) = self.reading;
        let corners = self.corners();
        look.lettered.extend(corners);
        let (face, color, lines) = match &caption.words {
            Words::Plain { face, color, lines } => (face, *color, lines),
            Words::Rich(laid) => {
                let [(x, y), ..] = corners;
                let matrix = [cos, sin, -sin, cos, x, y];
                let set = laid.drawn(doc, None, matrix, None, &mut look.objects);
                set.ok()?.write_over(look);
                return Some(());
            }
        };
        let out = &mut look.out;
        out.extend_from_slice(b"q\n");
        op(
            out,
            &[cos, sin, -sin, cos, self.origin.0, self.origin.1],
            b"cm",
        );
        let setting = Setting {
            face,
            size: caption.size,
            color,
            quadding: Quadding::Centred,
        };
        setting.write(out, self.frame, |each| {
            let lines = lines.iter();
            for line in lines.filter_map(|line| face.line(line, caption.size)) {
                if !each(&line) {
                    break;
                }
            }
        });
        out.extend_from_slice(b"Q\n");
        face.finish(look)
    }
}

#[cfg(test)]
mod tests {
    use super::super::extent;
    use super::super::tests::{content_of, helvetica_form, parsed};

    /// A line's look, its dictionary holding `entries`.
    fn line(entries: &str) -> Option<String> {
        content_of(
            &helvetica_form(),
            &format!("<< /Subtype /Line /Rect [0 0 120 60] {entries} >>"),
        )
    }

    /// The caption `text` as it is written: its size's own numbers, where its frame
    /// is and how far back and up in it its first line starts.
    fn written(place: &str, ink: &str, size: &str, leading: &str, text: &str) -> String {
        format!("q\n{place} cm\nBT\n/Helv {size} Tf\n{ink} rg\n{leading} TL\n{text}ET\nQ\n")
    }

    /// In the line, centred on it: `ONE` is 2.167 em wide by Helvetica's own metrics
    /// (778 + 722 + 667), and the line stops a quarter of an em either side of it.
    #[test]
    fn a_caption_stands_in_its_line() {
        // Half of 2.167 × 9, and a quarter of nine on from it.
        let (half, clear) = (9.7515, 12.0015);
        let caption = |place: &str| {
            written(
                place,
                "1 0 0",
                "9",
                "10.35",
                &format!("1 0 0 1 {} -3.24 Tm\n(ONE) Tj\n", -half),
            )
        };
        let pieces = |a: &str, b: &str, c: &str, d: &str| {
            format!("1 0 0 RG\n1 w\n{a} m\n{b} l\n{c} m\n{d} l\nS\n")
        };
        let captioned = |l: &str| line(&format!("/L [{l}] /C [1 0 0] /Cap true /Contents (ONE)"));
        let (before, after) = (60.0 - clear, 60.0 + clear);
        assert_eq!(
            captioned("10 30 110 30"),
            Some(
                pieces(
                    "10 30",
                    &format!("{before} 30"),
                    &format!("{after} 30"),
                    "110 30"
                ) + &caption("1 0 0 1 60 30")
            )
        );
        // It reads the same way along one drawn the other way.
        assert_eq!(
            captioned("110 30 10 30"),
            Some(
                pieces(
                    "110 30",
                    &format!("{after} 30"),
                    &format!("{before} 30"),
                    "10 30"
                ) + &caption("1 0 0 1 60 30")
            )
        );
        // Up a line that is upright, whichever end it was started at.
        let upright = captioned("60 5 60 55").expect("a line");
        assert!(upright.ends_with(&caption("0 1 -1 0 60 30")), "{upright}");
        let down = captioned("60 55 60 5").expect("a line");
        assert!(down.ends_with(&caption("0 1 -1 0 60 30")), "{down}");
    }

    /// On top of the line, where that is asked for and where there is no room in it:
    /// for its own width, the space at its sides and the line's endings.
    #[test]
    fn a_caption_with_no_room_is_on_top() {
        let whole = "10 30 m\n110 30 l\nS\n";
        let on_top = |entries: &str| {
            let content = line(&format!(
                "/L [10 30 110 30] /Cap true {entries} /BS << /W 2 >>"
            ))
            .expect("a line");
            // One unit of line, and a quarter of the size, under the baseline.
            assert_eq!(
                content.contains(whole),
                content.contains(" 3.25 Tm\n"),
                "{content}"
            );
            content.contains(whole)
        };
        assert!(!on_top("/Contents (ONE)"));
        assert!(on_top("/Contents (ONE) /CP /Top"));
        assert!(!on_top("/Contents (ONE) /CP /Inline"));
        // Ten figures are 5.56 em, which is 50.04 of the line's hundred and with
        // its sides 54.54; two arrowheads take twelve each and leave 76.
        let ten = "/Contents (0123456789)";
        assert!(!on_top(ten));
        assert!(!on_top(&format!("{ten} /LE [/ClosedArrow /OpenArrow]")));
        // Fifteen are 75.06 and 79.56.
        let fifteen = "/Contents (012345678901234)";
        assert!(!on_top(fifteen));
        assert!(!on_top(&format!("{fifteen} /LE [/Butt /RClosedArrow]")));
        assert!(!on_top(&format!("{fifteen} /LE [/Square /Circle]")));
        assert!(on_top(&format!("{fifteen} /LE [/ClosedArrow /OpenArrow]")));
        assert!(on_top("/Contents (01234567890123456789)"));
    }

    /// `/CO` moves it to the right and up as it reads, and the line is whole again
    /// where it is not in the way.
    #[test]
    fn a_caption_is_moved_by_its_offset() {
        let moved = |l: &str, by: &str| {
            line(&format!("/L [{l}] /Cap true /Contents (ONE) /CO [{by}]")).expect("a line")
        };
        let (right, left) = ("10 30 110 30", "110 30 10 30");
        let along = moved(right, "20 1");
        assert!(along.contains("10 30 m\n67.9985 30 l\n92.0015 30 m\n110 30 l\nS\n"));
        assert!(along.contains("1 0 0 1 80 30 cm\n"));
        assert!(along.contains("1 0 0 1 -9.7515 -2.24 Tm\n"));
        let back = moved(left, "20 1");
        assert!(back.contains("110 30 m\n92.0015 30 l\n67.9985 30 m\n10 30 l\nS\n"));
        assert!(back.contains("1 0 0 1 80 30 cm\n"));
        // Past an end the line has one piece, and past it altogether it is whole;
        // and so it is with the caption off to one side.
        assert!(moved(right, "45 0").contains("10 30 m\n92.9985 30 l\nS\n"));
        assert!(moved(right, "-45 0").contains("27.0015 30 m\n110 30 l\nS\n"));
        for whole in ["70 0", "-70 0", "0 12", "0 -12"] {
            assert!(
                moved(right, whole).contains("10 30 m\n110 30 l\nS\n"),
                "{whole}"
            );
        }
    }

    /// A line for each of the text's own, one centred over the next and all of them
    /// on the line's middle, or the last on top of it; blank ones at the head and
    /// the foot are none.
    #[test]
    fn a_captions_lines_are_stacked() {
        let content = line(
            "/L [10 30 110 30] /Cap true /Contents (\\n ONE \\rONE ONE\\n\\n) \
             /DA (/Helv 10 Tf 0 0 1 rg)",
        )
        .expect("a line");
        // Two baselines eleven and a half apart whose capitals' middle is at zero,
        // and the shorter line half of a space and a word in from the longer.
        let caption = written(
            "1 0 0 1 60 30",
            "0 0 1",
            "10",
            "11.5",
            "1 0 0 1 -10.835 2.15 Tm\n(ONE) Tj\n-12.225 0 Td\nT*\n(ONE ONE) Tj\n",
        );
        assert!(content.ends_with(&caption), "{content}");
        // The gap is the longer line's.
        assert!(
            content.contains("10 30 m\n34.44 30 l\n85.56 30 m\n110 30 l\n"),
            "{content}"
        );
        let top = line("/L [10 30 110 30] /Cap true /CP /Top /Contents (ONE\\nONE)");
        assert!(top.is_some_and(|c| c.contains("1 0 0 1 -9.7515 13.1 Tm\n")));
    }

    /// Its ink is its `/DA`'s, or the line's; with neither there is none, and with
    /// one it is drawn on a line that is not.
    #[test]
    fn a_caption_has_an_ink_of_its_own_or_its_lines() {
        let entries = "/L [10 30 110 30] /Cap true /Contents (ONE)";
        let ink = |more: &str| {
            line(&format!("{entries} {more}"))
                .map(|c| (c.contains("(ONE) Tj"), c.contains(" l\nS\n")))
        };
        assert_eq!(ink(""), Some((true, true)));
        assert_eq!(ink("/BS << /W 0 >>"), Some((true, false)));
        assert_eq!(ink("/C []"), None);
        assert_eq!(ink("/C [] /DA (/Helv 0 Tf 1 0 0 rg)"), Some((true, false)));
        assert!(line(&format!("{entries} /C [0 0 1]")).is_some_and(|c| c.contains("0 0 1 rg")));
    }

    /// No caption where there is nothing to show; and one that is not what Table 175
    /// says declines the line, where the caption is asked for.
    #[test]
    fn a_caption_is_read_where_it_is_asked_for() {
        let plain = line("/L [10 30 110 30]").expect("a line");
        for none in [
            "/Contents (ONE)",
            "/Cap false /Contents (ONE)",
            "/Cap false /Contents (ONE) /CP /Middle /CO [1]",
            "/Cap true",
            "/Cap true /Contents ( \\n )",
            // A character the face has none for, and a font the form has not as one
            // this writes in.
            "/Cap true /Contents <FEFF0100>",
        ] {
            assert_eq!(
                line(&format!("/L [10 30 110 30] {none}")).as_ref(),
                Some(&plain),
                "{none}"
            );
        }
        for malformed in [
            "/Cap 1",
            "/Cap true /CP /Middle",
            "/Cap true /CO [1]",
            "/Cap true /CP (Top)",
        ] {
            assert_eq!(
                line(&format!("/L [10 30 110 30] /Contents (ONE) {malformed}")),
                None
            );
        }
    }

    /// A polyline's or a polygon's look, by its subtype and its other entries.
    fn path(subtype: &str, entries: &str) -> Option<String> {
        content_of(
            &helvetica_form(),
            &format!("<< /Subtype /{subtype} /Rect [0 0 120 120] {entries} >>"),
        )
    }

    /// Where a dimension's caption `ONE` stands and how far over that its baseline is,
    /// its size being nine units: what is written before it is what it is without one.
    fn stands(subtype: &str, entries: &str) -> (String, f64) {
        let dimension = format!("{entries} /IT /{subtype}Dimension");
        let content = path(subtype, &format!("{dimension} /Contents (ONE)")).expect(entries);
        let plain = path(subtype, &dimension).expect(entries);
        let caption = content
            .strip_prefix(&plain)
            .expect("it is over the outline");
        let caption = caption.strip_prefix("q\n").expect(caption);
        let (place, rest) = caption.split_once(" cm\nBT\n/Helv 9 Tf\n").expect(caption);
        let (_, rest) = rest.split_once("1 0 0 1 -9.7515 ").expect(caption);
        let (over, rest) = rest.split_once(" Tm\n").expect(caption);
        assert_eq!(rest, "(ONE) Tj\nET\nQ\n");
        (place.to_owned(), over.parse().expect(caption))
    }

    /// A polyline that is a dimension has its caption on top of its longest side, the
    /// first of those as long, reading as a line's does; over as much of a curve as is
    /// under the words.
    #[test]
    fn a_polyline_that_is_a_dimension_shows_what_it_says() {
        // Half of the line, a quarter of nine, and what of the side is over its ends.
        let over = |more: f64| 0.5 + 2.25 + more;
        for (side, place, up) in [
            ("/Vertices [10 10 10 30 110 30]", "1 0 0 1 60 30", over(0.0)),
            ("/Vertices [110 30 10 30 10 10]", "1 0 0 1 60 30", over(0.0)),
            (
                "/Vertices [10 10 10 50 50 50 50 10]",
                "0 1 -1 0 10 30",
                over(0.0),
            ),
            ("/Vertices [20 90 20 10]", "0 1 -1 0 20 50", over(0.0)),
            (
                "/Vertices [10 10 70 90]",
                "0.6 0.8 -0.8 0.6 40 50",
                over(0.0),
            ),
            // A curve is three quarters as high as its control points half way along, and
            // one under the line that joins its ends is not over it.
            (
                "/Path [[10 10] [10 50 110 50 110 10]]",
                "1 0 0 1 60 10",
                over(30.0),
            ),
            (
                "/Path [[110 10] [110 50 10 50 10 10]]",
                "1 0 0 1 60 10",
                over(30.0),
            ),
            (
                "/Path [[10 90] [10 50 110 50 110 90]]",
                "1 0 0 1 60 90",
                over(0.0),
            ),
            // Round to where it starts, it is over the point.
            (
                "/Path [[50 50] [10 50 90 50 50 50]]",
                "1 0 0 1 50 50",
                over(0.0),
            ),
        ] {
            assert_eq!(stands("PolyLine", side), (place.to_owned(), up), "{side}");
        }
    }

    /// Only what of a curve is under the words lifts them.
    #[test]
    fn words_stand_over_what_is_under_them() {
        let hill = [
            (-20.0, 0.0),
            (-10.0, 8.0),
            (0.0, 3.0),
            (10.0, -5.0),
            (20.0, 9.0),
        ];
        let within = |half: f64| super::height_within(half, hill.into_iter());
        assert_eq!(within(0.0), 3.0);
        assert_eq!(within(5.0), 5.5);
        assert_eq!(within(10.0), 8.0);
        assert_eq!(within(20.0), 9.0);
        assert_eq!(within(30.0), 9.0);
        // Upright, there or past the words; and nothing is no height.
        let wall = |x: f64| super::height_within(5.0, [(x, 0.0), (x, 7.0)].into_iter());
        assert_eq!([wall(5.0), wall(-6.0)], [7.0, 0.0]);
        assert_eq!(super::height_within(5.0, std::iter::empty()), 0.0);
        assert_eq!(
            super::height_within(5.0, [(-9.0, -1.0), (9.0, -1.0)].into_iter()),
            0.0
        );
    }

    /// A polygon that is a dimension has its caption level in the middle of the widest
    /// part of it, on the level of its centre of area.
    #[test]
    fn a_polygon_that_is_a_dimension_shows_what_it_says() {
        for (outline, place) in [
            ("/Vertices [10 10 110 10 110 50 10 50]", "60 30"),
            // A third of the way up a triangle.
            ("/Vertices [10 10 100 10 10 100]", "40 40"),
            ("/Vertices [10 100 100 10 10 10]", "40 40"),
            // Two arms on a foot, 6000 less 1200 of area whose moments are 180000 less
            // 48000, and the right one the wider.
            (
                "/Vertices [0 0 100 0 100 60 60 60 60 20 30 20 30 60 0 60]",
                "80 27.5",
            ),
            // One that crosses itself, and has gone as far round one way as the other.
            ("/Vertices [0 0 40 40 40 0 0 40]", "10 20"),
            // Twice round the same, and flat.
            (
                "/Vertices [10 10 110 10 110 50 10 50 10 10 110 10 110 50 10 50]",
                "60 30",
            ),
            ("/Vertices [10 20 90 20]", "50 20"),
            // The outline is a cloud's, and the words are where they are without it.
            (
                "/Vertices [30 30 90 30 90 90 30 90] /BE << /S /C /I 1 >>",
                "60 60",
            ),
            // Under a curve whose points are 70 over its foot, the centre is 9 / 28 of
            // that over it, or a little lower under the lines that stand for the curve.
            ("/Path [[20 20] [20 90 80 90 80 20]]", "50 42.4853"),
        ] {
            let place = format!("1 0 0 1 {place}");
            assert_eq!(stands("Polygon", outline), (place, -3.24), "{outline}");
        }
    }

    /// Its ink is its `/DA`'s, or the outline's, or the one that shows on its interior.
    #[test]
    fn a_dimension_has_an_ink_that_shows() {
        let ink = |subtype: &str, more: &str| {
            let entries = format!(
                "/Vertices [10 10 110 10 110 50] /IT /{subtype}Dimension /Contents (ONE) {more}"
            );
            let content = path(subtype, &entries)?;
            let (outline, caption) = content.split_once("q\n")?;
            let (_, ink) = caption.split_once("Tf\n")?;
            let (ink, _) = ink.split_once(" rg\n")?;
            Some((
                ink.to_owned(),
                outline.ends_with("S\n") || outline.ends_with("B\n"),
            ))
        };
        let drawn = |ink: &str| Some((ink.to_owned(), true));
        for subtype in ["Polygon", "PolyLine"] {
            assert_eq!(ink(subtype, ""), drawn("0 0 0"));
            assert_eq!(ink(subtype, "/C [0 0 1]"), drawn("0 0 1"));
            let its_own = "/DA (/Helv 9 Tf 0 1 0 rg)";
            assert_eq!(
                ink(subtype, &format!("/C [0 0 1] {its_own}")),
                drawn("0 1 0")
            );
            // By itself where there is no outline, and none without either.
            assert_eq!(
                ink(subtype, &format!("/C [] {its_own}")),
                Some(("0 1 0".to_owned(), false))
            );
            assert_eq!(ink(subtype, "/C []"), None);
        }
        assert_eq!(ink("Polygon", "/C [0 0 1] /IC [1 0 0]"), drawn("1 1 1"));
        assert_eq!(ink("Polygon", "/C [0 0 1] /IC [1 1 0]"), drawn("0 0 0"));
        // What is inside the endings of a polyline is no ground of its caption's.
        assert_eq!(ink("PolyLine", "/C [0 0 1] /IC [1 0 0]"), drawn("0 0 1"));
    }

    /// No caption where the intent is another, or is none, and where there is nothing to
    /// show; and one whose words are no text declines the shape.
    #[test]
    fn only_a_dimension_shows_what_it_says() {
        let points = "/Vertices [10 10 110 10 110 50]";
        for subtype in ["Polygon", "PolyLine"] {
            let plain = path(subtype, points);
            assert!(plain.is_some());
            for none in [
                "/Contents (ONE)",
                "/Contents (ONE) /IT /PolygonCloud",
                "/Contents (ONE) /IT /LineDimension",
                "/Contents (ONE) /IT (PolygonDimension)",
                "/Contents 7",
                &format!("/IT /{subtype}Dimension"),
                &format!("/IT /{subtype}Dimension /Contents ( )"),
                &format!("/IT /{subtype}Dimension /Contents <FEFF0100>"),
            ] {
                assert_eq!(path(subtype, &format!("{points} {none}")), plain, "{none}");
            }
            let malformed = format!("{points} /IT /{subtype}Dimension /Contents 7");
            assert_eq!(path(subtype, &malformed), None);
        }
        let other = "/Contents (ONE) /IT /PolyLineDimension";
        assert_eq!(
            path("Polygon", &format!("{points} {other}")),
            path("Polygon", points)
        );
    }

    /// The rectangle of one holds its caption: over the longest side, and either side of
    /// a shape that is narrower than its words, in a cloud too.
    #[test]
    fn a_dimensions_rectangle_holds_its_caption() {
        let extent = |subtype: &str, entries: &str| {
            let entries = format!(
                "<< /Subtype /{subtype} /IT /{subtype}Dimension /Contents (0123456789) {entries} >>"
            );
            let doc = helvetica_form();
            let annotation = parsed(&doc, &entries);
            let around = extent(&doc, &annotation).expect("it has one");
            [around.x0, around.y0, around.x1, around.y1]
        };
        let near = |found: [f64; 4], wanted: [f64; 4]| {
            for (found, wanted) in found.iter().zip(wanted) {
                assert!((found - wanted).abs() < 1e-3, "{found} is not {wanted}");
            }
        };
        // 2.75 over the line, and 0.85 of nine over that.
        near(
            extent("PolyLine", "/Vertices [0 0 100 0]"),
            [0.0, -0.5, 100.0, 10.4],
        );
        // Ten figures are 5.56 em, half of them to each side of the middle, and stand
        // from a quarter of nine under their baseline.
        let square = "/Vertices [40 40 50 40 50 50 40 50]";
        near(
            extent("Polygon", square),
            [45.0 - 25.02, 39.5, 45.0 + 25.02, 50.5],
        );
        let cloudy = extent("Polygon", &format!("{square} /BE << /S /C /I 1 >>"));
        near([cloudy[0], 0.0, cloudy[2], 0.0], [19.98, 0.0, 70.02, 0.0]);
        assert!(cloudy[1] < 39.0 && cloudy[3] > 51.0, "{cloudy:?}");
    }
}
