//! What the `style` of an element of a rich text declares, where the cascade does not
//! take it as it is written: the `font` shorthand, and how wide a face is asked for.

use tinker_pdf_css::parser::{component_values, ComponentValue};
use tinker_pdf_css::property::{
    parse_declaration, serialize, Defaulting, FontFamily, Parsed, Property,
};
use tinker_pdf_css::tokenizer::{tokenize, Token};

use super::FontStretch;

/// What `font` is short for, but for how wide the face is (CSS 2.2 15.8).
const LONGHANDS: [&str; 6] = [
    "font-style",
    "font-variant",
    "font-weight",
    "font-size",
    "line-height",
    "font-family",
];

/// The fonts of a user interface, which `font` can name and a document has none of.
const OF_AN_INTERFACE: [&str; 6] = [
    "caption",
    "icon",
    "menu",
    "message-box",
    "small-caption",
    "status-bar",
];

/// How wide a face a style asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stretched {
    To(FontStretch),
    /// As wide as is asked for round the element.
    Inherited,
}

/// A style, read for what the cascade does not take as it is written.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Declared {
    /// What to declare ahead of the style: what its `font` says, by the properties that it
    /// is short for, where no other declaration of the style says otherwise. Each is
    /// important, for the style to be read as if `font` were in the place of them.
    pub(super) ahead: String,
    pub(super) stretch: Option<Stretched>,
    /// The property of each declaration that is not honoured.
    pub(super) unsupported: Vec<String>,
    /// The property of each declaration that cannot be read, or what is there where there
    /// is no property.
    pub(super) unreadable: Vec<String>,
    /// The property of each declaration that the cascade counts as one that it does not
    /// know, or not at its value, whatever comes of it here.
    pub(super) counted: Vec<String>,
}

/// What holds of one of the properties that `font` sets.
#[derive(Clone, Debug, Default)]
struct Held {
    /// What a `font` says of it, where that is what holds.
    by_font: Option<String>,
    important: bool,
}

impl Held {
    /// Has it be what `by_font` says, or a declaration of its own, where nothing important
    /// is in the way.
    fn set(&mut self, by_font: Option<String>, important: bool) {
        if important || !self.important {
            *self = Held { by_font, important };
        }
    }
}

impl Declared {
    pub(super) fn of(style: &str) -> Declared {
        let mut out = Declared::default();
        let mut held: [Held; 6] = Default::default();
        let mut stretch_is_important = false;
        let values = component_values(tokenize(style));
        for one in values.split(|value| value.token() == Some(&Token::Semicolon)) {
            if one.iter().all(ComponentValue::is_whitespace) {
                continue;
            }
            let Some((name, value, important)) = declaration(one) else {
                out.unreadable.push(serialize(one));
                continue;
            };
            let parsed = parse_declaration(&name, value);
            if matches!(parsed, Parsed::Unsupported { .. } | Parsed::Unknown) {
                out.counted.push(name.clone());
            }
            let mut stretch_to = |out: &mut Declared, stretch| {
                if important || !stretch_is_important {
                    out.stretch = Some(stretch);
                    stretch_is_important = important;
                }
            };
            match name.as_str() {
                "font" => match Font::read(value) {
                    Some(font) => {
                        for (held, value) in held.iter_mut().zip(font.longhands) {
                            if let Some(value) = value {
                                held.set(Some(value), important);
                            }
                        }
                        stretch_to(&mut out, font.stretch);
                    }
                    None if is_of_an_interface(value) => out.unsupported.push(name),
                    None => out.unreadable.push(name),
                },
                "font-stretch" => match word(value).and_then(|word| stretched(&word)) {
                    Some(stretch) => stretch_to(&mut out, stretch),
                    None => out.unsupported.push(name),
                },
                // A span that is a run of spaces, which it has as no-break spaces: it is
                // drawn as one, and so is what it says.
                "xfa-spacerun" if parsed == Parsed::Unknown => {}
                _ => match parsed {
                    Parsed::Known(_) | Parsed::Defaulted { .. } => {
                        if let Some(at) = LONGHANDS.iter().position(|of_font| *of_font == name) {
                            held[at].set(None, important);
                        }
                    }
                    // What it is a property of is generated boxes, and this is of an element.
                    Parsed::Content(_) => {}
                    Parsed::Unsupported { .. } | Parsed::Unknown => out.unsupported.push(name),
                    Parsed::Invalid => out.unreadable.push(name),
                },
            }
        }
        for (name, held) in LONGHANDS.into_iter().zip(held) {
            if let Some(value) = held.by_font {
                out.ahead += &format!("{name}:{value}!important;");
            }
        }
        out
    }
}

