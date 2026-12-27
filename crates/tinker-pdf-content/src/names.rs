//! The resources operators name (7.8.3): which of an operation's operands names
//! one, and in which sub-dictionary, so that an editor drawing an operation
//! under other resources knows what to look up and what to write
//! (`docs/design/page-objects.md`, "An edit list").

use core::ops::Range;
use std::collections::BTreeSet;

use crate::device::{Device, Operation, PathSegment};
use crate::interpret::{interpret, FontSource, MaskGroup};
use crate::state::{GraphicsState, Matrix};
use crate::tokenizer::{Token, Tokenizer};

/// The resource an operation names, as the sub-dictionary of 7.8.3's Table 33 it
/// is in and the place of its name among `operands`. `None` for an operator that
/// names none, one whose operand is no name, and a colour space chosen by a name
/// 8.6.8 gives it without a resource.
///
/// An inline image's colour space is named inside the image
/// ([`inline_color_space`]).
#[must_use]
pub fn named_resource(operator: &[u8], operands: &[Token]) -> Option<(&'static [u8], usize)> {
    let last = operands.len().checked_sub(1)?;
    let before = last.checked_sub(1);
    let (category, at): (&'static [u8], usize) = match operator {
        b"Do" => (b"XObject", last),
        b"gs" => (b"ExtGState", last),
        b"sh" => (b"Shading", last),
        b"Tf" => (b"Font", before?),
        b"cs" | b"CS" => (b"ColorSpace", last),
        b"scn" | b"SCN" => (b"Pattern", last),
        // 14.6.2: the tag first, which is no resource.
        b"BDC" | b"DP" => (b"Properties", before.map(|_| last)?),
        _ => return None,
    };
    match operands.get(at)? {
        Token::Name(name) if category == b"ColorSpace" && is_device_space(name) => None,
        Token::Name(_) => Some((category, at)),
        _ => None,
    }
}

/// Every resource `content` names of what `fonts` has as it runs, by the
/// sub-dictionary each is in: what a stream that brings no resources of its own
/// (8.10.1) takes from whatever runs it. The names in a form, a mask's group or
/// a glyph's procedure it runs are among them where that brings none either, and
/// resources of its own where it does.
#[must_use]
pub fn resources_named<F: FontSource>(
    content: &[u8],
    fonts: &F,
) -> BTreeSet<(&'static [u8], Vec<u8>)> {
    let mut device = Named {
        fonts,
        apart: Vec::new(),
        names: BTreeSet::new(),
    };
    interpret(content, Matrix::IDENTITY, &mut device, fonts);
    device.names
}

/// What hears each name, for [`resources_named`].
struct Named<'f, F> {
    fonts: &'f F,
    /// Of each stream that says it runs in another, outermost first, whether
    /// resources of its own, or of one of those around it, are what it names.
    apart: Vec<bool>,
    names: BTreeSet<(&'static [u8], Vec<u8>)>,
}

impl<F> Named<'_, F> {
    fn is_apart(&self) -> bool {
        self.apart.last() == Some(&true)
    }

    fn enter(&mut self, own: bool) {
        self.apart.push(own || self.is_apart());
    }
}

impl<F: FontSource> Device for Named<'_, F> {
    fn reads_operations(&self) -> bool {
        true
    }

    fn operation(&mut self, operation: &Operation<'_>, _state: &GraphicsState) {
        if !self.is_apart() {
            self.names.extend(named_by(operation));
        }
    }

    fn begin_form(&mut self, _id: u64, name: &[u8]) -> bool {
        self.enter(self.fonts.form_scope(name).is_some());
        true
    }

    fn end_form(&mut self, _id: u64) {
        self.apart.pop();
    }

    fn begin_soft_mask(
        &mut self,
        mask: &MaskGroup,
        _bbox: &[PathSegment],
        _state: &GraphicsState,
    ) -> bool {
        self.enter(self.fonts.mask_scope(mask.form.stream).is_some());
        true
    }

    fn end_soft_mask(&mut self) {
        self.apart.pop();
    }

    // Said only of one whose font brings resources.
    fn begin_type3_glyph(&mut self, _font: u64) {
        self.enter(true);
    }

    fn end_type3_glyph(&mut self) {
        self.apart.pop();
    }
}

/// The resource `operation` names, by the sub-dictionary it is in: that of
/// [`named_resource`], or the colour space of an inline image
/// ([`inline_color_space`]).
#[must_use]
pub fn named_by(operation: &Operation<'_>) -> Option<(&'static [u8], Vec<u8>)> {
    if operation.operator == b"BI" {
        let (_, space) = inline_color_space(operation.written)?;
        return Some((b"ColorSpace", space));
    }
    let (category, at) = named_resource(operation.operator, operation.operands)?;
    match operation.operands.get(at) {
        Some(Token::Name(name)) => Some((category, name.clone())),
        _ => None,
    }
}

