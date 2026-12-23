//! ISO 32000-1 8.2 as a check over a content stream a test wrote: which
//! operators each graphics object admits (Figure 9 and Table 51), the operands
//! each takes (Annex A), and what has to be closed that was opened (8.4.2,
//! 9.4.1, 14.6.1).
//!
//! Transcribed from the standard and not read out of the engine, which draws a
//! `q` inside a text object, a path the content never ends and an operator short
//! of an operand as well as it can: a stream an edit wrote may draw the right
//! picture here and be one another reader is right to refuse. Every stream a
//! test of an edit saves is held to it.
//!
//! [`violations`] reads one stream. [`holds`] reads a page: its content joined,
//! and every form it draws, whose names must be ones the resources in scope
//! have (7.8.3).

#![allow(dead_code)]

use std::collections::BTreeSet;

use tinker_pdf::{CosDocument, Dict, Document, ObjRef, Object};
use tinker_pdf_content::interpret::skip_inline_image;
use tinker_pdf_content::{Token, Tokenizer};

/// Table 51's categories, as far as they decide where an operator may stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Category {
    /// General graphics state, colour and text state: `w J j M d ri i gs`, `CS
    /// cs SC SCN sc scn G g RG rg K k`, `Tc Tw Tz TL Tf Tr Ts`.
    State,
    /// Special graphics state: `q Q cm`.
    Special,
    /// Path construction. `begins` for the two that begin a path (8.5.2.1).
    Construction {
        begins: bool,
    },
    /// Path painting: `S s f F f* B B* b b* n`.
    Painting,
    /// Clipping paths: `W W*`.
    Clipping,
    BeginText,
    EndText,
    /// Text positioning and text showing.
    Text,
    /// `sh`, `Do` and an inline image, each an object of its own.
    Object,
    /// `BMC BDC`.
    BeginMarked,
    EndMarked,
    /// `MP DP`, and the compatibility brackets `BX EX`.
    Anywhere,
}

/// An operator's category, and its operands as Annex A gives them: `n` a
/// number, `s` a string, `/` a name, `[` an array, `p` a property list, written
/// out or named, and `*` any number of numbers with a name after them or not.
fn table(operator: &[u8]) -> Option<(Category, &'static str)> {
    use Category::{
        Anywhere, BeginMarked, BeginText, Clipping, Construction, EndMarked, EndText, Painting,
        Special, State, Text,
    };
    Some(match operator {
        b"w" | b"J" | b"j" | b"M" | b"i" => (State, "n"),
        b"d" => (State, "[n"),
        b"ri" | b"gs" | b"CS" | b"cs" => (State, "/"),
        b"SC" | b"SCN" | b"sc" | b"scn" => (State, "*"),
        b"G" | b"g" => (State, "n"),
        b"RG" | b"rg" => (State, "nnn"),
        b"K" | b"k" => (State, "nnnn"),
        b"Tc" | b"Tw" | b"Tz" | b"TL" | b"Tr" | b"Ts" => (State, "n"),
        b"Tf" => (State, "/n"),
        b"q" | b"Q" => (Special, ""),
        b"cm" => (Special, "nnnnnn"),
        b"m" => (Construction { begins: true }, "nn"),
        b"re" => (Construction { begins: true }, "nnnn"),
        b"l" => (Construction { begins: false }, "nn"),
        b"c" => (Construction { begins: false }, "nnnnnn"),
        b"v" | b"y" => (Construction { begins: false }, "nnnn"),
        b"h" => (Construction { begins: false }, ""),
        b"S" | b"s" | b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"n" => (Painting, ""),
        b"W" | b"W*" => (Clipping, ""),
        b"BT" => (BeginText, ""),
        b"ET" => (EndText, ""),
        b"Td" | b"TD" => (Text, "nn"),
        b"Tm" => (Text, "nnnnnn"),
        b"T*" => (Text, ""),
        b"Tj" | b"'" => (Text, "s"),
        b"\"" => (Text, "nns"),
        b"TJ" => (Text, "["),
        b"sh" | b"Do" => (Category::Object, "/"),
        b"BI" => (Category::Object, ""),
        b"BMC" => (BeginMarked, "/"),
        b"BDC" => (BeginMarked, "/p"),
        b"EMC" => (EndMarked, ""),
        b"MP" => (Anywhere, "/"),
        b"DP" => (Anywhere, "/p"),
        b"BX" | b"EX" => (Anywhere, ""),
        _ => return None,
    })
}

