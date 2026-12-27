//! A `math` element in a Markdown document's raw HTML, which the document path
//! keeps where it sets every other tag as text.
//!
//! What stands between its two tags is no Markdown, or a `*` between two tokens
//! would open an emphasis: [`elements`] finds each element whole. And raw HTML
//! is HTML, so what the element is, is HTML's to say: [`Formula::read`] gives
//! the source to the HTML parser, which reads `<mo stretchy=false>`, `&sum;` and
//! an `<mi>` nothing closes as a browser does, and writes the tree that comes
//! back as the XML the document is read as. A source HTML does not make one
//! `math` element of, as where a `<p>` ends the formula, is no formula.

use std::ops::Range;

use tinker_pdf_xml::html::{parse_fragment, AttributeNamespace, Element, Namespace, NodeData};
use tinker_pdf_xml::Limits;

use super::{closing_tag, escape_into, memo_search, open_tag, tag_name};

/// How many times its source a formula's markup may come to. A tag, its end
/// tag and the namespace it declares are fifteen times a `<p>`; HTML opens a
/// formatting element again in each paragraph after the one it was left open
/// in, attributes and all, and that has no such measure.
const MARKUP: usize = 64;

/// The elements whose content HTML reads as characters, whatever is in it.
const RAW_TEXT: [&str; 8] = [
    "script", "style", "textarea", "title", "xmp", "iframe", "noembed", "noframes",
];

/// A formula of a Markdown document.
pub(super) struct Formula {
    /// Its source, which is what is set where its elements would nest too deep.
    pub source: String,
    /// The element as an XHTML document holds it.
    pub markup: String,
    /// The characters it draws, for a title or a picture's description.
    pub text: String,
    /// How deep its elements nest, the `math` itself the first.
    pub depth: usize,
}

/// Where the source of each `math` element of `text` stands, in the order they
/// begin: from its start tag to the end tag that closes it, the tags paired as
/// brackets are. One pass, whatever is paired with what.
pub(super) fn elements(text: &str) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let mut open: Vec<usize> = Vec::new();
    let mut found: Vec<Range<usize>> = Vec::new();
    // The element whose characters are being passed over, and where a search
    // for the end of a comment and of a section failed.
    let mut raw: Option<&str> = None;
    let (mut no_comment, mut no_section) = (None, None);
    let mut at = 0;
    while let Some(next) = text.get(at..).and_then(|rest| rest.find('<')) {
        let start = at + next;
        at = start + 1;
        let closes = bytes.get(at) == Some(&b'/');
        let name = at + usize::from(closes);
        let name = tag_name(bytes, name).and_then(|end| text.get(name..end));
        let is = |wanted: &str| name.is_some_and(|name| name.eq_ignore_ascii_case(wanted));
        if let Some(element) = raw {
            raw = raw.filter(|_| !(closes && is(element)));
        } else if is("math") && closes {
            if let Some(end) = closing_tag(text, start) {
                at = end;
                found.extend(open.pop().map(|start| start..end));
            }
        } else if is("math") {
            if let Some(end) = open_tag(text, start) {
                at = end;
                match bytes.get(end - 2) {
                    Some(b'/') => found.push(start..end),
                    _ => open.push(start),
                }
            }
        } else if name.is_some() && !closes {
            raw = RAW_TEXT.into_iter().find(|&element| is(element));
        } else if bytes.get(at..at + 3) == Some(b"!--") {
            at = memo_search(&mut no_comment, text, at + 3, "-->").unwrap_or(at);
        } else if bytes.get(at..at + 8) == Some(b"![CDATA[") {
            at = memo_search(&mut no_section, text, at + 8, "]]>").unwrap_or(at);
        }
    }
    found.sort_unstable_by_key(|range| range.start);
    found
}

/// What the formulas of a document are read within.
pub(super) struct Within {
    /// The bytes its sources that turn out to be none may still cost: a `math`
    /// round another, and round that one a third, would each be read as far as
    /// the fault that is in all of them.
    pub vain: usize,
    /// What the markup of each is held to.
    pub limits: Limits,
}

impl Formula {
    /// The formula `source` is, if HTML reads one `math` element there.
    pub fn read(source: &str, within: &mut Within) -> Option<Formula> {
        if source.len() > within.vain {
            return None;
        }
        let mut written = 0;
        let formula = Self::parse(source, &within.limits, &mut written);
        if formula.is_none() {
            within.vain = within.vain.saturating_sub(written.max(source.len()));
        }
        formula
    }

