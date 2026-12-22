//! Tier-2: the packet headers (ITU-T T.800 Annex B).
//!
//! Tier-2 is the layer that says *which* code-block's bytes are where. It
//! carries no image data of its own, which is exactly what makes it dangerous
//! (see [`super`]): it hands tier-1 a byte range, and a byte range that is
//! wrong by a few bytes still decodes into coefficients, and coefficients
//! still go through the inverse wavelet, and the inverse wavelet smooths them
//! into a photograph.
//!
//! Four things live here.
//!
//! **The geometry** (B.5 to B.7). A tile-component splits into resolutions,
//! each resolution into one or three subbands, each subband into precincts,
//! each precinct into code-blocks. Every one of those partitions is anchored
//! at the origin of the *reference grid* rather than at the tile, which is
//! why the first code-block of a tile is usually a partial one and why every
//! bound below is a `ceil` of a difference rather than a count.
//!
//! **The tag tree** (B.10.2), which is how inclusion and the zero bit-plane
//! count are coded: a quadtree of minima, decoded against a rising threshold,
//! where a node's bits are read once across every packet that ever asks about
//! it. That last property is why the trees are *state* rather than locals.
//!
//! **The packet header** (B.10), read through a bit reader with T.800's own
//! stuffing rule: after a `0xFF` byte the next byte carries seven bits, so a
//! header can never accidentally contain a marker.
//!
//! **The progression orders** (B.12), all five, over B.12.2's progression
//! order volumes. A decoder that implements one and defaults the rest reads
//! every packet of an RPCL stream in LRCP order — all the packets are there,
//! none is missing, and the picture is wrong.
//!
//! A POC marker segment (A.6.6) is what makes a *volume* out of each of
//! B.12.1's loop nests: (B-21) bounds the component, resolution and layer
//! loops, and the packets of one volume all appear before the next volume's.
//! The default is not a second code path — B.12.2's opening sentence, "The
//! progression loops of B.12.1 all go from zero to the maximum value", is one
//! volume covering everything, and that is literally how a codestream with no
//! POC is sequenced here.
//!
//! # The integrity check
//!
//! A packet whose declared length does not land where the next packet begins
//! refuses the tile. It is one of the two cheapest real defences this plan
//! has, because a tier-2 parser that has gone wrong almost never lands on a
//! packet boundary by accident — and it catches the mis-parse *before any
//! pixel exists*. Concretely: with SOP signalled every packet must begin with
//! one; with EPH signalled every header must end with one; and in all cases
//! the packets of a tile must consume its data exactly.

use std::collections::BTreeSet;
use std::ops::Range;

use super::codestream::{Codestream, CodingStyle, Packed, Poc, Progression};
use super::passes::Schedule;
use super::{Refusal, MAX_JPX_CODE_BLOCKS};

/// Subband orientation (T.800 Table E.1's `b`), which decides both the
/// nominal dynamic-range gain and which of Table D.1's three context
/// mappings tier-1 uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Orientation {
    Ll,
    Hl,
    Lh,
    Hh,
}

impl Orientation {
    /// `(xob, yob)` from B.5's Table B.1 — which half of each axis this
    /// subband occupies.
    const fn offsets(self) -> (i64, i64) {
        match self {
            Self::Ll => (0, 0),
            Self::Hl => (1, 0),
            Self::Lh => (0, 1),
            Self::Hh => (1, 1),
        }
    }
}

/// One of B.10.7's codeword segments: a span of bytes and the coding passes
/// coded into it.
///
/// T.800 calls it "the number of bytes contributed to a packet by a
/// code-block" in B.10.7.1, which is the single-segment case; B.10.7.2
/// generalises it to the span between two terminations. The passes matter as
/// well as the bytes, because (B-19) widens the length field by
/// `floor(log2(coding passes added))` and because tier-1 has to know how many
/// passes to run out of this reader before opening the next.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Segment {
    pub(crate) bytes: Vec<u8>,
    pub(crate) passes: u32,
    /// Whether a coding pass in Tables D.8 or D.9's terminated set closed
    /// this, as opposed to the packet simply ending.
    ///
    /// False means the next packet's contribution continues the same segment
    /// and the same reader. Treating B.10.7.2's "final coding pass included
    /// in the packet is ... added to T" as a real termination would restart
    /// the MQ decoder part way through a segment, which decodes every layer
    /// after the first as noise.
    pub(crate) terminated: bool,
}

impl Segment {
    /// B.10.7.1's case as a one-element list: one segment holding every byte
    /// and every pass.
    ///
    /// What a code-block with neither Table A.19 bit set always ends up with,
    /// and the shape every caller that has bytes rather than a packet wants —
    /// which in the shipped decoder is none of them, because there the shape
    /// comes out of the packet header. Tests only.
    #[cfg(test)]
    pub(crate) fn single(bytes: &[u8], passes: u32) -> [Segment; 1] {
        [Segment {
            bytes: bytes.to_vec(),
            passes,
            terminated: true,
        }]
    }
}

/// One code-block, and everything tier-2 learned about it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CodeBlock {
    /// Bounds in the subband's own coordinates.
    pub(crate) x0: u32,
    pub(crate) y0: u32,
    pub(crate) x1: u32,
    pub(crate) y1: u32,
    /// B.10.5's "number of missing bit-planes": how many of the band's most
    /// significant magnitude bits are known to be zero everywhere here.
    pub(crate) zero_planes: u8,
    /// Coding passes accumulated over every layer that included this block.
    pub(crate) passes: u32,
    /// B.10.7's codeword segments, in order, each with the coding passes it
    /// carries.
    ///
    /// Usually one, holding every byte the code-block contributed across
    /// every layer — that is B.10.7.1's case and it is what a codestream with
    /// neither Table A.19 bit 0 nor bit 2 always produces. With either set,
    /// B.10.7.2 splits the contribution at the passes Tables D.8 and D.9
    /// terminate, and tier-1 opens a fresh reader on each one.
    ///
    /// **A segment is not the same thing as a signalled length**, and keeping
    /// them apart is the whole reason this is a list of segments rather than
    /// a list of lengths. B.10.7.2 signals a length for the final pass
    /// included in a packet whether or not that pass terminated, so a
    /// code-block whose passes span two layers gets two lengths for one
    /// segment. [`Segment::terminated`] records which of the two closed it,
    /// and a contribution that arrives against an unterminated segment is
    /// appended to it rather than starting a new one.
    pub(crate) segments: Vec<Segment>,
    /// Tier-1's output: signed coefficients in scan order, whose magnitudes
    /// occupy [`CodeBlock::planes`] bits. Empty until tier-1 has run.
    pub(crate) coefficients: Vec<i32>,
    /// Per coefficient, the lowest bit-plane whose magnitude bit tier-1
    /// actually decoded — which on a truncated stream is **not** the same for
    /// every coefficient of the block, and is what E.1.1.2 reconstructs the
    /// midpoint of.
    pub(crate) half_planes: Vec<u8>,
    /// How many magnitude bit-planes tier-1 decoded, which is what tells
    /// milestone 4 how far to shift them: `Mb - zero_planes - planes` is the
    /// distance a truncated stream left at the bottom.
    pub(crate) planes: u8,
    /// B.10.4: whether an earlier layer already included this block, which
    /// changes how inclusion is coded from a tag tree to one bit.
    included: bool,
    /// B.10.7's `Lblock`, which grows by the signalled number of 1-bits and
    /// never shrinks.
    lblock: u32,
}

impl CodeBlock {
    // Tier-1 reads these: it decodes a code-block bit-plane by bit-plane and
    // needs its extent to know where D.2's stripe scan ends. Kept here rather
    // than recomputed there, because the geometry that produced them is B.7's
    // and lives in this module.
    pub(crate) const fn width(&self) -> u32 {
        self.x1 - self.x0
    }

    pub(crate) const fn height(&self) -> u32 {
        self.y1 - self.y0
    }

    /// Adds one packet's contribution to this code-block.
    ///
    /// The merge is the whole of B.10.7.2's multi-layer case. A segment the
    /// previous packet left open — closed because the packet ended rather
    /// than because Tables D.8 or D.9 terminate that pass — is *continued*
    /// here: same segment, same bytes, same reader. Only a contribution
    /// arriving against a terminated segment, or against none, starts a new
    /// one.
    ///
    /// Getting this wrong is invisible without a multi-layer codestream and
    /// silent when it happens: a fresh MQ decoder mid-segment produces
    /// coefficients rather than an error, and the inverse wavelet turns those
    /// into a photograph.
    fn append(&mut self, bytes: &[u8], passes: u32, terminated: bool) {
        match self.segments.last_mut() {
            Some(open) if !open.terminated => {
                open.bytes.extend_from_slice(bytes);
                open.passes += passes;
                open.terminated = terminated;
            }
            _ => self.segments.push(Segment {
                bytes: bytes.to_vec(),
                passes,
                terminated,
            }),
        }
        self.passes += passes;
    }
}

/// One precinct's worth of one subband: its code-blocks and the two tag trees
/// that address them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PrecinctBand {
    pub(crate) blocks: Vec<CodeBlock>,
    /// Code-blocks across and down. The tag trees are over this grid, so a
    /// precinct with no code-blocks has trees with no nodes.
    pub(crate) w: u32,
    pub(crate) h: u32,
    /// B.10.4's inclusion tree.
    inclusion: TagTree,
    /// B.10.5's zero-bit-plane tree.
    zero_planes: TagTree,
}

/// One subband of one resolution (B.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Subband {
    pub(crate) orientation: Orientation,
    pub(crate) x0: u32,
    pub(crate) y0: u32,
    pub(crate) x1: u32,
    pub(crate) y1: u32,
    /// The decomposition level this subband belongs to, counting from the
    /// coarsest. E.1 needs it for the step size and F.3 for the lifting.
    pub(crate) level: u8,
    pub(crate) precincts: Vec<PrecinctBand>,
}

