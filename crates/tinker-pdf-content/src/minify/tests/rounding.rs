//! How far what a device is told of a stream is from where it was, with the coordinates
//! of that rounded by a distance.

use super::*;
use crate::device::{Device, PathSegment};
use crate::filter::run;

type Point = (f64, f64);

/// What [`Names`] has, but that every stream begins a path and a text object of its own,
/// and that text in `/V` goes from the top down.
struct Apart;

impl FontSource for Apart {
    fn decode(&self, font: &[u8], bytes: &[u8]) -> Vec<(u32, String, f64)> {
        Names.decode(font, bytes)
    }
    fn is_vertical(&self, font: &[u8]) -> bool {
        font == b"V"
    }
    fn vertical_metrics(&self, font: &[u8], code: u32) -> (f64, f64, f64) {
        Names.vertical_metrics(font, code)
    }
    fn form(&self, name: &[u8]) -> Option<Form> {
        (name == b"X").then(|| drawn_as(7, b"0 0 m 1 1 2 2 v S BT (i) Tj ET"))
    }
    fn ext_g_state(&self, name: &[u8]) -> Option<Arc<StateParameters>> {
        (name == b"W").then(|| Names.ext_g_state(name))?
    }
}

impl Codes for Apart {
    fn are_whole(&self, font: &[u8], shown: &[u8]) -> bool {
        Names.are_whole(font, shown)
    }
    fn is_vertical(&self, font: &[u8]) -> Option<bool> {
        (font != b"U").then_some(font == b"V")
    }
}

/// `parts` as they come out rounded by `within` on a page.
fn rounded(parts: &[&[u8]], within: f64) -> Vec<Vec<u8>> {
    let rounding = Rounding::new(within, Drawn::on_a_page(1.0));
    let mut by = Minifier::new(Some(&Apart)).rounding(rounding);
    made(parts, |content, edits| {
        run(content, Matrix::IDENTITY, &Apart, None, edits, &mut by);
    })
}

#[track_caller]
fn rounds(within: f64, content: &str, to: &str) {
    let made = rounded(&[content.as_bytes()], within);
    assert_eq!(String::from_utf8_lossy(&made[0]), to, "{content}");
    let far = strays(content.as_bytes(), &made[0]);
    assert!(far <= within * (1.0 + 1e-9), "{content}: {far}");
}

fn heard(content: &[u8]) -> Vec<Event> {
    let mut device = RecordingDevice::new();
    interpret(content, Matrix::IDENTITY, &mut device, &Apart);
    without_idle_saves(device.into_events())
}

/// How far the points that a device is told of `is` are from those it is told of `was`,
/// at the most: of every path, with the corners of the pen that strokes it, and where each
/// glyph is. Everything else that it is told is to be the same.
#[track_caller]
fn strays(was: &[u8], is: &[u8]) -> f64 {
    let (was_told, is_told) = (heard(was), heard(is));
    let label = String::from_utf8_lossy(is);
    assert_eq!(was_told.len(), is_told.len(), "{label}");
    let mut most: f64 = 0.0;
    for (mut was, mut is) in was_told.into_iter().zip(is_told) {
        let (from, to) = (points(&mut was), points(&mut is));
        assert_eq!(was, is, "{label}");
        assert_eq!(from.len(), to.len(), "{label}");
        let far = from.iter().zip(&to).map(|(from, to)| apart(*from, *to));
        // As exact as numbers this large are.
        let large = from
            .iter()
            .fold(1.0, |most: f64, (x, y)| most.max(x.abs()).max(y.abs()));
        most = far.fold(most, |most, far| most.max(far - large * 1e-12));
    }
    most
}

fn apart(one: Point, other: Point) -> f64 {
    ((one.0 - other.0).powi(2) + (one.1 - other.1).powi(2)).sqrt()
}

