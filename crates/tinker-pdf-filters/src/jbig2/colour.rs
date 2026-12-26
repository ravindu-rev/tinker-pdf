//! Amendment 3 (05/2011): the colour palette segment, and the colours of a
//! generic and of a text region (`docs/design/jbig2-symbol-text.md`, "The rest
//! of T.88").
//!
//! A coloured region paints a shape as any region does, and says of it which
//! colour of a list it is in: the thirty-two that the amendment has, and after
//! them those of every palette segment the region refers to. The one-bit page
//! has the shapes; this file has the rest, a page's worth of places in a list of
//! colours ([`Tints`]), which [`super::decode_coloured`] hands back beside it.
//!
//! Nothing here knows what a colour looks like (ruling 8). A value is the bytes
//! the palette wrote and the space it names.

use std::collections::{BTreeMap, BTreeSet};

use super::{Bitmap, Reader};

/// The colour space a palette names (Amendment 3, 7.4.16.1.1, bits 1 to 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Jbig2ColourSpace {
    /// 0: RGB, and the amendment's own thirty-two colours, whose table has no
    /// more to say of them than that.
    Rgb,
    /// 1.
    Srgb,
    /// 2.
    AdobeRgb,
    /// 3 to 15, which the amendment reserves.
    Reserved(u8),
}

/// One colour of a coloured page, as its palette has it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Jbig2Colour {
    pub space: Jbig2ColourSpace,
    /// Bytes a component has: 1, 2 or 4, the most significant first.
    pub component_bytes: u8,
    /// The components one after another.
    pub components: Vec<u8>,
}

/// A page with the colours of its regions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Jbig2Coloured {
    /// The page as [`super::decode`] gives it: packed rows, one for black, which
    /// a pixel of any colour is.
    pub rows: Vec<u8>,
    /// For each pixel, row by row from the top, 0 where no colour is on it, and
    /// otherwise one more than its colour's place in `colours`. Empty where the
    /// page has no coloured region.
    pub indices: Vec<u16>,
    /// The colours that are on the page, and those that were before another
    /// region covered them.
    pub colours: Vec<Jbig2Colour>,
}

/// Table AMD3-3, CPDEFCOLS, by its hexadecimal column: the decimal one has 288
/// for a component of id 16. Its NOTE has CSS 2.1's colours be among them.
const DEFAULT_COLOURS: [[u8; 3]; 32] = [
    [0x00, 0x00, 0x00],
    [0x80, 0x80, 0x80],
    [0xC0, 0xC0, 0xC0],
    [0xFF, 0xFF, 0xFF],
    [0xFF, 0x00, 0x00],
    [0x00, 0xFF, 0x00],
    [0x00, 0x00, 0xFF],
    [0xFF, 0xFF, 0x00],
    [0x00, 0xFF, 0xFF],
    [0xFF, 0x00, 0xFF],
    [0x80, 0x00, 0x00],
    [0x00, 0x80, 0x00],
    [0x00, 0x00, 0x80],
    [0x80, 0x80, 0x00],
    [0x00, 0x80, 0x80],
    [0x80, 0x00, 0x80],
    [0xFF, 0xA5, 0x00],
    [0xCC, 0xCC, 0x00],
    [0x99, 0x00, 0x00],
    [0x00, 0xCC, 0x00],
    [0x00, 0x99, 0x00],
    [0xCC, 0xCC, 0x00],
    [0x99, 0x99, 0x00],
    [0x66, 0x00, 0x00],
    [0x00, 0x00, 0xCC],
    [0x00, 0x00, 0x99],
    [0xCC, 0x00, 0xCC],
    [0x99, 0x00, 0x99],
    [0x00, 0xCC, 0xCC],
    [0x00, 0x99, 0x99],
    [0x66, 0x66, 0x66],
    [0x99, 0x99, 0x99],
];

/// One colour palette segment (7.4.16): CPEXCOLS, still as it was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Palette {
    space: Jbig2ColourSpace,
    component_bytes: u8,
    /// CPNVALS colours of `value` bytes each.
    values: Vec<u8>,
    value: usize,
}

