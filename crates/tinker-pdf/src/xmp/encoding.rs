//! A packet's bytes as characters, and back (7.1): UTF-8, UTF-16 and UTF-32 in either
//! order, with a byte-order mark or without one.

/// How the characters of a packet are written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Encoding {
    unit: Unit,
    /// Whether a byte-order mark stands before them.
    is_marked: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Unit {
    #[default]
    Utf8,
    Utf16(Order),
    Utf32(Order),
}

/// Which byte of a unit is the first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Order {
    Big,
    Little,
}

/// The marks, UTF-32's before UTF-16's: the first half of one is the other.
const MARKS: [(&[u8], Unit); 5] = [
    (&[0x00, 0x00, 0xFE, 0xFF], Unit::Utf32(Order::Big)),
    (&[0xFF, 0xFE, 0x00, 0x00], Unit::Utf32(Order::Little)),
    (&[0xEF, 0xBB, 0xBF], Unit::Utf8),
    (&[0xFE, 0xFF], Unit::Utf16(Order::Big)),
    (&[0xFF, 0xFE], Unit::Utf16(Order::Little)),
];

/// The characters of a packet.
pub(super) struct Characters {
    pub(super) text: String,
    pub(super) encoding: Encoding,
    /// Where in `text` the first of those is that stands for bytes which are no
    /// character of the encoding, or for a character that XML does not have.
    pub(super) bad: Option<usize>,
}

impl Characters {
    /// The characters of `packet`: whatever is none, or none that XML has, is U+FFFD.
    pub(super) fn of(packet: &[u8]) -> Characters {
        let (encoding, packet) = told(packet);
        let mut out = Characters {
            text: String::with_capacity(packet.len()),
            encoding,
            bad: None,
        };
        match encoding.unit {
            Unit::Utf8 => out.utf8(packet),
            Unit::Utf16(order) => {
                let units = packet.chunks(2).map(|unit| match (unit, order) {
                    (&[a, b], Order::Big) => u16::from_be_bytes([a, b]),
                    (&[a, b], Order::Little) => u16::from_le_bytes([a, b]),
                    // Half a unit is half of a surrogate pair, which is none.
                    _ => 0xD800,
                });
                char::decode_utf16(units).for_each(|c| out.push(c.ok()));
            }
            Unit::Utf32(order) => packet.chunks(4).for_each(|unit| {
                let unit = <[u8; 4]>::try_from(unit).ok();
                let unit = unit.map(|unit| match order {
                    Order::Big => u32::from_be_bytes(unit),
                    Order::Little => u32::from_le_bytes(unit),
                });
                out.push(unit.and_then(char::from_u32));
            }),
        }
        out
    }

    fn utf8(&mut self, packet: &[u8]) {
        for chunk in packet.utf8_chunks() {
            let valid = chunk.valid();
            match valid.chars().all(tinker_pdf_xml::is_char) {
                true => self.text.push_str(valid),
                false => valid.chars().for_each(|c| self.push(Some(c))),
            }
            if !chunk.invalid().is_empty() {
                self.push(None);
            }
        }
    }

    fn push(&mut self, c: Option<char>) {
        match c.filter(|c| tinker_pdf_xml::is_char(*c)) {
            Some(c) => self.text.push(c),
            None => {
                self.bad.get_or_insert(self.text.len());
                self.text.push(char::REPLACEMENT_CHARACTER);
            }
        }
    }
}

/// How `packet` is written, and what of it is not its mark.
///
/// Where there is no mark the first character tells: it is one of ASCII's, and the zeros
/// round it say how wide it is and which way round.
fn told(packet: &[u8]) -> (Encoding, &[u8]) {
    for (mark, unit) in MARKS {
        if let Some(rest) = packet.strip_prefix(mark) {
            let is_marked = true;
            return (Encoding { unit, is_marked }, rest);
        }
    }
    let unit = match packet {
        [0, 0, 0, 1..=255, ..] => Unit::Utf32(Order::Big),
        [1..=255, 0, 0, 0, ..] => Unit::Utf32(Order::Little),
        [0, 1..=255, ..] => Unit::Utf16(Order::Big),
        [1..=255, 0, ..] => Unit::Utf16(Order::Little),
        _ => Unit::Utf8,
    };
    let is_marked = false;
    (Encoding { unit, is_marked }, packet)
}