/// The points of `event`, which has none of them then.
fn points(event: &mut Event) -> Vec<Point> {
    match event {
        Event::FillPath { path, .. } | Event::ClipPath { path, .. } => ends(path).concat(),
        Event::StrokePath { path, state } => {
            let subpaths = ends(path);
            let state = state.as_deref().expect("the state is recorded");
            let mut points = subpaths.concat();
            for subpath in &subpaths {
                corners(subpath, &state.ctm, state.line_width, &mut points);
            }
            points
        }
        Event::ShowGlyph { glyph, .. } => {
            let place = (glyph.transform.e, glyph.transform.f);
            (glyph.transform.e, glyph.transform.f) = (0.0, 0.0);
            let baseline = glyph.baseline.as_mut().map(std::mem::take);
            std::iter::once(place).chain(baseline).collect()
        }
        _ => Vec::new(),
    }
}

/// The points of each subpath of `path`, which are nothing then.
fn ends(path: &mut [PathSegment]) -> Vec<Vec<Point>> {
    let mut subpaths: Vec<Vec<Point>> = Vec::new();
    for segment in path {
        let take = |x: &mut f64, y: &mut f64| (std::mem::take(x), std::mem::take(y));
        let points = match segment {
            PathSegment::MoveTo { x, y } => {
                subpaths.push(Vec::new());
                vec![take(x, y)]
            }
            PathSegment::LineTo { x, y } => vec![take(x, y)],
            PathSegment::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
            } => vec![take(x1, y1), take(x2, y2), take(x3, y3)],
            PathSegment::Close => Vec::new(),
        };
        match subpaths.last_mut() {
            Some(subpath) => subpath.extend(points),
            None => subpaths.push(points),
        }
    }
    subpaths
}

/// Adds the corners of a cap that projects (8.4.3.3) at both ends of each side of
/// `subpath`, the one that closes it among them.
fn corners(subpath: &[Point], space: &Matrix, width: f64, to: &mut Vec<Point>) {
    let area = space.a * space.d - space.b * space.c;
    let next = subpath.iter().cycle().skip(1);
    for (from, end) in subpath.iter().zip(next) {
        // The side in the space that the pen is round in.
        let (x, y) = (end.0 - from.0, end.1 - from.1);
        let side = (
            (x * space.d - y * space.c) / area,
            (y * space.a - x * space.b) / area,
        );
        let length = apart(side, (0.0, 0.0));
        // One that goes nowhere has none, and it stays so.
        let along = if length > 0.0 {
            (side.0 / length * width / 2.0, side.1 / length * width / 2.0)
        } else {
            (0.0, 0.0)
        };
        for (end, sign) in [(from, -1.0), (end, 1.0)] {
            for turn in [-1.0, 1.0] {
                let by = (
                    sign * along.0 - turn * along.1,
                    sign * along.1 + turn * along.0,
                );
                to.push((
                    end.0 + by.0 * space.a + by.1 * space.c,
                    end.1 + by.0 * space.b + by.1 * space.d,
                ));
            }
        }
    }
}

/// A coordinate has as many decimals as leave it within half the distance on the page, by
/// the space it is in.
#[test]
fn a_coordinate_has_no_more_decimals_than_the_distance_asks_for() {
    let path = "10.123456 20.987654 m 1.52 1.264 1.123 1.0625 1.03125 1.0123 c f";
    rounds(
        0.01,
        path,
        "10.12 20.99 m\n1.52 1.26 1.12 1.06 1.03 1.01 c\nf",
    );
    rounds(0.1, path, "10.1 21 m\n1.5 1.3 1.1 1.1 1 1 c\nf");
    rounds(
        3.0,
        "10.123 20.987 m 31.52 41.264 l f",
        "10 21 m\n32 41 l\nf",
    );
    rounds(
        0.01,
        "q 100 0 0 0.1 0 0 cm 10.123456 20.987654 m 0.123456 0 l f Q 10.123456 0 m 0 0 l f",
        "q\n100 0 0 .1 0 0 cm\n10.1235 21 m\n.1235 0 l\nf\nQ\n10.12 0 m\n0 0 l\nf",
    );
    // A turn has both coordinates go along each axis of the page.
    rounds(
        0.01,
        "0.6 0.8 -0.8 0.6 0 0 cm 10.1234 0 m 0 1.1251 l f",
        ".6 .8 -.8 .6 0 0 cm\n10.12 0 m\n0 1.125 l\nf",
    );
    rounds(
        0.01,
        "10.1234 5 5 10.1234 re W n",
        "10.12 5 5 10.12 re\nW\nn",
    );
    // Nothing is known of how far one of these goes.
    rounds(
        0.01,
        "1 0 0 0 0 0 cm 10.1234 5.1234 m 0 0 l f",
        "1 0 0 0 0 0 cm\n10.1234 5.1234 m\n0 0 l\nf",
    );
}