impl Subband {
    pub(crate) const fn is_empty(&self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }
}

/// One resolution of one tile-component (B.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Resolution {
    pub(crate) x0: u32,
    pub(crate) y0: u32,
    pub(crate) x1: u32,
    pub(crate) y1: u32,
    /// Precincts across and down (B.6).
    pub(crate) pw: u32,
    pub(crate) ph: u32,
    /// `(PPx, PPy)` in force here.
    pub(crate) ppx: u8,
    pub(crate) ppy: u8,
    pub(crate) bands: Vec<Subband>,
}

/// One tile-component, resolution 0 first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TileComponent {
    pub(crate) x0: u32,
    pub(crate) y0: u32,
    pub(crate) x1: u32,
    pub(crate) y1: u32,
    pub(crate) resolutions: Vec<Resolution>,
}

/// One tile: its components, in SIZ order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Tile {
    pub(crate) index: u16,
    pub(crate) components: Vec<TileComponent>,
}

// --- the tag tree (B.10.2) ----------------------------------------------

/// A node's value before any bit has determined it. Larger than any threshold
/// this decoder will use, since a threshold is bounded by the layer count
/// (65 535) and by the bit-plane count.
const UNKNOWN: u32 = 1 << 24;

/// T.800 B.10.2's tag tree: a quadtree over a `w` by `h` grid of leaves, in
/// which every node holds the minimum of its children.
///
/// The decoding is against a *threshold*, and it is incremental: a node's
/// bits are read once, by whichever packet first pushes the threshold past
/// them, and every later packet picks up where that one left off. That is why
/// this is state on the precinct rather than a local — and why decoding a
/// node "at the wrong level" is a defect that stays silent, since the bits
/// still come out of the stream in some order and the packet still ends where
/// it said it would.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TagTree {
    /// `(value, low)` per node, leaves first, then each coarser level.
    nodes: Vec<(u32, u32)>,
    /// `(width, height, offset)` per level, level 0 being the leaves.
    levels: Vec<(u32, u32, usize)>,
}

impl TagTree {
    pub(crate) fn new(w: u32, h: u32) -> TagTree {
        let mut levels = Vec::new();
        let mut offset = 0usize;
        let (mut lw, mut lh) = (w, h);
        while lw > 0 && lh > 0 {
            levels.push((lw, lh, offset));
            offset += (lw as usize) * (lh as usize);
            if lw == 1 && lh == 1 {
                break;
            }
            lw = lw.div_ceil(2);
            lh = lh.div_ceil(2);
        }
        TagTree {
            nodes: vec![(UNKNOWN, 0); offset],
            levels,
        }
    }

    /// The node index of `(x, y)` at `level`.
    fn at(&self, level: usize, x: u32, y: u32) -> Option<usize> {
        let &(lw, lh, offset) = self.levels.get(level)?;
        (x < lw && y < lh).then(|| offset + (y as usize) * (lw as usize) + (x as usize))
    }

    /// B.10.2's decoding procedure: is leaf `(x, y)`'s value below
    /// `threshold`?
    ///
    /// The walk is **root to leaf**, and the running `low` carried down it is
    /// the whole point of a tag tree: a child can never be smaller than its
    /// parent, so the bits already spent on the parent are bits the child
    /// does not spend again.
    pub(crate) fn decode(
        &mut self,
        bits: &mut PacketBits<'_>,
        x: u32,
        y: u32,
        threshold: u32,
    ) -> Result<bool, Refusal> {
        if self.levels.is_empty() {
            return Err(Refusal::Structure("a tag tree with no leaves"));
        }
        let mut low = 0u32;
        let mut last = 0usize;
        for level in (0..self.levels.len()).rev() {
            let shift = level as u32;
            let idx = self
                .at(level, x >> shift, y >> shift)
                .ok_or(Refusal::Structure("a tag tree leaf outside its grid"))?;
            last = idx;
            if self.nodes[idx].1 < low {
                self.nodes[idx].1 = low;
            }
            while self.nodes[idx].1 < threshold && self.nodes[idx].1 < self.nodes[idx].0 {
                if bits.bit()? == 1 {
                    self.nodes[idx].0 = self.nodes[idx].1;
                } else {
                    self.nodes[idx].1 += 1;
                }
            }
            low = self.nodes[idx].1;
        }
        Ok(self.nodes[last].0 < threshold)
    }

    /// The leaf's value, once [`TagTree::decode`] has returned true for it.
    pub(crate) fn value(&self, x: u32, y: u32) -> u32 {
        self.at(0, x, y).map_or(UNKNOWN, |i| self.nodes[i].0)
    }

    /// The coarsest node's value: the minimum over every leaf.
    #[cfg(test)]
    ///
    /// Resolving any one leaf resolves every node on its path to the root, so
    /// this is known long before the tree is. It is the assertion a wrong
    /// *level* fails first, because a tree read one level out still hands
    /// back small plausible integers for the leaves themselves.
    pub(crate) fn root_value(&self) -> u32 {
        self.levels
            .len()
            .checked_sub(1)
            .and_then(|top| self.at(top, 0, 0))
            .map_or(UNKNOWN, |i| self.nodes[i].0)
    }
}

// --- the packet header bit reader (B.10.1) ------------------------------

/// A bit reader over a packet header, with T.800 B.10.1's stuffing rule.
///
/// After a byte equal to `0xFF` the next byte carries only **seven** bits:
/// its top bit is not part of the header. That is what keeps a packet header
/// from ever containing a two-byte marker by accident, and it is also why a
/// packet header cannot be measured by counting bits — the byte count is what
/// the caller needs and what [`PacketBits::consumed`] gives.
///
/// Running out of data is a refusal rather than a stream of ones. A decoder
/// that reads past the end of a packet header gets *plausible* code-block
/// lengths out of it, which is the failure this whole module is written
/// against.
pub(crate) struct PacketBits<'a> {
    data: &'a [u8],
    at: usize,
    buf: u8,
    ct: u32,
}

