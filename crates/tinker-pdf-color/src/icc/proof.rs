//! Soft proofing (`docs/design/icc.md`, "Soft proofing (RC-05)"): a colour as
//! a proof device would reproduce it, shown on the display.
//!
//! A proof is two legs composed, `V(D(c))`. The **device leg** `D` takes a
//! colour into the proof profile's device components — an sRGB colour through
//! IEC 61966-2-1's decode and `SRGB_TO_XYZ_D50`, or a colour's own
//! connection-space value as its own profile or closed form gives it — then
//! through RC-20's output direction ([`Output`]) at the colour's rendering
//! intent, each intent's compiled the first time a colour asks for it and
//! shared with every other intent that compiles to the same transform. The
//! **display leg** `V` takes the device's components back to sRGB through the
//! profile's input direction at the display intent: media-relative
//! colorimetric, so the paper shows as the display's white, or ICC-absolute
//! colorimetric where the paper is shown ([`ProofDisplay`]).
//!
//! Where a render hands its page back through a [`Destination`], `V` stops
//! at the connection space and the destination's output direction takes it
//! on to the destination's device ([`Proof::shown_on`]): through the
//! connection space once, so the proof is not clipped to sRGB on the way
//! (`docs/design/icc.md`, "With RC-06's output pixel models").
//!
//! # Integers per colour
//!
//! [`Proof`] is compiled once from profile bytes, and each stage is a table
//! or a fixed-point product built then (ruling 4): the sRGB decode a
//! 256-entry table in s15.16; the matrix into XYZ in s15.16; XYZ to Lab for a
//! profile whose connection space is Lab through 8.6.5.4's cube root sampled
//! at 8 193 points, read linearly in 32 fractional bits; the output
//! direction RC-20's own tables, which take the value as
//! [`Output::apply`] takes it, quantised once on the way in; the device's
//! components rounded to bytes. Back: a grey proof's display leg is a table
//! of the 256 bytes, each the profile's grey evaluated exactly when the
//! proof is compiled; a matrix/TRC proof's each channel's curve sampled at
//! the 256 bytes in s15.16 and its columns times XYZ-to-sRGB in s15.16; a
//! lookup-table proof's the profile's `A2B*` table in integers — its input
//! curves sampled at the 256 bytes, its grid multilinear with 16-bit
//! fractions at its own nodes, its other curves interpolated in 16 bits, a
//! Lab connection space taken to XYZ with the cube in fixed point — and the
//! sRGB encode IEC 61966-2-1's sampled at 2^14 + 1 points, its index
//! rounded. A transcendental is evaluated only while those tables are built,
//! through `tinker_pdf_math`.
//!
//! # What is refused, by name
//!
//! [`ProofError`]: a profile [`Profile::parse`] refuses; a device link, an
//! abstract or a named-colour profile, which has no device side to proof; a
//! data space other than grey, RGB and CMYK, which no canvas holds; a profile
//! with nothing taking the connection space to its device, or nothing taking
//! its device to the display.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use super::{
    interpolate, round_shift, Curve, IccError, Intent, LabScale, Lut, MatrixStage, Model, Output,
    Profile, Step, ONE, PCS_WHITE,
};
use crate::{ColorSpace, SRGB_TO_XYZ_D50, XYZ_D50_TO_SRGB};

/// What a proof's display leg shows the proof device's paper as
/// (`docs/design/icc.md`, "Intents and the paper").
///
/// ```
/// # let mut press = tinker_pdf_color::icc::SRGB_PROFILE.to_vec();
/// # let tag = press.windows(4).position(|name| name == b"wtpt").unwrap_or(0);
/// # let at = usize::from(press[tag + 6]) * 256 + usize::from(press[tag + 7]);
/// # for (axis, value) in [0.80, 0.84, 0.55].into_iter().enumerate() {
/// #     let value = ((value * 65_536.0) as u32).to_be_bytes();
/// #     press[at + 8 + 4 * axis..][..4].copy_from_slice(&value);
/// # }
/// use tinker_pdf_color::icc::{Intent, Proof, ProofDisplay};
///
/// // What white is on the paper of `press`, which its profile says is yellowish.
/// let white = |display: ProofDisplay| {
///     Proof::new(&press, display).map(|proof| proof.apply([255; 3], Intent::Perceptual))
/// };
/// assert_eq!(white(ProofDisplay::Relative), Ok((255, 255, 255)));
/// assert_eq!(white(ProofDisplay::Paper), Ok((241, 237, 209)));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ProofDisplay {
    /// Media-relative colorimetric: the paper shows as the display's white.
    #[default]
    Relative,
    /// ICC-absolute colorimetric: the profile's media white against the PCS
    /// white, so the paper shows as its own colour (ICC.1 6.2.3).
    Paper,
}

impl ProofDisplay {
    /// The rendering intent the display leg converts through.
    const fn intent(self) -> Intent {
        match self {
            ProofDisplay::Relative => Intent::RelativeColorimetric,
            ProofDisplay::Paper => Intent::AbsoluteColorimetric,
        }
    }
}

/// Why profile bytes make no proof (`docs/design/icc.md`, "Refused by
/// name"): refused when the proof is built, so a caller hears it once rather
/// than every page rendering unproofed (ruling 2).
///
/// ```
/// use tinker_pdf_color::icc::{IccError, Proof, ProofDisplay, ProofError, SRGB_PROFILE};
///
/// let why = |profile: &[u8]| Proof::new(profile, ProofDisplay::Relative).err();
/// assert_eq!(why(SRGB_PROFILE), None);
/// assert_eq!(why(b"no profile"), Some(ProofError::Profile(IccError::TooShort)));
/// // The same profile as one from colours to colours, which is of no device.
/// let mut between = SRGB_PROFILE.to_vec();
/// between[12..16].copy_from_slice(b"abst");
/// assert_eq!(why(&between), Some(ProofError::Class(*b"abst")));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProofError {
    /// [`Profile::parse`] refuses the bytes, for its reason.
    Profile(IccError),
    /// Nothing takes the connection space to the device: no `B2A*` table or
    /// `B2D*` tag, and no matrix or curve that inverts — an input profile
    /// carrying `A2B*` tables alone, or a matrix with no inverse.
    ///
    /// Remedy: use a profile that is meant for output, as a printer's or a
    /// display's is.
    NoOutputDirection,
    /// Nothing takes the device to the display: no `A2B*` table of the data
    /// space's channels, and no matrix/TRC or grey model.
    ///
    /// Remedy: use a profile that also says what the device's colours look
    /// like, as a printer's does.
    NoInputDirection,
    /// A data space other than `GRAY`, `RGB ` and `CMYK`, by its signature:
    /// no canvas holds its components.
    ///
    /// Remedy: use a profile of grey, RGB or CMYK.
    DataSpace([u8; 4]),
    /// A device link, an abstract or a named-colour profile, by its class,
    /// which has no device side to proof.
    ///
    /// Remedy: use a profile of a device: a printer's, a display's or a
    /// scanner's.
    Class([u8; 4]),
}

impl fmt::Display for ProofError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProofError::Profile(error) => write!(f, "{error}"),
            ProofError::NoOutputDirection => write!(f, "{NO_OUTPUT}"),
            ProofError::NoInputDirection => {
                write!(f, "nothing in the profile takes the device to a display")
            }
            ProofError::DataSpace(space) => write!(f, "{}", OfSpace(*space)),
            ProofError::Class(class) => write!(f, "{}", OfClass(*class)),
        }
    }
}

impl std::error::Error for ProofError {}

/// What a proof and a destination say of the same refusals.
const NO_OUTPUT: &str = "nothing in the profile takes a colour to the device";

/// A data space no canvas holds.
struct OfSpace([u8; 4]);

impl fmt::Display for OfSpace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let space = super::Letters(&self.0);
        write!(
            f,
            "a profile of data space \"{space}\", where GRAY, RGB and CMYK are drawn"
        )
    }
}

/// A class with no device side.
struct OfClass([u8; 4]);

impl fmt::Display for OfClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let class = super::Letters(&self.0);
        write!(f, "a profile of class \"{class}\", which is no device's")
    }
}

