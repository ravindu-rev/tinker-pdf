//! A soft proof, as a render takes it (`docs/design/icc.md`, "Soft proofing
//! (RC-05)"): a page drawn as an output device would reproduce it, and shown
//! on the screen.
//!
//! The proof is compiled once from the bytes of the device's ICC profile
//! ([`SoftProof::new`]) and handed to every render that proofs through it
//! ([`crate::RenderOptions::proof`]). A render through it takes each colour
//! to the device where the colour is read, composites the page in the
//! device's space and shows each finished pixel through the profile's input
//! direction (`docs/features/rendering.md`, "Soft proofing").

use std::sync::Arc;

use tinker_pdf_color::icc::{IccError, Intent, Proof, ProofDisplay, ProofError};
use tinker_pdf_cos::{ObjRef, ReadSince};
use tinker_pdf_render::ProofUnavailable;

use crate::cache::{may_keep, Fill, IccKey, ProfileKey, ProofKey};
use crate::{Page, RenderOptions, RenderWarning};

/// A soft proof compiled from an output device's ICC profile: a grey, an RGB
/// or a CMYK device, its device leg at each rendering intent and its display
/// leg at the display intent ([`ProofDisplay`]).
///
/// Built once and shared: a copy is the same compiled proof, each intent's
/// output direction compiled the first time a colour asks for it.
///
/// What a page will look like from another device, its paper white as the screen is:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions, SRGB_PROFILE};
/// use tinker_pdf::{ProofDisplay, SoftProof};
///
/// # let profile = SRGB_PROFILE;
/// let proof = SoftProof::new(profile, ProofDisplay::Relative)?;
/// assert_eq!((proof.channels(), proof.display()), (3, ProofDisplay::Relative));
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"0.2 0.3 0.6 rg 0 0 100 100 re f"));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let options = RenderOptions { proof: Some(proof), ..RenderOptions::default() };
/// let proofed = page.render(&options);
/// assert_eq!(proofed.data[597..600], [255, 255, 255]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, PartialEq)]
pub struct SoftProof {
    proof: Arc<Proof>,
}

impl SoftProof {
    /// The soft proof of the device the profile `profile` characterises, its
    /// paper shown as `display` says: the display's white under
    /// [`ProofDisplay::Relative`], its own colour under
    /// [`ProofDisplay::Paper`].
    ///
    /// # Errors
    ///
    /// [`ProofError`], when the proof is built rather than at every render
    /// (ruling 2): a profile that does not parse; a device link, an abstract
    /// or a named-colour profile; a data space other than grey, RGB and
    /// CMYK; nothing taking the connection space to the device; nothing
    /// taking the device to the display.
    pub fn new(profile: &[u8], display: ProofDisplay) -> Result<SoftProof, ProofError> {
        Ok(SoftProof {
            proof: Arc::new(Proof::new(profile, display)?),
        })
    }

    /// How many components the proof device takes: one for a grey device,
    /// three for an RGB one and four for a CMYK one.
    #[must_use]
    pub fn channels(&self) -> usize {
        self.proof.channels()
    }

    /// What the proof shows the device's paper as.
    #[must_use]
    pub fn display(&self) -> ProofDisplay {
        self.proof.display_intent()
    }

    /// The compiled proof.
    pub(crate) fn proof(&self) -> &Arc<Proof> {
        &self.proof
    }

    /// Whether the device composites in ink: a CMYK proof.
    pub(crate) fn inks(&self) -> bool {
        self.channels() == 4
    }
}

/// Proofing a page through its own output intent
/// ([`crate::RenderOptions::proof_intent`]; `docs/design/icc.md`, "Which
/// output intent proofs a page"): the workflow whose intent proofs it, and
/// what the proof shows the device's paper as.
///
/// A page as the press will print it that its own document names, on paper of its own colour:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::{IntentProof, ProofDisplay, RenderOptions, RenderWarning};
///
/// let mut press = IntentProof::default();
/// press.subtype = Some("GTS_PDFX".to_string());
/// press.display = ProofDisplay::Paper;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let options = RenderOptions { proof_intent: Some(press), ..RenderOptions::default() };
/// // This one names none, and is drawn as it is.
/// let unproofed = page.render(&options).warnings;
/// assert!(matches!(unproofed[..], [RenderWarning::ProofUnavailable { .. }]));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IntentProof {
    /// The workflow's output intent subtype, as an intent's `/S` names it —
    /// `GTS_PDFX`, `GTS_PDFA1`, `ISO_PDFE1` or another — or `None`, the
    /// default, which takes every intent for a candidate (14.11.5 leaves the
    /// choice to the workflow).
    pub subtype: Option<String>,
    /// What the proof shows the device's paper as.
    pub display: ProofDisplay,
}

