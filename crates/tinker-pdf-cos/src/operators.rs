//! A content stream (7.8.2) read operator by operator, for what puts one
//! beside or inside another: what a page leaves open at its end, and a page's
//! or a form's content as it can be drawn inside other content.

use std::ops::Range;

use crate::lexer::{is_delimiter, Lexer, Token, TokenKind};
use crate::limits;
use crate::warn::WarningSink;

/// One operator of a content stream.
pub(crate) struct Operator<'a> {
    /// The operator itself.
    pub(crate) name: &'a [u8],
    /// The bytes it takes, from its first operand to its end: for `BI`, to the
    /// end of the image's `EI`.
    pub(crate) span: Range<usize>,
}

/// What comes next in a content stream.
pub(crate) enum Next<'a> {
    /// An operator, whose operands are [`Operators::operands`].
    Operator(Operator<'a>),
    /// Nothing: the stream is read to its end.
    End,
    /// What nothing here can follow.
    Lost,
}

/// A content stream's operators, in order.
///
/// An inline image is one operator, `BI`: its data is passed over to its `EI`
/// as the interpreter passes it over (8.9.7), so that bytes of it that spell
/// operators are not taken for any.
pub(crate) struct Operators<'a> {
    content: &'a [u8],
    lexer: Lexer<'a>,
    sink: WarningSink,
    operands: Vec<Token>,
    at: usize,
}

impl<'a> Operators<'a> {
    /// The operators of `content`.
    pub(crate) fn new(content: &'a [u8]) -> Operators<'a> {
        Operators {
            content,
            lexer: Lexer::new(content),
            sink: WarningSink::new(),
            operands: Vec::new(),
            at: 0,
        }
    }

    /// The operands of the operator [`Operators::next`] last found.
    pub(crate) fn operands(&self) -> &[Token] {
        &self.operands
    }

    /// The next operator.
    pub(crate) fn next(&mut self) -> Next<'a> {
        self.operands.clear();
        // Every token takes a byte at the least, so this bounds the walk; the
        // check that it gets on makes the bound unnecessary rather than load
        // bearing.
        for _ in 0..=self.content.len() {
            let token = self.lexer.next_token(&mut self.sink);
            let (start, end) = (place(token.start), place(token.end));
            match token.kind {
                TokenKind::Eof => return Next::End,
                TokenKind::Unknown => {
                    let Some(name) = self.content.get(start..end) else {
                        return Next::Lost;
                    };
                    let first = self.operands.first();
                    let start = first.map_or(start, |first| place(first.start));
                    let mut span = start..end;
                    match name {
                        b"BI" => {
                            let rest = self.content.get(end..).unwrap_or_default();
                            span.end = end.saturating_add(inline_image_end(rest));
                            self.lexer.seek(span.end as u64);
                        }
                        // Outside what `BI` passed over they mean that the
                        // rule and the content disagree about where an image's
                        // data ends.
                        b"ID" | b"EI" => return Next::Lost,
                        _ => {}
                    }
                    if span.end <= self.at {
                        return Next::Lost;
                    }
                    self.at = span.end;
                    return Next::Operator(Operator { name, span });
                }
                _ => self.operands.push(token),
            }
            if end <= self.at {
                return Next::Lost;
            }
            self.at = end;
        }
        Next::Lost
    }
}

/// How many bytes after `BI` an inline image runs, to the end of its `EI`
/// (8.9.7) — `EI` preceded by white space and followed by white space, a
/// delimiter or the end — or to the end of `rest` when there is none.
///
/// The rule `tinker-pdf-content`'s interpreter skips an inline image by,
/// restated because that crate reads this one and not the other way round: a
/// skip that disagreed would count operators inside the image's data that the
/// page does not run.
pub(crate) fn inline_image_end(rest: &[u8]) -> usize {
    inline_image_close(rest).unwrap_or(rest.len())
}

/// [`inline_image_end`], where there is an `EI`.
pub(crate) fn inline_image_close(rest: &[u8]) -> Option<usize> {
    let mut i = 0usize;
    while i + 1 < rest.len() {
        if rest.get(i) == Some(&b'E') && rest.get(i + 1) == Some(&b'I') {
            let before_ok = i == 0
                || rest
                    .get(i - 1)
                    .is_some_and(|b| b.is_ascii_whitespace() || *b == 0);
            let after_ok = rest
                .get(i + 2)
                .is_none_or(|b| b.is_ascii_whitespace() || is_delimiter(*b));
            if before_ok && after_ok {
                return Some(i + 2);
            }
        }
        i += 1;
    }
    None
}