/// A colour on the proof device: its components as the device's canvas holds
/// them, a byte each, as many as its data space has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProofColour {
    values: [u8; 4],
    count: usize,
}

impl ProofColour {
    /// The colour of 16-bit device values, each rounded to the nearest byte.
    fn of(values: &[u16]) -> ProofColour {
        let mut colour = ProofColour {
            values: [0; 4],
            count: values.len().min(4),
        };
        for (slot, &value) in colour.values.iter_mut().zip(values) {
            *slot = ((u32::from(value) * 255 + 32_767) / 65_535) as u8;
        }
        colour
    }

    /// The colour of device values that are bytes already: the device's own
    /// value of a colour of its own family.
    fn bytes(values: &[u8]) -> ProofColour {
        let mut colour = ProofColour {
            values: [0; 4],
            count: values.len().min(4),
        };
        for (slot, &value) in colour.values.iter_mut().zip(values) {
            *slot = value;
        }
        colour
    }

    /// The components, in the order the device's data space lists them.
    #[must_use]
    pub fn channels(&self) -> &[u8] {
        self.values.get(..self.count).unwrap_or(&[])
    }
}

/// How many display-leg conversions a [`ProofMemo`] remembers at once.
const MEMO_SLOTS: usize = 4096;

/// The bit that says a memo slot holds a conversion.
const MEMO_HELD: u64 = 1 << 63;

/// What a lookup-table proof's display leg has converted, remembered by the
/// device bytes that asked for it, in a slot those bytes choose: 4 096
/// slots, each the bytes beside the colour, so two pixels that share a slot
/// convert again rather than answer for each other. Every colour is the one
/// [`Proof::display`] gives; only the work is shared, as a picture repeats
/// its colours. The caller keeps one for a page's pixels. A memo remembers
/// one proof's colours: handed to another proof, it forgets what it held
/// before it answers for that one.
pub struct ProofMemo {
    slots: Box<[u64]>,
    /// The proof the slots hold colours of, by its `id`; none at first.
    owner: Option<u64>,
}

impl Default for ProofMemo {
    fn default() -> ProofMemo {
        ProofMemo {
            slots: vec![0; MEMO_SLOTS].into_boxed_slice(),
            owner: None,
        }
    }
}

impl std::fmt::Debug for ProofMemo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let held = self
            .slots
            .iter()
            .filter(|&&slot| slot & MEMO_HELD != 0)
            .count();
        f.debug_struct("ProofMemo")
            .field("held", &held)
            .finish_non_exhaustive()
    }
}

impl ProofMemo {
    /// The colour `key`'s device bytes stand for under the proof `owner`,
    /// converted by `convert` unless this memo holds it already.
    fn convert(
        &mut self,
        owner: u64,
        key: u32,
        convert: impl FnOnce() -> (u8, u8, u8),
    ) -> (u8, u8, u8) {
        if self.owner != Some(owner) {
            self.slots.fill(0);
            self.owner = Some(owner);
        }
        // Fibonacci hashing of the key, shifted to leave as many bits as the
        // memo is a power of two.
        let shift = 64 - MEMO_SLOTS.trailing_zeros();
        let at = (u64::from(key).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> shift) as usize;
        if let Some(&slot) = self.slots.get(at) {
            if slot & MEMO_HELD != 0 && (slot >> 24) as u32 == key {
                return ((slot >> 16) as u8, (slot >> 8) as u8, slot as u8);
            }
        }
        let colour = convert();
        if let Some(slot) = self.slots.get_mut(at) {
            *slot = MEMO_HELD
                | (u64::from(key) << 24)
                | (u64::from(colour.0) << 16)
                | (u64::from(colour.1) << 8)
                | u64::from(colour.2);
        }
        colour
    }
}

/// A soft proof compiled from a profile: the device leg into its device's
/// components at each rendering intent, and the display leg back to sRGB
/// (the module documentation).
///
/// Built once from profile bytes and shared: each intent's output direction
/// is compiled the first time a colour asks for it, and an intent whose
/// transform is another's shares it, so a proof holds one output transform a
/// distinct source.
#[derive(Clone)]
pub struct Proof {
    /// Which proof this is, among every one this process has built: what a
    /// [`ProofMemo`] knows its colours by. A copy keeps it, its colours being
    /// the same.
    id: u64,
    profile: Profile,
    /// The device's components: 1, 3 or 4.
    channels: usize,
    display: ProofDisplay,
    /// Relative colorimetric's output direction, compiled when the proof is
    /// built: what an intent whose order reaches nothing of the profile's
    /// converts through, the answer 8.6.5.8 gives.
    relative: Arc<Output>,
    /// Each intent's output direction, in [`Intent::ALL`]'s order, compiled
    /// the first time a colour asks for it.
    pub(super) outputs: [OnceLock<Arc<Output>>; 4],
    view: View,
}

/// Two proofs are one where their profiles and their display intents are:
/// which intents have compiled their output direction so far is not a
/// property of the proof.
impl PartialEq for Proof {
    fn eq(&self, other: &Self) -> bool {
        self.profile == other.profile && self.display == other.display
    }
}

/// The device and the display intent, not the tables.
impl std::fmt::Debug for Proof {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Proof")
            .field("space", &String::from_utf8_lossy(&self.profile.space))
            .field("pcs", &String::from_utf8_lossy(&self.profile.pcs))
            .field("display", &self.display)
            .field("view", &self.view.kind())
            .finish_non_exhaustive()
    }
}

/// Where each intent's output direction sits in [`Proof::outputs`].
const fn slot(intent: Intent) -> usize {
    match intent {
        Intent::Perceptual => 0,
        Intent::RelativeColorimetric => 1,
        Intent::Saturation => 2,
        Intent::AbsoluteColorimetric => 3,
    }
}

impl Proof {
    /// The proof the profile `bytes` make, its display leg showing the paper
    /// as `display` says.
    ///
    /// # Errors
    ///
    /// [`ProofError`]: in order, the profile's own refusal, its class, its
    /// data space, no transform out of the connection space under relative
    /// colorimetric, and no transform from its device to the display.
    pub fn new(bytes: &[u8], display: ProofDisplay) -> Result<Proof, ProofError> {
        let profile = Profile::parse(bytes).map_err(ProofError::Profile)?;
        if matches!(&profile.class, b"link" | b"abst" | b"nmcl") {
            return Err(ProofError::Class(profile.class));
        }
        let channels = match &profile.space {
            b"GRAY" => 1,
            b"RGB " => 3,
            b"CMYK" => 4,
            _ => return Err(ProofError::DataSpace(profile.space)),
        };
        let relative = Output::compile(&profile, Intent::RelativeColorimetric)
            .ok()
            .filter(|output| output.channels() == channels)
            .map(Arc::new)
            .ok_or(ProofError::NoOutputDirection)?;
        let view =
            View::compile(&profile, display, channels).ok_or(ProofError::NoInputDirection)?;
        let outputs = [
            OnceLock::new(),
            OnceLock::from(Arc::clone(&relative)),
            OnceLock::new(),
            OnceLock::new(),
        ];
        static PROOFS: AtomicU64 = AtomicU64::new(0);
        Ok(Proof {
            id: PROOFS.fetch_add(1, Ordering::Relaxed),
            profile,
            channels,
            display,
            relative,
            outputs,
            view,
        })
    }

    /// How many components the proof device takes: one for a grey proof,
    /// three for an RGB one and four for a CMYK one.
    #[must_use]
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// The proof device's data colour space, as its signature.
    #[must_use]
    pub fn space(&self) -> [u8; 4] {
        self.profile.space
    }

    /// What the display leg shows the paper as.
    #[must_use]
    pub fn display_intent(&self) -> ProofDisplay {
        self.display
    }

