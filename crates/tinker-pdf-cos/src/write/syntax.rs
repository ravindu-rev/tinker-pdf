//! Objects as a file spells them (7.3): strings, names, numbers, arrays and
//! dictionaries, how closely a real is stated, and the white space between
//! one token and the next.

use super::chain::Lookup;
use super::metadata::StatedObjects;
use crate::lexer::{Lexer, TokenKind};
use crate::name::{Name, NameTable};
use crate::object::{Dict, ObjRef, Object, PdfString};
use crate::warn::WarningSink;

/// How a save lays out the text of its objects
/// ([`WriteOptions::syntax`](super::WriteOptions::syntax)). Each way reads back
/// as the same objects, and a string is spelled as it came in all of them, in
/// hexadecimal digits or between parentheses.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, DocumentEditor, ObjectSyntax, WriteOptions,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let written = |syntax| -> Result<String, Box<dyn std::error::Error>> {
///     let saved = editor.save(&WriteOptions { syntax, ..WriteOptions::default() });
///     Ok(String::from_utf8_lossy(&saved).into_owned())
/// };
/// assert!(written(ObjectSyntax::Plain)?.contains("<</Type /Catalog/Pages 2 0 R>>"));
/// assert!(written(ObjectSyntax::Compact)?.contains("<</Type/Catalog/Pages 2 0 R>>"));
/// let pretty = written(ObjectSyntax::Pretty)?;
/// assert!(pretty.lines().any(|line| line.trim() == "/Type /Catalog"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ObjectSyntax {
    /// An object on one line, a space before the value of each key and between
    /// the items of an array.
    #[default]
    Plain,
    /// For people to read: each entry of a dictionary on a line of its own,
    /// indented by how deep it is, and an array over as many lines as it
    /// fills.
    Pretty,
    /// In as few bytes as tell each token from the next (7.2.3), a real below
    /// one without the zero before its point (7.3.3).
    Compact,
    /// For tools that read a file line by line, and for people who edit one: an
    /// object on one line from its number to its `endobj`, whatever is in it, with
    /// a space before each entry of a dictionary. A stream has two, its data between
    /// them: the first ends in `stream`, and the second is `endstream endobj`.
    ///
    /// Nothing is lost in it. A string between parentheses has only printable
    /// characters, and every other as an escape (7.3.4.2); and a real reads back as
    /// a real and as the very one, with a point where it is a whole number and with
    /// as many digits as it takes, where the others round it to fifteen.
    Line,
}

/// How a write spells its objects.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Spelling {
    /// What it puts between their tokens.
    pub(crate) syntax: ObjectSyntax,
    /// Whether a string that is not text ([`is_text`]) is spelled in
    /// hexadecimal digits however it came, so that every byte of an object is
    /// ASCII's: the rest of what an object is spelled with is ASCII always.
    pub(crate) ascii: bool,
    /// Whether `endstream` follows the data of a stream on its last line
    /// ([`WriteOptions::newline_before_endstream`](super::WriteOptions::newline_before_endstream)).
    pub(crate) runs_on: bool,
    /// Whether a comment after each object says what it was in the file it is from
    /// ([`WriteOptions::original_numbers`](super::WriteOptions::original_numbers)).
    pub(crate) says_what_was: bool,
}

impl Spelling {
    /// That of a write by `options`, but for whether it is to be text, which is not
    /// theirs alone to say ([`super::Making::armours`]).
    pub(crate) fn of(options: &super::WriteOptions) -> Spelling {
        Spelling {
            syntax: options.syntax,
            ascii: false,
            runs_on: !options.newline_before_endstream,
            says_what_was: options.original_numbers,
        }
    }
}

/// What a write spells objects with: the table their names are from, and how.
#[derive(Clone, Copy)]
pub(crate) struct Speller<'a> {
    pub(crate) names: &'a NameTable,
    pub(crate) spelling: Spelling,
    /// The dictionaries that are spelled as they were, by number.
    pub(crate) stated: Option<&'a StatedObjects>,
    /// What knows the generation each object is at in the file, and what it was in the one
    /// it is from. A reference is spelled as it is where nothing does.
    pub(crate) lookup: Option<&'a dyn Lookup>,
}

