//! A document's formulas, read back out of its structure tree as markup: what
//! a test compares with the markup it wrote.

#![allow(dead_code)]

pub mod face;

use tinker_pdf::{Document, StructElement, StructKid, MATHML_NAMESPACE};

/// Every `/Formula` of the document, in reading order.
pub fn formulas(document: &Document) -> Vec<StructElement> {
    document
        .structure()
        .expect("a structure tree")
        .elements()
        .into_iter()
        .filter(|element| element.standard_type == "Formula")
        .cloned()
        .collect()
}

/// The MathML a `/Formula` encloses: the element's children written as markup
/// in the namespace their `/NS` names, each with the attributes the namespace
/// owns and the characters its marked content draws.
///
/// A name in any other namespace is written with `!` before it, so an element
/// that lost its own fails the comparison rather than passing it.
#[track_caller]
pub fn markup(document: &Document, formula: &StructElement) -> String {
    let mut out = String::new();
    for kid in &formula.kids {
        write(document, kid, &mut out);
    }
    out
}

fn write(document: &Document, kid: &StructKid, out: &mut String) {
    match kid {
        StructKid::Element(element) => {
            let foreign = element.namespace.as_deref() != Some(MATHML_NAMESPACE);
            let name = format!("{}{}", if foreign { "!" } else { "" }, element.raw_type);
            out.push('<');
            out.push_str(&name);
            for owned in &element.namespace_attributes {
                assert_eq!(
                    owned.namespace.as_deref(),
                    Some(MATHML_NAMESPACE),
                    "an attribute of <{name}> owned by another namespace"
                );
                for (attribute, value) in &owned.entries {
                    out.push_str(&format!(" {attribute}=\"{}\"", escaped(value)));
                }
            }
            if element.kids.is_empty() && element.actual_text.is_none() {
                out.push_str("/>");
                return;
            }
            out.push('>');
            // What it states it is, over what draws it (14.9.4).
            match &element.actual_text {
                Some(text) => out.push_str(&escaped(text)),
                None => element
                    .kids
                    .iter()
                    .for_each(|kid| write(document, kid, out)),
            }
            out.push_str(&format!("</{name}>"));
        }
        StructKid::Content { page, mcid, .. } => {
            let page = document
                .page(page.expect("content on a page"))
                .expect("the page it names");
            let text = page.text();
            for character in text
                .blocks()
                .iter()
                .flat_map(|block| &block.lines)
                .flat_map(|line| &line.chars)
                .filter(|character| character.mcid == Some(*mcid))
            {
                out.push_str(&escaped(&character.text));
            }
        }
        StructKid::Object(_) => out.push_str("<!object/>"),
    }
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