    /// The proof profile.
    #[must_use]
    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// The most bytes the proof holds once every intent's output direction
    /// is compiled: its own size; its profile's model, named colours and
    /// tables as [`super::Transforms::bytes_bound`] counts them; its display
    /// leg's tables — a grey proof's 256 colours, a matrix/TRC proof's 256
    /// curve entries a channel, a lookup-table proof's curves of the 256
    /// bytes a channel beside the grid it reads — and an output direction for
    /// each of the four intents at the most any source of the profile
    /// compiles. What a cache that keeps a proof charges for it, so that an
    /// intent compiled after it is kept never takes it past what it was
    /// charged.
    #[must_use]
    pub fn bytes_bound(&self) -> usize {
        use std::mem::size_of;
        let profile = &self.profile;
        let model = profile.model.as_ref().map_or(0, Model::held_bytes);
        let named = profile
            .named
            .as_ref()
            .map_or(0, super::NamedColours::held_bytes);
        let compiled = profile
            .model
            .as_ref()
            .map_or(0, Model::compiled_bytes)
            .max(profile.tables.grid_bound());
        let view = (size_of::<[[u8; 3]; 256]>() + size_of::<[[i64; 3]; 256]>())
            .max(size_of::<[[i64; 256]; 3]>())
            .max(size_of::<[[u32; 256]; 4]>().saturating_add(profile.tables.grid_bound()));
        size_of::<Proof>()
            .saturating_add(model)
            .saturating_add(named)
            .saturating_add(profile.tables.held_bound())
            .saturating_add(view)
            .saturating_add(super::transform_bound(0, compiled).saturating_mul(4))
    }

    /// The output direction under `intent`, compiled now if no colour has
    /// asked for it yet: shared with an intent whose transform is the same
    /// one, and relative colorimetric's where `intent`'s order reaches
    /// nothing of the profile's, the answer 8.6.5.8 gives.
    fn output(&self, intent: Intent) -> &Output {
        self.outputs[slot(intent)].get_or_init(|| match Output::compile(&self.profile, intent) {
            Ok(output) if output.channels() == self.channels => {
                for held in self.outputs.iter().filter_map(OnceLock::get) {
                    if **held == output {
                        return Arc::clone(held);
                    }
                }
                Arc::new(output)
            }
            _ => Arc::clone(&self.relative),
        })
    }

    /// **The device leg of an sRGB colour**: `rgb` decoded to linear light,
    /// into D50 XYZ, into the profile's connection space, and through the
    /// output direction at `intent` to the device's components.
    #[must_use]
    pub fn device(&self, rgb: [u8; 3], intent: Intent) -> ProofColour {
        self.device_from_fixed(self.connection(srgb_to_xyz(rgb)), intent)
    }

    /// **The device leg of a colour's own connection-space value**: `pcs`,
    /// D50 XYZ with the PCS white's `Y` at one where `lab` is false and
    /// `L*`, `a*` and `b*` where it is true — what a colour's own profile
    /// gives at the colour's intent, or a CIE-based space's closed form —
    /// into the profile's connection space and through the output direction
    /// at `intent`. A component that is not a number is taken as zero, and
    /// one past ±1 024 as ±1 024.
    #[must_use]
    pub fn device_from_connection(&self, pcs: [f64; 3], lab: bool, intent: Intent) -> ProofColour {
        let fixed = pcs.map(quantize);
        let own = match (lab, self.profile.pcs == *b"Lab ") {
            (false, true) => xyz_to_lab_fixed(fixed),
            (true, false) => lab_to_xyz_fixed(fixed).map(|component| round_shift(component, 16)),
            _ => fixed,
        };
        self.device_from_fixed(own, intent)
    }

    /// XYZ in s15.16 in the profile's own connection space: as it stands, or
    /// as Lab.
    fn connection(&self, xyz: [i64; 3]) -> [i64; 3] {
        if self.profile.pcs == *b"Lab " {
            xyz_to_lab_fixed(xyz)
        } else {
            xyz
        }
    }

    /// `pcs`, s15.16 in the profile's connection space, through the output
    /// direction at `intent`, each component rounded to a byte.
    fn device_from_fixed(&self, pcs: [i64; 3], intent: Intent) -> ProofColour {
        // An s15.16 number is a float exactly: the output direction takes the
        // value as `Output::apply` does and quantises it once again, exactly.
        let value = pcs.map(|component| component as f64 / ONE as f64);
        ProofColour::of(self.output(intent).apply(value).channels())
    }

    /// **The display leg**: the device's components `device`, a byte each,
    /// as sRGB through the profile's input direction at the display intent.
    /// A component the slice does not hold is zero, and one past the device's
    /// channels is not read.
    #[must_use]
    pub fn display(&self, device: &[u8]) -> (u8, u8, u8) {
        let at = |index: usize| device.get(index).copied().unwrap_or(0);
        match &self.view {
            View::Grey { shown, .. } => {
                let [r, g, b] = shown[usize::from(at(0))];
                (r, g, b)
            }
            View::Matrix { curves, matrix, .. } => {
                matrix_display(curves, matrix, [at(0), at(1), at(2)])
            }
            View::Table(view) => view.display([at(0), at(1), at(2), at(3)]),
        }
    }

    /// The display leg up to the connection space: the device's components
    /// `device` as D50 XYZ in s15.16, at the display intent and showing the
    /// paper as [`Proof::display`] shows it. A component the slice does not
    /// hold is zero.
    fn display_connection(&self, device: &[u8]) -> [i64; 3] {
        let at = |index: usize| device.get(index).copied().unwrap_or(0);
        match &self.view {
            View::Grey { xyz, .. } => xyz[usize::from(at(0))],
            View::Matrix {
                curves, columns, ..
            } => {
                let linear = [0, 1, 2].map(|channel| curves[channel][usize::from(at(channel))]);
                columns.map(|row| {
                    let sum: i64 = row
                        .iter()
                        .zip(linear)
                        .map(|(entry, value)| entry * value)
                        .sum();
                    round_shift(sum, 16)
                })
            }
            View::Table(view) => view
                .xyz([at(0), at(1), at(2), at(3)])
                .map(|component| round_shift(component, FRACTION - 16)),
        }
    }

    /// **The proof device's components on a destination's device**
    /// (`docs/design/icc.md`, "With RC-06's output pixel models"): `device`
    /// through the display leg into the connection space and on through
    /// `destination`'s output direction — the composition through the
    /// connection space once, rather than [`Proof::display`]'s sRGB and the
    /// destination after it, which would clip the proof to sRGB.
    #[must_use]
    pub fn shown_on(&self, device: &[u8], destination: &Destination) -> ProofColour {
        destination.device_of_xyz(self.display_connection(device))
    }

    /// [`Proof::shown_on`], what it converted remembered in `memo` by the
    /// device bytes that asked for it: the same colour, once a colour rather
    /// than once a pixel.
    pub fn shown_on_with(
        &self,
        device: &[u8],
        destination: &Destination,
        memo: &mut DestinationMemo,
    ) -> ProofColour {
        let mut key = 0u32;
        for index in 0..self.channels.min(4) {
            key = (key << 8) | u32::from(device.get(index).copied().unwrap_or(0));
        }
        memo.convert((destination.id, Some(self.id)), key, || {
            self.shown_on(device, destination)
        })
    }

    /// [`Proof::display`], a lookup-table proof's conversions remembered in
    /// `memo` by the bytes that asked for them: the same colour, and once a
    /// colour rather than once a pixel.
    pub fn display_with(&self, device: &[u8], memo: &mut ProofMemo) -> (u8, u8, u8) {
        let View::Table(view) = &self.view else {
            return self.display(device);
        };
        let at = |index: usize| device.get(index).copied().unwrap_or(0);
        let bytes = [at(0), at(1), at(2), at(3)];
        let mut key = 0u32;
        for &byte in bytes.iter().take(self.channels) {
            key = (key << 8) | u32::from(byte);
        }
        memo.convert(self.id, key, || view.display(bytes))
    }

    /// **The proof of an sRGB colour**: its device leg at `intent`, then the
    /// display leg, `V(D(rgb))`.
    #[must_use]
    pub fn apply(&self, rgb: [u8; 3], intent: Intent) -> (u8, u8, u8) {
        self.display(self.device(rgb, intent).channels())
    }