impl<'a> Speller<'a> {
    /// The spelling [`write_object`] gives an object.
    pub(crate) fn plain(names: &'a NameTable) -> Speller<'a> {
        Speller {
            names,
            spelling: Spelling::default(),
            stated: None,
            lookup: None,
        }
    }

    /// The generation that a reference `r` states in the file.
    pub(crate) fn generation(self, r: ObjRef) -> u16 {
        self.lookup.map_or(r.gen, |lookup| lookup.generation(r))
    }

    /// The reference that object `num` of the file is written under.
    pub(crate) fn at(self, num: u32) -> ObjRef {
        ObjRef::new(num, self.generation(ObjRef::new(num, 0)))
    }

    /// Begins object `num` of the file, at generation `gen` (7.3.10). Its value is what is
    /// written next.
    pub(crate) fn begin(self, out: &mut Vec<u8>, num: u32, gen: u16) {
        out.extend_from_slice(format!("{num} {gen} obj").as_bytes());
        self.set_off(out);
    }

    /// Writes the data of a stream after its dictionary (7.3.8.1).
    pub(crate) fn data(self, out: &mut Vec<u8>, data: &[u8]) {
        self.set_off(out);
        out.extend_from_slice(b"stream\n");
        out.extend_from_slice(data);
        if !self.spelling.runs_on {
            out.push(b'\n');
        }
        out.extend_from_slice(b"endstream");
    }

    /// Ends object `num`, whose value is what was written last, and says after it what it
    /// was in the file it is from, where the write is to and there is one.
    pub(crate) fn end(self, out: &mut Vec<u8>, num: u32) {
        self.set_off(out);
        out.extend_from_slice(b"endobj");
        let originals = self.lookup.filter(|_| self.spelling.says_what_was);
        if let Some(was) = originals.and_then(|originals| originals.original(num)) {
            out.extend_from_slice(format!(" % was {} {}", was.num, was.gen).as_bytes());
        }
        out.push(b'\n');
    }

    /// Sets the value of an object off from the words it is framed by.
    fn set_off(self, out: &mut Vec<u8>) {
        out.push(match self.spelling.syntax {
            ObjectSyntax::Line => b' ',
            _ => b'\n',
        });
    }

    /// Writes one object.
    pub(crate) fn object(self, out: &mut Vec<u8>, object: &Object) {
        self.object_at(out, object, 0);
    }

    /// Writes object `num`, or the dictionary of stream `num`: in the text it
    /// came with, where the write is to and that says `object` to the letter,
    /// and spelled as the rest are where not.
    pub(crate) fn numbered(self, out: &mut Vec<u8>, num: u32, object: &Object) {
        match self.stated.and_then(|stated| stated.get(&num)) {
            Some(stated) if stated.object == *object && self.refers_so(object, 0) => {
                out.extend_from_slice(&stated.text);
            }
            _ => self.object(out, object),
        }
    }

    /// Whether every reference in `object`, which is `depth` deep, states the generation
    /// that it has to in the file.
    fn refers_so(self, object: &Object, depth: u32) -> bool {
        if depth > crate::limits::MAX_NEST_DEPTH {
            return false;
        }
        let so = |object: &Object| self.refers_so(object, depth + 1);
        let of_dict = |dict: &Dict| dict.iter().all(|(_, value)| so(value));
        match object {
            Object::Ref(r) => self.generation(*r) == r.gen,
            Object::Array(items) => items.iter().all(so),
            Object::Dict(dict) => of_dict(dict),
            Object::Stream(stream) => of_dict(&stream.dict),
            _ => true,
        }
    }

    /// Writes one dictionary.
    pub(crate) fn dict(self, out: &mut Vec<u8>, dict: &Dict) {
        self.dict_at(out, dict, 0);
    }

    /// Writes one dictionary, the entries of `dict` and then `spelled`, each a
    /// key with a value that is text already: one of so many bytes whatever it
    /// comes to say, which is put in its place when that is known.
    pub(crate) fn dict_with(self, out: &mut Vec<u8>, dict: &Dict, spelled: &[(&[u8], Vec<u8>)]) {
        out.extend_from_slice(b"<<");
        self.entries_at(out, dict, 0);
        for (key, value) in spelled {
            match self.spelling.syntax {
                ObjectSyntax::Plain | ObjectSyntax::Line => out.push(b' '),
                ObjectSyntax::Pretty => new_line(out, 1),
                ObjectSyntax::Compact => {}
            }
            write_name(out, key);
            self.value_at(out, |out| out.extend_from_slice(value));
        }
        match self.spelling.syntax {
            ObjectSyntax::Plain | ObjectSyntax::Line => out.push(b' '),
            ObjectSyntax::Pretty => new_line(out, 0),
            ObjectSyntax::Compact => {}
        }
        out.extend_from_slice(b">>");
    }

    /// Writes object `num` after those that `out` holds, which are read by
    /// where they begin and end with nothing said between them (7.5.7), and
    /// answers where this one does.
    pub(crate) fn next(self, out: &mut Vec<u8>, num: u32, object: &Object) -> usize {
        let at = out.len();
        self.numbered(out, num, object);
        match self.spelling.syntax {
            ObjectSyntax::Plain => out.push(b' '),
            ObjectSyntax::Pretty | ObjectSyntax::Line => out.push(b'\n'),
            ObjectSyntax::Compact => return at + usize::from(set_apart(out, at)),
        }
        at
    }

    /// How many bytes less than in [`ObjectSyntax::Plain`] what `write` writes
    /// takes in this syntax, where it is the one that takes no more.
    pub(crate) fn spared(self, write: impl Fn(Speller<'a>, &mut Vec<u8>)) -> usize {
        if self.spelling.syntax != ObjectSyntax::Compact {
            return 0;
        }
        let [plainly, ours] = [ObjectSyntax::Plain, self.spelling.syntax].map(|syntax| {
            let mut out = Vec::new();
            write(self.with_syntax(syntax), &mut out);
            out.len()
        });
        plainly.saturating_sub(ours)
    }

    /// The same, in `syntax`.
    pub(crate) fn with_syntax(self, syntax: ObjectSyntax) -> Speller<'a> {
        Speller {
            spelling: Spelling {
                syntax,
                ..self.spelling
            },
            ..self
        }
    }
}

/// How many characters a line of [`ObjectSyntax::Pretty`] is filled to with the
/// items of an array.
const LINE_WIDTH: usize = 78;

/// How many levels deep a line is indented, by two spaces each. What is deeper
/// is indented no further, so that a file of nothing but depth is not made many
/// times its size.
const MAX_INDENTED: u32 = 16;

/// Ends the line, and indents the next for what is `depth` deep.
fn new_line(out: &mut Vec<u8>, depth: u32) {
    out.push(b'\n');
    for _ in 0..depth.min(MAX_INDENTED) {
        out.extend_from_slice(b"  ");
    }
}

/// Whether the last line of `out` is past [`LINE_WIDTH`].
fn is_full(out: &[u8]) -> bool {
    let width = LINE_WIDTH + 1;
    out.len() >= width && !out.iter().rev().take(width).any(|byte| *byte == b'\n')
}

/// Puts a space before what `out` has from `at` on, where it would read as one
/// token with what is before it, neither being delimited there (7.2.3); and
/// answers whether it did.
fn set_apart(out: &mut Vec<u8>, at: usize) -> bool {
    let before = at.checked_sub(1).and_then(|at| out.get(at));
    // A name's own delimiter is no end of it: one of no characters ends there.
    let is_ended = matches!(before, None | Some(b'(' | b')' | b'<' | b'>' | b'[' | b']'));
    let is_begun = matches!(out.get(at), None | Some(b'(' | b'<' | b'[' | b'/'));
    let runs_on = !is_ended && !is_begun;
    if runs_on {
        out.insert(at, b' ');
    }
    runs_on
}

/// Whether `bytes` are ASCII text: printable characters, spaces, tabs and the
/// ends of lines, which are all that a channel for text passes on as they are.
pub(crate) fn is_text(bytes: &[u8]) -> bool {
    bytes
        .iter()
        .all(|byte| matches!(byte, b'\t' | b'\n' | b'\r' | b' '..=b'~'))
}

/// Writes a string as it was spelled: hex digits between angle brackets for
/// one that was hex (7.3.4.3), and a literal one ([`write_literal`])
/// otherwise.
pub fn write_string(out: &mut Vec<u8>, s: &PdfString) {
    if s.hex {
        write_hex(out, &s.bytes);
        return;
    }
    write_literal(out, &s.bytes);
}

/// Writes `bytes` as a hexadecimal string (7.3.4.3).
fn write_hex(out: &mut Vec<u8>, bytes: &[u8]) {
    out.push(b'<');
    for byte in bytes {
        out.extend_from_slice(format!("{byte:02X}").as_bytes());
    }
    out.push(b'>');
}

/// Escapes and writes a literal string (7.3.4.2): `bytes` between
/// parentheses, so that a reader takes back exactly `bytes`.
///
/// Public, as [`write_name`] is, for the one other writer of PDF tokens this
/// engine has: the content streams' (`tinker_pdf_content::emit`), whose
/// strings are escaped by this rule and not by a copy of it.
pub fn write_literal(out: &mut Vec<u8>, bytes: &[u8]) {
    out.push(b'(');
    for &byte in bytes {
        match byte {
            // Only these three need escaping in a literal string; escaping
            // more is legal but makes files bigger and diffs noisier.
            b'(' | b')' | b'\\' => {
                out.push(b'\\');
                out.push(byte);
            }
            // 7.3.4.2: a carriage return left as it is reads as a line feed.
            b'\r' => out.extend_from_slice(b"\\r"),
            _ => out.push(byte),
        }
    }
    out.push(b')');
}

/// Writes a literal string as [`write_literal`] does, of printable characters alone: any
/// other byte by its escape in Table 3, or by its code in three octal digits.
fn write_escaped(out: &mut Vec<u8>, bytes: &[u8]) {
    out.push(b'(');
    for &byte in bytes {
        let escape = match byte {
            b'(' | b')' | b'\\' => byte,
            b'\n' => b'n',
            b'\r' => b'r',
            b'\t' => b't',
            0x08 => b'b',
            0x0C => b'f',
            b' '..=b'~' => {
                out.push(byte);
                continue;
            }
            _ => {
                out.extend_from_slice(format!("\\{byte:03o}").as_bytes());
                continue;
            }
        };
        out.extend_from_slice(&[b'\\', escape]);
    }
    out.push(b')');
}

/// Writes a name, escaping what 7.3.5 requires, so that a reader takes back
/// exactly `bytes`.
pub fn write_name(out: &mut Vec<u8>, bytes: &[u8]) {
    out.push(b'/');
    for &byte in bytes {
        // Delimiters, whitespace, '#' itself and anything outside the
        // printable range must be written as #xx.
        let needs_escape = byte <= b' '
            || byte >= 0x7F
            || matches!(
                byte,
                b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%' | b'#'
            );
        if needs_escape {
            out.extend_from_slice(format!("#{byte:02X}").as_bytes());
        } else {
            out.push(byte);
        }
    }
}

/// Formats a real number without an exponent, which PDF does not allow: to six
/// decimals, or to fifteen significant digits where those are more.
///
/// Fifteen are the digits a double keeps of every decimal, so a real a file
/// states in as many — a `/FontMatrix` of `0.00048828125`, a latitude to the
/// millimetre — is written as the file states it and reads back as the same
/// real, and one stated in more is rounded there. A number this engine works
/// out has digits nobody stated: it is taken to six decimals before it reaches
/// the writer ([`round_reals`]).
pub(crate) fn write_real(out: &mut Vec<u8>, value: f64) {
    if !value.is_finite() {
        out.extend_from_slice(b"0");
        return;
    }
    if value == value.trunc() && value.abs() < 1e15 {
        out.extend_from_slice(format!("{}", value as i64).as_bytes());
        return;
    }
    // Trailing zeros are trimmed so the output stays compact.
    let text = format!("{value:.*}", decimals_of(value));
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    out.extend_from_slice(if trimmed.is_empty() { "0" } else { trimmed }.as_bytes());
    // 7.3.3: digits with no decimal point are an integer, and one past what an
    // integer holds is a token a reader clamps. Such a value keeps its point,
    // which still makes it a real ("4." is one).
    if value.abs() >= INTEGER_TOKEN_LIMIT && !trimmed.contains('.') {
        out.push(b'.');
    }
}

/// Writes `value` so that a reader takes back that real and no other, and as a real:
/// with a point whether it is whole or not, and in as many digits as it takes, where
/// [`write_real`] stops at fifteen. One that is not finite is zero, as it is there.
///
/// The fewest digits that tell a double from every other are most often it. But this
/// engine reads nineteen digits of a decimal at most and may round what they say more than
/// once, so a double that a file states in seventeen digits or more may be read of other
/// ones than those: they are looked for by reading them ([`read_as`]). There are some for
/// every real that a file can state. A caller may put one that there are none for, and has
/// the nearest that there are.
fn write_exact_real(out: &mut Vec<u8>, value: f64) {
    let value = if value.is_finite() { value } else { 0.0 };
    if value.is_sign_negative() {
        out.push(b'-');
    }
    let magnitude = value.abs();
    let mut fewest = format!("{magnitude}");
    if !fewest.contains('.') {
        fewest.push_str(".0");
    }
    let is_read = read_real(&fewest).to_bits() == magnitude.to_bits();
    let looked_for = (!is_read).then(|| read_as(magnitude)).flatten();
    out.extend_from_slice(looked_for.unwrap_or(fewest).as_bytes());
}

/// The real that `text`, a number with a point, is read as.
fn read_real(text: &str) -> f64 {
    let mut lexer = Lexer::new(text.as_bytes());
    match lexer.next_token(&mut WarningSink::new()).kind {
        TokenKind::Real(value) => value,
        _ => f64::NAN,
    }
}

/// How many digits of a decimal the reader takes.
const DIGITS_READ: usize = 19;

/// The shortest decimal that is read as `value`, which is above zero, where there is one.
///
/// Of a decimal's digits and its power of ten the reader makes a real in steps that round,
/// each of which leaves the greater the greater: so of all the decimals of so many digits and
/// one power the least that is read as `value` or more is found by halves, close to the one
/// that is nearest to it.
fn read_as(value: f64) -> Option<String> {
    (1..=DIGITS_READ).find_map(|digits| {
        let nearest = format!("{value:.*e}", digits - 1);
        let (stated, power) = nearest.split_once('e')?;
        let stated: u64 = stated.replace('.', "").parse().ok()?;
        let after = i32::try_from(digits - 1).ok()?;
        let power = power.parse::<i32>().ok()?.checked_sub(after)?;

        // A few of the last places that a double has, which are of sixteen digits or
        // seventeen.
        let places = digits.saturating_sub(16);
        let close = 4 * 10u64.pow(u32::try_from(places).ok()?);
        let mut least = stated.saturating_sub(close);
        let mut most = stated.saturating_add(close);
        while least < most {
            let middle = least + (most - least) / 2;
            match read_real(&decimal(middle, power)) < value {
                true => least = middle + 1,
                false => most = middle,
            }
        }
        let found = decimal(least, power);
        (read_real(&found) == value).then_some(found)
    })
}

/// `digits` times ten to the `power`, written out with a point (7.3.3).
fn decimal(digits: u64, power: i32) -> String {
    let digits = digits.to_string();
    let moved = usize::try_from(power.unsigned_abs()).unwrap_or(0);
    if power >= 0 {
        return format!("{digits}{}.", "0".repeat(moved));
    }
    match digits.split_at_checked(digits.len().wrapping_sub(moved)) {
        Some((whole, rest)) if !whole.is_empty() => format!("{whole}.{rest}"),
        _ => format!("0.{}{digits}", "0".repeat(moved - digits.len())),
    }
}

/// 2^63: the first magnitude whose digits an `i64` cannot hold, which is
/// where an integer token stops reading back as the value written.
const INTEGER_TOKEN_LIMIT: f64 = 9_223_372_036_854_775_808.0;

/// The decimals this engine gives a number of its own: a millionth of a unit
/// of user space, well inside what any page shows.
const OWN_DECIMALS: usize = 6;

/// The significant digits every decimal keeps through a double.
const SIGNIFICANT_DIGITS: usize = 15;

/// The zeros after the point past which a real is no longer told from zero:
/// Annex C's smallest real, `1.175 × 10^-38`, has 37 of them.
const MAX_LEADING_ZEROS: usize = 37;

/// How many decimals [`write_real`] writes `value` to, before it trims them.
fn decimals_of(value: f64) -> usize {
    let magnitude = value.abs();
    let mut power = 1.0;
    if magnitude >= 1.0 {
        let mut digits = 0;
        while digits < SIGNIFICANT_DIGITS && magnitude >= power {
            digits += 1;
            power *= 10.0;
        }
        return (SIGNIFICANT_DIGITS - digits).max(OWN_DECIMALS);
    }
    let mut zeros = 0;
    while zeros < MAX_LEADING_ZEROS && magnitude < 1.0 / (power * 10.0) {
        zeros += 1;
        power *= 10.0;
    }
    SIGNIFICANT_DIGITS + zeros
}

/// The number this engine writes for a `value` of its own working out:
/// `value` to six decimal places, or 0 where it is not finite.
///
/// For a caller that must hold a value to a rule **as the file will state
/// it** — a white point's `X` of a ten-millionth is positive, and is written
/// as `0`, which Table 63 forbids.
pub(crate) fn written_real(value: f64) -> f64 {
    if !value.is_finite() {
        return 0.0;
    }
    format!("{value:.*}", OWN_DECIMALS).parse().unwrap_or(0.0)
}

/// Writes a `value` of this engine's own working out, to the six decimals it
/// gives such a one ([`written_real`]).
pub(crate) fn write_own_real(out: &mut Vec<u8>, value: f64) {
    write_real(out, written_real(value));
}

/// The matrix this engine writes for one of its own working out: how far it
/// moves what it takes to six decimals ([`written_real`]), and its other four
/// numbers, which are ratios, to six significant digits of the largest where
/// that is more. A unit of a page's space may be thousands of points
/// (`/UserUnit`), and a point is a small part of one then.
pub(crate) fn written_matrix(matrix: [f64; 6]) -> [f64; 6] {
    let [a, b, c, d, e, f] = matrix;
    let largest = [a, b, c, d].into_iter().map(f64::abs).fold(0.0, f64::max);
    let digits = decimals_of(largest).saturating_sub(SIGNIFICANT_DIGITS);
    let ratio = |value: f64| {
        if !value.is_finite() {
            return 0.0;
        }
        let digits = OWN_DECIMALS + digits;
        format!("{value:.digits$}").parse().unwrap_or(0.0)
    };
    let [a, b, c, d] = [a, b, c, d].map(ratio);
    [a, b, c, d, written_real(e), written_real(f)]
}

/// Whether six decimals state `value`, so that rounding it changes nothing.
///
/// A whole number of millionths below 2^53 divides by a million to the double
/// nearest its decimal, which is the double that decimal reads as.
fn is_short(value: f64) -> bool {
    value == value.trunc() || (value.abs() < 1e9 && (value * 1e6).round() / 1e6 == value)
}

/// Every real of `object` six decimals do not state, by its bits, added to
/// `found`: the numbers a file or a caller stated more closely than this
/// engine states its own, which [`round_reals`] leaves.
pub(crate) fn long_reals(object: &Object, found: &mut Vec<u64>) {
    fn walk(object: &Object, found: &mut Vec<u64>, depth: u32) {
        if depth > crate::limits::MAX_NEST_DEPTH {
            return;
        }
        match object {
            Object::Real(value) if !is_short(*value) => found.push(value.to_bits()),
            Object::Array(items) => items.iter().for_each(|item| walk(item, found, depth + 1)),
            Object::Dict(dict) => dict
                .iter()
                .for_each(|(_, value)| walk(value, found, depth + 1)),
            Object::Stream(stream) => stream
                .dict
                .iter()
                .for_each(|(_, value)| walk(value, found, depth + 1)),
            _ => {}
        }
    }
    walk(object, found, 0);
}

/// Takes every real of `object` to the six decimals this engine states its
/// own numbers to ([`written_real`]), but those among `stated`, which is
/// sorted: numbers a file or a caller stated.
///
/// Where a number was worked out, its fifteen digits are the arithmetic's
/// rather than anybody's: `/Rect` `72.1 + 0.2` would read `72.3000000000000`
/// and a third `0.333333333333333`.
pub(crate) fn round_reals(object: &mut Object, stated: &[u64]) {
    fn walk(object: &mut Object, stated: &[u64], depth: u32) {
        // Past this the writer writes `null`.
        if depth > crate::limits::MAX_NEST_DEPTH {
            return;
        }
        match object {
            Object::Real(value) => {
                if !is_short(*value) && stated.binary_search(&value.to_bits()).is_err() {
                    *value = written_real(*value);
                }
            }
            Object::Array(items) => items
                .iter_mut()
                .for_each(|item| walk(item, stated, depth + 1)),
            Object::Dict(dict) => dict
                .values_mut()
                .for_each(|value| walk(value, stated, depth + 1)),
            Object::Stream(stream) => stream
                .dict
                .values_mut()
                .for_each(|value| walk(value, stated, depth + 1)),
            _ => {}
        }
    }
    walk(object, stated, 0);
}

/// Writes one object.
pub fn write_object(out: &mut Vec<u8>, object: &Object, names: &NameTable) {
    Speller::plain(names).object(out, object);
}

/// Writes one object on a line and in ASCII, with nothing of it lost ([`ObjectSyntax::Line`]):
/// a string that is no text is written by its digits.
///
/// Plumbing, for what shows an object to a person.
#[doc(hidden)]
pub fn write_object_line(out: &mut Vec<u8>, object: &Object, names: &NameTable) {
    let mut speller = Speller::plain(names).with_syntax(ObjectSyntax::Line);
    speller.spelling.ascii = true;
    speller.object(out, object);
}

impl Speller<'_> {
    fn object_at(self, out: &mut Vec<u8>, object: &Object, depth: u32) {
        if depth > crate::limits::MAX_NEST_DEPTH {
            out.extend_from_slice(b"null");
            return;
        }

        match object {
            Object::Null => out.extend_from_slice(b"null"),
            Object::Bool(true) => out.extend_from_slice(b"true"),
            Object::Bool(false) => out.extend_from_slice(b"false"),
            Object::Int(v) => out.extend_from_slice(v.to_string().as_bytes()),
            Object::Real(v) => self.real(out, *v),
            Object::String(s) if self.spelling.ascii && !is_text(&s.bytes) => {
                write_hex(out, &s.bytes);
            }
            Object::String(s) if self.spelling.syntax == ObjectSyntax::Line && !s.hex => {
                write_escaped(out, &s.bytes);
            }
            Object::String(s) => write_string(out, s),
            Object::Name(n) => self.name(out, *n),
            Object::Ref(r) => {
                let gen = self.generation(*r);
                out.extend_from_slice(format!("{} {gen} R", r.num).as_bytes());
            }
            Object::Array(items) => {
                out.push(b'[');
                self.items_at(out, items, depth);
                out.push(b']');
            }
            Object::Dict(dict) => self.dict_at(out, dict, depth),
            // A parsed stream refers to bytes in the document it came from, so
            // it cannot be written from the object alone. Emitting one needs
            // its data, which is what `Written::Stream` carries; here only the
            // dictionary is available and only that is written.
            Object::Stream(stream) => self.dict_at(out, &stream.dict, depth),
        }
    }

