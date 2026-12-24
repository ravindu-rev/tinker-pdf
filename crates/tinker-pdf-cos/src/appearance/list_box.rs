//! A list box's look (12.7.4.4): the options its field has, a row each from the first that
//! is shown, those that are selected on a band. How high a row is and what colour a band
//! has are stated in `docs/design/annotation-looks.md`.

use crate::fill::{clip, colour_of, fitted, headed, quadded, FieldLine, FieldText, TextLayout};
use crate::pages::Rect;
use crate::resolve::Resolve;
use crate::write::StreamData;

use super::entries::rgb_of;
use super::field::FieldBox;
use super::paint::{boxed, op};
use super::text::{LEADING, RISE};

/// How much of the way from the colour under a row to that of its text a band is.
const BAND: f64 = 0.25;

/// The rows a list box has room for. In a font that writes columns a row is a column, and the
/// first of them is at the right.
pub(crate) struct Rows<'a> {
    text: FieldText<'a>,
    place: &'a FieldBox,
    quadding: i64,
    /// The colour the text is in, black where the `/DA` says none that is known.
    ink: [f64; 3],
}

impl<'a> Rows<'a> {
    /// The rows of `options` in `place`, set as `layout` says. A size that is left open is the
    /// largest at which the longest of all the options fits, and no more than twelve: a list
    /// is as large wherever it is scrolled to.
    pub(crate) fn of(
        doc: &dyn Resolve,
        place: &'a FieldBox,
        options: &[String],
        layout: &TextLayout<'a>,
    ) -> Rows<'a> {
        let mut text = FieldText::of(doc, layout);
        if text.size() <= 0.0 {
            let (along, _) = extents(&text, place.room());
            let texts: Vec<&str> = options.iter().map(|option| shown(option)).collect();
            text.lines(&texts, |longest| fitted(f64::INFINITY, along, longest));
        }
        Rows {
            text,
            place,
            quadding: layout.quadding,
            ink: colour_of(layout.da)
                .and_then(|colour| rgb_of(&colour))
                .unwrap_or([0.0; 3]),
        }
    }

    /// How far one row is from the next.
    fn step(&self) -> f64 {
        self.text.size() * LEADING
    }

    /// How many rows there is room for, whole ones, and one at the least.
    pub(crate) fn whole(&self) -> usize {
        let (_, across) = extents(&self.text, self.place.room());
        // A box made to hold so many rows holds them, whatever its sides round to.
        let rows = across / self.step() + 1e-6;
        (rows as usize).max(1)
    }

    /// The look of the list with `options` from `first` on, those at `selected` on bands.
    pub(crate) fn draw(
        mut self,
        doc: &dyn Resolve,
        options: &[String],
        selected: &[usize],
        first: usize,
    ) -> StreamData {
        let step = self.step();
        let is_vertical = self.text.is_vertical();
        let room = self.place.room();
        let inside = self.place.inside();
        // A row goes from one side of the border to the other.
        let rows = if is_vertical {
            Rect {
                y0: inside.y0,
                y1: inside.y1,
                ..room
            }
        } else {
            Rect {
                x0: inside.x0,
                x1: inside.x1,
                ..room
            }
        };
        let (_, across) = extents(&self.text, room);
        let count = (across / step).ceil() as usize;
        let options = options.get(first..).unwrap_or_default();
        let options = options.get(..count).unwrap_or(options);

        let mut content = Vec::new();
        self.place.draw(&mut content, false);
        content.extend_from_slice(b"/Tx BMC\nq\n");
        clip(&mut content, rows);
        let bands = selected.iter().filter_map(|at| at.checked_sub(first));
        let mut bands = bands.filter(|row| *row < options.len()).peekable();
        if bands.peek().is_some() {
            op(&mut content, &self.band(), b"rg");
            for row in bands {
                let before = row as f64 * step;
                let band = if is_vertical {
                    Rect {
                        x0: room.x1 - before - step,
                        x1: room.x1 - before,
                        ..rows
                    }
                } else {
                    Rect {
                        y0: room.y1 - before - step,
                        y1: room.y1 - before,
                        ..rows
                    }
                };
                boxed(&mut content, band);
            }
            content.extend_from_slice(b"f\n");
        }

        self.text.begin(&mut content);
        let texts: Vec<&str> = options.iter().map(|option| shown(option)).collect();
        let size = self.text.size();
        let lines: Vec<FieldLine<'_>> = self.text.lines(&texts, |_| size);
        for (row, line) in lines.iter().enumerate() {
            let before = row as f64 * step;
            let length = self.text.length(line);
            let (x, y) = if is_vertical {
                let head = headed(self.quadding, room, length);
                (room.x1 - before - step / 2.0, head)
            } else {
                let start = quadded(self.quadding, room, length);
                (start, room.y1 - before - size * RISE)
            };
            self.text.write(&mut content, line, x, y);
        }
        content.extend_from_slice(b"ET\nQ\nEMC\n");
        self.text.finish(doc, self.place, content)
    }

    /// The colour of a band: what is under it, a part of the way to the colour of the text.
    fn band(&self) -> [f64; 3] {
        let mut band = self.place.ground().unwrap_or([1.0; 3]);
        for (band, ink) in band.iter_mut().zip(self.ink) {
            *band += (ink - *band) * BAND;
        }
        band
    }
}