    /// **What a colour is on the proof device** (`docs/design/icc.md`, "What
    /// a colour is on the proof device"): `components` of `space` as the
    /// device's components, at `intent`, the intent in force for the colour.
    ///
    /// A device colour of the proof device's own family is the device's
    /// value as it stands (10.3.2): DeviceGray on a grey proof, DeviceRGB on
    /// an RGB one and DeviceCMYK on a CMYK one, and DeviceGray on a CMYK
    /// proof is 10.4.2.3's `0 0 0 1−g`. Every other device colour is its sRGB
    /// reading — DeviceRGB itself, DeviceGray's grey, DeviceCMYK's 8.6.4.4
    /// light — through the device leg ([`Proof::device`]). A CIE-based or ICC
    /// colour is its own connection-space value through the output direction
    /// ([`Proof::device_from_connection`]): an ICC space's profile at
    /// `intent`, or the device leg of its light where the profile has
    /// nothing to convert through; `CalGray`'s and `CalRGB`'s closed forms
    /// adapted to D50 as the screen reads them; `/Lab`'s value itself. An
    /// `/Indexed` colour is its base's, a `/Separation` or `/DeviceN` colour
    /// its alternate's and an uncoloured pattern's its underlying space's,
    /// each by these same rules; a space read by its component count alone
    /// is the device space of that count.
    #[must_use]
    pub fn colour(&self, space: &ColorSpace, components: &[f64], intent: Intent) -> ProofColour {
        self.colour_with(space, components, &mut Vec::new(), intent)
    }

    /// [`Proof::colour`] for a caller converting once a pixel: a tint
    /// transform's outputs and a palette's entry are read into `scratch`,
    /// which the caller keeps, rather than into buffers of their own — the
    /// same colour.
    pub fn colour_with(
        &self,
        space: &ColorSpace,
        components: &[f64],
        scratch: &mut Vec<f64>,
        intent: Intent,
    ) -> ProofColour {
        // A component that is no number is nought, as the screen reads it.
        let at = |i: usize| {
            let value = components.get(i).copied().unwrap_or(0.0);
            if value.is_nan() {
                0.0
            } else {
                value.clamp(0.0, 1.0)
            }
        };
        match space {
            ColorSpace::DeviceGray => match self.channels {
                1 => ProofColour::bytes(&[crate::byte(at(0))]),
                4 => ProofColour::bytes(&[0, 0, 0, crate::byte(1.0 - at(0))]),
                _ => self.device([crate::byte(at(0)); 3], intent),
            },
            ColorSpace::DeviceRgb => {
                let rgb = [at(0), at(1), at(2)].map(crate::byte);
                if self.channels == 3 {
                    ProofColour::bytes(&rgb)
                } else {
                    self.device(rgb, intent)
                }
            }
            ColorSpace::DeviceCmyk => {
                if self.channels == 4 {
                    ProofColour::bytes(&[at(0), at(1), at(2), at(3)].map(crate::byte))
                } else {
                    let (r, g, b) = space.to_rgb(components);
                    self.device([r, g, b], intent)
                }
            }
            ColorSpace::Indexed { base, lookup, high } => {
                crate::palette_entry_into(base, lookup, *high, components, scratch);
                self.through(base, scratch, intent)
            }
            ColorSpace::Separation {
                alternate, tint, ..
            } => {
                tint.eval_into(components, scratch);
                self.through(alternate, scratch, intent)
            }
            ColorSpace::Icc { transforms, .. } => {
                let profile = transforms.profile();
                match profile.connection_value(intent, components) {
                    Some(pcs) => self.device_from_connection(pcs, profile.pcs == *b"Lab ", intent),
                    None => {
                        let (r, g, b) = space.to_rgb_in(components, super::Conversion { intent });
                        self.device([r, g, b], intent)
                    }
                }
            }
            ColorSpace::Approximated { components: n } => {
                let device = match n {
                    1 => ColorSpace::DeviceGray,
                    4 => ColorSpace::DeviceCmyk,
                    _ => ColorSpace::DeviceRgb,
                };
                self.colour_with(&device, components, scratch, intent)
            }
            ColorSpace::CalGray { white, gamma } => {
                let xyz = crate::cal_gray_xyz(*white, *gamma, at(0));
                self.device_from_connection(crate::adapted_d50(xyz, *white), false, intent)
            }
            ColorSpace::CalRgb {
                white,
                gamma,
                matrix,
            } => {
                let xyz = crate::cal_rgb_xyz(*gamma, matrix, [at(0), at(1), at(2)]);
                self.device_from_connection(crate::adapted_d50(xyz, *white), false, intent)
            }
            ColorSpace::Lab { range } => {
                let lab = crate::lab_components(range, components);
                self.device_from_connection(lab, true, intent)
            }
            ColorSpace::Pattern { base } => match base {
                Some(base) => self.colour_with(base, components, scratch, intent),
                None => self.device([0, 0, 0], intent),
            },
        }
    }

    /// The colour `space` gives the values `scratch` holds, read from a copy
    /// so the colour's own conversion can take `scratch` in turn, which keeps
    /// its allocation.
    fn through(&self, space: &ColorSpace, scratch: &mut Vec<f64>, intent: Intent) -> ProofColour {
        let values = std::mem::take(scratch);
        let colour = self.colour_with(space, &values, scratch, intent);
        *scratch = values;
        colour
    }

    /// **The light a colour on the proof device stands for on its canvas**:
    /// a grey proof's value in each channel and an RGB proof's three values,
    /// which composite as light on today's canvases, and a CMYK proof's ink
    /// through the display leg — what a buffer of light holds where the page
    /// composites in ink.
    #[must_use]
    pub fn light(&self, colour: &ProofColour) -> (u8, u8, u8) {
        match *colour.channels() {
            [grey] => (grey, grey, grey),
            [r, g, b] => (r, g, b),
            ref channels => self.display(channels),
        }
    }
}

/// Why profile bytes make no destination ([`Destination::new`];
/// `docs/design/output-pixel-models.md`, "A destination"): refused when the
/// destination is built, so a caller hears it once (ruling 2).
///
/// ```
/// # let mut profile = tinker_pdf_color::icc::SRGB_PROFILE.to_vec();
/// # let tag = |name: &[u8]| profile.windows(4).position(|four| four == name).unwrap_or(0);
/// # let (red, green) = (tag(b"rXYZ"), tag(b"gXYZ"));
/// # profile.copy_within(red + 4..red + 12, green + 4);
/// use tinker_pdf_color::icc::{Destination, DestinationError, Intent, SRGB_PROFILE};
///
/// let screen = Destination::new(SRGB_PROFILE, Intent::Perceptual)?;
/// assert_eq!(screen.apply([255, 0, 0]).channels(), [255, 0, 0]);
/// // By this one full red and full green are one colour, and nothing leads back from it.
/// let refused = Destination::new(&profile, Intent::Perceptual).err();
/// assert_eq!(refused, Some(DestinationError::NoOutputDirection));
/// # Ok::<(), DestinationError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DestinationError {
    /// [`Profile::parse`] refuses the bytes, for its reason.
    Profile(IccError),
    /// Nothing takes the connection space to the device: no `B2A*` table or
    /// `B2D*` tag, and no matrix or curve that inverts.
    ///
    /// Remedy: use a profile that is meant for output, as a printer's or a
    /// display's is.
    NoOutputDirection,
    /// A data space other than `GRAY`, `RGB ` and `CMYK`, by its signature:
    /// no layout holds its components.
    ///
    /// Remedy: use a profile of grey, RGB or CMYK.
    DataSpace([u8; 4]),
    /// A device link, an abstract or a named-colour profile, by its class,
    /// which has no device side to render to.
    ///
    /// Remedy: use a profile of a device: a printer's, a display's or a
    /// scanner's.
    Class([u8; 4]),
}

impl fmt::Display for DestinationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DestinationError::Profile(error) => write!(f, "{error}"),
            DestinationError::NoOutputDirection => write!(f, "{NO_OUTPUT}"),
            DestinationError::DataSpace(space) => write!(f, "{}", OfSpace(*space)),
            DestinationError::Class(class) => write!(f, "{}", OfClass(*class)),
        }
    }
}

impl std::error::Error for DestinationError {}