    /// The items of an array that is `depth` deep.
    fn items_at(self, out: &mut Vec<u8>, items: &[Object], depth: u32) {
        let syntax = self.spelling.syntax;
        // Where one of them takes several lines, each has its own.
        let in_lines = syntax == ObjectSyntax::Pretty && items.iter().any(takes_lines);
        for (i, item) in items.iter().enumerate() {
            let at = out.len();
            match syntax {
                _ if in_lines => new_line(out, depth + 1),
                _ if i == 0 => {}
                ObjectSyntax::Pretty if is_full(out) => new_line(out, depth + 1),
                ObjectSyntax::Plain | ObjectSyntax::Pretty | ObjectSyntax::Line => out.push(b' '),
                ObjectSyntax::Compact => {}
            }
            self.object_at(out, item, depth + 1);
            // An item the line has no room for goes on the next, but for an
            // array, which breaks between its own.
            let is_whole = !matches!(item, Object::Array(_)) && out.get(at) == Some(&b' ');
            match syntax {
                ObjectSyntax::Pretty if is_whole && is_full(out) => {
                    let mut broken = Vec::new();
                    new_line(&mut broken, depth + 1);
                    out.splice(at..=at, broken);
                }
                ObjectSyntax::Compact if i > 0 => {
                    set_apart(out, at);
                }
                _ => {}
            }
        }
        if in_lines {
            new_line(out, depth);
        }
    }

