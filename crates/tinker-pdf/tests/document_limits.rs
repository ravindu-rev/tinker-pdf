//! What a caller holds one document to ([`OpenOptions::limits`]): each limit by a document
//! that it stops and that the engine's own cap lets through, and, where it may be more than
//! that, by one that the cap stops and a higher value lets through.
//!
//! `bounds_ledger.rs` holds the limits to the caps and to their ceilings;
//! `docs/design/resource-exhaustion.md`, "Limits a caller sets", is the design.

mod limit_cases;
mod limits_support;
mod written_support;

use std::collections::BTreeSet;

use limit_cases::{all, TOO_LARGE};
use limits_support::limits;

/// Runs the cases of one group of limits.
fn check(group: &str) {
    let mut checked = 0;
    for case in all() {
        if case.limit.split('.').next() == Some(group) {
            case.check();
            checked += 1;
        }
    }
    assert!(checked > 0, "no case of {group}");
}

#[test]
fn the_syntax_of_a_file_is_held_to_its_limits() {
    check("objects");
}

#[test]
fn the_parts_of_a_document_are_held_to_their_limits() {
    check("model");
}

#[test]
fn the_scripts_of_a_document_are_held_to_their_limits() {
    check("scripts");
}

#[test]
fn the_pictures_of_a_document_are_held_to_their_limits() {
    check("images");
}

#[test]
fn the_colours_of_a_document_are_held_to_their_limits() {
    check("colours");
}

#[test]
fn the_content_of_a_page_is_held_to_its_limits() {
    check("content");
}

#[test]
fn the_drawing_of_a_page_is_held_to_its_limits() {
    check("drawing");
}

/// Every limit has a document that a lower value stops; and one that may be more than it is
/// by default has one that the default stops and a higher value does not, or says why that
/// would be too large a document for a test.
#[test]
fn every_limit_stops_a_document_that_the_default_lets_through() {
    let cases = all();
    let of = |is_lower: bool| -> BTreeSet<&str> {
        let of = cases.iter().filter(|case| case.is_lower() == is_lower);
        of.map(|case| case.limit).collect()
    };
    let all: BTreeSet<&str> = limits().iter().map(|(_, field, _)| field.name).collect();
    assert_eq!(of(true), all, "a limit without a document that it stops");

    let mut higher = of(false);
    for (limit, _) in TOO_LARGE {
        assert!(
            higher.insert(limit),
            "{limit} has a document and is said to have none"
        );
    }
    let more = limits()
        .into_iter()
        .filter(|(cap, _, most)| *most > cap.value);
    let more: BTreeSet<&str> = more.map(|(_, field, _)| field.name).collect();
    assert_eq!(
        higher, more,
        "a limit that may be more, without a document or a reason"
    );
}