/// The sub-dictionary of a resource dictionary (7.8.3, Table 33) that holds what
/// `operator` names, for one that names a resource.
pub(crate) fn category_named(operator: &[u8]) -> Option<&'static [u8]> {
    match operator {
        b"Tf" => Some(b"Font"),
        b"gs" => Some(b"ExtGState"),
        b"cs" | b"CS" => Some(b"ColorSpace"),
        b"scn" | b"SCN" => Some(b"Pattern"),
        b"sh" => Some(b"Shading"),
        b"Do" => Some(b"XObject"),
        b"BDC" | b"DP" => Some(b"Properties"),
        _ => None,
    }
}

/// The resource `operator` names, taking `operands`: the sub-dictionary it is in
/// ([`category_named`]) and its name, which is the last name before the operator,
/// and of a marked-content operator the last operand, whose tag is no resource
/// (14.6.2).
pub(crate) fn resource_named<'a>(
    operator: &[u8],
    operands: &'a [Token],
) -> Option<(&'static [u8], &'a [u8])> {
    let category = category_named(operator)?;
    let name = |token: &'a Token| match &token.kind {
        TokenKind::Name(name) => Some(name.as_slice()),
        _ => None,
    };
    let named = match (category, operands) {
        (b"Properties", [_, .., last]) => name(last),
        (b"Properties", _) => None,
        (_, operands) => operands.iter().rev().find_map(name),
    };
    named.map(|name| (category, name))
}

/// What an operator takes before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Takes {
    /// Nothing.
    Nothing,
    /// So many numbers.
    Numbers(usize),
    /// A colour's components, however many its space has.
    Components,
    /// A colour's components, a pattern's name, or the first and then the
    /// second.
    ComponentsOrPattern,
    /// A name.
    Name,
    /// A name and a number.
    NameNumber,
    /// A string.
    String,
    /// Two numbers and a string.
    NumbersString,
    /// An array of strings and numbers.
    StringsArray,
    /// An array of numbers, and a number.
    NumbersArray,
    /// A tag, and a property list: a dictionary, or the name of one.
    Properties,
}

/// The operators a page's content is made of and what each takes (Annex A,
/// and the clause it gives for each). `d0` and `d1` are a glyph procedure's
/// alone (9.6.4), and `BI`, `ID` and `EI` are an inline image, whose operands
/// lie inside it.
const OPERATORS: [(&[u8], Takes); 68] = [
    // Graphics state (8.4.4).
    (b"q", Takes::Nothing),
    (b"Q", Takes::Nothing),
    (b"cm", Takes::Numbers(6)),
    (b"w", Takes::Numbers(1)),
    (b"J", Takes::Numbers(1)),
    (b"j", Takes::Numbers(1)),
    (b"M", Takes::Numbers(1)),
    (b"d", Takes::NumbersArray),
    (b"ri", Takes::Name),
    (b"i", Takes::Numbers(1)),
    (b"gs", Takes::Name),
    // Paths (8.5.2, 8.5.3, 8.5.4).
    (b"m", Takes::Numbers(2)),
    (b"l", Takes::Numbers(2)),
    (b"c", Takes::Numbers(6)),
    (b"v", Takes::Numbers(4)),
    (b"y", Takes::Numbers(4)),
    (b"h", Takes::Nothing),
    (b"re", Takes::Numbers(4)),
    (b"S", Takes::Nothing),
    (b"s", Takes::Nothing),
    (b"f", Takes::Nothing),
    (b"F", Takes::Nothing),
    (b"f*", Takes::Nothing),
    (b"B", Takes::Nothing),
    (b"B*", Takes::Nothing),
    (b"b", Takes::Nothing),
    (b"b*", Takes::Nothing),
    (b"n", Takes::Nothing),
    (b"W", Takes::Nothing),
    (b"W*", Takes::Nothing),
    // Colour and shading (8.6.8, 8.7.4.2).
    (b"CS", Takes::Name),
    (b"cs", Takes::Name),
    (b"SC", Takes::Components),
    (b"sc", Takes::Components),
    (b"SCN", Takes::ComponentsOrPattern),
    (b"scn", Takes::ComponentsOrPattern),
    (b"G", Takes::Numbers(1)),
    (b"g", Takes::Numbers(1)),
    (b"RG", Takes::Numbers(3)),
    (b"rg", Takes::Numbers(3)),
    (b"K", Takes::Numbers(4)),
    (b"k", Takes::Numbers(4)),
    (b"sh", Takes::Name),
    // External objects (8.8).
    (b"Do", Takes::Name),
    // Text (9.3, 9.4).
    (b"BT", Takes::Nothing),
    (b"ET", Takes::Nothing),
    (b"Tc", Takes::Numbers(1)),
    (b"Tw", Takes::Numbers(1)),
    (b"Tz", Takes::Numbers(1)),
    (b"TL", Takes::Numbers(1)),
    (b"Tf", Takes::NameNumber),
    (b"Tr", Takes::Numbers(1)),
    (b"Ts", Takes::Numbers(1)),
    (b"Td", Takes::Numbers(2)),
    (b"TD", Takes::Numbers(2)),
    (b"Tm", Takes::Numbers(6)),
    (b"T*", Takes::Nothing),
    (b"Tj", Takes::String),
    (b"TJ", Takes::StringsArray),
    (b"'", Takes::String),
    (b"\"", Takes::NumbersString),
    // Marked content (14.6.1) and compatibility sections (7.8.2).
    (b"MP", Takes::Name),
    (b"DP", Takes::Properties),
    (b"BMC", Takes::Name),
    (b"BDC", Takes::Properties),
    (b"EMC", Takes::Nothing),
    (b"BX", Takes::Nothing),
    (b"EX", Takes::Nothing),
];

