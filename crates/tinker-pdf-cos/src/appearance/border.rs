//! The border of a box (12.5.4 Tables 164 and 166): its width, its dash, its
//! corners and its style, the styles the tables name and do not draw by the
//! design `docs/design/annotation-looks.md` states.

use crate::object::Dict;
use crate::pages::Rect;
use crate::resolve::Resolve;

use super::entries::{border_width, corner_radii, dash_of, style_name, Malformed};
use super::field::FieldBorderStyle;
use super::paint::{arc, inset, inset_by, op, rounded, Point, ROOT_HALF};

/// Table 166's `/S`, a dashed line being a solid one that has a dash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Style {
    Line,
    /// `B`: "a simulated embossed rectangle that appears to be raised above the
    /// surface of the page".
    Beveled,
    /// `I`: "a simulated engraved rectangle that appears to be recessed below" it.
    Inset,
    /// `U`: "a single line along the bottom of the annotation rectangle".
    Underline,
}

/// A box's border, read.
pub(super) struct Border {
    pub(super) width: f64,
    pub(super) dash: Option<Vec<f64>>,
    /// The horizontal and the vertical radius of the corners.
    radii: (f64, f64),
    style: Style,
}

impl Border {
    /// The border `/BS` gives, or the older `/Border`, a solid line one unit wide
    /// with neither.
    pub(super) fn of(doc: &dyn Resolve, annotation: &Dict) -> Result<Self, Malformed> {
        Ok(Self {
            width: border_width(doc, annotation)?,
            dash: dash_of(doc, annotation)?,
            radii: corner_radii(doc, annotation)?,
            style: match style_name(doc, annotation)?.as_deref() {
                Some(b"B") => Style::Beveled,
                Some(b"I") => Style::Inset,
                Some(b"U") => Style::Underline,
                _ => Style::Line,
            },
        })
    }

    /// No border.
    pub(super) fn none() -> Self {
        Self {
            width: 0.0,
            dash: None,
            radii: (0.0, 0.0),
            style: Style::Line,
        }
    }

    /// As [`Border::of`], and a solid line one unit wide where what they say is
    /// not what their tables have it be.
    pub(super) fn or_a_line(doc: &dyn Resolve, annotation: &Dict) -> Self {
        Self::of(doc, annotation).unwrap_or(Self {
            width: 1.0,
            ..Self::none()
        })
    }

    /// Its style, as a field's widget is said to have one.
    pub(super) fn field_style(&self) -> FieldBorderStyle {
        match (self.style, &self.dash) {
            (Style::Line, None) => FieldBorderStyle::Solid,
            (Style::Line, Some(dash)) => FieldBorderStyle::Dashed(dash.clone()),
            (Style::Beveled, _) => FieldBorderStyle::Beveled,
            (Style::Inset, _) => FieldBorderStyle::Inset,
            (Style::Underline, _) => FieldBorderStyle::Underline,
        }
    }

    /// The border `/BS` or `/Border` gives, and no line with neither.
    pub(super) fn stated(doc: &dyn Resolve, annotation: &Dict) -> Result<Self, Malformed> {
        let is_absent = |key: &[u8]| doc.resolve_key(annotation, doc.intern(key)).is_null();
        let border = Self::of(doc, annotation)?;
        Ok(if is_absent(b"BS") && is_absent(b"Border") {
            Self {
                width: 0.0,
                ..border
            }
        } else {
            border
        })
    }

    /// The border as a cloud has it, which honours the width and the dash
    /// (Table 167) and has no corners to round and no band.
    pub(super) fn of_a_cloud(self) -> Self {
        Self {
            radii: (0.0, 0.0),
            style: Style::Line,
            ..self
        }
    }

    /// Whether there is a line at the foot and none round the box.
    pub(super) fn is_underline(&self) -> bool {
        self.style == Style::Underline && self.width > 0.0
    }

    /// How far in from the box's edges the border goes: its width, and the band
    /// inside it that a beveled or an inset one has.
    pub(super) fn depth(&self) -> f64 {
        match self.style {
            Style::Beveled | Style::Inset => 2.0 * self.width,
            Style::Line | Style::Underline => self.width,
        }
    }

