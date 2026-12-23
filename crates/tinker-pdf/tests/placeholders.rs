//! Placeholders found on a page as it reads, and values shown in their place
//! (`docs/design/page-objects.md`, "Text found on a line"): each value reads
//! back where its placeholder began, and nothing else on the page moves.

use tinker_pdf::page_objects::{
    self, Applied, EditError, ObjectId, ObjectKind, Placeholder, PlaceholderAlign, Replaced,
};
use tinker_pdf::{Dict, Document, DocumentEditor, FormXObject, Glyph, Object, WriteOptions};
use tinker_pdf_cos::PdfString;

mod content_grammar_support;
mod render_support;
mod text_edit_support;
mod written_support;
use text_edit_support::{
    builder, content, down, draws_as, in_glyphs, named, open, page_in, page_of, read, saved, shown,
    text, tight, width, Shown, BOLD, SANS,
};

fn placeholders(values: &[(&str, &str)]) -> Vec<Placeholder> {
    let values = values.iter();
    values
        .map(|(find, value)| Placeholder::new(*find, *value))
        .collect()
}

/// Page 0 of `bytes` with `values` in the place of what they are for, saved, and
/// what was replaced.
#[track_caller]
fn replaced(label: &str, bytes: &[u8], values: &[(&str, &str)]) -> (Document, Replaced) {
    let mut editor = open(bytes).editor();
    let page = read(&editor, 0);
    let made = page_objects::replace_placeholders(&mut editor, &page, &placeholders(values), &[]);
    let made = made.unwrap_or_else(|refused| panic!("{label}: {refused}"));
    assert!(
        !made.applied.written.is_empty(),
        "{label}: something is written"
    );
    (saved(label, &editor), made)
}

/// The glyphs of `all` less those that say one of `gone`, each time they stand
/// one after another, and where the first of each stood.
fn without(all: &[Shown], gone: &[&str]) -> (Vec<Shown>, Vec<(f64, f64)>) {
    let (mut kept, mut begun) = (Vec::new(), Vec::new());
    let mut at = 0;
    while let Some(glyph) = all.get(at) {
        let says = |text: &&&str| {
            let mut said = String::new();
            let mut glyphs = all[at..].iter();
            while said.len() < text.len() {
                said.push_str(&glyphs.next()?.text);
            }
            (said == ***text).then_some(all.len() - at - glyphs.len())
        };
        let found = gone.iter().find_map(|text| says(&text));
        match found {
            Some(glyphs) => {
                begun.push(glyph.at);
                at += glyphs;
            }
            None => {
                kept.push(glyph.clone());
                at += 1;
            }
        }
    }
    (kept, begun)
}

fn near((x, y): (f64, f64), (at_x, at_y): (f64, f64)) -> bool {
    (x - at_x).abs() < 1e-9 && (y - at_y).abs() < 1e-9
}

/// Asserts that page 0 of `is` shows what page 0 of `bytes` does with each of
/// `values` in the place of what it is for, or with nothing there: every other
/// glyph in the same font at the same place, and each value begun where its
/// placeholder was.
#[track_caller]
fn stands_in_place(label: &str, bytes: &[u8], is: &Document, values: &[(&str, &str)]) {
    let finds: Vec<&str> = values.iter().map(|(find, _)| *find).collect();
    let shows = values.iter().map(|(_, value)| *value);
    let shows: Vec<&str> = shows.filter(|value| !value.is_empty()).collect();
    let (rest, mut begun) = without(&shown(&open(bytes), 0), &finds);
    let (still, begins) = without(&shown(is, 0), &shows);
    let says = |glyphs: &[Shown]| -> Vec<String> {
        let glyphs = glyphs.iter();
        glyphs.map(|glyph| glyph.text.clone()).collect()
    };
    assert_eq!(says(&still), says(&rest), "{label}");
    for (still, rest) in still.iter().zip(&rest) {
        assert!(
            still.font == rest.font && near(still.at, rest.at),
            "{label}: {still:?}, {rest:?}"
        );
    }
    if shows.is_empty() {
        begun.clear();
    }
    assert_eq!(begins.len(), begun.len(), "{label}");
    for (begins, begun) in begins.iter().zip(&begun) {
        assert!(near(*begins, *begun), "{label}: {begins:?}, {begun:?}");
    }
}