/// Whether a colour space of this name is chosen without a resource: the device
/// spaces, and a pattern space that states no other (8.6.3, 8.6.8).
#[must_use]
pub fn is_device_space(name: &[u8]) -> bool {
    matches!(
        name,
        b"DeviceGray" | b"DeviceRGB" | b"DeviceCMYK" | b"Pattern"
    )
}

/// The colour space an inline image names, and where in `image`, its operation
/// from what leads its `BI` to its `EI`, the name is written; `None` where it
/// names none, or by one of the abbreviations 8.9.7 has for the device spaces.
#[must_use]
pub fn inline_color_space(image: &[u8]) -> Option<(Range<usize>, Vec<u8>)> {
    let mut tokens = Tokenizer::new(image);
    let begins = |token: Token| token == Token::Operator(b"BI".to_vec());
    while !begins(tokens.next_token()?) {}
    let mut nested = 0usize;
    // Whether the token next read is a key, and is `/CS`'s value.
    let (mut key, mut space) = (true, false);
    loop {
        let from = tokens.position();
        let token = tokens.next_token()?;
        match token {
            Token::Operator(_) => return None,
            Token::ArrayOpen | Token::DictOpen => nested += 1,
            Token::ArrayClose | Token::DictClose => nested = nested.saturating_sub(1),
            Token::Name(name) if nested == 0 && space => {
                let named = !is_device_space(&name) && !matches!(&*name, b"G" | b"RGB" | b"CMYK");
                return named.then(|| (from..tokens.position(), name));
            }
            Token::Name(name) if nested == 0 && key => {
                space = matches!(name.as_slice(), b"CS" | b"ColorSpace");
                key = false;
                continue;
            }
            _ => {}
        }
        if nested == 0 {
            (key, space) = (true, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interpret::{Form, SoftMask, StateParameters, Type3Glyph};
    use std::sync::Arc;

    /// Forms, masks and Type 3 fonts whose streams bring resources of their own
    /// (`Own…`) and ones whose streams do not.
    struct Source;

    impl FontSource for Source {
        fn decode(&self, _: &[u8], bytes: &[u8]) -> Vec<(u32, String, f64)> {
            let shown = |byte: &u8| (u32::from(*byte), String::new(), 500.0);
            bytes.iter().map(shown).collect()
        }
        fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
            (0.0, 880.0, -1000.0)
        }
        fn form(&self, name: &[u8]) -> Option<Form> {
            let (content, stream): (&[u8], u64) = match name {
                b"Fm" => (b"/In gs /GS1 gs /Deep Do /Own Do /After gs", 9),
                b"Deep" => (b"BI /W 1 /H 1 /CS /Cs2 ID x EI", 10),
                b"Own" => (b"/Theirs gs /Fm Do", 11),
                b"G" => (b"/OfG cs", 12),
                b"OwnG" => (b"/OfOwnG cs", 13),
                _ => return None,
            };
            Some(Form {
                content: content.to_vec(),
                matrix: Matrix::IDENTITY,
                bbox: None,
                group: None,
                stream,
            })
        }
        fn form_scope(&self, name: &[u8]) -> Option<Arc<Source>> {
            (name == b"Own").then(|| Arc::new(Source))
        }
        fn mask_scope(&self, stream: u64) -> Option<Arc<Source>> {
            (stream == 13).then(|| Arc::new(Source))
        }
        fn type3_scope(&self, font: u64) -> Option<Arc<Source>> {
            (font == 2).then(|| Arc::new(Source))
        }
        fn type3_glyph(&self, font: &[u8], _code: u32) -> Option<Type3Glyph> {
            let (content, font): (&[u8], u64) = match font {
                b"T3" => (b"500 0 d0 /OfT3 gs", 1),
                b"OwnT3" => (b"500 0 d0 /OfOwnT3 gs", 2),
                _ => return None,
            };
            Some(Type3Glyph {
                content: content.to_vec(),
                matrix: Matrix::scale(0.001, 0.001),
                stream: 20 + font,
                font,
            })
        }
        fn ext_g_state(&self, name: &[u8]) -> Option<Arc<StateParameters>> {
            let group = match name {
                b"Mask" => b"G".as_slice(),
                b"OwnMask" => b"OwnG",
                _ => return None,
            };
            Some(Arc::new(StateParameters {
                soft_mask: Some(SoftMask::Group(Box::new(MaskGroup {
                    form: self.form(group)?,
                    luminosity: true,
                    backdrop: None,
                    backdrop_ink: None,
                    transfer: None,
                    transfer_function: None,
                }))),
                ..StateParameters::default()
            }))
        }
    }

    fn named(content: &str) -> Vec<String> {
        let names = resources_named(content.as_bytes(), &Source).into_iter();
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        names
            .map(|(category, name)| format!("{} {}", text(category), text(&name)))
            .collect()
    }

    /// What a stream names, each once, by its category; and what the streams it
    /// runs do that bring no resources: the names of one that brings its own are
    /// its own, and so are those of what it runs in turn.
    #[test]
    fn a_stream_says_what_it_names() {
        let content = "/GS1 gs /GS1 gs /DeviceRGB cs BI /W 1 /H 1 /CS /Cs1 ID x EI /Gone";
        assert_eq!(named(content), ["ColorSpace Cs1", "ExtGState GS1"]);
        let inside = [
            "ColorSpace Cs2",
            "ExtGState After",
            "ExtGState GS1",
            "ExtGState In",
            "XObject Deep",
            "XObject Fm",
            "XObject Own",
        ];
        assert_eq!(named("/Fm Do"), inside);
        assert_eq!(named("/Own Do /GS2 gs"), ["ExtGState GS2", "XObject Own"]);
        for (content, names) in [
            ("/Mask gs", ["ColorSpace OfG", "ExtGState Mask"].as_slice()),
            ("/OwnMask gs", &["ExtGState OwnMask"]),
            ("BT /T3 9 Tf (a) Tj ET", &["ExtGState OfT3", "Font T3"]),
            ("BT /OwnT3 9 Tf (a) Tj ET", &["Font OwnT3"]),
        ] {
            assert_eq!(named(content), names, "{content}");
        }
    }

    fn operation(content: &[u8]) -> (Vec<u8>, Vec<Token>) {
        let mut tokens = Tokenizer::new(content);
        let mut all: Vec<Token> = std::iter::from_fn(|| tokens.next_token()).collect();
        let Some(Token::Operator(operator)) = all.pop() else {
            panic!("an operator");
        };
        (operator, all)
    }

    /// Each operator that names a resource, by the sub-dictionary it is in; and
    /// the names that are none.
    #[test]
    fn an_operator_names_its_resource() {
        for (content, category, name) in [
            ("/Im0 Do", "XObject", "Im0"),
            ("/GS1 gs", "ExtGState", "GS1"),
            ("/Sh1 sh", "Shading", "Sh1"),
            ("/F0 12 Tf", "Font", "F0"),
            ("/Cs1 cs", "ColorSpace", "Cs1"),
            ("/Cs1 CS", "ColorSpace", "Cs1"),
            ("0.5 0 /P1 scn", "Pattern", "P1"),
            ("/P1 SCN", "Pattern", "P1"),
            ("/OC /MC0 BDC", "Properties", "MC0"),
            ("/Mark /MC1 DP", "Properties", "MC1"),
        ] {
            let (operator, operands) = operation(content.as_bytes());
            let (found, at) = named_resource(&operator, &operands).expect(content);
            assert_eq!(found, category.as_bytes(), "{content}");
            assert_eq!(operands[at], Token::Name(name.into()), "{content}");
        }
        for content in [
            "/DeviceRGB cs",
            "/Pattern CS",
            "0.5 scn",
            "/Span BMC",
            "/Span << /MCID 0 >> BDC",
            "/Span BDC",
            "12 Tf",
            "Do",
            "/Perceptual ri",
        ] {
            let (operator, operands) = operation(content.as_bytes());
            assert_eq!(named_resource(&operator, &operands), None, "{content}");
        }
    }

    /// An inline image's own colour space, wherever it stands among the entries,
    /// and none where the image names a device space, writes an array or has no
    /// such entry.
    #[test]
    fn an_inline_image_names_its_colour_space() {
        for (image, name) in [
            ("\n BI /W 1 /H 1 /CS /Cs1 /BPC 8 ID x EI", Some("Cs1")),
            ("BI /ColorSpace/A#20B ID x EI", Some("A B")),
            ("BI /DP << /CS /No >> /CS /Yes ID x EI", Some("Yes")),
            ("BI /D [1 0] /CS /Cs1 ID x EI", Some("Cs1")),
            ("BI /F /CS /W 1 ID x EI", None),
            ("BI /CS /RGB ID x EI", None),
            ("BI /CS /DeviceGray ID x EI", None),
            ("BI /CS [/I /RGB 1 <00>] ID x EI", None),
            ("BI /W 1 ID /CS /Cs1 EI", None),
            ("BI /CS", None),
        ] {
            let found = inline_color_space(image.as_bytes());
            let found_name = found.as_ref().map(|(_, name)| name.as_slice());
            assert_eq!(found_name, name.map(str::as_bytes), "{image}");
            if let Some((at, _)) = found {
                // Written over, the image names the other and nothing else is
                // changed.
                let renamed = [&image[..at.start], " /Other", &image[at.end..]].concat();
                let (_, now) = inline_color_space(renamed.as_bytes()).expect("a name");
                assert_eq!(now, b"Other", "{image}");
            }
        }
    }
}
