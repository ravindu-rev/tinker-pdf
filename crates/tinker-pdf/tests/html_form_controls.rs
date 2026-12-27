//! The controls of a form, drawn as they stand in the document (HTML's Rendering, §15.5).
//!
//! **Where a control is and how large it is are computed here**: text is set in Courier at
//! sixteen pixels, whose every character is three fifths of that wide, on lines that a rule
//! has twenty pixels high, and everything else is a number of the user-agent sheet. What is
//! in a control is read off the page as any text is, and its marks are among the page's own
//! lines and fills.

#![cfg(feature = "html")]

mod written_support;

use tinker_pdf::{Document, DocumentBuilder, FromHtml, PageBox, TextLine, VectorOptions};
use tinker_pdf_cos::Object;
use written_support::authored;

/// How wide a character is, and how high a line, in CSS pixels.
const WIDE: f64 = 9.6;
const LINE: f64 = 20.0;
const PAGE: (f64, f64) = (600.0, 780.0);

const SHEET: &str =
    "body { margin: 0; font-family: monospace; font-size: 16px; line-height: 20px } \
     input, select, button, textarea { line-height: 20px } p { margin: 0 }";

const WHITE: [u8; 3] = [0xff; 3];
const BLACK: [u8; 3] = [0; 3];
/// The colour of a button, that of a border and of what is only hinted at, and that of the
/// band which an option that is chosen is on.
const BUTTON: [u8; 3] = [0xef; 3];
const GREY: [u8; 3] = [0x75; 3];
const BAND: [u8; 3] = [0xbf; 3];

/// A page as it is read: its boxes from its top left corner on, in CSS pixels.
struct Shown {
    document: Document,
    /// What is filled and what is drawn in a line, each with its colour and its place: the
    /// left edge, the top, the width and the height.
    fills: Vec<([u8; 3], [f64; 4])>,
    lines: Vec<([u8; 3], [f64; 4])>,
}

/// A place in points as one in CSS pixels, from the top of the page.
fn placed((x0, y0, x1, y1): (f64, f64, f64, f64)) -> [f64; 4] {
    [x0, PAGE.1 - y1, x1 - x0, y1 - y0].map(|points| points / 0.75)
}

fn shown_by(style: &str, body: &str) -> Shown {
    let markup = format!(
        "<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>T</title>\
         <style>{SHEET} {style}</style></head><body>{body}</body></html>"
    );
    let page = PageBox::new(PAGE.0, PAGE.1).with_margin(0.0);
    let (builder, report) = DocumentBuilder::from_html(&markup, "", page).expect("it is made");
    assert_eq!(report.warnings(), [], "{body}");
    let document = authored("html_form_controls", builder.finish());
    let vectors = document
        .page(0)
        .expect("a page")
        .vector_data(&VectorOptions::default());
    let (mut fills, mut lines) = (Vec::new(), Vec::new());
    for item in vectors.items.iter().filter(|item| !item.glyph) {
        let place = placed(item.bbox.expect("it has a place"));
        fills.extend(item.fill.as_ref().map(|paint| (paint.light, place)));
        lines.extend(item.stroke.as_ref().map(|paint| (paint.light, place)));
    }
    Shown {
        document,
        fills,
        lines,
    }
}

fn shown(body: &str) -> Shown {
    shown_by("", body)
}

impl Shown {
    /// The places that are filled with a colour, in the order they are painted in.
    fn filled(&self, colour: [u8; 3]) -> Vec<[f64; 4]> {
        let fills = self.fills.iter().filter(|fill| fill.0 == colour);
        fills.map(|fill| fill.1).collect()
    }

    fn drawn(&self, colour: [u8; 3]) -> Vec<[f64; 4]> {
        let lines = self.lines.iter().filter(|line| line.0 == colour);
        lines.map(|line| line.1).collect()
    }

    /// The parts of the text, each with where it begins and its baseline.
    fn texts(&self) -> Vec<(String, f64, f64)> {
        let text = self.document.page(0).expect("a page").text();
        let part = |line: &&TextLine| {
            let origin = line.chars.first().map_or((0.0, 0.0), |first| first.origin);
            let from = (origin.0 / 0.75, (PAGE.1 - origin.1) / 0.75);
            (line.text.trim_end().to_owned(), from.0, from.1)
        };
        text.lines().iter().map(part).collect()
    }

