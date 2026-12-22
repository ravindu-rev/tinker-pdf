//! A texture as it is laid on a surface: put together from its images, halved as
//! often as it may be seen small, and read where a coordinate falls on it
//! (ECMA-363 9.8.3.10 and 9.8.5).
//!
//! An image is a file of its own inside the artwork's, in a format that whoever
//! opens a scene has a decoder for and this crate has none.

#[cfg(test)]
mod tests;

use std::f64::consts::{PI, TAU};
use std::sync::Arc;

use tinker_pdf_math::atan2;

use crate::budget::Budget;
use crate::facet::{Eye, Facet, Place};
use crate::raster::{columns, dot, inverse, moved};
use crate::scene::{
    ImageFormat, ImageSource, Refused, Scene, Texture, TextureBlend, TextureChannels, TextureImage,
    TextureMapping, TextureUse,
};

/// An image, decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    /// What a pixel has, in this order: red, green and blue, or grey, and alpha
    /// last.
    pub channels: TextureChannels,
    /// Its rows from the top, a byte for each channel of each pixel.
    pub samples: Vec<u8>,
}

/// Decodes an image of a scene's from what the file says it is written in and
/// its bytes. See [`Scene::with_decoder`].
///
/// What it answers takes no more bytes than [`Budget::bytes`] says are left, and
/// what work it is goes to [`Budget::sample`].
pub type ImageDecoder = fn(ImageFormat, &[u8], &mut Budget) -> Result<Image, Refused>;

impl TextureChannels {
    /// How many there are.
    fn count(self) -> usize {
        match self {
            TextureChannels::Alpha | TextureChannels::Grey => 1,
            TextureChannels::GreyAlpha => 2,
            TextureChannels::Rgb => 3,
            TextureChannels::Rgba => 4,
        }
    }
}

/// Rows from the top of red, green, blue and alpha.
#[derive(Debug)]
struct Level {
    size: [usize; 2],
    pixels: Vec<[u8; 4]>,
}

/// The nearest whole number to a part of a sum.
fn rounded(sum: u64, all: u64) -> u8 {
    ((sum + all / 2) / all.max(1)).min(255) as u8
}

/// The bits an image has for the channels it gives (9.8.5.1.4.2).
const ALPHA: u8 = 0x01;
const BLUE: u8 = 0x02;
const GREEN: u8 = 0x04;
const RED: u8 = 0x08;
const GREY: u8 = 0x10;

impl Level {
    /// Puts the channels an image gives into it. An image of another size is
    /// taken at its nearest pixel.
    fn put(&mut self, image: &Image, gives: u8) {
        let each = image.channels.count();
        let [wide, high] = self.size;
        // A place among so many, as one among as many as the image has.
        let nearest =
            |at: usize, of: usize, side: u32| (at as u64 * u64::from(side) / of as u64) as usize;
        for (at, pixel) in self.pixels.iter_mut().enumerate() {
            let column = nearest(at % wide, wide, image.width);
            let row = nearest(at / wide, high, image.height);
            let first = (row * image.width as usize + column) * each;
            let own = image.samples.get(first..first + each);
            let (colour, alpha) = match (image.channels, own) {
                // A picture of the alpha is one, whatever its channel is called.
                (TextureChannels::Alpha, Some([alpha])) => ([*alpha; 3], Some(*alpha)),
                (TextureChannels::Grey, Some([grey])) => ([*grey; 3], None),
                (TextureChannels::GreyAlpha, Some([grey, alpha])) => ([*grey; 3], Some(*alpha)),
                (TextureChannels::Rgb, Some([red, green, blue])) => ([*red, *green, *blue], None),
                (TextureChannels::Rgba, Some([red, green, blue, alpha])) => {
                    ([*red, *green, *blue], Some(*alpha))
                }
                _ => continue,
            };
            for (channel, bit) in [RED, GREEN, BLUE].into_iter().enumerate() {
                if gives & (bit | GREY) != 0 {
                    pixel[channel] = colour[channel];
                }
            }
            if gives & ALPHA != 0 {
                let only = (gives == ALPHA).then_some(colour[0]);
                pixel[3] = alpha.or(only).unwrap_or(255);
            }
        }
    }