    /// The box inside a border along `around`, `by` in from it, with its corners
    /// on the arcs of rounded ones.
    pub(super) fn inside(&self, around: Rect, by: f64) -> Rect {
        let depth = self.depth() + by;
        let half = |from: f64, to: f64| (to - from) / 2.0;
        let clear = |radius: f64, most: f64| radius.min(most) * (1.0 - ROOT_HALF);
        let round = if self.radii.0 > 0.0 && self.radii.1 > 0.0 {
            (
                clear(self.radii.0, half(around.x0, around.x1)),
                clear(self.radii.1, half(around.y0, around.y1)),
            )
        } else {
            (0.0, 0.0)
        };
        inset_by(around, (depth + round.0, depth + round.1))
    }

    /// Writes the path of the box the border's own line is centred on, half its
    /// width inside `around`.
    pub(super) fn path(&self, out: &mut Vec<u8>, around: Rect) {
        rounded(out, inset(around, self.width / 2.0), self.radii);
    }

    /// Writes the path of what a ground fills under the border: all of `around`,
    /// or as far as the line goes round its corners.
    pub(super) fn ground(&self, out: &mut Vec<u8>, around: Rect) {
        let along = if self.radii.0 > 0.0 && self.radii.1 > 0.0 {
            inset(around, self.width / 2.0)
        } else {
            around
        };
        rounded(out, along, self.radii);
    }

    /// Draws the border just inside `around`, in the colour and at the width and
    /// the dash the graphics state has, over an `interior` of that colour.
    pub(super) fn draw(&self, out: &mut Vec<u8>, around: Rect, interior: Option<[f64; 3]>) {
        if self.width <= 0.0 {
            return;
        }
        if self.is_underline() {
            return self.underline(out, around);
        }
        self.path(out, around);
        out.extend_from_slice(b"S\n");
        self.emboss(out, around, interior);
    }

    /// Draws the line along the bottom of `around` that an underline is.
    pub(super) fn underline(&self, out: &mut Vec<u8>, around: Rect) {
        // A box lower than the line is wide has it along its middle.
        let y = inset(around, self.width / 2.0).y0;
        op(out, &[around.x0, y], b"m");
        op(out, &[around.x1, y], b"l");
        out.extend_from_slice(b"S\n");
    }

    /// The shades of the band above and to the left, and of the one below and to
    /// the right: the interior half way to white and half way to black, a white
    /// one's where there is none. `None` for a border that has no bands.
    fn shades(&self, interior: Option<[f64; 3]>) -> Option<([f64; 3], [f64; 3])> {
        let interior = interior.unwrap_or([1.0; 3]);
        let light = interior.map(|v| (v + 1.0) / 2.0);
        let dark = interior.map(|v| v / 2.0);
        match self.style {
            _ if self.width <= 0.0 => None,
            Style::Beveled => Some((light, dark)),
            Style::Inset => Some((dark, light)),
            Style::Line | Style::Underline => None,
        }
    }

    /// Draws the bands of a beveled or an inset box along the inside of its
    /// border, the two meeting on the diagonals of its corners.
    pub(super) fn emboss(&self, out: &mut Vec<u8>, around: Rect, interior: Option<[f64; 3]>) {
        let Some((above, below)) = self.shades(interior) else {
            return;
        };
        let (outer, inner) = (inset(around, self.width), inset(around, 2.0 * self.width));
        if outer.is_empty() {
            return;
        }
        let mut band = |shade: [f64; 3], corner: Point, inside: Point| {
            op(out, &shade, b"rg");
            op(out, &[outer.x0, outer.y0], b"m");
            op(out, &[corner.0, corner.1], b"l");
            op(out, &[outer.x1, outer.y1], b"l");
            op(out, &[inner.x1, inner.y1], b"l");
            op(out, &[inside.0, inside.1], b"l");
            op(out, &[inner.x0, inner.y0], b"l");
            out.extend_from_slice(b"h\nf\n");
        };
        band(above, (outer.x0, outer.y1), (inner.x0, inner.y1));
        band(below, (outer.x1, outer.y0), (inner.x1, inner.y0));
    }

