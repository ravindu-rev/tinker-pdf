//! What a device is told of a stream that was written shorter, and how short that is.

mod rounding;

use std::sync::Arc;

use proptest::prelude::*;

use super::*;
use crate::filter::{read, Operations};
use crate::interpret::{
    interpret, FontSource, Form, MaskGroup, SoftMask, StateParameters, Type3Glyph,
};
use crate::record::{Event, RecordingDevice};
use crate::splice::{splice, Replacement};
use crate::state::{RenderingIntent, Rgb};

/// What each name of a test's content stands for. `/F` is a font of one byte a code
/// and `/T` of two. A glyph of the Type 3 font `/P`, the form `/X` and the group of the
/// soft mask that `/M` sets begin a curve with the point that is current, and the form
/// shows text where that is.
struct Names;

fn drawn_as(stream: u64, content: &[u8]) -> Form {
    Form {
        content: content.to_vec(),
        matrix: Matrix::IDENTITY,
        bbox: None,
        group: None,
        stream,
    }
}

impl FontSource for Names {
    fn decode(&self, font: &[u8], bytes: &[u8]) -> Vec<(u32, String, f64)> {
        let codes = bytes.chunks(if font == b"T" { 2 } else { 1 });
        let code = |code: &[u8]| code.iter().fold(0, |all, byte| all << 8 | u32::from(*byte));
        codes
            .map(|bytes| (code(bytes), String::new(), 437.5))
            .collect()
    }
    fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
        (0.0, 880.0, -1000.0)
    }
    fn resolve_color(&self, space: &[u8], c: &[f64], intent: RenderingIntent) -> Option<Rgb> {
        let [grey] = *c else { return None };
        let part = u8::from(intent == RenderingIntent::Saturation) * 100;
        let grey = (grey * 100.0) as u8 / 2 + part;
        (space == b"A").then_some(Rgb {
            r: grey,
            g: grey,
            b: grey,
        })
    }
    fn color_components(&self, space: &[u8]) -> Option<usize> {
        (space == b"A").then_some(1)
    }
    fn form(&self, name: &[u8]) -> Option<Form> {
        (name == b"X").then(|| drawn_as(7, b"1 1 2 2 v S (i) Tj 1 0 Td"))
    }
    fn type3_glyph(&self, font: &[u8], _: u32) -> Option<Type3Glyph> {
        (font == b"P").then(|| Type3Glyph {
            content: b"9 0 d0 3 3 4 4 v S".to_vec(),
            matrix: Matrix {
                a: 0.01,
                d: 0.01,
                ..Matrix::IDENTITY
            },
            stream: 8,
            font: 0,
        })
    }
    fn ext_g_state(&self, name: &[u8]) -> Option<Arc<StateParameters>> {
        let set = match name {
            b"M" => StateParameters {
                soft_mask: Some(SoftMask::Group(Box::new(MaskGroup {
                    form: drawn_as(9, b"5 5 6 6 v S"),
                    luminosity: true,
                    backdrop: None,
                    backdrop_ink: None,
                    transfer: None,
                    transfer_function: None,
                }))),
                ..StateParameters::default()
            },
            b"W" => StateParameters {
                line_width: Some(3.0),
                font: Some((b"T".to_vec(), 7.0)),
                ..StateParameters::default()
            },
            _ => return None,
        };
        Some(Arc::new(set))
    }
}

impl Codes for Names {
    fn are_whole(&self, font: &[u8], shown: &[u8]) -> bool {
        font != b"T" || shown.len() % 2 == 0
    }
    fn is_vertical(&self, _: &[u8]) -> Option<bool> {
        Some(false)
    }
}

/// `parts`, the streams of a page's content or one stream alone, each as it comes out.
fn minified(parts: &[&[u8]], mut by: Minifier<'_>) -> Vec<Vec<u8>> {
    made(parts, |content, edits| {
        read(Operations::new(content), edits, &mut by);
    })
}

