//! `quotes: auto`: the marks of each language, and whose language it is.

use super::{sheet, tree, Node};
use crate::cascade::{cascade, Origin, StyleTree};
use crate::quotes::{pairs_of, Pairs};
use crate::selector::PseudoElement;
use crate::{Budget, Limits};

const TABLE: &str = include_str!("../../data/quotes/quotes.txt");

fn written(pairs: Pairs) -> String {
    let [(a, b), (c, d)] = pairs;
    [a, b, c, d].join(" ")
}

/// Every tag of the table has the marks of its line, says more than the tag that it is cut
/// down to, and is there once.
#[test]
fn each_tag_of_the_table_has_the_marks_of_its_line() {
    let mut seen = std::collections::BTreeSet::new();
    for line in TABLE.lines() {
        let words: Vec<&str> = line.split(' ').collect();
        let (marks, tags) = words.split_at(4);
        assert!(!tags.is_empty(), "{line}");
        for tag in tags {
            assert_eq!(written(pairs_of(Some(tag))), marks.join(" "), "{tag}");
            let shorter = tag.rsplit_once('-').map(|(shorter, _)| shorter);
            assert_ne!(pairs_of(shorter), pairs_of(Some(tag)), "{tag}");
            assert!(tag
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'));
            assert!(seen.insert(*tag), "{tag} is there twice");
        }
    }
    assert!(seen.len() > 150, "{} tags", seen.len());
}

/// A tag has the marks of the longest part of it that has any, whatever its case, and one
/// that has none, or no language at all, those of CLDR's root.
#[test]
fn a_language_is_looked_up_by_the_longest_part_of_its_tag() {
    let marks = |tag: &str| written(pairs_of(Some(tag)));
    let root = "\u{201c} \u{201d} \u{2018} \u{2019}";
    assert_eq!(written(pairs_of(None)), root);
    for tag in [
        "",
        "en",
        "EN-gb",
        "x-own",
        "tlh",
        "-",
        "zh-Hans-CN",
        "pt-BR",
        "f",
    ] {
        assert_eq!(marks(tag), root, "{tag:?}");
    }
    for (tag, expected) in [
        ("fr", "\u{ab} \u{bb} \u{ab} \u{bb}"),
        ("FR-be-1990", "\u{ab} \u{bb} \u{ab} \u{bb}"),
        ("fr-CH", "\u{ab} \u{bb} \u{2039} \u{203a}"),
        ("de-Latn-AT", "\u{201e} \u{201c} \u{201a} \u{2018}"),
        ("pt-PT", "\u{ab} \u{bb} \u{201c} \u{201d}"),
        ("sv", "\u{201d} \u{201d} \u{2019} \u{2019}"),
        ("ja-JP", "\u{300c} \u{300d} \u{300e} \u{300f}"),
        ("zh-Hant-HK", "\u{300c} \u{300d} \u{300e} \u{300f}"),
        ("zh-TW", "\u{300c} \u{300d} \u{300e} \u{300f}"),
        ("zh-tw-x-hant", "\u{300c} \u{300d} \u{300e} \u{300f}"),
    ] {
        assert_eq!(marks(tag), expected, "{tag}");
    }
}

fn styled(source: &str, nodes: &[Node]) -> StyleTree {
    let parsed = sheet(source);
    let limits = Limits::DEFAULT;
    let mut budget = Budget::new(&limits);
    let tree = cascade(&[(Origin::Author, &parsed)], nodes, &limits, &mut budget);
    tree.expect("the fixture is under every cap")
}

/// **The language is that of the text round the quotation** (`css-content-3` §2.4.1): of the
/// parent, or of an element that has none. The second level of marks is every deeper one's.
#[test]
fn the_marks_are_of_the_language_round_the_quotation() {
    // 0 body; 1 a French p, 2 a German q in it, 3 a q in that, 4 one in that; 5 a q in the body
    // that is French itself.
    let mut nodes = tree(&[
        ("body", None),
        ("p", Some(0)),
        ("q", Some(1)),
        ("q", Some(2)),
        ("q", Some(3)),
        ("q", Some(0)),
    ]);
    let mut speaks = |at: usize, tag: &str| {
        nodes[at].attributes = vec![("lang".to_owned(), tag.to_owned())];
        nodes.clone()
    };
    for (at, tag) in [(0, "en"), (1, "fr"), (2, "de"), (5, "fr")] {
        speaks(at, tag);
    }
    let finnish = speaks(0, "fi");
    let nodes = speaks(0, "en");
    let source = "q::before { content: open-quote } q::after { content: close-quote }";
    let read = |nodes: &[Node], source: &str| -> Vec<String> {
        let tree = styled(source, nodes);
        assert_eq!(tree.report.unsupported, []);
        let text = |at: usize| {
            let of = |which| {
                tree.pseudo(at, which)
                    .map_or("-", |own| &own.text)
                    .to_owned()
            };
            [of(PseudoElement::Before), of(PseudoElement::After)].join(" ")
        };
        (0..nodes.len()).map(text).collect()
    };
    let expected = [
        "- -",
        "- -",
        "\u{ab} \u{bb}",
        "\u{201a} \u{2018}",
        "\u{201a} \u{2018}",
        "\u{201c} \u{201d}",
    ];
    assert_eq!(read(&nodes, source), expected);

    let whole = format!("{source} body::before {{ content: open-quote }}");
    assert_eq!(read(&finnish, &whole)[0], "\u{201d} -");
    let none = format!("{source} q {{ quotes: none }}");
    assert_eq!(read(&nodes, &none)[2..], [" ", " ", " ", " "]);
}