/// **An ICC destination**: sRGB compiled into a profile's device space —
/// IEC 61966-2-1's decode a 256-entry table a channel in s15.16,
/// `SRGB_TO_XYZ_D50` in s15.16, a Lab connection space through 8.6.5.4's
/// sampled cube root, and RC-20's output direction at one rendering intent,
/// as a soft proof's device leg takes sRGB light ([`Proof::device`]) — so
/// one compiled profile turns a render's every pixel into the device's
/// values (`docs/design/output-pixel-models.md`, "A destination"). Integers
/// per colour (ruling 4); one colour in, one out (ruling 5).
#[derive(Clone)]
pub struct Destination {
    profile: Profile,
    /// The bytes the profile was read from, which a bitmap of the device's
    /// values names and a PNG of them carries.
    bytes: Arc<[u8]>,
    /// The device's components: 1, 3 or 4.
    channels: usize,
    intent: Intent,
    output: Arc<Output>,
    /// Which destination this is, among every one this process has built:
    /// what a [`DestinationMemo`] knows its colours by.
    id: u64,
}

/// The data space and the intent, not the tables.
impl std::fmt::Debug for Destination {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Destination")
            .field("space", &String::from_utf8_lossy(&self.profile.space))
            .field("pcs", &String::from_utf8_lossy(&self.profile.pcs))
            .field("intent", &self.intent)
            .finish_non_exhaustive()
    }
}

/// Two destinations are one where their profiles' bytes and their intents
/// are.
impl PartialEq for Destination {
    fn eq(&self, other: &Self) -> bool {
        self.bytes == other.bytes && self.intent == other.intent
    }
}

impl Destination {
    /// The destination the profile `bytes` make at `intent` (relative
    /// colorimetric unless the caller names another).
    ///
    /// # Errors
    ///
    /// [`DestinationError`]: in order, the profile's own refusal, its class,
    /// its data space, and no transform out of the connection space at
    /// `intent` or, failing that, at relative colorimetric.
    pub fn new(bytes: &[u8], intent: Intent) -> Result<Destination, DestinationError> {
        let profile = Profile::parse(bytes).map_err(DestinationError::Profile)?;
        if matches!(&profile.class, b"link" | b"abst" | b"nmcl") {
            return Err(DestinationError::Class(profile.class));
        }
        let channels = match &profile.space {
            b"GRAY" => 1,
            b"RGB " => 3,
            b"CMYK" => 4,
            _ => return Err(DestinationError::DataSpace(profile.space)),
        };
        let compiled = |intent: Intent| {
            Output::compile(&profile, intent)
                .ok()
                .filter(|output| output.channels() == channels)
        };
        let output = compiled(intent)
            .or_else(|| compiled(Intent::RelativeColorimetric))
            .map(Arc::new)
            .ok_or(DestinationError::NoOutputDirection)?;
        static DESTINATIONS: AtomicU64 = AtomicU64::new(0);
        Ok(Destination {
            profile,
            bytes: Arc::from(bytes),
            channels,
            intent,
            output,
            id: DESTINATIONS.fetch_add(1, Ordering::Relaxed),
        })
    }

    /// How many components the device takes: 1, 3 or 4.
    #[must_use]
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// The device's data colour space, as its signature: `GRAY`, `RGB ` or
    /// `CMYK`.
    #[must_use]
    pub fn space(&self) -> [u8; 4] {
        self.profile.space
    }

    /// The rendering intent the destination converts in.
    #[must_use]
    pub fn intent(&self) -> Intent {
        self.intent
    }

    /// The profile's bytes.
    #[must_use]
    pub fn profile_bytes(&self) -> &Arc<[u8]> {
        &self.bytes
    }

    /// **An sRGB colour on the device**: `rgb` decoded to linear light, into
    /// D50 XYZ, into the profile's connection space and through its output
    /// direction, each component rounded to a byte.
    #[must_use]
    pub fn apply(&self, rgb: [u8; 3]) -> ProofColour {
        self.device_of_xyz(srgb_to_xyz(rgb))
    }

    /// [`Destination::apply`], what it converted remembered in `memo` by the
    /// colour that asked for it: the same colour, once a colour rather than
    /// once a pixel.
    pub fn apply_with(&self, rgb: [u8; 3], memo: &mut DestinationMemo) -> ProofColour {
        let key = (u32::from(rgb[0]) << 16) | (u32::from(rgb[1]) << 8) | u32::from(rgb[2]);
        memo.convert((self.id, None), key, || self.apply(rgb))
    }

    /// D50 XYZ in s15.16 into the profile's connection space and through its
    /// output direction, each component rounded to a byte.
    fn device_of_xyz(&self, xyz: [i64; 3]) -> ProofColour {
        let pcs = if self.profile.pcs == *b"Lab " {
            xyz_to_lab_fixed(xyz)
        } else {
            xyz
        };
        let value = pcs.map(|component| component as f64 / ONE as f64);
        ProofColour::of(self.output.apply(value).channels())
    }
}

/// What a destination has converted, remembered by the colour that asked
/// for it — an sRGB colour's three bytes, or a proof device's components
/// shown on the destination ([`Proof::shown_on_with`]) — in a slot that
/// colour chooses: 4 096 slots, each the colour beside its device values, so
/// two colours that share a slot convert again rather than answer for each
/// other. Every colour is the one the conversion gives; only the work is
/// shared. Handed to another destination, or another proof, it forgets what
/// it held first.
pub struct DestinationMemo {
    slots: Box<[Option<(u32, ProofColour)>]>,
    /// The destination the slots hold colours of, by its `id`, and the proof
    /// they are shown through, where one is.
    owner: Option<(u64, Option<u64>)>,
}

impl Default for DestinationMemo {
    fn default() -> DestinationMemo {
        DestinationMemo {
            slots: vec![None; MEMO_SLOTS].into_boxed_slice(),
            owner: None,
        }
    }
}

impl std::fmt::Debug for DestinationMemo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let held = self.slots.iter().filter(|slot| slot.is_some()).count();
        f.debug_struct("DestinationMemo")
            .field("held", &held)
            .finish_non_exhaustive()
    }
}

impl DestinationMemo {
    /// The device values of the colour `key` under `owner`, converted by
    /// `convert` unless this memo holds them.
    fn convert(
        &mut self,
        owner: (u64, Option<u64>),
        key: u32,
        convert: impl FnOnce() -> ProofColour,
    ) -> ProofColour {
        if self.owner != Some(owner) {
            self.slots.fill(None);
            self.owner = Some(owner);
        }
        let shift = 64 - MEMO_SLOTS.trailing_zeros();
        let at = (u64::from(key).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> shift) as usize;
        if let Some(Some((held, colour))) = self.slots.get(at) {
            if *held == key {
                return *colour;
            }
        }
        let colour = convert();
        if let Some(slot) = self.slots.get_mut(at) {
            *slot = Some((key, colour));
        }
        colour
    }
}

/// A connection-space component in s15.16, from a real number: zero for one
/// that is not a number, and held within ±1 024.
fn quantize(value: f64) -> i64 {
    if value.is_nan() {
        return 0;
    }
    // Within ±1 024, so the product with 65 536 is exact and fits.
    (value.clamp(-1024.0, 1024.0) * ONE as f64).round() as i64
}

// ---- the device leg's way into the connection space -------------------------

/// IEC 61966-2-1's decode at each byte, linear light in s15.16.
fn srgb_decode() -> &'static [i64; 256] {
    static TABLE: OnceLock<[i64; 256]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = [0i64; 256];
        for (byte, slot) in table.iter_mut().enumerate() {
            let encoded = byte as f64 / 255.0;
            // Linear near zero, so the slope stays finite where a plain
            // power would flatten.
            let linear = if encoded <= 0.040_45 {
                encoded / 12.92
            } else {
                tinker_pdf_math::pow((encoded + 0.055) / 1.055, 2.4)
            };
            *slot = (linear * ONE as f64).round() as i64;
        }
        table
    })
}

/// `SRGB_TO_XYZ_D50` in s15.16.
fn srgb_to_xyz_matrix() -> &'static [[i64; 3]; 3] {
    static MATRIX: OnceLock<[[i64; 3]; 3]> = OnceLock::new();
    MATRIX.get_or_init(|| {
        SRGB_TO_XYZ_D50.map(|row| row.map(|entry| (entry * ONE as f64).round() as i64))
    })
}