/// `parts`, each with what `filter` says of them, joined.
fn made(parts: &[&[u8]], filter: impl FnOnce(&[u8], &mut Edits)) -> Vec<Vec<u8>> {
    let content = parts.join(&b"\n"[..]);
    let mut spans = Vec::new();
    let mut begun = 0;
    for part in parts {
        spans.push(begun..begun + part.len());
        begun += part.len() + 1;
    }
    let joints = spans.iter().skip(1).map(|span| span.start).collect();
    let mut edits = Edits::in_parts(joints);
    filter(&content, &mut edits);
    let mut own = vec![Vec::new(); parts.len()];
    for Replacement { span, mut with } in edits.finish().expect("not too large") {
        let holding = |place: usize| spans.partition_point(|part| part.end < place);
        // The first has what is written, and each gives up what is its own.
        for at in holding(span.start)..=holding(span.end) {
            let part = spans[at].clone();
            let within = |place: usize| place.clamp(part.start, part.end) - part.start;
            own[at].push(Replacement {
                span: within(span.start)..within(span.end),
                with: std::mem::take(&mut with),
            });
        }
    }
    let each = parts.iter().zip(&own);
    each.map(|(part, own)| splice(part, own).expect("in order").into_owned())
        .collect()
}

#[track_caller]
fn becomes(content: &str, shorter: &str) {
    let made = minified(&[content.as_bytes()], Minifier::new(Some(&Names)));
    assert_eq!(String::from_utf8_lossy(&made[0]), shorter, "{content}");
    assert_eq!(told(&made[0]), told(content.as_bytes()), "{content}");
}

/// What a device is told of `content`, but for a save with nothing before its restore;
/// and but for the state of a clip, which has none that is asked of it.
fn told(content: &[u8]) -> Vec<Event> {
    let mut device = RecordingDevice::new();
    interpret(content, Matrix::IDENTITY, &mut device, &Names);
    without_idle_saves(device.into_events())
}

/// `events`, but for what [`told`] says.
fn without_idle_saves(events: Vec<Event>) -> Vec<Event> {
    let mut told = Vec::new();
    for mut event in events {
        if let Event::ClipPath { state, .. } = &mut event {
            *state = None;
        }
        match (&event, told.last()) {
            (Event::RestoreState, Some(Event::SaveState)) => {
                told.pop();
            }
            _ => told.push(event),
        }
    }
    told
}

/// Everything is in its shortest spelling, and nothing stands apart that a delimiter
/// parts.
#[test]
fn what_is_written_is_in_its_shortest_spelling() {
    becomes(
        " 0.50  w % wide\n/F 12.0 Tf <0a28> Tj -0.25 0 0 1 5. 0 cm [ 1 2 ] 0 d /S<</A[1(b)]>>BDC EMC",
        ".5 w/F 12 Tf(\n\\()Tj\n-.25 0 0 1 5 0 cm[1 2]0 d/S<</A[1(b)]>>BDC\nEMC",
    );
    becomes("/F 9 Tf (a\\(b\\)\\\\) Tj", "/F 9 Tf(a(b)\\\\)Tj");
    // An image has its own bytes, and an operator no one reads whole its own too.
    becomes("q  BI  /W 1  ID  a EI  Q 5 5", "q\nBI  /W 1  ID  a EI\nQ");
    let many = format!("{} w  0 0 m", " 1".repeat(600));
    becomes(
        &many,
        &format!("{}\n0 0 m", many.trim_start().trim_end_matches("  0 0 m")),
    );
}

/// Text that is shown with nothing between is shown by one operator, a string of it where
/// that has the same codes.
#[test]
fn neighbours_that_show_text_are_one() {
    becomes("/F 9 Tf [(ab)] TJ", "/F 9 Tf(ab)Tj");
    becomes("/F 9 Tf [(a) 0 (b) () -5 0 (c)] TJ", "/F 9 Tf[(ab)-5(c)]TJ");
    becomes("/F 9 Tf (a) Tj (b) Tj (c) Tj", "/F 9 Tf(abc)Tj");
    becomes(
        "/F 9 Tf (a) Tj (b) Tj [(c) -20 -5 (d)] TJ (e) Tj [-1] TJ",
        "/F 9 Tf[(abc)-20 -5(de)-1]TJ",
    );
    becomes("/F 9 Tf () Tj [] TJ [0] TJ (a) Tj", "/F 9 Tf(a)Tj");
    // What does nothing between two does not part them; what does, does.
    becomes(
        "1 g /F 9 Tf (a) Tj /F 9 Tf 1 g (b) Tj 0 g (c) Tj 5 Tc (d) Tj",
        "1 g/F 9 Tf(ab)Tj\n0 g(c)Tj\n5 Tc(d)Tj",
    );
    // Codes of two bytes, whole and not; and a font nothing is known of.
    becomes("/T 9 Tf <4142> Tj <4344> Tj", "/T 9 Tf(ABCD)Tj");
    becomes("/T 9 Tf <41> Tj <42> Tj <4344> Tj", "/T 9 Tf[(A)(B)(CD)]TJ");
    becomes("(a) Tj (b) Tj", "[(a)(b)]TJ");
    let long = |of: &str| "a".repeat(of.len() * 20_000);
    let (one, two) = (long("1"), long("22"));
    becomes(
        &format!("/F 9 Tf ({one}) Tj ({one}) Tj"),
        &format!("/F 9 Tf[({one})({one})]TJ"),
    );
    assert_eq!(two.len(), 40_000);
    // No more than are read of one operator.
    let many = "(a) Tj 1 Tr (b) Tj 0 Tr ".repeat(2) + &"[-1 (c)] TJ".repeat(200);
    let made = minified(&[many.as_bytes()], Minifier::new(None));
    assert_eq!(told(&made[0]), told(many.as_bytes()));
}

