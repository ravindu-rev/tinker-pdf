//! What decoding and drawing may cost.
//!
//! A number a context has learnt to expect takes next to no bits, so the size
//! of a file bounds neither how much its compressed parts declare nor how long
//! they take to read. Nor does it bound how often a picture's samples are gone
//! over by what is drawn on them. A [`Budget`] bounds all three.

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

/// The most samples that drawing under one [`Budget`] may take past those that
/// are free: one for each sample of each pixel that a face or a line is laid on or
/// that is shown, one for each corner, each face, each part of a model and each
/// place along a line gone past, one more of these for each section it is held to,
/// one for each shader, each light and each texture a colour is worked out from,
/// and what putting the textures together takes. What is seen through takes four
/// times as many for each of its pixels, and as much again where it has to be
/// counted first.
///
/// 512 are free for each pixel of a picture, so that an artwork is drawn as well on
/// a page seen very near as on the whole of it. They are free where the pixel is,
/// in one of up to 256 by 256 parts of the picture, and not where others are. Going
/// over what there is, to find where it lies, is not free.
///
/// All of it is worked out before anything is drawn. What would pass the cap is
/// refused, [`Refused::TooLong`], and with it the picture.
///
/// | | Samples |
/// | --- | --- |
/// | The most any fixture in this repository takes: twenty-four sheets one sees through, over 128 pixels by 128 | 50 625 318 |
/// | A million triangles that lie three deep on a sheet of A4 at 300 dots an inch | about 2 100 000 |
/// | The same, seen through | about 3 600 000 000 |
/// | A 200-page comic archive | 0 |
/// | A dense fixed document | 0 |
/// | A 300-page reflowable book | 0 |
/// | **This cap** | **4 294 967 296** |
///
/// The zeros are [`MAX_DECODED_BYTES`]'s, and the test that fires it lowers the
/// budget too.
pub const MAX_DRAWN_SAMPLES: u64 = 1 << 32;

/// How many samples are free for each pixel of a picture, at the most.
const FREE_SAMPLES: u64 = 512;

/// What decoding and drawing may still cost.
///
/// One is for whatever is held at once: the mesh or the motion somebody asked
/// for, or all that one picture shows. Something refused gives back the bytes it
/// had taken, since nothing of it is kept, and its steps and samples are spent.
#[derive(Clone, Debug)]
pub struct Budget {
    bytes: u64,
    steps: u64,
    samples: u64,
    free: u64,
}

impl Default for Budget {
    fn default() -> Budget {
        Budget::new()
    }
}

impl Budget {
    /// As much as there may be: [`MAX_DECODED_BYTES`], [`MAX_DECODE_STEPS`] and
    /// [`MAX_DRAWN_SAMPLES`].
    pub fn new() -> Budget {
        Budget::of(MAX_DECODED_BYTES, MAX_DECODE_STEPS)
    }

    /// A budget of so many bytes and steps, neither past its cap.
    pub fn of(bytes: u64, steps: u64) -> Budget {
        Budget {
            bytes: bytes.min(MAX_DECODED_BYTES),
            steps: steps.min(MAX_DECODE_STEPS),
            samples: MAX_DRAWN_SAMPLES,
            free: FREE_SAMPLES,
        }
    }

    /// A budget of so much of each, where [`Budget::of`] and [`Budget::drawing`] go no
    /// further than the caps here.
    ///
    /// Plumbing: whoever reads artwork out of a document holds the scene to what the
    /// document is held to.
    #[doc(hidden)]
    pub fn within(bytes: u64, steps: u64, samples: u64) -> Budget {
        Budget {
            bytes,
            steps,
            samples,
            free: FREE_SAMPLES,
        }
    }

    /// The same budget with so many samples to draw, and not past their cap.
    #[must_use]
    pub fn drawing(mut self, samples: u64) -> Budget {
        self.samples = samples.min(MAX_DRAWN_SAMPLES);
        self
    }

    /// The same budget with so many samples free for each pixel of a picture, and
    /// no more than there are without this.
    #[must_use]
    pub fn free(mut self, samples: u64) -> Budget {
        self.free = samples.min(FREE_SAMPLES);
        self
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

    /// How many bytes are left. An [`ImageDecoder`](crate::ImageDecoder) does not
    /// answer with more.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// How many samples are free for each pixel.
    pub(crate) fn free_each(&self) -> u64 {
        self.free
    }

    /// How many samples are left.
    #[cfg(test)]
    pub(crate) fn samples(&self) -> u64 {
        self.samples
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

    /// Takes samples, or refuses where there are not so many left. An
    /// [`ImageDecoder`](crate::ImageDecoder) takes one for each step of its work.
    pub fn sample(&mut self, samples: u64) -> Result<(), Refused> {
        self.samples = self.samples.checked_sub(samples).ok_or(Refused::TooLong)?;
        Ok(())
    }
}