/// The property of a declaration, in small letters, its value, and whether it is important:
/// `None` where there is no name with a colon after it (`css-syntax-3` 5.4.4).
fn declaration(one: &[ComponentValue]) -> Option<(String, &[ComponentValue], bool)> {
    let start = one.iter().position(|value| !value.is_whitespace())?;
    let Some(Token::Ident(name)) = one[start].token() else {
        return None;
    };
    let rest = &one[start + 1..];
    let colon = rest.iter().position(|value| !value.is_whitespace())?;
    if rest[colon].token() != Some(&Token::Colon) {
        return None;
    }
    let value = &rest[colon + 1..];
    let mut said = (0..value.len())
        .rev()
        .filter(|at| !value[*at].is_whitespace());
    let mark = match (said.next(), said.next()) {
        (Some(last), Some(before))
            if word(&value[last..=last]).as_deref() == Some("important")
                && value[before].token() == Some(&Token::Delim('!')) =>
        {
            Some(before)
        }
        _ => None,
    };
    let value = &value[..mark.unwrap_or(value.len())];
    Some((name.to_ascii_lowercase(), value, mark.is_some()))
}

/// The one word that a value is, in small letters.
fn word(value: &[ComponentValue]) -> Option<String> {
    let mut parts = value.iter().filter(|part| !part.is_whitespace());
    let (Some(Token::Ident(word)), None) = (parts.next()?.token(), parts.next()) else {
        return None;
    };
    Some(word.to_ascii_lowercase())
}

fn is_of_an_interface(value: &[ComponentValue]) -> bool {
    word(value).is_some_and(|word| OF_AN_INTERFACE.contains(&word.as_str()))
}

/// How wide a face one word asks for: the property inherits, and is `normal` at first.
fn stretched(word: &str) -> Option<Stretched> {
    Some(match Defaulting::from_name(word) {
        Some(Defaulting::Initial) => Stretched::To(FontStretch::Normal),
        Some(_) => Stretched::Inherited,
        None => Stretched::To(FontStretch::from_keyword(word)?),
    })
}

/// What a `font` says.
struct Font {
    /// The value of each of [`LONGHANDS`] that it sets.
    longhands: [Option<String>; 6],
    stretch: Stretched,
}

/// A `font` as far as it is read.
#[derive(Default)]
struct Parts {
    /// The style, the variant and the weight.
    keywords: [Option<String>; 3],
    stretch: Option<FontStretch>,
}

impl Font {
    /// Reads the value of a `font` (CSS 2.2 15.8), whose parts 12.7.3.4 has in the order of
    /// the style, the weight, the size and the family. The size is read after the family
    /// as well, where some of what writes rich text has it, and what is missing of the size
    /// and the family is as it is without the declaration.
    fn read(value: &[ComponentValue]) -> Option<Font> {
        if let Some(word) = word(value).filter(|word| Defaulting::from_name(word).is_some()) {
            return Some(Font {
                stretch: stretched(&word)?,
                longhands: core::array::from_fn(|_| Some(word.clone())),
            });
        }
        if is_of_an_interface(value) {
            return None;
        }
        let said = value.iter().filter(|part| !part.is_whitespace()).cloned();
        let said: Vec<ComponentValue> = said.collect();
        let mut parts = Parts::default();
        let rest = parts.take(&said);
        let is_measure = |part: &ComponentValue| {
            let token = part.token();
            matches!(token, Some(Token::Dimension { .. } | Token::Percentage(_)))
        };
        let size_word = || {
            let first = rest.first().and_then(|first| reads("font-size", first));
            first.is_some().then_some(0)
        };
        let at = rest.iter().position(is_measure).or_else(size_word);
        let (before, size, after) = match at {
            Some(at) => (&rest[..at], Some(&rest[at]), &rest[at + 1..]),
            None => (rest, None, &rest[rest.len()..]),
        };
        let size = match size {
            Some(size) => Some(reads("font-size", size)?),
            None => None,
        };
        let (height, after) = match after {
            [slash, height, after @ ..] if slash.token() == Some(&Token::Delim('/')) => {
                (reads("line-height", height)?, after)
            }
            _ => ("normal".to_owned(), after),
        };
        let family = match before {
            [] => after,
            _ if parts.take(after).is_empty() => before,
            _ => return None,
        };
        if said.is_empty() {
            return None;
        }
        let family = match family {
            [] => None,
            _ => Some(families(family)?),
        };
        let or_normal = |value: Option<String>| Some(value.unwrap_or("normal".to_owned()));
        let [style, variant, weight] = parts.keywords.map(or_normal);
        Some(Font {
            longhands: [style, variant, weight, size, Some(height), family],
            stretch: Stretched::To(parts.stretch.unwrap_or_default()),
        })
    }
}