/// A line of text begins where it began, by the one shortest operator there is for
/// what moved it.
#[test]
fn the_moves_of_a_line_are_one() {
    becomes(
        "BT 1 0 0 1 72 700 Tm (a) Tj 1 0 0 1 72 686 Tm (b) Tj ET",
        "BT\n72 700 Td(a)Tj\n0 -14 Td(b)Tj\nET",
    );
    becomes(
        "BT 12 0 0 12 72 700 Tm (a) Tj 12 0 0 12 72 688.2 Tm (b) Tj ET",
        "BT\n12 0 0 12 72 700 Tm(a)Tj\n12 0 0 12 72 688.2 Tm(b)Tj\nET",
    );
    becomes("BT 1 0 Td 2 5 Td (a) Tj ET", "BT\n3 5 Td(a)Tj\nET");
    becomes("BT 5 5 Td -5 -5 Td (a) Tj ET", "BT(a)Tj\nET");
    becomes(
        "BT 5 5 Td (a) Tj 0 0 Td (b) Tj ET",
        "BT\n5 5 Td(a)Tj\n0 0 Td(b)Tj\nET",
    );
    becomes(
        "BT 14 TL 5 5 Td (a) Tj 0 -14 Td (b) Tj 0 -14 TD [(c) 5 (d)] TJ ET",
        "BT\n14 TL\n5 5 Td(a)Tj(b)'\nT*[(c)5(d)]TJ\nET",
    );
    becomes(
        "BT 5 5 TD (a) Tj 0 5 Td (b) Tj ET",
        "BT\n5 5 TD(a)Tj(b)'\nET",
    );
    // What nothing is shown after goes with the text object.
    becomes(
        "BT (a) Tj 0 -14 Td ET q BT (b) Tj T* Q ET BT (c) Tj ET",
        "BT(a)Tj\nET\nq\nBT(b)Tj\nQ\nET\nBT(c)Tj\nET",
    );
    // Where the line is, is not known: it stays as it is moved.
    becomes("1 0 Td 2 0 Td (a) Tj", "1 0 Td\n2 0 Td(a)Tj");
    // `T*` goes by the leading it had.
    becomes("5 TL T* 6 TL (a) Tj", "5 TL\nT*\n6 TL(a)Tj");
    becomes("T* /F 9 Tf (a) Tj () ' (b) '", "/F 9 Tf(a)'\nT*(b)'");
    becomes(
        "1 Tw 2 Tc 1 2 (a) \" 3 2 (b) \" (c) Tj",
        "1 Tw\n2 Tc(a)'\n3 2(b)\"(c)Tj",
    );
}

/// A path has the same points, by fewer of them written.
#[test]
fn a_path_is_said_in_fewer_operands() {
    becomes(
        "1 2 m 5 2 l 5 2.5 l 1 2.5 l h f 1 2 m 1 5 l 3 5 l 3 2 l h f",
        "1 2 4 .5 re\nf\n1 2 m\n1 5 l\n3 5 l\n3 2 l\nh\nf",
    );
    // One that is not closed is another.
    becomes("1 2 m 5 2 l 5 3 l 1 3 l f", "1 2 m\n5 2 l\n5 3 l\n1 3 l\nf");
    becomes(
        "0 0 m 0 0 1 1 2 2 c 3 3 4 4 4 4 c 4 4 5 5 5 5 c S",
        "0 0 m\n1 1 2 2 v\n3 3 4 4 y\n5 5 5 5 v\nS",
    );
    // The space is another one after it.
    becomes(
        "0 0 m 2 0 0 2 0 0 cm 0 0 1 1 2 2 c S",
        "0 0 m\n2 0 0 2 0 0 cm\n0 0 1 1 2 2 c\nS",
    );
    // What closes and paints leaves another point current, which has to be over.
    becomes(
        "0 0 m 5 0 l h S 1 1 m 2 2 l h B* 0 0 5 5 re S 1 1 m 2 2 l h B",
        "0 0 m\n5 0 l\ns\n1 1 m\n2 2 l\nb*\n0 0 5 5 re\nS\n1 1 m\n2 2 l\nh\nB",
    );
    becomes(
        "0 0 m 5 0 l h S 7 7 8 8 v S",
        "0 0 m\n5 0 l\nh\nS\n7 7 8 8 v\nS",
    );
    becomes(
        "0 0 m 5 0 l h S /X Do 0 0 m",
        "0 0 m\n5 0 l\nh\nS/X Do\n0 0 m",
    );
}

