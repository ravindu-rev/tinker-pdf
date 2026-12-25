//! What the strings of an FDF file are encoded in, where they do not say so themselves
//! (12.7.7.3.1, Table 243's `/Encoding`).

use tinker_pdf_cos::{decode_text_string, CosDocument, Dict, Object};
use tinker_pdf_xml::encoding::{lookup, Label, MultiByte, SingleByte};

/// The encoding of each name, value and option of an FDF file that is a string and does not
/// begin with the mark of a Unicode encoding.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Encoding {
    /// What a text string without a mark is in everywhere else (7.9.2.2).
    #[default]
    PdfDoc,
    Utf8,
    /// In the order of a text string: the high byte of each unit first.
    Utf16,
    SingleByte(SingleByte),
    MultiByte(MultiByte),
}

impl Encoding {
    /// What `fdf`, an FDF dictionary, says its strings are in, and `None` where that is no
    /// encoding that is known here.
    pub(super) fn of(doc: &CosDocument, fdf: &Dict) -> Option<Encoding> {
        match &*doc.resolve_key(fdf, doc.intern(b"Encoding")) {
            Object::Null => Some(Encoding::default()),
            Object::Name(name) => Encoding::named(&doc.name_bytes(*name)?),
            _ => None,
        }
    }

    /// The encoding of this name: one that Table 243 lists, and beside those any that the
    /// Encoding Standard has a label for and that is decoded here.
    fn named(name: &[u8]) -> Option<Encoding> {
        let name = std::str::from_utf8(name).ok()?.to_ascii_lowercase();
        Some(match name.replace('_', "-").as_str() {
            "pdfdocencoding" => Encoding::PdfDoc,
            "bigfive" => Encoding::MultiByte(MultiByte::Big5),
            "uhc" => Encoding::MultiByte(MultiByte::EucKr),
            // For the Encoding Standard this is the other order.
            "utf-16" => Encoding::Utf16,
            label => match lookup(label).or_else(|| lookup(&name))? {
                Label::Utf8 => Encoding::Utf8,
                Label::Utf16BigEndian => Encoding::Utf16,
                Label::SingleByte(single) => Encoding::SingleByte(single),
                Label::Unsupported(name) => {
                    let multi = MultiByte::named(name)?;
                    multi.decode(b"")?;
                    Encoding::MultiByte(multi)
                }
                _ => return None,
            },
        })
    }

    /// What the string `bytes` says: by the encoding whose mark it begins with, and in this
    /// one where it begins with none. What is no character in it is U+FFFD.
    pub(super) fn text(self, bytes: &[u8]) -> String {
        let marks: [&[u8]; 2] = [b"\xFE\xFF", b"\xEF\xBB\xBF"];
        if marks.iter().any(|mark| bytes.starts_with(mark)) {
            return decode_text_string(bytes);
        }
        match self {
            Encoding::PdfDoc => decode_text_string(bytes),
            Encoding::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
            Encoding::Utf16 => decode_text_string(&[marks[0], bytes].concat()),
            Encoding::SingleByte(single) => single.decode(bytes).0,
            Encoding::MultiByte(multi) => multi.decode(bytes).unwrap_or_default().0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each encoding that Table 243 names is known by that name, and says what its bytes say;
    /// a string with the mark of a Unicode encoding is in that one whatever the file says.
    #[test]
    fn a_string_is_in_the_encoding_of_its_file_or_of_its_mark() {
        for (name, bytes, text) in [
            ("Shift_JIS", &b"\x8A\xBF\x8E\x9A"[..], "漢字"),
            ("BigFive", b"\xBA\x7E\xA6\x72", "漢字"),
            ("GBK", b"\xBA\xBA\xD7\xD6", "汉字"),
            ("UHC", b"\xC7\xD1\xB1\xDB", "한글"),
            ("utf_8", "é 漢".as_bytes(), "é 漢"),
            ("utf_16", b"\x6F\x22\x5B\x57", "漢字"),
            ("PDFDocEncoding", b"\x80 \xA0", "\u{2022} \u{20AC}"),
            // Two that the table does not have.
            ("windows-1251", b"\xCF\xF0", "Пр"),
            ("EUC-KR", b"\xC7\xD1", "한"),
        ] {
            let encoding = Encoding::named(name.as_bytes()).expect(name);
            assert_eq!(encoding.text(bytes), text, "{name}");
            assert_eq!(encoding.text(b"\xFE\xFF\x00\xE9"), "é", "{name}");
            assert_eq!(encoding.text(b"\xEF\xBB\xBF\xC3\xA9"), "é", "{name}");
            assert_eq!(encoding.text(b""), "", "{name}");
        }
        for name in ["EUC-JP", "utf-16le", "replacement", "WinAnsiEncoding", ""] {
            assert_eq!(Encoding::named(name.as_bytes()), None, "{name}");
        }
    }
}