/// **Every placeholder of a page reads back as its value** (ED-03.1): the page's
/// text is what it was with each value in the place of what stood for it, begun
/// where that began, and every other glyph is where it was. One is shown by one
/// run, one by the two halves of two runs, one by two fonts, one by a kerned
/// array, one by a `'` and a `"`, one in a form, and one in the codes of a
/// composite font.
#[test]
fn placeholders_are_replaced_and_read_back() {
    let mut builder = builder();
    assert!(builder.add_form(
        b"Fm0",
        &FormXObject {
            bbox: [0.0, 0.0, 300.0, 40.0],
            matrix: Some([0.5, 0.0, 0.0, 0.5, 20.0, 60.0]),
            group: None,
            content: b"BT /F0 20 Tf 5 10 Td (Signed: {{by}}) Tj ET",
        }
    ));
    builder.add_page(400.0, 400.0, |page| {
        page.text(
            b"F0",
            12.0,
            20.0,
            360.0,
            "Dear {{name}}, order {{no}} is on its way.",
        );
        page.raw(b"BT /F0 12 Tf 20 330 Td (Ship to {{to) Tj (wn}} by) Tj ( noon) Tj ET\n");
        page.raw(b"BT /F0 12 Tf 20 300 Td (Total {{su) Tj /F1 12 Tf (m}} net) Tj ET\n");
        page.raw(b"BT /F0 12 Tf 20 270 Td [(Due {) -20 ({da) 30 (te}) 15 (} sharp)] TJ ET\n");
        page.raw(b"BT /F0 12 Tf 14 TL 20 240 Td (Line one) Tj (is {{first}} here) ' ET\n");
        page.raw(b"BT /F0 12 Tf 14 TL 20 200 Td 2 1 (and {{second}} there) \" ET\n");
        let glyphs = in_glyphs("Ref {{code}} end");
        assert!(page.glyphs(b"C0", 12.0, 20.0, 150.0, &glyphs));
        assert!(page.form(b"Fm0"));
    });
    let bytes = builder.finish();
    written_support::authored("the page with placeholders", &bytes);
    let values = [
        ("{{name}}", "Ada"),
        ("{{no}}", "42"),
        ("{{town}}", "Oslo"),
        ("{{sum}}", "99"),
        ("{{date}}", "today"),
        ("{{first}}", "nothing"),
        ("{{second}}", "nobody"),
        ("{{code}}", "code"),
        ("{{by}}", "me"),
    ];
    let (is, made) = replaced("every placeholder", &bytes, &values);
    for (index, (find, _)) in values.iter().enumerate() {
        assert_eq!(made.count(index), 1, "{find}");
    }
    let mut expected = text(&open(&bytes), 0);
    for (find, value) in values {
        assert!(
            expected.contains(find),
            "{find} is on the page:\n{expected}"
        );
        expected = expected.replace(find, value);
    }
    assert_eq!(tight(&text(&is, 0)), tight(&expected));
    for says in [
        "Dear Ada",
        "order 42",
        "Ship to Oslo",
        "Total 99",
        "Due today",
        "is nothing",
        "and nobody",
        "Ref code",
        "Signed: me",
    ] {
        assert!(text(&is, 0).contains(says), "{says}:\n{}", text(&is, 0));
    }
    stands_in_place("every placeholder", &bytes, &is, &values);

    // The value is shown by the run that showed the first of the placeholder,
    // and in its font.
    let objects: Vec<String> = made
        .places
        .iter()
        .map(|place| place.object.to_string())
        .collect();
    let page = read(&open(&bytes).editor(), 0);
    for (place, object) in made.places.iter().zip(&objects) {
        let ObjectKind::Text(run) = &page.object(&place.object).expect("the run").kind else {
            panic!("{object} is no run");
        };
        let begins = values[place.placeholder].0.chars().next().expect("a brace");
        assert!(run.text.contains(begins), "{object}: {}", run.text);
    }
    assert!(objects.contains(&"11/0".to_string()), "{objects:?}");
}

/// Runs of `/F0` and of `/C0` that write `{x}` in the middle of what they show, at
/// its beginning, at its end and by itself, by every operator that shows text, a
/// line to each: under each state that moves a pen, by its name, with a run
/// before each and one that goes on from it. How many there are of each, too.
fn runs_with_one() -> Vec<(&'static str, String, usize)> {
    let shows = [
        "(ab{x}cd) Tj",
        "({x}cd) Tj",
        "(ab{x}) Tj",
        "({x}) Tj",
        "[-250 (a) 90 (b{) -40 (x) 17.5 (}c) 60 (d) -300] TJ",
        "[-250 ({x) 30 (}) -300 70] TJ",
        "(ab{x} cd) '",
        "1.5 0.75 (ab {x}cd) \"",
    ];
    let states = [
        "",
        "0.7 Tc 3.1 Tw",
        "83 Tz -0.4 Tc 4 Ts",
        "0.8 0.6 -0.6 0.8 60 {y} Tm 1 Tc",
        "-1 0 0 1 300 {y} Tm 120 Tz",
    ];
    let mut out = Vec::new();
    for state in states {
        let lines = shows.iter().enumerate().map(|(line, show)| {
            let y = (360 - 40 * line).to_string();
            let state = state.replace("{y}", &y);
            format!(
                "0 0.4 0.2 rg BT /F0 17 Tf 15 TL 60 {y} Td {state} (on ) Tj {show} (then on) Tj ET"
            )
        });
        out.push((state, lines.collect::<Vec<_>>().join("\n"), shows.len()));
    }
    let hex = |text: &str| {
        let glyphs = in_glyphs(text).into_iter();
        glyphs
            .map(|glyph| format!("{:04x}", glyph.id))
            .collect::<String>()
    };
    let [first, second, third, next] = [hex("ab{"), hex("x"), hex("}cd"), hex("then on")];
    let begin = "BT /C0 17 Tf 60 200 Td";
    let drawn = format!("{begin} [<{first}> 45 <{second}{third}>] TJ <{next}> Tj ET");
    out.push(("a composite font", drawn, 1));
    out
}

