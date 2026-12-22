//! What a formula says about itself in the structure tree: its `/Alt`, and
//! the MathML attributes its elements are written with.
//!
//! [`super::tagging`] opens the elements; this reads them out of the source.
//! `docs/design/mathml.md`, *The structure*, is the design.

use tinker_pdf_layout::math::MathElement;

use super::xhtml::{Child, Dom, Node};

/// The `/Alt` of the formula at `at` (14.9.3): its `alttext`, or the formula
/// in one line of its own characters where it has none.
///
/// PDF/UA asks one of every `/Formula` (ISO 14289-1 7.7), and a reader that
/// knows no MathML reads it in place of the formula. `shown` says what of the
/// formula the page has: an element its style hides is not said.
pub(crate) fn alternative(dom: &Dom, at: usize, shown: &dyn Fn(usize) -> bool) -> String {
    let stated = dom
        .nodes
        .get(at)
        .and_then(|node| node.attr("alttext"))
        .map(collapsed)
        .filter(|text| !text.is_empty());
    stated.unwrap_or_else(|| {
        let mut line = Line {
            dom,
            shown,
            text: String::new(),
            last: Last::Mark,
        };
        line.element(at);
        collapsed(&line.text)
    })
}

/// The attributes an element of the MathML namespace carries into the
/// structure tree: MathML's own, which are the ones in no namespace.
///
/// Left out are the ones another of the element's entries says — a language
/// is `/Lang` — and those with nothing to mean outside the document they were
/// written in: an identifier, a class, a style sheet's declarations and a
/// script's handlers (MathML Core 2.1.4).
pub(crate) fn attributes(node: &Node) -> impl Iterator<Item = (&str, &str)> {
    node.attributes
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .filter(|(name, _)| {
            !name.contains(':')
                && !matches!(
                    *name,
                    "xmlns" | "id" | "class" | "style" | "lang" | "nonce" | "tabindex"
                )
                && !name.starts_with("on")
        })
}

/// The characters a token element of a formula holds: its text, where it is
/// nothing else. `None` for every other element.
pub(crate) fn characters(node: &Node) -> Option<String> {
    if !MathElement::is_token(&node.name) {
        return None;
    }
    let text = node
        .children
        .iter()
        .map(|child| match child {
            Child::Text(text) => Some(text.as_str()),
            Child::Element(_) => None,
        })
        .collect::<Option<String>>()?;
    Some(collapsed(&text)).filter(|text| !text.is_empty())
}

/// White space collapsed as XML's token lists are, both ends trimmed.
fn collapsed(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A formula written as one line of text.
struct Line<'d> {
    dom: &'d Dom,
    shown: &'d dyn Fn(usize) -> bool,
    text: String,
    last: Last,
}

/// What the last token written was, for whether the next one runs into it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Last {
    /// One letter.
    Letter,
    /// A number.
    Number,
    /// Several letters: a function's name.
    Word,
    /// Anything else, or nothing.
    Mark,
}