    /// The same at half its size, or a pixel where that is less: each pixel the
    /// average of all it covers, by how much of each it covers and how opaque
    /// that is.
    fn halved(&self) -> Level {
        let size = self.size.map(|side| (side / 2).max(1));
        // A new pixel is as many parts wide as there are old ones, and an old one
        // as many as there are new.
        let covers = |axis: usize, new: usize| {
            let [old, now] = [self.size[axis], size[axis]].map(|side| side as u64);
            let [first, last] = [new as u64 * old, (new as u64 + 1) * old];
            (first / now..last.div_ceil(now)).map(move |at| {
                let part = last.min((at + 1) * now) - first.max(at * now);
                (at as usize, part)
            })
        };
        let all = (self.size[0] * self.size[1]) as u64;
        let mut pixels = Vec::with_capacity(size[0] * size[1]);
        for down in 0..size[1] {
            for across in 0..size[0] {
                let (mut plain, mut seen, mut alphas) = ([0; 3], [0; 3], 0);
                for (row, high) in covers(1, down) {
                    for (column, wide) in covers(0, across) {
                        let own = self.pixels.get(row * self.size[0] + column);
                        let [colour @ .., alpha] = own.copied().unwrap_or_default();
                        let alpha = u64::from(alpha);
                        for (channel, own) in colour.into_iter().enumerate() {
                            plain[channel] += high * wide * u64::from(own);
                            seen[channel] += high * wide * u64::from(own) * alpha;
                        }
                        alphas += high * wide * alpha;
                    }
                }
                // What cannot be seen at all has the average of what it hides.
                let [red, green, blue] = if alphas == 0 {
                    plain.map(|sum| rounded(sum, all))
                } else {
                    seen.map(|sum| rounded(sum, alphas))
                };
                pixels.push([red, green, blue, rounded(alphas, all)]);
            }
        }
        Level { size, pixels }
    }
}

/// A texture put together, the same at half its size, and so on down to a pixel.
#[derive(Debug)]
pub(crate) struct Sheet {
    /// From the whole of it on. There is always one.
    levels: Vec<Level>,
    /// Whether any of it can be seen through.
    veiled: bool,
}

impl Sheet {
    /// All its sizes, by the whole of it.
    fn new(whole: Level, budget: &mut Budget) -> Result<Sheet, Refused> {
        let veiled = whole.pixels.iter().any(|[.., alpha]| *alpha < 255);
        let mut levels = vec![whole];
        while let Some(last) = levels.last().filter(|last| last.size != [1; 2]) {
            budget.sample(last.pixels.len() as u64)?;
            let half = last.halved();
            budget.hold(size_of_val(&half.pixels[..]) as u64)?;
            levels.push(half);
        }
        Ok(Sheet { levels, veiled })
    }

    /// How many bytes it takes.
    fn bytes(&self) -> u64 {
        let pixels = self.levels.iter().map(|level| &level.pixels[..]);
        pixels.map(size_of_val).sum::<usize>() as u64
    }

    /// What it is at a place, which goes from nought to one from its left to its
    /// right and from its top to its bottom: red, green, blue and alpha.
    ///
    /// It is read between the four pixels nearest the place, of the largest of
    /// its sizes at which so long a step is no longer than a pixel, either way.
    fn read(&self, at: [f64; 2], step: [f64; 2], repeated: [bool; 2]) -> [f64; 4] {
        let short = |level: &&Level| {
            let within = |axis: usize| step[axis] * level.size[axis] as f64 <= 1.0;
            within(0) && within(1)
        };
        let Some(level) = self.levels.iter().find(short).or(self.levels.last()) else {
            return [1.0; 4];
        };
        let nearest = |axis: usize| {
            let size = level.size[axis] as i64;
            let along = Some(at[axis]).filter(|along| along.is_finite());
            let along = along.unwrap_or_default();
            let along = if repeated[axis] {
                along - along.floor()
            } else {
                along.clamp(0.0, 1.0)
            };
            // From the middle of a pixel to that of the next.
            let along = along * size as f64 - 0.5;
            let first = along.floor();
            let place = |place: i64| {
                let place = if repeated[axis] {
                    place.rem_euclid(size)
                } else {
                    place.clamp(0, size - 1)
                };
                place as usize
            };
            let share = along - first;
            let first = first as i64;
            [(place(first), 1.0 - share), (place(first + 1), share)]
        };
        let (columns, rows) = (nearest(0), nearest(1));
        let (mut plain, mut seen, mut alphas) = ([0.0; 3], [0.0; 3], 0.0);
        for (row, high) in rows {
            for (column, wide) in columns {
                let own = level.pixels.get(row * level.size[0] + column);
                let own = own.copied().unwrap_or_default();
                let [colour @ .., alpha] = own.map(|part| f64::from(part) / 255.0);
                for (channel, own) in colour.into_iter().enumerate() {
                    plain[channel] += high * wide * own;
                    seen[channel] += high * wide * own * alpha;
                }
                alphas += high * wide * alpha;
            }
        }
        // As [`Level::halved`] has it.
        let [red, green, blue] = if alphas > 0.0 {
            seen.map(|sum| sum / alphas)
        } else {
            plain
        };
        [red, green, blue, alphas]
    }
}