/// Figure 9's graphics objects, as the one a stream is inside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Inside {
    /// The page description level.
    Page,
    /// A path object, `m` or `re` having begun it.
    Path,
    /// A path a `W` or `W*` marked, which only a painting operator follows.
    ClippingPath,
    /// A text object.
    Text,
}

/// The kinds of an operator's operands, a letter each in [`table`]'s alphabet;
/// `?` for one no operator takes on its own.
fn kinds(operands: &[Token]) -> String {
    let mut out = String::new();
    let mut open: Vec<char> = Vec::new();
    for token in operands {
        match token {
            Token::ArrayClose | Token::DictClose => {
                let kind = open.pop();
                if let (Some(kind), true) = (kind, open.is_empty()) {
                    out.push(kind);
                } else if kind.is_none() {
                    out.push('?');
                }
            }
            Token::ArrayOpen => open.push('['),
            Token::DictOpen => open.push('p'),
            _ if !open.is_empty() => {}
            Token::Number(_) => out.push('n'),
            Token::String(_) => out.push('s'),
            Token::Name(_) => out.push('/'),
            _ => out.push('?'),
        }
    }
    if !open.is_empty() {
        out.push('?');
    }
    out
}

fn takes(wants: &str, given: &str) -> bool {
    match wants {
        "*" => {
            let numbers = given.strip_suffix('/').unwrap_or(given);
            !given.is_empty() && numbers.chars().all(|kind| kind == 'n')
        }
        "/p" => given == "/p" || given == "//",
        _ => given == wants,
    }
}

/// What is open and has to be closed inside what it was opened in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Open {
    /// 14.6.1: marked content and text objects "shall be properly (separately)
    /// nested".
    Text,
    Marked,
}

