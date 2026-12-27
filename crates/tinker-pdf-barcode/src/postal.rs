//! The postal codes: rows of four-state bars.
//!
//! Three posts publish their codes freely, and each function here is one:
//!
//! - [`intelligent_mail`], the United States Postal Service's *Intelligent
//!   Mail Barcode 4-State*, USPS-B-3200;
//! - [`australia_post`], Australia Post's *Customer Barcoding Technical
//!   Specifications*;
//! - [`japan_post`], Japan Post's customer barcode, from its postcode and
//!   barcode manual (郵便番号・バーコードマニュアル).
//!
//! The bars are printed at the middle of the ranges each document allows, or
//! at the size it calls standard.

use crate::reed_solomon::{Field, ReedSolomon};
use crate::symbol::{Bar, ClearSpace, FourStateBars, Modules, Place, Symbol, Text};
use crate::BarcodeError;

/// How many characters a field's text has, all of them ones it holds.
fn checked(
    field: &'static str,
    text: &str,
    holds: impl Fn(char) -> bool,
) -> Result<usize, BarcodeError> {
    match text.chars().enumerate().find(|&(_, c)| !holds(c)) {
        Some((position, character)) => Err(BarcodeError::Character {
            field,
            position,
            character,
        }),
        None => Ok(text.chars().count()),
    }
}

fn is_digit(character: char) -> bool {
    character.is_ascii_digit()
}

/// The digits of a text checked to hold nothing else.
fn digits(text: &str) -> impl Iterator<Item = u8> + '_ {
    text.bytes().map(|byte| byte - b'0')
}

/// The number a run of digits writes.
fn number(digits: impl Iterator<Item = u8>) -> u128 {
    digits.fold(0, |number, digit| number * 10 + u128::from(digit))
}

/// The United States Postal Service's Intelligent Mail barcode.
///
/// `tracking` is the 20-digit tracking code: barcode identifier, service type
/// identifier, mailer identifier and serial number. `routing` is the delivery
/// point's ZIP Code of 5, 9 or 11 digits, or empty. The barcode identifier's
/// second digit is at most 4 (USPS-B-3200 2.1.3).
///
/// The text is the two codes with a space between their fields (2.4.3), above
/// the bars; it may stand below them, which is the publication's to say that
/// asks for it (2.4.1).
///
/// ```
/// use tinker_pdf_barcode::postal::intelligent_mail;
///
/// // The one that the Postal Service's own specification works through.
/// let symbol = intelligent_mail("01234567094987654321", "01234567891")?;
/// assert_eq!(symbol.modules.rectangles().len(), 65);
/// assert_eq!(symbol.text[0].characters, "01 234 567094 987654321 01234 5678 91");
/// # Ok::<(), tinker_pdf_barcode::BarcodeError>(())
/// ```
pub fn intelligent_mail(tracking: &str, routing: &str) -> Result<Symbol, BarcodeError> {
    const TRACKING: &str = "tracking code";
    const ROUTING: &str = "routing code";
    let characters = checked(TRACKING, tracking, is_digit)?;
    if characters != 20 {
        return Err(BarcodeError::Length {
            field: TRACKING,
            characters,
            takes: "20 digits",
        });
    }
    if let Some(character @ '5'..='9') = tracking.chars().nth(1) {
        return Err(BarcodeError::Character {
            field: TRACKING,
            position: 1,
            character,
        });
    }
    // 2.2.1.1: the number each routing code is depends on how long it is, so
    // that no two codes of different lengths are the same one.
    let below = match checked(ROUTING, routing, is_digit)? {
        0 => None,
        5 => Some(0),
        9 => Some(100_000),
        11 => Some(1_000_000_000 + 100_000),
        characters => {
            return Err(BarcodeError::Length {
                field: ROUTING,
                characters,
                takes: "5, 9 or 11 digits, or none",
            })
        }
    };
    let mut value = below.map_or(0, |below| number(digits(routing)) + below + 1);
    // 2.2.1.2: a digit at a time, the second of base 5.
    for (index, digit) in digits(tracking).enumerate() {
        value = value * if index == 1 { 5 } else { 10 } + u128::from(digit);
    }

    let characters = mail_characters(value);
    let extends =
        |character: u8, bit: u8| characters[usize::from(character - b'A')] >> bit & 1 == 1;
    let bars = MAIL_BARS
        .iter()
        .map(|&(below, below_bit, above, above_bit)| {
            Bar::new(extends(above, above_bit), extends(below, below_bit))
        })
        .collect();

    // 2.1.3: a mailer identifier that starts with 9 has nine digits, and any
    // other six; the serial number has the rest of the tracking code's.
    let mailer = if tracking[5..].starts_with('9') {
        14
    } else {
        11
    };
    let mut fields = vec![
        &tracking[..2],
        &tracking[2..5],
        &tracking[5..mailer],
        &tracking[mailer..],
    ];
    if !routing.is_empty() {
        fields.push(&routing[..5]);
    }
    if routing.len() > 5 {
        fields.push(&routing[5..9]);
    }
    if routing.len() > 9 {
        fields.push(&routing[9..]);
    }
    // 2.3.1, the middle of each range: 22 bars an inch, a bar 0.020 inch wide,
    // 0.145 inch a full bar and 0.048 a tracker. 2.3.2: the clear zone.
    Ok(four_state(
        FourStateBars {
            bars,
            pitch: 1155,
            width: 508,
            tracker: 1219,
            ascent: 1232,
            descent: 1232,
        },
        ClearSpace {
            left: 3175,
            right: 3175,
            above: 712,
            below: 712,
        },
        Some(fields.join(" ")),
    ))
}

