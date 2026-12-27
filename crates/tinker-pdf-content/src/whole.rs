//! Whether operators somebody hands an editor read as **whole objects** by
//! themselves, so that they can be drawn between two objects of a stream
//! (`docs/design/page-objects.md`, "An edit list"): each stands where 8.2 admits
//! it with the operands Annex A gives it, what they open they close, and they
//! close nothing else.
//!
//! The interpreter draws content that breaks every one of these as well as it
//! can, a stream being what it is. Operators about to be written are not, and
//! one of them left open would take in whatever the stream draws next.

use std::collections::BTreeSet;

use tinker_pdf_cos::Work;

use crate::device::{Device, Operation};
use crate::interpret::{interpret, interpret_counted, FontSource};
use crate::names::named_by;
use crate::objects::{ObjectDevice, Objects};
use crate::state::{GraphicsState, Matrix};
use crate::tokenizer::Token;

/// Operators that read as whole objects, and what they take from what is around
/// them.
#[derive(Clone, Debug, PartialEq)]
pub struct Whole {
    /// What they draw: one object at least.
    pub objects: Objects,
    /// How many graphics states they have saved at once, at most.
    pub saves: usize,
    /// Whether a text object is among them, which sets the text matrices.
    pub text: bool,
    /// The resources they name, by the sub-dictionary each is in.
    pub names: BTreeSet<(&'static [u8], Vec<u8>)>,
}

/// Why operators do not read as whole objects: the operation that begins at
/// `at` does not stand where it does, or is not written as it has to be; or, at
/// their end, something is open or nothing is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotWhole {
    /// Where, among their bytes.
    pub at: usize,
}

impl core::fmt::Display for NotWhole {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "the operators draw no whole objects by themselves, from byte {} on",
            self.at
        )
    }
}

impl std::error::Error for NotWhole {}

/// Reads `content` as whole objects, drawn under `frame` over what `fonts` has.
/// It is run twice, which counts into `work`, where there is one, as
/// [`interpret_counted`] counts a run.
///
/// ```
/// use tinker_pdf_content::{whole, FontSource, Matrix};
///
/// struct NoFonts;
/// impl FontSource for NoFonts {
///     fn decode(&self, _: &[u8], _: &[u8]) -> Vec<(u32, String, f64)> {
///         Vec::new()
///     }
///     fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
///         (0.0, 880.0, -1000.0)
///     }
/// }
///
/// let read = |content: &[u8]| whole::read(content, Matrix::IDENTITY, &NoFonts, None);
/// let drawn = read(b"q 1 0 0 rg 0 0 5 5 re f Q").map(|whole| whole.objects.drawn);
/// assert_eq!(drawn, Ok(1));
/// // The `q` would save what follows, and the path take in its operators.
/// assert_eq!(read(b"q 0 0 5 5 re f").map_err(|e| e.at), Err(14));
/// assert_eq!(read(b"0 0 5 5 re").map_err(|e| e.at), Err(10));
/// ```
///
/// # Errors
///
/// [`NotWhole`], and where.
pub fn read<F: FontSource>(
    content: &[u8],
    frame: Matrix,
    fonts: &F,
    work: Option<&Work>,
) -> Result<Whole, NotWhole> {
    let mut grammar = Grammar::default();
    run(content, frame, &mut grammar, fonts, work);
    if let Some(at) = grammar.broken {
        return Err(NotWhole { at });
    }
    let mut device = ObjectDevice::new();
    run(content, frame, &mut device, fonts, work);
    let objects = device.finish();
    if objects.drawn == 0 {
        let at = content.len();
        return Err(NotWhole { at });
    }
    Ok(Whole {
        objects,
        saves: grammar.deepest,
        text: grammar.text,
        names: grammar.names,
    })
}

fn run<D: Device, F: FontSource>(
    content: &[u8],
    frame: Matrix,
    device: &mut D,
    fonts: &F,
    work: Option<&Work>,
) {
    match work {
        Some(work) => interpret_counted(content, frame, device, fonts, work),
        None => interpret(content, frame, device, fonts),
    }
}

/// Table 51's categories of operator, as far as they say where one stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Category {
    /// Sets a parameter of the graphics, the text or the colour state.
    Sets,
    /// `cm`.
    Concat,
    Save,
    Restore,
    /// `m` and `re`, which begin a path.
    Begins,
    /// The other path construction operators.
    Builds,
    /// `W` and `W*`.
    Clips,
    Paints,
    BeginText,
    EndText,
    /// Positions or shows text.
    Text,
    /// `Do`, `sh` and an inline image.
    Draws,
    BeginMarked,
    EndMarked,
    /// `MP` and `DP`.
    Marks,
    /// `BX` and `EX`.
    BeginCompatible,
    EndCompatible,
}

