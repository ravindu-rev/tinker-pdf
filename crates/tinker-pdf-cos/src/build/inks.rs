//! What PDF 2.0 has an output intent say beside its profile (ISO 32000-2, Table 401): a
//! profile that the document does not hold, how the inks are laid over one another, and what
//! each of them looks like.
//!
//! The keys and what each may hold are the object-grammar model's, at `0983c7d`
//! (`OutputIntents`, `DestOutputProfileRef`, `DeviceNMixingHints`, `Solidities`,
//! `DictionaryOfFunctions` and `SpectralData`). What the mixing hints mean is ISO 32000-1's
//! Table 73, by which a `/DeviceN` space has them; that a profile is to be had by a URL
//! specification is the approved erratum 482's, at `d9b2519`.

use std::collections::BTreeSet;

use tinker_pdf_crypto::sha2::sha256;

use super::stream::Pages;
use super::{DocumentBuilder, Function, NewOutputIntent};
use crate::dest::uri_of;
use crate::limits::{MAX_ARRAY_LEN, MAX_DICT_ENTRIES};
use crate::name::Name;
use crate::object::{Dict, Object, PdfString};
use crate::text_string::encode_text_string;
use crate::write::StreamData;

/// A destination profile that the document does not hold, by what tells it from others: an
/// output intent's `/DestOutputProfileRef` (ISO 32000-2, Table 402).
///
/// A press whose profile is a large file that the printer has already:
///
/// ```
/// use tinker_pdf_cos::{DocumentBuilder, NewOutputIntent, ProfileReference};
///
/// let theirs = ProfileReference {
///     name: Some("Offset, coated paper".to_string()),
///     colour_space: Some(b"CMYK".to_vec()),
///     urls: vec!["https://example.org/profiles/coated.icc".to_string()],
///     ..ProfileReference::default()
/// };
/// assert!(theirs.is_writable() && !ProfileReference::default().is_writable());
///
/// let press = NewOutputIntent::new(b"GTS_PDFX", "Custom").by_reference(theirs);
/// let mut builder = DocumentBuilder::with_version(2, 0);
/// builder.add_page(200.0, 100.0, |page| assert!(page.output_intent(press)));
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileReference {
    /// `/CheckSum`, its bytes.
    pub checksum: Option<Vec<u8>>,
    /// `/ColorantTable`: the inks of the profile's device.
    pub colorants: Vec<String>,
    /// `/ICCVersion`, its bytes.
    pub icc_version: Option<Vec<u8>>,
    /// `/ProfileCS`: the profile's colour space, its bytes.
    pub colour_space: Option<Vec<u8>>,
    /// `/ProfileName`.
    pub name: Option<String>,
    /// `/URLs`: where the profile is to be had. What is no URI is written as the one it stands
    /// for ([`uri_of`]).
    pub urls: Vec<String>,
}

impl ProfileReference {
    /// Whether it says anything, and nothing that cannot be written: an ink without a name, or
    /// an address that [`uri_of`] has no URI for.
    #[must_use]
    pub fn is_writable(&self) -> bool {
        *self != ProfileReference::default()
            && self.colorants.len() <= MAX_ARRAY_LEN
            && self.urls.len() <= MAX_ARRAY_LEN
            && self.colorants.iter().all(|ink| is_name(ink))
            && self.urls.iter().all(|url| uri_of(url).is_some())
    }
}