impl Scene<'_> {
    /// One of a texture's images.
    fn decoded_image(
        &self,
        texture: &Texture,
        image: &TextureImage,
        budget: &mut Budget,
    ) -> Result<Image, Refused> {
        let ImageSource::Held(held) = &image.source else {
            return Err(Refused::Elsewhere);
        };
        let bytes = self.image(held);
        let decoded = if image.format == ImageFormat::Rows {
            Image {
                width: texture.width,
                height: texture.height,
                channels: texture.channels,
                samples: bytes.into_owned(),
            }
        } else {
            let decoder = self.decoder.ok_or(Refused::Undecoded)?;
            decoder(image.format, &bytes, budget)?
        };
        budget.hold(decoded.samples.len() as u64)?;
        let pixels = u64::from(decoded.width) * u64::from(decoded.height);
        let size = pixels.checked_mul(decoded.channels.count() as u64);
        if size.is_none_or(|size| size == 0 || size > decoded.samples.len() as u64) {
            return Err(Refused::Broken);
        }
        Ok(decoded)
    }

    /// A texture put together (9.8.5), or why an image of it is not there. Where
    /// its alpha does not count, all of it is opaque (9.8.3.8).
    pub(crate) fn sheet(
        &self,
        texture: &Texture,
        alpha: bool,
        budget: &mut Budget,
    ) -> Result<Sheet, Refused> {
        let before = budget.bytes();
        let sheet = self.composed(texture, alpha, budget);
        // Its images are not held any longer.
        budget.settle(before, sheet.as_ref().map_or(0, Sheet::bytes));
        sheet
    }

    fn composed(
        &self,
        texture: &Texture,
        alpha: bool,
        budget: &mut Budget,
    ) -> Result<Sheet, Refused> {
        let mut whole: Option<Level> = None;
        for image in &texture.images {
            let decoded = self.decoded_image(texture, image, budget)?;
            let level = match &mut whole {
                Some(level) => level,
                // The first says how large it is.
                None => {
                    let size = [decoded.width, decoded.height].map(|side| side as usize);
                    let pixels = size[0] * size[1];
                    budget.hold((pixels * size_of::<[u8; 4]>()) as u64)?;
                    // What none of them gives neither changes what is under it
                    // nor lets it through.
                    whole.insert(Level {
                        size,
                        pixels: vec![[255; 4]; pixels],
                    })
                }
            };
            budget.sample(level.pixels.len() as u64)?;
            level.put(&decoded, image.channels);
        }
        let mut whole = whole.ok_or(Refused::CutOff)?;
        if !alpha {
            for [.., alpha] in &mut whole.pixels {
                *alpha = 255;
            }
        }
        Sheet::new(whole, budget)
    }
}

/// A texture as one shader lays it on.
#[derive(Clone, Debug)]
pub(crate) struct Layer {
    sheet: Arc<Sheet>,
    /// Which of a surface's own layers of coordinates it goes by, where it goes
    /// by those.
    own: usize,
    mapping: TextureMapping,
    /// What its coordinates are put through.
    matrix: [f64; 16],
    /// Takes a place in the model to where it is beside the plane, the cylinder
    /// or the ball the texture is wrapped round.
    unwrapped: [f64; 16],
    repeated: [bool; 2],
    pub(crate) intensity: f64,
    pub(crate) blend: TextureBlend,
    /// What it is blended by, where that is not its alpha.
    pub(crate) constant: Option<f64>,
}

