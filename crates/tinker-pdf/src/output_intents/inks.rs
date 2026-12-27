//! What PDF 2.0 has an output intent say of a profile elsewhere and of its inks (ISO 32000-2,
//! Table 401), read: `/DestOutputProfileRef`, `/MixingHints` and `/SpectralData`.
//!
//! The keys and their types are the object-grammar model's, at `0983c7d`
//! (`DestOutputProfileRef`, `DeviceNMixingHints`, `Solidities`, `DictionaryOfFunctions` and
//! `SpectralData`), and the meaning of the hints ISO 32000-1's Table 73. What is written of them
//! is written by `tinker_pdf_cos`'s builder, in the types that this hands back.

use std::mem::size_of;
use std::sync::Arc;

use tinker_pdf_color::Function;
use tinker_pdf_cos::filespec::{named_file, NamedFile};
use tinker_pdf_cos::{
    limits, CosDocument, Dict, DotGain, MixingHints, Name, ObjRef, Object, ProfileReference,
    Resolve, Solidity,
};

use super::OutputIntent;
use crate::copies::{followed, value, Copies};
use crate::recolour::weight;
use crate::resources::{Operation, PageResources};

/// How many tints a gain is read at whose function is no table of its own: each that eight bits
/// have.
const TINTS: usize = 256;

/// What light an ink sends back ([`OutputIntent::spectral_data`]): a file that measures it.
///
/// The measurements of an ink that came with a document, for a program that mixes it:
///
/// ```
/// # use tinker_pdf::Document;
/// use tinker_pdf::SpectralData;
///
/// # let file = b"%PDF-2.0
/// # 1 0 obj << /Type /Catalog /Pages 2 0 R /OutputIntents [<< /Type /OutputIntent /S /GTS_PDFX
/// #   /OutputConditionIdentifier (FOGRA51) /SpectralData << /Gold 4 0 R >> >>] >> endobj
/// # 2 0 obj << /Type /Pages /Count 1 /Kids [3 0 R] >> endobj
/// # 3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] >> endobj
/// # 4 0 obj << /Length 9 >> stream
/// # measured.
/// # endstream endobj
/// # trailer << /Root 1 0 R >>
/// # ";
/// let document = Document::open(&file[..])?;
/// let intent = document.output_intents().into_iter().next().ok_or("it has none")?;
/// let gold: &SpectralData = intent.spectral_data.first().ok_or("nothing was measured")?;
/// assert_eq!(gold.colorant, "Gold");
/// assert_eq!(document.cos().stream_decoded(gold.stream)?, b"measured.");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpectralData {
    /// The ink.
    pub colorant: String,
    /// The file, a stream: read its bytes through [`Document::cos`].
    ///
    /// [`Document::cos`]: crate::Document::cos
    pub stream: ObjRef,
}

/// Where the functions of a listing are read, each once however many intents name it.
pub(crate) fn scope(doc: &Arc<CosDocument>) -> PageResources {
    PageResources::unscoped(doc, Operation::new(None))
}

/// A reading of one intent.
pub(super) struct Inks<'r> {
    pub(super) doc: &'r CosDocument,
    pub(super) copies: &'r mut Copies,
    pub(super) scope: &'r PageResources,
}