/// What may be an operand (Annex A): `n` a number, `s` a string, `/` a name, `[`
/// an array, `p` a property list written out or named, and `c` the components of
/// a colour, a pattern's name after them or not.
type Operands = &'static [u8];

/// An operator's category and its operands; `None` for one Annex A does not
/// have.
fn table(operator: &[u8]) -> Option<(Category, Operands)> {
    use Category as C;
    Some(match operator {
        b"w" | b"J" | b"j" | b"M" | b"i" | b"g" | b"G" => (C::Sets, b"n"),
        b"Tc" | b"Tw" | b"Tz" | b"TL" | b"Tr" | b"Ts" => (C::Sets, b"n"),
        b"ri" | b"gs" | b"cs" | b"CS" => (C::Sets, b"/"),
        b"rg" | b"RG" => (C::Sets, b"nnn"),
        b"k" | b"K" => (C::Sets, b"nnnn"),
        b"sc" | b"scn" | b"SC" | b"SCN" => (C::Sets, b"c"),
        b"Tf" => (C::Sets, b"/n"),
        b"d" => (C::Sets, b"[n"),
        b"cm" => (C::Concat, b"nnnnnn"),
        b"q" => (C::Save, b""),
        b"Q" => (C::Restore, b""),
        b"m" => (C::Begins, b"nn"),
        b"re" => (C::Begins, b"nnnn"),
        b"l" => (C::Builds, b"nn"),
        b"c" => (C::Builds, b"nnnnnn"),
        b"v" | b"y" => (C::Builds, b"nnnn"),
        b"h" => (C::Builds, b""),
        b"W" | b"W*" => (C::Clips, b""),
        b"S" | b"s" | b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"n" => (C::Paints, b""),
        b"BT" => (C::BeginText, b""),
        b"ET" => (C::EndText, b""),
        b"T*" => (C::Text, b""),
        b"Td" | b"TD" => (C::Text, b"nn"),
        b"Tm" => (C::Text, b"nnnnnn"),
        b"Tj" | b"'" => (C::Text, b"s"),
        b"\"" => (C::Text, b"nns"),
        b"TJ" => (C::Text, b"["),
        b"Do" | b"sh" => (C::Draws, b"/"),
        b"BI" => (C::Draws, b""),
        b"BMC" => (C::BeginMarked, b"/"),
        b"BDC" => (C::BeginMarked, b"/p"),
        b"EMC" => (C::EndMarked, b""),
        b"MP" => (C::Marks, b"/"),
        b"DP" => (C::Marks, b"/p"),
        b"BX" => (C::BeginCompatible, b""),
        b"EX" => (C::EndCompatible, b""),
        _ => return None,
    })
}

/// The kinds of `operands`, a letter each, a container one with what it holds;
/// `None` where a bracket has no other.
fn kinds(operands: &[Token]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut open: Vec<Token> = Vec::new();
    for token in operands {
        let kind = match token {
            Token::ArrayOpen | Token::DictOpen => {
                open.push(token.clone());
                continue;
            }
            Token::ArrayClose if open.pop()? == Token::ArrayOpen => b'[',
            Token::DictClose if open.pop()? == Token::DictOpen => b'p',
            Token::Number(_) => b'n',
            Token::String(_) => b's',
            Token::Name(_) => b'/',
            _ => return None,
        };
        if open.is_empty() {
            out.push(kind);
        }
    }
    open.is_empty().then_some(out)
}

/// Whether operands of `kinds` are what an operator takes.
fn taken(takes: Operands, kinds: &[u8]) -> bool {
    match takes {
        b"c" => {
            let components = kinds.strip_suffix(b"/").unwrap_or(kinds);
            !kinds.is_empty() && components.iter().all(|kind| *kind == b'n')
        }
        // 14.6.2: a property list by its name among the resources.
        b"/p" => matches!(kinds, b"/p" | b"//"),
        _ => takes == kinds,
    }
}

/// The graphics object an operator stands in (8.2, Figure 9).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Inside {
    /// None: the page description level.
    #[default]
    Page,
    Path,
    /// A path a `W` has marked, which only a painting operator goes on with.
    Marked,
    Text,
}

/// What has been opened and not closed, and has to be before what is around it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Opened {
    State,
    Text,
    Sequence,
    Compatible,
}

