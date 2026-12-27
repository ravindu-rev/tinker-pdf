//! A formula as the page's structure tree states it: a `Formula` element that
//! holds the elements of its MathML by namespace (ISO 32000-2 14.8.6.3).

use std::collections::BTreeSet;

use tinker_pdf_content::{TextPage, TextPosition};

use super::element::{is_token, MathElement, Nested};
use super::units::mathematical;
use super::{char_at, is_beside};
use crate::structure::{Claimed, Claims, StructElement, StructKid};
use crate::MATHML_NAMESPACE;

/// What a page has of a formula its structure tree states.
#[derive(Default)]
pub(super) struct Statement {
    /// The formula's `math` element, but for what other pages draw of it.
    pub(super) math: MathElement,
    /// The characters the formula claims on the page.
    pub(super) chars: Vec<TextPosition>,
    /// Whether some of it nests too deep to be read as more than its tokens.
    pub(super) deep: bool,
}

/// Reads what the page whose text is `text` draws of `formula`, whose `math`
/// element is `math`, and whose elements nest no deeper than `deepest`. A
/// sequence of the page belongs to the element that claims it first.
pub(super) fn read(
    formula: &StructElement,
    math: &StructElement,
    text: &TextPage,
    claims: &mut Claims<'_>,
    deepest: usize,
) -> Statement {
    let mut reader = Reader {
        text,
        claims,
        here: Vec::new(),
        found: 0,
        elsewhere: 0,
        deepest,
        deep: false,
    };
    let mut found = None;
    for kid in &formula.kids {
        match kid {
            StructKid::Element(element) if std::ptr::eq(&**element, math) => {
                found = reader.element(element);
            }
            other => reader.beside(other),
        }
    }
    let empty = || MathElement::holding("math", Vec::new());
    Statement {
        math: found.map_or_else(empty, |found| found.element),
        chars: reader.here,
        deep: reader.deep,
    }
}

struct Reader<'a, 'p> {
    text: &'a TextPage,
    claims: &'a mut Claims<'p>,
    /// The characters claimed so far.
    here: Vec<TextPosition>,
    /// How many references have been to something of the page.
    found: usize,
    /// How many references have been to other pages.
    elsewhere: usize,
    /// How deep its elements may nest, and whether some nest deeper.
    deepest: usize,
    deep: bool,
}

impl Reader<'_, '_> {
    /// `element` and what it holds; `None` where other pages draw all of it.
    fn element(&mut self, element: &StructElement) -> Option<Nested> {
        let before = (self.found, self.elsewhere);
        let known = element.namespace.as_deref() == Some(MATHML_NAMESPACE)
            && is_of(ELEMENTS, &element.raw_type);
        // What is no element of the language groups what it holds.
        let name = if known { &element.raw_type } else { "mrow" };
        let mut whole = MathElement {
            attributes: if known {
                attributes(element)
            } else {
                Vec::new()
            },
            ..MathElement::holding(name, Vec::new())
        };
        let mut inside = 0;
        if is_token(name) {
            let mut drawn = String::new();
            self.characters(&element.kids, &mut drawn);
            whole.text = element.actual_text.clone().unwrap_or(drawn);
        } else {
            for kid in &element.kids {
                let child = match kid {
                    StructKid::Element(element) => self.element(element),
                    // The characters of an element that holds no text are what
                    // draws it: a radical's sign, an `mfenced`'s fences.
                    kid => {
                        let mut drawn = String::new();
                        self.characters(std::slice::from_ref(kid), &mut drawn);
                        (!known && !drawn.is_empty()).then(|| Nested {
                            element: MathElement::token("mtext", drawn),
                            depth: 1,
                        })
                    }
                };
                if let Some(child) = child {
                    inside = inside.max(child.depth);
                    whole.children.push(child.element);
                }
            }
        }
        let (found, elsewhere) = before;
        if self.found == found && self.elsewhere > elsewhere {
            return None;
        }
        Some(if name == "math" {
            Nested {
                element: whole,
                depth: inside + 1,
            }
        } else {
            Nested::round(whole, inside, self.deepest, &mut self.deep)
        })
    }