impl Line<'_> {
    /// One element and everything in it. The recursion is the document's
    /// depth, which the XML reader caps.
    fn element(&mut self, at: usize) {
        let dom = self.dom;
        let Some(node) = dom.nodes.get(at).filter(|_| (self.shown)(at)) else {
            return;
        };
        let children = elements(node);
        match (node.name.as_str(), children.as_slice()) {
            ("annotation" | "annotation-xml", _) => {}
            // What is shown of either is its first child (Appendix A).
            ("semantics" | "maction", [first, ..]) => self.element(*first),
            ("mi" | "mn" | "mo" | "mtext" | "ms", []) => self.token(node),
            ("mspace", _) => self.mark(' '),
            ("mfrac", [above, below]) => {
                self.operand(*above);
                self.mark('/');
                self.operand(*below);
            }
            ("msqrt", _) => {
                self.mark('\u{221A}');
                self.bracketed(|line| line.content(node));
            }
            ("mroot", [base, index]) => {
                self.mark('\u{221A}');
                self.mark('[');
                self.element(*index);
                self.mark(']');
                self.bracketed(|line| line.element(*base));
            }
            ("msub" | "munder", [base, below]) => {
                self.element(*base);
                self.script('_', *below);
            }
            ("msup" | "mover", [base, above]) => {
                self.element(*base);
                self.script('^', *above);
            }
            ("msubsup" | "munderover", [base, below, above]) => {
                self.element(*base);
                self.script('_', *below);
                self.script('^', *above);
            }
            ("mmultiscripts", [base, scripts @ ..]) => {
                let after = scripts
                    .iter()
                    .position(|at| dom.nodes.get(*at).is_some_and(|n| n.name == "mprescripts"));
                let (post, pre) = match after {
                    Some(cut) => (&scripts[..cut], &scripts[cut + 1..]),
                    None => (scripts, &[][..]),
                };
                self.scripts(pre);
                self.element(*base);
                self.scripts(post);
            }
            ("mtable", rows) => self.listed(rows, ';'),
            ("mtr" | "mlabeledtr", cells) => self.listed(cells, ','),
            _ => self.content(node),
        }
    }

    /// A row's children one after another, an operator between two of them
    /// with a space on each side.
    fn content(&mut self, node: &Node) {
        let last = node.children.len().saturating_sub(1);
        for (place, child) in node.children.iter().enumerate() {
            match child {
                Child::Text(text) => {
                    self.write(text);
                }
                Child::Element(at) => {
                    let between = place > 0 && place < last;
                    match self.dom.nodes.get(*at).filter(|child| child.name == "mo") {
                        Some(operator) if between && spaced(operator) => {
                            self.mark(' ');
                            self.element(*at);
                            self.mark(' ');
                        }
                        _ => self.element(*at),
                    }
                }
            }
        }
    }

    /// One token's characters, with a space before one that would run into
    /// the token before it: a function's name and its argument, two numbers.
    /// A letter after a letter or a number is a product, and is written as
    /// one.
    fn token(&mut self, node: &Node) {
        let mut text = String::new();
        for child in &node.children {
            if let Child::Text(chunk) = child {
                text.push_str(chunk);
            }
        }
        let text = collapsed(&text);
        let mut letters = text.chars();
        let kind = match (letters.next(), letters.next()) {
            (Some(first), _) if first.is_numeric() => Last::Number,
            (Some(first), None) if first.is_alphabetic() => Last::Letter,
            (Some(first), Some(_)) if first.is_alphabetic() => Last::Word,
            _ => Last::Mark,
        };
        let apart = match (self.last, kind) {
            (Last::Mark, _) | (_, Last::Mark) => false,
            (Last::Word, _) => true,
            (_, following) => following != Last::Letter,
        };
        if apart {
            self.text.push(' ');
        }
        if self.write(&text) {
            self.last = kind;
        }
    }

    /// Characters as they are, but for the operators nothing draws — which
    /// stand between a name and its argument and leave what was last written
    /// as it was. Whether anything was written.
    fn write(&mut self, text: &str) -> bool {
        let before = self.text.len();
        self.text
            .extend(text.chars().filter(|c| !is_invisible_operator(*c)));
        let wrote = !self.text[before..].trim().is_empty();
        if wrote {
            self.last = Last::Mark;
        }
        wrote
    }

    /// A character of the line's own rather than the formula's.
    fn mark(&mut self, c: char) {
        self.text.push(c);
        self.last = Last::Mark;
    }

    /// A numerator or a denominator, bracketed unless it is one token.
    fn operand(&mut self, at: usize) {
        if is_token(self.dom, at) {
            self.element(at);
        } else {
            self.bracketed(|line| line.element(at));
        }
    }

    /// A script after its mark, bracketed unless it is one token. One that
    /// says nothing — an empty row, or MathML 3's `none` — is no script.
    fn script(&mut self, mark: char, at: usize) {
        let before = (self.text.len(), self.last);
        self.mark(mark);
        self.operand(at);
        let said = self.text[before.0..]
            .chars()
            .any(|c| !matches!(c, '_' | '^' | '(' | ')') && !c.is_whitespace());
        if !said {
            self.text.truncate(before.0);
            self.last = before.1;
        }
    }

    /// `mmultiscripts`' pairs: a subscript, then a superscript.
    fn scripts(&mut self, scripts: &[usize]) {
        for (place, at) in scripts.iter().enumerate() {
            self.script(if place % 2 == 0 { '_' } else { '^' }, *at);
        }
    }

    /// A table's rows or a row's cells, with `between` between them.
    fn listed(&mut self, items: &[usize], between: char) {
        for (place, at) in items.iter().enumerate() {
            if place > 0 {
                self.mark(between);
                self.mark(' ');
            }
            self.element(*at);
        }
    }

    fn bracketed(&mut self, write: impl FnOnce(&mut Self)) {
        self.mark('(');
        write(self);
        self.mark(')');
    }
}

/// An element's child elements.
fn elements(node: &Node) -> Vec<usize> {
    node.children
        .iter()
        .filter_map(|child| match child {
            Child::Element(at) => Some(*at),
            Child::Text(_) => None,
        })
        .collect()
}

/// Whether the element at `at` is one token, however many rows of one child
/// it is wrapped in.
fn is_token(dom: &Dom, at: usize) -> bool {
    let mut at = at;
    loop {
        let Some(node) = dom.nodes.get(at) else {
            return false;
        };
        match (node.name.as_str(), elements(node).as_slice()) {
            ("mi" | "mn" | "mo" | "mtext" | "ms", []) => return true,
            // A child's index is above its parent's, so this ends.
            ("mrow" | "mstyle", [only]) if *only > at => at = *only,
            _ => return false,
        }
    }
}

/// Whether an operator between two operands is set apart from them in the
/// line: every one but a bracket, a separator and a mark that belongs to what
/// it follows.
fn spaced(operator: &Node) -> bool {
    let text: String = operator
        .children
        .iter()
        .filter_map(|child| match child {
            Child::Text(text) => Some(text.trim()),
            Child::Element(_) => None,
        })
        .collect();
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(only), None) => {
            !is_invisible_operator(only)
                && !matches!(
                    only,
                    '(' | ')'
                        | '['
                        | ']'
                        | '{'
                        | '}'
                        | '|'
                        | '\u{2016}'
                        | ','
                        | ';'
                        | '.'
                        | '!'
                        | '\''
                        | '\u{2032}'
                        | '\u{27E6}'..='\u{27EF}'
                        | '\u{2308}'..='\u{230B}'
                )
        }
        (Some(_), Some(_)) => true,
        (None, _) => false,
    }
}