/// An sRGB colour as D50 XYZ in s15.16: each byte through the decode table,
/// then the matrix.
fn srgb_to_xyz(rgb: [u8; 3]) -> [i64; 3] {
    let decode = srgb_decode();
    let linear = rgb.map(|byte| decode[usize::from(byte)]);
    srgb_to_xyz_matrix().map(|row| {
        let sum: i64 = row
            .iter()
            .zip(linear)
            .map(|(entry, value)| entry * value)
            .sum();
        round_shift(sum, 16)
    })
}

/// Fractional bits of the Lab conversions' fixed point.
const FRACTION: u32 = 32;

/// 1.0 in [`FRACTION`] bits.
const UNIT: i64 = 1 << FRACTION;

/// D50 white the Lab relation reads against (`crate::lab_to_xyz`'s), its
/// reciprocal and itself in [`FRACTION`] bits.
struct LabWhite {
    /// Each component's reciprocal, in s15.16: XYZ in s15.16 times it is the
    /// ratio in [`FRACTION`] bits.
    reciprocal: [i64; 3],
    /// Each component in [`FRACTION`] bits.
    white: [i64; 3],
    /// 8.6.5.4's cube root sampled at every 1/4 096 of the ratio from 0 to 2,
    /// in [`FRACTION`] bits.
    root: Box<[i64]>,
}

/// How finely [`LabWhite::root`] samples the ratio: 2^12 points to the unit.
const ROOT_BITS: u32 = 12;

/// The largest ratio [`LabWhite::root`] holds: two, past which a component
/// is held there.
const ROOT_TOP: i64 = 2 * UNIT;

/// The ratio below which 8.6.5.4's relation is a line: `(6/29)³`.
const LAB_BREAK: f64 = (6.0 / 29.0) * (6.0 / 29.0) * (6.0 / 29.0);

/// The white, its reciprocals and the sampled root, built once through
/// `tinker_pdf_math`.
fn lab_white() -> &'static LabWhite {
    static WHITE: OnceLock<LabWhite> = OnceLock::new();
    WHITE.get_or_init(|| {
        let white = crate::lab_to_xyz(100.0, 0.0, 0.0);
        let points = (2usize << ROOT_BITS) + 1;
        let root = (0..points)
            .map(|index| {
                let ratio = index as f64 / f64::from(1u32 << ROOT_BITS);
                (lab_f(ratio) * UNIT as f64).round() as i64
            })
            .collect();
        LabWhite {
            reciprocal: white.map(|component| (ONE as f64 / component).round() as i64),
            white: white.map(|component| (component * UNIT as f64).round() as i64),
            root,
        }
    })
}

/// 8.6.5.4's forward relation at the ratio `t`: the cube root above
/// [`LAB_BREAK`], the line below it.
fn lab_f(t: f64) -> f64 {
    const DELTA: f64 = 6.0 / 29.0;
    if t > LAB_BREAK {
        tinker_pdf_math::cbrt(t)
    } else {
        t / (3.0 * DELTA * DELTA) + 4.0 / 29.0
    }
}

/// `t / (3δ²) + 4/29` in [`FRACTION`] bits, for a ratio on the line.
fn lab_line(t: i64) -> i64 {
    const DELTA: f64 = 6.0 / 29.0;
    static SLOPE: OnceLock<(i64, i64)> = OnceLock::new();
    let (slope, offset) = *SLOPE.get_or_init(|| {
        (
            (UNIT as f64 / (3.0 * DELTA * DELTA)).round() as i64,
            (4.0 / 29.0 * UNIT as f64).round() as i64,
        )
    });
    let product = (i128::from(t) * i128::from(slope)) >> FRACTION;
    product as i64 + offset
}

/// 8.6.5.4's forward relation at a ratio in [`FRACTION`] bits: the sampled
/// root, read linearly between its two points either side, above the
/// break; the line, which needs no table, below it.
fn lab_f_fixed(white: &LabWhite, t: i64) -> i64 {
    static BREAK: OnceLock<i64> = OnceLock::new();
    let at_break = *BREAK.get_or_init(|| (LAB_BREAK * UNIT as f64).round() as i64);
    if t <= at_break {
        return lab_line(t);
    }
    let t = t.min(ROOT_TOP);
    let shift = FRACTION - ROOT_BITS;
    let index = (t >> shift) as usize;
    let fraction = t & ((1 << shift) - 1);
    let low = white.root.get(index).copied().unwrap_or(0);
    let high = white.root.get(index + 1).copied().unwrap_or(low);
    low + (((high - low) * fraction + (1 << (shift - 1))) >> shift)
}

/// D50 XYZ in s15.16 as CIE L*a*b* in s15.16 (8.6.5.4), each component's
/// ratio to the white in [`FRACTION`] bits through [`lab_f_fixed`].
fn xyz_to_lab_fixed(xyz: [i64; 3]) -> [i64; 3] {
    let white = lab_white();
    let f = |channel: usize| {
        let ratio = xyz[channel] * white.reciprocal[channel];
        lab_f_fixed(white, ratio)
    };
    let (fx, fy, fz) = (f(0), f(1), f(2));
    let shift = FRACTION - 16;
    [
        round_shift(116 * fy - 16 * UNIT, shift),
        round_shift(500 * (fx - fy), shift),
        round_shift(200 * (fy - fz), shift),
    ]
}

/// CIE L*a*b* in s15.16 as D50 XYZ in [`FRACTION`] bits (8.6.5.4 run
/// backwards): the cube in fixed point above `6/29`, the line below it.
fn lab_to_xyz_fixed(lab: [i64; 3]) -> [i64; 3] {
    const DELTA: f64 = 6.0 / 29.0;
    static LINE: OnceLock<(i64, i64, i64)> = OnceLock::new();
    let (delta, slope, offset) = *LINE.get_or_init(|| {
        (
            (DELTA * UNIT as f64).round() as i64,
            (3.0 * DELTA * DELTA * UNIT as f64).round() as i64,
            (4.0 / 29.0 * UNIT as f64).round() as i64,
        )
    });
    let white = lab_white();
    let widen = FRACTION - 16;
    let (l, a, b) = (lab[0] << widen, lab[1] << widen, lab[2] << widen);
    let fy = divided(l + 16 * UNIT, 116);
    let fx = fy + divided(a, 500);
    let fz = fy - divided(b, 200);
    let inverse = |t: i64| -> i64 {
        if t > delta {
            let square = (i128::from(t) * i128::from(t)) >> FRACTION;
            ((square * i128::from(t)) >> FRACTION) as i64
        } else {
            ((i128::from(t - offset) * i128::from(slope)) >> FRACTION) as i64
        }
    };
    let ratios = [inverse(fx), inverse(fy), inverse(fz)];
    [0, 1, 2].map(|channel| {
        ((i128::from(ratios[channel]) * i128::from(white.white[channel])) >> FRACTION) as i64
    })
}

/// `value` over `divisor`, rounded to the nearest, a half away from zero.
fn divided(value: i64, divisor: i64) -> i64 {
    let half = divisor / 2;
    if value >= 0 {
        (value + half) / divisor
    } else {
        (value - half) / divisor
    }
}

// ---- the display leg -------------------------------------------------------

/// IEC 61966-2-1's encode sampled at every 1/16 384 of linear light, the
/// display leg's last stage: its index rounded, the step `12.92 × 255 /
/// (2 × 16 384)`, a tenth of a level, at the steepest point of the curve.
fn srgb_encode_table() -> &'static [u8] {
    static TABLE: OnceLock<Box<[u8]>> = OnceLock::new();
    TABLE.get_or_init(|| {
        (0..=ENCODE_STEPS)
            .map(|index| crate::srgb_encode(index as f64 / ENCODE_STEPS as f64))
            .collect()
    })
}

/// Intervals [`srgb_encode_table`] divides linear light into.
const ENCODE_STEPS: i64 = 1 << 14;

/// Linear light in s15.16 as an sRGB byte.
fn encode16(linear: i64) -> u8 {
    let index = (linear.clamp(0, ONE) * ENCODE_STEPS + ONE / 2) / ONE;
    srgb_encode_table()
        .get(index as usize)
        .copied()
        .unwrap_or(0)
}