/// How inks are laid over one another where what is printed of them is reckoned (ISO 32000-1,
/// Table 73): an output intent's `/MixingHints`.
///
/// An ink by the name of `Default` stands for every ink that a list does not name.
///
/// A silver that covers what it is printed on, and is printed after the black:
///
/// ```
/// use tinker_pdf_cos::{DocumentBuilder, MixingHints, NewOutputIntent, Solidity};
///
/// let opaque = Solidity { colorant: "Silver".to_string(), solidity: 1.0 };
/// let mut hints = MixingHints { solidities: vec![opaque], ..MixingHints::default() };
/// assert!(!hints.is_writable(), "in which order the inks are laid is not said");
/// hints.printing_order = vec!["Black".to_string(), "Silver".to_string()];
/// assert!(hints.is_writable());
///
/// let press = NewOutputIntent::new(b"GTS_PDFX", "Custom").mixing(hints);
/// let mut builder = DocumentBuilder::with_version(2, 0);
/// builder.add_page(200.0, 100.0, |page| assert!(page.output_intent(press)));
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MixingHints {
    /// `/Solidities`: how much of what is beneath an ink it hides.
    pub solidities: Vec<Solidity>,
    /// `/PrintingOrder`: the inks as they are laid down, the first first. It is required where
    /// there are solidities.
    pub printing_order: Vec<String>,
    /// `/DotGain`: how much the dots of an ink grow in print.
    pub dot_gains: Vec<DotGain>,
}

/// How much of what is beneath an ink it hides ([`MixingHints::solidities`]).
///
/// How much there is to be seen of a colour with an ink over it:
///
/// ```
/// use tinker_pdf_cos::Solidity;
///
/// let ink = |colorant: &str, solidity| Solidity { colorant: colorant.to_string(), solidity };
/// let inks = [ink("Silver", 1.0), ink("Default", 0.0), ink("Pastel", 0.5)];
/// let seen = |over: &str| {
///     let own = inks.iter().find(|ink| ink.colorant == over);
///     let own = own.or_else(|| inks.iter().find(|ink| ink.colorant == "Default"));
///     own.map_or(1.0, |ink| 1.0 - ink.solidity)
/// };
/// assert_eq!((seen("Silver"), seen("Pastel"), seen("Cyan")), (0.0, 0.5, 1.0));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Solidity {
    /// The ink.
    pub colorant: String,
    /// From 0, for one that hides nothing, to 1, for one that hides all.
    pub solidity: f64,
}

/// How much the dots of an ink grow as it spreads in the paper ([`MixingHints::dot_gains`]).
///
/// How dark a tint of forty parts in a hundred is printed, off a curve of five values:
///
/// ```
/// use tinker_pdf_cos::{DotGain, MixingHints};
///
/// let black = DotGain { colorant: "Black".to_string(), curve: vec![0.0, 0.35, 0.66, 0.86, 1.0] };
/// let printed = |tint: f64| {
///     let place = tint * (black.curve.len() - 1) as f64;
///     let (from, to) = (black.curve[place as usize], black.curve[place.ceil() as usize]);
///     from + (to - from) * place.fract()
/// };
/// assert!((printed(0.4) - 0.536).abs() < 1e-9);
///
/// let hints = MixingHints { dot_gains: vec![black], ..MixingHints::default() };
/// assert!(hints.is_writable());
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct DotGain {
    /// The ink.
    pub colorant: String,
    /// What is printed of as many tints as there are values, evenly apart from none of the ink
    /// to all of it, each from 0 to 1; and what is between two tints is between their values.
    pub curve: Vec<f64>,
}

/// No number of one is NaN: none is read, and [`MixingHints::is_writable`] refuses one.
impl Eq for Solidity {}

/// As [`Solidity`]'s.
impl Eq for DotGain {}

impl MixingHints {
    /// Whether they say anything, and nothing that cannot be written: an ink without a name or
    /// named twice in one list, solidities without a printing order, a number outside 0 to 1,
    /// or a curve of fewer than two values.
    #[must_use]
    pub fn is_writable(&self) -> bool {
        let is_share = |number: &f64| (0.0..=1.0).contains(number);
        let is_curve = |curve: &[f64]| {
            curve.len() >= 2 && u32::try_from(curve.len()).is_ok() && curve.iter().all(is_share)
        };
        let solidities = self.solidities.iter();
        let gains = self.dot_gains.iter();
        *self != MixingHints::default()
            && are_apart(solidities.clone().map(|ink| ink.colorant.as_str()))
            && are_apart(gains.clone().map(|ink| ink.colorant.as_str()))
            && solidities.clone().all(|ink| is_share(&ink.solidity))
            && gains.clone().all(|ink| is_curve(&ink.curve))
            && self.printing_order.len() <= MAX_ARRAY_LEN
            && self.printing_order.iter().all(|ink| is_name(ink))
            && (self.solidities.is_empty() || !self.printing_order.is_empty())
    }
}

