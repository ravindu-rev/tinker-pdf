//! A line's caption (12.5.6.7 Table 175), by the design
//! `docs/design/annotation-looks.md` states.

use crate::object::Dict;
use crate::pages::Rect;
use crate::resolve::Resolve;

use super::entries::{flag_in, name_of, numbers_of, text_in, Entry, Malformed};
use super::paint::{op, Point};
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
    face: Typeface<'d>,
    size: f64,
    color: [f64; 3],
    /// Its lines, each centred over the one below.
    lines: Vec<Text>,
    /// `/CP /Top`.
    on_top: bool,
    /// `/CO`: how far it is moved, to the right and up as it reads.
    moved: Point,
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
    /// `None` for a line that has none: `/Cap` is absent or false, there are no
    /// words in `/Contents`, there is no colour to write them in, or its face has
    /// no character for one of them. [`Malformed`]: a `/Cap` that is not a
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
        let moved = match numbers_of(doc, annotation, b"CO")?.as_deref() {
            None => (0.0, 0.0),
            Some(&[across, up]) => (across, up),
            Some(_) => return Err(Malformed),
        };
        let text = text_in(doc, annotation, b"Contents")?.unwrap_or_default();
        let lines = block_of(&text);
        let Some(style) = style_of(doc, annotation).filter(|_| !lines.is_empty()) else {
            return Ok(None);
        };
        let lines: Option<Vec<Text>> = lines
            .into_iter()
            .map(|line| style.face.text(line))
            .collect();
        let Some(lines) = lines else {
            return Ok(None);
        };
        Ok(style.color.or(ink).map(|color| Self {
            face: style.face,
            size: if style.size > 0.0 { style.size } else { SIZE },
            color,
            lines,
            on_top,
            moved,
        }))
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
        let size = self.size;
        let wide = self
            .lines
            .iter()
            .filter_map(|line| self.face.line(line, size))
            .map(|line| line.length)
            .fold(0.0, f64::max);
        let clear = CLEAR * size;
        let on_top = self.on_top || wide + 2.0 * clear >= length - ends;
        // It reads from left to right, and up a line that is upright.
        let back = if along.0.abs() < UPRIGHT {
            along.1 < 0.0
        } else {
            along.0 < 0.0
        };
        let turn = if back { -1.0 } else { 1.0 };

        // How far the last baseline is under the first, and the first over the
        // line: the capitals of a caption in the line are centred on it.
        let under = self.lines.len().saturating_sub(1) as f64 * LEADING * size;
        let first = if on_top {
            width / 2.0 + clear + under
        } else {
            (under - CAPITAL * size) / 2.0
        } + self.moved.1;
        let frame = Rect {
            x0: -wide / 2.0,
            y0: first - under - FALL * size,
            x1: wide / 2.0,
            y1: first + RISE * size,
        };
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
}

impl Placed<'_, '_> {
    /// Writes the caption, turned with its line.
    ///
    /// `None` where some of it is joined into a glyph that no font of its text's draws.
    pub(super) fn write(&self, look: &mut Look) -> Option<()> {
        let caption = self.caption;
        let (cos, sin) = self.reading;
        let Rect { x0, y0, x1, y1 } = self.frame;
        look.lettered
            .extend([(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| {
                (
                    self.origin.0 + x * cos - y * sin,
                    self.origin.1 + x * sin + y * cos,
                )
            }));
        let out = &mut look.out;
        out.extend_from_slice(b"q\n");
        op(
            out,
            &[cos, sin, -sin, cos, self.origin.0, self.origin.1],
            b"cm",
        );
        let setting = Setting {
            face: &caption.face,
            size: caption.size,
            color: caption.color,
            quadding: Quadding::Centred,
        };
        setting.write(out, self.frame, |each| {
            let lines = caption.lines.iter();
            for line in lines.filter_map(|line| caption.face.line(line, caption.size)) {
                if !each(&line) {
                    break;
                }
            }
        });
        out.extend_from_slice(b"Q\n");
        caption.face.finish(look)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{content_of, helvetica_form};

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
}