impl<'a> PacketBits<'a> {
    pub(crate) fn new(data: &'a [u8]) -> PacketBits<'a> {
        PacketBits {
            data,
            at: 0,
            buf: 0,
            ct: 0,
        }
    }

    pub(crate) fn bit(&mut self) -> Result<u8, Refusal> {
        if self.ct == 0 {
            let next = *self
                .data
                .get(self.at)
                .ok_or(Refusal::Truncated("a packet header"))?;
            self.at += 1;
            // The stuffing rule, and the only place it appears.
            self.ct = if self.buf == 0xFF { 7 } else { 8 };
            self.buf = next;
        }
        self.ct -= 1;
        Ok((self.buf >> self.ct) & 1)
    }

    pub(crate) fn bits(&mut self, n: u32) -> Result<u32, Refusal> {
        if n > 32 {
            return Err(Refusal::Structure(
                "a packet header field wider than 32 bits",
            ));
        }
        let mut v = 0u32;
        for _ in 0..n {
            v = (v << 1) | u32::from(self.bit()?);
        }
        Ok(v)
    }

    /// B.10.1: the header ends on a byte boundary, and if its last byte was
    /// `0xFF` the stuffed byte after it belongs to the header too.
    fn align(&mut self) -> Result<(), Refusal> {
        if self.buf == 0xFF {
            // The stuffed byte is present even when no bit of it was used.
            if self.at >= self.data.len() {
                return Err(Refusal::Truncated("a packet header's stuffed byte"));
            }
            self.at += 1;
        }
        self.ct = 0;
        self.buf = 0;
        Ok(())
    }

    pub(crate) fn consumed(&self) -> usize {
        self.at
    }
}

// --- geometry (B.5 to B.7) ----------------------------------------------

/// `ceil(a / b)` for a positive `b`, correct for a negative `a`.
///
/// B.5's subband bounds subtract half a subband before dividing, so the
/// numerator genuinely goes negative for a tile-component that starts near
/// the origin — and `(-3) / 4` in Rust is 0 by truncation, which is the right
/// answer here only by accident and the wrong one for `-5 / 4`.
const fn ceil_div(a: i64, b: i64) -> i64 {
    (a + b - 1).div_euclid(b)
}

const fn floor_div(a: i64, b: i64) -> i64 {
    a.div_euclid(b)
}

/// [`decode_tiles_counted`] with its count dropped, the door the module's
/// tests read tier-2 through.
#[cfg(test)]
pub(crate) fn decode_tiles(stream: &Codestream<'_>) -> Result<Vec<Tile>, Refusal> {
    decode_tiles_counted(stream, &mut 0)
}

/// Builds every tile's geometry and reads every packet, adding to `steps` the
/// work it did (`docs/design/resource-exhaustion.md`, "The counters"): what
/// its budget was charged — each precinct and code-block laid out, each
/// packet and progression volume ordered — and each packet read and each
/// code-block its header examined, which a packet that includes nothing
/// still walks.
pub(crate) fn decode_tiles_counted(
    stream: &Codestream<'_>,
    steps: &mut u64,
) -> Result<Vec<Tile>, Refusal> {
    let mut budget = MAX_JPX_CODE_BLOCKS;
    let tiles = read_tiles(stream, &mut budget, steps);
    *steps = steps.saturating_add(MAX_JPX_CODE_BLOCKS.saturating_sub(budget));
    tiles
}

fn read_tiles(
    stream: &Codestream<'_>,
    budget: &mut u64,
    steps: &mut u64,
) -> Result<Vec<Tile>, Refusal> {
    let count = u64::from(stream.siz.tiles_x) * u64::from(stream.siz.tiles_y);
    let mut tiles = Vec::new();
    for t in 0..count {
        let t = u32::try_from(t).map_err(|_| Refusal::Budget("tiles"))?;
        let index = u16::try_from(t).map_err(|_| Refusal::Budget("tiles"))?;
        let mut tile = build_tile(stream, t, index, budget)?;
        // A tile whose declared parts did not all arrive has no complete set
        // of coefficients. Its geometry is still built, so the picture keeps
        // its shape and the tile stays at the value the plane was initialised
        // to; only the packet read is skipped. See `check_tile_parts`.
        if !stream.short_tiles.get(t as usize).copied().unwrap_or(false) {
            read_tile_packets(stream, &mut tile, budget, steps)?;
        }
        tiles.push(tile);
    }
    Ok(tiles)
}

/// Where one packet stands in a tile's read order, as
/// `(layer, resolution, component, precinct)`: [`layout_for_test`]'s order.
#[cfg(test)]
pub(crate) type PacketPlace = (u16, u8, u16, u32);

/// Tile `t`'s geometry and the order its packets are read in, as
/// `(layer, resolution, component, precinct)`, for the test writer that
/// encodes whole codestreams from chosen coefficients
/// (`tests::writer::coded`).
///
/// Test-only, and the decoder's own geometry and order rather than a second
/// derivation of them: what that writer is for is holding two paths of this
/// decoder to each other, a reduced decode against a full one, and a writer
/// that laid code-blocks out by a rule of its own could only disagree with
/// the decoder about the layout, which is not what those tests ask.
#[cfg(test)]
pub(crate) fn layout_for_test(
    stream: &Codestream<'_>,
    t: u32,
) -> Result<(Tile, Vec<PacketPlace>), Refusal> {
    let mut budget = MAX_JPX_CODE_BLOCKS;
    let index = u16::try_from(t).map_err(|_| Refusal::Budget("tiles"))?;
    let tile = build_tile(stream, t, index, &mut budget)?;
    let cod = stream.cod_for(index).clone();
    let poc = stream.progression_volumes(index);
    let order = packet_order(stream, &tile, &cod, poc.as_deref(), &mut budget)?;
    Ok((
        tile,
        order
            .into_iter()
            .map(|p| (p.layer, p.resolution, p.component, p.precinct))
            .collect(),
    ))
}

/// What the reader charges its budget for tile `t`: its partition, the walk of
/// its progression order and its packets.
#[cfg(test)]
pub(crate) fn layout_cost_for_test(stream: &Codestream<'_>, t: u32) -> u64 {
    let mut budget = MAX_JPX_CODE_BLOCKS;
    let index = t as u16;
    let tile = build_tile(stream, t, index, &mut budget).expect("it lays out");
    let cod = stream.cod_for(index).clone();
    packet_order(stream, &tile, &cod, None, &mut budget).expect("it orders");
    MAX_JPX_CODE_BLOCKS - budget
}

/// B.5 to B.7 for one tile: resolutions, subbands, precincts, code-blocks.
/// The reader's geometry and the writer's: `encode_tier2.rs` holds it to
/// partitions worked by hand, which a round trip through both cannot.
pub(crate) fn build_tile(
    stream: &Codestream<'_>,
    t: u32,
    index: u16,
    budget: &mut u64,
) -> Result<Tile, Refusal> {
    let mut components = Vec::with_capacity(stream.siz.components.len());
    for c in 0..stream.siz.components.len() {
        let style = stream.style_for(index, c);
        let (x0, y0, x1, y1) = stream.siz.tile_component_bounds(t, c);
        let mut resolutions = Vec::with_capacity(usize::from(style.levels) + 1);
        for r in 0..=usize::from(style.levels) {
            resolutions.push(build_resolution(style, r, (x0, y0, x1, y1), budget)?);
        }
        components.push(TileComponent {
            x0,
            y0,
            x1,
            y1,
            resolutions,
        });
    }
    Ok(Tile { index, components })
}

/// A rectangle in the coordinates B.5 and B.6 work in, `(x0, y0, x1, y1)`,
/// signed because (B-15) subtracts half a sub-band before it divides.
type Bounds = (i64, i64, i64, i64);

/// One resolution of a tile-component before it is divided into code-blocks:
/// (B-14)'s rectangle, (B-16)'s precinct grid and (B-15)'s sub-bands.
struct Shape {
    bounds: Bounds,
    /// Precincts across and down.
    grid: (u32, u32),
    /// The decomposition level its sub-bands belong to.
    level: u8,
    bands: Vec<(Orientation, Bounds)>,
}

fn shape(style: &CodingStyle, r: usize, bounds: (u32, u32, u32, u32)) -> Shape {
    let (tcx0, tcy0, tcx1, tcy1) = (
        i64::from(bounds.0),
        i64::from(bounds.1),
        i64::from(bounds.2),
        i64::from(bounds.3),
    );
    // B.5 equation B-14: resolution `r` is the tile-component divided by
    // 2^(NL - r), rounded up.
    let nb = i64::from(style.levels) - r as i64;
    let scale = 1i64 << nb;
    let (rx0, ry0, rx1, ry1) = (
        ceil_div(tcx0, scale),
        ceil_div(tcy0, scale),
        ceil_div(tcx1, scale),
        ceil_div(tcy1, scale),
    );

    let (ppx, ppy) = style.precinct_exponents(r);
    // B.6: precincts partition the *resolution* grid, anchored at the origin.
    let grid = if rx1 > rx0 && ry1 > ry0 {
        (
            (floor_div(rx1 - 1, 1i64 << ppx) - floor_div(rx0, 1i64 << ppx) + 1) as u32,
            (floor_div(ry1 - 1, 1i64 << ppy) - floor_div(ry0, 1i64 << ppy) + 1) as u32,
        )
    } else {
        (0, 0)
    };

    let orientations: &[Orientation] = if r == 0 {
        &[Orientation::Ll]
    } else {
        &[Orientation::Hl, Orientation::Lh, Orientation::Hh]
    };
    // The decomposition level a subband belongs to: NL for resolution 0's LL,
    // and NL - r + 1 for the three at resolution r.
    let level = if r == 0 {
        style.levels
    } else {
        style.levels - r as u8 + 1
    };
    let sub_nb = i64::from(level);
    let bands = orientations
        .iter()
        .map(|&orientation| {
            let (xob, yob) = orientation.offsets();
            let denom = 1i64 << sub_nb;
            let half = 1i64 << (sub_nb - 1).max(0);
            // B.5 equation B-15, whose offsets are zero for LL. The
            // subtraction is what makes `ceil_div`'s negative case reachable.
            let band = (
                ceil_div(tcx0 - half * xob, denom),
                ceil_div(tcy0 - half * yob, denom),
                ceil_div(tcx1 - half * xob, denom),
                ceil_div(tcy1 - half * yob, denom),
            );
            (orientation, band)
        })
        .collect();
    Shape {
        bounds: (rx0, ry0, rx1, ry1),
        grid,
        level,
        bands,
    }
}

fn build_resolution(
    style: &CodingStyle,
    r: usize,
    bounds: (u32, u32, u32, u32),
    budget: &mut u64,
) -> Result<Resolution, Refusal> {
    let Shape {
        bounds: (rx0, ry0, rx1, ry1),
        grid: (pw, ph),
        level,
        bands,
    } = shape(style, r, bounds);
    charge(budget, u64::from(pw) * u64::from(ph))?;
    let (ppx, ppy) = style.precinct_exponents(r);
    let bands = bands
        .into_iter()
        .map(|(orientation, band)| {
            let precincts = build_precincts(
                band,
                (rx0, ry0),
                (pw, ph),
                (ppx, ppy),
                style.code_block_exponents(r),
                r,
                budget,
            )?;
            let (bx0, by0, bx1, by1) = band;
            Ok(Subband {
                orientation,
                x0: clamp_u32(bx0),
                y0: clamp_u32(by0),
                x1: clamp_u32(bx1),
                y1: clamp_u32(by1),
                level,
                precincts,
            })
        })
        .collect::<Result<_, _>>()?;

    Ok(Resolution {
        x0: clamp_u32(rx0),
        y0: clamp_u32(ry0),
        x1: clamp_u32(rx1),
        y1: clamp_u32(ry1),
        pw,
        ph,
        ppx,
        ppy,
        bands,
    })
}

/// How many precincts tile `t` is divided into, and how many code-blocks: the
/// two together are what [`build_tile`] charges for it, counted without laying
/// any of them out, which is how an encoder refuses a partition before it has
/// coded anything.
///
/// A sub-band's code-blocks are the cells of B.7's grid it touches. Its
/// precincts cut none of them in two, since (B-17) and (B-18) keep a
/// code-block no larger than a precinct and both grids start at the origin.
pub(crate) fn partition_size(stream: &Codestream<'_>, t: u32) -> (u64, u64) {
    let (mut precincts, mut blocks) = (0u64, 0u64);
    for c in 0..stream.siz.components.len() {
        let style = stream.style_for(t as u16, c);
        let bounds = stream.siz.tile_component_bounds(t, c);
        for r in 0..=usize::from(style.levels) {
            let Shape { grid, bands, .. } = shape(style, r, bounds);
            precincts += u64::from(grid.0) * u64::from(grid.1);
            let (cbx, cby) = style.code_block_exponents(r);
            let cells = |from: i64, to: i64, exponent: u8| {
                (floor_div(to - 1, 1i64 << exponent) - floor_div(from, 1i64 << exponent) + 1) as u64
            };
            blocks += bands
                .iter()
                .filter(|(_, (x0, y0, x1, y1))| x0 < x1 && y0 < y1)
                .map(|&(_, (x0, y0, x1, y1))| cells(x0, x1, cbx) * cells(y0, y1, cby))
                .sum::<u64>();
        }
    }
    (precincts, blocks)
}

/// B.7: the code-blocks of every precinct of one subband.
#[allow(clippy::too_many_arguments)]
fn build_precincts(
    band: Bounds,
    res_origin: (i64, i64),
    grid: (u32, u32),
    precinct: (u8, u8),
    code_block: (u8, u8),
    r: usize,
    budget: &mut u64,
) -> Result<Vec<PrecinctBand>, Refusal> {
    let (bx0, by0, bx1, by1) = band;
    let (pw, ph) = grid;
    // A precinct in *subband* coordinates: one-to-one at resolution 0, half
    // as wide and half as tall above it, because one resolution's precinct
    // spans two subband samples in each direction.
    let (spx, spy) = if r == 0 {
        (i64::from(precinct.0), i64::from(precinct.1))
    } else {
        (
            i64::from(precinct.0).max(1) - 1,
            i64::from(precinct.1).max(1) - 1,
        )
    };
    let (cbx, cby) = (i64::from(code_block.0), i64::from(code_block.1));
    let (rx0, ry0) = res_origin;
    let base_x = floor_div(rx0, 1i64 << precinct.0);
    let base_y = floor_div(ry0, 1i64 << precinct.1);

    let mut out = Vec::with_capacity((pw as usize).saturating_mul(ph as usize));
    for py in 0..ph {
        for px in 0..pw {
            // This precinct's window in subband coordinates, clipped to the
            // subband. Empty when the subband is.
            let gx0 = (base_x + i64::from(px)) << spx;
            let gy0 = (base_y + i64::from(py)) << spy;
            let x0 = gx0.max(bx0);
            let y0 = gy0.max(by0);
            let x1 = (gx0 + (1i64 << spx)).min(bx1);
            let y1 = (gy0 + (1i64 << spy)).min(by1);

            let (w, h, blocks) = if x0 < x1 && y0 < y1 {
                // B.7: code-blocks partition the subband on a grid anchored
                // at the origin, so the first one in a precinct is usually a
                // partial block.
                let k0 = floor_div(x0, 1i64 << cbx);
                let k1 = floor_div(x1 - 1, 1i64 << cbx);
                let l0 = floor_div(y0, 1i64 << cby);
                let l1 = floor_div(y1 - 1, 1i64 << cby);
                let w = (k1 - k0 + 1) as u32;
                let h = (l1 - l0 + 1) as u32;
                charge(budget, u64::from(w) * u64::from(h))?;
                let mut blocks = Vec::with_capacity((w as usize) * (h as usize));
                for l in l0..=l1 {
                    for k in k0..=k1 {
                        blocks.push(CodeBlock {
                            x0: clamp_u32((k << cbx).max(x0)),
                            y0: clamp_u32((l << cby).max(y0)),
                            x1: clamp_u32(((k + 1) << cbx).min(x1)),
                            y1: clamp_u32(((l + 1) << cby).min(y1)),
                            lblock: 3,
                            ..CodeBlock::default()
                        });
                    }
                }
                (w, h, blocks)
            } else {
                (0, 0, Vec::new())
            };
            out.push(PrecinctBand {
                blocks,
                w,
                h,
                inclusion: TagTree::new(w, h),
                zero_planes: TagTree::new(w, h),
            });
        }
    }
    Ok(out)
}

fn clamp_u32(v: i64) -> u32 {
    v.clamp(0, i64::from(u32::MAX)) as u32
}

/// Spends `n` from the total. Spent and never refunded — see [`super`].
fn charge(budget: &mut u64, n: u64) -> Result<(), Refusal> {
    *budget = budget
        .checked_sub(n)
        .ok_or(Refusal::Budget("code-blocks, precincts and packets"))?;
    Ok(())
}

// --- the packet sequence (B.12) -----------------------------------------

/// One packet's address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Packet {
    layer: u16,
    resolution: u8,
    component: u16,
    precinct: u32,
}