/// A page that draws `drawn`, before one that shows `text` in `/C0`, whose glyphs
/// say so then.
fn page_saying(text: &str, drawn: &str) -> Vec<u8> {
    let mut builder = builder();
    builder.add_page(400.0, 400.0, |page| {
        page.raw(drawn.as_bytes());
    });
    builder.add_page(400.0, 400.0, |page| {
        assert!(page.glyphs(b"C0", 9.0, 20.0, 20.0, &in_glyphs(text)));
    });
    builder.finish()
}

/// **Nothing but the placeholder moves**: whatever operator shows it, wherever in
/// its run it stands and whatever state moves the pen, the glyphs before it, after
/// it and in the next run stand where they stood, whether the value is wider than
/// it, narrower or nothing; and the page draws as the one with each piece in a run
/// of its own.
#[test]
fn what_stands_beside_a_placeholder_stays_there() {
    for (state, drawn, count) in runs_with_one() {
        for value in ["wide value", "i", ""] {
            let label = format!("{state}, {value:?}");
            let bytes = page_saying("wide value then on{}xab cd", &drawn);
            let (is, made) = replaced(&label, &bytes, &[("{x}", value)]);
            assert_eq!(made.count(0), count, "{label}");
            stands_in_place(&label, &bytes, &is, &[("{x}", value)]);
        }
    }

    let drawn = "0 0 1 rg BT /F0 20 Tf 1 Tc 30 200 Td [(ab{) -50 (x}cd)] TJ ( on) Tj ET";
    let bytes = page_of(&[drawn]);
    let (is, _) = replaced("drawn", &bytes, &[("{x}", "in")]);
    // 9.4.4: each glyph moves the pen by its width and the spacing after it.
    let ems = |text: &str| {
        text.chars()
            .map(|c| width(&SANS, c) * 20.0 + 1.0)
            .sum::<f64>()
    };
    let after = 30.0 + ems("ab{x}") + 0.05 * 20.0;
    let built = page_of(&[&format!(
        "0 0 1 rg BT /F0 20 Tf 1 Tc 30 200 Td (abin) Tj ET \
         BT 1 0 0 1 {after} 200 Tm (cd on) Tj ET"
    )]);
    draws_as("drawn", &is, &built);
}

/// What page 0 of `document` states and what it reads as: every `/ActualText` its
/// content has, and its text.
fn stated(document: &Document) -> (Vec<String>, String) {
    let page = read(&document.editor(), 0);
    let scopes = page.scopes().iter();
    let stated = scopes.filter_map(|scope| scope.props.as_ref()?.actual_text.clone());
    (stated.collect(), tight(&text(document, 0)))
}

/// **A sequence that states a text states the value with it** (14.9.4): one whose
/// glyphs say as much themselves, one whose glyphs say something else, one of two
/// lines, one that names its property list, which another names too and keeps, and
/// one a form stands in. Where the text it states does not hold the placeholder it
/// states none any more, and nor does one inside another.
#[test]
fn a_sequence_states_what_is_shown_in_it() {
    let builder = || {
        let mut builder = builder();
        assert!(builder.add_form(
            b"Fm0",
            &FormXObject {
                bbox: [0.0, 0.0, 300.0, 300.0],
                matrix: None,
                group: None,
                content: b"BT /F0 12 Tf 20 200 Td (for {{name}} only) Tj ET",
            }
        ));
        builder
    };
    let span = |text: &str, drawn: &str| {
        format!("/Span <</Lang (en) /ActualText ({text})>> BDC {drawn} EMC")
    };
    let line = |y: u32, text: &str| format!("BT /F0 12 Tf 20 {y} Td ({text}) Tj ET");
    let of = |text: &str| vec![text.to_string()];
    let cases = [
        (
            "its glyphs say so",
            span("to {{name}}.", &line(200, "to {{name}}.")),
            of("to Ada."),
            "toAda.",
        ),
        (
            "its glyphs say otherwise",
            span("to {{name}}.", &line(200, "x yz")),
            of("to Ada."),
            "toAda.",
        ),
        (
            "two lines",
            span(
                "to {{name}}, and on",
                &format!("{} {}", line(200, "to {{name}}, an-"), line(180, "d on")),
            ),
            of("to Ada, and on"),
            "toAda,andon",
        ),
        (
            "two lines, one of which it does not state",
            span(
                "to whom it may concern",
                &format!("{} {}", line(200, "to {{name}}"), line(180, "beside")),
            ),
            vec![],
            "toAdabeside",
        ),
        (
            "a form",
            span("for {{name}} alone", "/Fm0 Do"),
            of("for Ada alone"),
            "forAdaalone",
        ),
        (
            "one inside another",
            span(
                "to {{name}}.",
                &format!(
                    "{} {}",
                    line(200, "to "),
                    span("NN", &line(180, "{{name}}."))
                ),
            ),
            of("to Ada."),
            "toAda.",
        ),
        (
            "partly in it",
            format!(
                "BT /F0 12 Tf 20 200 Td (to {{{{na) Tj {} ET",
                span("me}}, then", "(me}}, then) Tj")
            ),
            of(", then"),
            "toAda,then",
        ),
        (
            "partly in one whose glyphs say otherwise",
            format!(
                "BT /F0 12 Tf 20 200 Td (to {{{{na) Tj {} ET",
                span("me}}, then", "(me}}, now) Tj")
            ),
            // One text for all its glyphs, so what is left of it goes along.
            of(""),
            "toAda,then",
        ),
        (
            "all of a sequence, shown by the run before it",
            format!(
                "BT /F0 12 Tf 20 200 Td (to {{{{na) Tj {} ET",
                span("me}}", "(m) Tj")
            ),
            of(""),
            "toAda",
        ),
    ];
    for (label, drawn, states, reads) in cases {
        let mut builder = builder();
        builder.add_page(400.0, 400.0, |page| {
            page.raw(drawn.as_bytes());
        });
        let bytes = builder.finish();
        let (is, made) = replaced(label, &bytes, &[("{{name}}", "Ada")]);
        assert_eq!(made.count(0), 1, "{label}");
        assert_eq!(
            stated(&is),
            (states, reads.to_string()),
            "{label}: {}",
            content(&is, 0)
        );
        // What else the list says stays.
        assert!(content(&is, 0).contains("/Lang (en)"), "{label}");
    }
}