impl Takes {
    /// What `operator` takes; `None` for what is no operator of a page's
    /// content.
    pub(crate) fn of(operator: &[u8]) -> Option<Takes> {
        let known = OPERATORS.iter().find(|(name, _)| *name == operator);
        known.map(|(_, takes)| *takes)
    }

    /// Whether `operands` are that and nothing else.
    pub(crate) fn admits(self, operands: &[Token]) -> bool {
        let number = |token: &Token| matches!(token.kind, TokenKind::Int(_) | TokenKind::Real(_));
        let name = |token: &Token| matches!(token.kind, TokenKind::Name(_));
        let string = |token: &Token| matches!(token.kind, TokenKind::String(_));
        match (self, operands) {
            (Takes::Nothing, operands) => operands.is_empty(),
            (Takes::Numbers(count), operands) => {
                operands.len() == count && operands.iter().all(number)
            }
            (Takes::Components, operands) => !operands.is_empty() && operands.iter().all(number),
            (Takes::ComponentsOrPattern, [components @ .., last]) => {
                (number(last) || name(last)) && components.iter().all(number)
            }
            (Takes::Name, [only]) => name(only),
            (Takes::NameNumber, [first, second]) => name(first) && number(second),
            (Takes::String, [only]) => string(only),
            (Takes::NumbersString, [first, second, last]) => {
                number(first) && number(second) && string(last)
            }
            (Takes::StringsArray, operands) => {
                array(operands).is_some_and(|items| items.iter().all(|i| string(i) || number(i)))
            }
            (Takes::NumbersArray, [dashes @ .., phase]) => {
                number(phase) && array(dashes).is_some_and(|items| items.iter().all(number))
            }
            (Takes::Properties, [tag, list @ ..]) => {
                name(tag) && (matches!(list, [only] if name(only)) || dictionary(list).is_some())
            }
            _ => false,
        }
    }

    /// It in words.
    pub(crate) fn words(self) -> &'static str {
        match self {
            Takes::Nothing => "no operand",
            Takes::Numbers(1) => "a number",
            Takes::Numbers(2) => "two numbers",
            Takes::Numbers(3) => "three numbers",
            Takes::Numbers(4) => "four numbers",
            Takes::Numbers(_) => "six numbers",
            Takes::Components => "a colour's components",
            Takes::ComponentsOrPattern => "a colour's components or a pattern's name",
            Takes::Name => "a name",
            Takes::NameNumber => "a name and a number",
            Takes::String => "a string",
            Takes::NumbersString => "two numbers and a string",
            Takes::StringsArray => "an array of strings and numbers",
            Takes::NumbersArray => "an array of numbers and a number",
            Takes::Properties => "a tag and a property list",
        }
    }
}