/// One progression order volume (B.12.2), resolved against this tile.
///
/// A volume is [`Progression`] plus (B-21)'s three bounds, already clamped to
/// what the tile actually has — so the loops below are the ones B.12.1
/// writes, with `0` and the maximum replaced by the volume's own ends.
///
/// **The default is a volume, not a special case.** B.12.2 opens with "The
/// progression order default is signalled in the COD marker segment ... The
/// progression loops of B.12.1 all go from zero to the maximum value", which
/// is exactly [`Volume::whole`]. A codestream with no POC therefore runs the
/// same code as one with a single-progression POC covering everything, and
/// there is no second sequencer to drift from the first.
#[derive(Clone, Copy, Debug)]
struct Volume {
    /// `CSpod <= i < CEpod`.
    components: (usize, usize),
    /// `RSpod <= r < REpod`.
    resolutions: (usize, usize),
    /// `0 <= l < LEpod`.
    layers: u16,
    order: Progression,
}

impl Volume {
    /// B.12.2's default: every loop from zero to the maximum value.
    fn whole(cod: &super::codestream::Cod, tile: &Tile, max_res: usize) -> Volume {
        Volume {
            components: (0, tile.components.len()),
            resolutions: (0, max_res),
            layers: cod.layers,
            order: cod.progression,
        }
    }

    /// One POC progression, with (B-21)'s bounds clamped to the tile.
    ///
    /// **Clamping is the whole of what B.12.3 licenses here**, and it is
    /// worth being exact about which sentence: "the POC marker segments may
    /// describe more progression order volumes than exist in the codestream".
    /// A volume naming resolution levels or components the tile does not have
    /// describes no packets, so its surplus is dropped rather than refused —
    /// Table A.32's ceilings are constants (33, 256, 16 384) rather than this
    /// tile's geometry, so an encoder asking for "everything" writes the
    /// constant.
    ///
    /// The layer end is clamped the same way and for the same reason: COD's
    /// `SGcod` fixes the layer count, and Table A.32 lets `LYEpoc` run to
    /// 65 535 regardless.
    fn of(poc: &Poc, cod: &super::codestream::Cod, tile: &Tile, max_res: usize) -> Volume {
        let cs = usize::from(poc.component_start).min(tile.components.len());
        let ce = usize::from(poc.component_end).min(tile.components.len());
        let rs = usize::from(poc.resolution_start).min(max_res);
        let re = usize::from(poc.resolution_end).min(max_res);
        Volume {
            components: (cs, ce),
            resolutions: (rs, re),
            layers: poc.layer_end.min(cod.layers),
            order: poc.order,
        }
    }
}

/// Reads every packet of one tile, over the concatenation of its tile-parts,
/// adding to `steps` each packet read and each code-block its header
/// examined.
fn read_tile_packets(
    stream: &Codestream<'_>,
    tile: &mut Tile,
    budget: &mut u64,
    steps: &mut u64,
) -> Result<(), Refusal> {
    let cod = stream.cod_for(tile.index).clone();
    // B.9: the packets of a tile run across its tile-parts as one sequence,
    // so the parts are joined before anything is read out of them.
    let mut data = Vec::new();
    for part in stream.tile_parts.iter().filter(|p| p.tile == tile.index) {
        data.extend_from_slice(part.data);
    }

    // A.7.4 and A.7.5: the headers may have been moved out of the bit
    // stream. `packed_headers` answers which of B.10's three places this
    // tile's headers are in; everything below is the same reader either way.
    let packed = stream.packed_headers(tile.index)?;
    let mut headers = match &packed {
        Some(p) => HeaderSource::Packed {
            bytes: &p.bytes,
            at: 0,
        },
        None => HeaderSource::InStream,
    };
    let empty = Packed::default();
    let seams = packed.as_ref().unwrap_or(&empty);

    // A.6.6 and B.12.3's precedence, resolved once for the whole tile: a
    // tile-part POC, else the main header's, else nothing and B.12.1's
    // unbounded loops stand.
    let poc = stream.progression_volumes(tile.index);
    let order = packet_order(stream, tile, &cod, poc.as_deref(), budget)?;
    // Table A.19's bits 0 and 2 per component, with A.6.2's four-deep
    // precedence applied once rather than per packet.
    let schedules: Vec<Schedule> = (0..tile.components.len())
        .map(|c| stream.style_for(tile.index, c).schedule())
        .collect();
    let mut at = 0usize;
    let mut seam = 0usize;
    // A run of zero bytes is a tile-part that carried no packets, and its
    // seam falls before the first header rather than after one.
    check_seams(&headers, seams, &mut seam)?;
    for packet in order {
        at = read_packet(
            tile,
            &cod,
            &schedules,
            &packet,
            &data,
            at,
            &mut headers,
            steps,
        )?;
        check_seams(&headers, seams, &mut seam)?;
    }
    // The integrity check, in its plainest form: the packets of a tile
    // consume the tile's data exactly. A tier-2 parse that has gone wrong
    // almost never ends on the last byte by accident.
    if at != data.len() {
        return Err(Refusal::PacketLength);
    }
    // And its packed half. With the headers moved out, the bit-stream check
    // above only covers the bodies, so on its own it would let a header read
    // that stopped short of the packed stream through — which is exactly
    // the mis-parse this decoder refuses everywhere else.
    if let HeaderSource::Packed { bytes, at } = headers {
        if at != bytes.len() || seam != seams.boundaries.len() {
            return Err(Refusal::PacketLength);
        }
    }
    Ok(())
}

/// Where a packet's header bits come from.
///
/// B.10 gives three places and this is the fork between them: the header
/// immediately before its own body in the bit stream, or a packed stream
/// filled from PPM or from PPT. **The fork is the byte source and nothing
/// else** — [`read_packet`] below is one reader, and the packed case does
/// not get a second copy of B.10's header syntax to drift away from the
/// first.
enum HeaderSource<'a> {
    InStream,
    Packed { bytes: &'a [u8], at: usize },
}