/// What a sequence states of glyphs that show it is what each of them shows: the words of
/// a line set apart, with a space between them in the text it states alone, stay where they
/// are when one of them is replaced.
#[test]
fn a_stated_text_is_of_the_glyphs_that_show_it() {
    let bytes = page_of(&[
        "/Span <</ActualText (to {{name}}, and now)>> BDC BT /F0 12 Tf 20 200 Td \
         [(to) -300 ({{name}},) -300 (and) -300 (now)] TJ ET EMC",
    ]);
    let values = [("{{name}}", "Ada")];
    let (is, made) = replaced("words apart", &bytes, &values);
    assert_eq!(made.count(0), 1);
    stands_in_place("words apart", &bytes, &is, &values);
    assert_eq!(stated(&is).0, ["to Ada, and now"]);
}

/// A property list two sequences name (14.6.2) is copied for the one whose text
/// is another now, and goes on saying what it said of the other.
#[test]
fn a_property_list_two_sequences_name_is_copied() {
    // The second shows neither line the placeholder.
    let bytes = page_of(&[
        "/Span /MC0 BDC BT /F0 12 Tf 20 200 Td ({{name}}) Tj ET EMC",
        "/Span /MC0 BDC BT /F0 12 Tf 14 TL 20 100 Td (as it) Tj T* (was) Tj ET EMC",
    ]);
    let mut editor = open(&bytes).editor();
    let dict = |editor: &DocumentEditor, entries: Vec<(&[u8], Object)>| {
        let mut dict = Dict::new();
        for (key, value) in entries {
            dict.insert(editor.intern(key), value);
        }
        Object::Dict(dict)
    };
    let list = editor.allocate();
    let states = Object::String(PdfString::literal(b"{{name}}".to_vec()));
    let said = dict(
        &editor,
        vec![(b"MCID", Object::Int(7)), (b"ActualText", states)],
    );
    editor.put(list, said);
    let page = editor.page_ref(0).expect("the page");
    let mut resources = editor.page_resources(page).expect("its resources");
    let lists = dict(&editor, vec![(b"MC0", Object::Ref(list))]);
    resources.insert(editor.intern(b"Properties"), lists);
    let Some(Object::Dict(mut dict)) = editor.get(page) else {
        panic!("a page");
    };
    dict.insert(editor.intern(b"Resources"), Object::Dict(resources));
    editor.put(page, Object::Dict(dict));

    let page = read(&editor, 0);
    let values = placeholders(&[("{{name}}", "Ada")]);
    let made = page_objects::replace_placeholders(&mut editor, &page, &values, &[]);
    assert_eq!(made.expect("it is replaced").count(0), 1);
    let is = saved("a shared list", &editor);
    assert_eq!(stated(&is).0, ["Ada", "{{name}}"]);
    let page = read(&is.editor(), 0);
    let ids = page.scopes().iter().map(|scope| scope.props.as_ref()?.mcid);
    assert_eq!(ids.collect::<Vec<_>>(), [Some(7), Some(7)]);
    assert!(content(&is, 0).contains("/Span /MC0 BDC BT /F0 12 Tf 14 TL"));
}