/// How much room there is along a row and across the rows.
fn extents(text: &FieldText<'_>, room: Rect) -> (f64, f64) {
    let (wide, high) = (room.x1 - room.x0, room.y1 - room.y0);
    if text.is_vertical() {
        (high, wide)
    } else {
        (wide, high)
    }
}

/// What a row shows of `option`: the first line of it, for a row is one.
fn shown(option: &str) -> &str {
    option.lines().next().unwrap_or(option)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{helvetica_form, parsed};
    use super::*;

    /// The look of a list box 60 by 38, at ten units, with these entries of its widget and
    /// this much of a `/DA` after the font.
    fn drawn(
        looks: &str,
        da: &str,
        quadding: i64,
        options: &[&str],
        at: (&[usize], usize),
    ) -> String {
        let doc = helvetica_form();
        let widget = parsed(&doc, &format!("<< {looks} >>"));
        let rect = Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 60.0,
            y1: 38.0,
        };
        let place = FieldBox::of(&doc, &widget, rect);
        let resources = crate::form::default_resources_in(&doc);
        let da = format!("/Helv {da}");
        let layout = TextLayout {
            da: da.as_bytes(),
            quadding,
            multiline: false,
            comb: None,
            resources: resources.as_ref(),
            field: None,
        };
        let options: Vec<String> = options.iter().map(|option| (*option).to_owned()).collect();
        let rows = Rows::of(&doc, &place, &options, &layout);
        let form = rows.draw(&doc, &options, at.0, at.1);
        String::from_utf8(form.data).expect("operators")
    }

    /// A row is 1.15 of the size high, and the options from the first that is shown have one
    /// each until the box is full, the last of them cut off by its foot.
    #[test]
    fn the_options_are_rows_from_the_first_shown() {
        let options = ["A", "AB", "B", "BA", "AA"];
        let row = |x: &str, y: &str, text: &str| format!("1 0 0 1 {x} {y} Tm\n({text}) Tj\n");
        let head = "/Tx BMC\nq\n0 2 60.00 34.00 re W n\n";
        let begin = "BT\n/Helv 10.00 Tf\n0 g\n";
        let end = "ET\nQ\nEMC\n";

        let rows = [("A", "27.50"), ("AB", "16.00"), ("B", "4.50")];
        let rows: String = rows.map(|(text, y)| row("2.00", y, text)).concat();
        let all = drawn("", "10 Tf 0 g", 0, &options, (&[], 0));
        assert_eq!(all, format!("{head}{begin}{rows}{end}"));

        // Those that are selected and seen are on bands, a quarter of the way from white to
        // black.
        let rows = [("B", "27.50"), ("BA", "16.00"), ("AA", "4.50")];
        let rows: String = rows.map(|(text, y)| row("2.00", y, text)).concat();
        let bands = "0.75 0.75 0.75 rg\n0 24.5 60 11.5 re\n0 1.5 60 11.5 re\nf\n";
        let some = drawn("", "10 Tf 0 g", 0, &options, (&[0, 2, 4], 2));
        assert_eq!(some, format!("{head}{bands}{begin}{rows}{end}"));

        // None is left past the last, and none there is not.
        let last = drawn("", "10 Tf 0 g", 0, &options, (&[4], 4));
        let band = "0.75 0.75 0.75 rg\n0 24.5 60 11.5 re\nf\n";
        let row = row("2.00", "27.50", "AA");
        assert_eq!(last, format!("{head}{band}{begin}{row}{end}"));
        for past in [5, usize::MAX] {
            let none = drawn("", "10 Tf 0 g", 0, &options, (&[4], past));
            assert_eq!(none, format!("{head}{begin}{end}"), "{past}");
        }
    }

    /// A row goes from one side of the border to the other, its band between the box's own
    /// ground and the colour of the text, which `/Q` has in the middle or at the right.
    #[test]
    fn a_row_is_in_the_box_of_its_widget() {
        let box_ = "/MK << /BG [1 1 0] /BC [0] >> /BS << /W 2 >>";
        let look = drawn(box_, "10 Tf 0 0 1 rg", 1, &["AB"], (&[0], 0));
        assert!(
            look.contains("/Tx BMC\nq\n2 4 56.00 30.00 re W n\n"),
            "{look}"
        );
        assert!(
            look.contains("0.75 0.75 0.25 rg\n2 22.5 56 11.5 re\nf\n"),
            "{look}"
        );
        assert!(
            look.contains("0 0 1 rg\n1 0 0 1 23.33 25.50 Tm\n(AB) Tj\n"),
            "{look}"
        );
        let right = drawn(box_, "10 Tf 0 0 1 rg", 2, &["AB"], (&[0], 0));
        assert!(right.contains("1 0 0 1 42.66 25.50 Tm\n"), "{right}");
        // Of a colour that is not known, the band is as for black.
        let named = drawn("", "10 Tf /Cs1 cs 1 scn", 0, &["AB"], (&[0], 0));
        assert!(named.contains("0.75 0.75 0.75 rg\n"), "{named}");
    }

    /// A size that is left open is twelve, or less where the longest of the options would not
    /// fit across, whichever of them are shown.
    #[test]
    fn an_open_size_has_the_longest_option_fit() {
        let size = |options: &[&str], first: usize| {
            let look = drawn("", "0 Tf 0 g", 0, options, (&[], first));
            let (_, look) = look.split_once("/Helv ").expect("a font");
            look.split_once(" Tf").expect("a size").0.to_owned()
        };
        assert_eq!(size(&["A"], 0), "12.00");
        assert_eq!(size(&[], 0), "12.00");
        // Ten of 0.667 in 56 units.
        assert_eq!(size(&["A", "ABABABABAB"], 0), "8.40");
        assert_eq!(size(&["ABABABABAB", "A"], 1), "8.40");
        // One line of an option is what a row shows.
        assert_eq!(size(&["A\nABABABABABABAB"], 0), "12.00");
    }

    /// How many rows there is room for: whole ones, but never none.
    #[test]
    fn a_box_has_room_for_whole_rows() {
        let doc = helvetica_form();
        let whole = |high: f64, da: &'static [u8]| {
            let rect = Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 60.0,
                y1: high,
            };
            let place = FieldBox::plain(rect);
            let layout = TextLayout {
                da,
                quadding: 0,
                multiline: false,
                comb: None,
                resources: None,
                field: None,
            };
            Rows::of(&doc, &place, &["A".to_owned()], &layout).whole()
        };
        assert_eq!(whole(38.0, b"/Helv 10 Tf"), 2);
        // Three rows of 11.5, and the two units above and below them.
        assert_eq!(whole(3.0 * 11.5 + 4.0, b"/Helv 10 Tf"), 3);
        assert_eq!(whole(10.0, b"/Helv 10 Tf"), 1);
        assert_eq!(whole(3.0, b"/Helv 10 Tf"), 1);
    }
}