    /// The formula, and in `written` how long its markup came to, with what of
    /// it XML has no way to write.
    fn parse(source: &str, limits: &Limits, written: &mut usize) -> Option<Formula> {
        /// What is left to write: a node in an element of a namespace, or an
        /// end tag.
        enum Step {
            Node(usize, Namespace, bool),
            End(usize),
        }

        let tree = parse_fragment(source, (Namespace::Html, "div"), limits);
        let [root] = tree.node(tree.root())?.children.as_slice() else {
            return None;
        };
        let math = tree.node(*root)?.element()?;
        let is_math = math.namespace == Namespace::MathMl && &*math.name == "math";
        if tree.stopped().is_some() || !is_math {
            return None;
        }
        let most = limits.max_attributes;
        let mut formula = Formula {
            source: source.to_owned(),
            markup: String::new(),
            text: String::new(),
            depth: 0,
        };
        let (mut depth, mut dropped) = (0, 0);
        let mut steps = vec![Step::Node(*root, Namespace::Html, true)];
        while let Some(step) = steps.pop() {
            *written = formula.markup.len() + dropped;
            if *written > MARKUP * source.len() {
                return None;
            }
            let (at, around, drawn) = match step {
                Step::Node(at, around, drawn) => (at, around, drawn),
                Step::End(at) => {
                    depth -= 1;
                    let name = &tree.node(at)?.element()?.name;
                    formula.markup.push_str(&format!("</{name}>"));
                    continue;
                }
            };
            let node = tree.node(at)?;
            match &node.data {
                NodeData::Text(text) => {
                    escape_into(&mut formula.markup, text, true);
                    if drawn && !text.trim().is_empty() {
                        formula.text.push_str(text);
                    }
                }
                NodeData::Element(element) => {
                    dropped += start_tag(&mut formula.markup, element, around, most)?;
                    depth += 1;
                    formula.depth = formula.depth.max(depth);
                    steps.push(Step::End(at));
                    let drawn = drawn && !element.name.starts_with("annotation");
                    let children = node.children.iter().rev();
                    steps.extend(children.map(|&at| Step::Node(at, element.namespace, drawn)));
                }
                _ => {}
            }
        }
        Some(formula)
    }
}

/// Writes the start tag of an element that stands in one of namespace `around`,
/// with the declarations it needs: the bytes of the attributes left out, which
/// XML has no way to write. `None` where the element is such a one, or has more
/// than the `most` attributes that one may.
fn start_tag(out: &mut String, element: &Element, around: Namespace, most: usize) -> Option<usize> {
    // The declarations are attributes to XML's cap on them.
    if !is_name(&element.name) || element.attributes.len() + 2 > most {
        return None;
    }
    let mut dropped = 0;
    out.push('<');
    out.push_str(&element.name);
    let mut attribute = |name: &str, value: &str| {
        out.push_str(&format!(" {name}=\""));
        escape_into(out, value, true);
        out.push('"');
    };
    if element.namespace != around {
        attribute("xmlns", element.namespace.uri());
    }
    let link = Some(AttributeNamespace::XLink);
    if element.attributes.iter().any(|own| own.namespace == link) {
        attribute("xmlns:xlink", "http://www.w3.org/1999/xlink");
    }
    for own in &element.attributes {
        let declares = own.namespace == Some(AttributeNamespace::Xmlns) || &*own.name == "xmlns";
        if declares || !is_name(&own.name) {
            dropped += own.name.len() + own.value.len();
        } else {
            attribute(&own.qualified(), &own.value);
        }
    }
    out.push('>');
    Some(dropped)
}