/// Everything about `content` that 8.2 does not admit, in order: empty for a
/// stream every reader has to draw.
pub fn violations(content: &[u8]) -> Vec<String> {
    let mut found = Vec::new();
    let mut inside = Inside::Page;
    let mut saves = 0usize;
    let mut open: Vec<Open> = Vec::new();
    let mut operands: Vec<Token> = Vec::new();
    let mut dicts = 0usize;
    let mut tokens = Tokenizer::new(content);
    while let Some(token) = tokens.next_token() {
        let operator = match token {
            // A keyword inside a property list is a value.
            Token::Operator(operator) if dicts == 0 => operator,
            other => {
                match other {
                    Token::DictOpen => dicts += 1,
                    Token::DictClose => dicts = dicts.saturating_sub(1),
                    _ => {}
                }
                operands.push(other);
                continue;
            }
        };
        let at = tokens.position() - operator.len();
        let name = String::from_utf8_lossy(&operator).into_owned();
        let mut say = |what: String| found.push(format!("{name} at {at}: {what}"));
        if operator == b"BI" {
            let taken = skip_inline_image(tokens.rest());
            let image = &tokens.rest()[..taken];
            if !image.ends_with(b"EI") {
                say("the image has no EI".to_string());
            }
            tokens.seek(tokens.position() + taken);
        }
        let given = kinds(&operands);
        operands.clear();
        let Some((category, wants)) = table(&operator) else {
            say("is no operator of Annex A".to_string());
            continue;
        };
        if !takes(wants, &given) {
            say(format!("takes `{wants}` and is given `{given}`"));
        }

        let admitted = match (inside, category) {
            (
                Inside::Path,
                Category::Construction { .. } | Category::Clipping | Category::Painting,
            )
            | (Inside::ClippingPath, Category::Painting) => true,
            (Inside::Path | Inside::ClippingPath, _) => false,
            (
                Inside::Text,
                Category::State
                | Category::Text
                | Category::EndText
                | Category::BeginMarked
                | Category::EndMarked
                | Category::Anywhere,
            ) => true,
            (Inside::Text, _) => false,
            (
                Inside::Page,
                Category::Construction { begins: false }
                | Category::Painting
                | Category::Clipping
                | Category::Text
                | Category::EndText,
            ) => false,
            (Inside::Page, _) => true,
        };
        if !admitted {
            say(format!("does not stand inside {inside:?}"));
        }
        match category {
            Category::Construction { .. } if inside == Inside::Page => inside = Inside::Path,
            Category::Clipping => inside = Inside::ClippingPath,
            Category::Painting => inside = Inside::Page,
            Category::BeginText => {
                inside = Inside::Text;
                open.push(Open::Text);
            }
            Category::EndText => {
                inside = Inside::Page;
                if open.last() == Some(&Open::Text) {
                    open.pop();
                } else {
                    say("ends no text object, or one marked content is open in".to_string());
                }
            }
            Category::BeginMarked => open.push(Open::Marked),
            Category::EndMarked => {
                if open.last() == Some(&Open::Marked) {
                    open.pop();
                } else {
                    say("ends no marked content, or some a text object is open in".to_string());
                }
            }
            Category::Special if operator == b"q" => saves += 1,
            Category::Special if operator == b"Q" => match saves.checked_sub(1) {
                Some(left) => saves = left,
                None => say("has no q".to_string()),
            },
            _ => {}
        }
    }
    if !operands.is_empty() {
        found.push(format!(
            "the end: {} operands are left over",
            operands.len()
        ));
    }
    if inside != Inside::Page {
        found.push(format!("the end: inside {inside:?}"));
    }
    if saves > 0 {
        found.push(format!("the end: {saves} q have no Q"));
    }
    if !open.is_empty() {
        found.push(format!("the end: {open:?} are open"));
    }
    found
}

/// Holds page `index` of `document`: its content, its streams joined as a
/// reader joins them, and each form it draws, at any depth, in the resources it
/// draws in.
#[track_caller]
pub fn holds(label: &str, document: &Document, index: u32) {
    let doc = document.cos();
    let page = tinker_pdf_cos::pages::at(doc, index).expect("the page");
    let content = tinker_pdf_cos::pages::content_bytes(doc, &page);
    let resources = page.resources.clone().unwrap_or_default();
    let mut reached = BTreeSet::new();
    let mut found = Vec::new();
    stream(
        doc,
        "the page",
        &content,
        &resources,
        &mut reached,
        &mut found,
    );
    assert!(
        found.is_empty(),
        "{label}: 8.2 does not admit\n  {}\nof\n{}",
        found.join("\n  "),
        String::from_utf8_lossy(&content)
    );
}

/// One stream's violations, and those of the forms it draws.
fn stream(
    doc: &CosDocument,
    label: &str,
    content: &[u8],
    resources: &Dict,
    reached: &mut BTreeSet<u32>,
    found: &mut Vec<String>,
) {
    found.extend(violations(content).iter().map(|v| format!("{label}: {v}")));
    for (operator, category, name) in names(content) {
        let entry = named(doc, resources, category, &name);
        if entry.is_none() {
            found.push(format!(
                "{label}: {operator} names /{}, which its resources do not hold",
                String::from_utf8_lossy(&name)
            ));
        }
        let Some(form) = entry.and_then(|entry| entry.as_objref()) else {
            continue;
        };
        if category != b"XObject" || !reached.insert(form.num) {
            continue;
        }
        let object = doc.get(form).expect("the XObject");
        let dict = object.as_dict().expect("a stream");
        let subtype = doc.resolve_key(dict, doc.intern(b"Subtype"));
        if subtype.as_name() != Some(doc.intern(b"Form")) {
            continue;
        }
        let own = doc.resolve_key(dict, doc.intern(b"Resources"));
        let scope = own.as_dict().unwrap_or(resources).clone();
        let content = doc.stream_decoded(form).expect("the form decodes");
        let label = format!("form {} 0 R", form.num);
        stream(doc, &label, &content, &scope, reached, found);
    }
}