impl Parts {
    /// Reads the keywords that `said` begins with, in whatever order they are, and gives
    /// what is after them.
    fn take<'a>(&mut self, said: &'a [ComponentValue]) -> &'a [ComponentValue] {
        let others = said.iter().position(|part| !self.is_one(part));
        &said[others.unwrap_or(said.len())..]
    }

    /// Reads `part` if it is a keyword of the style, the variant, the weight or the width.
    fn is_one(&mut self, part: &ComponentValue) -> bool {
        let spelled = word(core::slice::from_ref(part));
        // Any of the four is `normal` where it is not said.
        if spelled.as_deref() == Some("normal") {
            return true;
        }
        for (said, property) in self.keywords.iter_mut().zip(LONGHANDS) {
            if said.is_none() {
                *said = reads(property, part);
                if said.is_some() {
                    return true;
                }
            }
        }
        if self.stretch.is_none() {
            self.stretch = spelled.and_then(|word| FontStretch::from_keyword(&word));
            return self.stretch.is_some();
        }
        false
    }
}

/// `part` as a value of `property`, where it is one.
fn reads(property: &str, part: &ComponentValue) -> Option<String> {
    let part = core::slice::from_ref(part);
    matches!(parse_declaration(property, part), Parsed::Known(_)).then(|| serialize(part))
}

/// The families that `said` names, as `font-family` has them.
fn families(said: &[ComponentValue]) -> Option<String> {
    let Parsed::Known(properties) = parse_declaration("font-family", said) else {
        return None;
    };
    let families = properties.into_iter().find_map(|property| match property {
        Property::FontFamily(families) => Some(families),
        _ => None,
    })?;
    let written: Vec<String> = families.iter().map(written).collect();
    Some(written.join(","))
}