/// U+2061 to U+2064, the operators MathML writes and nothing draws: function
/// application, invisible times, invisible separator and invisible plus.
fn is_invisible_operator(c: char) -> bool {
    matches!(c, '\u{2061}'..='\u{2064}')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::epub::xhtml;

    fn alt(markup: &str) -> String {
        let source = format!(r#"<math xmlns="http://www.w3.org/1998/Math/MathML"{markup}</math>"#);
        let dom = xhtml::read(source.as_bytes(), &tinker_pdf_xml::Limits::DEFAULT).expect("reads");
        assert!(dom.defects.is_empty(), "{markup}: {:?}", dom.defects);
        alternative(&dom, 0, &|_| true)
    }

    /// Each expectation is the formula written on one line by hand.
    #[test]
    fn a_formula_is_said_in_one_line_of_its_characters() {
        for (markup, said) in [
            (
                "><mi>x</mi><mo>=</mo><mfrac><mn>1</mn><mn>2</mn></mfrac>",
                "x = 1/2",
            ),
            (
                "><mfrac><mrow><mi>a</mi><mo>+</mo><mi>b</mi></mrow><mi>c</mi></mfrac>",
                "(a + b)/c",
            ),
            (
                "><msqrt><mi>x</mi><mo>+</mo><mn>1</mn></msqrt><mo>&lt;</mo>\
                 <mroot><mi>y</mi><mn>3</mn></mroot>",
                "\u{221A}(x + 1) < \u{221A}[3](y)",
            ),
            (
                "><msup><mi>x</mi><mrow><mi>n</mi><mo>&#x2212;</mo><mn>1</mn></mrow></msup>\
                 <mo>&#x2062;</mo><msub><mi>a</mi><mrow><mi>i</mi></mrow></msub>",
                "x^(n \u{2212} 1)a_i",
            ),
            (
                "><munderover><mo>&#x2211;</mo><mrow><mi>i</mi><mo>=</mo><mn>0</mn></mrow>\
                 <mi>n</mi></munderover><mi>i</mi>",
                "\u{2211}_(i = 0)^ni",
            ),
            (
                "><mmultiscripts><mi>C</mi><mn>6</mn><mrow/><mprescripts/><none/><mn>14</mn>\
                 </mmultiscripts>",
                "^14C_6",
            ),
            (
                "><mrow><mo>(</mo><mtable><mtr><mtd><mn>1</mn></mtd><mtd><mn>0</mn></mtd></mtr>\
                 <mtr><mtd><mn>0</mn></mtd><mtd><mn>1</mn></mtd></mtr></mtable><mo>)</mo></mrow>",
                "(1, 0; 0, 1)",
            ),
            (
                "><semantics><mi>x</mi><annotation>\\x</annotation></semantics>",
                "x",
            ),
            (
                "><mi>f</mi><mo>&#x2061;</mo><mrow><mo>(</mo><mi>x</mi><mo>)</mo></mrow>",
                "f(x)",
            ),
            (
                "><mn>2</mn><mi>sin</mi><mo>&#x2061;</mo><mi>x</mi><mi>y</mi><mn>10</mn><mn>3</mn>",
                "2 sin xy 10 3",
            ),
        ] {
            assert_eq!(alt(markup), said, "{markup}");
        }
    }

    #[test]
    fn what_a_style_hides_is_not_said() {
        let dom = xhtml::read(
            br#"<math xmlns="http://www.w3.org/1998/Math/MathML"><mi>x</mi><mi>y</mi></math>"#,
            &tinker_pdf_xml::Limits::DEFAULT,
        )
        .expect("reads");
        assert_eq!(alternative(&dom, 0, &|at| at != 2), "x");
    }

    #[test]
    fn an_alttext_is_said_as_it_is_written() {
        assert_eq!(
            alt(" alttext=\" x\n squared \"><msup><mi>x</mi><mn>2</mn></msup>"),
            "x squared"
        );
        assert_eq!(alt(" alttext=\" \"><mi>x</mi>"), "x", "a blank one is none");
    }

    #[test]
    fn mathmls_own_attributes_are_the_ones_carried() {
        let dom = xhtml::read(
            br#"<mo xmlns="http://www.w3.org/1998/Math/MathML" xmlns:e="urn:e" id="a" class="b"
                style="c" xml:lang="d" e:f="g" onclick="h" stretchy="true" intent="i">(</mo>"#,
            &tinker_pdf_xml::Limits::DEFAULT,
        )
        .expect("reads");
        assert_eq!(
            attributes(&dom.nodes[0]).collect::<Vec<_>>(),
            [("stretchy", "true"), ("intent", "i")]
        );
    }
}
