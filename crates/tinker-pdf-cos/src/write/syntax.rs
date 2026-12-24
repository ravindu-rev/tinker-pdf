//! Objects as a file spells them (7.3): strings, names, numbers, arrays and
//! dictionaries, and how closely a real is stated.

use crate::name::{Name, NameTable};
use crate::object::{Dict, Object, PdfString};

/// How a write spells its objects.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Spelling {
    /// Whether a string that is not text ([`is_text`]) is spelled in
    /// hexadecimal digits however it came, so that every byte of an object is
    /// ASCII's: the rest of what an object is spelled with is ASCII always.
    pub(crate) ascii: bool,
}

/// What a write spells objects with: the table their names are from, and how.
#[derive(Clone, Copy)]
pub(crate) struct Speller<'a> {
    pub(crate) names: &'a NameTable,
    pub(crate) spelling: Spelling,
}

impl<'a> Speller<'a> {
    /// The spelling [`write_object`] gives an object.
    pub(crate) fn plain(names: &'a NameTable) -> Speller<'a> {
        Speller {
            names,
            spelling: Spelling::default(),
        }
    }

    /// Writes one object.
    pub(crate) fn object(self, out: &mut Vec<u8>, object: &Object) {
        self.object_at(out, object, 0);
    }

    /// Writes one dictionary.
    pub(crate) fn dict(self, out: &mut Vec<u8>, dict: &Dict) {
        self.dict_at(out, dict, 0);
    }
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
            Object::Real(v) => write_real(out, *v),
            Object::String(s) if self.spelling.ascii && !is_text(&s.bytes) => {
                write_hex(out, &s.bytes);
            }
            Object::String(s) => write_string(out, s),
            Object::Name(n) => self.name(out, *n),
            Object::Ref(r) => {
                out.extend_from_slice(format!("{} {} R", r.num, r.gen).as_bytes());
            }
            Object::Array(items) => {
                out.push(b'[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(b' ');
                    }
                    self.object_at(out, item, depth + 1);
                }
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

    fn dict_at(self, out: &mut Vec<u8>, dict: &Dict, depth: u32) {
        out.extend_from_slice(b"<<");
        for (key, value) in dict.iter() {
            self.name(out, *key);
            out.push(b' ');
            self.object_at(out, value, depth + 1);
        }
        out.extend_from_slice(b">>");
    }

    fn name(self, out: &mut Vec<u8>, name: Name) {
        write_name(out, &self.names.bytes(name).unwrap_or_default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::ObjRef;

    fn names() -> NameTable {
        NameTable::new()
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