impl Palette {
    /// `None` for a header that 7.4.16.1 does not have, and for one with more
    /// colours than its data holds, which is found before any of them is kept.
    pub(super) fn read(data: &[u8]) -> Option<Palette> {
        let mut reader = Reader::new(data);
        let flags = reader.u8()?;
        // Bit 0: "the next following byte is also treated as the colour palette
        // flags", of which only the first has any meaning yet.
        let mut last = flags;
        while last & 1 != 0 {
            last = reader.u8()?;
        }
        let space = match (flags >> 1) & 0x0F {
            0 => Jbig2ColourSpace::Rgb,
            1 => Jbig2ColourSpace::Srgb,
            2 => Jbig2ColourSpace::AdobeRgb,
            other => Jbig2ColourSpace::Reserved(other),
        };
        let components = reader.u8().filter(|&n| n != 0)?;
        let component_bytes = reader.u8().filter(|n| matches!(n, 1 | 2 | 4))?;
        let count = usize::try_from(reader.u32()?).ok()?;
        let value = usize::from(components) * usize::from(component_bytes);
        let values = reader.rest().get(..count.checked_mul(value)?)?;
        Some(Palette {
            space,
            component_bytes,
            values: values.to_vec(),
            value,
        })
    }

    fn len(&self) -> usize {
        self.values.len() / self.value.max(1)
    }

    fn colour(&self, index: usize) -> Option<Jbig2Colour> {
        let at = index.checked_mul(self.value)?;
        Some(Jbig2Colour {
            space: self.space,
            component_bytes: self.component_bytes,
            components: self.values.get(at..at.checked_add(self.value)?)?.to_vec(),
        })
    }
}

/// How many colours a region that refers to `palettes` has: SBCOLS, or GBCOLS.
pub(super) fn colour_count(palettes: &[&Palette]) -> usize {
    let extra = palettes.iter().map(|palette| palette.len());
    extra.fold(DEFAULT_COLOURS.len(), usize::saturating_add)
}

/// What finding `ids` of those colours goes over, in the units of the decode's
/// budget: for each of them the palettes it may be in, and the bytes of a value.
pub(super) fn search_cost(ids: usize, palettes: &[&Palette]) -> u64 {
    let value = palettes.iter().map(|palette| palette.value).max();
    let each = value.unwrap_or(0).saturating_add(palettes.len());
    (ids as u64).saturating_mul(each as u64)
}

/// Colour `id` of a region that refers to `palettes`, in reference order.
fn colour(id: usize, palettes: &[&Palette]) -> Option<Jbig2Colour> {
    if let Some(rgb) = DEFAULT_COLOURS.get(id) {
        return Some(Jbig2Colour {
            space: Jbig2ColourSpace::Rgb,
            component_bytes: 1,
            components: rgb.to_vec(),
        });
    }
    let mut left = id - DEFAULT_COLOURS.len();
    for palette in palettes {
        match left.checked_sub(palette.len()) {
            None => return palette.colour(left),
            Some(past) => left = past,
        }
    }
    None
}

/// A codestream of Rec. ITU-T T.45: colour values, or places in a palette, coded
/// as runs of the same one.
#[derive(Clone, Copy, Debug)]
pub(super) struct RunLengths<'a> {
    /// NCOMP and COMPLEN.
    pub(super) components: u8,
    pub(super) component_bytes: u8,
    /// What is left of NVALS, and of the runs.
    pub(super) left: u32,
    data: &'a [u8],
}