/// **A placeholder is found as the page reads**: whatever order its parts are
/// drawn in; the longest of those that begin at a place, and the first of two
/// alike; across white space of any kind, drawn or only left, and across as much of
/// it; every time it stands there; beside another, and where the end of one is the
/// beginning of the next. Not over a gap it does not have, on another line or in
/// another case; and one for no text is never found.
#[test]
fn a_placeholder_is_found_as_the_page_reads() {
    let line = |y: u32, shows: &str| format!("BT /F0 12 Tf 20 {y} Td {shows} ET");
    // `to {na` is 30.696 points wide.
    let last_first = "BT /F0 12 Tf 50.696 200 Td (me}!) Tj 1 0 0 1 20 200 Tm (to {na) Tj ET";
    /// What it is of, what is drawn, the placeholders with their values, how often
    /// each is found, and what the page then reads as.
    type Case<'c> = (
        &'c str,
        String,
        &'c [(&'c str, &'c str)],
        &'c [usize],
        &'c str,
    );
    let cases: [Case<'_>; 12] = [
        (
            "drawn from its end",
            last_first.to_string(),
            &[("{name}", "9")],
            &[1],
            "!to9",
        ),
        (
            "the longest",
            line(200, "({n}{name}{na}) Tj"),
            &[("{n", "1"), ("{name}", "2"), ("{n}", "3"), ("{n}", "4")],
            &[1, 1, 1, 0],
            "321a}",
        ),
        (
            "white space drawn",
            line(200, "(<first   name>, <first\\240name>) Tj"),
            &[("<first name>", "Ada")],
            &[2],
            "Ada,Ada",
        ),
        (
            "white space left",
            line(
                200,
                "[(<first) -400 (name>, <) -20 (first) -4000 (name>)] TJ",
            ),
            &[("<first\tname>", "Ada")],
            &[2],
            "Ada,Ada",
        ),
        (
            "as often as it stands there",
            line(200, "({x}{x}, {x}) Tj ({x) Tj (}) Tj"),
            &[("{x}", "9")],
            &[4],
            "99,99",
        ),
        (
            "overlapping",
            line(200, "(xxxxx) Tj"),
            &[("xx", "9")],
            &[2],
            "99x",
        ),
        (
            "over a gap",
            line(200, "[({na) -900 (me})] TJ"),
            &[("{name}", "9")],
            &[0],
            "{name}",
        ),
        (
            "on two lines",
            format!("{} {}", line(200, "({na) Tj"), line(186, "(me}) Tj")),
            &[("{name}", "9"), ("{na me}", "9")],
            &[0, 0],
            "{name}",
        ),
        (
            "in another case",
            line(200, "({Name}) Tj"),
            &[("{name}", "9")],
            &[0],
            "{Name}",
        ),
        (
            "for nothing",
            line(200, "(Name) Tj"),
            &[("", "9"), (" ", "9")],
            &[0, 0],
            "Name",
        ),
        (
            "of white space",
            line(200, "(a b) Tj"),
            &[(" ", "-")],
            &[1],
            "a-b",
        ),
        (
            "a value on several lines",
            line(200, "(a{x}b) Tj"),
            &[("{x}", "1\r\n2\n3\t4")],
            &[1],
            "a1234b",
        ),
    ];
    for (label, drawn, values, counts, reads) in cases {
        let bytes = page_of(&[&drawn]);
        let mut editor = open(&bytes).editor();
        let page = read(&editor, 0);
        let made =
            page_objects::replace_placeholders(&mut editor, &page, &placeholders(values), &[]);
        let made = made.unwrap_or_else(|refused| panic!("{label}: {refused}"));
        let found: Vec<usize> = (0..values.len()).map(|index| made.count(index)).collect();
        assert_eq!(found, counts, "{label}");
        assert_eq!(found.iter().sum::<usize>(), made.places.len(), "{label}");
        if made.places.is_empty() {
            assert_eq!(made.applied, Applied::default(), "{label}");
            assert!(
                !editor.is_dirty(),
                "{label}: nothing found, nothing written"
            );
        }
        assert_eq!(tight(&text(&saved(label, &editor), 0)), reads, "{label}");
    }
}

/// **A list one value of which cannot be shown replaces nothing** (ED-03.1): a
/// character in a column that the run's font has no code for, or no glyph of its
/// subset, and no face at hand draws, is refused by name, with the run it was to be
/// shown by, and the document saves as it was.
#[test]
fn a_value_nothing_shows_changes_nothing() {
    let mut builder = tinker_pdf::DocumentBuilder::new();
    assert!(builder.add_cid_font(b"C0", b"LiberationSans", &SANS));
    builder.add_page(400.0, 400.0, |page| {
        for (x, line) in [(300.0, "{one} and {two}"), (200.0, "to {three}")] {
            assert!(page.glyphs(b"C0", 12.0, x, 360.0, &in_glyphs(line)));
        }
    });
    // A code that says it stands for something the subset has nothing of.
    let unseen = '\u{10FFFC}';
    let bytes = {
        let mut editor = open(&down(&builder.finish())).editor();
        let font = named(&editor, 0, b"C0");
        let [Glyph { id, .. }] = in_glyphs("Z")[..] else {
            panic!("one glyph");
        };
        let texts = [(u32::from(id), unseen.to_string())].into();
        editor.add_to_unicode(font, &texts).expect("it is added");
        editor.save(&WriteOptions::default())
    };
    let refused = |values: &[(&str, &str)]| {
        let mut editor = open(&bytes).editor();
        let page = read(&editor, 0);
        let values = placeholders(values);
        let made = page_objects::replace_placeholders(&mut editor, &page, &values, &[]);
        assert!(!editor.is_dirty(), "{values:?}");
        let whole = |editor: &DocumentEditor| editor.save(&WriteOptions::default());
        assert_eq!(whole(&editor), whole(&open(&bytes).editor()), "{values:?}");
        made.expect_err("a character of it cannot be shown")
    };
    match refused(&[("{one}", "tone"), ("{three}", "\u{10FFFD}")]) {
        EditError::NoCode {
            object,
            character: '\u{10FFFD}',
            font,
        } => {
            assert_eq!(object, ObjectId::from(1));
            assert!(font.ends_with("+LiberationSans"), "{font}");
        }
        other => panic!("{other}"),
    }
    match refused(&[("{one}", "tone"), ("{two}", &unseen.to_string())]) {
        EditError::NoGlyph {
            object, character, ..
        } => assert_eq!((object, character), (ObjectId::from(0), unseen)),
        other => panic!("{other}"),
    }
}