/// The ten 13-bit characters of a barcode's 102-bit number, A to J (2.2.2 to
/// 2.2.5).
fn mail_characters(value: u128) -> [u16; 10] {
    // The 11-bit check sequence: the number's 102 bits, the highest first,
    // through the polynomial 0xF35 (Table 17).
    let mut check = 0x7FF;
    for bit in (0..102).rev() {
        let feedback = check >> 10 & 1 != (value >> bit & 1) as u16;
        check = check << 1 & 0x7FF;
        if feedback {
            check ^= 0xF35 & 0x7FF;
        }
    }
    // Ten codewords: the last of base 636, the eight before it of base 1365,
    // and what is left. The last one's lowest bit says which way up the bars
    // are read, and the first one takes the check sequence's highest bit.
    let mut codewords = [0; 10];
    codewords[9] = (value % 636) as usize * 2;
    let mut rest = value / 636;
    for codeword in codewords[1..9].iter_mut().rev() {
        *codeword = (rest % 1365) as usize;
        rest /= 1365;
    }
    codewords[0] = rest as usize + if check >> 10 & 1 == 1 { 659 } else { 0 };

    let five = characters_of(5, 1287);
    let two = characters_of(2, 78);
    let mut characters = [0; 10];
    for (index, (character, codeword)) in characters.iter_mut().zip(codewords).enumerate() {
        *character = match codeword.checked_sub(five.len()) {
            None => five[codeword],
            Some(codeword) => two[codeword],
        };
        // Each of the check sequence's other ten bits negates one character.
        if check >> index & 1 == 1 {
            *character ^= 0x1FFF;
        }
    }
    characters
}

/// The `count` 13-bit characters with `ones` bits set, in the order Table 18
/// makes them in: a character and its mirror image side by side from the
/// front, and the ones that are their own mirror image from the back.
fn characters_of(ones: u32, count: usize) -> Vec<u16> {
    let mut characters = vec![0; count];
    let (mut front, mut back) = (0, count);
    for character in (0u16..1 << 13).filter(|character| character.count_ones() == ones) {
        let mirrored = character.reverse_bits() >> 3;
        if mirrored == character {
            back -= 1;
            characters[back] = character;
        } else if mirrored > character {
            characters[front] = character;
            characters[front + 1] = mirrored;
            front += 2;
        }
    }
    characters
}

/// Table 22: the character and the bit that are each bar's descender, and the
/// ones that are its ascender.
#[rustfmt::skip]
const MAIL_BARS: [(u8, u8, u8, u8); 65] = [
    (b'H', 2, b'E', 3), (b'B', 10, b'A', 0), (b'J', 12, b'C', 8), (b'F', 5, b'G', 11),
    (b'I', 9, b'D', 1), (b'A', 1, b'F', 12), (b'C', 5, b'B', 8), (b'E', 4, b'J', 11),
    (b'G', 3, b'I', 10), (b'D', 9, b'H', 6), (b'F', 11, b'B', 4), (b'I', 5, b'C', 12),
    (b'J', 10, b'A', 2), (b'H', 1, b'G', 7), (b'D', 6, b'E', 9), (b'A', 3, b'I', 6),
    (b'G', 4, b'C', 7), (b'B', 1, b'J', 9), (b'H', 10, b'F', 2), (b'E', 0, b'D', 8),
    (b'G', 2, b'A', 4), (b'I', 11, b'B', 0), (b'J', 8, b'D', 12), (b'C', 6, b'H', 7),
    (b'F', 1, b'E', 10), (b'B', 12, b'G', 9), (b'H', 3, b'I', 0), (b'F', 8, b'J', 7),
    (b'E', 6, b'C', 10), (b'D', 4, b'A', 5), (b'I', 4, b'F', 7), (b'H', 11, b'B', 9),
    (b'G', 0, b'J', 6), (b'A', 6, b'E', 8), (b'C', 1, b'D', 2), (b'F', 9, b'I', 12),
    (b'E', 11, b'G', 1), (b'J', 5, b'H', 4), (b'D', 3, b'B', 2), (b'A', 7, b'C', 0),
    (b'B', 3, b'E', 1), (b'G', 10, b'D', 5), (b'I', 7, b'J', 4), (b'C', 11, b'F', 6),
    (b'A', 8, b'H', 12), (b'E', 2, b'I', 1), (b'F', 10, b'D', 0), (b'J', 3, b'A', 9),
    (b'G', 5, b'C', 4), (b'H', 8, b'B', 7), (b'F', 0, b'E', 5), (b'C', 3, b'A', 10),
    (b'G', 12, b'J', 2), (b'D', 11, b'B', 6), (b'I', 8, b'H', 9), (b'F', 4, b'A', 11),
    (b'B', 5, b'C', 2), (b'J', 1, b'E', 12), (b'I', 3, b'G', 6), (b'H', 0, b'D', 7),
    (b'E', 7, b'H', 5), (b'A', 12, b'B', 11), (b'C', 9, b'J', 0), (b'G', 8, b'F', 3),
    (b'D', 10, b'I', 2),
];