/// What light an ink sends back, for an output intent's `/SpectralData`: a file that measures it,
/// as the one who prints with it wants it.
///
/// Which inks a printer has still to measure:
///
/// ```
/// use tinker_pdf_cos::{NewOutputIntent, NewSpectralData};
///
/// # let measured = b"<CxF/>".to_vec();
/// let press = NewOutputIntent::new(b"GTS_PDFX", "Custom").spectrum("Reflex Blue", measured);
/// let is_there = |ink: &str| {
///     press
///         .spectral_data
///         .iter()
///         .any(|own: &NewSpectralData| own.colorant == ink && !own.data.is_empty())
/// };
/// let inks = ["Reflex Blue", "Silver"].into_iter().filter(|ink| !is_there(ink));
/// assert_eq!(inks.collect::<Vec<_>>(), ["Silver"]);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewSpectralData {
    /// The ink.
    pub colorant: String,
    /// The file.
    pub data: Vec<u8>,
}

/// Whether a colorant can have `name` for its name: one of no characters names none, and a
/// name has no NUL (7.3.5).
fn is_name(name: &str) -> bool {
    !name.is_empty() && !name.contains('\0')
}

/// Whether `inks` are names, no two of them one, and no more than a dictionary has entries.
fn are_apart<'n>(inks: impl Iterator<Item = &'n str>) -> bool {
    let mut met = BTreeSet::new();
    inks.enumerate()
        .all(|(at, ink)| at < MAX_DICT_ENTRIES && is_name(ink) && met.insert(ink))
}

impl NewOutputIntent {
    /// `/DestOutputProfileRef`: the profile is not in the document, and this is which it is.
    #[must_use]
    pub fn by_reference(mut self, profile: ProfileReference) -> NewOutputIntent {
        self.profile_reference = Some(profile);
        self
    }

    /// `/MixingHints`.
    #[must_use]
    pub fn mixing(mut self, hints: MixingHints) -> NewOutputIntent {
        self.mixing_hints = Some(hints);
        self
    }

    /// Adds the file `data` to `/SpectralData`, for the ink `colorant`.
    ///
    /// What a proof has to look like in an ink that no other has, and one that is given twice:
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, MixingHints, NewOutputIntent, ProfileReference};
    /// # let measured = b"<CxF/>".to_vec();
    /// let press = NewOutputIntent::new(b"GTS_PDFX", "Custom")
    ///     .by_reference(ProfileReference { name: Some("House".into()), ..Default::default() })
    ///     .mixing(MixingHints {
    ///         printing_order: vec!["Reflex Blue".into()],
    ///         ..Default::default()
    ///     })
    ///     .spectrum("Reflex Blue", measured.clone());
    /// let twice = press.clone().spectrum("Reflex Blue", measured);
    /// let mut builder = DocumentBuilder::with_version(2, 0);
    /// builder.add_page(200.0, 100.0, |page| {
    ///     assert!(page.output_intent(press));
    ///     assert!(!page.output_intent(twice));
    /// });
    /// ```
    #[must_use]
    pub fn spectrum(mut self, colorant: &str, data: Vec<u8>) -> NewOutputIntent {
        let colorant = colorant.to_owned();
        self.spectral_data.push(NewSpectralData { colorant, data });
        self
    }

    /// Whether all that it says of a profile elsewhere and of inks can be written.
    pub(super) fn has_writable_inks(&self) -> bool {
        let reference = self.profile_reference.as_ref();
        let hints = self.mixing_hints.as_ref();
        let spectra = self.spectral_data.iter();
        reference.is_none_or(ProfileReference::is_writable)
            && hints.is_none_or(MixingHints::is_writable)
            && are_apart(spectra.clone().map(|ink| ink.colorant.as_str()))
            && spectra.clone().all(|ink| !ink.data.is_empty())
    }
}