/// A page read before another edit was made to it is refused, and one read again
/// is replaced again.
#[test]
fn a_page_is_read_again_to_replace_again() {
    let bytes = page_of(&["BT /F0 12 Tf 20 200 Td (to {a} and {b}, {a}) Tj ET"]);
    let mut editor = open(&bytes).editor();
    let first = read(&editor, 0);
    let replace = |editor: &mut DocumentEditor, page, values| {
        page_objects::replace_placeholders(editor, page, &placeholders(values), &[])
    };
    let made = replace(&mut editor, &first, &[("{a}", "{b}")]);
    assert_eq!(made.expect("they are replaced").count(0), 2);
    let stale = replace(&mut editor, &first, &[("{b}", "it")]);
    assert_eq!(stale, Err(EditError::Stale));
    let again = read(&editor, 0);
    let made = replace(&mut editor, &again, &[("{b}", "it")]);
    assert_eq!(made.expect("they are replaced").count(0), 3);
    assert_eq!(tight(&text(&saved("twice", &editor), 0)), "toitandit,it");

    let mut other = open(&page_of(&[])).editor();
    let another = replace(&mut other, &again, &[("{b}", "it")]);
    assert_eq!(another, Err(EditError::OtherDocument));
}

/// Hebrew, whose line reads from its right, takes a value where its placeholder
/// begins to be read, at the right of it, and in the direction the value itself
/// has: the page reads as it did with the value in the place of the placeholder,
/// and the rest of the line stands where it stood.
#[test]
fn a_value_is_shown_in_its_own_direction() {
    let (before, after) = (
        "\u{05E9}\u{05DC}\u{05D5}\u{05DD} ",
        " \u{05E2}\u{05D5}\u{05DC}\u{05DD}",
    );
    let hebrew = "\u{05D0}\u{05D3}\u{05D9}";
    let backwards = |text: &str| text.chars().rev().collect::<String>();
    let line = [&backwards(after), "%name%", &backwards(before)].concat();
    let mut builder = builder();
    builder.add_page(400.0, 400.0, |page| {
        assert!(page.glyphs(b"C0", 16.0, 60.0, 200.0, &in_glyphs(&line)));
    });
    // Glyphs of the values, which say what they stand for.
    builder.add_page(400.0, 400.0, |page| {
        let glyphs = in_glyphs("\u{05D0}\u{05D3}\u{05D9} 42 Ada ()");
        assert!(page.glyphs(b"C0", 16.0, 60.0, 200.0, &glyphs));
    });
    let bytes = builder.finish();
    assert_eq!(
        text(&open(&bytes), 0).trim(),
        [before, "%name%", after].concat()
    );
    let (was, begins) = (shown(&open(&bytes), 0), after.chars().count());
    let right = was[begins + "%name%".len() - 1].to;
    for (value, drawn) in [
        ("Ada", "Ada".to_string()),
        ("42", "42".to_string()),
        (hebrew, backwards(hebrew)),
        // UAX #9 L4: a bracket turned has the glyph of the one it faces.
        (&format!("({hebrew})"), format!("({})", backwards(hebrew))),
        (&format!("{hebrew} 42"), format!("42 {}", backwards(hebrew))),
    ] {
        let (is, made) = replaced(value, &bytes, &[("%name%", value)]);
        assert_eq!(made.count(0), 1, "{value}");
        assert_eq!(
            text(&is, 0).trim(),
            [before, value, after].concat(),
            "{value}"
        );
        let is = shown(&is, 0);
        let set = &is[begins..is.len() - before.chars().count()];
        let says: String = set.iter().map(|glyph| &*glyph.text).collect();
        assert_eq!(says, drawn, "{value}");
        let last = set.last().expect("a glyph").to;
        assert!(
            (last.0 - right.0).abs() < 1e-3,
            "{value}: {last:?}, {right:?}"
        );
        for (is, was) in is[..begins].iter().zip(&was) {
            assert!(
                is.text == was.text && near(is.at, was.at),
                "{value}: {is:?}"
            );
        }
        for (is, was) in is
            .iter()
            .rev()
            .zip(was.iter().rev())
            .take(before.chars().count())
        {
            assert!(
                is.text == was.text && near(is.at, was.at),
                "{value}: {is:?}"
            );
        }
    }
}

/// The descendant of a composite font of no program, whose glyphs are half an em
/// wide and go down an em, but for the one of CID 5: 0.7 of one, and 0.6.
const DESCENDANT: &str = "/DescendantFonts [<< /Type /Font /Subtype /CIDFontType2 \
    /BaseFont /Any /DW 500 /DW2 [880 -1000] /W [5 [700]] /W2 [5 [-600 350 800]] \
    /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> >>]";

/// What the codes 1 to 6 of such a font say: `a`, `{`, `x`, `}`, `b` and hiragana
/// a.
const COLUMN: &str = "begincmap 1 begincodespacerange <0000> <ffff> endcodespacerange \
    6 beginbfchar <0001> <0061> <0002> <007B> <0003> <0078> <0004> <007D> <0005> <0062> \
    <0006> <3042> endbfchar endcmap";

/// A page that shows `shown` down a column, in that font by those codes.
fn page_down(shown: &str) -> Vec<u8> {
    let font = format!(
        "/Subtype /Type0 /BaseFont /Any /Encoding /Identity-V /ToUnicode 11 0 R {DESCENDANT}"
    );
    page_in(&font, &[COLUMN], shown)
}

