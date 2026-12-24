//! The short names that an inline image's dictionary may use (8.9.7).

use tinker_pdf_content::{Token, Tokenizer};

/// An abbreviation, and the name that it is short for.
type Short = (&'static [u8], &'static [u8]);

/// The keys of Table 93, with that of the data's length, which PDF 2.0 adds.
const KEYS: &[Short] = &[
    (b"BPC", b"BitsPerComponent"),
    (b"CS", b"ColorSpace"),
    (b"D", b"Decode"),
    (b"DP", b"DecodeParms"),
    (b"F", b"Filter"),
    (b"H", b"Height"),
    (b"I", b"Interpolate"),
    (b"IM", b"ImageMask"),
    (b"L", b"Length"),
    (b"W", b"Width"),
];

/// The colour spaces of Table 94 that a name alone states.
const SPACES: &[Short] = &[
    (b"G", b"DeviceGray"),
    (b"RGB", b"DeviceRGB"),
    (b"CMYK", b"DeviceCMYK"),
];

/// Those that the first object of an array states.
const FAMILIES: &[Short] = &[
    (b"G", b"DeviceGray"),
    (b"RGB", b"DeviceRGB"),
    (b"CMYK", b"DeviceCMYK"),
    (b"I", b"Indexed"),
];

/// The filters of Table 94.
const FILTERS: &[Short] = &[
    (b"AHx", b"ASCIIHexDecode"),
    (b"A85", b"ASCII85Decode"),
    (b"LZW", b"LZWDecode"),
    (b"Fl", b"FlateDecode"),
    (b"RL", b"RunLengthDecode"),
    (b"CCF", b"CCITTFaxDecode"),
    (b"DCT", b"DCTDecode"),
];

/// What an entry's value may name.
#[derive(Clone, Copy, PartialEq)]
enum Value {
    Space,
    Filter,
    Other,
}

/// An array or a dictionary that is open in a value.
struct Open {
    /// How many objects stand in it before the next. What is no colour space begins at one:
    /// none that it holds states a family.
    before: usize,
    /// How many stand before the colour space that one of this family is made of, none where it
    /// is made of none: the base of an `/Indexed` one, the alternate of a `/Separation`.
    space: usize,
}

/// The dictionary of an inline image, the bytes between its `BI` and its `ID`, as the
/// dictionary of an image that is an object of its own: each name that is short for another in
/// full, and all else as it stands.
///
/// **A name is short for another only where that one stands**: a key's where a key does, a
/// colour space's where a space does, a filter's in the value of `/Filter`. So `/I` is
/// `/Interpolate` as a key and `/Indexed` where it begins the array of a space, a space that the
/// page's resources name `/L` or `/W` is that one and no length or width, and the bytes of a
/// palette that spell a name are colours. The device spaces' short names are never a resource's
/// (8.9.7, NOTE 1).
///
/// The names are read as the interpreter reads the content they stand in: a `/` ends the name
/// before it as white space does (7.2.2), so that `/F/Fl` is two.
pub(super) fn in_full(dict: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(dict.len() + 64);
    out.extend_from_slice(b"<< ");
    let mut tokens = Tokenizer::new(dict);
    // What the value that is read may name, none where a key comes next, and what is open of it.
    let mut value: Option<Value> = None;
    let mut open: Vec<Open> = Vec::new();
    loop {
        let from = tokens.position();
        let token = tokens.next_token();
        let written = dict.get(from..tokens.position()).unwrap_or_default();
        let short = match (value, open.as_slice()) {
            (None, _) => KEYS,
            (Some(Value::Filter), [] | [_]) => FILTERS,
            (Some(Value::Space), []) => SPACES,
            (Some(Value::Space), [.., within]) if within.before == 0 => FAMILIES,
            (Some(Value::Space), [.., within]) if within.before == within.space => SPACES,
            _ => &[],
        };
        let full = match &token {
            Some(Token::Name(name)) => short.iter().find(|(short, _)| short == name),
            _ => None,
        };
        match full {
            // What leads the name, white space or a comment, stays before it.
            Some((_, full)) => {
                let name = written.iter().rposition(|&byte| byte == b'/').unwrap_or(0);
                out.extend_from_slice(written.get(..=name).unwrap_or_default());
                out.extend_from_slice(full);
            }
            None => out.extend_from_slice(written),
        }
        match token {
            None => break,
            Some(Token::Name(key)) if value.is_none() => {
                value = Some(match full.map_or(key.as_slice(), |(_, full)| *full) {
                    b"ColorSpace" => Value::Space,
                    b"Filter" => Value::Filter,
                    _ => Value::Other,
                });
                continue;
            }
            Some(token @ (Token::ArrayOpen | Token::DictOpen)) => {
                let is_space = value == Some(Value::Space) && !short.is_empty();
                let is_a_familys = is_space && token == Token::ArrayOpen;
                open.push(Open {
                    before: usize::from(!is_a_familys),
                    space: 0,
                });
                value.get_or_insert(Value::Other);
                continue;
            }
            Some(Token::ArrayClose | Token::DictClose) => {
                open.pop();
            }
            Some(Token::Name(family)) => {
                if let Some(within) = open.last_mut().filter(|within| within.before == 0) {
                    within.space = match family.as_slice() {
                        b"I" | b"Indexed" | b"Pattern" => 1,
                        b"Separation" | b"DeviceN" => 2,
                        _ => 0,
                    };
                }
            }
            Some(_) => {}
        }
        match open.last_mut() {
            Some(within) => within.before += 1,
            None => value = None,
        }
    }
    out.extend_from_slice(b" >>");
    out
}