impl Inks<'_> {
    /// Adds to `read` what `intent`, its dictionary, says of a profile elsewhere and of inks.
    pub(super) fn add(&mut self, intent: &Dict, read: &mut OutputIntent) {
        let refused = self.copies.refused();
        let mut held = None;
        let profile = value(self.doc, intent, b"DestOutputProfileRef", &mut held);
        let profile = profile.and_then(Object::as_dict);
        read.profile_reference = profile.map(|profile| self.profile(profile));
        let mut held = None;
        let hints = value(self.doc, intent, b"MixingHints", &mut held);
        let hints = hints.and_then(Object::as_dict);
        read.mixing_hints = hints.map(|hints| self.hints(hints));
        read.spectral_data = self.entries(intent, b"SpectralData", |inks, colorant, file| {
            let stream = inks.doc.object_named(file)?;
            let is_one = inks.doc.is_stream(stream);
            is_one.then_some(SpectralData { colorant, stream })
        });
        read.incomplete |= self.copies.refused() > refused;
    }

    fn profile(&mut self, profile: &Dict) -> ProfileReference {
        ProfileReference {
            checksum: self.copies.bytes(self.doc, profile, b"CheckSum"),
            colorants: self.items(profile, b"ColorantTable", Inks::ink),
            icc_version: self.copies.bytes(self.doc, profile, b"ICCVersion"),
            colour_space: self.copies.bytes(self.doc, profile, b"ProfileCS"),
            name: self.copies.text(self.doc, profile, b"ProfileName"),
            urls: self.items(profile, b"URLs", |inks, item| {
                let Some(NamedFile::Url(url)) = named_file(inks.doc, item) else {
                    return None;
                };
                inks.copies.spend(url.len()).then_some(url)
            }),
        }
    }

    fn hints(&mut self, hints: &Dict) -> MixingHints {
        MixingHints {
            solidities: self.entries(hints, b"Solidities", |inks, colorant, stated| {
                let mut held = None;
                let solidity = followed(inks.doc, stated, &mut held).as_number()?;
                let is_one = solidity.is_finite();
                is_one.then_some(Solidity { colorant, solidity })
            }),
            printing_order: self.items(hints, b"PrintingOrder", Inks::ink),
            dot_gains: self.entries(hints, b"DotGain", |inks, colorant, function| {
                let curve = inks.curve(function);
                Some(DotGain { colorant, curve })
            }),
        }
    }

    /// What `function`, the entry as written, gives for each of several tints: as many as it has
    /// samples, where it is a table of a tint, and otherwise [`TINTS`]. None where it is no
    /// function, or gives for one what is no number.
    fn curve(&mut self, function: &Object) -> Vec<f64> {
        // The least that a curve takes, before a function is read for it.
        if !self.copies.charge(TINTS) {
            return Vec::new();
        }
        // One that is a stream is read by the object that it is.
        let named = self.doc.object_named(function).map(Object::Ref);
        let Some(function) = self.scope.function_at(named.as_ref().unwrap_or(function)) else {
            return Vec::new();
        };
        let tints = samples(&function).unwrap_or(TINTS);
        let each = size_of::<f64>().saturating_add(weight(&function));
        let held = match &*function {
            Function::Sampled { samples, .. } => samples.len(),
            _ => 0,
        };
        if !self
            .copies
            .spend(tints.saturating_mul(each).saturating_add(held))
        {
            return Vec::new();
        }
        let last = (tints - 1) as f64;
        let mut given = Vec::new();
        let curve = (0..tints).map(|tint| {
            function.eval_into(&[tint as f64 / last], &mut given);
            given.first().copied().filter(|value| value.is_finite())
        });
        curve.collect::<Option<Vec<f64>>>().unwrap_or_default()
    }

    /// What `read` makes of each entry of the dictionary that `dict` has at `key`, and of its
    /// key, which is an ink.
    fn entries<T>(
        &mut self,
        dict: &Dict,
        key: &[u8],
        mut read: impl FnMut(&mut Self, String, &Object) -> Option<T>,
    ) -> Vec<T> {
        let mut held = None;
        let entries = value(self.doc, dict, key, &mut held).and_then(Object::as_dict);
        let mut list = Vec::new();
        for (ink, stated) in entries.into_iter().flat_map(Dict::iter) {
            if !self.copies.charge(size_of::<T>()) {
                break;
            }
            // An entry whose value is null is none (7.3.7).
            let mut held = None;
            if followed(self.doc, stated, &mut held).is_null() {
                continue;
            }
            let Some(ink) = self.name(*ink) else {
                break;
            };
            list.extend(read(self, ink, stated));
        }
        list
    }

    /// What `read` makes of each item of the array that `dict` has at `key`.
    fn items<T>(
        &mut self,
        dict: &Dict,
        key: &[u8],
        mut read: impl FnMut(&mut Self, &Object) -> Option<T>,
    ) -> Vec<T> {
        let mut held = None;
        let items = value(self.doc, dict, key, &mut held).and_then(Object::as_array);
        let mut list = Vec::new();
        for item in items.unwrap_or_default().iter().take(limits::MAX_ARRAY_LEN) {
            if !self.copies.charge(size_of::<T>()) {
                break;
            }
            list.extend(read(self, item));
        }
        list
    }

    /// The ink that `item` names.
    fn ink(&mut self, item: &Object) -> Option<String> {
        let mut held = None;
        let name = followed(self.doc, item, &mut held).as_name()?;
        self.name(name)
    }

    /// The text of `name`; `None` where there is no more to pay for it with.
    fn name(&mut self, name: Name) -> Option<String> {
        let bytes = self.doc.name_bytes(name)?;
        let is_paid = self.copies.charge(bytes.len());
        is_paid.then(|| String::from_utf8_lossy(&bytes).into_owned())
    }
}

/// How many samples `function` has, where it is a table (7.10.2) of what one tint gives, its
/// first sample for none of the ink and its last for all.
fn samples(function: &Function) -> Option<usize> {
    let Function::Sampled {
        domain,
        size,
        encode,
        ..
    } = function
    else {
        return None;
    };
    let [count] = size.as_slice() else {
        return None;
    };
    let ends = (0.0, count.checked_sub(1).filter(|last| *last > 0)? as f64);
    let is_whole = domain == &[(0.0, 1.0)] && encode.first().is_none_or(|whole| *whole == ends);
    is_whole.then_some(*count)
}