/// What is between the brackets where `tokens` are one array and no more.
fn array(tokens: &[Token]) -> Option<&[Token]> {
    let (first, rest) = tokens.split_first()?;
    let (last, items) = rest.split_last()?;
    (first.kind == TokenKind::ArrayOpen
        && last.kind == TokenKind::ArrayClose
        && past_value(tokens, 0) == tokens.len())
    .then_some(items)
}

/// The entries where `tokens` are one dictionary and no more: each key, and
/// the tokens of its value.
pub(crate) fn dictionary(tokens: &[Token]) -> Option<Vec<(&[u8], &[Token])>> {
    let (first, rest) = tokens.split_first()?;
    let (last, items) = rest.split_last()?;
    if first.kind != TokenKind::DictOpen || last.kind != TokenKind::DictClose {
        return None;
    }
    entries(items)
}

/// The key and value pairs `tokens` are, and nothing else: a dictionary's
/// content, or what stands between an inline image's `BI` and its `ID`.
pub(crate) fn entries(tokens: &[Token]) -> Option<Vec<(&[u8], &[Token])>> {
    let mut entries = Vec::new();
    let mut at = 0;
    while let Some(key) = tokens.get(at) {
        let TokenKind::Name(key) = &key.kind else {
            return None;
        };
        let end = past_value(tokens, at + 1);
        let value = tokens.get(at + 1..end).filter(|value| closed(value))?;
        entries.push((key.as_slice(), value));
        at = end;
    }
    Some(entries)
}

/// Whether `value` is a value, and each bracket in it is closed by its own.
fn closed(value: &[Token]) -> bool {
    let mut open = Vec::new();
    for token in value {
        match token.kind {
            TokenKind::ArrayOpen => open.push(TokenKind::ArrayClose),
            TokenKind::DictOpen => open.push(TokenKind::DictClose),
            TokenKind::ArrayClose | TokenKind::DictClose => {
                if open.pop().as_ref() != Some(&token.kind) {
                    return false;
                }
            }
            TokenKind::ProcOpen | TokenKind::ProcClose | TokenKind::Unknown => return false,
            _ => {}
        }
    }
    open.is_empty() && !value.is_empty()
}

/// Whether a path is under construction after `operator`: one that begins it, goes on
/// with it (8.5.2) or marks it as a clip (8.5.4), or one that paints it or ends it (8.5.3).
/// `None` for what is no operator of a path.
pub(crate) fn path_goes_on(operator: &[u8]) -> Option<bool> {
    match operator {
        b"m" | b"l" | b"c" | b"v" | b"y" | b"h" | b"re" | b"W" | b"W*" => Some(true),
        b"S" | b"s" | b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"n" => Some(false),
        _ => None,
    }
}

/// Something content opens and may leave open when it ends (7.8.2: a page's
/// content streams are one stream, so nothing closes at a stream boundary).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Opened {
    /// `q` (8.4.2), closed by `Q`.
    Save,
    /// `BT` (9.4.1), closed by `ET`.
    Text,
    /// `BMC` or `BDC` (14.6), closed by `EMC`.
    Marked,
}

impl Opened {
    /// The operator that closes it.
    pub(crate) const fn closer(self) -> &'static [u8] {
        match self {
            Opened::Save => b"Q",
            Opened::Text => b"ET",
            Opened::Marked => b"EMC",
        }
    }
}

/// `content`, a page's or a form's, as it is drawn inside other content, or
/// `None` where it is that already.
///
/// What ties it to where it was goes: a marked-content sequence with an
/// `/MCID` is content of a structure element of its own document (14.7.4.2),
/// and a sequence marked `/Artifact` says what a piece is on its own page
/// (14.8.2.2), where here the whole is content or an artifact as whoever draws
/// it says. What such a sequence says besides, a replacement text or a
/// language, stays. And it closes what it opens and nothing else (8.4.2, 9.4.1,
/// 14.6.1): a `Q` or an `EMC` with nothing to close is taken out, and what is
/// open at the end is closed there.
///
/// Content nothing here can follow stands as it is.
pub(crate) fn contained(content: &[u8]) -> Option<Vec<u8>> {
    closed_in(content, false)
}