impl<'a> RunLengths<'a> {
    /// The six-octet header (2.1.1).
    pub(super) fn read(data: &'a [u8]) -> Option<RunLengths<'a>> {
        let mut reader = Reader::new(data);
        let (components, component_bytes) = (reader.u8()?, reader.u8()?);
        let left = reader.u32()?;
        Some(RunLengths {
            components,
            component_bytes,
            left,
            data: reader.rest(),
        })
    }

    /// The next run (2.1.2): how often its value comes, and the value. `None`
    /// at the end, which is where the runs come to NVALS, and where they stop
    /// short of it or go past, when some of `left` is still there.
    pub(super) fn run(&mut self) -> Option<(u32, &'a [u8])> {
        if self.left == 0 {
            return None;
        }
        // "If the first octet has a value equal to 0x00, then the first octet
        // shall be followed by two additional octets."
        let (length, rest) = match self.data {
            [0, high, low, rest @ ..] => (u32::from(*high) << 8 | u32::from(*low), rest),
            [0, ..] | [] => return None,
            [length, rest @ ..] => (u32::from(*length), rest),
        };
        let size = usize::from(self.components) * usize::from(self.component_bytes);
        let (value, rest) = rest.split_at_checked(size)?;
        self.left = self.left.checked_sub(length)?;
        self.data = rest;
        Some((length, value))
    }
}

/// Where a coloured text region's colour section is in its segment's `data`
/// (6.4.12.1): the length in the last four bytes counts them, and the ids are
/// what is before them. `None` where that is longer than there is data for.
pub(super) fn colour_section(data: &[u8]) -> Option<(usize, &[u8])> {
    let tail = data.len().checked_sub(4)?;
    let length = u32::from_be_bytes(data.get(tail..)?.try_into().ok()?);
    let start = data.len().checked_sub(usize::try_from(length).ok()?)?;
    Some((start, data.get(start..tail)?))
}

/// SBFGCOLID: the colour of each symbol instance in turn, by a palette id of one
/// byte.
#[derive(Clone, Copy, Debug)]
pub(super) struct InstanceColours<'a> {
    runs: RunLengths<'a>,
    /// What is left of the run being read, and its id.
    run: u32,
    id: u8,
}

impl<'a> InstanceColours<'a> {
    /// `None` where the codestream is not 6.4.12.2's for so many instances: one
    /// component of one byte, and a value for every one of them.
    pub(super) fn read(codestream: &'a [u8], instances: u32) -> Option<InstanceColours<'a>> {
        let runs = RunLengths::read(codestream)?;
        let whole = |mut runs: RunLengths<'_>| {
            while runs.run().is_some() {}
            runs.left == 0
        };
        let is_its_own = (runs.components, runs.component_bytes, runs.left) == (1, 1, instances);
        (is_its_own && whole(runs)).then_some(InstanceColours {
            runs,
            run: 0,
            id: 0,
        })
    }

    /// The ids that any instance has.
    pub(super) fn ids(&self) -> impl Iterator<Item = u8> + 'a {
        let mut runs = self.runs;
        core::iter::from_fn(move || runs.run())
            .filter(|(length, _)| *length != 0)
            .filter_map(|(_, value)| value.first().copied())
    }

    /// The next instance's.
    fn advance(&mut self) -> u8 {
        while self.run == 0 {
            let Some((length, value)) = self.runs.run() else {
                return self.id;
            };
            self.run = length;
            self.id = value.first().copied().unwrap_or(0);
        }
        self.run -= 1;
        self.id
    }
}

/// The colours of a text region as it is decoded: for each pixel, a byte, the id
/// of the instance that painted it last.
pub(super) struct Painted<'a> {
    ids: Vec<u8>,
    width: u32,
    height: u32,
    /// Those of all of them, and those of the ones that are left.
    all: InstanceColours<'a>,
    instances: InstanceColours<'a>,
}

impl<'a> Painted<'a> {
    /// `None` where a byte for each pixel is more than `ceiling`.
    pub(super) fn new(
        (width, height): (u32, u32),
        instances: InstanceColours<'a>,
        ceiling: usize,
    ) -> Option<Painted<'a>> {
        let pixels = (width as usize).checked_mul(height as usize)?;
        (pixels <= ceiling).then(|| Painted {
            ids: vec![0; pixels],
            width,
            height,
            all: instances,
            instances,
        })
    }

    pub(super) fn ink(&self) -> Ink<'_> {
        Ink::Each {
            pixels: &self.ids,
            instances: self.all,
        }
    }

    /// 6.4.5, step 4) c) ix): the next instance, whose bitmap is drawn at
    /// (`x`, `y`) of the region.
    pub(super) fn instance(&mut self, symbol: &Bitmap, x: i64, y: i64) {
        let id = self.instances.advance();
        let inside = |at: i64, of: u32| u32::try_from(at).ok().filter(|&at| at < of);
        for row in 0..symbol.height {
            let Some(ty) = inside(y.saturating_add(i64::from(row)), self.height) else {
                continue;
            };
            for col in 0..symbol.width {
                let Some(tx) = inside(x.saturating_add(i64::from(col)), self.width) else {
                    continue;
                };
                if symbol.get(col as i32, row as i32) != 0 {
                    let at = ty as usize * self.width as usize + tx as usize;
                    if let Some(slot) = self.ids.get_mut(at) {
                        *slot = id;
                    }
                }
            }
        }
    }
}

