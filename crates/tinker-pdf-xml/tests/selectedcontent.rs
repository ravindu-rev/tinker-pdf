//! Customizable `<select>`: the copy of its selected option that a
//! `<selectedcontent>` in a `<select>`'s button holds once the page is parsed.
//!
//! html5lib's suite has four trees of it (`webkit02.dat#45` to `#48`, held by
//! `tests/html5lib.rs`). These are the rest of what HTML §4.10.7, §4.10.10 and
//! §4.10.17 say of a parser with scripting disabled: which option is selected, by its
//! own attribute, its group's and its select's, wherever the parser puts it; when the
//! copy is taken, and what of an option is not in it; and what a copy may cost.

use tinker_pdf_xml::html::{self, Document, NodeData};
use tinker_pdf_xml::limits::{MAX_HTML_CLONE_BYTES, MAX_XML_TOKENS};
use tinker_pdf_xml::{Error, Limits};

/// What is in `node`, written `name(…)` for an element, its text as it is.
fn written(document: &Document, node: usize, out: &mut String) {
    let Some(entry) = document.nodes().get(node) else {
        return;
    };
    match &entry.data {
        NodeData::Text(text) => out.push_str(text),
        NodeData::Element(element) => {
            out.push_str(&element.name);
            out.push('(');
            if let Some(contents) = element.template_contents {
                out.push_str("content ");
                written(document, contents, out);
            }
            inside(document, node, out);
            out.push(')');
        }
        _ => inside(document, node, out),
    }
}

fn inside(document: &Document, node: usize, out: &mut String) {
    for &child in &document.nodes()[node].children {
        written(document, child, out);
    }
}

fn elements<'d>(document: &'d Document, name: &'d str) -> impl Iterator<Item = usize> + 'd {
    // By a walk of the tree: the arena has what was taken out of it too.
    let mut left = vec![document.root()];
    std::iter::from_fn(move || {
        while let Some(node) = left.pop() {
            let entry = &document.nodes()[node];
            left.extend(entry.children.iter().rev());
            if entry.element().is_some_and(|element| element.name == name) {
                return Some(node);
            }
        }
        None
    })
}

/// What each `<selectedcontent>` of `markup` holds, in tree order.
fn shown(markup: &str) -> Vec<String> {
    let document = html::parse(markup, &Limits::DEFAULT);
    assert_eq!(document.stopped(), None, "{markup}");
    elements(&document, "selectedcontent")
        .map(|node| {
            let mut out = String::new();
            inside(&document, node, &mut out);
            out
        })
        .collect()
}

/// `options` in a select with a button that shows the selected one, and what it shows.
#[track_caller]
fn shows(options: &str, expected: &str) {
    let markup = format!("<select><button><selectedcontent></selectedcontent></button>{options}");
    for markup in [
        markup.clone(),
        // Closed, and with more behind it.
        format!("{markup}</select><p>after"),
        // The last of the page's start tags said in capitals.
        markup.replace("selectedcontent", "SelectedContent"),
    ] {
        assert_eq!(shown(&markup), [expected], "{markup}");
    }
}

/// **The option that is shown is the selected one**: the first that is not disabled
/// where none states it, the last that states it where more than one does.
#[test]
fn the_selected_option_is_the_one_shown() {
    shows("", "");
    shows("<option>one", "one");
    shows("<option>one<option>two<option>three", "one");
    shows("<option>one<option selected>two<option>three", "two");
    shows(
        "<option>one<option selected>two<option selected>three",
        "three",
    );
    shows("<option disabled>one<option>two", "two");
    shows("<option disabled>one<option disabled>two", "");
    // One that states it is selected though it is disabled.
    shows("<option>one<option selected disabled>two", "two");
    // A group's state is its options', and not that of one behind its rule.
    shows(
        "<optgroup disabled><option>one</optgroup><option>two",
        "two",
    );
    shows("<optgroup label=g><option>one</optgroup><option>two", "one");
    shows("<option></option><option>two", "");
}

/// Which options are a select's: not those of a select, a list or another option in
/// it, and not those of a group in a group.
#[test]
fn an_option_of_something_else_is_none_of_the_selects() {
    shows("<datalist><option>one</datalist><option>two", "two");
    shows(
        "<optgroup><div><optgroup><option>one</optgroup></div></optgroup><option>two",
        "two",
    );
    // Elements that are none of these stand between without a word.
    shows("<div><span><option>one</span></div><option>two", "one");
    // An option that no select has shows nowhere, and is no error.
    let outside = "<option>one<selectedcontent></selectedcontent><select><option>two</select>";
    assert_eq!(shown(outside), [""]);
}

/// A select of more than one row has nothing selected until something is, and one that
/// takes more than one option shows them all.
#[test]
fn a_select_of_rows_and_one_of_many_choices() {
    let select = |attributes: &str| {
        format!(
            "<select {attributes}><button><selectedcontent></selectedcontent></button>\
             <option>one<option class=b selected>two</select>"
        )
    };
    let unselected = |attributes: &str| select(attributes).replace(" selected>", ">");
    for (attributes, chosen, first) in [
        ("size=1", "two", "one"),
        ("size=' +1px'", "two", "one"),
        ("size=4", "two", ""),
        ("size=0", "two", ""),
        ("size=x", "two", "one"),
        ("size=-3", "two", "one"),
        ("size=99999999999999", "two", ""),
        // All of them, each an option with what it says of itself.
        (
            "multiple",
            "option(one)option(two)",
            "option(one)option(two)",
        ),
        (
            "multiple size=1",
            "option(one)option(two)",
            "option(one)option(two)",
        ),
    ] {
        assert_eq!(shown(&select(attributes)), [chosen], "{attributes}");
        assert_eq!(shown(&unselected(attributes)), [first], "{attributes}");
    }
    let document = html::parse(&select("multiple"), &Limits::DEFAULT);
    let copied = elements(&document, "option").nth(1).expect("the copy");
    let copied = document.nodes()[copied].element().expect("an element");
    assert_eq!(copied.attribute("class"), Some("b"));
    assert_eq!(copied.attribute("selected"), Some(""));
}