impl HeaderSource<'_> {
    /// How far into the packed stream the headers have been read, or `None`
    /// when they are in the bit stream and the bit stream's own cursor is
    /// the answer.
    const fn packed_at(&self) -> Option<usize> {
        match self {
            HeaderSource::InStream => None,
            HeaderSource::Packed { at, .. } => Some(*at),
        }
    }
}

/// Checks the packed stream's seams as they are passed (A.7.4, A.7.5).
///
/// Each of [`Packed::boundaries`] is an offset the standard requires to fall
/// between two packet headers. Landing on one advances past it; passing one
/// without landing on it means the header read straddled a seam the
/// standard says it cannot, which is a mis-parse and refused as one.
fn check_seams(
    headers: &HeaderSource<'_>,
    seams: &Packed,
    next: &mut usize,
) -> Result<(), Refusal> {
    let Some(at) = headers.packed_at() else {
        return Ok(());
    };
    while let Some(&seam) = seams.boundaries.get(*next) {
        if seam > at {
            break;
        }
        if seam < at {
            return Err(Refusal::PacketLength);
        }
        *next += 1;
    }
    Ok(())
}

/// The packet sequence of one tile: B.12's five progression orders, over
/// B.12.2's progression order volumes.
///
/// One volume when no POC reaches this tile, and one per progression of the
/// POC that does. **The volumes run in the order the segment lists them**
/// (B.12.2: "All the packets included in the entire progression order volume
/// are found in order in the codestream before the next progression order
/// change takes effect"), and a packet emitted by an earlier volume is not
/// emitted again (A.6.6's `LYEpoc`: "Packets that have already been included
/// in the codestream are not included again").
///
/// That last rule is why [`Emitter`] carries a set. Every volume's layer loop
/// starts at zero — A.6.6 says so in as many words — so two volumes over the
/// same `(component, resolution, precinct)` with different `LYEpoc` both walk
/// the low layers, and only the set makes the second one pick up where the
/// first stopped. B.12.2 states the consequence rather than the mechanism:
/// "Therefore, the layer always starts with the next one for a given
/// tile-component, resolution level and precinct. The decoder is required to
/// determine the next layer."
fn packet_order(
    stream: &Codestream<'_>,
    tile: &Tile,
    cod: &super::codestream::Cod,
    poc: Option<&[Poc]>,
    budget: &mut u64,
) -> Result<Vec<Packet>, Refusal> {
    let max_res = tile
        .components
        .iter()
        .map(|c| c.resolutions.len())
        .max()
        .unwrap_or(0);
    let volumes: Vec<Volume> = match poc {
        Some(progressions) => progressions
            .iter()
            .map(|p| Volume::of(p, cod, tile, max_res))
            .collect(),
        None => vec![Volume::whole(cod, tile, max_res)],
    };

    let mut out = Emitter::default();
    for volume in volumes {
        let (c0, c1) = volume.components;
        let (r0, r1) = volume.resolutions;
        match volume.order {
            Progression::Lrcp => {
                for l in 0..volume.layers {
                    for r in r0..r1 {
                        for c in c0..c1 {
                            for p in 0..precinct_count(tile, c, r) {
                                out.emit(l, r, c, p, budget)?;
                            }
                        }
                    }
                }
            }
            Progression::Rlcp => {
                for r in r0..r1 {
                    for l in 0..volume.layers {
                        for c in c0..c1 {
                            for p in 0..precinct_count(tile, c, r) {
                                out.emit(l, r, c, p, budget)?;
                            }
                        }
                    }
                }
            }
            // The three positional orders walk the reference grid rather than
            // a precinct index, so a packet's address has to be recovered
            // from a coordinate. B.12.1.3 to B.12.1.5.
            Progression::Rpcl | Progression::Pcrl | Progression::Cprl => {
                positional_order(stream, tile, &volume, &mut out, budget)?;
            }
        }
    }
    Ok(out.packets)
}

/// The packet sequence as it is built, with A.6.6's "not included again"
/// rule.
///
/// The set is a `BTreeSet` rather than a hash set for the reason every
/// ordered container in this tree is one: nothing here depends on its
/// iteration order, but a container whose behaviour is a hash seed is a
/// container ruling 4 has to argue about, and this one never has to.
#[derive(Default)]
struct Emitter {
    packets: Vec<Packet>,
    seen: BTreeSet<Packet>,
}

impl Emitter {
    fn emit(
        &mut self,
        l: u16,
        r: usize,
        c: usize,
        p: u32,
        budget: &mut u64,
    ) -> Result<(), Refusal> {
        // Charged before the duplicate is dropped, because the budget is a
        // work budget: a POC describing a thousand overlapping volumes costs
        // the walk whether or not the packets are new.
        charge(budget, 1)?;
        let packet = Packet {
            layer: l,
            resolution: u8::try_from(r).map_err(|_| Refusal::Budget("resolutions"))?,
            component: u16::try_from(c).map_err(|_| Refusal::Budget("components"))?,
            precinct: p,
        };
        if self.seen.insert(packet) {
            self.packets.push(packet);
        }
        Ok(())
    }
}

fn precinct_count(tile: &Tile, c: usize, r: usize) -> u32 {
    tile.components
        .get(c)
        .and_then(|comp| comp.resolutions.get(r))
        .map_or(0, |res| res.pw.saturating_mul(res.ph))
}