#[cfg(test)]
mod tests {
    use super::in_full;

    fn expand(dict: &str) -> String {
        String::from_utf8(in_full(dict.as_bytes())).expect("ascii in, ascii out")
    }

    /// Table 93's short keys and Table 94's short names are read whatever follows them:
    /// 7.2.2 makes `/` a delimiter in its own right, so that a producer is free to write
    /// `/F/Fl` with nothing between the two names.
    #[test]
    fn an_abbreviation_expands_against_a_delimiter_as_well_as_a_space() {
        assert_eq!(
            expand("/W 4/H 4/CS/RGB/BPC 8/F/Fl"),
            "<< /Width 4/Height 4/ColorSpace/DeviceRGB/BitsPerComponent 8/Filter/FlateDecode >>"
        );
        assert_eq!(
            expand("/F[/AHx/Fl]/DP[null<</Predictor 15>>]/L 96"),
            "<< /Filter[/ASCIIHexDecode/FlateDecode]/DecodeParms[null<</Predictor 15>>]/Length 96 >>"
        );
        assert_eq!(
            expand("/IM true /I false /D [1 0] /W 9 /H 3 /BPC 1"),
            "<< /ImageMask true /Interpolate false /Decode [1 0] /Width 9 /Height 3 \
             /BitsPerComponent 1 >>"
        );
        for (short, full) in super::FILTERS {
            let [short, full] = [short, full].map(|name| String::from_utf8_lossy(name));
            assert_eq!(
                expand(&format!("/F /{short}")),
                format!("<< /Filter /{full} >>")
            );
        }
    }

    /// A name that is not an abbreviation comes back exactly as it went in,
    /// including one carrying a `#` escape — which is a regular character in a
    /// name (7.3.5) and must not end it.
    #[test]
    fn a_name_that_is_not_an_abbreviation_is_untouched() {
        assert_eq!(expand("/Whirlpool"), "<< /Whirlpool >>");
        assert_eq!(expand("/CS /Sep#20A"), "<< /ColorSpace /Sep#20A >>");
        // `/D` is `/Decode` and `/DP` is `/DecodeParms`: the longer name is
        // read whole rather than as the shorter one plus a stray `P`.
        assert_eq!(
            expand("/D[1 0]/DP<<>>"),
            "<< /Decode[1 0]/DecodeParms<<>> >>"
        );
    }