    fn dict_at(self, out: &mut Vec<u8>, dict: &Dict, depth: u32) {
        out.extend_from_slice(b"<<");
        self.entries_at(out, dict, depth);
        match self.spelling.syntax {
            _ if dict.is_empty() => {}
            ObjectSyntax::Pretty => new_line(out, depth),
            ObjectSyntax::Line => out.push(b' '),
            ObjectSyntax::Plain | ObjectSyntax::Compact => {}
        }
        out.extend_from_slice(b">>");
    }

    /// The entries of a dictionary that is `depth` deep.
    fn entries_at(self, out: &mut Vec<u8>, dict: &Dict, depth: u32) {
        for (key, value) in dict.iter() {
            match self.spelling.syntax {
                ObjectSyntax::Pretty => new_line(out, depth + 1),
                ObjectSyntax::Line => out.push(b' '),
                ObjectSyntax::Plain | ObjectSyntax::Compact => {}
            }
            self.name(out, *key);
            self.value_at(out, |out| self.object_at(out, value, depth + 1));
        }
    }

    /// What `write` writes as the value of the key before it.
    fn value_at(self, out: &mut Vec<u8>, write: impl FnOnce(&mut Vec<u8>)) {
        if self.spelling.syntax == ObjectSyntax::Compact {
            let at = out.len();
            write(out);
            set_apart(out, at);
        } else {
            out.push(b' ');
            write(out);
        }
    }