/// What abuts still does, whether by a rectangle or by any other path, and what has a
/// width, or a side, keeps one.
#[test]
fn what_abuts_still_does_and_what_is_apart_still_is() {
    rounds(
        0.01,
        "0.333 0 10.333 5 re 10.666 0 10.333 5 re f 10.666 0 m 20.999 0 l 20.999 5 l f",
        ".33 0 10.34 5 re\n10.67 0 10.33 5 re\nf\n10.67 0 m\n21 0 l\n21 5 l\nf",
    );
    rounds(
        0.1,
        "5 5 20 0.003 re 5 5 -0.004 -20 re 5.01 5.01 0 0 re f",
        "5 5 20 .003 re\n5 5 -.004 -20 re\n5 5 0 0 re\nf",
    );
    rounds(
        0.1,
        "5.01 5 m 5.012 5 l 5.012 5 l 9 9 l 5.01 5 l h f",
        "5 5 m\n5.01 5 l\n5.01 5 l\n9 9 l\n5 5 l\nh\nf",
    );
    // Four sides are the rectangle that they are, whatever decimals come to in bits.
    rounds(
        0.01,
        "53.332 346.668 m 213.332 346.668 l 213.332 186.668 l 53.332 186.668 l h f",
        "53.33 346.67 160 -160 re\nf",
    );
    // The space of the point before is not that of the next.
    rounds(
        0.1,
        "5.01 5 m 5 5 l f 2 0 0 2 0 0 cm 5.01 5 m 7 7 l f",
        "5 5 m\n4.99 5 l\nf\n2 0 0 2 0 0 cm\n5 5 m\n7 7 l\nf",
    );
}

/// A line of text begins within the distance, by a `Td` where that is enough; and what
/// adjusts its glyphs has what is left of it.
#[test]
fn a_line_of_text_goes_on_from_where_it_is_written() {
    rounds(
        0.01,
        "BT /F 10 Tf 1 0 0 1 72.123456 700.654321 Tm (a) Tj 1 0 0 1 72.123456 688.111111 Tm \
         (b) Tj 2 0 0 2 72.123456 676.5 Tm (c) Tj 2 0 0 2 72.623456 664.987654 Tm (d) Tj ET",
        "BT/F 10 Tf\n72.12 700.65 Td(a)Tj\n0 -12.54 Td(b)Tj\n2 0 0 2 72.12 676.5 Tm(c)Tj\n\
         .25 -5.756 Td(d)Tj\nET",
    );
    // A thousandth of the size is a hundredth of a point; what is left of the distance is
    // less where the line is off already.
    rounds(
        0.01,
        "BT /F 10 Tf [(a) 12.4 (b) 0.4 (c) 0.4 (d) 0.4 (e)] TJ 0 5.004 Td [(a) 12.4 (b)] TJ ET",
        "BT/F 10 Tf[(a)12(bc)1(de)]TJ\n0 5 Td[(a)12(b)]TJ\nET",
    );
    // What sets the leading stays, and what goes by it says nothing.
    rounds(
        0.1,
        "BT /F 10 Tf 5.0123 -12.0123 TD (a) Tj T* (b) Tj 0 -12.0123 Td (c) Tj ET",
        "BT/F 10 Tf\n5 -12.0123 TD(a)Tj(b)'(c)'\nET",
    );
    // Along another axis, and by another stretch.
    rounds(
        0.1,
        "BT /V 10 Tf [(a) 100.4 (b)] TJ /F 10 Tf 200 Tz [(c) 9.4 (d) 9.4 (e)] TJ ET",
        "BT/V 10 Tf[(a)100(b)]TJ/F 10 Tf\n200 Tz[(c)9(d)10(e)]TJ\nET",
    );
    // Of this font nothing is known, nor of what is in a text object that does not belong.
    rounds(
        0.1,
        "BT /U 10 Tf [(a) 100.4 (b)] TJ ET",
        "BT/U 10 Tf[(a)100.4(b)]TJ\nET",
    );
    rounds(
        0.1,
        "BT 5.0123 0 Td 100 0 0 100 0 0 cm /F 1 Tf (a) Tj ET 0 5.0123 m 9 9 l f",
        "BT\n5.0123 0 Td\n100 0 0 100 0 0 cm/F 1 Tf(a)Tj\nET\n0 5.012 m\n9 9 l\nf",
    );
}

