//! What decoding may cost.
//!
//! A number a context has learnt to expect takes next to no bits, so the size
//! of a file bounds neither how much its compressed parts declare nor how long
//! they take to read. A [`Budget`] bounds both.

use crate::scene::Refused;

/// The most bytes that what is decoded under one [`Budget`] may hold.
///
/// They are counted as values are read, and never reserved from a stated
/// count. What would pass the cap is refused, [`Refused::TooLarge`], and the
/// rest of its scene stands.
///
/// | | Bytes |
/// | --- | --- |
/// | The most any fixture in this repository holds: a hundred bytes of three thousand still frames | 132 128 |
/// | A hundred bones moved for a minute at thirty frames a second | 7 920 000 |
/// | A million triangles with normals and a texture, while their updates are read | 82 000 000 |
/// | A 200-page comic archive | 0 |
/// | A dense fixed document | 0 |
/// | A 300-page reflowable book | 0 |
/// | **This cap** | **256 MiB** |
///
/// The three zeros are facts about those formats: none of them holds 3D
/// artwork. The tests that fire it lower the budget to a hundred frames, and to
/// two hundred triangles.
pub const MAX_DECODED_BYTES: u64 = 256 << 20;

/// The most steps that decoding under one [`Budget`] may take: one for each
/// symbol read, each corner of a mesh gone past to find what is round a
/// position, and each pair of normals compared.
///
/// What would pass the cap is refused, [`Refused::TooLong`], and the rest of
/// its scene stands.
///
/// | | Steps |
/// | --- | --- |
/// | The most any fixture in this repository takes: a few hundred bytes of five thousand triangles, read in every way there is | 480 844 |
/// | A hundred bones moved for a minute at thirty frames a second | 2 520 000 |
/// | A million triangles with normals and a texture, read from their updates | about 143 000 000 |
/// | A 200-page comic archive | 0 |
/// | A dense fixed document | 0 |
/// | A 300-page reflowable book | 0 |
/// | **This cap** | **268 435 456** |
///
/// The zeros are [`MAX_DECODED_BYTES`]'s, and so are the tests.
pub const MAX_DECODE_STEPS: u64 = 1 << 28;

/// What decoding may still cost.
///
/// One is for whatever is held at once: the mesh or the motion somebody asked
/// for, or all that one picture shows. Something refused gives back the bytes it
/// had taken, since nothing of it is kept, and its steps are spent.
#[derive(Clone, Debug)]
pub struct Budget {
    bytes: u64,
    steps: u64,
}

impl Default for Budget {
    fn default() -> Budget {
        Budget::new()
    }
}

impl Budget {
    /// As much as there may be: [`MAX_DECODED_BYTES`] and
    /// [`MAX_DECODE_STEPS`].
    pub fn new() -> Budget {
        Budget::of(MAX_DECODED_BYTES, MAX_DECODE_STEPS)
    }

    /// A budget of so many bytes and steps, neither past its cap.
    pub fn of(bytes: u64, steps: u64) -> Budget {
        Budget {
            bytes: bytes.min(MAX_DECODED_BYTES),
            steps: steps.min(MAX_DECODE_STEPS),
        }
    }

    /// Decodes one thing.
    pub(crate) fn one<T>(
        &mut self,
        decode: impl FnOnce(&mut Budget) -> Result<T, Refused>,
    ) -> Result<T, Refused> {
        let bytes = self.bytes;
        let decoded = decode(self);
        if decoded.is_err() {
            self.settle(bytes, 0);
        }
        decoded
    }

    /// How many bytes are left.
    pub(crate) fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Gives back what was taken since there were so many bytes left, but for
    /// those that are still held.
    pub(crate) fn settle(&mut self, before: u64, held: u64) {
        self.bytes = before.saturating_sub(held);
    }

    /// Takes the bytes of one more `T` to be held.
    pub(crate) fn keep<T>(&mut self) -> Result<(), Refused> {
        self.hold(size_of::<T>() as u64)
    }

    /// Takes bytes to be held.
    pub(crate) fn hold(&mut self, bytes: u64) -> Result<(), Refused> {
        self.bytes = self.bytes.checked_sub(bytes).ok_or(Refused::TooLarge)?;
        Ok(())
    }

    /// Takes steps.
    pub(crate) fn step(&mut self, steps: u64) -> Result<(), Refused> {
        self.steps = self.steps.checked_sub(steps).ok_or(Refused::TooLong)?;
        Ok(())
    }
}