impl DocumentBuilder {
    /// Has `entry`, the dictionary of an output intent, say what `intent` does of a profile
    /// elsewhere and of inks. A file of spectral data is written once, however many pages name
    /// the same bytes.
    pub(super) fn state_inks(
        &mut self,
        intent: &NewOutputIntent,
        to: &mut Pages,
        entry: &mut Dict,
    ) {
        if let Some(profile) = &intent.profile_reference {
            let profile = self.profile_elsewhere(profile);
            entry.insert(
                self.names.intern(b"DestOutputProfileRef"),
                Object::Dict(profile),
            );
        }
        if let Some(hints) = &intent.mixing_hints {
            let hints = self.hints(hints);
            entry.insert(self.names.intern(b"MixingHints"), Object::Dict(hints));
        }
        let mut spectra = Dict::new();
        for NewSpectralData { colorant, data } in &intent.spectral_data {
            let key = (sha256(data), 0);
            let known = to.profiles.get(&key).copied();
            let file = known.unwrap_or_else(|| {
                let file = self.allocate();
                let data = data.clone();
                let dict = Dict::new();
                self.objects
                    .insert_stream(file.num, StreamData { dict, data });
                to.profiles.insert(key, file);
                file
            });
            spectra.insert(self.names.intern(colorant.as_bytes()), Object::Ref(file));
        }
        if !spectra.is_empty() {
            entry.insert(self.names.intern(b"SpectralData"), Object::Dict(spectra));
        }
    }

    /// The dictionary of [`ProfileReference`].
    fn profile_elsewhere(&self, profile: &ProfileReference) -> Dict {
        let version = self.declared_version();
        let mut dict = Dict::new();
        let mut say = |key: &[u8], value| dict.insert(self.names.intern(key), value);
        let bytes = [
            (&b"CheckSum"[..], &profile.checksum),
            (b"ICCVersion", &profile.icc_version),
            (b"ProfileCS", &profile.colour_space),
        ];
        for (key, bytes) in bytes {
            if let Some(bytes) = bytes {
                say(key, Object::String(PdfString::hex(bytes.clone())));
            }
        }
        if !profile.colorants.is_empty() {
            say(b"ColorantTable", self.inks(&profile.colorants));
        }
        if let Some(name) = &profile.name {
            say(
                b"ProfileName",
                Object::String(encode_text_string(name, version)),
            );
        }
        let addresses = profile.urls.iter().filter_map(|url| uri_of(url));
        let addresses = addresses.map(|uri| {
            // 7.11.5: a specification in the file system of URLs.
            let mut specification = Dict::new();
            let name = |name: &[u8]| Object::Name(self.names.intern(name));
            specification.insert(Name::TYPE, name(b"Filespec"));
            specification.insert(self.names.intern(b"FS"), name(b"URL"));
            let uri = PdfString::literal(uri.into_bytes());
            specification.insert(self.names.intern(b"F"), Object::String(uri));
            Object::Dict(specification)
        });
        let addresses: Vec<Object> = addresses.collect();
        if !addresses.is_empty() {
            say(b"URLs", Object::Array(addresses));
        }
        dict
    }