/// A value is shown in any kind of font, and what stands beside the placeholder
/// stays there: one whose codes are of one byte and of two, one whose glyphs are
/// procedures, and one that writes down a column, whose value goes down it too.
#[test]
fn every_kind_of_font_takes_a_value() {
    let mixed =
        format!("/Subtype /Type0 /BaseFont /Any /Encoding 11 0 R /ToUnicode 12 0 R {DESCENDANT}");
    let spaces = "2 begincodespacerange <20> <7e> <8140> <fefe> endcodespacerange";
    let encoding = format!(
        "/CMapName /Mixed def begincmap {spaces} \
         2 begincidrange <20> <7e> 1 <8140> <817e> 200 endcidrange endcmap"
    );
    let says = format!(
        "begincmap {spaces} 1 beginbfrange <20> <7e> <0020> endbfrange \
         1 beginbfchar <8141> <3042> endbfchar endcmap"
    );
    let procedures = "/Subtype /Type3 /FontBBox [0 0 1000 1000] /FontMatrix [0.001 0 0 0.001 0 0] \
        /CharProcs << /a 11 0 R /b 11 0 R /braceleft 11 0 R /x 11 0 R /braceright 11 0 R >> \
        /Encoding << /Differences [97 /a /b 120 /x 123 /braceleft 125 /braceright] >> \
        /FirstChar 97 /LastChar 125 /Widths [500 600 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 \
        450 0 0 300 0 350]";
    let cases = [
        (
            "codes of one byte and of two",
            page_in(&mixed, &[&encoding, &says], "[(a{) 40 (x}b)] TJ (b) Tj"),
            "\u{3042}a\u{3042}\u{3042}",
        ),
        (
            "glyphs that are procedures",
            page_in(
                procedures,
                &["500 0 d0 0 0 400 700 re f"],
                "[(a{) 40 (x}b)] TJ (b) Tj",
            ),
            "xaaa",
        ),
        (
            "a column",
            page_down("[<00010002> 40 <000300040005>] TJ <0005> Tj"),
            "\u{3042}x\u{3042}",
        ),
    ];
    for (label, bytes, value) in cases {
        for value in [value, "x", ""] {
            let mut editor = open(&bytes).editor();
            let page = read(&editor, 0);
            let values = [("{x}", value)];
            let made =
                page_objects::replace_placeholders(&mut editor, &page, &placeholders(&values), &[]);
            let made = made.unwrap_or_else(|refused| panic!("{label}: {refused}"));
            assert_eq!(made.count(0), 1, "{label}");
            let saved = editor.save(&WriteOptions::default());
            let is = written_support::rewritten(label, &bytes, saved);
            content_grammar_support::holds(label, &is, 0);
            assert_eq!(tight(&text(&is, 0)), format!("a{value}bb"), "{label}");
            stands_in_place(label, &bytes, &is, &values);
        }
    }
}

/// Page 0 of `bytes` with the value of `placeholder`, which it shows once, in the
/// place of what it is for: every glyph of it.
#[track_caller]
fn with_one(label: &str, bytes: &[u8], placeholder: Placeholder) -> Vec<Shown> {
    let mut editor = open(bytes).editor();
    let page = read(&editor, 0);
    let made = page_objects::replace_placeholders(&mut editor, &page, &[placeholder], &[]);
    let made = made.unwrap_or_else(|refused| panic!("{label}: {refused}"));
    assert_eq!(made.count(0), 1, "{label}");
    shown(&saved(label, &editor), 0)
}

/// Where a text `wide` begins that `align` holds in a room that begins at `from`
/// and is `room` long.
#[track_caller]
fn begins(align: PlaceholderAlign, (from, room, wide): (f64, f64, f64)) -> f64 {
    match align {
        PlaceholderAlign::Left => from,
        PlaceholderAlign::Center => from + (room - wide) / 2.0,
        PlaceholderAlign::Right => from + room - wide,
        other => panic!("where {other:?} is depends on the line"),
    }
}

/// Asserts that `glyphs` say `says` and stand, by how far along their line `along`
/// has a point, where a text begins and ends that `align` holds in a room, both as
/// [`begins`] takes them: to what a number of a `TJ` is written to.
#[track_caller]
fn stands_as(
    label: &str,
    (glyphs, says): (&[Shown], &str),
    along: impl Fn((f64, f64)) -> f64,
    align: PlaceholderAlign,
    extent: (f64, f64, f64),
) {
    let said: String = glyphs.iter().map(|glyph| &*glyph.text).collect();
    assert_eq!(said, says, "{label}");
    let (begins, wide) = (begins(align, extent), extent.2);
    let (first, last) = (&glyphs[0], &glyphs[glyphs.len() - 1]);
    let is = (along(first.at), along(last.to));
    let near = |is: f64, wanted: f64| (is - wanted).abs() < 1e-4;
    assert!(
        near(is.0, begins) && near(is.1, begins + wide),
        "{label}: {is:?}, not from {begins} on for {wide}"
    );
}

