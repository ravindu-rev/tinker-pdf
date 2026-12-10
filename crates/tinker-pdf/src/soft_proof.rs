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

use tinker_pdf_color::icc::{Intent, Proof, ProofDisplay, ProofError};

/// A soft proof compiled from an output device's ICC profile: a grey, an RGB
/// or a CMYK device, its device leg at each rendering intent and its display
/// leg at the display intent ([`ProofDisplay`]).
///
/// Built once and shared: a copy is the same compiled proof, each intent's
/// output direction compiled the first time a colour asks for it.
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