/// The formats of an Australia Post customer barcode, by the customer
/// information each has room for.
///
/// ```
/// use tinker_pdf_barcode::postal::{australia_post, AustraliaPostFormat, CustomerInformation};
///
/// let bars = |format: AustraliaPostFormat| {
///     let symbol = australia_post("39549554", CustomerInformation::None, Some(format))?;
///     Ok::<_, tinker_pdf_barcode::BarcodeError>(symbol.modules.rectangles().len())
/// };
/// assert_eq!(bars(AustraliaPostFormat::Standard)?, 37);
/// assert_eq!(bars(AustraliaPostFormat::Customer2)?, 52);
/// assert_eq!(bars(AustraliaPostFormat::Customer3)?, 67);
/// # Ok::<(), tinker_pdf_barcode::BarcodeError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AustraliaPostFormat {
    /// The Standard Customer Barcode, format control code 11: none.
    Standard,
    /// Customer Barcode 2, format control code 59: 16 bars.
    Customer2,
    /// Customer Barcode 3, format control code 62: 31 bars.
    Customer3,
}

impl AustraliaPostFormat {
    fn control_code(self) -> &'static str {
        match self {
            AustraliaPostFormat::Standard => "11",
            AustraliaPostFormat::Customer2 => "59",
            AustraliaPostFormat::Customer3 => "62",
        }
    }

    /// The bars of its customer information field.
    fn information_bars(self) -> usize {
        match self {
            AustraliaPostFormat::Standard => 0,
            AustraliaPostFormat::Customer2 => 16,
            AustraliaPostFormat::Customer3 => 31,
        }
    }
}