/// **A value stands where its placeholder is asked to have it** (ED-03.2): against
/// the left of the room the placeholder took up, against the right of it, or in the
/// middle of it, as the widths of the font have its glyphs; and unasked, where the
/// placeholder begins to be read. One that is wider goes over on the other side, or
/// on both. Whatever spaces the glyphs, scales them or turns their line, over two
/// runs in two fonts, on a line that reads from its right, and down a column.
#[test]
fn replacements_align_as_asked() {
    use PlaceholderAlign::{Center, Left, Right, Start};
    for (state, spacing, word, scale) in [
        ("", 0.0, 0.0, 1.0),
        ("0.7 Tc 3.1 Tw", 0.7, 3.1, 1.0),
        ("83 Tz -0.4 Tc 4 Ts", -0.4, 0.0, 0.83),
    ] {
        // 9.4.4: how far the glyphs of a text move the pen, and how wide it is,
        // the spacing after its last no part of it.
        let moves = |face: &[u8], text: &str| -> f64 {
            let glyphs = text.chars().map(|c| {
                let word = if c == ' ' { word } else { 0.0 };
                (width(face, c) * 17.0 + spacing + word) * scale
            });
            glyphs.sum()
        };
        let wide = |face: &[u8], text: &str| moves(face, text) - spacing * scale;
        for matrix in [
            [1.0, 0.0, 0.0, 1.0, 60.0, 200.0],
            [0.8, 0.6, -0.6, 0.8, 60.0, 60.0],
            [-1.5, 0.0, 0.0, 1.5, 380.0, 200.0],
        ] {
            let [a, b, _, _, e, f] = matrix;
            let along = |(x, y): (f64, f64)| ((x - e) * a + (y - f) * b) / (a * a + b * b);
            let place = matrix.map(|number| number.to_string()).join(" ");
            let bytes = page_of(&[&format!(
                "BT /F0 17 Tf {state} {place} Tm (ab{{x) Tj \
                 /F1 17 Tf (y}} on) Tj /F0 17 Tf ( it) Tj ET"
            )]);
            let room = moves(&SANS, "{x") + wide(&BOLD, "y}");
            for value in ["i", "a much wider value"] {
                for (align, held) in [
                    (Start, Left),
                    (Left, Left),
                    (Center, Center),
                    (Right, Right),
                ] {
                    let label = format!("{state:?} {matrix:?}, {value:?} {align:?}");
                    let placeholder = Placeholder::new("{xy}", value).aligned(align);
                    let is = with_one(&label, &bytes, placeholder);
                    let set = (&is[2..2 + value.len()], value);
                    let extent = (moves(&SANS, "ab"), room, wide(&SANS, value));
                    stands_as(&label, set, along, held, extent);
                }
            }
        }
    }

    // A Hebrew line, which begins at its right.
    let (left, right) = ("\u{05DD}\u{05DC} ", " \u{05E9}\u{05D5}");
    let mut builder = builder();
    for line in [&*[left, "%name%", right].concat(), "Ada 42"] {
        builder.add_page(400.0, 400.0, |page| {
            assert!(page.glyphs(b"C0", 16.0, 60.0, 200.0, &in_glyphs(line)));
        });
    }
    let bytes = builder.finish();
    let wide = |text: &str| text.chars().map(|c| width(&SANS, c) * 16.0).sum::<f64>();
    for (align, held) in [
        (Start, Right),
        (Left, Left),
        (Center, Center),
        (Right, Right),
    ] {
        let label = format!("from the right, {align:?}");
        let placeholder = Placeholder::new("%name%", "Ada 42").aligned(align);
        let is = with_one(&label, &bytes, placeholder);
        let begins = left.chars().count();
        let set = (&is[begins..begins + "Ada 42".len()], "Ada 42");
        let extent = (60.0 + wide(left), wide("%name%"), wide("Ada 42"));
        stands_as(&label, set, |(x, _)| x, held, extent);
    }

    // A column of glyphs an em long and, of `b`, 0.6 of one, at 20 points: from 300
    // down, and each a point closer to the last, which is what a positive `Tc` does
    // there (9.3.2).
    let bytes = page_down("[<00010002> 40 <000300040005>] TJ <0005> Tj");
    for (align, held) in [
        (Start, Left),
        (Left, Left),
        (Center, Center),
        (Right, Right),
    ] {
        let label = format!("down a column, {align:?}");
        let mut editor = open(&bytes).editor();
        let page = read(&editor, 0);
        let placeholder = Placeholder::new("{x}", "xb").aligned(align);
        let made = page_objects::replace_placeholders(&mut editor, &page, &[placeholder], &[]);
        assert_eq!(made.expect("it is replaced").count(0), 1, "{label}");
        let is = shown(&open(&editor.save(&WriteOptions::default())), 0);
        // The same shown from where it is to begin.
        let extent = (19.0, 19.0 + 0.8 + 19.0 + 20.0, 19.0 + 12.0);
        let from = 300.0 - begins(held, extent);
        let wanted = page_down(&format!("<0001> Tj 1 0 0 1 60 {from} Tm <00030005> Tj"));
        let wanted = shown(&open(&wanted), 0);
        for (is, wanted) in is[1..3].iter().zip(&wanted[1..]) {
            assert_eq!(is.text, wanted.text, "{label}");
            let corners = [(is.at, wanted.at), (is.to, wanted.to)];
            let near = |(is, wanted): ((f64, f64), (f64, f64))| {
                (is.0 - wanted.0).abs() < 1e-4 && (is.1 - wanted.1).abs() < 1e-4
            };
            assert!(corners.into_iter().all(near), "{label}: {corners:?}");
        }
    }
}