/// What sets the state to what it is goes, and what is saved for nothing.
#[test]
fn what_is_set_for_nothing_goes() {
    becomes(
        "1 w 1 1 5 5 re S 1 w q 2 w 1 1 5 5 re S Q 1 w 2 2 5 5 re S",
        "1 w\n1 1 5 5 re\nS\nq\n2 w\n1 1 5 5 re\nS\nQ\n2 2 5 5 re\nS",
    );
    becomes("[1 2] 0 d [1 2] 0 d [1 2] 1 d", "[1 2]0 d[1 2]1 d");
    // Which may set the width, the font and what else has a place in it.
    becomes("3 w 5 Tc /W gs 3 w 5 Tc /W gs", "3 w\n5 Tc/W gs\n3 w/W gs");
    becomes(
        "1 g 0 g 0 0 5 5 re f 0 g 1 1 5 5 re f 1 g",
        "0 g\n0 0 5 5 re\nf\n1 1 5 5 re\nf\n1 g",
    );
    becomes("q q 1 0 0 1 0 0 cm Q 0 g Q 0 0 5 5 re f", "0 0 5 5 re\nf");
    becomes("q W Q q BT ET Q", "q\nW\nQ\nq\nBT\nET\nQ");
    let nested = minified(
        &[b"0 0 5 5 re f 1 g 1 0 0 1 5 5 Tm"],
        Minifier::nested(None),
    );
    assert_eq!(String::from_utf8_lossy(&nested[0]), "0 0 5 5 re\nf");
    // Past what the interpreter saves, nothing is known of what a `Q` restores.
    let deep = "q ".repeat(65) + "q Q 1 w Q 1 w 0 0 5 5 re S";
    let made = minified(&[deep.as_bytes()], Minifier::new(None));
    assert_eq!(told(&made[0]), told(deep.as_bytes()));
}

/// Each of the streams a page's content is made of is what it was whichever others
/// are: nothing in it goes for what another holds, and an operator written across two
/// stays in both.
#[test]
fn each_stream_of_a_page_is_shorter_by_itself() {
    let parts: [&[u8]; 4] = [
        b" 1 w  0 0 m 5 0 l h S ",
        b" 1 w  0 0 m 5 0 l 5 5 l  0",
        b" 5 l h f  1 w (a) Tj ",
        b"  1 w (b) Tj  ",
    ];
    let made = minified(&parts, Minifier::new(Some(&Names)));
    let made: Vec<_> = made
        .iter()
        .map(|part| String::from_utf8_lossy(part))
        .collect();
    assert_eq!(
        made,
        [
            "1 w\n0 0 m\n5 0 l\nh\nS",
            "1 w\n0 0 m\n5 0 l\n5 5 l  0",
            " 5 l\nh\nf\n1 w(a)Tj",
            "1 w(b)Tj",
        ]
    );
}