impl Encoding {
    /// `text` as the bytes of a packet.
    pub(super) fn bytes(self, text: &str) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.len(text));
        let marks = MARKS.iter().filter(|(_, unit)| *unit == self.unit);
        marks
            .filter(|_| self.is_marked)
            .for_each(|(mark, _)| out.extend_from_slice(mark));
        match self.unit {
            Unit::Utf8 => out.extend_from_slice(text.as_bytes()),
            Unit::Utf16(order) => text.encode_utf16().for_each(|unit| {
                out.extend_from_slice(&match order {
                    Order::Big => unit.to_be_bytes(),
                    Order::Little => unit.to_le_bytes(),
                });
            }),
            Unit::Utf32(order) => text.chars().for_each(|c| {
                out.extend_from_slice(&match order {
                    Order::Big => u32::from(c).to_be_bytes(),
                    Order::Little => u32::from(c).to_le_bytes(),
                });
            }),
        }
        out
    }

    /// How many bytes [`Encoding::bytes`] gives of `text`.
    pub(super) fn len(self, text: &str) -> usize {
        let mark = match (self.is_marked, self.unit) {
            (false, _) => 0,
            (true, Unit::Utf8) => 3,
            (true, Unit::Utf16(_)) => 2,
            (true, Unit::Utf32(_)) => 4,
        };
        mark + match self.unit {
            Unit::Utf8 => text.len(),
            Unit::Utf16(_) => 2 * text.encode_utf16().count(),
            Unit::Utf32(_) => 4 * text.chars().count(),
        }
    }

    /// How many bytes a character of ASCII is.
    pub(super) fn width(self) -> usize {
        match self.unit {
            Unit::Utf8 => 1,
            Unit::Utf16(_) => 2,
            Unit::Utf32(_) => 4,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each of the encodings, with a mark and without one, is told and gives its bytes back.
    #[test]
    fn each_encoding_is_told_and_written_back() {
        let text = "<a>é 𝄞</a>";
        let units = [
            Unit::Utf8,
            Unit::Utf16(Order::Big),
            Unit::Utf16(Order::Little),
            Unit::Utf32(Order::Big),
            Unit::Utf32(Order::Little),
        ];
        for unit in units {
            for is_marked in [true, false] {
                let encoding = Encoding { unit, is_marked };
                let bytes = encoding.bytes(text);
                assert_eq!(bytes.len(), encoding.len(text), "{encoding:?}");
                let read = Characters::of(&bytes);
                assert_eq!((read.text.as_str(), read.encoding), (text, encoding));
                assert_eq!(read.bad, None, "{encoding:?}");
                assert_eq!(
                    encoding.width() * 9,
                    encoding.len("<a>e </a>") - mark(encoding)
                );
            }
        }
        assert_eq!(Characters::of(b"").text, "");
    }

    fn mark(encoding: Encoding) -> usize {
        encoding.len("")
    }

    /// What is no character stands for itself as U+FFFD, and where the first is is told:
    /// bytes of another encoding, a control that XML does not have, half of a pair, a number
    /// that is none, and what ends inside a unit.
    #[test]
    fn what_is_no_character_is_replaced_and_told() {
        let of = |bytes: &[u8]| {
            let read = Characters::of(bytes);
            (read.text, read.bad)
        };
        assert_eq!(
            of(b"<a>caf\xE9</a>"),
            ("<a>caf\u{FFFD}</a>".into(), Some(6))
        );
        assert_eq!(of(b"<a/>\0\0"), ("<a/>\u{FFFD}\u{FFFD}".into(), Some(4)));
        assert_eq!(of(b"<a>\x02\xC3\xA9"), ("<a>\u{FFFD}é".into(), Some(3)));
        assert_eq!(of(&[0xFE, 0xFF, 0, b'<', 0xD8, 0, 0, b'a']), {
            ("<\u{FFFD}a".into(), Some(1))
        });
        assert_eq!(
            of(&[b'<', 0, b'a', 0, b'>']),
            ("<a\u{FFFD}".into(), Some(2))
        );
        let wide = [0, 0, 0, b'<', 0, 0x11, 0, 0, 0, 0, 0, b'a', 0, 0];
        assert_eq!(of(&wide), ("<\u{FFFD}a\u{FFFD}".into(), Some(1)));
    }
}