    /// An abbreviation is one only where what it is short for stands: a space, an intent or
    /// a parameter that has the name of a key or a filter keeps it.
    #[test]
    fn a_name_is_short_only_where_what_it_is_short_for_stands() {
        let names = [super::KEYS, super::FILTERS].concat();
        for (short, _) in names {
            let name = String::from_utf8_lossy(short);
            assert_eq!(
                expand(&format!("/CS /{name} /Intent /{name}/H 1")),
                format!("<< /ColorSpace /{name} /Intent /{name}/Height 1 >>")
            );
        }
        assert_eq!(expand("/F /G /CS /Fl"), "<< /Filter /G /ColorSpace /Fl >>");
        assert_eq!(
            expand("/DP << /K -1 /H 2 /F [/Fl] >> /D [/X /I] /H 7"),
            "<< /DecodeParms << /K -1 /H 2 /F [/Fl] >> /Decode [/X /I] /Height 7 >>"
        );
        // An entry whose value is missing, or is more than one object, takes no key with it.
        assert_eq!(
            expand("/CS 5 0 R /W 1 ] /H 1"),
            "<< /ColorSpace 5 0 R /Width 1 ] /Height 1 >>"
        );
    }

    /// 8.9.7's `/I` is read by where it stands: Table 94's `/Indexed` where
    /// it begins the array of a colour space, the one place a family name stands,
    /// and Table 93's `/Interpolate` as a key.
    #[test]
    fn an_i_is_indexed_where_it_begins_an_array_and_interpolate_as_a_key() {
        assert_eq!(
            expand("/I true/CS[/I/RGB 1<FF00>]"),
            "<< /Interpolate true/ColorSpace[/Indexed/DeviceRGB 1<FF00>] >>"
        );
        // White space and a comment between the bracket and the name.
        assert_eq!(
            expand("/CS [ %c\n/I /G 1 <00FF>] /I false"),
            "<< /ColorSpace [ %c\n/Indexed /DeviceGray 1 <00FF>] /Interpolate false >>"
        );
        assert_eq!(expand("/D [/X /I]"), "<< /Decode [/X /I] >>");
    }

    /// In the array of a colour space the spaces that it is made of may be short, and what it
    /// names besides them is not: the colorants of one that is made for inks.
    #[test]
    fn a_colorant_named_like_a_device_space_keeps_its_name() {
        assert_eq!(
            expand("/CS [/Separation /G /CMYK << /N 1 >>]"),
            "<< /ColorSpace [/Separation /G /DeviceCMYK << /N 1 >>] >>"
        );
        assert_eq!(
            expand("/CS [/DeviceN [/I /RGB] /RGB << /N 1 >>] /W 2"),
            "<< /ColorSpace [/DeviceN [/I /RGB] /DeviceRGB << /N 1 >>] /Width 2 >>"
        );
        assert_eq!(
            expand("/CS [/I [/Separation /I /G 0] 1 <00FF>]"),
            "<< /ColorSpace [/Indexed [/Separation /I /DeviceGray 0] 1 <00FF>] >>"
        );
        assert_eq!(expand("/CS [/G]"), "<< /ColorSpace [/DeviceGray] >>");
    }

    /// A string is copied as it stands: a palette's bytes may spell a name,
    /// an escaped parenthesis or a balanced one, and none of them is a name.
    #[test]
    fn a_string_in_an_inline_dictionary_is_copied_as_it_stands() {
        assert_eq!(
            expand(r"/CS[/I/RGB 1(/I/G\)(/Fl))]/F/AHx"),
            r"<< /ColorSpace[/Indexed/DeviceRGB 1(/I/G\)(/Fl))]/Filter/ASCIIHexDecode >>"
        );
        assert_eq!(expand("/CS<</G>>"), "<< /ColorSpace<</G>> >>");
        // One that never closes runs to the end of the dictionary.
        assert_eq!(expand("/D (/F"), "<< /Decode (/F >>");
    }
}