/// [`contained`], but for content that nobody says anything of where it is drawn, as a
/// look's: what is an artifact in it stays one.
pub(crate) fn contained_with_artifacts(content: &[u8]) -> Option<Vec<u8>> {
    closed_in(content, true)
}

fn closed_in(content: &[u8], keeps_artifacts: bool) -> Option<Vec<u8>> {
    let mut operators = Operators::new(content);
    let mut cuts: Vec<Range<usize>> = Vec::new();
    // What is open, outermost first, and whether what opened it stays.
    let mut open: Vec<(Opened, bool)> = Vec::new();
    loop {
        let operator = match operators.next() {
            Next::Operator(operator) => operator,
            Next::End => break,
            Next::Lost => return None,
        };
        match operator.name {
            b"q" => open.push((Opened::Save, true)),
            // 9.4.1: text objects do not nest; a second `BT` is the same
            // object, and one `ET` ends it.
            b"BT" if !open.contains(&(Opened::Text, true)) => open.push((Opened::Text, true)),
            b"BMC" | b"BDC" => {
                let (stays, cut) = match Mark::of(operators.operands(), keeps_artifacts) {
                    Mark::Whole => (true, None),
                    Mark::Without(entry) => (true, Some(entry)),
                    Mark::Gone => (false, Some(operator.span)),
                };
                cuts.extend(cut);
                open.push((Opened::Marked, stays));
            }
            b"Q" | b"ET" | b"EMC" => {
                let kind = match operator.name {
                    b"Q" => Opened::Save,
                    b"ET" => Opened::Text,
                    _ => Opened::Marked,
                };
                // The innermost of its kind rather than the innermost of all:
                // content that interleaves a save with a marked-content
                // sequence still closes each where a reader closes it.
                let opened = open.iter().rposition(|(opened, _)| *opened == kind);
                let stays = opened.is_some_and(|at| open.remove(at).1);
                if !stays {
                    cuts.push(operator.span);
                }
            }
            _ => {}
        }
        if open.len() > limits::MAX_NEST_DEPTH as usize {
            return None;
        }
    }
    open.retain(|(_, stays)| *stays);
    if cuts.is_empty() && open.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(content.len());
    let mut from = 0;
    for cut in cuts {
        out.extend_from_slice(content.get(from..cut.start).unwrap_or_default());
        // The tokens either side of it stay two.
        out.push(b' ');
        from = cut.end;
    }
    out.extend_from_slice(content.get(from..).unwrap_or_default());
    for (opened, _) in open.iter().rev() {
        out.push(b'\n');
        out.extend_from_slice(opened.closer());
    }
    Some(out)
}

/// What of a marked-content operator stays when its content is drawn
/// elsewhere.
enum Mark {
    /// All of it.
    Whole,
    /// All of it but one entry of its property list, where that lies.
    Without(Range<usize>),
    /// Nothing, and nothing of the `EMC` that ends the sequence.
    Gone,
}

impl Mark {
    /// Of a `BMC` or a `BDC` with `operands`: a tag, and for a `BDC` a property
    /// list, written there or the name of one among the resources — whose
    /// `/MCID` the copy of the resources leaves out.
    fn of(operands: &[Token], keeps_artifacts: bool) -> Mark {
        let Some((tag, list)) = operands.split_first() else {
            return Mark::Whole;
        };
        let is_artifact = matches!(&tag.kind, TokenKind::Name(tag) if tag == b"Artifact");
        if is_artifact && !keeps_artifacts {
            return Mark::Gone;
        }
        if !matches!(list.first(), Some(open) if open.kind == TokenKind::DictOpen) {
            return Mark::Whole;
        }
        let (mut identifier, mut others) = (None, false);
        let mut at = 1;
        while let Some(key) = list.get(at) {
            let TokenKind::Name(name) = &key.kind else {
                break;
            };
            at = past_value(list, at + 1);
            if name == b"MCID" {
                let last = list.get(at - 1).unwrap_or(key);
                identifier = Some(place(key.start)..place(last.end));
            } else {
                others = true;
            }
        }
        match identifier {
            Some(entry) if others || is_artifact => Mark::Without(entry),
            Some(_) => Mark::Gone,
            None => Mark::Whole,
        }
    }
}