    fn text(&self) -> Vec<String> {
        self.texts().into_iter().map(|(text, ..)| text).collect()
    }

    /// What the page is drawn by.
    fn content(&self) -> Vec<u8> {
        let document = self.document.cos();
        let pages = tinker_pdf_cos::pages::collect(document);
        tinker_pdf_cos::pages::content_bytes(document, &pages[0])
    }

    /// The colours that text is written in, in the order that they are set in.
    fn inks(&self) -> Vec<String> {
        let content = String::from_utf8_lossy(&self.content()).into_owned();
        let mut inks = Vec::new();
        let mut last = String::new();
        for line in content.lines() {
            if let Some(ink) = line.strip_suffix(" rg") {
                last = ink.to_owned();
            }
            if line.starts_with("BT") {
                inks.push(last.clone());
            }
        }
        inks
    }
}

#[track_caller]
fn near(place: [f64; 4], expected: [f64; 4], what: &str) {
    let is_near = place
        .iter()
        .zip(expected)
        .all(|(one, other)| (one - other).abs() < 0.02);
    assert!(is_near, "{what}: {place:?} and not {expected:?}");
}

/// **A control of one line is as wide as the characters that it is said to be**, twenty where
/// it is not, and one line high, in its border and its padding; and it shows its value, or
/// what it hints at where it has none (§15.5.6 and §15.5.7).
#[test]
fn a_line_to_write_in_is_as_wide_as_its_characters() {
    for (attributes, characters, text) in [
        ("", 20.0, ""),
        (r#"value="Ada""#, 20.0, "Ada"),
        (r#"value="Ada" placeholder="Name""#, 20.0, "Ada"),
        (r#"placeholder="Name""#, 20.0, "Name"),
        (r#"size="5""#, 5.0, ""),
        (r#"size="0""#, 20.0, ""),
        (r#"size="x""#, 20.0, ""),
        (r#"type="nonsense" value="so""#, 20.0, "so"),
        (
            r#"type="TEXT" size="3" value="longer than it""#,
            3.0,
            "longer than it",
        ),
        (r#"type="search" value="so""#, 20.0, "so"),
        (r#"type="tel" size="12" value="123""#, 12.0, "123"),
        (r#"type="url" value=" a:b ""#, 20.0, "a:b"),
        (r#"type="email" value="a@b""#, 20.0, "a@b"),
        (
            r#"type="password" value="abc""#,
            20.0,
            "\u{2022}\u{2022}\u{2022}",
        ),
        (r#"type="number" value="-4.5""#, 10.0, "-4.5"),
        (r#"type="number" value="four""#, 10.0, ""),
        (r#"type="date""#, 10.0, "yyyy-mm-dd"),
        (r#"type="date" value="2026-01-31""#, 10.0, "2026-01-31"),
        (r#"type="month" value="2026-01""#, 7.0, "2026-01"),
        (r#"type="week" value="2026-W05""#, 8.0, "2026-W05"),
        (r#"type="time" value="23:59""#, 5.0, "23:59"),
        (
            r#"type="datetime-local" value="2026-01-31T23:59""#,
            16.0,
            "2026-01-31 23:59",
        ),
    ] {
        let page = shown(&format!("<p><input {attributes}/></p>"));
        let own = page.filled(WHITE);
        assert_eq!(own.len(), 1, "{attributes}");
        let expected = [0.0, 0.0, characters * WIDE + 6.0, LINE + 4.0];
        near(own[0], expected, attributes);
        let texts = page.texts();
        let read: Vec<&str> = texts.iter().map(|(text, ..)| text.as_str()).collect();
        assert_eq!(read.join(" "), text, "{attributes}");
        if let Some((_, x, _)) = texts.first() {
            assert!((x - 3.0).abs() < 0.02, "{attributes}: it begins at {x}");
        }
    }
    // What is hinted at is grey, and so is a control that is not to be used.
    let grey = format!("{0} {0} {0}", f64::from(0x75) / 255.0);
    let grey = grey.as_str();
    let inks = |body: &str| shown(body).inks();
    assert_eq!(inks(r#"<input placeholder="a"/>"#), [grey]);
    assert_eq!(inks(r#"<input value="a" disabled=""/>"#), [grey]);
    assert_eq!(inks(r#"<input value="a"/>"#), ["0 0 0"]);
    // So is all that is in it.
    let all = |body: &str| inks(body).iter().all(|ink| *ink == grey);
    assert!(all(r#"<button disabled="">a <b>b</b></button>"#));
    assert!(all(
        r#"<select disabled="" size="2"><option>a</option><option>b</option></select>"#
    ));
    let one = r#"<select size="2"><option disabled="">a</option><option>b</option></select>"#;
    assert_eq!(inks(one), [grey, "0 0 0"]);
}

/// **A control stands on its line with its text on the baseline of that**, whether or not
/// there is something in it.
#[test]
fn the_text_of_a_control_is_on_the_baseline_of_its_line() {
    let page = shown(
        r#"<p>aa <input size="2" value="b"/> <button>c</button> <select><option>d</option></select>
           <input type="submit" value="e"/> <input type="file"/></p>"#,
    );
    let texts = page.texts();
    let baseline = texts[0].2;
    for (text, _, at) in &texts {
        assert!(
            (at - baseline).abs() < 0.02,
            "{text:?}: {at} and not {baseline}"
        );
    }
    let words = page.text().join(" ");
    let words: Vec<&str> = words.split_whitespace().collect();
    assert_eq!(words.join(" "), "aa b c d e Choose file No file chosen");
    let empty = shown(r#"<p>aa <input size="2"/></p>"#);
    let filled = shown(r#"<p>aa <input size="2" value="b"/></p>"#);
    assert_eq!(empty.filled(WHITE), filled.filled(WHITE));
    assert_eq!(empty.texts()[0].2, filled.texts()[0].2);
}

/// A text of several lines has as many rows and columns as it says, two and twenty where it
/// does not; its value is broken where it has to be, and what has no room is cut off.
#[test]
fn a_text_area_is_as_large_as_its_rows_and_columns() {
    for (attributes, columns, rows) in [
        ("", 20.0, 2.0),
        (r#"cols="8" rows="4""#, 8.0, 4.0),
        (r#"cols="0" rows="-1""#, 20.0, 2.0),
    ] {
        let page = shown(&format!("<p><textarea {attributes}></textarea></p>"));
        let expected = [0.0, 0.0, columns * WIDE + 6.0, rows * LINE + 2.0];
        near(page.filled(WHITE)[0], expected, attributes);
    }
    let page = shown("<p><textarea cols=\"9\" rows=\"3\">one\n  two and three four</textarea></p>");
    assert_eq!(
        page.text(),
        ["one", "  two and", "three"],
        "and `four` is cut off"
    );
    let texts = page.texts();
    assert!((texts[1].1 - 3.0).abs() < 0.02, "{texts:?}");
    let page = shown(r#"<p><textarea placeholder="say it"></textarea></p>"#);
    assert_eq!(page.text(), ["say it"]);
}

/// **A box is ticked and a round one has a dot where they are on**: the marks of the same
/// controls as the fields of a form, on a square of thirteen pixels.
#[test]
fn a_box_that_is_on_is_ticked_and_a_round_one_has_a_dot() {
    // The square is three pixels in from the left, with its line in it.
    let framed = |place: [f64; 4]| {
        near(place, [3.0, place[1], 13.0, 13.0], "the frame");
        place[1]
    };
    for (kind, is_round) in [("checkbox", false), ("radio", true), ("CheckBox", false)] {
        let off = shown(&format!(r#"<p><input type="{kind}"/></p>"#));
        assert_eq!((off.drawn(BLACK).len(), off.fills.len()), (1, 0), "{kind}");
        framed(off.drawn(BLACK)[0]);
        let on = shown(&format!(r#"<p><input type="{kind}" checked=""/></p>"#));
        let top = framed(on.drawn(BLACK)[0]);
        match is_round {
            true => {
                let dot = on.filled(BLACK);
                near(dot[0], [3.0 + 3.25, top + 3.25, 6.5, 6.5], "the dot");
            }
            false => {
                // Its pen is twelve hundredths of the square wide.
                let pen = 13.0 * 0.12;
                let part = |part: f64| part * 13.0;
                let tick = on.drawn(BLACK)[1];
                let expected = [
                    3.0 + part(0.22) - pen / 2.0,
                    top + part(0.24) - pen / 2.0,
                    part(0.56) + pen,
                    part(0.5) + pen,
                ];
                near(tick, expected, "the tick");
            }
        }
        let grey = shown(&format!(
            r#"<p><input type="{kind}" checked="" disabled=""/></p>"#
        ));
        assert_eq!(grey.drawn(BLACK), [] as [[f64; 4]; 0], "{kind}");
    }
    // The thumb of a switch is at the one end of its track or at the other.
    let thumb = |attributes: &str| {
        let page = shown(&format!(
            r#"<p><input type="checkbox" switch="" {attributes}/></p>"#
        ));
        let track = page.drawn(BLACK)[0];
        near(track, [3.0, track[1], 26.0, 13.0], "the track");
        let on = page.filled(BLACK).first().copied();
        on.unwrap_or_else(|| page.drawn(BLACK)[1])
    };
    let (off, on) = (thumb(""), thumb(r#"checked="""#));
    assert!(
        (off[0] + off[2] / 2.0 - (3.0 + 6.5)).abs() < 0.02,
        "{off:?}"
    );
    assert!((on[0] + on[2] / 2.0 - (3.0 + 19.5)).abs() < 0.02, "{on:?}");
}

/// The thumb of a slider is as far along as its value is between its least and its greatest,
/// on the nearest of its steps, and in the middle where there is none; and a colour is the one
/// that is chosen, and black where that is none.
#[test]
fn a_slider_and_a_colour_show_what_they_are_at() {
    for (attributes, along) in [
        ("", 0.5),
        (r#"value="25""#, 0.25),
        (r#"value="-5""#, 0.0),
        (r#"value="500""#, 1.0),
        (r#"min="10" max="20" value="13""#, 0.3),
        (r#"min="0" max="1" step="0.25" value="0.3""#, 0.25),
        (r#"min="0" max="1" step="any" value="0.3""#, 0.3),
        (r#"min="5" max="1" value="3""#, 0.0),
    ] {
        let page = shown(&format!(r#"<p><input type="range" {attributes}/></p>"#));
        let thumb = page.filled(BLACK)[0];
        let expected = [2.0 + (129.0 - 16.0) * along, thumb[1], 16.0, 16.0];
        near(thumb, expected, attributes);
    }
    for (value, colour) in [
        ("#3366cc", [0x33, 0x66, 0xcc]),
        ("#ABCDEF", [0xab, 0xcd, 0xef]),
        ("red", [0xff, 0, 0]),
        (" rgb(0 128 0 / 50%) ", [0, 0x80, 0]),
        ("transparent", BLACK),
        ("red; color: blue", BLACK),
        ("no colour", BLACK),
        ("", BLACK),
    ] {
        let page = shown(&format!(r#"<p><input type="color" value="{value}"/></p>"#));
        let round = page.filled(BUTTON)[0];
        near(round, [0.0, round[1], 44.0, 25.0], value);
        near(
            page.filled(colour)[0],
            [6.0, round[1] + 4.0, 32.0, 17.0],
            value,
        );
    }
}

/// **A button is as wide as its label**, which is in its middle: the one that it has, or what
/// its type says; and a `<button>` has what its element holds (§15.5.3 and §15.5.12).
#[test]
fn a_button_is_as_wide_as_its_label() {
    for (markup, text) in [
        (r#"<input type="submit"/>"#, "Submit"),
        (r#"<input type="reset"/>"#, "Reset"),
        (r#"<input type="button"/>"#, ""),
        (r#"<input type="submit" value="Send it"/>"#, "Send it"),
        (r#"<input type="reset" value=""/>"#, ""),
        ("<button>Go</button>", "Go"),
        ("<button>Go <b>on</b></button>", "Go on"),
        ("<button></button>", ""),
    ] {
        let page = shown(&format!("<p>{markup}</p>"));
        let own = page.filled(BUTTON);
        assert_eq!(own.len(), 1, "{markup}");
        let expected = [0.0, own[0][1], text.len() as f64 * WIDE + 14.0, own[0][3]];
        near(own[0], expected, markup);
        assert_eq!(page.text().join(" "), text, "{markup}");
    }
    let wide = shown_by(
        "button { width: 100px; height: 60px }",
        "<button>Go</button>",
    );
    let (text, x, y) = wide.texts().remove(0);
    let middle = x + text.len() as f64 * WIDE / 2.0;
    assert!((middle - 50.0).abs() < 0.02, "{middle}");
    let alone = shown("<button>Go</button>").texts().remove(0).2;
    assert!(
        (y - alone - (60.0 - 24.0) / 2.0).abs() < 0.02,
        "{y} and {alone}"
    );
}

/// **A drop-down box shows the option that is chosen** and is as wide as the widest of them:
/// the last that says it is, or the first that can be chosen (§4.10.7 and §15.5.16).
#[test]
fn a_drop_down_box_shows_the_option_that_is_chosen() {
    let of = |options: &str| shown(&format!("<p><select>{options}</select></p>"));
    for (options, chosen, widest) in [
        ("<option>One</option><option>Eleven</option>", "One", 6.0),
        (
            r#"<option>a</option><option selected="">bb</option><option selected="">ccc</option>"#,
            "ccc",
            3.0,
        ),
        (
            r#"<option disabled="">a</option><option label="B">bb</option>"#,
            "B",
            1.0,
        ),
        (
            r#"<optgroup label="Group" disabled=""><option>a</option></optgroup><option>  b   b </option>"#,
            "b b",
            5.0,
        ),
        ("", "", 0.0),
    ] {
        let page = of(options);
        assert_eq!(page.text().join(" "), chosen, "{options}");
        let own = page.filled(WHITE)[0];
        // Its label, a quarter of an em, the arrow and its edges.
        let arrow = 16.0 * 2.0 / 3.0;
        let grouped = if options.contains("optgroup") {
            16.0 + WIDE
        } else {
            0.0
        };
        let label = f64::max(widest * WIDE, grouped);
        near(
            own,
            [0.0, own[1], label + 4.0 + arrow + 6.0, LINE + 4.0],
            options,
        );
        let mark = page.filled(BLACK)[0];
        near(
            mark,
            [own[2] - 3.0 - arrow, mark[1], arrow, arrow / 2.0],
            options,
        );
        assert!(
            (mark[1] + arrow / 4.0 - own[1] - 12.0).abs() < 0.02,
            "{mark:?}"
        );
    }
}

/// **A list has its options in rows**, as many as it says and four where it does not, those
/// that are chosen on a band; the label of a group is over its options, which are further in.
#[test]
fn a_list_has_its_options_in_rows() {
    let options = r#"<option>one</option><option selected="">two</option><option>three</option>
                     <option selected="">four</option><option>five</option>"#;
    for (attributes, rows, bands) in [
        (r#"size="3""#, 3.0, vec![]),
        (r#"size="6""#, 6.0, vec![3.0]),
        (r#"multiple="""#, 4.0, vec![1.0, 3.0]),
        (r#"multiple="" size="2""#, 2.0, vec![1.0]),
    ] {
        let page = shown(&format!("<p><select {attributes}>{options}</select></p>"));
        let own = page.filled(WHITE)[0];
        near(
            own,
            [0.0, own[1], 5.0 * WIDE + 6.0, rows * LINE + 2.0],
            attributes,
        );
        let seen = (rows as usize).min(5);
        assert_eq!(
            page.text(),
            ["one", "two", "three", "four", "five"][..seen],
            "{attributes}"
        );
        let chosen: Vec<f64> = page
            .filled(BAND)
            .iter()
            .map(|band| (band[1] - own[1] - 1.0) / LINE)
            .filter(|row| *row < rows - 0.5)
            .collect();
        assert_eq!(chosen.len(), bands.len(), "{attributes}: {chosen:?}");
        let is_near = chosen
            .iter()
            .zip(&bands)
            .all(|(one, other)| (one - other).abs() < 0.01);
        assert!(is_near, "{attributes}: {chosen:?} and not {bands:?}");
    }
    let page = shown(
        r#"<p><select size="4"><option>one</option><optgroup label="more"><option>two</option></optgroup></select></p>"#,
    );
    let texts = page.texts();
    let from: Vec<(&str, f64)> = texts
        .iter()
        .map(|(text, x, _)| (text.as_str(), *x))
        .collect();
    assert_eq!(from.len(), 3);
    for ((text, x), expected) in from
        .iter()
        .zip([("one", 3.0), ("more", 3.0), ("two", 19.0)])
    {
        assert_eq!(*text, expected.0);
        assert!((x - expected.1).abs() < 0.02, "{text} begins at {x}");
    }
}

/// A control that is hidden is not there, and a disabled fieldset has all that is in it grey
/// but for what is in its legend.
#[test]
fn what_is_hidden_is_not_there_and_what_is_disabled_is_grey() {
    let page = shown(r#"<p>a<input type="hidden" value="no"/><input type="HIDDEN"/>b</p>"#);
    assert_eq!(page.text(), ["ab"]);
    assert!(page.fills.is_empty() && page.lines.is_empty());
    let boxes = |inside: &str| {
        let page = shown(&format!(r#"<fieldset disabled="">{inside}</fieldset>"#));
        (page.drawn(BLACK).len(), page.drawn(GREY).len())
    };
    let check = r#"<input type="checkbox"/>"#;
    let inner = format!(r#"<fieldset disabled=""><legend>{check}</legend></fieldset>"#);
    for (inside, expected) in [
        (check.to_owned(), (0, 1)),
        (format!("<p>{check}</p>"), (0, 1)),
        (format!("<legend>{check}</legend>{check}"), (1, 1)),
        (
            format!("<legend><b>{check}</b></legend><p>{check}</p>"),
            (1, 1),
        ),
        (
            format!("<legend>a</legend><legend>{check}</legend>"),
            (0, 1),
        ),
        // One that is in the legend of a fieldset may be in another that is disabled.
        (inner.clone(), (0, 1)),
        (format!("<legend>{inner}</legend>"), (1, 0)),
    ] {
        assert_eq!(boxes(&inside), expected, "{inside}");
    }
}

/// What a style sheet says of every `<input>` is of those with text in them: a box to tick is a
/// square, wherever it is and however wide, with no edges but its own.
#[test]
fn a_box_to_tick_is_a_square_whatever_a_style_sheet_says() {
    let style = "input { width: 100px; border: 2px solid #ff0000; padding: 5px; \
                 background: #00ff00; margin: 0; display: block }";
    for kind in ["checkbox", "radio"] {
        let page = shown_by(style, &format!(r#"<input type="{kind}"/>"#));
        assert!(page.fills.is_empty(), "{kind}: {:?}", page.fills);
        near(page.drawn(BLACK)[0], [43.5, 0.0, 13.0, 13.0], kind);
    }
}

/// **What a style sheet says of a control is so**: how wide it is and how high, with its text
/// in the middle of that, its colours, its border and what kind of box it is.
#[test]
fn a_style_sheet_has_a_control_look_as_it_says() {
    let style = "input { width: 200px; height: 60px; border: 5px solid #ff0000; \
                 background: #00ff00; padding: 0 10px; display: block; margin: 7px }";
    let page = shown_by(style, r#"<input value="abc"/>"#);
    near(
        page.filled([0, 0xff, 0])[0],
        [7.0, 7.0, 230.0, 70.0],
        "its box",
    );
    let (text, x, baseline) = page.texts().remove(0);
    assert_eq!(text, "abc");
    assert!((x - 22.0).abs() < 0.02, "it begins at {x}");
    let plain = shown(r#"<input value="abc"/>"#).texts().remove(0).2;
    // Its line is 27 pixels further down than one that is 2 in from the top.
    assert!(
        (baseline - plain - (7.0 + 5.0 + 20.0 - 2.0)).abs() < 0.02,
        "{baseline}"
    );
}

/// A control is the boxes that it says it is, and nothing else is written for it: the page is
/// the same to the byte where they are written out.
#[test]
fn a_control_is_the_boxes_that_it_is_written_as() {
    // The structure has each by the name of its element.
    let contents = |body: &str| {
        let content = String::from_utf8_lossy(&shown(body).content()).into_owned();
        content.replace("/input <<", "/Span <<")
    };
    let field = "display: inline-flex; align-items: center; overflow: clip; width: 48px; \
                 padding: 1px 2px; border: 1px solid #757575; background: #ffffff; color: #000000";
    let line = "display: block; flex: 1 1 0; min-width: 0; white-space: pre";
    let written =
        format!(r#"<p>a <span style="{field}"><span style="{line}">b  c</span></span></p>"#);
    assert!(contents(r#"<p>a <input size="5" value="b  c"/></p>"#) == contents(&written));
    let hint = written.replace("white-space: pre", "white-space: pre; color: #757575");
    assert!(contents(r#"<p>a <input size="5" placeholder="b  c"/></p>"#) == contents(&hint));
    assert!(contents(&written) != contents(&hint));
}

/// A picture that is a button is drawn as any picture is, and where there is none it is a
/// button that says what the picture is of (§4.10.5.1.19).
#[test]
fn a_picture_that_is_a_button_is_that_picture() {
    let picture =
        "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk\
                   YPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
    let content = |body: &str| shown(body).content();
    let style = r#"width="8" height="8""#;
    let button = format!(r#"<p><input type="image" {style} src="{picture}" alt="go"/></p>"#);
    let written = format!(r#"<p><img {style} src="{picture}" alt="go"/></p>"#);
    assert!(content(&button) == content(&written));
}

/// **The structure says what each is and the state that it is in** (14.8.5.6), and has what is
/// drawn of it as its content: a page has the looks of a form and no field.
#[test]
fn the_structure_tells_what_each_control_is() {
    let page = shown(
        r#"<p>a <input value="b" title="Name"/> <input type="checkbox" checked=""/>
           <input type="radio"/> <select><option>c</option></select>
           <select multiple=""><option>d</option></select> <textarea>e</textarea>
           <button>f</button></p>"#,
    );
    let tree = page.document.structure().expect("it has a structure");
    let cos = page.document.cos();
    let mut told = Vec::new();
    for element in tree.elements() {
        if element.standard_type != "Form" {
            continue;
        }
        let own = cos.resolve(&Object::Ref(element.reference.expect("it is an object")));
        let own = own.as_dict().expect("a dictionary").clone();
        let attributes = cos.resolve_key(&own, cos.intern(b"A"));
        let attributes = attributes.as_dict().expect("one owner's").clone();
        let said = |key: &[u8]| {
            let value = cos.resolve_key(&attributes, cos.intern(key));
            let name = value.as_name().and_then(|name| cos.name_bytes(name));
            let text = value.as_string().map(|text| text.bytes.to_vec());
            let said = name.map(|name| name.to_vec()).or(text);
            String::from_utf8(said.unwrap_or_default()).expect("it is ASCII")
        };
        assert_eq!(said(b"O"), "PrintField");
        told.push([said(b"Role"), said(b"checked"), said(b"Desc")].join(" "));
    }
    let expected = [
        "tv  Name", "cb on ", "rb off ", "tv  ", "tv  ", "tv  ", "pb  ",
    ];
    assert_eq!(told, expected);
    assert_eq!(page.document.form_fields().len(), 0);
}

/// Markup may have a button in a button, though HTML has none there: it is as any element is,
/// and two hundred of them are laid out on the stack that a test has.
#[test]
fn a_button_in_a_button_is_as_any_element_is() {
    let (open, close) = ("<button>".repeat(200), "</button>".repeat(200));
    let page = shown_by(
        "button { padding: 0; border: 0 none; display: block }",
        &format!("{open}deep{close}"),
    );
    assert_eq!(page.text(), ["deep"]);
}