    /// Claims what `kid`, which stands beside the formula's `math` element,
    /// draws of the formula: all but a text of its own.
    fn beside(&mut self, kid: &StructKid) {
        match kid {
            StructKid::Element(element) if is_beside(element) => {}
            StructKid::Element(element) => element.kids.iter().for_each(|kid| self.beside(kid)),
            kid => self.characters(std::slice::from_ref(kid), &mut String::new()),
        }
    }

    /// What `kids` say, added to `out`: the characters they draw on the page,
    /// or what an element, or a sequence's property list, states they are
    /// (14.9.4).
    fn characters(&mut self, kids: &[StructKid], out: &mut String) {
        for kid in kids {
            match kid {
                StructKid::Element(element) => {
                    let mut drawn = String::new();
                    self.characters(&element.kids, &mut drawn);
                    out.push_str(element.actual_text.as_ref().unwrap_or(&drawn));
                }
                StructKid::Content { .. } => match self.claims.take(kid) {
                    Some(Claimed { drawn, stated }) => {
                        let read = drawn.iter().filter_map(|at| char_at(self.text, *at));
                        match stated {
                            Some(stated) => out.push_str(&mathematical(stated)),
                            None => out.extend(read.map(|c| mathematical(&c.text))),
                        }
                        self.found += usize::from(stated.is_some() || !drawn.is_empty());
                        self.here.extend(drawn);
                    }
                    None => self.elsewhere += 1,
                },
                StructKid::Object(_) => {}
            }
        }
    }
}

/// The attributes of MathML an element states, each once.
fn attributes(element: &StructElement) -> Vec<(String, String)> {
    let mut seen = BTreeSet::new();
    element
        .namespace_attributes
        .iter()
        .filter(|owned| owned.namespace.as_deref() == Some(MATHML_NAMESPACE))
        .flat_map(|owned| &owned.entries)
        .filter(|(name, _)| is_of(ATTRIBUTES, name) && seen.insert(name.as_str()))
        .cloned()
        .collect()
}

/// Presentation MathML's elements (MathML 3 3.1.9, MathML Core 1.3), and those that
/// keep another form of a formula beside it (MathML 3 5.1).
const ELEMENTS: &str = "math mi mn mo ms mspace mtext \
    menclose merror mfenced mfrac mpadded mphantom mroot mrow msqrt mstyle \
    mmultiscripts mover mprescripts msub msubsup msup munder munderover none \
    maligngroup malignmark mlabeledtr mtable mtd mtr \
    mlongdiv mscarries mscarry msgroup msline msrow mstack \
    maction annotation annotation-xml semantics";

/// The attributes of those elements that say how a formula reads or is set. What else
/// MathML lets an element state is of the document round it: its address there, its
/// style, and where it goes or what it runs when it is pressed.
const ATTRIBUTES: &str = "accent accentunder actiontype align alignmentscope alttext arg \
    bevelled charalign charspacing close columnalign columnlines columnspacing columnspan \
    columnwidth crossout decimalpoint denomalign depth dir display displaystyle \
    edge encoding equalcolumns equalrows \
    fence fontfamily fontsize fontstyle fontweight form frame framespacing groupalign height \
    indentalign indentalignfirst indentalignlast indentshift indentshiftfirst \
    indentshiftlast indenttarget infixlinebreakstyle intent \
    largeop leftoverhang length linebreak linebreakmultchar linebreakstyle lineleading \
    linethickness location longdivstyle lquote lspace \
    mathbackground mathcolor mathsize mathvariant maxsize minlabelspacing minsize \
    movablelimits mslinethickness notation numalign open overflow position \
    rightoverhang rowalign rowlines rowspacing rowspan rquote rspace \
    scriptlevel scriptminsize scriptsizemultiplier selection separator separators shift side \
    stackalign stretchy subscriptshift superscriptshift symmetric voffset width";

/// Whether `name` is one of `names`. Names are the file's to state, and what is written
/// with them stands in other markup, where a reader knows more than these.
fn is_of(names: &str, name: &str) -> bool {
    names.split(' ').any(|known| known == name)
}