/// Holds each operation to [`table`] as it is reported.
#[derive(Debug, Default)]
struct Grammar {
    inside: Inside,
    open: Vec<Opened>,
    /// Where the first operation that does not hold to it begins.
    broken: Option<usize>,
    deepest: usize,
    text: bool,
    names: BTreeSet<(&'static [u8], Vec<u8>)>,
}

impl Grammar {
    /// Whether `operation` stands where it does and is written as it has to be.
    fn admits(&mut self, operation: &Operation<'_>) -> bool {
        let &Operation {
            operator, operands, ..
        } = operation;
        if operator.is_empty() {
            return operands.is_empty() && self.inside == Inside::Page && self.open.is_empty();
        }
        let Some((category, takes)) = table(operator) else {
            // 7.8.2: one a reader does not know is an error but between `BX` and
            // `EX`.
            return self.open.contains(&Opened::Compatible);
        };
        if !operation.complete || !kinds(operands).is_some_and(|kinds| taken(takes, &kinds)) {
            return false;
        }
        let stands = match (self.inside, category) {
            (Inside::Path, Category::Begins | Category::Builds | Category::Clips)
            | (Inside::Path | Inside::Marked, Category::Paints) => true,
            (Inside::Path | Inside::Marked, _) => false,
            (Inside::Text, _) => matches!(
                category,
                Category::Sets
                    | Category::Text
                    | Category::EndText
                    | Category::BeginMarked
                    | Category::EndMarked
                    | Category::Marks
                    | Category::BeginCompatible
                    | Category::EndCompatible
            ),
            (Inside::Page, _) => !matches!(
                category,
                Category::Builds
                    | Category::Clips
                    | Category::Paints
                    | Category::Text
                    | Category::EndText
            ),
        };
        if !stands {
            return false;
        }
        self.names.extend(named_by(operation));
        match category {
            Category::Begins => self.inside = Inside::Path,
            Category::Clips => self.inside = Inside::Marked,
            Category::Paints => self.inside = Inside::Page,
            Category::BeginText => {
                self.inside = Inside::Text;
                self.text = true;
                self.open.push(Opened::Text);
            }
            Category::EndText => {
                self.inside = Inside::Page;
                return self.close(Opened::Text);
            }
            Category::Save => {
                self.open.push(Opened::State);
                let saved = self.open.iter().filter(|open| **open == Opened::State);
                self.deepest = self.deepest.max(saved.count());
            }
            Category::Restore => return self.close(Opened::State),
            Category::BeginMarked => self.open.push(Opened::Sequence),
            Category::EndMarked => return self.close(Opened::Sequence),
            Category::BeginCompatible => self.open.push(Opened::Compatible),
            Category::EndCompatible => return self.close(Opened::Compatible),
            _ => {}
        }
        true
    }

    /// Closes the innermost `opened`, and says whether one was open and may end
    /// here. 14.6.1 has marked content and text objects each end inside what it
    /// began in; a `q` and either may cross.
    fn close(&mut self, opened: Opened) -> bool {
        let nests = |open: &Opened| matches!(open, Opened::Text | Opened::Sequence);
        let found = self.open.iter().rposition(|open| *open == opened);
        let Some(found) = found else {
            return false;
        };
        let crossed = nests(&opened) && self.open[found + 1..].iter().any(nests);
        self.open.remove(found);
        !crossed
    }
}

impl Device for Grammar {
    fn reads_operations(&self) -> bool {
        true
    }

    fn operation(&mut self, operation: &Operation<'_>, _state: &GraphicsState) {
        // A glyph procedure's are not among them.
        if operation.depth == 0 && self.broken.is_none() && !self.admits(operation) {
            self.broken = Some(operation.span.start);
        }
    }

    fn begin_form(&mut self, _id: u64, _name: &[u8]) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoFonts;

    impl FontSource for NoFonts {
        fn decode(&self, _font: &[u8], bytes: &[u8]) -> Vec<(u32, String, f64)> {
            let shown = |byte: &u8| (u32::from(*byte), char::from(*byte).to_string(), 500.0);
            bytes.iter().map(shown).collect()
        }
        fn vertical_metrics(&self, _font: &[u8], _code: u32) -> (f64, f64, f64) {
            (0.0, 880.0, -1000.0)
        }
    }

    fn check(content: &str) -> Result<Whole, usize> {
        read(content.as_bytes(), Matrix::IDENTITY, &NoFonts, None).map_err(|broken| broken.at)
    }

    /// So that `?` hands it on as it does any other error, and it says where.
    #[test]
    fn what_is_not_whole_is_a_std_error() {
        let read = |content: &[u8]| -> Result<Whole, Box<dyn std::error::Error + Send + Sync>> {
            Ok(read(content, Matrix::IDENTITY, &NoFonts, None)?)
        };
        let error = read(b"q 0 0 5 5 re f").expect_err("the `q` is not closed");
        assert!(error.to_string().ends_with("from byte 14 on"), "{error}");
    }