    fn real(self, out: &mut Vec<u8>, value: f64) {
        if self.spelling.syntax == ObjectSyntax::Line {
            return write_exact_real(out, value);
        }
        let at = out.len();
        write_real(out, value);
        if self.spelling.syntax == ObjectSyntax::Compact {
            let digits = at + usize::from(out.get(at) == Some(&b'-'));
            if out
                .get(digits..)
                .is_some_and(|digits| digits.starts_with(b"0."))
            {
                out.remove(digits);
            }
        }
    }

    fn name(self, out: &mut Vec<u8>, name: Name) {
        write_name(out, &self.names.bytes(name).unwrap_or_default());
    }
}

/// Whether [`ObjectSyntax::Pretty`] writes `object` over several lines whatever
/// its length: a dictionary with something in it.
fn takes_lines(object: &Object) -> bool {
    matches!(object, Object::Dict(dict) if !dict.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::ObjRef;

    fn names() -> NameTable {
        NameTable::new()
    }

    /// The object `text` spells, with nothing to repair in it.
    fn parsed(text: &[u8], names: &NameTable) -> Object {
        let mut sink = crate::warn::WarningSink::new();
        let parsed = crate::parse::parse_object_at(text, 0, names, &mut sink);
        let text = String::from_utf8_lossy(text);
        assert!(sink.take().is_empty(), "{text} needed a repair");
        parsed.object
    }

    /// `object` as `syntax` has it.
    fn spelled(object: &Object, syntax: ObjectSyntax, names: &NameTable) -> Vec<u8> {
        let mut out = Vec::new();
        let speller = Speller::plain(names).with_syntax(syntax);
        speller.object(&mut out, object);
        out
    }

    /// The line of an object that a person is shown is in ASCII, and nothing of it is lost: a
    /// string that is no text is in its digits, and a real is told from a whole number.
    #[test]
    fn a_line_to_be_shown_is_in_ascii() {
        let names = names();
        let text = b"<</Caf\xC3\xA9[(\\377a)<FE>(a\\)b)1.0 .1 1 12 0 R true null]>>";
        let object = parsed(text, &names);
        let mut out = Vec::new();
        write_object_line(&mut out, &object, &names);
        assert_eq!(
            String::from_utf8_lossy(&out),
            "<< /Caf#C3#A9 [<FF61> <FE> (a\\)b) 1.0 0.1 1 12 0 R true null] >>"
        );
        let again = parsed(&out, &names);
        let bytes = |object: &Object| -> Vec<Vec<u8>> {
            let (_, list) = object
                .as_dict()
                .and_then(|dict| dict.iter().next())
                .unwrap();
            let strings = list.as_array().unwrap_or_default().iter();
            let strings = strings.filter_map(Object::as_string);
            strings.map(|string| string.bytes.clone()).collect()
        };
        assert_eq!(bytes(&again), bytes(&object));
    }

    /// The four of them.
    const EVERY: [ObjectSyntax; 4] = [
        ObjectSyntax::Plain,
        ObjectSyntax::Pretty,
        ObjectSyntax::Compact,
        ObjectSyntax::Line,
    ];

    #[test]
    fn each_syntax_lays_an_object_out_its_own_way() {
        let names = names();
        let given = "<</Type/Page/Parent 2 0 R/MediaBox[0 0 595.5 -0.5]/Resources\
                     <</Font<</F1 5 0 R>>/ExtGState<<>>>>/Contents[6 0 R 7 0 R]/Tabs/S\
                     /AA[<</S/JavaScript/JS(1)>>null]/Hidden true/ID[<AB><CD>(e)]>>";
        let object = parsed(given.as_bytes(), &names);
        let text = |syntax| String::from_utf8(spelled(&object, syntax, &names)).expect("ASCII");
        assert_eq!(
            text(ObjectSyntax::Plain),
            "<</Type /Page/Parent 2 0 R/MediaBox [0 0 595.5 -0.5]/Resources \
             <</Font <</F1 5 0 R>>/ExtGState <<>>>>/Contents [6 0 R 7 0 R]/Tabs /S\
             /AA [<</S /JavaScript/JS (1)>> null]/Hidden true/ID [<AB> <CD> (e)]>>"
        );
        assert_eq!(
            text(ObjectSyntax::Compact),
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 595.5 -.5]/Resources\
             <</Font<</F1 5 0 R>>/ExtGState<<>>>>/Contents[6 0 R 7 0 R]/Tabs/S\
             /AA[<</S/JavaScript/JS(1)>>null]/Hidden true/ID[<AB><CD>(e)]>>"
        );
        assert_eq!(
            text(ObjectSyntax::Line),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595.5 -0.5] /Resources \
             << /Font << /F1 5 0 R >> /ExtGState <<>> >> /Contents [6 0 R 7 0 R] /Tabs /S \
             /AA [<< /S /JavaScript /JS (1) >> null] /Hidden true /ID [<AB> <CD> (e)] >>"
        );
        let pretty = "\
<<
  /Type /Page
  /Parent 2 0 R
  /MediaBox [0 0 595.5 -0.5]
  /Resources <<
    /Font <<
      /F1 5 0 R
    >>
    /ExtGState <<>>
  >>
  /Contents [6 0 R 7 0 R]
  /Tabs /S
  /AA [
    <<
      /S /JavaScript
      /JS (1)
    >>
    null
  ]
  /Hidden true
  /ID [<AB> <CD> (e)]
>>";
        assert_eq!(text(ObjectSyntax::Pretty), pretty);
    }

    /// A real has a point and no more digits than say it, but the compact one
    /// has none before the point either; a whole one has no point in any but
    /// the one that has every object read back as it was.
    #[test]
    fn a_compact_real_has_no_digit_that_says_nothing() {
        let names = names();
        for (real, plain, compact, line) in [
            (0.5, "0.5", ".5", "0.5"),
            (-0.25, "-0.25", "-.25", "-0.25"),
            (10.5, "10.5", "10.5", "10.5"),
            (0.0, "0", "0", "0.0"),
            (-3.0, "-3", "-3", "-3.0"),
            (100.0, "100", "100", "100.0"),
        ] {
            let text = EVERY.map(|syntax| spelled(&Object::Real(real), syntax, &names));
            assert_eq!(
                text,
                [plain, plain, compact, line].map(|text| text.as_bytes().to_vec())
            );
        }
    }

    /// **A real on a line of its own reads back as itself, to the last bit**, and as a real:
    /// each that a file can state, of as many digits as the reader takes and however small
    /// or large; one that is nothing keeps its sign.
    #[test]
    fn a_line_has_every_digit_of_a_real() {
        let names = names();
        let read = |text: &str| match parsed(text.as_bytes(), &names) {
            Object::Real(value) => value,
            other => panic!("{text} is {other:?}"),
        };
        let line = |value: f64| {
            let text = spelled(&Object::Real(value), ObjectSyntax::Line, &names);
            String::from_utf8(text).expect("ASCII")
        };
        let mut stated: Vec<String> = [
            "5.",
            "-0.0",
            "595.2755905511811",
            "0.3333333333333333",
            // Of digits that are read as another real than they are nearest to.
            "90271859097.674279",
            "7800309926355649.",
            "249912535893323.7811",
            "9283.8270114338177",
            "0.000000000000000000001234",
            "1234567890123456789012.5",
        ]
        .map(str::to_string)
        .to_vec();
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = |below: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % below
        };
        for _ in 0..20_000 {
            let most = 10u64.pow(1 + next(19) as u32);
            let digits = next(most).to_string();
            let zeros = "0".repeat(next(40) as usize);
            let at = next(digits.len() as u64 + 1) as usize;
            stated.push(match (at, next(4)) {
                (0, _) => format!("0.{zeros}{digits}"),
                (_, 0) => format!("-{digits}{zeros}."),
                _ => format!("{}.{}", &digits[..at], &digits[at..]),
            });
        }
        for stated in stated {
            let value = read(&stated);
            let written = line(value);
            assert_eq!(
                read(&written).to_bits(),
                value.to_bits(),
                "{stated} as {written}"
            );
        }
        // The digits are no more than it takes, and what is no number of a file's is none.
        assert_eq!(line(0.1), "0.1");
        assert_eq!(line(1.0 / 3.0), "0.3333333333333333");
        assert_eq!(line(1e20), "100000000000000000000.0");
        assert_eq!(line(f64::NAN), "0.0");
        assert_eq!(line(f64::NEG_INFINITY), "0.0");
        assert_eq!(read(&line(f64::MAX)), f64::MAX);
    }

    /// **A string on a line of its own is of printable characters**, whatever its bytes are,
    /// and reads back as those.
    #[test]
    fn a_line_has_no_byte_that_is_not_printed() {
        let names = names();
        let line = |bytes: &[u8]| {
            let string = Object::String(PdfString::literal(bytes.to_vec()));
            let text = spelled(&string, ObjectSyntax::Line, &names);
            assert!(text.iter().all(|byte| matches!(byte, b' '..=b'~')));
            assert_eq!(parsed(&text, &names), string);
            String::from_utf8(text).expect("ASCII")
        };
        let every: Vec<u8> = (0..=255).collect();
        line(&every);
        let backwards: Vec<u8> = every.into_iter().rev().collect();
        line(&backwards);
        // A code has three digits, so that one after it is none of its own.
        assert_eq!(line(b"\x0012\xFF7\x08"), r"(\00012\3777\b)");
        assert_eq!(line(b"a\r\nb\nc\td\x0C"), r"(a\r\nb\nc\td\f)");
        assert_eq!(line(b"endobj % (was) \\"), r"(endobj % \(was\) \\)");
        // One in hexadecimal digits stays so.
        let hex = Object::String(PdfString::hex(b"\n".to_vec()));
        assert_eq!(spelled(&hex, ObjectSyntax::Line, &names), b"<0A>");
    }

    /// **Whatever stands beside whatever, each syntax reads back as the object
    /// it spells**, and a space the compact one has is one it needs: without it
    /// two tokens are another object.
    #[test]
    fn every_syntax_reads_back_as_the_object_it_spells() {
        let names = names();
        let items = [
            "1",
            "-1",
            ".5",
            "-.002",
            "10.5",
            "true",
            "null",
            "/Name",
            "/",
            "/#20",
            "(a)",
            "()",
            "<00>",
            "<>",
            "3 0 R",
            "[]",
            "[1]",
            "[/A]",
            "<<>>",
            "<</A 1>>",
            "<</A/B>>",
            "<</ 1/B/>>",
            "[[[]]]",
            "[<</A[<<>>]>>]",
        ];
        for one in items {
            for other in items {
                let given = format!("[{one} {other} <</K {one} /L {other}>> [{other}] {one}]");
                let object = parsed(given.as_bytes(), &names);
                for syntax in EVERY {
                    let text = spelled(&object, syntax, &names);
                    let read = parsed(&text, &names);
                    let text = String::from_utf8_lossy(&text);
                    assert_eq!(read, object, "{given} in {syntax:?}: {text}");
                }
                let plain = spelled(&object, ObjectSyntax::Plain, &names);
                let compact = spelled(&object, ObjectSyntax::Compact, &names);
                assert!(compact.len() < plain.len(), "{given}");
                for (at, _) in compact.iter().enumerate().filter(|(_, b)| **b == b' ') {
                    let mut closed = compact.clone();
                    closed.remove(at);
                    let mut sink = crate::warn::WarningSink::new();
                    let read = crate::parse::parse_object_at(&closed, 0, &names, &mut sink);
                    let closed = String::from_utf8_lossy(&closed);
                    assert_ne!(read.object, object, "{closed} says as much");
                }
            }
        }
    }

    /// **A pretty line is as long as its items make it and no longer**: an
    /// array goes on the next where an item passes the width, however it nests
    /// and whatever is in it, and what is deep is indented so far and no
    /// further.
    #[test]
    fn a_pretty_line_is_filled_and_no_more() {
        let names = names();
        let lines = |given: &str| -> Vec<usize> {
            let text = spelled(
                &parsed(given.as_bytes(), &names),
                ObjectSyntax::Pretty,
                &names,
            );
            let text = String::from_utf8(text).expect("ASCII");
            text.lines().map(str::len).collect()
        };
        for item in [
            "500", "[1]", "[]", "<<>>", "(ab)", "/Name", "12 0 R", "[[2] 3]",
        ] {
            let lines = lines(&format!("[{}]", format!("{item} ").repeat(200)));
            let (last, filled) = lines.split_last().expect("a line");
            let is_filled = |len: &usize| *len <= LINE_WIDTH + 8 && *len >= LINE_WIDTH - 8;
            assert!(
                filled.len() > 3 && filled.iter().all(is_filled),
                "{item}: {lines:?}"
            );
            assert!(*last <= LINE_WIDTH + 8, "{item}: {lines:?}");
        }
        // What is longer than a line by itself has one.
        let long = "x".repeat(200);
        assert_eq!(lines(&format!("[1 2 ({long}) 3]")), [4, 204, 4]);

        let deep = format!("{}1{}", "<</A ".repeat(200), ">>".repeat(200));
        let widest = lines(&deep).into_iter().max();
        assert_eq!(widest, Some(2 * MAX_INDENTED as usize + "/A <<".len()));
    }

    /// An entry whose value is put in its place later is one of the dictionary
    /// it ends, in every syntax.
    #[test]
    fn an_entry_that_is_spelled_already_ends_its_dictionary() {
        let names = names();
        let mut given = Dict::new();
        given.insert(Name::SIZE, Object::Int(3));
        let reserved = [
            (&b"Prev"[..], b"0000000012".to_vec()),
            (&b"H"[..], b"[00 01]".to_vec()),
        ];
        let wanted = parsed(b"<</Size 3/Prev 12/H[0 1]>>", &names);
        for (syntax, text) in [
            (
                ObjectSyntax::Plain,
                "<</Size 3 /Prev 0000000012 /H [00 01] >>",
            ),
            (
                ObjectSyntax::Pretty,
                "<<\n  /Size 3\n  /Prev 0000000012\n  /H [00 01]\n>>",
            ),
            (
                ObjectSyntax::Compact,
                "<</Size 3/Prev 0000000012/H[00 01]>>",
            ),
            (
                ObjectSyntax::Line,
                "<< /Size 3 /Prev 0000000012 /H [00 01] >>",
            ),
        ] {
            let mut out = Vec::new();
            let speller = Speller::plain(&names).with_syntax(syntax);
            speller.dict_with(&mut out, &given, &reserved);
            assert_eq!(String::from_utf8_lossy(&out), text);
            assert_eq!(parsed(&out, &names), wanted);
        }
    }

    fn rendered(object: &Object) -> String {
        let mut out = Vec::new();
        write_object(&mut out, object, &names());
        String::from_utf8_lossy(&out).into_owned()
    }

    #[test]
    fn scalars_write_as_the_syntax_says() {
        assert_eq!(rendered(&Object::Null), "null");
        assert_eq!(rendered(&Object::Bool(true)), "true");
        assert_eq!(rendered(&Object::Int(-42)), "-42");
        assert_eq!(rendered(&Object::Ref(ObjRef::new(3, 0))), "3 0 R");
    }

    #[test]
    fn reals_never_use_an_exponent() {
        // PDF has no exponent notation, so 1e-7 must not be written as such.
        assert_eq!(rendered(&Object::Real(0.5)), "0.5");
        assert_eq!(rendered(&Object::Real(2.0)), "2");
        assert_eq!(rendered(&Object::Real(-0.25)), "-0.25");
        assert!(!rendered(&Object::Real(1e-7)).contains('e'));
        assert!(!rendered(&Object::Real(1e20)).contains('e'));
        // Past 2^63 the digits would read back as an integer the reader
        // clamps, so the point stays; below it nothing changes.
        assert_eq!(rendered(&Object::Real(1e20)), "100000000000000000000.");
        assert_eq!(rendered(&Object::Real(-1e20)), "-100000000000000000000.");
        assert_eq!(rendered(&Object::Real(1e18)), "1000000000000000000");
        // Non-finite values cannot be written at all, so they become zero.
        assert_eq!(rendered(&Object::Real(f64::NAN)), "0");
        assert_eq!(rendered(&Object::Real(f64::INFINITY)), "0");
    }

    /// What is written for a real reads back as that real with no repair, at
    /// every magnitude: a hostile file's huge coordinate, rewritten, must not
    /// read back as an integer clamped to `i64::MAX`, and the largest real,
    /// which is what the reader clamps an overflowing one to, must not read
    /// back as an overflow clamped again.
    #[test]
    fn a_real_past_an_integers_reach_reads_back_as_itself() {
        for value in [1e20, -1e20, 1e308, 2f64.powi(63), 1e18, f64::MAX, -f64::MAX] {
            let text = rendered(&Object::Real(value));
            let mut sink = crate::warn::WarningSink::new();
            let parsed = crate::parse::parse_object_at(text.as_bytes(), 0, &names(), &mut sink);
            assert!(sink.take().is_empty(), "{text} needed a repair");
            let read = match parsed.object {
                Object::Real(read) => read,
                Object::Int(read) => read as f64,
                other => panic!("{text} read back as {other:?}"),
            };
            // Within an ulp, which is what the lexer promises past 10^22, and
            // not `i64::MAX`, which is what a clamped integer would be.
            assert!(((read - value) / value).abs() <= 1e-15, "{text}: {read}");
        }
    }

    /// A real of up to fifteen significant digits is written as the file
    /// states it and reads back as itself, whatever its magnitude: six
    /// decimals would take `0.00048828125`, the matrix of a font of 2048 units
    /// to the em, to `0.000488`, and a latitude to the tenth of a metre. One
    /// of more digits is rounded at the fifteenth, and is written the same by
    /// every save after.
    #[test]
    fn a_real_is_written_with_the_digits_it_was_read_with() {
        let read = |text: &str| -> f64 {
            let mut sink = crate::warn::WarningSink::new();
            let parsed = crate::parse::parse_object_at(text.as_bytes(), 0, &names(), &mut sink);
            assert!(sink.take().is_empty(), "{text} needed a repair");
            parsed.object.as_real().expect("a real")
        };
        for stated in [
            "0.00048828125",
            "-0.00048828125",
            "53.6119903611111",
            "-1.66444222222222",
            "359.999999999999",
            "0.1",
            "0.3",
            "0.0000001",
            "0.000000000000123456789012345",
            "0.999999999999999",
            "9.99999999999999",
            "99999.9999999999",
            "99999999999999.5",
            "422297.79234567",
            "6378206.4",
            "123456789.123457",
        ] {
            let value = read(stated);
            let written = rendered(&Object::Real(value));
            assert_eq!(written, stated);
            assert_eq!(read(&written).to_bits(), value.to_bits());
        }
        let long = read("595.2755905511811");
        let written = rendered(&Object::Real(long));
        assert_eq!(written, "595.275590551181");
        assert_eq!(rendered(&Object::Real(read(&written))), written);
        // Annex C's smallest real is told from zero, and nothing prints past
        // what a double can hold.
        assert_ne!(rendered(&Object::Real(1.175e-38)), "0");
        assert_eq!(rendered(&Object::Real(f64::MIN_POSITIVE)), "0");
    }

    /// A number this engine works out takes six decimals, at any depth, and
    /// one of the numbers stated beside it does not.
    #[test]
    fn a_number_worked_out_takes_six_decimals() {
        let stated = 0.000_488_281_25;
        let mut dict = Dict::new();
        dict.insert(Name::TYPE, Object::Real(1.0 / 3.0));
        dict.insert(
            Name::MEDIA_BOX,
            Object::Array(vec![
                Object::Real(0.1 + 0.2),
                Object::Real(stated),
                Object::Real(-2.0 / 3.0),
                Object::Real(1e-9),
                Object::Real(f64::NAN),
                Object::Real(12_345_678_901.123_457),
                Object::Int(7),
            ]),
        );
        let mut object = Object::Array(vec![Object::Dict(dict)]);

        let mut found = Vec::new();
        long_reals(&Object::Real(stated), &mut found);
        long_reals(&Object::Real(0.25), &mut found);
        assert_eq!(found, [stated.to_bits()], "0.25 is stated by six decimals");

        round_reals(&mut object, &found);
        assert_eq!(
            rendered(&object),
            "[<</Type 0.333333/MediaBox [0.3 0.00048828125 -0.666667 0 0 12345678901.123457 7]>>]"
        );
        let once = object.clone();
        round_reals(&mut object, &found);
        assert_eq!(rendered(&object), rendered(&once), "rounded once");
        // The rule a colour space is held to before it is written.
        assert_eq!(written_real(1.0 / 3.0), 0.333_333);
        assert_eq!(written_real(4e-7), 0.0);
        assert_eq!(written_real(f64::INFINITY), 0.0);
    }

    /// The ratios of a matrix keep six digits however small they are, those
    /// that are nothing beside the largest are nothing, and how far it moves
    /// is a number like any other.
    #[test]
    fn a_matrix_worked_out_keeps_the_digits_of_its_ratios() {
        let small = 1.0 / 75_000.0;
        assert_eq!(
            written_matrix([small, 0.0, 0.0, -small, 1.0 / 3.0, 1e-9]),
            [0.000_013_333_3, 0.0, 0.0, -0.000_013_333_3, 0.333_333, 0.0]
        );
        let (sin, cos) = (1.0 / 3.0, 2.0 / 3.0);
        assert_eq!(
            written_matrix([cos, sin, -sin, cos, 0.1 + 0.2, -720.0]),
            [0.666_667, 0.333_333, -0.333_333, 0.666_667, 0.3, -720.0]
        );
        // What is left of a sine that is none.
        assert_eq!(
            written_matrix([6.1e-17, 0.5, -0.5, 6.1e-17, 0.0, 0.0]),
            [0.0, 0.5, -0.5, 0.0, 0.0, 0.0]
        );
        assert_eq!(written_matrix([f64::NAN; 6]), [0.0; 6]);
    }

    #[test]
    fn strings_escape_only_what_they_must() {
        assert_eq!(
            rendered(&Object::String(PdfString::literal(b"plain".to_vec()))),
            "(plain)"
        );
        assert_eq!(
            rendered(&Object::String(PdfString::literal(b"a(b)c\\d".to_vec()))),
            r"(a\(b\)c\\d)"
        );
    }

    #[test]
    fn names_escape_delimiters_and_whitespace() {
        let table = names();
        let mut out = Vec::new();
        write_object(&mut out, &Object::Name(table.intern(b"A B")), &table);
        assert_eq!(String::from_utf8_lossy(&out), "/A#20B");

        let mut out = Vec::new();
        write_object(&mut out, &Object::Name(table.intern(b"Plain")), &table);
        assert_eq!(String::from_utf8_lossy(&out), "/Plain");
    }

    #[test]
    fn deeply_nested_objects_do_not_overflow_the_stack() {
        let mut object = Object::Int(0);
        for _ in 0..(crate::limits::MAX_NEST_DEPTH + 100) {
            object = Object::Array(vec![object]);
        }
        let mut out = Vec::new();
        write_object(&mut out, &object, &names());
        assert!(!out.is_empty());
    }
}