/// What an option holds is in its copy, but for what would run or load again.
#[test]
fn a_copy_has_what_the_option_has() {
    shows(
        "<option>one <b class=x>b<i>i</i></b><!-- c --><img src=a> two",
        "one b(bi(i))img() two",
    );
    shows(
        "<option>a<script>s</script>b<iframe>f</iframe><object>o</object><embed>c\
         <svg><script>s</script><title>t</title></svg>",
        "abcsvg(title(t))",
    );
    // A template's contents are copied with it.
    shows(
        "<option>a<template><b>t</b></template>",
        "atemplate(content b(t))",
    );
    // In what language and of what class the copy is, its attributes say.
    let document = html::parse(
        "<select><button><selectedcontent></selectedcontent></button>\
         <option><b class=x lang=fr>un</b></select>",
        &Limits::DEFAULT,
    );
    let bold: Vec<_> = elements(&document, "b").collect();
    assert_eq!(bold.len(), 2);
    let [copy, own] = [bold[0], bold[1]].map(|node| document.nodes()[node].element());
    assert_eq!(copy, own);
}

/// A copy is of the select it stands in, wherever in it: more than one, behind the
/// options, and none in an option or in another select's.
#[test]
fn every_selectedcontent_of_a_select_is_its_copy() {
    let two = "<select><button><selectedcontent></selectedcontent>|<selectedcontent>\
               </selectedcontent></button><option>one";
    assert_eq!(shown(two), ["one", "one"]);
    let behind = "<select><option>one<option selected>two</option><div><selectedcontent>";
    assert_eq!(shown(behind), ["two"]);
    // In an option it would be a copy in itself.
    let inside = "<select><option>one<selectedcontent></selectedcontent></select>";
    assert_eq!(shown(inside), [""]);
    // Two selects, each with its own.
    let one = |name: &str| {
        format!(
            "<select><button><selectedcontent></selectedcontent></button><option>{name}</select>"
        )
    };
    assert_eq!(shown(&(one("a") + &one("b"))), ["a", "b"]);
    // What stands in it goes when an option comes, and not before.
    let full = "<select><button><selectedcontent>before</selectedcontent></button>";
    assert_eq!(shown(full), ["before"]);
    assert_eq!(shown(&format!("{full}<option>x")), ["x"]);
    assert_eq!(shown(&format!("{full}<option disabled>x")), ["before"]);
    // And no select, no copy.
    assert_eq!(
        shown("<selectedcontent>as it is</selectedcontent>"),
        ["as it is"]
    );
}

/// The parser puts an option elsewhere than where it was written, and what is selected
/// is told by where it came to stand.
#[test]
fn what_is_moved_is_selected_where_it_comes_to_stand() {
    // Out of a table, in front of it: the last in the tree is the one in the cell.
    shows(
        "<table><tr><td><option selected>in</option></td></tr><option selected>out</table>",
        "in",
    );
    // A misnested tag has the options it is round moved one after another, so that
    // each that goes leaves the next one selected, and the last of them stays so.
    let document = html::parse(
        "<select><button><selectedcontent></selectedcontent></button>\
         <b><div><option>one</option><option>two</option></b></div>",
        &Limits::DEFAULT,
    );
    let mut tree = String::new();
    let select = elements(&document, "select").next().expect("a select");
    written(&document, select, &mut tree);
    assert_eq!(
        tree,
        "select(button(selectedcontent(two))b()div(b(option(one)option(two))))"
    );
}

/// **A copy is held to what a page may cost**: the bytes it takes are a clone's, and
/// its nodes the parse's, and past either the parse stops by its name with the tree as
/// it was.
#[test]
fn copies_stop_at_their_caps() {
    // One option of a hundred thousand letters, and a copy of it for each of seven
    // hundred: seventy megabytes of a hundred and twenty kilobytes.
    let markup = |copies: usize| {
        format!(
            "<select><button>{}</button><option>{}</select>",
            "<selectedcontent></selectedcontent>".repeat(copies),
            "x".repeat(100_000)
        )
    };
    let over = html::parse(&markup(700), &Limits::DEFAULT);
    assert_eq!(over.stopped(), Some(Error::CloneCap));
    let text = |document: &Document| -> usize {
        let texts = document.nodes().iter().filter_map(|node| match &node.data {
            NodeData::Text(text) => Some(text.len()),
            _ => None,
        });
        texts.sum()
    };
    assert!(text(&over) <= MAX_HTML_CLONE_BYTES + 200_000);
    let fits = html::parse(&markup(600), &Limits::DEFAULT);
    assert_eq!(fits.stopped(), None);
    assert_eq!(text(&fits), 601 * 100_000);

    // Copies of many small elements spend the tokens a parse has.
    let many = format!(
        "<select><button>{}</button><option>{}</select>",
        "<selectedcontent></selectedcontent>".repeat(3_000),
        "<i>x</i>".repeat(3_000)
    );
    assert!(many.len() < 200_000);
    let over = html::parse(&many, &Limits::DEFAULT);
    assert_eq!(over.stopped(), Some(Error::TokenCap));
    assert!(over.nodes().len() <= MAX_XML_TOKENS + 2);
}