/// Where the value that begins at `from` ends, which is past every bracket it
/// opens; `from` itself where the dictionary it would be in ends instead.
fn past_value(tokens: &[Token], from: usize) -> usize {
    let (mut at, mut depth) = (from, 0usize);
    while let Some(token) = tokens.get(at) {
        match token.kind {
            TokenKind::DictOpen | TokenKind::ArrayOpen => depth += 1,
            TokenKind::DictClose | TokenKind::ArrayClose if depth == 0 => break,
            TokenKind::DictClose | TokenKind::ArrayClose => depth -= 1,
            _ => {}
        }
        at += 1;
        if depth == 0 {
            break;
        }
    }
    at
}

/// A token's offset as an index into the content it was read from.
fn place(at: u64) -> usize {
    usize::try_from(at).unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn_elsewhere(content: &str) -> String {
        let out = contained(content.as_bytes()).unwrap_or_else(|| content.as_bytes().to_vec());
        String::from_utf8(out).expect("text")
    }

    #[test]
    fn the_operators_are_read_with_their_operands() {
        let content = b"1 0 0 rg /P << /MCID 0 >> BDC BI /W 1 ID q EI Q";
        let mut operators = Operators::new(content);
        let mut read = Vec::new();
        while let Next::Operator(operator) = operators.next() {
            let text = String::from_utf8_lossy(&content[operator.span.clone()]).into_owned();
            read.push((operators.operands().len(), text));
        }
        let expected = [
            (3, "1 0 0 rg"),
            (5, "/P << /MCID 0 >> BDC"),
            (0, "BI /W 1 ID q EI"),
            (0, "Q"),
        ];
        assert_eq!(read, expected.map(|(n, text)| (n, text.to_owned())));
        assert!(matches!(Operators::new(b"ID x").next(), Next::Lost));
    }

    /// The resource an operator names is the last name it takes, and the last operand
    /// alone where its first is a tag.
    #[test]
    fn an_operator_names_a_resource_of_its_sub_dictionary() {
        let named = |content: &[u8]| {
            let mut operators = Operators::new(content);
            let Next::Operator(operator) = operators.next() else {
                panic!("no operator in {content:?}");
            };
            let named = resource_named(operator.name, operators.operands());
            named
                .map(|(table, name)| [table, name].map(|b| String::from_utf8_lossy(b).into_owned()))
        };
        for (content, table, name) in [
            (&b"/F1 12 Tf"[..], "Font", "F1"),
            (b"/G gs", "ExtGState", "G"),
            (b"/Cs cs", "ColorSpace", "Cs"),
            (b"/DeviceRGB CS", "ColorSpace", "DeviceRGB"),
            (b"0.5 1 /P scn", "Pattern", "P"),
            (b"/P#20Q SCN", "Pattern", "P Q"),
            (b"/S sh", "Shading", "S"),
            (b"/X Do", "XObject", "X"),
            (b"/OC /Layer BDC", "Properties", "Layer"),
            (b"/Span /Said DP", "Properties", "Said"),
        ] {
            let expected = [table.to_owned(), name.to_owned()];
            assert_eq!(named(content), Some(expected), "{content:?}");
        }
        for content in [
            &b"0.5 0 0 scn"[..],
            b"1 0 0 rg",
            b"/Tag BMC",
            b"/Tag BDC",
            b"/P << /MCID 0 /K /V >> BDC",
            b"12 Tf",
        ] {
            assert_eq!(named(content), None, "{content:?}");
        }
    }

    /// **Each operator takes the operands its clause gives it**, no fewer, no
    /// more and no others, whatever stands between them.
    #[test]
    fn an_operator_admits_what_it_takes() {
        let admitted = |content: &str| {
            let mut operators = Operators::new(content.as_bytes());
            let Next::Operator(operator) = operators.next() else {
                panic!("{content}: no operator");
            };
            Takes::of(operator.name).map(|takes| takes.admits(operators.operands()))
        };
        for content in [
            "q",
            "1 0 0 1 .5 -2 cm",
            "[] 0 d",
            "[3 2.5] 1 d",
            "0.5 sc",
            "0 0 0 1 SC",
            "/P1 scn",
            "1 0 /P1 SCN",
            "/F1 12 Tf",
            "(a) Tj",
            "<0041> '",
            "1 2 (a) \"",
            "[(a) -20 <62>] TJ",
            "[ % nothing (\n ] TJ",
            "/Span BMC",
            "/OC /Layer BDC",
            "/Span << /Lang (en) /E [ << /K 1 >> true null ] >> DP",
            "/Span << >> BDC",
        ] {
            assert_eq!(admitted(content), Some(true), "{content}");
        }
        for content in [
            "1 q",
            "1 0 0 1 0 cm",
            "1 0 0 1 0 0 0 cm",
            "(a) 0 0 1 0 0 cm",
            "0 d",
            "[(a)] 0 d",
            "[3 2 0 d",
            "[3] [2] 0 d",
            "3 2] 0 d",
            "sc",
            "/P1 sc",
            "/P1 1 scn",
            "scn",
            "12 /F1 Tf",
            "[[(a)]] TJ",
            "[/a] TJ",
            "/Span BDC",
            "/Span << /Lang >> BDC",
            "/Span << (en) 1 >> BDC",
            "/Span << /K [ >> BDC",
            "/Span << /K << ] >> BDC",
            "/Span /P1 /P2 BDC",
            "[(a)] Tj",
            "true gs",
            "null Do",
        ] {
            assert_eq!(admitted(content), Some(false), "{content}");
        }
        for name in ["Tq", "BI", "d0", "d1", "QQ", "tj", "R*", ")"] {
            assert_eq!(Takes::of(name.as_bytes()), None, "{name}");
        }
    }

    /// What says nothing of where the content was stands byte for byte.
    #[test]
    fn content_that_is_whole_by_itself_is_left_as_it_is() {
        for content in [
            "",
            "q 1 0 0 rg 0 0 5 5 re f Q",
            "/OC /Layer BDC 0 0 5 5 re f EMC",
            "/Span << /ActualText (MCID) /E [ << /MCID 1 >> ] >> BDC (x) Tj EMC",
            "BT (/P <</MCID 0>> BDC) Tj ET % EMC",
            "BI /W 1 /H 1 /BPC 8 /CS /G ID Q EI",
        ] {
            assert_eq!(contained(content.as_bytes()), None, "{content}");
        }
    }

    #[test]
    fn marks_of_the_document_it_was_in_are_taken_out() {
        assert_eq!(
            drawn_elsewhere("/P <</MCID 0>>BDC (a) Tj EMC /Artifact BMC (b) Tj EMC"),
            "  (a) Tj     (b) Tj  "
        );
        assert_eq!(
            drawn_elsewhere("/Artifact <</Type /Pagination>> BDC /OC /L BDC f EMC EMC"),
            "  /OC /L BDC f EMC  "
        );
        // What the sequence says besides its place in the structure stays.
        assert_eq!(
            drawn_elsewhere("/Span <</MCID 3 /ActualText (x) >> BDC f EMC"),
            "/Span <<  /ActualText (x) >> BDC f EMC"
        );
    }

    /// What is an artifact stays one where nothing is said of the whole.
    #[test]
    fn an_artifact_is_one_still_where_nobody_says_what_it_is() {
        let kept = |content: &str| {
            let out = contained_with_artifacts(content.as_bytes());
            out.map(|out| String::from_utf8(out).expect("text"))
        };
        for content in [
            "/Artifact BMC (b) Tj EMC",
            "/Artifact <</Type /Pagination>> BDC f EMC",
        ] {
            assert_eq!(kept(content), None, "{content}");
        }
        let numbered = "/P <</MCID 0>>BDC /Artifact <</MCID 1>> BDC f EMC EMC Q";
        assert_eq!(
            kept(numbered).as_deref(),
            Some("  /Artifact << >> BDC f EMC    ")
        );
    }

    #[test]
    fn it_closes_what_it_opens_and_nothing_else() {
        assert_eq!(drawn_elsewhere("f Q"), "f  ");
        assert_eq!(drawn_elsewhere("EMC f ET"), "  f  ");
        assert_eq!(
            drawn_elsewhere("q /P <</MCID 0>> BDC /OC /L BDC BT (x) Tj"),
            "q   /OC /L BDC BT (x) Tj\nET\nEMC\nQ"
        );
        assert_eq!(drawn_elsewhere("q /OC /L BDC Q EMC"), "q /OC /L BDC Q EMC");
    }
}