/// However many places follow one another, each written relative to the one before it, the
/// last is as near as the first.
#[test]
fn no_error_adds_to_another() {
    let lines = "0.4321 -1.23456 Td [(a) 0.4 (b) 0.4 (c)] TJ [(a) 0.4 (b)] TJ ".repeat(500);
    let text = format!("BT /F 10 Tf {lines} ET");
    let boxes: String = (0..500)
        .map(|at| format!("{} {} 0.4321 1.23456 re ", 0.4321 * f64::from(at), 1.23456))
        .collect();
    for content in [text, format!("{boxes} f")] {
        for within in [0.004, 0.01, 0.3] {
            let made = rounded(&[content.as_bytes()], within);
            assert!(strays(content.as_bytes(), &made[0]) <= within, "{within}");
            assert!(4 * made[0].len() < 3 * content.len(), "{within}");
        }
    }
}

/// The sides of what is stroked are turned by so little that the pen's corners stay where
/// they are, to within the distance: a side much shorter than the pen is wide has more
/// decimals. A thin one, or a path that is filled, needs no more than the points do.
#[test]
fn a_pen_is_turned_by_no_more_than_the_distance() {
    let path = "0 0 m 0.0312 0.0124 l 0.0634 0.0261 l 0.0951 0.0387 l 5 2 l";
    rounds(
        0.05,
        &format!("0 w {path} S {path} f"),
        "0 w\n0 0 m\n.03 0 l\n.06 .03 l\n.1 .04 l\n5 2 l\nS\n\
         0 0 m\n.03 0 l\n.06 .03 l\n.1 .04 l\n5 2 l\nf",
    );
    let content = format!("4 w {path} S");
    let made = rounded(&[content.as_bytes()], 0.05);
    assert!(strays(content.as_bytes(), &made[0]) <= 0.05);
}

/// What no distance bounds stays: a path that is dashed; one of a stream that has one
/// where none belongs; and one that is stroked in two parts, neither of which knows of
/// the other.
#[test]
fn what_no_distance_bounds_stays() {
    rounds(
        0.1,
        "[3] 0 d 0 0 m 5.0123 0 l S 0 0 m 5.0123 0 l 9 9 l f [] 0 d 0 0 m 5.0123 0 l S",
        "[3]0 d\n0 0 m\n5.0123 0 l\nS\n0 0 m\n5 0 l\n9 9 l\nf[]0 d\n0 0 m\n5 0 l\nS",
    );
    rounds(
        0.1,
        "0 0 m 5.0123 0 l S 5.0123 0 l S",
        "0 0 m\n5.0123 0 l\nS\n5.0123 0 l\nS",
    );
    rounds(
        0.1,
        "0 0 m 5.0123 0 l 5 0 0 5 0 0 cm 0 1.0123 l S",
        "0 0 m\n5.0123 0 l\n5 0 0 5 0 0 cm\n0 1.0123 l\nS",
    );
    let parts: [&[u8]; 3] = [b"0 0 m 5.0123 0 l", b"5.0123 1 l S 0 0 m", b"1 1.0123 l f"];
    let made = rounded(&parts, 0.1);
    let made: Vec<_> = made
        .iter()
        .map(|part| String::from_utf8_lossy(part))
        .collect();
    assert_eq!(
        made,
        ["0 0 m\n5.0123 0 l", "5.0123 1 l\nS\n0 0 m", "1 1 l\nf"]
    );
    // Neither does one that no number is within.
    for within in [0.0, -1.0, f64::NAN] {
        let made = rounded(&[b"5.0123 0 m"], within);
        assert_eq!(made, [b"5.0123 0 m"], "{within}");
    }
}