/// Whether HTML's name is one XML spells the same, with no prefix.
fn is_name(name: &str) -> bool {
    let first = name.bytes().next();
    first.is_some_and(|c| c.is_ascii_alphabetic() || c == b'_')
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-.".contains(&c))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sources `elements` finds in `text`.
    fn found(text: &str) -> Vec<&str> {
        elements(text).into_iter().map(|at| &text[at]).collect()
    }

    /// What a document whose vain sources may cost `vain` is read within.
    fn within(vain: usize) -> Within {
        Within {
            vain,
            limits: Limits::DEFAULT,
        }
    }

    /// `source` as XML, read with all the budget there is.
    fn markup(source: &str) -> Option<String> {
        Formula::read(source, &mut within(usize::MAX)).map(|formula| formula.markup)
    }

    /// The tags of `math` elements pair as brackets do, in any case and with
    /// any attributes, and what HTML reads as characters holds none.
    #[test]
    fn the_tags_of_a_formula_are_paired() {
        assert_eq!(
            found("a <math><mi>x</mi></math> b <MATH title='>'>\n</Math > c <math/>"),
            [
                "<math><mi>x</mi></math>",
                "<MATH title='>'>\n</Math >",
                "<math/>"
            ]
        );
        assert_eq!(
            found("<math>1<math>2</math>3</math>"),
            ["<math>1<math>2</math>3</math>", "<math>2</math>"]
        );
        // One tag of the two, a name that only begins so, a tag that is none.
        assert!(found("<math> </mathx> <maths></maths> </math x> < math></ math>").is_empty());
        assert_eq!(found("</math><math></math>"), ["<math></math>"]);
        // A comment, a section and a script say nothing.
        assert_eq!(
            found("<math><!-- </math> --><![CDATA[</math>]]></math>"),
            ["<math><!-- </math> --><![CDATA[</math>]]></math>"]
        );
        assert_eq!(
            found("<script>'<math>' + '</math>'</script><math></math>"),
            ["<math></math>"]
        );
        // But one nothing closes is the characters it is.
        assert_eq!(found("<!-- <math></math>"), ["<math></math>"]);
    }

    /// HTML's own spellings come out as XML's, in the namespaces they are in.
    #[test]
    fn a_formula_is_read_as_html_and_written_as_xml() {
        const MATH: &str = "<math xmlns=\"http://www.w3.org/1998/Math/MathML\"";
        assert_eq!(
            markup("<MATH Display=block><mo stretchy=false>&sum;</MO><mi>a&amp;b</MATH>")
                .as_deref(),
            Some(
                format!(
                    "{MATH} display=\"block\"><mo stretchy=\"false\">\u{2211}</mo>\
                     <mi>a&amp;b</mi></math>"
                )
                .as_str()
            )
        );
        assert_eq!(
            markup(
                "<math xmlns=x a:b=1 xml:lang=en><mtext><b xmlns=y>b</b><svg viewbox=1>\
                 <a xlink:href=k /></svg></mtext><!-- c --></math>"
            )
            .as_deref(),
            Some(
                format!(
                    "{MATH} xml:lang=\"en\"><mtext>\
                     <b xmlns=\"http://www.w3.org/1999/xhtml\">b</b>\
                     <svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"1\">\
                     <a xmlns:xlink=\"http://www.w3.org/1999/xlink\" xlink:href=\"k\"></a>\
                     </svg></mtext></math>"
                )
                .as_str()
            )
        );
    }

    /// What it draws and how deep it goes.
    #[test]
    fn a_formula_knows_its_characters_and_its_depth() {
        let source = "<math><semantics><mrow> <mi>x</mi> <mo>=</mo> <mtext>a b</mtext></mrow>\
                      <annotation encoding='application/x-tex'>x=\\text{a b}</annotation>\
                      </semantics></math>";
        let formula = Formula::read(source, &mut within(usize::MAX)).expect("a formula");
        assert_eq!(formula.text, "x=a b");
        assert_eq!(formula.depth, 4);
        assert_eq!(formula.source, source);
    }

    /// A source HTML makes more or less than one `math` element of is none, and
    /// is charged; so is one whose markup has no measure in its source.
    #[test]
    fn a_source_that_is_no_formula_is_refused_and_charged() {
        for source in [
            "<math><p>out of it</p></math>",
            "<math><mi</math>",
            "<math><m:mi>x</m:mi></math>",
        ] {
            let mut within = within(1000);
            assert!(Formula::read(source, &mut within).is_none(), "{source}");
            let left = within.vain;
            assert!(left <= 1000 - source.len(), "{source}: {left}");
        }
        // Each `<p>` opens the `<b>` again, its attribute with it.
        let copied = format!(
            "<math><mtext><p><b title=\"{}\">{}</mtext></math>",
            "t".repeat(4_000),
            "<p>x".repeat(1_000)
        );
        let mut much = within(1 << 20);
        assert!(Formula::read(&copied, &mut much).is_none());
        let left = much.vain;
        assert!(left < (1 << 20) - MARKUP * copied.len(), "{left} left");
        // With the budget spent, what is one is not read either.
        assert!(Formula::read("<math><mi>x</mi></math>", &mut within(5)).is_none());
    }
}