    /// What every kind of object is written with reads as whole, and says how
    /// deep it saves, whether it sets the text matrices and what it names.
    #[test]
    fn whole_objects_read_as_whole() {
        for (content, drawn, saves, text) in [
            ("1 0 0 rg 0 0 5 5 re f", 1, 0, false),
            (
                "q 2 0 0 2 0 0 cm [3 1] 0 d 0 0 m 5 5 l h B q Q Q 1 1 2 2 re W* n 0 0 9 9 re S",
                2,
                2,
                false,
            ),
            (
                "BT /F1 12 Tf 1 0 0 1 5 5 Tm (a) Tj 0 -14 TD (b) ' 1 2 (c) \" [(d) -3] TJ T* ET",
                4,
                0,
                true,
            ),
            ("/Im1 Do /Sh1 sh", 2, 0, false),
            (
                "BI /W 1 /H 1 /CS /Cs1 /BPC 8 ID \u{1} EI /GS1 gs /Perceptual ri 0 i",
                1,
                0,
                false,
            ),
            (
                "/OC /MC0 BDC q /Span << /MCID 0 /K [1 << >>] >> BDC BT (a) Tj /B BMC ET EMC Q EMC",
                0,
                0,
                true,
            ),
            (
                "BX /Un known 5 frob EX /Mark MP /Mark /MC1 DP 0 0 1 1 re b",
                1,
                0,
                false,
            ),
            (
                "/Cs1 cs 0.2 0.4 sc /Pattern CS 1 /P1 SCN 0 0 1 1 re B* % at the end",
                1,
                0,
                false,
            ),
        ] {
            // The one of these that crosses: a sequence opened inside a text
            // object and ended outside it.
            if content.contains("/B BMC ET") {
                assert_eq!(check(content), Err(content.find(" ET").expect("written")));
                continue;
            }
            let whole = check(content).expect(content);
            assert_eq!(
                (whole.objects.drawn, whole.saves, whole.text),
                (drawn, saves, text),
                "{content}"
            );
        }
        let named = check(
            "/GS1 gs /F1 9 Tf /Cs1 cs /P1 scn /DeviceRGB CS /OC /MC0 BDC /Im1 Do EMC \
             BI /CS /Cs2 ID x EI",
        );
        let named = named.expect("whole").names;
        let wanted: Vec<(&[u8], Vec<u8>)> = vec![
            (b"ColorSpace", b"Cs1".to_vec()),
            (b"ColorSpace", b"Cs2".to_vec()),
            (b"ExtGState", b"GS1".to_vec()),
            (b"Font", b"F1".to_vec()),
            (b"Pattern", b"P1".to_vec()),
            (b"Properties", b"MC0".to_vec()),
            (b"XObject", b"Im1".to_vec()),
        ];
        assert_eq!(named.into_iter().collect::<Vec<_>>(), wanted);
    }

    /// Each way operators are not whole is found at the operation that is not,
    /// or at the end.
    #[test]
    fn what_is_left_open_is_found_where_it_is() {
        let drawn = "0 0 5 5 re f";
        for (content, at) in [
            // Nothing drawn.
            ("", 0),
            ("1 w", 3),
            // Open at the end: a path, a state, a text object, a sequence, a
            // string, an image, operands.
            ("0 0 5 5 re", 10),
            ("q 0 0 5 5 re f", 14),
            ("BT (a) Tj", 9),
            ("/A BMC 0 0 5 5 re f", 19),
            ("0 0 5 5 re f (a Tj", 12),
            ("0 0 5 5 re f 1 0 0", 12),
            ("0 0 5 5 re f BI /W 1 ID \u{1}", 12),
            ("BX 0 0 5 5 re f", 15),
            // Closed and not opened.
            ("0 0 5 5 re f Q", 12),
            ("0 0 5 5 re f EMC", 12),
            ("0 0 5 5 re f ET", 12),
            ("0 0 5 5 re f EX", 12),
            // Where 8.2 does not admit them.
            ("0 0 5 5 re 1 0 0 rg f", 10),
            ("BT q (a) Tj Q ET", 2),
            ("BT 0 0 5 5 re f ET", 2),
            ("5 5 l S", 0),
            ("0 0 5 5 re W 1 1 l n", 12),
            ("f", 0),
            ("(a) Tj", 0),
            // Operands that are not the operator's.
            ("1 0 rg 0 0 5 5 re f", 0),
            ("9 0 0 5 5 re f", 0),
            ("(a) w 0 0 5 5 re f", 0),
            ("[1 0 d 0 0 5 5 re f", 0),
            ("1] 0 d 0 0 5 5 re f", 0),
            // No operator of Annex A.
            ("frob 0 0 5 5 re f", 0),
        ] {
            assert_eq!(check(content).err(), Some(at), "{content}");
        }
        let long = format!("{} {drawn}", "1 ".repeat(2 * crate::MAX_OPERANDS));
        assert_eq!(check(&long).err(), Some(0), "too many operands to read");
        assert!(check(drawn).is_ok());
    }
}