/// How a stream is drawn is how it is at the most, of every time that it is, with what it
/// may take of the state it begins in.
#[test]
fn a_stream_is_held_to_the_largest_it_is_drawn_at() {
    let content = b"0 0 m 5.0123 0 l S BT /F 10 Tf [(a) 100.4 (b)] TJ ET";
    let drawn = |outer: &str| {
        let mut device = Beginning(None);
        let outer = format!("{outer} /X Do");
        interpret(outer.as_bytes(), Matrix::IDENTITY, &mut device, &Apart);
        device.0.expect("a form is drawn")
    };
    let made = |drawn: Drawn| {
        let rounding = Rounding::new(0.1, drawn);
        let mut by = Minifier::nested(Some(&Apart)).rounding(rounding);
        let made = made(&[content], |content, edits| {
            run(content, Matrix::IDENTITY, &Apart, None, edits, &mut by);
        });
        String::from_utf8_lossy(&made[0]).into_owned()
    };
    let as_it_is = drawn("");
    assert_eq!(
        made(as_it_is),
        "0 0 m\n5 0 l\nS\nBT/F 10 Tf[(a)100(b)]TJ\nET"
    );
    let large = drawn("40 0 0 1 0 0 cm");
    let own = "0 0 m\n5.012 0 l\nS\nBT/F 10 Tf[(a)100.4(b)]TJ\nET";
    assert_eq!(made(large), own);
    assert_eq!(made(large.or(as_it_is)), own);
    assert_eq!(made(as_it_is.or(large)), own);
    let stretched = drawn("4000 Tz");
    let own = "0 0 m\n5 0 l\nS\nBT/F 10 Tf[(a)100.4(b)]TJ\nET";
    assert_eq!(made(stretched.or(as_it_is)), own);
    let dashed = drawn("[1] 0 d");
    let own = "0 0 m\n5.0123 0 l\nS\nBT/F 10 Tf[(a)100(b)]TJ\nET";
    assert_eq!(made(dashed.or(as_it_is)), own);
}

/// How the form is drawn that is met first.
struct Beginning(Option<Drawn>);

impl Device for Beginning {
    fn reads_operations(&self) -> bool {
        true
    }
    fn operation(&mut self, operation: &Operation<'_>, state: &GraphicsState) {
        if operation.depth > 0 {
            self.0.get_or_insert(Drawn::begun_in(state, 1.0));
        }
    }
}

/// An operation as [`operation`] makes one, with decimals to spare.
fn precise() -> impl Strategy<Value = String> {
    let number = prop_oneof![
        3 => (-40_000_000..40_000_000).prop_map(|millionths| f64::from(millionths) / 1e6),
        2 => (-4_000..4_000).prop_map(|thousandths| f64::from(thousandths) / 1e3),
        1 => (-3..4).prop_map(f64::from),
    ];
    let operation = proptest::sample::select(OPERATIONS);
    let numbers = proptest::collection::vec(number, 6);
    (operation, numbers).prop_map(|(operation, numbers)| {
        let mut written = operation.to_string();
        for (at, number) in numbers.iter().enumerate() {
            written = written.replace(&format!("#{at}"), &number.to_string());
        }
        written
    })
}

proptest! {
    /// Whatever a stream holds, all that a device is told of it once it is rounded is
    /// within the distance of where it was; and so it is where only some of the streams
    /// that a page's content is made of are.
    #[test]
    fn what_is_drawn_stays_within_the_distance(
        content in proptest::collection::vec(precise(), 0..60),
        taken in proptest::collection::vec(any::<bool>(), 60),
        within in proptest::sample::select(vec![0.002, 0.01, 0.07, 1.0, 5.0]),
    ) {
        let content = content.join(" ");
        let parts: Vec<&[u8]> = content.split('|').map(str::as_bytes).collect();
        let made = rounded(&parts, within);
        let was = parts.join(&b"\n"[..]);
        let far = strays(&was, &made.join(&b"\n"[..]));
        prop_assert!(far <= within * (1.0 + 1e-9), "{far}");
        let some = made.iter().zip(&parts).zip(taken.iter().cycle());
        let some = some.map(|((made, part), taken)| if *taken { made } else { *part });
        let some = some.collect::<Vec<&[u8]>>().join(&b"\n"[..]);
        let far = strays(&was, &some);
        prop_assert!(far <= within * (1.0 + 1e-9), "{far}");
    }
}