    /// As [`Border::emboss`] for the ellipse inside `around`: the bands meet where
    /// it is at forty-five degrees.
    pub(super) fn emboss_ellipse(
        &self,
        out: &mut Vec<u8>,
        around: Rect,
        interior: Option<[f64; 3]>,
    ) {
        let Some((above, below)) = self.shades(interior) else {
            return;
        };
        // The bands are as wide as the border, and so are their lines.
        let along = inset(around, 1.5 * self.width);
        if along.is_empty() {
            return;
        }
        let centre = ((along.x0 + along.x1) / 2.0, (along.y0 + along.y1) / 2.0);
        let radii = ((along.x1 - along.x0) / 2.0, (along.y1 - along.y0) / 2.0);
        let (upper, lower) = ((ROOT_HALF, ROOT_HALF), (-ROOT_HALF, -ROOT_HALF));
        for (shade, from, to) in [(above, upper, lower), (below, lower, upper)] {
            op(out, &shade, b"RG");
            let start = (centre.0 + radii.0 * from.0, centre.1 + radii.1 * from.1);
            op(out, &[start.0, start.1], b"m");
            arc(out, centre, radii, from, to);
            out.extend_from_slice(b"S\n");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{content_of, helvetica_form};

    fn drawn(entries: &str) -> Option<String> {
        content_of(&helvetica_form(), &format!("<< {entries} >>"))
    }

    /// A beveled box is a solid one with two bands inside it, each along two of its
    /// sides, and an inset one has them the other way about.
    #[test]
    fn a_beveled_box_is_lit_from_the_upper_left() {
        let square = |entries: &str| {
            drawn(&format!(
                "/Subtype /Square /Rect [0 0 60 40] /C [1 0 0] {entries}"
            ))
            .expect("a square")
        };
        let solid = square("/IC [0.5 0.6 0.8] /BS << /W 2 >>");
        assert_eq!(solid, "0.5 0.6 0.8 rg\n1 0 0 RG\n2 w\n1 1 58 38 re\nB\n");
        let band = |shade: &str, corner: &str, inside: &str| {
            format!("{shade} rg\n2 2 m\n{corner} l\n58 38 l\n56 36 l\n{inside} l\n4 4 l\nh\nf\n")
        };
        let (upper, lower) = (("2 38", "4 36"), ("58 2", "56 4"));
        let bands = |above: &str, below: &str| {
            band(above, upper.0, upper.1) + &band(below, lower.0, lower.1)
        };
        let (light, dark) = ("0.75 0.8 0.9", "0.25 0.3 0.4");
        assert_eq!(
            square("/IC [0.5 0.6 0.8] /BS << /W 2 /S /B >>"),
            solid.clone() + &bands(light, dark)
        );
        assert_eq!(
            square("/IC [0.5 0.6 0.8] /BS << /W 2 /S /I >>"),
            solid + &bands(dark, light)
        );
        // Over nothing they are a white box's.
        assert_eq!(
            square("/BS << /W 2 /S /B >>"),
            "1 0 0 RG\n2 w\n1 1 58 38 re\nS\n".to_owned() + &bands("1 1 1", "0.5 0.5 0.5")
        );
        // A border as wide as the box has no room for them, and one of no colour
        // or no width has none.
        for none in [
            "/IC [1 0 0] /BS << /W 20 /S /B >>",
            "/IC [1 0 0] /BS << /W 0 /S /I >>",
        ] {
            assert_eq!(square(none).matches("h\nf\n").count(), 0, "{none}");
        }
        let colourless = drawn("/Subtype /Square /Rect [0 0 60 40] /IC [1 0 0] /BS << /S /B >>");
        assert_eq!(
            colourless.as_deref(),
            Some("1 0 0 rg\n0.5 0.5 59 39 re\nf\n")
        );
    }

    /// An ellipse's bands are its own line again, a width and a half further in,
    /// in two halves that meet at forty-five degrees.
    #[test]
    fn a_beveled_circle_has_two_halves() {
        let circle = |style: &str| {
            drawn(&format!(
                "/Subtype /Circle /Rect [0 0 60 40] /C [1 0 0] /IC [0.5] /BS << /W 2 /S /{style} >>"
            ))
            .expect("a circle")
        };
        let solid = circle("S");
        let (beveled, inset) = (circle("B"), circle("I"));
        let bands = |of: &str| -> Vec<String> {
            let bands = of.strip_prefix(solid.as_str()).expect("the circle first");
            bands.split_inclusive("S\n").map(str::to_owned).collect()
        };
        let (beveled, inset) = (bands(&beveled), bands(&inset));
        // Twenty-seven across and seventeen up from (30, 20), at half a root of two.
        let (upper, lower) = ("49.0919 32.0208", "10.9081 7.9792");
        assert!(beveled[0].starts_with(&format!("0.75 0.75 0.75 RG\n{upper} m\n")));
        assert!(beveled[0].ends_with(&format!(" {lower} c\nS\n")));
        assert!(beveled[1].starts_with(&format!("0.25 0.25 0.25 RG\n{lower} m\n")));
        assert!(beveled[1].ends_with(&format!(" {upper} c\nS\n")));
        assert_eq!((beveled.len(), inset.len()), (2, 2));
        let shaded = |band: &str, from: &str, to: &str| band.replace(from, to);
        assert_eq!(inset[0], shaded(&beveled[0], "0.75", "0.25"));
        assert_eq!(inset[1], shaded(&beveled[1], "0.25", "0.75"));
    }

    /// An underline is the box's foot and nothing round it, over a fill that goes
    /// to the box's edges.
    #[test]
    fn an_underline_is_a_line_at_the_foot() {
        let line = "0 1.5 m\n60 1.5 l\nS\n";
        assert_eq!(
            drawn("/Subtype /Square /Rect [0 0 60 40] /C [1 0 0] /BS << /W 3 /S /U >>"),
            Some(format!("1 0 0 RG\n3 w\n{line}"))
        );
        assert_eq!(
            drawn("/Subtype /Square /Rect [0 0 60 40] /C [1 0 0] /IC [0] /BS << /W 3 /S /U >>"),
            Some(format!("0 0 0 rg\n1 0 0 RG\n3 w\n0 0 60 40 re\nf\n{line}"))
        );
        let circle =
            drawn("/Subtype /Circle /Rect [0 0 60 40] /C [1 0 0] /IC [0] /BS << /W 3 /S /U >>")
                .expect("a circle");
        assert!(circle.starts_with("0 0 0 rg\n1 0 0 RG\n3 w\n0 20 m\n"));
        assert!(circle.ends_with(&format!("h\nf\n{line}")));
        // A box that is lower than the line is wide has it along its middle.
        assert_eq!(
            drawn("/Subtype /Square /Rect [0 0 60 4] /C [1 0 0] /BS << /W 9 /S /U >>").as_deref(),
            Some("1 0 0 RG\n9 w\n0 2 m\n60 2 l\nS\n")
        );
    }

    /// `/Border`'s first two numbers round a box's corners by quarters of an
    /// ellipse, none more than half of a side.
    #[test]
    fn a_borders_corners_are_rounded_by_its_radii() {
        let square = |entries: &str| {
            drawn(&format!(
                "/Subtype /Square /Rect [0 0 62 42] /C [1 0 0] {entries}"
            ))
        };
        let round = square("/Border [10 5 2]").expect("a square");
        assert!(round
            .starts_with("1 0 0 RG\n2 w\n11 1 m\n51 1 l\n56.5228 1 61 3.2386 61 6 c\n61 36 l\n"));
        assert!(round.ends_with("1 6 l\n1 3.2386 5.4772 1 11 1 c\nh\nS\n"));
        // Half of sixty and half of forty are the most they are.
        let most = square("/Border [900 900 2]").expect("a square");
        assert!(most.starts_with("1 0 0 RG\n2 w\n31 1 m\n31 1 l\n"));
        let dashed = square("/Border [10 5 2 [4 2]]").expect("a square");
        assert!(dashed.starts_with("1 0 0 RG\n2 w\n[4 2] 0 d\n11 1 m\n"));
        // Square corners: a radius that is none, and a /BS, which has none and is
        // read instead.
        let plain = Some("1 0 0 RG\n2 w\n1 1 60 40 re\nS\n");
        for entries in [
            "/Border [0 5 2]",
            "/Border [5 0 2]",
            "/Border [-5 -5 2]",
            "/Border [10 5 9] /BS << /W 2 >>",
            "/Border [10 5 2] /BS << /S /S >>",
        ] {
            assert_eq!(square(entries).as_deref(), plain, "{entries}");
        }
        for malformed in [
            "/Border [10 5]",
            "/Border [(x) 5 2]",
            "/Border [10 5 2 [4] 1]",
            "/Border << >>",
        ] {
            assert_eq!(square(malformed), None, "{malformed}");
        }
        // A circle has no corners.
        let circle = |border: &str| {
            drawn(&format!(
                "/Subtype /Circle /Rect [0 0 62 42] /C [1 0 0] /Border {border}"
            ))
        };
        assert_eq!(circle("[10 5 2]"), circle("[0 0 2]"));
    }

    /// A border of no width is none (Table 166), so an unfilled shape with one
    /// has nothing to show.
    #[test]
    fn a_border_of_no_width_is_not_drawn() {
        for shape in ["Square", "Circle"] {
            for border in ["/BS << /W 0 >>", "/Border [0 0 0]", "/BS << /W 0 /S /U >>"] {
                let entries = format!("/Subtype /{shape} /Rect [0 0 60 40] /C [1 0 0] {border}");
                assert_eq!(drawn(&entries), None, "{entries}");
                let filled = drawn(&format!("{entries} /IC [0]")).expect("its fill");
                assert!(
                    !filled.contains("S\n") && !filled.contains("B\n"),
                    "{filled}"
                );
            }
        }
    }

    /// The styles are a box's: what is drawn along its points takes only the
    /// width and the dash their tables read.
    #[test]
    fn a_line_has_no_style_but_its_dash() {
        for shape in [
            "/Subtype /Line /L [10 10 50 30]",
            "/Subtype /Polygon /Vertices [10 10 50 10 50 30]",
            "/Subtype /PolyLine /Vertices [10 10 50 10 50 30]",
            "/Subtype /Ink /InkList [[10 10 50 10 50 30]]",
        ] {
            let shown = |border: &str| drawn(&format!("{shape} /Rect [0 0 60 40] {border}"));
            let solid = shown("/BS << /W 3 >>");
            assert!(solid.is_some());
            for style in ["B", "I", "U"] {
                let styled = shown(&format!("/BS << /W 3 /S /{style} >>"));
                assert_eq!(styled, solid, "{shape} {style}");
            }
            assert_eq!(shown("/Border [9 9 3]"), solid, "{shape} has no corners");
            assert!(shown("/BS << /W 3 /S /D >>").is_some_and(|c| c.contains("[3] 0 d\n")));
        }
    }

    /// The text of a text box is two units in from its border: from its band, and
    /// from the corners of a rounded one.
    #[test]
    fn a_text_box_keeps_its_text_inside_its_border() {
        let clip = |border: &str| {
            let content = drawn(&format!(
                "/Subtype /FreeText /Rect [0 0 100 60] /DA (/Helv 10 Tf 0 g) /Contents (Text) \
                 /C [1 1 0] {border}"
            ))
            .expect("a text box");
            let clip = content
                .lines()
                .find(|line| line.ends_with(" re") && content.contains(&format!("{line}\nW n\n")))
                .expect("its clip")
                .to_owned();
            (clip, content)
        };
        for (border, want) in [
            ("/BS << /W 3 >>", "5 5 90 50 re"),
            ("/BS << /W 3 /S /U >>", "5 5 90 50 re"),
            ("/BS << /W 3 /S /B >>", "8 8 84 44 re"),
            ("/BS << /W 3 /S /I >>", "8 8 84 44 re"),
            // At forty-five degrees a rounded corner is 0.2929 of its radii in
            // from where a square one would be.
            ("/Border [10 20 3]", "7.9289 10.8579 84.1421 38.2843 re"),
            // A cloud has no band and no corners.
            (
                "/BS << /W 3 /S /B >> /RD [9 9 9 9] /BE << /S /C /I 1 >>",
                "14 14 72 32 re",
            ),
        ] {
            assert_eq!(clip(border).0, want, "{border}");
        }
        // The ground goes to the edges of a box, and round the corners of a
        // rounded one.
        assert!(clip("/BS << /W 3 >>")
            .1
            .starts_with("1 1 0 rg\n0 0 100 60 re\nf\n"));
        assert!(clip("/BS << /W 3 /S /U >>")
            .1
            .contains("3 w\n0 1.5 m\n100 1.5 l\nS\n"));
        assert!(clip("/Border [10 20 3]")
            .1
            .starts_with("1 1 0 rg\n11.5 1.5 m\n"));
    }
}
