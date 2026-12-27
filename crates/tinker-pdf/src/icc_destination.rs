//! An ICC destination, as a render takes it
//! (`docs/design/output-pixel-models.md`, "A destination"): a page handed
//! back as a device's own values rather than as sRGB light.
//!
//! The destination is compiled once from the bytes of the device's ICC
//! profile ([`IccDestination::new`]) and handed to every render that hands
//! its page back through it ([`crate::RenderOptions::destination`]). A render
//! through it takes each finished pixel's light to the device's values
//! (`docs/features/rendering.md`, "ICC destinations").

use std::sync::Arc;

use tinker_pdf_color::icc::{Destination, DestinationError, Intent};

/// An ICC destination compiled from a device's profile: a grey, an RGB or a
/// CMYK device, sRGB light taken to its values through the profile's output
/// direction at relative colorimetric, the default intent.
///
/// Built once and shared: a copy is the same compiled destination.
///
/// A page in the colours of one screen, for a program that shows them as they are:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions, SRGB_PROFILE};
/// use tinker_pdf::{BitmapSpace, IccDestination};
///
/// # let profile = SRGB_PROFILE;
/// let screen = IccDestination::new(profile)?;
/// assert_eq!((screen.channels(), &screen.data_space()), (3, b"RGB "));
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"1 0 0 rg 0 0 200 100 re f"));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let options = RenderOptions { destination: Some(screen.clone()), ..RenderOptions::default() };
/// let bitmap = page.render(&options);
/// let BitmapSpace::Device { profile: of, .. } = &bitmap.space else {
///     return Err("these are not the screen's own".into());
/// };
/// assert_eq!(**of, *screen.profile());
/// assert!(IccDestination::new(b"no profile").is_err());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, PartialEq)]
pub struct IccDestination {
    destination: Arc<Destination>,
}

impl IccDestination {
    /// The destination of the device the profile `profile` characterises,
    /// converting at relative colorimetric.
    ///
    /// # Errors
    ///
    /// [`DestinationError`], when the destination is built rather than at
    /// every render (ruling 2): a profile that does not parse; a device link,
    /// an abstract or a named-colour profile; a data space other than grey,
    /// RGB and CMYK; nothing taking the connection space to the device.
    pub fn new(profile: &[u8]) -> Result<IccDestination, DestinationError> {
        Ok(IccDestination {
            destination: Arc::new(Destination::new(profile, Intent::RelativeColorimetric)?),
        })
    }

    /// How many components the device takes: one for a grey device, three
    /// for an RGB one and four for a CMYK one.
    #[must_use]
    pub fn channels(&self) -> usize {
        self.destination.channels()
    }

    /// The device's data colour space, as its signature: `GRAY`, `RGB ` or
    /// `CMYK`.
    #[must_use]
    pub fn data_space(&self) -> [u8; 4] {
        self.destination.space()
    }

    /// The profile's bytes.
    #[must_use]
    pub fn profile(&self) -> &[u8] {
        self.destination.profile_bytes()
    }

    /// The compiled destination.
    pub(crate) fn destination(&self) -> &Destination {
        &self.destination
    }

    /// The profile's bytes, shared: what a bitmap of the device's values
    /// names ([`crate::BitmapSpace::Device`]).
    pub(crate) fn shared_profile(&self) -> Arc<[u8]> {
        Arc::clone(self.destination.profile_bytes())
    }
}

/// The device's data space, as the compiled destination says it.
impl std::fmt::Debug for IccDestination {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IccDestination")
            .field("data_space", &String::from_utf8_lossy(&self.data_space()))
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A destination says its device as its profile does, and refuses bytes
    /// that are no profile when it is built.
    #[test]
    fn a_destination_says_its_device_and_refuses_what_is_no_profile() {
        let srgb = crate::SRGB_PROFILE;
        let destination = IccDestination::new(srgb).expect("sRGB's profile is a destination");
        assert_eq!(destination.channels(), 3);
        assert_eq!(&destination.data_space(), b"RGB ");
        assert_eq!(destination.profile(), srgb);
        assert_eq!(destination.clone(), destination);
        assert!(format!("{destination:?}").contains("RGB"));
        assert!(matches!(
            IccDestination::new(b"not a profile"),
            Err(DestinationError::Profile(_))
        ));
    }
}