/// Linear light in [`FRACTION`] bits as an sRGB byte.
fn encode32(linear: i64) -> u8 {
    let index = (i128::from(linear.clamp(0, UNIT)) * i128::from(ENCODE_STEPS)
        + i128::from(UNIT / 2))
        >> FRACTION;
    srgb_encode_table()
        .get(index as usize)
        .copied()
        .unwrap_or(0)
}

/// What a proof's display leg converts through.
#[derive(Clone)]
enum View {
    /// A grey proof: each of the 256 device bytes' sRGB, and its D50 XYZ in
    /// s15.16.
    Grey {
        shown: Box<[[u8; 3]; 256]>,
        xyz: Box<[[i64; 3]; 256]>,
    },
    /// A matrix/TRC proof.
    Matrix {
        /// Each channel's curve at the 256 bytes, linear light in s15.16.
        curves: Box<[[i64; 256]; 3]>,
        /// The profile's columns, scaled by the media white where the paper
        /// is shown, times XYZ-to-sRGB, in s15.16.
        matrix: [[i64; 3]; 3],
        /// The same columns alone, in s15.16, a row an XYZ component: the
        /// way into the connection space.
        columns: [[i64; 3]; 3],
    },
    /// A lookup-table proof of three or four channels.
    Table(Box<TableView>),
}

impl View {
    /// The kind of view, for a proof's `Debug`.
    fn kind(&self) -> &'static str {
        match self {
            View::Grey { .. } => "grey",
            View::Matrix { .. } => "matrix",
            View::Table(_) => "table",
        }
    }

    /// The display leg of `profile`'s device of `channels` components at
    /// `display`'s intent: the first source ICC.1 8.10.2's order names for
    /// it among the profile's `A2B*` tables of that many inputs and its
    /// model, a table that does not read passed over; `None` where it
    /// carries none. A `D2B*` tag's elements are no display leg of this
    /// proof's.
    fn compile(profile: &Profile, display: ProofDisplay, channels: usize) -> Option<View> {
        let intent = display.intent();
        for step in intent.order() {
            match step {
                Step::Pipeline(_) => {}
                Step::Table(tag) => {
                    let Some((_, element)) = profile.tables.at(tag) else {
                        continue;
                    };
                    let Ok(lut) = profile.tables.read_table(element) else {
                        continue;
                    };
                    if lut.inputs != channels || lut.outputs != 3 {
                        continue;
                    }
                    // A version 5 profile's `A2B3` is ICC-absolute already.
                    let view = TableView::new(lut, profile.scale_for(intent, tag == 3));
                    return Some(if channels == 1 {
                        View::Grey {
                            shown: grey_table(|grey| view.display([grey, 0, 0, 0])),
                            xyz: grey_connection(|grey| {
                                view.xyz([grey, 0, 0, 0])
                                    .map(|component| round_shift(component, FRACTION - 16))
                            }),
                        }
                    } else {
                        View::Table(Box::new(view))
                    });
                }
                Step::Model => {
                    let media = profile.scale_for(intent, false);
                    match (&profile.model, channels) {
                        (Some(Model::MatrixTrc { columns, curves }), 3) => {
                            return Some(matrix_view(columns, curves, media))
                        }
                        (Some(Model::Grey { lab, curve }), 1) => {
                            return Some(View::Grey {
                                shown: grey_table(|grey| {
                                    let xyz = grey_model(*lab, curve, media, grey);
                                    let linear =
                                        crate::xyz_d50_to_linear_srgb(xyz[0], xyz[1], xyz[2]);
                                    let [r, g, b] = linear.map(crate::srgb_encode);
                                    (r, g, b)
                                }),
                                xyz: grey_connection(|grey| {
                                    grey_model(*lab, curve, media, grey).map(quantize)
                                }),
                            })
                        }
                        _ => {}
                    }
                }
            }
        }
        None
    }
}

/// A grey proof's 256 colours, each `colour` of its byte.
fn grey_table(colour: impl Fn(u8) -> (u8, u8, u8)) -> Box<[[u8; 3]; 256]> {
    let mut table = Box::new([[0u8; 3]; 256]);
    for (grey, slot) in (0..=u8::MAX).zip(table.iter_mut()) {
        let (r, g, b) = colour(grey);
        *slot = [r, g, b];
    }
    table
}

/// A grey proof's 256 connection-space values, each `xyz` of its byte.
fn grey_connection(xyz: impl Fn(u8) -> [i64; 3]) -> Box<[[i64; 3]; 256]> {
    let mut table = Box::new([[0i64; 3]; 256]);
    for (grey, slot) in (0..=u8::MAX).zip(table.iter_mut()) {
        *slot = xyz(grey);
    }
    table
}

/// A grey model's colour at the device byte `grey`, exactly, as D50 XYZ:
/// its curve's value on the PCS white under XYZ, or as `L*` under Lab,
/// scaled by `media` where the paper is shown.
fn grey_model(lab: bool, curve: &Curve, media: Option<[f64; 3]>, grey: u8) -> [f64; 3] {
    let value = curve.eval(f64::from(grey) / 255.0);
    let xyz = if lab {
        crate::lab_to_xyz(value * 100.0, 0.0, 0.0)
    } else {
        PCS_WHITE.map(|white| white * value)
    };
    let scale = media.unwrap_or([1.0; 3]);
    [xyz[0] * scale[0], xyz[1] * scale[1], xyz[2] * scale[2]]
}

/// A matrix/TRC model's display leg: each curve sampled at the 256 bytes in
/// s15.16, and `XYZ_D50_TO_SRGB` times the columns, each scaled by `media`
/// where the paper is shown, in s15.16 — as `Transform::compile` folds them.
fn matrix_view(columns: &[[f64; 3]; 3], curves: &[Curve; 3], media: Option<[f64; 3]>) -> View {
    let scale = media.unwrap_or([1.0; 3]);
    let mut matrix = [[0i64; 3]; 3];
    for (row, out) in matrix.iter_mut().enumerate() {
        for (channel, slot) in out.iter_mut().enumerate() {
            let entry: f64 = (0..3)
                .map(|axis| XYZ_D50_TO_SRGB[row][axis] * scale[axis] * columns[channel][axis])
                .sum();
            *slot = (entry * ONE as f64).round() as i64;
        }
    }
    let mut connection = [[0i64; 3]; 3];
    for (axis, out) in connection.iter_mut().enumerate() {
        for (channel, slot) in out.iter_mut().enumerate() {
            *slot = (scale[axis] * columns[channel][axis] * ONE as f64).round() as i64;
        }
    }
    let mut sampled = Box::new([[0i64; 256]; 3]);
    for (curve, table) in curves.iter().zip(sampled.iter_mut()) {
        for (byte, slot) in table.iter_mut().enumerate() {
            let linear = curve.eval(byte as f64 / 255.0).clamp(0.0, 1.0);
            *slot = (linear * ONE as f64).round() as i64;
        }
    }
    View::Matrix {
        curves: sampled,
        matrix,
        columns: connection,
    }
}

/// A matrix/TRC proof's display leg at `rgb`: each byte's light, the matrix
/// in s15.16, each channel encoded.
fn matrix_display(curves: &[[i64; 256]; 3], matrix: &[[i64; 3]; 3], rgb: [u8; 3]) -> (u8, u8, u8) {
    let linear = [0, 1, 2].map(|channel| curves[channel][usize::from(rgb[channel])]);
    let [r, g, b] = matrix.map(|row| {
        let sum: i64 = row
            .iter()
            .zip(linear)
            .map(|(entry, value)| entry * value)
            .sum();
        encode16(round_shift(sum, 16))
    });
    (r, g, b)
}

/// A lookup-table proof's display leg: the profile's `A2B*` table in
/// integers.
#[derive(Clone)]
struct TableView {
    lut: Arc<Lut>,
    /// Each input channel's curve at the 256 bytes, 16-bit.
    input: Vec<[u16; 256]>,
    /// An `mAB `'s matrix after its grid, nine entries and three offsets, in
    /// s15.16.
    matrix: Option<[i64; 12]>,
    /// The media white over the PCS white where the paper is shown, or the
    /// inverse where an ICC-absolute table shows media-relative colour, in
    /// [`FRACTION`] bits.
    media: Option<[i64; 3]>,
}