/// What the customer information field of an Australia Post barcode holds. The
/// field is the customer's own, and so is the choice of its coding.
///
/// ```
/// use tinker_pdf_barcode::postal::{australia_post, CustomerInformation};
///
/// let text = |information: CustomerInformation| {
///     let symbol = australia_post("39549554", information, None)?;
///     Ok::<_, tinker_pdf_barcode::BarcodeError>(symbol.text[0].characters.clone())
/// };
/// // The format that is taken is said first, and the check words last.
/// assert_eq!(text(CustomerInformation::None)?, "11 39549554 54 17 53 58");
/// assert_eq!(text(CustomerInformation::Characters("Ada 9"))?, "59 39549554 Ada 9 28 5 28 61");
/// # Ok::<(), tinker_pdf_barcode::BarcodeError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CustomerInformation<'a> {
    /// Nothing.
    None,
    /// Digits, by the N encoding table: two bars each.
    Digits(&'a str),
    /// Letters of either case, digits, spaces and `#`, by the C encoding
    /// table: three bars each.
    Characters(&'a str),
    /// The bars of a coding the customer has of its own.
    Bars(&'a [Bar]),
}

/// Australia Post's customer barcode.
///
/// `sorting_code` is the eight-digit delivery point identifier. The format is
/// the shortest that holds the customer information where `format` names none.
/// What the information leaves of its field is filled with trackers, as the
/// document has it.
///
/// The text is the format control code, the sorting code, the information
/// where it is characters, and the four check words, a space apart and above
/// the bars.
///
/// ```
/// use tinker_pdf_barcode::postal::{australia_post, AustraliaPostFormat, CustomerInformation};
/// use tinker_pdf_barcode::BarcodeError;
///
/// let digits = CustomerInformation::Digits("12345");
/// // The shortest format with room for ten bars is taken, unless one is named.
/// let symbol = australia_post("39549554", digits, None)?;
/// assert_eq!(symbol.modules.rectangles().len(), 52);
/// let refused = australia_post("39549554", digits, Some(AustraliaPostFormat::Standard)).err();
/// let field = "customer information";
/// assert_eq!(refused, Some(BarcodeError::TooLong { field, bars: 10, holds: 0 }));
/// # Ok::<(), BarcodeError>(())
/// ```
pub fn australia_post(
    sorting_code: &str,
    information: CustomerInformation<'_>,
    format: Option<AustraliaPostFormat>,
) -> Result<Symbol, BarcodeError> {
    const SORTING: &str = "sorting code";
    const INFORMATION: &str = "customer information";
    let characters = checked(SORTING, sorting_code, is_digit)?;
    if characters != 8 {
        return Err(BarcodeError::Length {
            field: SORTING,
            characters,
            takes: "8 digits",
        });
    }
    let needs = match information {
        CustomerInformation::None => 0,
        CustomerInformation::Digits(text) => {
            checked(INFORMATION, text, is_digit)?.saturating_mul(2)
        }
        CustomerInformation::Characters(text) => {
            checked(INFORMATION, text, |c| post_character(c).is_some())?.saturating_mul(3)
        }
        CustomerInformation::Bars(bars) => bars.len(),
    };
    let format = format.unwrap_or(match needs {
        0 => AustraliaPostFormat::Standard,
        1..=16 => AustraliaPostFormat::Customer2,
        _ => AustraliaPostFormat::Customer3,
    });
    let holds = format.information_bars();
    if needs > holds {
        return Err(BarcodeError::TooLong {
            field: INFORMATION,
            bars: needs,
            holds,
        });
    }

    let control = format.control_code();
    let mut bars: Vec<Bar> = digits(control)
        .chain(digits(sorting_code))
        .flat_map(post_digit)
        .collect();
    match information {
        CustomerInformation::None => {}
        CustomerInformation::Digits(text) => bars.extend(digits(text).flat_map(post_digit)),
        CustomerInformation::Characters(text) => {
            bars.extend(text.chars().filter_map(post_character).flatten());
        }
        CustomerInformation::Bars(own) => bars.extend(own),
    }
    // The information field's empty bars, and the one filler bar that makes
    // the standard format whole triples; each of the other two is already.
    bars.resize((4 + 16 + holds).next_multiple_of(3), Bar::Tracker);
    let words: Vec<u16> = bars
        .chunks(3)
        .map(|triple| {
            triple
                .iter()
                .fold(0, |word, &bar| word * 4 + post_value(bar))
        })
        .collect();
    let check = ReedSolomon::new(Field::Gf64, 4)?.check_words(&words)?;
    for &word in &check {
        bars.extend([word >> 4, word >> 2, word].map(post_bar));
    }
    let end = [Bar::Ascender, Bar::Tracker];
    let bars = [&end[..], &bars, &end].concat();

    let mut fields = vec![control.to_owned(), sorting_code.to_owned()];
    match information {
        CustomerInformation::Digits(text) | CustomerInformation::Characters(text)
            if !text.is_empty() =>
        {
            fields.push(text.to_owned());
        }
        _ => {}
    }
    fields.extend(check.iter().map(u16::to_string));
    // The middle of the ranges on page 12, at the middle of 22 to 25 bars in
    // 25.4 mm, and the quiet zone on page 14.
    Ok(four_state(
        FourStateBars {
            bars,
            pitch: 1081,
            width: 500,
            tracker: 1300,
            ascent: 1850,
            descent: 1850,
        },
        ClearSpace {
            left: 6000,
            right: 6000,
            above: 2000,
            below: 2000,
        },
        Some(fields.join(" ")),
    ))
}

/// The value of an Australia Post bar.
fn post_value(bar: Bar) -> u16 {
    match bar {
        Bar::Full => 0,
        Bar::Ascender => 1,
        Bar::Descender => 2,
        Bar::Tracker => 3,
    }
}

/// The bar of the value in a number's two lowest bits.
fn post_bar(value: u16) -> Bar {
    match value & 3 {
        0 => Bar::Full,
        1 => Bar::Ascender,
        2 => Bar::Descender,
        _ => Bar::Tracker,
    }
}

/// A digit by the N encoding table: 0 to 8 count in threes, and 9 is 30.
fn post_digit(digit: u8) -> [Bar; 2] {
    let digit = u16::from(digit);
    if digit == 9 {
        [post_bar(3), post_bar(0)]
    } else {
        [post_bar(digit / 3), post_bar(digit % 3)]
    }
}

/// A character by the C encoding table, or `None` where it has none.
///
/// The capitals and then 0 count in threes over the values 0 to 2, and the
/// digits from 1 the same way after a 3. The rest are the triples with a 3
/// that are left: the small letters in their order, but for the space's and
/// the number sign's.
fn post_character(character: char) -> Option<[Bar; 3]> {
    const SMALL: &[u8; 78] = b"023030031032033103113123130131132133203\
                               213223230231232233303313323330331332333";
    let in_threes = |number: u8| [number / 9, number / 3 % 3, number % 3];
    let values = match character {
        'A'..='Z' => in_threes(character as u8 - b'A'),
        '0' => in_threes(26),
        '1'..='9' => {
            let [_, second, third] = in_threes(character as u8 - b'1');
            [3, second, third]
        }
        'a'..='z' => {
            let start = usize::from(character as u8 - b'a') * 3;
            [SMALL[start], SMALL[start + 1], SMALL[start + 2]].map(|value| value - b'0')
        }
        ' ' => [0, 0, 3],
        '#' => [0, 1, 3],
        _ => return None,
    };
    Some(values.map(|value| post_bar(value.into())))
}

/// Japan Post's customer barcode.
///
/// `postcode` is the seven-digit postcode, with or without the hyphen after
/// its third digit, and `address` the address number: the digits, hyphens and
/// capital letters the manual has taken from the address after the town. It is
/// thirteen characters long, a letter counting two. A longer one is cut there,
/// which may leave a letter's first half, and a shorter one filled, both as
/// the manual has it.
///
/// The bars are the manual's at 10 points. It allows from 8 points to 11.5, a
/// scale of 0.8 to 1.15. It defines no text.
///
/// ```
/// use tinker_pdf_barcode::postal::japan_post;
///
/// let symbol = japan_post("263-0023", "3-30-8")?;
/// // As wide as it is at ten points, in micrometres, and with no text to it.
/// assert_eq!(symbol.modules.size(), (79_800, 3_600));
/// assert!(symbol.text.is_empty());
/// # Ok::<(), tinker_pdf_barcode::BarcodeError>(())
/// ```
pub fn japan_post(postcode: &str, address: &str) -> Result<Symbol, BarcodeError> {
    const POSTCODE: &str = "postcode";
    // The third digit's hyphen is left out of the barcode.
    let mut characters = Vec::with_capacity(22);
    let mut digits = 0;
    for (position, character) in postcode.chars().enumerate() {
        match character {
            '0'..='9' => {
                if digits < 7 {
                    characters.push(usize::from(character as u8 - b'0'));
                }
                digits += 1;
            }
            '-' if position == 3 => {}
            _ => {
                return Err(BarcodeError::Character {
                    field: POSTCODE,
                    position,
                    character,
                })
            }
        }
    }
    if digits != 7 {
        return Err(BarcodeError::Length {
            field: POSTCODE,
            characters: digits,
            takes: "7 digits",
        });
    }
    for (position, character) in address.chars().enumerate() {
        let (first, second) = match character {
            '0'..='9' => (usize::from(character as u8 - b'0'), None),
            '-' => (HYPHEN, None),
            'A'..='Z' => {
                let letter = usize::from(character as u8 - b'A');
                (CONTROL + letter / 10, Some(letter % 10))
            }
            _ => {
                return Err(BarcodeError::Character {
                    field: "address number",
                    position,
                    character,
                })
            }
        };
        for part in [Some(first), second].into_iter().flatten() {
            if characters.len() < 7 + 13 {
                characters.push(part);
            }
        }
    }
    characters.resize(7 + 13, CONTROL + 3);
    // The characters' values are their places in the table, and the check
    // character brings their sum to a multiple of 19.
    let sum: usize = characters.iter().sum();
    characters.push((19 - sum % 19) % 19);

    let mut bars = vec![b'1', b'3'];
    for character in characters {
        bars.extend(JAPAN_CHARACTERS[character]);
    }
    bars.extend(*b"31");
    let bars = bars
        .into_iter()
        .map(|bar| match bar {
            b'1' => Bar::Full,
            b'2' => Bar::Ascender,
            b'3' => Bar::Descender,
            _ => Bar::Tracker,
        })
        .collect();
    Ok(four_state(
        FourStateBars {
            bars,
            pitch: 1200,
            width: 600,
            tracker: 1200,
            ascent: 1200,
            descent: 1200,
        },
        ClearSpace {
            left: 2000,
            right: 2000,
            above: 2000,
            below: 2000,
        },
        None,
    ))
}

/// The place in [`JAPAN_CHARACTERS`] of the hyphen, and of the first of the
/// control characters, CC1 to CC8.
const HYPHEN: usize = 10;
const CONTROL: usize = 11;

/// The manual's characters, each three bars by their numbers in it (1 long,
/// 2 long above, 3 long below, 4 timing), in the order of their check values:
/// 0 to 9, the hyphen, and CC1 to CC8.
#[rustfmt::skip]
const JAPAN_CHARACTERS: [[u8; 3]; 19] = [
    *b"144", *b"114", *b"132", *b"312", *b"123", *b"141", *b"321", *b"213", *b"231", *b"411",
    *b"414",
    *b"324", *b"342", *b"234", *b"432", *b"243", *b"423", *b"441", *b"111",
];

/// A symbol of four-state bars, with its text above the first bar.
fn four_state(bars: FourStateBars, clear_space: ClearSpace, text: Option<String>) -> Symbol {
    let modules = Modules::FourState(bars);
    let (width, _) = modules.size();
    Symbol {
        modules,
        clear_space,
        text: text
            .into_iter()
            .map(|characters| Text {
                characters,
                place: Place::Above,
                span: 0..width,
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A symbol's bars, each by the character `name` gives it.
    fn states(symbol: &Symbol, name: [char; 4]) -> String {
        let Modules::FourState(row) = &symbol.modules;
        row.bars
            .iter()
            .map(|bar| match bar {
                Bar::Full => name[0],
                Bar::Ascender => name[1],
                Bar::Descender => name[2],
                Bar::Tracker => name[3],
            })
            .collect()
    }

    /// As USPS-B-3200 writes them.
    const MAIL: [char; 4] = ['F', 'A', 'D', 'T'];
    /// As Australia Post writes them.
    const AUSTRALIA: [char; 4] = ['0', '1', '2', '3'];
    /// As Japan Post numbers them.
    const JAPAN: [char; 4] = ['1', '2', '3', '4'];

    fn texts(symbol: &Symbol) -> Vec<&str> {
        symbol
            .text
            .iter()
            .map(|text| text.characters.as_str())
            .collect()
    }

    /// USPS-B-3200's four examples (Tables 13 to 16), one of each length of
    /// routing code, and the text 2.4.3 writes for the last.
    #[test]
    fn intelligent_mail_worked_examples() {
        let examples = [
            (
                "",
                "ATTFATTDTTADTAATTDTDTATTDAFDDFADFDFTFFFFFTATFAAAATDFFTDAADFTFDTDT",
                "01 234 567094 987654321",
            ),
            (
                "01234",
                "DTTAFADDTTFTDTFTFDTDDADADAFADFATDDFTAAAFDTTADFAAATDFDTDFADDDTDFFT",
                "01 234 567094 987654321 01234",
            ),
            (
                "012345678",
                "ADFTTAFDTTTTFATTADTAAATFTFTATDAAAFDDADATATDTDTTDFDTDATADADTDFFTFA",
                "01 234 567094 987654321 01234 5678",
            ),
            (
                "01234567891",
                "AADTFFDFTDADTAADAATFDTDDAAADDTDTTDAFADADDDTFFFDDTTTADFAAADFTDAADA",
                "01 234 567094 987654321 01234 5678 91",
            ),
        ];
        for (routing, bars, text) in examples {
            let symbol = intelligent_mail("01234567094987654321", routing).expect("an example");
            assert_eq!(states(&symbol, MAIL), bars);
            assert_eq!(texts(&symbol), [text]);
        }
    }

    /// A mailer identifier that starts with 9 has nine digits (2.1.3), and the
    /// serial number the six that are left.
    #[test]
    fn a_nine_digit_mailer_identifier_is_one_field() {
        let symbol = intelligent_mail("00700912345678000042", "").expect("a tracking code");
        assert_eq!(texts(&symbol), ["00 700 912345678 000042"]);
    }

    /// The tables of Appendix E, at the entries its text and Figure 3 quote,
    /// at their ends, and as what they are: every character of their weight,
    /// once.
    #[test]
    fn the_mail_characters_are_the_published_ones() {
        let five = characters_of(5, 1287);
        for (codeword, character) in [
            (0, 31),
            (1, 7936),
            (59, 3744),
            (673, 0x1234),
            (787, 0x085C),
            (19, 0x1740),
            (1286, 496),
        ] {
            assert_eq!(five[codeword], character, "codeword {codeword}");
        }
        let two = characters_of(2, 78);
        for (codeword, character) in [(0, 3), (7, 0x1200), (14, 18), (52, 257), (77, 160)] {
            assert_eq!(two[codeword], character, "codeword 1287 + {codeword}");
        }
        for (table, ones) in [(five, 5), (two, 2)] {
            let mut characters = table;
            assert!(characters
                .iter()
                .all(|c| c.count_ones() == ones && c >> 13 == 0));
            let count = characters.len();
            characters.sort_unstable();
            characters.dedup();
            assert_eq!(characters.len(), count);
        }
    }

    /// Each of the ten characters' thirteen bits is one bar's extender.
    #[test]
    fn every_bit_of_the_mail_characters_is_one_extender() {
        let mut bits: Vec<(u8, u8)> = MAIL_BARS
            .iter()
            .flat_map(|&(below, below_bit, above, above_bit)| {
                [(below, below_bit), (above, above_bit)]
            })
            .collect();
        bits.sort_unstable();
        let every: Vec<(u8, u8)> = (b'A'..=b'J')
            .flat_map(|character| (0..13).map(move |bit| (character, bit)))
            .collect();
        assert_eq!(bits, every);
    }

    /// Diagrams 6 to 8 and 10, with the text the document prints over the
    /// barcode of Diagram 14.
    #[test]
    fn australia_post_worked_examples() {
        let none = CustomerInformation::None;
        let standard = australia_post("54516251", none, None).expect("Diagram 6");
        assert_eq!(
            states(&standard, AUSTRALIA),
            "1301011211120120021201303030220222213"
        );
        let empty = australia_post("54516251", none, Some(AustraliaPostFormat::Customer2))
            .expect("Diagram 7's first");
        assert_eq!(
            states(&empty, AUSTRALIA),
            "1312301211120120021201333333333333333310031000312313"
        );
        let characters = CustomerInformation::Characters("ABC123");
        let third = Some(AustraliaPostFormat::Customer3);
        let lettered = australia_post("54516251", characters, third).expect("Diagram 7's second");
        assert_eq!(
            states(&lettered, AUSTRALIA),
            "1320021211120120021201000001002300301302333333333333313133002021313"
        );
        let coded = australia_post("39549554", none, None).expect("Diagram 10");
        assert_eq!(
            states(&coded, AUSTRALIA),
            "1301011030121130121211331210131132213"
        );
        assert_eq!(texts(&coded), ["11 39549554 54 17 53 58"]);
        let printed = australia_post("96184209", none, None).expect("Diagram 14");
        assert_eq!(texts(&printed), ["11 96184209 32 57 38 54"]);
    }

    /// The format follows the information's bars where none is named, and a
    /// format the information does not fit is refused.
    #[test]
    fn customer_information_is_held_to_its_field() {
        let bars = |information, format| {
            australia_post("54516251", information, format).map(|symbol| states(&symbol, AUSTRALIA))
        };
        let digits = |text| CustomerInformation::Digits(text);
        let eight = bars(digits("01234567"), None).expect("sixteen bars");
        assert_eq!(eight.len(), 52);
        assert!(eight.starts_with("1312301211120120021201"));
        assert_eq!(&eight[22..38], "0001021011122021");
        let nine = bars(digits("012345678"), None).expect("eighteen bars");
        assert_eq!(nine.len(), 67);
        assert_eq!(&nine[22..53], "0001021011122021223333333333333");
        let own = [Bar::Descender; 31];
        let own = bars(CustomerInformation::Bars(&own), None).expect("a field of its own bars");
        assert_eq!(&own[22..53], "2".repeat(31));
        let too_long = |bars, holds| {
            Err(BarcodeError::TooLong {
                field: "customer information",
                bars,
                holds,
            })
        };
        assert_eq!(bars(digits("0123456789012345"), None), too_long(32, 31));
        let two = Some(AustraliaPostFormat::Customer2);
        assert_eq!(bars(digits("012345678"), two), too_long(18, 16));
        let standard = Some(AustraliaPostFormat::Standard);
        assert_eq!(bars(digits("0"), standard), too_long(2, 0));
    }

    /// The C encoding table is 64 characters, one for each triple of bars.
    #[test]
    fn every_triple_is_one_character() {
        let mut triples: Vec<u16> = ('\0'..='\u{ff}')
            .filter_map(post_character)
            .map(|bars| bars.iter().fold(0, |sum, &bar| sum * 4 + post_value(bar)))
            .collect();
        triples.sort_unstable();
        assert_eq!(triples, (0..64).collect::<Vec<u16>>());
        let named = [
            ('A', 0),
            ('Z', 0b10_10_01),
            ('0', 0b10_10_10),
            ('9', 0b11_10_10),
        ];
        for (character, value) in named {
            let bars = post_character(character).expect("a character of the table");
            let word = bars.iter().fold(0, |sum, &bar| sum * 4 + post_value(bar));
            assert_eq!(word, value, "{character}");
        }
    }

    /// The three barcodes the manual prints with their data: the check digit
    /// is 9 in the first, whose arithmetic it shows, 0 in the second and 1 in
    /// the third.
    #[test]
    fn japan_post_worked_examples() {
        let examples = [
            (
                "100-0013",
                "1-3-2-503",
                "1311414414414414411431211441431241413241414114431243243243243241131",
            ),
            (
                "100-8792",
                "",
                "1311414414423121341113243243243243243243243243243243243243243214431",
            ),
            (
                "9808691",
                "215",
                "1341123114423132141111413211414143243243243243243243243243243211431",
            ),
        ];
        for (postcode, address, bars) in examples {
            let symbol = japan_post(postcode, address).expect("an example");
            assert_eq!(states(&symbol, JAPAN), bars, "{postcode} {address}");
            assert_eq!(texts(&symbol), [""; 0]);
        }
    }

    /// The manual's two addresses that are too long: one is cut after its
    /// thirteenth character, and the other after the control code of the
    /// letter the cut falls in.
    #[test]
    fn a_long_address_number_is_cut_at_its_thirteenth_character() {
        let characters = |postcode, address| {
            let symbol = japan_post(postcode, address).expect("an address number");
            let bars = states(&symbol, JAPAN).into_bytes();
            assert_eq!(bars.len(), 67);
            assert!(bars.starts_with(b"13") && bars.ends_with(b"31"));
            bars[2..65]
                .chunks(3)
                .map(|bars| JAPAN_CHARACTERS.iter().position(|c| c == bars))
                .collect::<Option<Vec<usize>>>()
                .expect("characters of the table")
        };
        let whole = characters("064-0804", "29-1524-23-2-501");
        assert_eq!(
            whole[7..20],
            [2, 9, HYPHEN, 1, 5, 2, 4, HYPHEN, 2, 3, HYPHEN, 2, HYPHEN]
        );
        let lettered = characters("910-0067", "3-80-25J1-2B");
        assert_eq!(
            lettered[7..20],
            [3, HYPHEN, 8, 0, HYPHEN, 2, 5, CONTROL, 9, 1, HYPHEN, 2, CONTROL]
        );
        for characters in [whole, lettered] {
            assert_eq!(characters.iter().sum::<usize>() % 19, 0);
        }
    }

    /// Each field names what it refuses, by its place in what the caller gave.
    #[test]
    fn a_field_refuses_what_it_does_not_take() {
        let character = |field, position, character| {
            Err(BarcodeError::Character {
                field,
                position,
                character,
            })
        };
        let length = |field, characters, takes| {
            Err(BarcodeError::Length {
                field,
                characters,
                takes,
            })
        };
        let tracking = "01234567094987654321";
        // 2.1.3: the barcode identifier's second digit is at most 4.
        assert_eq!(
            intelligent_mail("05234567094987654321", ""),
            character("tracking code", 1, '5')
        );
        assert_eq!(
            intelligent_mail("0123456709498765432", ""),
            length("tracking code", 19, "20 digits")
        );
        assert_eq!(
            intelligent_mail(tracking, "012345"),
            length("routing code", 6, "5, 9 or 11 digits, or none")
        );
        assert_eq!(
            intelligent_mail(tracking, "0123٤"),
            character("routing code", 4, '٤')
        );
        let none = CustomerInformation::None;
        assert_eq!(
            australia_post("5451625", none, None),
            length("sorting code", 7, "8 digits")
        );
        assert_eq!(
            australia_post("54516251", CustomerInformation::Characters("A-1"), None),
            character("customer information", 1, '-')
        );
        assert_eq!(japan_post("1000-013", ""), character("postcode", 4, '-'));
        assert_eq!(japan_post("100-001", ""), length("postcode", 6, "7 digits"));
        assert_eq!(
            japan_post("1000013", "1-3a"),
            character("address number", 3, 'a')
        );
    }

    /// What each post prints of its bars' sizes, in micrometres: the least and
    /// the most of a tracker, of a bar with one extender and of a full bar, of
    /// a bar's width and of the space between two, and the barcode's length.
    #[test]
    fn the_bars_are_within_each_posts_dimensions() {
        let inches = |least: u32, most: u32| (least * 254 / 10, most * 254 / 10 + 1);
        let millimetres = |least: u32, most: u32| (least * 100, most * 100);
        let mail = intelligent_mail("01234567094987654321", "").expect("a barcode");
        let australia = australia_post("54516251", CustomerInformation::None, None);
        let japan = japan_post("1000013", "").expect("a barcode");
        let posts = [
            (
                mail,
                [
                    inches(39, 57),
                    inches(82, 111),
                    inches(125, 165),
                    inches(15, 25),
                    inches(12, 40),
                    inches(2667 + 15, 3225),
                ],
            ),
            (
                australia.expect("a barcode"),
                [
                    millimetres(10, 16),
                    millimetres(26, 37),
                    millimetres(42, 58),
                    millimetres(4, 6),
                    millimetres(4, 7),
                    millimetres(370, 422),
                ],
            ),
            // At 10 points; the length is 66 pitches of 0.95 to 1.30 mm and a
            // bar.
            (
                japan,
                [
                    (1050, 1350),
                    (2225, 2475),
                    (3400, 3600),
                    (500, 700),
                    (450, 600),
                    (66 * 950 + 500, 66 * 1300 + 700),
                ],
            ),
        ];
        for (symbol, ranges) in posts {
            let Modules::FourState(row) = &symbol.modules;
            let measures = [
                row.tracker,
                row.tracker + row.ascent,
                row.tracker + row.ascent + row.descent,
                row.width,
                row.pitch - row.width,
                symbol.modules.size().0,
            ];
            for (measure, (least, most)) in measures.into_iter().zip(ranges) {
                assert!(
                    (least..=most).contains(&measure),
                    "{measure}: {least} to {most}"
                );
            }
            assert_eq!(row.ascent, row.descent);
        }
    }
}