/// What a render draws through ([`Page::proofed`]): the soft proof, where
/// there is one, and where the page was to be proofed through its own output
/// intent and could not be, the warning that says why.
#[derive(Clone, Debug, Default)]
pub(crate) struct Proofed {
    /// The proof.
    pub(crate) proof: Option<SoftProof>,
    /// [`RenderWarning::ProofUnavailable`], where the render asked for its
    /// output intent's proof and draws unproofed.
    pub(crate) unavailable: Option<RenderWarning>,
}

impl Proofed {
    /// Drawn unproofed, the intent named by `condition` refused for `reason`.
    fn unavailable(condition: Option<String>, reason: ProofUnavailable) -> Proofed {
        Proofed {
            proof: None,
            unavailable: Some(RenderWarning::ProofUnavailable { condition, reason }),
        }
    }
}

impl Page {
    /// What a render of this page at `options` draws through: nothing under
    /// forced colours, which draw no colour; the caller's proof
    /// ([`RenderOptions::proof`]); or, asked for one
    /// ([`RenderOptions::proof_intent`]), the proof of the output intent the
    /// design's rule picks, compiled once a document through its cache where
    /// it keeps one, and once a page otherwise — or no proof, with the
    /// warning that says why.
    pub(crate) fn proofed(&self, options: &RenderOptions) -> Proofed {
        if options.forced_colours.is_some() {
            return Proofed::default();
        }
        if let Some(proof) = &options.proof {
            return Proofed {
                proof: Some(proof.clone()),
                unavailable: None,
            };
        }
        let Some(asked) = &options.proof_intent else {
            return Proofed::default();
        };
        if let Ok(kept) = self.proofs.lock() {
            if let Some((_, proofed)) = kept.as_ref().filter(|(key, _)| key == asked) {
                return proofed.clone();
            }
        }
        let read = self.read_from_now();
        let read = read.as_ref();
        let proofed = match crate::output_intents::proofing(self, asked.subtype.as_deref()) {
            Err((condition, reason)) => Proofed::unavailable(condition, reason),
            Ok((profile, condition)) => match self.compile_proof(profile, asked.display, read) {
                Ok(proof) => Proofed {
                    proof: Some(SoftProof { proof }),
                    unavailable: None,
                },
                Err(error) => Proofed::unavailable(condition, ProofUnavailable::Refused(error)),
            },
        };
        if may_keep(read) {
            if let Ok(mut kept) = self.proofs.lock() {
                *kept = Some((asked.clone(), proofed.clone()));
            }
        }
        proofed
    }

    /// The proof the ICC profile stream `profile` compiles to at `display`:
    /// through the document's cache where it keeps one, its bytes digested
    /// and the proof compiled once a document; a stream that will not decode
    /// holds no profile. `read` is what the proof is read by.
    fn compile_proof(
        &self,
        profile: ObjRef,
        display: ProofDisplay,
        read: Option<&ReadSince>,
    ) -> Result<Arc<Proof>, ProofError> {
        let decoded = || self.doc.stream_decoded_counted(profile, None).ok();
        let Some(cache) = self.cache.as_ref() else {
            let bytes = decoded().ok_or(ProofError::Profile(IccError::NotAProfile))?;
            return Proof::new(&bytes, display).map(Arc::new);
        };
        let (key, _) = cache.profile(ProfileKey(profile), None, || match decoded() {
            Some(bytes) => {
                let key = IccKey::srgb(Arc::new(bytes));
                let held = key.held();
                Fill::of(read, Some(key), held)
            }
            None => Fill::of(read, None, 0),
        });
        let key = key.ok_or(ProofError::Profile(IccError::NotAProfile))?;
        let (proof, _) = cache.proof(
            ProofKey {
                profile: key.clone(),
                display,
            },
            None,
            || {
                let proof = Proof::new(&key.shared(), display).map(Arc::new);
                let bytes = proof.as_ref().map_or(0, |proof| proof.bytes_bound());
                Fill::of(
                    read,
                    proof,
                    u64::try_from(bytes)
                        .unwrap_or(u64::MAX)
                        .saturating_add(key.held()),
                )
            },
        );
        proof
    }
}

/// The device and the display intent, as the compiled proof says them.
impl std::fmt::Debug for SoftProof {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.proof.fmt(f)
    }
}

/// The intent a page group of another family is converted to the device in
/// at the end of a render (11.4.7), and that light a CMYK proof turns into
/// ink at a group's boundary is: relative colorimetric, 8.6.5.8's initial
/// intent.
pub(crate) const BOUNDARY_INTENT: Intent = Intent::RelativeColorimetric;