    /// The dictionary of [`MixingHints`], each curve of which is a function of its own.
    fn hints(&mut self, hints: &MixingHints) -> Dict {
        let mut dict = Dict::new();
        let mut solidities = Dict::new();
        for Solidity { colorant, solidity } in &hints.solidities {
            let ink = self.names.intern(colorant.as_bytes());
            solidities.insert(ink, Object::Real(*solidity));
        }
        if !solidities.is_empty() {
            dict.insert(self.names.intern(b"Solidities"), Object::Dict(solidities));
        }
        if !hints.printing_order.is_empty() {
            let order = self.inks(&hints.printing_order);
            dict.insert(self.names.intern(b"PrintingOrder"), order);
        }
        let mut gains = Dict::new();
        for DotGain { colorant, curve } in &hints.dot_gains {
            let gain = self.write_function(&through(curve));
            gains.insert(self.names.intern(colorant.as_bytes()), Object::Ref(gain));
        }
        if !gains.is_empty() {
            dict.insert(self.names.intern(b"DotGain"), Object::Dict(gains));
        }
        dict
    }

    /// The array of names that `inks` are.
    fn inks(&self, inks: &[String]) -> Object {
        let name = |ink: &String| Object::Name(self.names.intern(ink.as_bytes()));
        Object::Array(inks.iter().map(name).collect())
    }
}

/// The function that is a table of `curve` (7.10.2), of sixteen bits a value.
fn through(curve: &[f64]) -> Function {
    let sample = |value: &f64| (value * f64::from(u16::MAX)).round() as u16;
    Function::Sampled {
        domain: vec![[0.0, 1.0]],
        range: vec![[0.0, 1.0]],
        size: vec![curve.len() as u32],
        samples: curve.iter().map(sample).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gain(colorant: &str, curve: &[f64]) -> DotGain {
        DotGain {
            colorant: colorant.to_owned(),
            curve: curve.to_vec(),
        }
    }

    fn solid(colorant: &str, solidity: f64) -> Solidity {
        Solidity {
            colorant: colorant.to_owned(),
            solidity,
        }
    }

    #[test]
    fn hints_are_refused_for_what_they_cannot_say() {
        let order = vec!["Cyan".to_owned(), "Gold".to_owned()];
        let whole = MixingHints {
            solidities: vec![solid("Gold", 1.0), solid("Default", 0.0)],
            printing_order: order.clone(),
            dot_gains: vec![gain("Gold", &[0.0, 0.62, 1.0])],
        };
        assert!(whole.is_writable());
        let gains = |dot_gains| MixingHints {
            dot_gains,
            ..MixingHints::default()
        };
        let solids = |solidities| MixingHints {
            solidities,
            printing_order: order.clone(),
            ..MixingHints::default()
        };
        assert!(gains(whole.dot_gains.clone()).is_writable());
        for refused in [
            MixingHints::default(),
            solids(vec![solid("Gold", 1.1)]),
            solids(vec![solid("Gold", f64::NAN)]),
            solids(vec![solid("Gold", 0.1), solid("Gold", 0.2)]),
            solids(vec![solid("", 0.1)]),
            MixingHints {
                printing_order: Vec::new(),
                ..whole.clone()
            },
            MixingHints {
                printing_order: vec![String::new()],
                ..whole.clone()
            },
            gains(vec![gain("Gold", &[1.0])]),
            gains(vec![gain("Gold", &[0.0, -0.1])]),
            gains(vec![gain("Gold", &[0.0, f64::NAN])]),
            gains(vec![gain("a\0b", &[0.0, 1.0])]),
        ] {
            assert!(!refused.is_writable(), "{refused:?}");
        }
    }

    #[test]
    fn a_reference_is_refused_for_what_it_cannot_say() {
        let to = |url: &str| ProfileReference {
            urls: vec![url.to_owned()],
            ..ProfileReference::default()
        };
        assert!(to("https://example.org/coated profile.icc").is_writable());
        for refused in [
            ProfileReference::default(),
            to(""),
            to("https://example.org/\u{1}"),
            ProfileReference {
                colorants: vec!["Cyan".to_owned(), String::new()],
                ..ProfileReference::default()
            },
        ] {
            assert!(!refused.is_writable(), "{refused:?}");
        }
    }
}