impl TableView {
    /// The display leg of `lut`, scaled in XYZ by `media` where that is given.
    fn new(lut: Arc<Lut>, media: Option<[f64; 3]>) -> TableView {
        let input = (0..lut.inputs)
            .map(|channel| {
                let table = lut.input_tables.get(channel).map_or(&[][..], Vec::as_slice);
                let mut sampled = [0u16; 256];
                for (byte, slot) in sampled.iter_mut().enumerate() {
                    *slot = interpolate(table, byte as f64 / 255.0);
                }
                sampled
            })
            .collect();
        let matrix = lut
            .matrix
            .filter(|_| lut.matrix_stage == MatrixStage::AfterGrid)
            .map(|entries| entries.map(|entry| (entry * ONE as f64).round() as i64));
        let media = media.map(|scale| scale.map(|factor| (factor * UNIT as f64).round() as i64));
        TableView {
            lut,
            input,
            matrix,
            media,
        }
    }

    /// The table's colour at the device bytes `bytes`, its first
    /// [`Lut::inputs`] read, as sRGB: [`TableView::xyz`], then the matrix
    /// into sRGB.
    fn display(&self, bytes: [u8; 4]) -> (u8, u8, u8) {
        let xyz = self.xyz(bytes);
        let [r, g, b] = xyz_to_srgb_matrix().map(|row| {
            let sum: i128 = row
                .iter()
                .zip(xyz)
                .map(|(entry, value)| i128::from(*entry) * i128::from(value))
                .sum();
            encode32((sum >> FRACTION) as i64)
        });
        (r, g, b)
    }

    /// The table's colour at the device bytes `bytes` as D50 XYZ in
    /// [`FRACTION`] bits: input curves, grid, M curves and matrix where the
    /// table carries them, output curves, the connection space to XYZ, and
    /// the media where it is given.
    fn xyz(&self, bytes: [u8; 4]) -> [i64; 3] {
        let lut = &self.lut;
        let mut coords = [0u32; 4];
        for (channel, slot) in coords.iter_mut().enumerate().take(lut.inputs.min(4)) {
            *slot = u32::from(
                self.input
                    .get(channel)
                    .map_or(0, |table| table[usize::from(bytes[channel])]),
            );
        }
        let mut values = [0u32; 3];
        for (channel, slot) in values.iter_mut().enumerate() {
            *slot = if lut.clut.is_empty() {
                coords.get(channel).copied().unwrap_or(0)
            } else {
                grid16(lut, &coords, channel)
            };
        }
        if lut.matrix_stage == MatrixStage::AfterGrid {
            if let Some(tables) = &lut.m_tables {
                for (channel, slot) in values.iter_mut().enumerate() {
                    if let Some(table) = tables.get(channel) {
                        *slot = through16(table, *slot);
                    }
                }
            }
            if let Some(matrix) = &self.matrix {
                values = matrix16(matrix, values);
            }
        }
        for (channel, slot) in values.iter_mut().enumerate() {
            if let Some(table) = lut.output_tables.get(channel) {
                *slot = through16(table, *slot);
            }
        }
        let mut xyz = if lut.lab {
            lab_to_xyz_fixed(lab_fixed(values, lut.lab_scale))
        } else {
            // `u1Fixed15`: 1.0 at `8000h`, so a value is its 32-bit fraction
            // shifted up by seventeen.
            values.map(|value| i64::from(value) << (FRACTION - 15))
        };
        if let Some(media) = &self.media {
            for (component, factor) in xyz.iter_mut().zip(media) {
                *component = ((i128::from(*component) * i128::from(*factor)) >> FRACTION) as i64;
            }
        }
        xyz
    }
}

/// `XYZ_D50_TO_SRGB` in [`FRACTION`] bits.
fn xyz_to_srgb_matrix() -> &'static [[i64; 3]; 3] {
    static MATRIX: OnceLock<[[i64; 3]; 3]> = OnceLock::new();
    MATRIX.get_or_init(|| {
        XYZ_D50_TO_SRGB.map(|row| row.map(|entry| (entry * UNIT as f64).round() as i64))
    })
}

/// Channel `channel` of `lut`'s grid at 16-bit coordinates `coords`:
/// multilinear at the grid's own nodes, each axis's fraction of its cell in
/// 16 bits, one axis at a time, each step rounded to the nearest.
fn grid16(lut: &Lut, coords: &[u32; 4], channel: usize) -> u32 {
    let inputs = lut.inputs.min(4);
    let mut base = [0usize; 4];
    let mut fraction = [0u64; 4];
    for axis in 0..inputs {
        let points = lut.grids.get(axis).copied().unwrap_or(2).max(2);
        let last = points as u64 - 1;
        let position = u64::from(coords[axis].min(65_535)) * last;
        let index = ((position / 65_535) as usize).min(points - 2);
        let remainder = position - index as u64 * 65_535;
        base[axis] = index;
        fraction[axis] = (remainder * 65_536 + 32_767) / 65_535;
    }
    blend16(lut, inputs, 0, 0, channel, &base, &fraction).min(65_535) as u32
}

/// The grid interpolated over the axes from `axis` on, the axes before it
/// fixed at the node index `offset` they make: linearly along `axis` between
/// the cell's two nodes, its fraction in 16 bits.
fn blend16(
    lut: &Lut,
    inputs: usize,
    axis: usize,
    offset: usize,
    channel: usize,
    base: &[usize; 4],
    fraction: &[u64; 4],
) -> u64 {
    if axis == inputs {
        let at = offset * lut.outputs + channel;
        return u64::from(lut.clut.get(at).copied().unwrap_or(0));
    }
    let points = lut.grids.get(axis).copied().unwrap_or(2).max(2);
    let cell = base[axis];
    let low = blend16(
        lut,
        inputs,
        axis + 1,
        offset * points + cell,
        channel,
        base,
        fraction,
    );
    let weight = fraction[axis].min(65_536);
    if weight == 0 {
        return low;
    }
    let next = (cell + 1).min(points - 1);
    let high = blend16(
        lut,
        inputs,
        axis + 1,
        offset * points + next,
        channel,
        base,
        fraction,
    );
    (low * (65_536 - weight) + high * weight + 32_768) >> 16
}

/// A sampled curve at the 16-bit `value`, read linearly between its two
/// entries either side, the fraction in 16 bits; an empty table is the
/// identity.
fn through16(table: &[u16], value: u32) -> u32 {
    match table.len() {
        0 => value.min(65_535),
        1 => u32::from(table[0]),
        entries => {
            let last = entries as u64 - 1;
            let position = u64::from(value.min(65_535)) * last;
            let index = ((position / 65_535) as usize).min(entries - 2);
            let remainder = position - index as u64 * 65_535;
            let weight = ((remainder * 65_536 + 32_767) / 65_535) as i64;
            let (low, high) = (i64::from(table[index]), i64::from(table[index + 1]));
            (low + (((high - low) * weight + 32_768) >> 16)).clamp(0, 65_535) as u32
        }
    }
}

/// An `mAB `'s matrix and offsets (ICC.1 10.10.5) over 16-bit values, each
/// result held to the currency, as the clause clips it.
fn matrix16(matrix: &[i64; 12], values: [u32; 3]) -> [u32; 3] {
    [0usize, 1, 2].map(|row| {
        let sum: i64 = (0..3)
            .map(|column| matrix[3 * row + column] * i64::from(values[column]))
            .sum::<i64>()
            + matrix[9 + row] * 65_535;
        round_shift(sum, 16).clamp(0, 65_535) as u32
    })
}

/// A table's 16-bit connection-space values as CIE L*a*b* in s15.16, in the
/// table's own scale: `L*` 100 at `FF00h` and `a*`, `b*` 0 at `8000h` in
/// version 2's legacy encoding, `L*` 100 at `FFFFh` in the full one.
fn lab_fixed(values: [u32; 3], scale: LabScale) -> [i64; 3] {
    let top: i64 = match scale {
        LabScale::Legacy => 65_280,
        LabScale::Full => 65_535,
    };
    let of = |value: u32, range: i64| divided(i64::from(value) * range * ONE, top);
    [
        of(values[0], 100),
        of(values[1], 255) - 128 * ONE,
        of(values[2], 255) - 128 * ONE,
    ]
}