/// The resources `content` names: the operator, the category and the name.
fn names(content: &[u8]) -> Vec<(String, &'static [u8], Vec<u8>)> {
    let mut out = Vec::new();
    let mut operands: Vec<Token> = Vec::new();
    let mut tokens = Tokenizer::new(content);
    while let Some(token) = tokens.next_token() {
        let Token::Operator(operator) = token else {
            operands.push(token);
            continue;
        };
        let last = |from_end: usize| match operands.iter().rev().nth(from_end) {
            Some(Token::Name(name)) => Some(name.clone()),
            _ => None,
        };
        let device: [&[u8]; 4] = [b"DeviceGray", b"DeviceRGB", b"DeviceCMYK", b"Pattern"];
        let used: Option<(&'static [u8], Vec<u8>)> = match operator.as_slice() {
            b"Do" => last(0).map(|name| (b"XObject".as_slice(), name)),
            b"gs" => last(0).map(|name| (b"ExtGState".as_slice(), name)),
            b"sh" => last(0).map(|name| (b"Shading".as_slice(), name)),
            b"Tf" => last(1).map(|name| (b"Font".as_slice(), name)),
            b"cs" | b"CS" => last(0)
                .filter(|name| !device.contains(&name.as_slice()))
                .map(|name| (b"ColorSpace".as_slice(), name)),
            b"scn" | b"SCN" => last(0).map(|name| (b"Pattern".as_slice(), name)),
            b"BI" => {
                let taken = skip_inline_image(tokens.rest());
                tokens.seek(tokens.position() + taken);
                None
            }
            _ => None,
        };
        if let Some((category, name)) = used {
            let operator = String::from_utf8_lossy(&operator).into_owned();
            out.push((operator, category, name));
        }
        operands.clear();
    }
    out
}

fn named(doc: &CosDocument, resources: &Dict, category: &[u8], name: &[u8]) -> Option<Object> {
    let table = doc.resolve_key(resources, doc.intern(category));
    table.as_dict()?.get(doc.intern(name)).cloned()
}

/// Every form page `index` of `document` draws, with its content: what a test
/// compares to say which streams an edit left as they were.
pub fn forms(document: &Document, index: u32) -> Vec<(ObjRef, Vec<u8>)> {
    let doc = document.cos();
    let page = tinker_pdf_cos::pages::at(doc, index).expect("the page");
    let content = tinker_pdf_cos::pages::content_bytes(doc, &page);
    let resources = page.resources.as_deref().cloned().unwrap_or_default();
    let mut out: Vec<(ObjRef, Vec<u8>)> = Vec::new();
    let mut left = vec![(content, resources)];
    while let Some((content, resources)) = left.pop() {
        for (_, category, name) in names(&content) {
            let entry = named(doc, &resources, category, &name);
            let Some(form) = entry.and_then(|entry| entry.as_objref()) else {
                continue;
            };
            if category != b"XObject" || out.iter().any(|(seen, _)| *seen == form) {
                continue;
            }
            let object = doc.get(form).expect("the XObject");
            let dict = object.as_dict().expect("a stream");
            if dict.get_name(doc.intern(b"Subtype")) != Some(doc.intern(b"Form")) {
                continue;
            }
            let own = doc.resolve_key(dict, doc.intern(b"Resources"));
            let scope = own.as_dict().unwrap_or(&resources).clone();
            let content = doc.stream_decoded(form).expect("the form decodes");
            out.push((form, content.clone()));
            left.push((content, scope));
        }
    }
    out
}