/// The colours of a region, by their ids: one that all it paints is in, or what
/// each pixel is in and those that its instances have.
pub(super) enum Ink<'a> {
    One(u32),
    Each {
        pixels: &'a [u8],
        instances: InstanceColours<'a>,
    },
}

impl Ink<'_> {
    /// Every id there is, in order and once.
    pub(super) fn ids(&self) -> BTreeSet<u32> {
        match self {
            Ink::One(id) => BTreeSet::from([*id]),
            Ink::Each { instances, .. } => instances.ids().map(u32::from).collect(),
        }
    }
}

/// The colours on a page.
#[derive(Default)]
pub(super) struct Tints {
    /// [`Jbig2Coloured::indices`].
    pub(super) indices: Vec<u16>,
    pub(super) colours: Vec<Jbig2Colour>,
    /// Where each of them is in the list, one more than its place.
    places: BTreeMap<Jbig2Colour, u16>,
}

impl Tints {
    /// Makes the indices of a page of so many pixels, if there are none yet and
    /// they fit in `room` bytes. Whether there are any.
    pub(super) fn make(&mut self, page: &Bitmap, room: usize) -> bool {
        if !self.indices.is_empty() {
            return true;
        }
        let pixels = (page.width as usize).checked_mul(page.height as usize);
        let pixels = pixels.filter(|n| n.checked_mul(2).is_some_and(|bytes| bytes <= room));
        if let Some(pixels) = pixels {
            self.indices = vec![0; pixels];
        }
        pixels.is_some()
    }

    /// What `id` of a region that refers to `palettes` is in the indices. `None`
    /// for an id past its colours, and when 65 535 others are in the list.
    pub(super) fn place(&mut self, id: usize, palettes: &[&Palette]) -> Option<u16> {
        let colour = colour(id, palettes)?;
        if let Some(&place) = self.places.get(&colour) {
            return Some(place);
        }
        let place = u16::try_from(self.colours.len() + 1).ok()?;
        self.colours.push(colour.clone());
        self.places.insert(colour, place);
        Some(place)
    }

    /// Puts the colours of a region at (`x`, `y`) of `page` on what it paints:
    /// `ink` its ids, and `places` what each of them is in the indices.
    pub(super) fn paint(
        &mut self,
        page: &Bitmap,
        region: &Bitmap,
        (x, y): (u32, u32),
        ink: &Ink<'_>,
        places: impl Fn(u32) -> u16,
    ) {
        self.each(page, region, (x, y), |slot, at, painted| {
            let id = match ink {
                Ink::One(id) => *id,
                Ink::Each { pixels, .. } => pixels.get(at).copied().map_or(0, u32::from),
            };
            if painted {
                *slot = places(id);
            }
        });
    }

    /// Takes the colours off what a region of black and white has changed: every
    /// pixel but one that its operator leaves as it is, which is one it puts
    /// nothing on under OR and XOR, and black under AND, white under XNOR.
    pub(super) fn cover(&mut self, page: &Bitmap, region: &Bitmap, at: (u32, u32), op: u8) {
        if self.indices.is_empty() {
            return;
        }
        self.each(page, region, at, |slot, _, painted| {
            let kept = match op {
                0 | 2 => !painted,
                1 | 3 => painted,
                _ => false,
            };
            if !kept {
                *slot = 0;
            }
        });
    }

    /// Calls `with` for every pixel of `region` that is on `page` when it is put
    /// at (`x`, `y`): its index, its place in the region, and whether the region
    /// paints it.
    fn each(
        &mut self,
        page: &Bitmap,
        region: &Bitmap,
        (x, y): (u32, u32),
        mut with: impl FnMut(&mut u16, usize, bool),
    ) {
        let rows = region.height.min(page.height.saturating_sub(y));
        let columns = region.width.min(page.width.saturating_sub(x));
        for row in 0..rows {
            for col in 0..columns {
                let on_page = (y + row) as usize * page.width as usize + (x + col) as usize;
                let at = row as usize * region.width as usize + col as usize;
                if let Some(slot) = self.indices.get_mut(on_page) {
                    with(slot, at, region.get(col as i32, row as i32) != 0);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