/// B.12.1.3 to B.12.1.5: RPCL, PCRL and CPRL.
///
/// All three walk positions on the reference grid and ask, at each one,
/// whether it is the origin of a precinct of some (component, resolution).
/// The step is the smallest precinct projected back onto the reference grid,
/// so the walk visits every precinct origin and nothing else — a walk in
/// single pixels would be correct and would also be the tile's area in
/// iterations.
fn positional_order(
    stream: &Codestream<'_>,
    tile: &Tile,
    volume: &Volume,
    out: &mut Emitter,
    budget: &mut u64,
) -> Result<(), Refusal> {
    let (tx0, ty0, tx1, ty1) = stream.siz.tile_bounds(u32::from(tile.index));
    if tx0 >= tx1 || ty0 >= ty1 {
        return Ok(());
    }
    let (vc0, vc1) = volume.components;
    let (vr0, vr1) = volume.resolutions;

    // CPRL walks each component's own positions; RPCL and PCRL share one
    // walk across all of them, which is why the step is a minimum over
    // whichever components the order is about. With a POC in force the
    // component axis is (B-21)'s `CSpod <= i < CEpod` rather than every
    // component of the tile, so the split is over the volume.
    let ranges: Vec<(usize, usize)> = match volume.order {
        Progression::Cprl => (vc0..vc1).map(|c| (c, c + 1)).collect(),
        _ => vec![(vc0, vc1)],
    };

    for (c0, c1) in ranges {
        let Some((dx, dy)) = walk_step(stream, tile.index, c0..c1, vr0..vr1) else {
            continue;
        };

        let mut positions = Vec::new();
        let mut y = u64::from(ty0);
        while y < u64::from(ty1) {
            let mut x = u64::from(tx0);
            while x < u64::from(tx1) {
                charge(budget, 1)?;
                positions.push((x, y));
                x += dx - (x % dx);
            }
            y += dy - (y % dy);
        }

        match volume.order {
            // B.12.1.3: resolution, then position, then component, then
            // layer.
            Progression::Rpcl => {
                for r in vr0..vr1 {
                    for &(x, y) in &positions {
                        for c in c0..c1 {
                            for l in layers_of(volume, tile, c, r, x, y, stream, tx0, ty0) {
                                out.emit(l.0, r, c, l.1, budget)?;
                            }
                        }
                    }
                }
            }
            // B.12.1.4: position, then component, then resolution, then
            // layer.
            Progression::Pcrl => {
                for &(x, y) in &positions {
                    for c in c0..c1 {
                        for r in vr0..vr1.min(tile.components[c].resolutions.len()) {
                            for l in layers_of(volume, tile, c, r, x, y, stream, tx0, ty0) {
                                out.emit(l.0, r, c, l.1, budget)?;
                            }
                        }
                    }
                }
            }
            // B.12.1.5: component, then position, then resolution, then
            // layer. The component loop is the `ranges` split above.
            _ => {
                for &(x, y) in &positions {
                    for c in c0..c1 {
                        for r in vr0..vr1.min(tile.components[c].resolutions.len()) {
                            for l in layers_of(volume, tile, c, r, x, y, stream, tx0, ty0) {
                                out.emit(l.0, r, c, l.1, budget)?;
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// How far apart the positions of B.12.1.3 to B.12.1.5's walk are, across and
/// down, over `components` and `resolutions`: the finest precinct there is,
/// projected onto the reference grid. `None` where there is none.
///
/// The step is the finest precinct the walk will actually visit. Taking it over
/// resolutions outside a volume's `RSpod..REpod` would step the walk in units
/// no packet of it is anchored to, and the surplus positions would be dropped by
/// [`precinct_at`] anyway — but a *coarser* step than the volume needs would
/// skip precinct origins, so the minimum is over the volume's own resolutions
/// and not over the tile's.
fn walk_step(
    stream: &Codestream<'_>,
    t: u16,
    components: Range<usize>,
    resolutions: Range<usize>,
) -> Option<(u64, u64)> {
    components
        .filter_map(|c| Some((stream.siz.components.get(c)?, stream.style_for(t, c))))
        .flat_map(|(component, style)| {
            let levels = usize::from(style.levels);
            (resolutions.start..resolutions.end.min(levels + 1)).map(move |r| {
                let (ppx, ppy) = style.precinct_exponents(r);
                // The shift is bounded: PPx is at most 15 and the level count
                // at most 32, so 47 bits on a `u64` that starts at 8.
                let span = |separation: u8, exponent: u8| {
                    let shift = (usize::from(exponent) + levels - r).min(48);
                    (u64::from(separation) << shift).max(1)
                };
                (span(component.dx, ppx), span(component.dy, ppy))
            })
        })
        .reduce(|(dx, dy), (sx, sy)| (dx.min(sx), dy.min(sy)))
}

/// How many positions the walk of tile `t`'s progression order visits, where it
/// is one of the three that walk: what [`positional_order`] charges for them,
/// beside a packet for each layer of each precinct.
pub(crate) fn positions(stream: &Codestream<'_>, t: u32) -> u64 {
    let (x0, y0, x1, y1) = stream.siz.tile_bounds(t);
    if x0 >= x1 || y0 >= y1 {
        return 0;
    }
    let count = stream.siz.components.len();
    let walks: Vec<Range<usize>> = match stream.cod.progression {
        Progression::Lrcp | Progression::Rlcp => Vec::new(),
        Progression::Rpcl | Progression::Pcrl => core::iter::once(0..count).collect(),
        Progression::Cprl => (0..count).map(|c| c..c + 1).collect(),
    };
    // The first, and every multiple of the step past it.
    let along =
        |from: u32, to: u32, step: u64| (u64::from(to) - 1) / step - u64::from(from) / step + 1;
    walks
        .into_iter()
        .filter_map(|components| walk_step(stream, t as u16, components, 0..usize::MAX))
        .map(|(dx, dy)| along(x0, x1, dx) * along(y0, y1, dy))
        .sum()
}

/// `(layer, precinct)` for every layer, if `(x, y)` is a precinct origin of
/// `(c, r)`; empty otherwise. All three positional orders end in the layer
/// loop, so it is written once.
#[allow(clippy::too_many_arguments)]
fn layers_of(
    volume: &Volume,
    tile: &Tile,
    c: usize,
    r: usize,
    x: u64,
    y: u64,
    stream: &Codestream<'_>,
    tx0: u32,
    ty0: u32,
) -> Vec<(u16, u32)> {
    match precinct_at(stream, tile, c, r, x, y, tx0, ty0) {
        // (B-21)'s `0 <= l < LEpod`, which for a tile with no POC is
        // `0 <= l < L` — B.12.1's own bound, since `Volume::whole` puts the
        // COD's layer count here.
        Some(p) => (0..volume.layers).map(|l| (l, p)).collect(),
        None => Vec::new(),
    }
}

/// B.12.1.3's test: is `(x, y)` on the reference grid the origin of a
/// precinct of component `c` at resolution `r`, and if so, which?
#[allow(clippy::too_many_arguments)]
fn precinct_at(
    stream: &Codestream<'_>,
    tile: &Tile,
    c: usize,
    r: usize,
    x: u64,
    y: u64,
    tx0: u32,
    ty0: u32,
) -> Option<u32> {
    let comp = stream.siz.components.get(c)?;
    let tc = tile.components.get(c)?;
    let res = tc.resolutions.get(r)?;
    if res.pw == 0 || res.ph == 0 {
        return None;
    }
    let levels = tc.resolutions.len() as u32 - 1;
    let nb = levels - r as u32;
    let sx = u64::from(comp.dx) << nb;
    let sy = u64::from(comp.dy) << nb;
    let rpx = u64::from(comp.dx) << (nb + u32::from(res.ppx)).min(48);
    let rpy = u64::from(comp.dy) << (nb + u32::from(res.ppy)).min(48);

    // The second half of each test is the tile's own first row and column:
    // the tile does not start on a precinct boundary, and its first precinct
    // is a partial one that still has to be emitted. B.12.1.3 writes it
    // "(x = tx0) AND (trx0 · 2^(NL − r) NOT divisible by 2^(PPx + NL − r))",
    // the divisor carrying the levels as the multiplier does; a divisor of
    // 2^PPx alone drops that first precinct at every resolution below the
    // full one.
    let (px_span, py_span) = (
        1u64 << (nb + u32::from(res.ppx)).min(48),
        1u64 << (nb + u32::from(res.ppy)).min(48),
    );
    let on_x = x % rpx == 0 || (x == u64::from(tx0) && ((u64::from(res.x0) << nb) % px_span) != 0);
    let on_y = y % rpy == 0 || (y == u64::from(ty0) && ((u64::from(res.y0) << nb) % py_span) != 0);
    if !on_x || !on_y {
        return None;
    }

    let px = floor_div(ceil_div(x as i64, sx as i64), 1i64 << res.ppx)
        - floor_div(i64::from(res.x0), 1i64 << res.ppx);
    let py = floor_div(ceil_div(y as i64, sy as i64), 1i64 << res.ppy)
        - floor_div(i64::from(res.y0), 1i64 << res.ppy);
    if px < 0 || py < 0 || px >= i64::from(res.pw) || py >= i64::from(res.ph) {
        return None;
    }
    u32::try_from(py * i64::from(res.pw) + px).ok()
}

// --- one packet (B.10) --------------------------------------------------

/// SOP (A.8.1), which is six bytes and a sequence number.
const SOP: [u8; 2] = [0xFF, 0x91];
/// EPH (A.8.2), which is two bytes and no segment.
const EPH: [u8; 2] = [0xFF, 0x92];

/// Reads one packet's header and body, returning where the next one starts.
///
/// `at` and the returned offset are always in the **bit stream**, because
/// that is where a packet's body is in all three of B.10's arrangements.
/// Only the header bits move, and `headers` says where they moved to.
///
/// Adds to `steps` the packet and each code-block its header examined.
#[allow(clippy::too_many_arguments)]
fn read_packet(
    tile: &mut Tile,
    cod: &super::codestream::Cod,
    schedules: &[Schedule],
    packet: &Packet,
    data: &[u8],
    mut at: usize,
    headers: &mut HeaderSource<'_>,
    steps: &mut u64,
) -> Result<usize, Refusal> {
    *steps = steps.saturating_add(1);
    if cod.sop {
        // Signalled and absent is a refusal, not a shrug: SOP is the one
        // thing in the format that says where a packet begins, and a decoder
        // that carries on without it has given up the check it was offered.
        if data.get(at..at + 2) != Some(&SOP[..]) {
            return Err(Refusal::PacketLength);
        }
        at += 6;
        if at > data.len() {
            return Err(Refusal::Truncated("an SOP marker segment"));
        }
    }

    // A.8.1 leaves SOP where it was: "If PPM or PPT marker segments are
    // used, then the SOP marker segment may appear immediately before the
    // packet data in the bit stream" — so the check above reads the bit
    // stream in every case, and only the header bits below move.
    let header_bytes = match &*headers {
        HeaderSource::InStream => data.get(at..).ok_or(Refusal::Truncated("a packet"))?,
        HeaderSource::Packed { bytes, at } => bytes
            .get(*at..)
            .ok_or(Refusal::Truncated("a packed packet header"))?,
    };
    let mut bits = PacketBits::new(header_bytes);
    let mut contributions: Vec<Contribution> = Vec::new();

    // B.10.3: the first bit says whether the packet carries anything at all.
    if bits.bit()? == 1 {
        let component = usize::from(packet.component);
        let resolution = usize::from(packet.resolution);
        // A.6.2's precedence is already resolved in `schedules`, one entry
        // per component: a COC may set Table A.19's bits for one component
        // and not for another, and reading the main COD's byte for every
        // component would split a chroma plane's packets at a luma plane's
        // terminations.
        let schedule = schedules.get(component).copied().unwrap_or_default();
        let bands = tile
            .components
            .get(component)
            .and_then(|c| c.resolutions.get(resolution))
            .map(|r| r.bands.len())
            .unwrap_or(0);
        for b in 0..bands {
            let precinct = usize::try_from(packet.precinct)
                .map_err(|_| Refusal::Structure("a precinct index past addressable"))?;
            let Some(band) = tile.components[component].resolutions[resolution]
                .bands
                .get_mut(b)
            else {
                continue;
            };
            if band.is_empty() {
                // B.10: a subband with no coefficients in this tile signals
                // nothing at all, not an empty list.
                continue;
            }
            let Some(pb) = band.precincts.get_mut(precinct) else {
                return Err(Refusal::Structure(
                    "a packet naming a precinct that does not exist",
                ));
            };
            for i in 0..pb.blocks.len() {
                *steps = steps.saturating_add(1);
                let (gx, gy) = (i as u32 % pb.w.max(1), i as u32 / pb.w.max(1));
                let included = if pb.blocks[i].included {
                    // B.10.4: an already-included block costs one bit.
                    bits.bit()? == 1
                } else {
                    pb.inclusion
                        .decode(&mut bits, gx, gy, u32::from(packet.layer) + 1)?
                };
                if !included {
                    continue;
                }
                if !pb.blocks[i].included {
                    // B.10.5: the zero bit-plane count is decoded by raising
                    // the threshold until the tree resolves the leaf.
                    let mut threshold = 1u32;
                    while !pb.zero_planes.decode(&mut bits, gx, gy, threshold)? {
                        threshold += 1;
                        if threshold > 74 {
                            // T.800 caps a code-block at 31 magnitude
                            // bit-planes and Mb at 37; a tree that has not
                            // resolved by here is not describing a picture.
                            return Err(Refusal::Structure(
                                "a zero bit-plane count past any legal Mb",
                            ));
                        }
                    }
                    let value = pb.zero_planes.value(gx, gy);
                    pb.blocks[i].zero_planes = u8::try_from(value).map_err(|_| {
                        Refusal::Structure("a zero bit-plane count past any legal Mb")
                    })?;
                    pb.blocks[i].included = true;
                }
                let passes = read_pass_count(&mut bits)?;
                // `first` is where this packet's passes start in the
                // code-block's own numbering, which is every pass an earlier
                // layer already contributed. Without it the schedule would be
                // read at packet-local indices and a second layer would split
                // in the wrong places.
                let first = pb.blocks[i].passes;
                // The cap on what *earlier layers* already contributed, and it
                // is deliberately on `first` rather than on `first + passes`.
                //
                // Tier-1 refuses a code-block carrying more than
                // [`tier1::MAX_PASSES`] coding passes, and that refusal is
                // unchanged and still the one a single over-long packet gets.
                // What this stops is the accumulation *reaching* it: a
                // code-block's contribution is now a list of [`Segment`]s
                // rather than one byte vector, and B.10.7.2 gives `TERMALL`
                // one segment per pass, so with `Acod`'s `u16` layer count
                // 65 535 packets each declaring B.10.6's largest pass count
                // would build ten million segments out of about a megabyte of
                // header bits before tier-1 was reached to say no. The bytes
                // were always bounded by the codestream; the segment *count*
                // was not.
                //
                // `first > MAX_PASSES` cannot fire for a code-block tier-1
                // would have accepted, because the total is at least `first`.
                // So this narrows nothing and pre-empts no other refusal —
                // which a looser bound did, taking a hand-built tile away
                // from the packet-length check that is meant to catch it.
                if first > super::tier1::MAX_PASSES {
                    return Err(Refusal::Structure(
                        "more coding passes than any legal bit-plane count allows",
                    ));
                }
                let block = &mut pb.blocks[i];
                for segment in read_lengths(&mut bits, &mut block.lblock, schedule, first, passes)?
                {
                    contributions.push(Contribution {
                        component,
                        resolution,
                        band: b,
                        block: i,
                        passes: segment.passes,
                        length: segment.length,
                        terminated: segment.terminated,
                    });
                }
            }
        }
    }
    bits.align()?;
    let header_len = bits.consumed();

    // A.8.2 moves EPH with the header it delimits: "If the packet headers
    // are moved to a PPM or PPT marker segments (see A.7.4 and A.7.5), then
    // the EPH markers shall appear after the packet headers in the PPM or
    // PPT marker segments", and, in the same clause, "If packet headers are
    // not in-bit stream (i.e., PPM or PPT marker segments are used), this
    // marker shall not be used in the bit stream." B.10 says it once more:
    // "In the event that the packet header appears in a PPM or PPT marker
    // segment, the EPH marker (if used) must appear together with the packet
    // header."
    match headers {
        HeaderSource::InStream => {
            at += header_len;
            if cod.eph {
                if data.get(at..at + 2) != Some(&EPH[..]) {
                    return Err(Refusal::PacketLength);
                }
                at += 2;
            }
        }
        HeaderSource::Packed { bytes, at: hat } => {
            *hat += header_len;
            if cod.eph {
                if bytes.get(*hat..*hat + 2) != Some(&EPH[..]) {
                    return Err(Refusal::PacketLength);
                }
                *hat += 2;
            }
        }
    }

    // The bodies follow the header in the same order the header listed them.
    for c in contributions {
        let end = at
            .checked_add(c.length)
            .ok_or(Refusal::Structure("a code-block length past addressable"))?;
        let bytes = data
            .get(at..end)
            .ok_or(Refusal::Truncated("a code-block segment"))?;
        let block = &mut tile.components[c.component].resolutions[c.resolution].bands[c.band]
            .precincts[usize::try_from(packet.precinct).unwrap_or(0)]
        .blocks[c.block];
        block.append(bytes, c.passes, c.terminated);
        at = end;
    }
    Ok(at)
}

/// One codeword segment's worth of a code-block's contribution to a packet.
///
/// A struct rather than the pair of tuples this used to be. The header names
/// a code-block and then B.10.7.2's K lengths, and the bodies follow in the
/// same order — but "same order" is only checkable if a contribution carries
/// everything about itself, and the previous shape carried a length in a
/// second tuple whose other four slots were zero.
struct Contribution {
    component: usize,
    resolution: usize,
    band: usize,
    block: usize,
    /// (B-19)'s "coding passes added" for this segment.
    passes: u32,
    length: usize,
    /// Whether Tables D.8 or D.9 terminate the pass this segment ends on.
    terminated: bool,
}

/// One signalled length out of a packet header: B.10.7's `(bytes, passes)`
/// for one codeword segment, and which rule closed it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SignalledLength {
    pub(crate) length: usize,
    pub(crate) passes: u32,
    pub(crate) terminated: bool,
}

/// B.10.7: the `Lblock` signalling bits and then B.10.7.2's K lengths.
///
/// Split out of [`read_packet`] so that T.800's own worked examples can be
/// fed to it. B.10.7.1's NOTE 1 and B.10.7.2's NOTE each print a complete
/// valid bit sequence with the lengths it codes, which makes this one of the
/// few things in the decoder the standard adjudicates directly rather than
/// describes — see `tests::code_block_styles`.
///
/// `first` is the index, in the code-block's own pass numbering, of the first
/// pass this packet contributes; `passes` how many it contributes. `lblock`
/// is the code-block's running state variable and is updated in place.
pub(crate) fn read_lengths(
    bits: &mut PacketBits<'_>,
    lblock: &mut u32,
    schedule: Schedule,
    first: u32,
    passes: u32,
) -> Result<Vec<SignalledLength>, Refusal> {
    // B.10.7.1: "The value of Lblock is initially set to three. The number of
    // bytes contributed by each code-block is preceded by signalling bits
    // that increase the value of Lblock, as needed. A signalling bit of zero
    // indicates the current value of Lblock is sufficient. If there are k
    // ones followed by a zero, the value of Lblock is incremented by k."
    //
    // Once per code-block contribution and **not** once per codeword segment,
    // which is the half of B.10.7.2 easiest to get wrong: its own worked
    // example ends "Notice that the value of Lblock is incremented only at
    // the start of the sequence".
    while bits.bit()? == 1 {
        *lblock += 1;
        if *lblock > 32 {
            return Err(Refusal::Structure(
                "an Lblock past any legal segment length",
            ));
        }
    }

    // B.10.7.2: "Let T be the set of indices of terminated coding passes
    // included for the code-block in the packet as indicated in Tables D.8
    // and D.9. If the index final coding pass included in the packet is not a
    // member of T, then it is added to T. Let n1 < ... < nK be the indices in
    // T. K lengths are signalled consecutively with each length using the
    // mechanism described in B.10.7.1."
    let last = first.checked_add(passes).ok_or(Refusal::Structure(
        "more coding passes than a code-block has",
    ))?;
    let mut out = Vec::new();
    let mut start = first;
    for p in first..last {
        let terminated = schedule.terminates(p);
        // The two ways a segment closes, and they are kept apart: `p + 1 ==
        // last` is the "final coding pass included in the packet" rule, which
        // closes a *signalled length* without the coder having terminated.
        if !terminated && p + 1 != last {
            continue;
        }
        // (B-19): the width is `Lblock` plus the floor of the base-2 log of
        // the passes *in this segment*, which B.10.7.2 gives as "the number
        // of passes in the packet up through n1" for the first and "n2 - n1"
        // after it — the same quantity both times.
        let in_segment = p - start + 1;
        let width = *lblock + floor_log2(in_segment);
        out.push(SignalledLength {
            length: bits.bits(width)? as usize,
            passes: in_segment,
            terminated,
        });
        start = p + 1;
    }
    Ok(out)
}

/// B.10.6's variable-length code for the number of coding passes.
pub(crate) fn read_pass_count(bits: &mut PacketBits<'_>) -> Result<u32, Refusal> {
    if bits.bit()? == 0 {
        return Ok(1);
    }
    if bits.bit()? == 0 {
        return Ok(2);
    }
    let two = bits.bits(2)?;
    if two < 3 {
        return Ok(3 + two);
    }
    let five = bits.bits(5)?;
    if five < 31 {
        return Ok(6 + five);
    }
    Ok(37 + bits.bits(7)?)
}

/// `floor(log2(n))` for a non-zero `n`, which is the extra width B.10.7 adds
/// to `Lblock` for a code-block contributing several passes.
const fn floor_log2(n: u32) -> u32 {
    31 - n.leading_zeros()
}

// --- writing packets (B.9, B.10) ----------------------------------------

/// The packet writer: B.10's header and the body after it.
///
/// It is the reader above from the other side and not a second layout: what
/// precincts, bands and code-blocks there are is the caller's, from the same
/// geometry the reader walks. What holds it is the standard's own bits —
/// Figure B.12's tag tree, B.10.7.1's NOTE 1, Table B.5's two layers and
/// J.10's two headers (`super::tests::encode_tier2`).
pub(crate) mod encoder {
    use super::UNKNOWN;

    /// B.10.7.1: "The value of Lblock is initially set to three."
    const LBLOCK: u32 = 3;

    /// A packet header's bits, packed into bytes by B.10.1.
    #[derive(Clone, Default)]
    pub(crate) struct HeaderBits {
        out: Vec<u8>,
        /// The byte being filled, from its low end, and the bits in it.
        partial: u8,
        filled: u32,
    }

    impl HeaderBits {
        /// How many bits the byte being filled takes: seven after a 0xFF,
        /// whose follower's top bit is stuffed with a zero.
        fn capacity(&self) -> u32 {
            if self.out.last() == Some(&0xFF) {
                7
            } else {
                8
            }
        }

        pub(crate) fn bit(&mut self, bit: bool) {
            self.partial = (self.partial << 1) | u8::from(bit);
            self.filled += 1;
            if self.filled == self.capacity() {
                self.out.push(self.partial);
                self.partial = 0;
                self.filled = 0;
            }
        }

        /// The low `count` bits of `value`, the highest of them first.
        pub(crate) fn bits(&mut self, value: u32, count: u32) {
            for shift in (0..count).rev() {
                self.bit((value >> shift) & 1 == 1);
            }
        }

        /// Table B.4's codeword for `passes` coding passes, 1 to 164.
        pub(crate) fn pass_count(&mut self, passes: u32) {
            debug_assert!((1..=164).contains(&passes), "{passes} coding passes");
            match passes {
                0 | 1 => self.bits(0b0, 1),
                2 => self.bits(0b10, 2),
                3..=5 => self.bits(0b1100 | (passes - 3), 4),
                6..=36 => self.bits(0b1111 << 5 | (passes - 6), 9),
                _ => self.bits(0b1_1111_1111 << 7 | (passes - 37), 16),
            }
        }

        /// B.10.7.1's length of one codeword segment of `passes` coding
        /// passes: a one for each step `lblock` goes up by, a zero, and the
        /// length in (B-19)'s `Lblock + floor(log2(passes))` bits. `Lblock`
        /// goes up by the fewest steps that hold the length, as J.10's does.
        pub(crate) fn length(&mut self, lblock: &mut u32, passes: u32, length: usize) {
            let extra = passes.max(1).ilog2();
            let needed = usize::BITS - length.leading_zeros();
            while *lblock + extra < needed {
                self.bit(true);
                *lblock += 1;
            }
            self.bit(false);
            for shift in (0..*lblock + extra).rev() {
                self.bit(length.checked_shr(shift).unwrap_or(0) & 1 == 1);
            }
        }

        /// The header, its last byte filled up with zeros. A header cannot
        /// end on 0xFF, so one that would is followed by the byte its stuffed
        /// bit is in.
        pub(crate) fn finish(mut self) -> Vec<u8> {
            if self.filled > 0 {
                let missing = self.capacity() - self.filled;
                self.out.push(self.partial << missing);
            }
            if self.out.last() == Some(&0xFF) {
                self.out.push(0);
            }
            self.out
        }
    }

    /// B.10.2's tag tree being written.
    ///
    /// Each node is the least value under it, how far it has been counted up
    /// to, and whether that has been fixed; and all three outlive a packet,
    /// because a bit already sent is not sent again. A leaf nobody has given
    /// a value holds [`UNKNOWN`], past every threshold, which is how an
    /// inclusion tree says "not in this layer" of a code-block whose layer
    /// has not been decided yet.
    #[derive(Clone)]
    pub(crate) struct TagTreeWriter {
        nodes: Vec<Node>,
        /// `(width, offset)` a level, the leaves first.
        levels: Vec<(u32, usize)>,
    }

    #[derive(Clone, Copy)]
    struct Node {
        least: u32,
        counted: u32,
        fixed: bool,
    }

    impl TagTreeWriter {
        /// A tree over `w` by `h` leaves, none of them given a value.
        pub(crate) fn new(w: u32, h: u32) -> TagTreeWriter {
            let mut levels = Vec::new();
            let mut nodes = 0usize;
            let (mut across, mut down) = (w, h);
            while across > 0 && down > 0 {
                levels.push((across, nodes));
                nodes += across as usize * down as usize;
                if across == 1 && down == 1 {
                    break;
                }
                (across, down) = (across.div_ceil(2), down.div_ceil(2));
            }
            TagTreeWriter {
                nodes: vec![
                    Node {
                        least: UNKNOWN,
                        counted: 0,
                        fixed: false,
                    };
                    nodes
                ],
                levels,
            }
        }

        /// Leaf `(x, y)`'s value, and the minima above it.
        pub(crate) fn set(&mut self, x: u32, y: u32, value: u32) {
            for (level, &(across, offset)) in self.levels.iter().enumerate() {
                let at = offset + ((y >> level) * across + (x >> level)) as usize;
                self.nodes[at].least = self.nodes[at].least.min(value);
            }
        }

        /// The bits that settle whether leaf `(x, y)` is below `threshold`,
        /// from the root down, leaving out every one already sent.
        pub(crate) fn code(&mut self, bits: &mut HeaderBits, x: u32, y: u32, threshold: u32) {
            let mut low = 0;
            for (level, &(across, offset)) in self.levels.iter().enumerate().rev() {
                let at = offset + ((y >> level) * across + (x >> level)) as usize;
                let node = &mut self.nodes[at];
                node.counted = node.counted.max(low);
                while !node.fixed && node.counted < threshold {
                    node.fixed = node.counted == node.least;
                    bits.bit(node.fixed);
                    if !node.fixed {
                        node.counted += 1;
                    }
                }
                low = node.counted;
            }
        }
    }

    /// What one code-block puts into one packet: its next coding passes, and
    /// the bytes they are. No pass leaves it out.
    #[derive(Clone, Copy, Debug, Default)]
    pub(crate) struct Share<'a> {
        pub(crate) passes: u32,
        pub(crate) bytes: &'a [u8],
    }

    /// One sub-band of a precinct, as its packets have it so far.
    #[derive(Clone)]
    struct BandState {
        across: u32,
        inclusion: TagTreeWriter,
        zero_planes: TagTreeWriter,
        blocks: Vec<BlockState>,
    }

    #[derive(Clone, Copy)]
    struct BlockState {
        zero_planes: u32,
        /// Whether an earlier layer included it (B.10.4).
        included: bool,
        lblock: u32,
    }

    /// The packets of one precinct, a layer at a time from the first: the
    /// state B.10 keeps from one to the next, which is each band's two tag
    /// trees and each code-block's `Lblock` and whether it has been included.
    #[derive(Clone)]
    pub(crate) struct PacketWriter {
        bands: Vec<BandState>,
    }

    impl PacketWriter {
        /// A precinct whose sub-bands, in F.3.1's order, hold `grids` of
        /// code-blocks, so many across and so many down; `zero_planes` is
        /// every code-block's zero bit-planes (B.10.5), band after band and
        /// each band in raster order.
        ///
        /// A code-block that is never included still stands in its band's
        /// zero bit-plane tree, whose minima its value could only lower, so
        /// it is given the most there can be.
        pub(crate) fn new(grids: &[(u32, u32)], zero_planes: &[u32]) -> PacketWriter {
            let mut rest = zero_planes;
            let bands = grids
                .iter()
                .map(|&(across, down)| {
                    let (own, others) = rest.split_at((across * down) as usize);
                    rest = others;
                    let mut tree = TagTreeWriter::new(across, down);
                    for (i, &value) in (0u32..).zip(own) {
                        tree.set(i % across, i / across, value);
                    }
                    BandState {
                        across,
                        inclusion: TagTreeWriter::new(across, down),
                        zero_planes: tree,
                        blocks: own
                            .iter()
                            .map(|&zero_planes| BlockState {
                                zero_planes,
                                included: false,
                                lblock: LBLOCK,
                            })
                            .collect(),
                    }
                })
                .collect();
            PacketWriter { bands }
        }

        /// The precinct's packet of layer `layer`, appended to `out`: its
        /// header, then its body. `shares` is every code-block's, in the
        /// order [`PacketWriter::new`] took them.
        pub(crate) fn write(&mut self, layer: u16, shares: &[Share<'_>], out: &mut Vec<u8>) {
            out.append(&mut self.header(layer, shares));
            for share in shares.iter().filter(|share| share.passes > 0) {
                out.extend_from_slice(share.bytes);
            }
        }

        /// The header of the precinct's packet of layer `layer`.
        ///
        /// A packet nothing is in is the one bit of B.10.3, and leaves the
        /// trees where they were: what they would have said about this layer
        /// is said in the first packet that is not empty.
        pub(crate) fn header(&mut self, layer: u16, shares: &[Share<'_>]) -> Vec<u8> {
            let mut bits = HeaderBits::default();
            let any = shares.iter().any(|share| share.passes > 0);
            bits.bit(any);
            if any {
                let mut rest = shares;
                for band in &mut self.bands {
                    let (own, others) = rest.split_at(band.blocks.len());
                    band.header(&mut bits, u32::from(layer), own);
                    rest = others;
                }
            }
            bits.finish()
        }
    }

    impl BandState {
        /// B.10.8's order for the code-blocks of one sub-band, whose shares of
        /// layer `layer` are `shares`.
        fn header(&mut self, bits: &mut HeaderBits, layer: u32, shares: &[Share<'_>]) {
            let place = |i: u32| (i % self.across, i / self.across);
            // The band's first inclusions before any is coded: a node above
            // two code-blocks holds the lesser of their layers, whichever of
            // the two comes first.
            for ((i, block), share) in (0u32..).zip(&self.blocks).zip(shares) {
                if share.passes > 0 && !block.included {
                    let (x, y) = place(i);
                    self.inclusion.set(x, y, layer);
                }
            }
            for ((i, block), share) in (0u32..).zip(&mut self.blocks).zip(shares) {
                let (x, y) = place(i);
                if block.included {
                    bits.bit(share.passes > 0);
                } else {
                    // B.10.4: only as much of the tree as says whether it is
                    // in this layer.
                    self.inclusion.code(bits, x, y, layer + 1);
                }
                if share.passes == 0 {
                    continue;
                }
                if !block.included {
                    // B.10.5: down to the value itself.
                    self.zero_planes.code(bits, x, y, block.zero_planes + 1);
                    block.included = true;
                }
                bits.pass_count(share.passes);
                bits.length(&mut block.lblock, share.passes, share.bytes.len());
            }
        }
    }
}