impl Layer {
    /// One that is wrapped round a thing without depth, width or height is
    /// nowhere.
    pub(crate) fn new(of: &TextureUse, sheet: Arc<Sheet>) -> Option<Layer> {
        let wrap = of.wrap.map(f64::from);
        let unwrapped = match of.mapping {
            TextureMapping::Planar | TextureMapping::Cylindrical | TextureMapping::Spherical => {
                inverse(&columns(&wrap))?
            }
            TextureMapping::Own | TextureMapping::Reflection => wrap,
        };
        Some(Layer {
            sheet,
            own: usize::from(of.layer),
            mapping: of.mapping,
            matrix: of.matrix.map(f64::from),
            unwrapped,
            repeated: of.repeated,
            intensity: f64::from(of.intensity),
            blend: of.blend,
            constant: of.by_constant.then_some(f64::from(of.constant)),
        })
    }

    /// Whether it is blended by its alpha, which then says nothing of how opaque
    /// what it is laid on is.
    pub(crate) fn spends_its_alpha(&self) -> bool {
        self.blend == TextureBlend::Blend && self.constant.is_none()
    }

    /// Whether what it is laid on may be less opaque for it.
    pub(crate) fn thins(&self) -> bool {
        self.sheet.veiled && !self.spends_its_alpha()
    }

    /// The coordinate it has at a place, before that is put through the matrix.
    /// A surface may have none for it.
    fn coordinate(&self, facet: &Facet<'_>, shares: &[f64; 3], eye: &Eye) -> Option<[f64; 4]> {
        // The share of a turn about the third axis, from the first to the
        // second.
        let round = |at: &[f64; 3]| {
            let turn = atan2(at[1], at[0]) / TAU;
            if turn < 0.0 {
                turn + 1.0
            } else {
                turn
            }
        };
        let place = || moved(&self.unwrapped, &facet.in_model(shares));
        let [across, down] = match self.mapping {
            TextureMapping::Own => return facet.coordinate(self.own, shares),
            TextureMapping::Planar => {
                let [x, y, _] = place();
                [x, y]
            }
            TextureMapping::Cylindrical => {
                let at = place();
                [round(&at), at[2]]
            }
            TextureMapping::Spherical => {
                let at = place();
                let [x, y, z] = at;
                [round(&at), atan2((x * x + y * y).sqrt(), z) / PI]
            }
            TextureMapping::Reflection => {
                // A picture of a mirror ball: at each place on it what a ball
                // seen from far off mirrors there.
                let at = facet.in_world(shares);
                let toward = eye.way_from(&at);
                let normal = facet.normal(shares, &toward);
                let twice = 2.0 * dot(&normal, &toward);
                let mirrored = [0, 1, 2].map(|axis: usize| normal[axis] * twice - toward[axis]);
                let [x, y, z] = eye.sees(&mirrored);
                let out = z + 1.0;
                let wide = 2.0 * (x * x + y * y + out * out).sqrt();
                [0.5 + x / wide, 0.5 - y / wide]
            }
        };
        Some([across, down, 0.0, 1.0])
    }

    /// Where on the texture a coordinate falls.
    fn falls(&self, coordinate: &[f64; 4]) -> [f64; 2] {
        let row = |row: usize| {
            let part = |column: usize| self.matrix[column * 4 + row] * coordinate[column];
            part(0) + part(1) + part(2) + part(3)
        };
        let over = Some(row(3)).filter(|last| *last != 0.0).unwrap_or(1.0);
        [row(0) / over, row(1) / over]
    }

    /// What it is at a place on a surface: red, green, blue and alpha, or nothing
    /// where the surface has no coordinates for it.
    pub(crate) fn read(&self, facet: &Facet<'_>, place: &Place, eye: &Eye) -> Option<[f64; 4]> {
        let here = self.coordinate(facet, &place.here, eye)?;
        let at = self.falls(&here);
        let turns = matches!(
            self.mapping,
            TextureMapping::Cylindrical | TextureMapping::Spherical
        );
        // How far it is on the texture from here to a pixel to the right or below,
        // the longer way. Where the surface is not there it is no end of a way.
        let mut step = [0.0f64; 2];
        for beside in &place.beside {
            let next = beside.and_then(|shares| self.coordinate(facet, &shares, eye));
            let next = next.map(|mut next| {
                if turns {
                    // A turn ends where it begins.
                    next[0] -= (next[0] - here[0]).round();
                }
                self.falls(&next)
            });
            for (axis, step) in step.iter_mut().enumerate() {
                let far = next.map(|next| (next[axis] - at[axis]).abs());
                let far = far.filter(|far| far.is_finite()).unwrap_or(f64::INFINITY);
                *step = step.max(far);
            }
        }
        Some(self.sheet.read(at, step, self.repeated))
    }
}