/// A family as a style sheet has it.
pub(super) fn written(family: &FontFamily) -> String {
    let FontFamily::Named(name) = family else {
        return super::keyword_of(family).to_owned();
    };
    let mut out = String::from("\"");
    for c in name.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if c.is_control() => out += &format!("\\{:x} ", u32::from(c)),
            _ => out.push(c),
        }
    }
    out + "\""
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ahead(style: &str) -> String {
        Declared::of(style).ahead
    }

    /// The parts of a `font` in the order of 12.7.3.4, in others that CSS has, and with the
    /// size after the family.
    #[test]
    fn a_font_is_read_by_what_it_is_short_for() {
        let plain = "font-style:normal!important;font-variant:normal!important;";
        for (style, expected) in [
            (
                "font: 18pt Arial",
                "font-weight:normal!important;font-size:18pt!important;\
                 line-height:normal!important;font-family:\"Arial\"!important;",
            ),
            (
                "font: Helvetica,sans-serif 12.0pt",
                "font-weight:normal!important;font-size:12pt!important;\
                 line-height:normal!important;font-family:\"Helvetica\",sans-serif!important;",
            ),
            (
                "FONT:bold 10px/1.5 'Times New Roman', serif",
                "font-weight:bold!important;font-size:10px!important;\
                 line-height:1.5!important;font-family:\"Times New Roman\",serif!important;",
            ),
            (
                "font: 600 medium Trebuchet MS",
                "font-weight:600!important;font-size:medium!important;\
                 line-height:normal!important;font-family:\"Trebuchet MS\"!important;",
            ),
            (
                "font: Arial Narrow 9pt bold",
                "font-weight:bold!important;font-size:9pt!important;\
                 line-height:normal!important;font-family:\"Arial Narrow\"!important;",
            ),
            // Neither of the two that CSS has to have, and what is said holds.
            (
                "font: bold",
                "font-weight:bold!important;line-height:normal!important;",
            ),
            (
                "font: Courier",
                "font-weight:normal!important;line-height:normal!important;\
                 font-family:\"Courier\"!important;",
            ),
        ] {
            assert_eq!(ahead(style), format!("{plain}{expected}"), "{style}");
        }
        assert_eq!(
            ahead("font: italic small-caps 700 12pt \"A\\\"b\\\\c\""),
            "font-style:italic!important;font-variant:small-caps!important;\
             font-weight:700!important;font-size:12pt!important;\
             line-height:normal!important;font-family:\"A\\\"b\\\\c\"!important;"
        );
        let inherited = ahead("font: inherit");
        assert_eq!(inherited.matches(":inherit!important;").count(), 6);
    }

    /// The later of a `font` and a property that it is short for holds, and an important one
    /// before either.
    #[test]
    fn a_font_is_held_to_its_place_among_the_others() {
        assert!(!ahead("font: 12pt Arial; font-size: 10pt").contains("font-size"));
        assert!(ahead("font-size: 10pt; font: 12pt Arial").contains("font-size:12pt"));
        assert!(!ahead("font-size: 10pt !important; font: 12pt Arial").contains("font-size"));
        let both = ahead("font: 12pt A !important; font: 9pt B; font-size: 1pt");
        assert!(
            both.contains("font-size:12pt") && both.contains("\"A\""),
            "{both}"
        );
        // What is not read does not hold.
        assert!(ahead("font: 12pt Arial; font-size: big").contains("font-size:12pt"));
        assert_eq!(ahead("color: red"), "");
    }

    #[test]
    fn a_face_is_as_wide_as_the_style_asks() {
        let stretch = |style: &str| Declared::of(style).stretch;
        let to = |stretch| Some(Stretched::To(stretch));
        assert_eq!(stretch("color: red"), None);
        assert_eq!(
            stretch("font-stretch:condensed"),
            to(FontStretch::Condensed)
        );
        assert_eq!(
            stretch("font-stretch:Ultra-Expanded"),
            to(FontStretch::UltraExpanded)
        );
        assert_eq!(stretch("font-stretch:inherit"), Some(Stretched::Inherited));
        assert_eq!(stretch("font-stretch:initial"), to(FontStretch::Normal));
        assert_eq!(
            stretch("font: semi-condensed 9pt A"),
            to(FontStretch::SemiCondensed)
        );
        // A `font` that does not say is one that is `normal`.
        assert_eq!(
            stretch("font-stretch:condensed;font: 9pt A"),
            to(FontStretch::Normal)
        );
        let important = "font-stretch:condensed!important;font: 9pt A";
        assert_eq!(stretch(important), to(FontStretch::Condensed));
        assert_eq!(
            Declared::of("font-stretch: 80%").unsupported,
            ["font-stretch"]
        );
    }

    #[test]
    fn what_is_not_honoured_is_told_from_what_cannot_be_read() {
        let of = Declared::of(
            "xfa-spacerun:yes; tab-stops: 12pt; color: red; font-size: big thing; nothing; \
             font: caption; font: 12pt 13pt; font-size: 12; text-decoration: word",
        );
        // A size of twelve is one that CSS has a unit for, and a rich text states none of.
        let unsupported = ["tab-stops", "font", "font-size", "text-decoration"];
        assert_eq!(of.unsupported, unsupported);
        assert_eq!(of.unreadable, ["font-size", "nothing", "font"]);
        assert_eq!(of.ahead, "");
        assert!(of.counted.contains(&"xfa-spacerun".to_owned()));
    }
}