/// Operators as a stream may hold them, with `#0` to `#5` for numbers and `|` where one
/// of a page's streams ends and the next begins.
const OPERATIONS: &[&str] = &[
    "q",
    "q",
    "Q",
    "Q",
    "#0 #1 #2 #3 #4 #5 cm",
    "1 0 0 1 0 0 cm",
    "BT",
    "BT",
    "ET",
    "#0 #1 Td",
    "0 #1 Td",
    "0 #1 TD",
    "#0 #1 TD",
    "1 0 0 1 #0 #1 Tm",
    "#0 0 0 #0 #1 #2 Tm",
    "#0 #1 #2 #3 #4 #5 Tm",
    "T*",
    "T*",
    "#0 TL",
    "#0 Tc",
    "#0 Tw",
    "#0 Tz",
    "/F #0 Tf",
    "/T 9 Tf",
    "/P 9 Tf",
    "#0 Tr",
    "#0 Ts",
    "(a) Tj",
    "(bc) Tj",
    "( ) Tj",
    "() Tj",
    "(d) '",
    "() '",
    "#0 #1 (e) \"",
    "[(a) #0 (b)] TJ",
    "[(c) 0 (de)] TJ",
    "[#0] TJ",
    "[] TJ",
    "#0 #1 m",
    "#0 #1 l",
    "#0 #1 m #2 #1 l #2 #3 l #0 #3 l h",
    "#0 #1 m #2 #1 l #2 #3 l #0 #3 l h S",
    "#0 #1 #2 #3 #4 #5 c",
    "#0 #1 m #0 #1 #2 #3 #4 #5 c",
    "#0 #1 l #0 #1 #2 #3 #2 #3 c",
    "#0 #1 #2 #3 #2 #3 c",
    "#0 #1 #2 #3 v",
    "#0 #1 #2 #3 y",
    "h",
    "#0 #1 #2 #3 re",
    "S",
    "s",
    "f",
    "B",
    "B*",
    "b",
    "b*",
    "n",
    "h S",
    "h B",
    "h B*",
    "W",
    "W* n",
    "#0 w",
    "#0 w",
    "#0 J",
    "#0 j",
    "#0 M",
    "[#0] #1 d",
    "#0 i",
    "/Saturation ri",
    "/Perceptual ri",
    "#0 g",
    "0 g",
    "0 g",
    "#0 G",
    "#0 #1 #2 rg",
    "/A cs",
    "#0 sc",
    "/P scn",
    "/W gs",
    "/M gs",
    "/X Do",
    "/I Do",
    "/Sh sh",
    "BI /W 1 ID a EI",
    "/S BMC",
    "EMC",
    "% q\n",
    // Not as they should be written.
    "#0 Td",
    "#0 #1 #2 Td",
    "#0 T*",
    "/N #0 Tm",
    "#0 h",
    "#0 re",
    "(a) w",
    "[(a) /N (b)] TJ",
    "#0 (a) \"",
    "#0 (a) '",
    "#0 q",
    "#0 cm",
    "xx",
    "#0 }",
    // Across two of the streams, and between two.
    "|",
    "|",
    "#0 | #1 m",
    "#0 | w",
    "(a) | Tj",
    "#0 | q",
    "#0 | Q",
    "[(a) | (b)] TJ",
];

const NUMBERS: &[&str] = &[
    "0",
    "0",
    "1",
    "1",
    "-1",
    "10",
    "-10",
    "20",
    ".5",
    "0.1",
    "0.3",
    "10.25",
    "-0",
    "9.123456789",
];

fn operation() -> impl Strategy<Value = String> {
    let numbers = proptest::collection::vec(proptest::sample::select(NUMBERS), 6);
    let operation = proptest::sample::select(OPERATIONS);
    (operation, numbers).prop_map(|(operation, numbers)| {
        let mut written = operation.to_string();
        for (at, number) in numbers.iter().enumerate() {
            written = written.replace(&format!("#{at}"), number);
        }
        written
    })
}

proptest! {
    /// Whatever a stream holds, a device is told of it what it was told, call by call,
    /// and it is no longer. It is so of a page's content where only some of the streams
    /// it is made of are the shorter ones.
    #[test]
    fn a_device_is_told_what_it_was_told(
        content in proptest::collection::vec(operation(), 0..60),
        taken in proptest::collection::vec(any::<bool>(), 60),
        [knows_the_fonts, is_nested] in any::<[bool; 2]>(),
    ) {
        let content = content.join(" ");
        let content = if is_nested { content.replace('|', " ") } else { content };
        let parts: Vec<&[u8]> = content.split('|').map(str::as_bytes).collect();
        let codes = knows_the_fonts.then_some(&Names as &dyn Codes);
        let by = if is_nested { Minifier::nested(codes) } else { Minifier::new(codes) };
        let made = minified(&parts, by);
        let was = parts.join(&b"\n"[..]);
        let is = made.join(&b"\n"[..]);
        prop_assert_eq!(told(&is), told(&was), "{}", String::from_utf8_lossy(&is));
        for (made, part) in made.iter().zip(&parts) {
            prop_assert!(made.len() <= part.len(), "{:?}", String::from_utf8_lossy(made));
        }
        let some = made.iter().zip(&parts).zip(taken.iter().cycle());
        let some = some.map(|((made, part), taken)| if *taken { made } else { *part });
        let some = some.collect::<Vec<&[u8]>>().join(&b"\n"[..]);
        prop_assert_eq!(told(&some), told(&was), "{}", String::from_utf8_lossy(&some));
    }
}
