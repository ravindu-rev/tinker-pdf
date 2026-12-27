//! Gouraud-shaded triangle meshes, rasterized into one buffer.
//!
//! `07-rasterizer.md`'s non-goals name this as the seam: shadings are
//! decomposed by phase 08 into filled geometry, "if that proves to band, a
//! vertex-interpolated triangle primitive is added *here* but scheduled
//! *there*". It banded, and worse — this is that primitive.
//!
//! # Why one buffer rather than one fill per triangle
//!
//! A mesh is thousands of adjacent triangles. Filling each one through the
//! ordinary path — an anti-aliased coverage mask, composited — anti-aliases
//! **every shared edge against whatever is underneath**, so two triangles
//! meeting along an edge each contribute about half coverage there and the
//! result is about three quarters rather than whole. Repeated over a mesh that
//! is a visible lattice of pale seams, and it reads as a rendering bug in the
//! blend rather than as one in the shading, which is very hard to attribute.
//!
//! So the whole mesh is rasterized once, into two things:
//!
//! - **coverage**, from a single [`fill`](crate::fill::fill) over one path holding every
//!   triangle, under the non-zero rule. The fill accumulates *signed* area, so
//!   two triangles meeting along an edge contribute half a pixel each and the
//!   pixel comes out whole. That is what removes the seam. [`draw_mesh`] also
//!   normalizes each triangle's winding, which is a narrower guarantee than it
//!   looks: a shared edge is safe either way, because the two crossings land
//!   on the same `x` and cancel out of the sweep, but an *overlap* between
//!   triangles wound opposite ways sums to a winding of zero and punches a
//!   hole the shape of the smaller one;
//! - **colour**, from a scanline walk per triangle that interpolates the
//!   vertex values barycentrically and asks the caller what colour they are.
//!   Overlapping writes along a shared edge are harmless because the two
//!   triangles agree there: linear interpolation along an edge depends only on
//!   its two endpoints, which both triangles share.
//!
//! A mesh is drawn in light ([`draw_mesh_over`], a [`Color`] a pixel) or in
//! tints ([`draw_mesh_tints_over`], any number of bytes a pixel, a plate's
//! tint each): one silhouette, one walk and one fringe spread serve both, so
//! the two paint the same pixels from the same interpolated inputs.
//!
//! # Ruling 8
//!
//! No PDF vocabulary crosses this boundary. The mesh arrives as positions,
//! opaque colour *inputs* and triangle indices, and the conversion from an
//! interpolated input vector to a device colour is a `&dyn Fn` the caller
//! supplies — the same shape `ImageDraw::stop` has used since gap 12. That is
//! also what keeps colour interpolation in the shading's own space: this crate
//! interpolates numbers it cannot interpret and converts nothing.

use crate::canvas::Color;
use crate::fill::{fill_hard_with, fill_with, FillScratch, HardEdge, Mask};
use crate::geom::{FillRule, Path};

/// The most work one mesh may cost, summed over its triangles.
///
/// Both passes are charged to it, because they run away for different reasons
/// and a budget that only counted one of them would be no budget at all:
///
/// - the colour pass is charged a triangle's clamped bounding box, the most
///   it can visit, so a mesh of large overlapping triangles costs the page
///   many times over;
/// - the coverage pass costs each triangle's three edges once per
///   sub-scanline it crosses, so a mesh of tall thin slivers costs almost
///   nothing in bounding boxes and a great deal in crossings. That is the
///   [`SLIVER_COST`] term, and without it a million degenerate triangles
///   stacked on ten pixels would pass a bounding-box budget untouched.
///
/// Counted in units of the space the mesh is drawn from — rows and columns
/// divided by [`MeshDraw::scale`], pixels at 72 dpi — and not in device
/// pixels, because the pixels a mesh covers grow with the render's scale
/// while the mesh stays the same mesh: counted in pixels, a page drew its
/// mesh at 300 dpi and left it out at 600, so whether a document showed it
/// was decided by the resolution it was asked for.
///
/// Sixty-seven million is well above a full-page mesh, which is about 1.2
/// million at 72 dpi. Past it the mesh paints nothing and the caller reports
/// it, which is the answer `fill_with_tiles` already gives for a lattice that
/// will not fit: half a mesh reads as an artefact where nothing reads as the
/// gap it is.
pub const MAX_MESH_WORK: u64 = 1 << 26;

/// What one row of a triangle costs the coverage sweep: three edges, at the
/// fill's sixteen sub-scanlines per row.
const SLIVER_COST: u64 = 48;

/// How far the colour buffer is spread into pixels the coverage mask reaches
/// and no triangle's interior does.
///
/// The silhouette is anti-aliased, so a pixel just outside the last one whose
/// *centre* is inside a triangle still has partial coverage and would have no
/// colour to composite. Anti-aliasing cannot reach further than one pixel from
/// an edge, so two rounds of four-neighbour spread cover it; each round works
/// from a snapshot of the last, so the result does not depend on which way the
/// scan runs.
const FRINGE_ROUNDS: usize = 2;

/// A mesh of Gouraud-shaded triangles, in device pixels.
pub struct MeshDraw<'a> {
    /// Vertex positions.
    pub positions: &'a [(f64, f64)],
    /// Colour inputs, [`MeshDraw::components`] per vertex, parallel to
    /// `positions`.
    pub values: &'a [f64],
    /// How many numbers one vertex's colour input is.
    pub components: usize,
    /// Triangles, as indices into `positions`.
    pub triangles: &'a [[u32; 3]],
    /// What one interpolated input vector paints.
    ///
    /// Called per pixel, after interpolation — never before it. Converting at
    /// the vertices and interpolating the results is a different picture
    /// wherever the conversion is not linear, which is every colour space and
    /// every function worth having.
    pub color: &'a dyn Fn(&[f64]) -> Color,
    /// Asked at each triangle and every sixteenth of its rows, which is the
    /// same scanline-band granularity [`fill`](crate::fill::fill) promises.
    pub stop: Option<&'a dyn Fn() -> bool>,
    /// Device pixels to one unit of the space the mesh is drawn from, along
    /// each axis: the render's scale. [`MAX_MESH_WORK`] is counted in that
    /// space, so the same mesh is drawn or refused alike at every scale.
    pub scale: f64,
    /// The most work it is drawn for, in [`MAX_MESH_WORK`]'s units, which is what it is
    /// where nobody set another: past it nothing is drawn.
    pub most: u64,
    /// The bits of coverage the silhouette keeps
    /// (`docs/design/anti-aliasing.md`), as an image's edge keeps
    /// [`crate::ImageDraw::edge_bits`]: 8 anti-aliased, 1 to 7 quantised
    /// ([`Mask::quantise`]), 0 whole or empty by
    /// [`MeshDraw::edge_rule`]. The colours are spread over the silhouette
    /// before it is quantised, so the pixels they reach are the ones they
    /// reach anti-aliased.
    pub edge_bits: u8,
    /// The rule the silhouette is drawn by at 0 bits: [`HardEdge::Half`]
    /// hardens its coverage; [`HardEdge::Centre`] paints the pixels whose
    /// centres the triangles hold and [`HardEdge::AnyPart`] every pixel they
    /// meet, the filler's own rules ([`crate::fill_hard_with`]). Read at 0
    /// bits only.
    pub edge_rule: HardEdge,
}

/// One mesh, rasterized.
pub struct MeshBuffer {
    /// The anti-aliased union of every triangle.
    pub coverage: Mask,
    /// `[r, g, b, painted]` per pixel of `coverage`'s rectangle, row-major.
    ///
    /// `painted` is 0 where no triangle reached the pixel, which is not the
    /// same question as whether it has coverage: a pixel on the silhouette can
    /// have coverage and no colour, which is what the fringe spread is for,
    /// and a pixel can have colour and no coverage, which composites nothing.
    pub color: Vec<[u8; 4]>,
    /// The same pixels' light at sixteen bits, red, green and blue, each
    /// channel's top byte [`Self::color`]'s, where the mesh was drawn at that
    /// width ([`draw_mesh_over_wide`]); `None` otherwise
    /// (`docs/design/sixteen-bit.md`, "Meshes and shadings").
    pub wide: Option<Vec<[u16; 3]>>,
}

impl MeshBuffer {
    /// The colour at a device pixel at sixteen bits beside its bytes: the
    /// 16-bit plane's light where the mesh was drawn at that width, and the
    /// bytes widened where it was not; `None` where nothing was painted.
    #[must_use]
    pub fn at16(&self, x: i32, y: i32) -> Option<(Color, [u32; 3])> {
        let color = self.at(x, y)?;
        let widened = [color.r, color.g, color.b].map(|c| 257 * u32::from(c));
        let Some(wide) = &self.wide else {
            return Some((color, widened));
        };
        let column = (x - self.coverage.x0) as usize;
        let row = (y - self.coverage.y0) as usize;
        let index = row * (self.coverage.width as usize) + column;
        Some((
            color,
            wide.get(index)
                .map_or(widened, |light| light.map(u32::from)),
        ))
    }

    /// The colour at a device pixel, or `None` where nothing was painted.
    #[must_use]
    pub fn at(&self, x: i32, y: i32) -> Option<Color> {
        let (Some(column), Some(row)) = (
            x.checked_sub(self.coverage.x0),
            y.checked_sub(self.coverage.y0),
        ) else {
            return None;
        };
        if column < 0
            || row < 0
            || column as u32 >= self.coverage.width
            || row as u32 >= self.coverage.height
        {
            return None;
        }
        let index = (row as usize) * (self.coverage.width as usize) + column as usize;
        let pixel = self.color.get(index)?;
        (pixel[3] != 0).then_some(Color {
            r: pixel[0],
            g: pixel[1],
            b: pixel[2],
            a: 0xFF,
        })
    }
}

/// What a mesh drawn in tints paints ([`draw_mesh_tints_over`]): beside a
/// [`MeshDraw`]'s geometry and inputs, `channels` tints a pixel in place of
/// its light — a tint for each plate of a press, which this crate knows as
/// numbers by index and never as colorants (ruling 8).
pub struct MeshTints<'a> {
    /// How many tints one pixel holds.
    pub channels: usize,
    /// What one interpolated input vector paints: its tints, written into
    /// the `channels` bytes handed, every one of them.
    ///
    /// Called per pixel, after interpolation, exactly where
    /// [`MeshDraw::color`] is called for light — never before it.
    pub tints: &'a dyn Fn(&[f64], &mut [u8]),
}

/// One mesh rasterized in tints ([`draw_mesh_tints_over`]): a
/// [`MeshBuffer`] with each pixel's tints in place of its light.
pub struct MeshTintBuffer {
    /// The anti-aliased union of every triangle, as a light draw's.
    pub coverage: Mask,
    /// How many tints a pixel holds.
    pub channels: usize,
    /// `channels` tints and a `painted` byte per pixel of `coverage`'s
    /// rectangle, row-major: [`MeshBuffer::color`]'s layout with the tints
    /// in place of `r, g, b`, `painted` 0 where no triangle reached the pixel.
    pub tints: Vec<u8>,
}

impl MeshTintBuffer {
    /// The tints at a device pixel, or `None` where nothing was painted.
    #[must_use]
    pub fn at(&self, x: i32, y: i32) -> Option<&[u8]> {
        let (Some(column), Some(row)) = (
            x.checked_sub(self.coverage.x0),
            y.checked_sub(self.coverage.y0),
        ) else {
            return None;
        };
        if column < 0
            || row < 0
            || column as u32 >= self.coverage.width
            || row as u32 >= self.coverage.height
        {
            return None;
        }
        let stride = self.channels + 1;
        let index = (row as usize) * (self.coverage.width as usize) + column as usize;
        let pixel = self.tints.get(index * stride..(index + 1) * stride)?;
        let (painted, tints) = pixel.split_last()?;
        (*painted != 0).then_some(tints)
    }
}

/// Rasterizes a whole mesh into one buffer over the given region.
///
/// `None` refuses a mesh that would cost more than [`MAX_MESH_WORK`]. The
/// region is the caller's: a mesh is bounded by the clip in force exactly as
/// every other paint is, and clamping the triangles to it before the budget is
/// measured is what makes a mesh far off the page cost nothing. The mesh's
/// coverage is filled in `scratch` ([`fill_with`]).
#[must_use]
pub fn draw_mesh(
    draw: &MeshDraw<'_>,
    x0: i32,
    y0: i32,
    width: u32,
    height: u32,
    scratch: &mut FillScratch,
) -> Option<MeshBuffer> {
    let region = (x0, y0, width, height);
    draw_mesh_over(draw, region, region, scratch)
}

/// [`draw_mesh`] for a canvas that is a part of the picture the mesh is in.
///
/// `whole` is the region a render of the **whole** picture draws the mesh
/// over, and `wanted` is the part of it this caller will composite, both as
/// `(x0, y0, width, height)` in device pixels. The two are what make a tile's
/// mesh the page's mesh (ruling 5):
///
/// - **the budget is measured over `whole`**, so a tile refuses exactly the
///   meshes the page refuses, rather than accepting one whose part in the tile
///   happens to be cheap;
/// - **the mesh is drawn over `wanted` widened by the fringe's reach** and kept
///   inside `whole`, because the spread that colours an anti-aliased edge
///   reads [`FRINGE_ROUNDS`] pixels of neighbours. Drawn over `wanted` alone,
///   a silhouette pixel on the tile's edge had fewer neighbours than the same
///   pixel on the page and took its colour from a different one — measured
///   on `render_regions.rs`'s mesh fixture, 10 levels at 1x and 30 at 4x.
///
/// The buffer comes back over the widened region; the caller composites the
/// part it wants. With `wanted` equal to `whole` this is [`draw_mesh`].
#[must_use]
pub fn draw_mesh_over(
    draw: &MeshDraw<'_>,
    wanted: (i32, i32, u32, u32),
    whole: (i32, i32, u32, u32),
    scratch: &mut FillScratch,
) -> Option<MeshBuffer> {
    Some(match silhouette(draw, wanted, whole, scratch)? {
        Silhouette::Empty { coverage, pixels } => MeshBuffer {
            coverage,
            color: vec![[0; 4]; pixels],
            wide: None,
        },
        Silhouette::Drawn {
            mut coverage,
            region,
            width,
            height,
            pixels,
        } => {
            let mut color = vec![[0u8; 4]; pixels];
            paint_triangles(draw, &region, width, &mut color);
            spread_fringe(&coverage, width, height, color.as_flattened_mut(), 4);
            // After the spread, so that the colours reach every pixel the
            // coverage reaches before it is quantised: what hardening the
            // buffer after the draw reaches.
            coverage.quantise(draw.edge_bits);
            MeshBuffer {
                coverage,
                color,
                wide: None,
            }
        }
    })
}

/// [`draw_mesh_over`] in tints: the same budget, region and silhouette, the
/// same colour pass interpolating `draw`'s inputs at each pixel and the same
/// fringe spread, each pixel painted `tints.channels` tints by `tints.tints`
/// where [`draw_mesh_over`] asks `draw.color` for its light — which a draw in
/// tints never calls. So the pixels a light draw of the same mesh paints, the
/// inputs it interpolates there and the coverage it composites through are
/// this draw's too, whatever the number of channels: a mesh's colour on the
/// plates of a press, one tint a plate.
#[must_use]
pub fn draw_mesh_tints_over(
    draw: &MeshDraw<'_>,
    tints: &MeshTints<'_>,
    wanted: (i32, i32, u32, u32),
    whole: (i32, i32, u32, u32),
    scratch: &mut FillScratch,
) -> Option<MeshTintBuffer> {
    let stride = tints.channels.checked_add(1)?;
    Some(match silhouette(draw, wanted, whole, scratch)? {
        Silhouette::Empty { coverage, pixels } => MeshTintBuffer {
            coverage,
            channels: tints.channels,
            tints: vec![0; pixels.checked_mul(stride)?],
        },
        Silhouette::Drawn {
            mut coverage,
            region,
            width,
            height,
            pixels,
        } => {
            let mut bytes = vec![0u8; pixels.checked_mul(stride)?];
            let mut sink = TintPixels {
                bytes: &mut bytes,
                channels: tints.channels,
                paint: tints.tints,
                colour: vec![0; tints.channels],
            };
            paint_into(draw, &region, width, &mut sink);
            spread_fringe(&coverage, width, height, &mut bytes, stride);
            coverage.quantise(draw.edge_bits);
            MeshTintBuffer {
                coverage,
                channels: tints.channels,
                tints: bytes,
            }
        }
    })
}

/// [`draw_mesh_over`] at sixteen bits beside its bytes
/// (`docs/design/sixteen-bit.md`, "Meshes and shadings"): the same
/// silhouette, budget and colour pass, each pixel's interpolated inputs
/// painted by `draw.color` into [`MeshBuffer::color`] as `draw_mesh_over`
/// paints them, and by `light16` at sixteen bits into [`MeshBuffer::wide`],
/// each channel held to the byte beside it; the fringe spread moves both
/// planes together, so the 16-bit plane's top bytes are the colour plane.
#[must_use]
pub fn draw_mesh_over_wide(
    draw: &MeshDraw<'_>,
    light16: &dyn Fn(&[f64]) -> [u16; 3],
    wanted: (i32, i32, u32, u32),
    whole: (i32, i32, u32, u32),
    scratch: &mut FillScratch,
) -> Option<MeshBuffer> {
    // Each pixel nine bytes and its `painted` byte: the colour's three, then
    // the 16-bit light big-endian, so one spread moves both.
    const STRIDE: usize = 10;
    let paint = |mixed: &[f64], out: &mut [u8]| {
        let color = (draw.color)(mixed);
        let light = light16(mixed);
        let bytes = [color.r, color.g, color.b];
        let mut at = 3;
        if let Some(head) = out.get_mut(..3) {
            head.copy_from_slice(&bytes);
        }
        for (wide, byte) in light.iter().zip(bytes) {
            let low = 256 * u32::from(byte);
            let value = u32::from(*wide).clamp(low, low + 255) as u16;
            if let Some(pair) = out.get_mut(at..at + 2) {
                pair.copy_from_slice(&value.to_be_bytes());
            }
            at += 2;
        }
    };
    Some(match silhouette(draw, wanted, whole, scratch)? {
        Silhouette::Empty { coverage, pixels } => MeshBuffer {
            coverage,
            color: vec![[0; 4]; pixels],
            wide: Some(vec![[0; 3]; pixels]),
        },
        Silhouette::Drawn {
            mut coverage,
            region,
            width,
            height,
            pixels,
        } => {
            let mut bytes = vec![0u8; pixels.checked_mul(STRIDE)?];
            let mut sink = TintPixels {
                bytes: &mut bytes,
                channels: STRIDE - 1,
                paint: &paint,
                colour: vec![0; STRIDE - 1],
            };
            paint_into(draw, &region, width, &mut sink);
            spread_fringe(&coverage, width, height, &mut bytes, STRIDE);
            coverage.quantise(draw.edge_bits);
            let mut color = Vec::with_capacity(pixels);
            let mut wide = Vec::with_capacity(pixels);
            for pixel in bytes.chunks_exact(STRIDE) {
                let painted = if pixel[9] != 0 { 0xFF } else { 0 };
                color.push([pixel[0], pixel[1], pixel[2], painted]);
                let sample = |at: usize| u16::from_be_bytes([pixel[at], pixel[at + 1]]);
                wide.push([sample(3), sample(5), sample(7)]);
            }
            MeshBuffer {
                coverage,
                color,
                wide: Some(wide),
            }
        }
    })
}

/// A mesh's silhouette over the region its colour pass paints, before that
/// pass: what [`draw_mesh_over`] and [`draw_mesh_tints_over`] share.
enum Silhouette {
    /// Nothing to paint: an empty mask over the region, of `pixels` pixels.
    Empty { coverage: Mask, pixels: usize },
    /// The mesh's coverage, not yet quantised, over `region`, `width` by
    /// `height` pixels, `pixels` of them.
    Drawn {
        coverage: Mask,
        region: Region,
        width: u32,
        height: u32,
        pixels: usize,
    },
}

/// The budget, the region and the one fill of [`draw_mesh_over`], or `None`
/// past [`MAX_MESH_WORK`] or a region of more pixels than an address holds.
fn silhouette(
    draw: &MeshDraw<'_>,
    wanted: (i32, i32, u32, u32),
    whole: (i32, i32, u32, u32),
    scratch: &mut FillScratch,
) -> Option<Silhouette> {
    let empty = |(x0, y0, width, height): (i32, i32, u32, u32)| {
        let pixels = (width as usize).checked_mul(height as usize)?;
        Some(Silhouette::Empty {
            coverage: Mask::empty(x0, y0, width, height),
            pixels,
        })
    };
    if whole.2 == 0 || whole.3 == 0 || draw.components == 0 {
        return empty(whole);
    }
    let whole = Region::of(whole);

    // The budget first, over the whole mesh, before a pixel is touched: a
    // refusal must not depend on how far the render got — nor on how much of
    // the picture this caller asked for, nor on the scale it asked for it at.
    let scale = if draw.scale.is_finite() && draw.scale > 0.0 {
        draw.scale
    } else {
        1.0
    };
    let mut work = 0.0f64;
    for triangle in draw.triangles {
        let Some(corners) = corners(draw, triangle) else {
            continue;
        };
        let Some(box_) = clamped_box(&corners, &whole) else {
            continue;
        };
        let rows = (box_.y1 - box_.y0) as f64 / scale;
        let columns = (box_.x1 - box_.x0) as f64 / scale;
        work += rows * columns + rows * SLIVER_COST as f64;
        if work > draw.most as f64 {
            return None;
        }
    }

    // `wanted`, widened by the fringe's reach and kept inside `whole`.
    let reach = FRINGE_ROUNDS as i64;
    let wanted = Region::of(wanted);
    let left = (i64::from(wanted.x0) - reach).max(i64::from(whole.x0));
    let top = (i64::from(wanted.y0) - reach).max(i64::from(whole.y0));
    let right = (wanted.x1 + reach).min(whole.x1).max(left);
    let bottom = (wanted.y1 + reach).min(whole.y1).max(top);
    // Both corners are inside `whole`, whose corner is an `i32` and whose
    // extent is a `u32`, so these conversions are exact.
    let (x0, y0) = (left as i32, top as i32);
    let (width, height) = ((right - left) as u32, (bottom - top) as u32);

    let pixels = (width as usize).checked_mul(height as usize)?;
    if pixels == 0 {
        return empty((x0, y0, width, height));
    }

    let region = Region {
        x0,
        y0,
        x1: right,
        y1: bottom,
    };

    // One path, one fill, one mask.
    let mut path = Path::new();
    for triangle in draw.triangles {
        let Some(corners) = corners(draw, triangle) else {
            continue;
        };
        let area = signed_area(&corners);
        if !area.is_finite() || area == 0.0 {
            continue; // A degenerate triangle covers no pixel and no span.
        }
        // Wound the same way as every other, so the non-zero accumulation adds
        // at a shared edge instead of cancelling.
        let order = if area > 0.0 { [0, 1, 2] } else { [0, 2, 1] };
        path.move_to(corners[order[0]].0, corners[order[0]].1);
        path.line_to(corners[order[1]].0, corners[order[1]].1);
        path.line_to(corners[order[2]].0, corners[order[2]].1);
        path.close();
    }
    // A mesh path holds nothing but straight lines, so the flattening
    // tolerance is never consulted; it is passed because `fill` takes one.
    // A rule that reads the shape is the filler's to apply; every other
    // level is the coverage's, applied below.
    let ruled = draw.edge_bits == 0 && draw.edge_rule != HardEdge::Half;
    let coverage = if ruled {
        fill_hard_with(
            scratch,
            &path,
            FillRule::NonZero,
            x0,
            y0,
            width,
            height,
            1.0,
            draw.stop,
            draw.edge_rule,
        )
    } else {
        fill_with(
            scratch,
            &path,
            FillRule::NonZero,
            x0,
            y0,
            width,
            height,
            1.0,
            draw.stop,
        )
    };
    Some(Silhouette::Drawn {
        coverage,
        region,
        width,
        height,
        pixels,
    })
}

/// The region a mesh is being drawn into, in device pixels.
struct Region {
    x0: i32,
    y0: i32,
    x1: i64,
    y1: i64,
}

impl Region {
    /// A rectangle given as `(x0, y0, width, height)`.
    fn of(rect: (i32, i32, u32, u32)) -> Region {
        let (x0, y0, width, height) = rect;
        Region {
            x0,
            y0,
            x1: i64::from(x0) + i64::from(width),
            y1: i64::from(y0) + i64::from(height),
        }
    }
}

/// A triangle's clamped pixel bounds, half-open.
struct Bounds {
    x0: i64,
    y0: i64,
    x1: i64,
    y1: i64,
}

/// One triangle's three vertex positions.
fn corners(draw: &MeshDraw<'_>, triangle: &[u32; 3]) -> Option<[(f64, f64); 3]> {
    let mut out = [(0.0, 0.0); 3];
    for (slot, index) in out.iter_mut().zip(triangle.iter()) {
        let point = draw.positions.get(*index as usize)?;
        if !point.0.is_finite() || !point.1.is_finite() {
            return None;
        }
        *slot = *point;
    }
    Some(out)
}

/// Twice the signed area, which is also the barycentric denominator.
fn signed_area(corners: &[(f64, f64); 3]) -> f64 {
    let [a, b, c] = *corners;
    (b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1)
}

/// The pixels a triangle can reach inside the region, or `None` for none.
fn clamped_box(corners: &[(f64, f64); 3], region: &Region) -> Option<Bounds> {
    let min = |f: fn(&(f64, f64)) -> f64| corners.iter().map(f).fold(f64::INFINITY, f64::min);
    let max = |f: fn(&(f64, f64)) -> f64| corners.iter().map(f).fold(f64::NEG_INFINITY, f64::max);
    // `floor` and `ceil` are correctly rounded, so this bound is the same on
    // every target (ruling 4's amendment names both as permitted).
    let low = |v: f64| v.floor().clamp(-1.0e18, 1.0e18) as i64;
    let high = |v: f64| v.ceil().clamp(-1.0e18, 1.0e18) as i64 + 1;

    let x0 = low(min(|p| p.0)).max(i64::from(region.x0));
    let y0 = low(min(|p| p.1)).max(i64::from(region.y0));
    let x1 = high(max(|p| p.0)).min(region.x1);
    let y1 = high(max(|p| p.1)).min(region.y1);
    (x1 > x0 && y1 > y0).then_some(Bounds { x0, y0, x1, y1 })
}

/// How far from the origin a triangle's coordinates may lie, in pixels, for
/// its rows to be walked by their spans ([`Spans`]).
const SPAN_REACH: f64 = 65_536.0;

/// How near a row's centre may come to a vertex, in pixels, and still be
/// walked by its span ([`Spans`]).
const SPAN_CLEARANCE: f64 = 1.0 / 1024.0;

/// How narrow a triangle may be, as twice its area over its height, and still
/// have its rows walked by their spans ([`Spans`]).
const SPAN_WIDTH: f64 = 0.25;

/// One edge of a triangle, for its crossings of a row.
#[derive(Clone, Copy)]
struct Crossing {
    /// An end of the edge.
    from: (f64, f64),
    /// The edge's extent down the page: it crosses a row whose centre lies
    /// strictly between the two.
    top: f64,
    bottom: f64,
    /// Its run over its rise, `dx / dy`, where it rises at all.
    slope: f64,
}

/// The columns of a triangle's rows that can hold a pixel its inside test
/// accepts.
///
/// In real arithmetic a row meets a triangle between two crossings of its
/// edges, and every pixel centre the triangle holds lies between them. The
/// inside test is rounded, so a centre within rounding of an edge may come out
/// on either side of it; the columns walked are the crossings widened by a
/// pixel each side, which holds every such centre wherever rounding moves the
/// test's answer, and the crossings themselves, by less than a pixel along the
/// row. That is so for a triangle whose coordinates lie within [`SPAN_REACH`]
/// of the origin and which is at least [`SPAN_WIDTH`] of a pixel wide, on a row
/// at least [`SPAN_CLEARANCE`] from every vertex. There an edge the row crosses
/// rises at least twice that clearance, a row the triangle misses passes at
/// least that far from it, and the test's rounding on coordinates that size,
/// under 10^-4 of a square pixel, moves its answer by well under a tenth of a
/// pixel along the row and cannot accept a centre on a row it misses.
/// Anywhere else — a row through a vertex, a sliver, a vertex far off the
/// page — the row is walked across the whole clamped box, so the pixels
/// painted are the box walk's in every case
/// (`a_span_walk_paints_what_the_box_walk_paints`).
struct Spans {
    edges: [Crossing; 3],
    /// The vertices' rows.
    rows: [f64; 3],
    /// Whether the triangle is one whose rows the crossings bound.
    bounded: bool,
}

impl Spans {
    fn new(corners: &[(f64, f64); 3], area: f64) -> Spans {
        let [a, b, c] = *corners;
        let edge = |from: (f64, f64), to: (f64, f64)| Crossing {
            from,
            top: from.1.min(to.1),
            bottom: from.1.max(to.1),
            slope: (to.0 - from.0) / (to.1 - from.1),
        };
        let near = corners
            .iter()
            .all(|&(x, y)| x.abs() <= SPAN_REACH && y.abs() <= SPAN_REACH);
        let height = a.1.max(b.1).max(c.1) - a.1.min(b.1).min(c.1);
        Spans {
            edges: [edge(a, b), edge(b, c), edge(c, a)],
            rows: [a.1, b.1, c.1],
            bounded: near && area.abs() >= height * SPAN_WIDTH,
        }
    }

    /// The columns of the row whose centre is `y` that can hold a pixel the
    /// inside test accepts, half-open and not yet clamped to the region:
    /// `None` where the row is walked across the whole clamped box.
    fn columns(&self, y: f64) -> Option<(i64, i64)> {
        if !self.bounded || self.rows.iter().any(|row| (y - row).abs() < SPAN_CLEARANCE) {
            return None;
        }
        let mut low = f64::INFINITY;
        let mut high = f64::NEG_INFINITY;
        for edge in &self.edges {
            // Strictly between, since the row clears both ends: an edge along
            // the row has its ends on it and has already sent the row whole.
            if y <= edge.top || y >= edge.bottom {
                continue;
            }
            let x = edge.from.0 + (y - edge.from.1) * edge.slope;
            low = low.min(x);
            high = high.max(x);
        }
        if low > high {
            return Some((0, 0)); // The row misses the triangle.
        }
        // The columns whose centres lie between the crossings, and a column
        // more each side. Both crossings lie within the triangle's own
        // coordinates, so the conversions are exact.
        let from = (low - 0.5).ceil() as i64 - 1;
        let to = (high - 0.5).floor() as i64 + 2;
        Some((from, to))
    }
}

/// The page-frame columns at which a span's stepped weights are taken afresh
/// from the edge functions: every multiple of this, whatever part of the page
/// is being drawn, so a tile steps as the page does (ruling 5).
const RESTART_COLUMNS: i64 = 64;

/// What up to [`RESTART_COLUMNS`] steps can leave in a stepped weight, as a
/// fraction of the magnitudes it was stepped from: 2^-44, more than 64
/// roundings of four units in the last place each.
const STEP_ERROR: f64 = 1.0 / 17_592_186_044_416.0;

/// How many times its error bound a stepped weight must lie from zero for its
/// sign to decide the inside test; nearer, the pixel takes the test itself.
const MARGIN: f64 = 4.0;

/// The column a page-frame column's steps start from: the last multiple of
/// [`RESTART_COLUMNS`] at or before it.
fn restart_of(px: i64) -> i64 {
    px - px.rem_euclid(RESTART_COLUMNS)
}

/// A triangle's barycentric weights and interpolated inputs as planes over
/// its rows, stepped along a span (8.7.4.5.5's linear interpolation).
///
/// One division by the area for the triangle, taken at its first span. Then
/// each weight is its edge function times the reciprocal at a restart column
/// and steps by its constant increment a column, and each input is
/// `v2 + w0·(v0 − v2) + w1·(v1 − v2)`, stepped by its own increment, so three
/// corners of one value interpolate to that value exactly. A pixel costs
/// additions where the inside test costs two edge functions and two divisions.
///
/// The inside test is the walk's own: a pixel whose stepped weights are all
/// clear of zero by [`MARGIN`] times their error bound is inside, one with a
/// weight as far below zero is outside, and any other — a centre on an edge,
/// within rounding — takes the test itself, so the pixels painted are the
/// ones the test paints. A stepped pixel's colour comes from weights a few
/// parts in 10^14 from the test's, and so lands within a level of 255 of its
/// colour (ruling 22).
struct Plane {
    inverse_area: f64,
    /// Each weight's increase a column.
    dw0: f64,
    dw1: f64,
}

/// The weights and inputs at one column of a span, and their error bounds.
struct Stepped {
    column: i64,
    w0: f64,
    w1: f64,
    /// The bounds the block's weights carry, against the test's and against
    /// the true weights alike.
    e0: f64,
    e1: f64,
    e2: f64,
}

impl Plane {
    fn new(corners: &[(f64, f64); 3], area: f64) -> Plane {
        let [a, b, c] = *corners;
        count::divided();
        let inverse_area = 1.0 / area;
        Plane {
            inverse_area,
            dw0: (b.1 - c.1) * inverse_area,
            dw1: (c.1 - a.1) * inverse_area,
        }
    }

    /// The weights afresh at restart column `restart` of the row at `y`, and
    /// the bounds every column of its block carries.
    fn restart(&self, corners: &[(f64, f64); 3], y: f64, restart: i64) -> Stepped {
        let [a, b, c] = *corners;
        let x = restart as f64 + 0.5;
        // The inside test's edge functions, in its own order.
        let e0 = (b.0 - x) * (c.1 - y) - (c.0 - x) * (b.1 - y);
        let e1 = (c.0 - x) * (a.1 - y) - (a.0 - x) * (c.1 - y);
        let (w0, w1) = (e0 * self.inverse_area, e1 * self.inverse_area);
        // The magnitudes the edge functions are taken from anywhere in the
        // block, the test's at each pixel among them.
        let span = RESTART_COLUMNS as f64;
        let t0 =
            ((b.0 - x).abs() + span) * (c.1 - y).abs() + ((c.0 - x).abs() + span) * (b.1 - y).abs();
        let t1 =
            ((c.0 - x).abs() + span) * (a.1 - y).abs() + ((a.0 - x).abs() + span) * (c.1 - y).abs();
        let t2 =
            ((a.0 - x).abs() + span) * (b.1 - y).abs() + ((b.0 - x).abs() + span) * (a.1 - y).abs();
        let reciprocal = self.inverse_area.abs();
        let e0 = STEP_ERROR * (t0 * reciprocal + w0.abs() + span * self.dw0.abs());
        let e1 = STEP_ERROR * (t1 * reciprocal + w1.abs() + span * self.dw1.abs());
        // The third is stepped as what the others leave, and tested by its own.
        let left = 1.0 + w0.abs() + w1.abs() + span * (self.dw0.abs() + self.dw1.abs());
        let e2 = e0 + e1 + STEP_ERROR * (t2 * reciprocal + left);
        Stepped {
            column: restart,
            w0,
            w1,
            e0,
            e1,
            e2,
        }
    }
}

/// Where the colour pass puts what a pixel's interpolated inputs paint: a
/// light buffer's `[r, g, b, painted]` ([`LightPixels`]), or a tint buffer's
/// tints and `painted` byte ([`TintPixels`]).
trait Pixels {
    /// Paints pixel `(px, py)` of `region`, `width` pixels a row, with what
    /// the interpolated inputs `mixed` paint, marking it painted.
    fn put(&mut self, region: &Region, width: u32, px: i64, py: i64, mixed: &[f64]);

    /// Whether pixel `(px, py)` of `region` is painted already: false off the
    /// buffer, where [`Pixels::put`] writes nothing either.
    fn painted(&self, region: &Region, width: u32, px: i64, py: i64) -> bool;
}

/// The index of pixel `(px, py)` of `region`, `width` pixels a row, in a
/// buffer of one entry a pixel; `None` before the region's first row or
/// column.
fn index_of(region: &Region, width: u32, px: i64, py: i64) -> Option<usize> {
    let column = px - i64::from(region.x0);
    let row = py - i64::from(region.y0);
    if column < 0 || row < 0 {
        return None;
    }
    Some((row as usize) * (width as usize) + column as usize)
}

/// A light draw's colour buffer and the conversion that fills it.
struct LightPixels<'p, 'a> {
    color: &'p mut [[u8; 4]],
    paint: &'a dyn Fn(&[f64]) -> Color,
}

impl Pixels for LightPixels<'_, '_> {
    fn put(&mut self, region: &Region, width: u32, px: i64, py: i64, mixed: &[f64]) {
        write(self.color, region, width, px, py, (self.paint)(mixed));
    }

    fn painted(&self, region: &Region, width: u32, px: i64, py: i64) -> bool {
        index_of(region, width, px, py)
            .and_then(|index| self.color.get(index))
            .is_some_and(|pixel| pixel[3] != 0)
    }
}

/// A draw in tints' buffer, `channels` tints and a `painted` byte a pixel,
/// the paint that fills it and one pixel's tints, kept between pixels.
struct TintPixels<'p, 'a> {
    bytes: &'p mut [u8],
    channels: usize,
    paint: &'a dyn Fn(&[f64], &mut [u8]),
    colour: Vec<u8>,
}

impl Pixels for TintPixels<'_, '_> {
    fn put(&mut self, region: &Region, width: u32, px: i64, py: i64, mixed: &[f64]) {
        // Painted before the pixel is placed, as `write`'s colour is.
        (self.paint)(mixed, &mut self.colour);
        let column = px - i64::from(region.x0);
        let row = py - i64::from(region.y0);
        if column < 0 || row < 0 {
            return;
        }
        let stride = self.channels + 1;
        let index = (row as usize) * (width as usize) + column as usize;
        if let Some((painted, tints)) = self
            .bytes
            .get_mut(index * stride..(index + 1) * stride)
            .and_then(<[u8]>::split_last_mut)
        {
            tints.copy_from_slice(&self.colour);
            *painted = 0xFF;
        }
    }

    fn painted(&self, region: &Region, width: u32, px: i64, py: i64) -> bool {
        let stride = self.channels + 1;
        index_of(region, width, px, py)
            .and_then(|index| self.bytes.get(index * stride + stride - 1))
            .is_some_and(|painted| *painted != 0)
    }
}

/// The colour pass of a light draw: [`paint_into`] its colour buffer, each
/// pixel's light from `draw.color`.
fn paint_triangles(draw: &MeshDraw<'_>, region: &Region, width: u32, color: &mut [[u8; 4]]) {
    let mut pixels = LightPixels {
        color,
        paint: draw.color,
    };
    paint_into(draw, region, width, &mut pixels);
}

/// The colour pass: one scanline walk per triangle, interpolating the vertex
/// inputs and asking the caller what they paint, the one walk a light draw
/// and a draw in tints share.
///
/// Each row walks its [`Spans::columns`] rather than the whole clamped box,
/// and along it steps the weights and inputs ([`Plane`]); a row the spans
/// cannot bound walks the whole box through the inside test at every pixel.
fn paint_into<P: Pixels>(draw: &MeshDraw<'_>, region: &Region, width: u32, pixels: &mut P) {
    let mut mixed = vec![0.0f64; draw.components];
    // Per component: `v0 − v2`, `v1 − v2`, the increment a column, and the
    // running value.
    let mut planes = vec![[0.0f64; 4]; draw.components];
    for triangle in draw.triangles {
        if draw.stop.is_some_and(|stop| stop()) {
            return;
        }
        let Some(corners) = corners(draw, triangle) else {
            continue;
        };
        let area = signed_area(&corners);
        if !area.is_finite() || area == 0.0 {
            continue;
        }
        let Some(bounds) = clamped_box(&corners, region) else {
            continue;
        };
        let inputs: [&[f64]; 3] = [
            values_of(draw, triangle[0]),
            values_of(draw, triangle[1]),
            values_of(draw, triangle[2]),
        ];
        let at = |v: &[f64], component: usize| v.get(component).copied().unwrap_or(0.0);

        let [a, b, c] = corners;
        let spans = Spans::new(&corners, area);
        let mut plane: Option<Plane> = None;
        let mut painted = false;
        for py in bounds.y0..bounds.y1 {
            // Band granularity rather than row, for the reason `fill` gives:
            // a branch per row is a branch in the hottest loop, and sixteen
            // rows is tens of microseconds between one answer and the next.
            if (py - bounds.y0) % 16 == 0 && draw.stop.is_some_and(|stop| stop()) {
                return;
            }
            count::row();
            let y = py as f64 + 0.5;
            let Some((from, to)) = spans.columns(y) else {
                // The whole box, through the inside test at every pixel.
                for px in bounds.x0..bounds.x1 {
                    count::visited();
                    let x = px as f64 + 0.5;
                    let Some((w0, w1, w2)) = inside(&corners, area, x, y) else {
                        continue;
                    };
                    count::inside();
                    for (component, slot) in mixed.iter_mut().enumerate() {
                        *slot = w0 * at(inputs[0], component)
                            + w1 * at(inputs[1], component)
                            + w2 * at(inputs[2], component);
                    }
                    pixels.put(region, width, px, py, &mixed);
                    painted = true;
                }
                continue;
            };
            let (from, to) = (from.max(bounds.x0), to.min(bounds.x1));
            if from >= to {
                continue;
            }
            count::span();
            let plane = plane.get_or_insert_with(|| {
                let plane = Plane::new(&corners, area);
                for (component, entry) in planes.iter_mut().enumerate() {
                    let v2 = at(inputs[2], component);
                    let (d0, d1) = (at(inputs[0], component) - v2, at(inputs[1], component) - v2);
                    *entry = [d0, d1, plane.dw0 * d0 + plane.dw1 * d1, 0.0];
                }
                plane
            });
            let mut state: Option<Stepped> = None;
            for px in from..to {
                count::visited();
                let restart = restart_of(px);
                let current = match state.take() {
                    Some(current) if current.column >= restart => current,
                    _ => {
                        let fresh = plane.restart(&corners, y, restart);
                        for (component, entry) in planes.iter_mut().enumerate() {
                            entry[3] = at(inputs[2], component)
                                + fresh.w0 * entry[0]
                                + fresh.w1 * entry[1];
                        }
                        fresh
                    }
                };
                let mut current = current;
                while current.column < px {
                    current.w0 += plane.dw0;
                    current.w1 += plane.dw1;
                    for entry in planes.iter_mut() {
                        entry[3] += entry[2];
                    }
                    current.column += 1;
                }
                let (w0, w1) = (current.w0, current.w1);
                let w2 = 1.0 - w0 - w1;
                let (e0, e1, e2) = (
                    MARGIN * current.e0,
                    MARGIN * current.e1,
                    MARGIN * current.e2,
                );
                state = Some(current);
                if w0 < -e0 || w1 < -e1 || w2 < -e2 {
                    continue;
                }
                if w0 > e0 && w1 > e1 && w2 > e2 {
                    for (slot, entry) in mixed.iter_mut().zip(planes.iter()) {
                        *slot = entry[3];
                    }
                } else {
                    // Within rounding of an edge: the test decides.
                    let x = px as f64 + 0.5;
                    let Some((w0, w1, w2)) = inside(&corners, area, x, y) else {
                        continue;
                    };
                    for (component, slot) in mixed.iter_mut().enumerate() {
                        *slot = w0 * at(inputs[0], component)
                            + w1 * at(inputs[1], component)
                            + w2 * at(inputs[2], component);
                    }
                }
                count::inside();
                pixels.put(region, width, px, py, &mixed);
                painted = true;
            }
        }

        if !painted {
            // A triangle thinner than a pixel contains no pixel centre at all,
            // so the loop above wrote nothing while the coverage sweep still
            // found spans for it. Its centroid colour goes in the one pixel
            // its centroid falls in, which gives the fringe spread something
            // to work from; the coverage mask still decides what composites.
            // Only into a pixel nothing painted yet: a triangle holding the
            // pixel's centre gives it the colour interpolated there, which a
            // centroid up to a pixel away is not, and it writes over a
            // centroid's colour whichever triangle comes first.
            let centroid = ((a.0 + b.0 + c.0) / 3.0, (a.1 + b.1 + c.1) / 3.0);
            for (component, slot) in mixed.iter_mut().enumerate() {
                *slot = (at(inputs[0], component)
                    + at(inputs[1], component)
                    + at(inputs[2], component))
                    / 3.0;
            }
            let px = centroid.0.floor().clamp(-1.0e18, 1.0e18) as i64;
            let py = centroid.1.floor().clamp(-1.0e18, 1.0e18) as i64;
            if px >= bounds.x0
                && px < bounds.x1
                && py >= bounds.y0
                && py < bounds.y1
                && !pixels.painted(region, width, px, py)
            {
                pixels.put(region, width, px, py, &mixed);
            }
        }
    }
}

/// The inside test at the pixel centre `(x, y)`: the three barycentric
/// weights, each an edge function over the same denominator, so their signs
/// agree whichever way the triangle is wound and the test is one comparison
/// each; `None` outside.
///
/// The third weight is what the others leave, and the test of it is its own
/// edge function all the same. Two triangles that share an edge take that
/// function from the same two products, so what one has below zero the other
/// has above it to the bit: a centre on the edge is in one of them at least,
/// where what is left of two rounded weights may be below zero in both.
fn inside(corners: &[(f64, f64); 3], area: f64, x: f64, y: f64) -> Option<(f64, f64, f64)> {
    let [a, b, c] = *corners;
    let edge =
        |from: (f64, f64), to: (f64, f64)| (from.0 - x) * (to.1 - y) - (to.0 - x) * (from.1 - y);
    count::divided();
    count::divided();
    let w0 = edge(b, c) / area;
    let w1 = edge(c, a) / area;
    let third = edge(a, b);
    if w0 < 0.0 || w1 < 0.0 || (third < 0.0 && area > 0.0) || (third > 0.0 && area < 0.0) {
        return None;
    }
    Some((w0, w1, 1.0 - w0 - w1))
}

/// Work the colour pass does, counted for its tests: compiled only under
/// `cfg(test)` and kept per thread, so tests running side by side cannot add
/// into each other's.
#[cfg(test)]
mod count {
    use std::cell::Cell;

    std::thread_local! {
        static ROWS: Cell<u64> = const { Cell::new(0) };
        static VISITED: Cell<u64> = const { Cell::new(0) };
        static INSIDE: Cell<u64> = const { Cell::new(0) };
        static SPANS: Cell<u64> = const { Cell::new(0) };
        static DIVIDED: Cell<u64> = const { Cell::new(0) };
    }

    /// One row of a triangle's clamped box, walked or not.
    pub(super) fn row() {
        ROWS.with(|count| count.set(count.get() + 1));
    }

    /// One pixel whose inside test was taken.
    pub(super) fn visited() {
        VISITED.with(|count| count.set(count.get() + 1));
    }

    /// One pixel the inside test accepted.
    pub(super) fn inside() {
        INSIDE.with(|count| count.set(count.get() + 1));
    }

    /// One span walked by its steps.
    pub(super) fn span() {
        SPANS.with(|count| count.set(count.get() + 1));
    }

    /// One division by the area.
    pub(super) fn divided() {
        DIVIDED.with(|count| count.set(count.get() + 1));
    }

    /// The spans walked and the divisions taken on this thread since the
    /// last call.
    pub(super) fn take_steps() -> (u64, u64) {
        (
            SPANS.with(|count| count.replace(0)),
            DIVIDED.with(|count| count.replace(0)),
        )
    }

    /// The counts on this thread since the last call: rows, pixels visited and
    /// pixels inside.
    pub(super) fn take() -> (u64, u64, u64) {
        (
            ROWS.with(|count| count.replace(0)),
            VISITED.with(|count| count.replace(0)),
            INSIDE.with(|count| count.replace(0)),
        )
    }
}

/// The counters outside tests: nothing.
#[cfg(not(test))]
mod count {
    pub(super) fn row() {}

    pub(super) fn visited() {}

    pub(super) fn inside() {}

    pub(super) fn span() {}

    pub(super) fn divided() {}
}

/// One vertex's colour inputs.
fn values_of<'a>(draw: &MeshDraw<'a>, index: u32) -> &'a [f64] {
    let start = (index as usize).saturating_mul(draw.components);
    draw.values
        .get(start..start + draw.components)
        .unwrap_or(&[])
}

/// Stores a colour, marking the pixel painted.
fn write(color: &mut [[u8; 4]], region: &Region, width: u32, px: i64, py: i64, value: Color) {
    let column = px - i64::from(region.x0);
    let row = py - i64::from(region.y0);
    if column < 0 || row < 0 {
        return;
    }
    let index = (row as usize) * (width as usize) + column as usize;
    if let Some(slot) = color.get_mut(index) {
        *slot = [value.r, value.g, value.b, 0xFF];
    }
}

/// Spreads colour into the anti-aliased fringe: pixels the coverage mask
/// reaches that no triangle's interior did.
///
/// `pixels` holds `stride` bytes a pixel, the last of them its `painted`
/// byte — a light buffer's `[r, g, b, painted]`, or a tint buffer's tints and
/// its `painted` — and a pixel the spread reaches takes its neighbour's bytes
/// whole, so a draw in tints spreads its tints exactly where a light draw of
/// the same mesh spreads its light.
fn spread_fringe(coverage: &Mask, width: u32, height: u32, pixels: &mut [u8], stride: usize) {
    if width == 0 || height == 0 || stride == 0 {
        return;
    }
    let painted = |bytes: &[u8], pixel: usize| bytes[pixel * stride + stride - 1] != 0;
    for _ in 0..FRINGE_ROUNDS {
        // From a snapshot, so a pixel filled this round cannot feed the next
        // pixel in scan order and make the result depend on the direction.
        let previous = pixels.to_vec();
        let mut changed = false;
        for row in 0..height {
            for column in 0..width {
                let index = (row as usize) * (width as usize) + column as usize;
                if painted(&previous, index) {
                    continue;
                }
                let x = coverage.x0.saturating_add(column as i32);
                let y = coverage.y0.saturating_add(row as i32);
                if coverage.at(x, y) == 0 {
                    continue;
                }
                // The first neighbour in a fixed order, so two neighbours with
                // different colours resolve the same way every time.
                let neighbours = [
                    (column.checked_sub(1), Some(row)),
                    (Some(column + 1), Some(row)),
                    (Some(column), row.checked_sub(1)),
                    (Some(column), Some(row + 1)),
                ];
                for (nx, ny) in neighbours {
                    let (Some(nx), Some(ny)) = (nx, ny) else {
                        continue;
                    };
                    if nx >= width || ny >= height {
                        continue;
                    }
                    let source = (ny as usize) * (width as usize) + nx as usize;
                    if painted(&previous, source) {
                        pixels[index * stride..(index + 1) * stride]
                            .copy_from_slice(&previous[source * stride..(source + 1) * stride]);
                        changed = true;
                        break;
                    }
                }
            }
        }
        if !changed {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blend::BlendMode;
    use crate::{Canvas, Color16, PixelFormat};

    /// Grey from one input, so a colour is a number and an assertion can be
    /// read.
    fn grey(inputs: &[f64]) -> Color {
        let level = (inputs.first().copied().unwrap_or(0.0) * 255.0).clamp(0.0, 255.0) as u8;
        Color {
            r: level,
            g: level,
            b: level,
            a: 0xFF,
        }
    }

    fn draw(
        positions: &[(f64, f64)],
        values: &[f64],
        triangles: &[[u32; 3]],
        size: u32,
    ) -> MeshBuffer {
        let color = grey;
        let draw = MeshDraw {
            positions,
            values,
            components: 1,
            triangles,
            color: &color,
            stop: None,
            scale: 1.0,
            most: MAX_MESH_WORK,
            edge_bits: 8,
            edge_rule: HardEdge::Half,
        };
        draw_mesh(&draw, 0, 0, size, size, &mut FillScratch::new()).expect("it fits the budget")
    }

    /// **A 16-bit mesh tops out at the 8-bit mesh** (RC-07.6): a mesh of
    /// triangles over a ramp drawn at both depths, a pixel's light at sixteen
    /// bits from its interpolated input as the 8-bit grey takes it — the
    /// input times 65 535, rounded, here — has the 8-bit draw's coverage and
    /// colours exactly, every 16-bit channel's top byte the colour plane's,
    /// the fringe spread into the same pixels on both planes, and a channel
    /// whose input falls between two bytes refined below its byte.
    #[test]
    fn a_sixteen_bit_mesh_tops_out_at_the_eight_bit_mesh() {
        let positions = [
            (0.4, 0.7),
            (23.2, 1.3),
            (22.6, 21.9),
            (1.1, 23.4),
            (12.3, 11.8),
        ];
        let values = [0.0, 0.37, 1.0, 0.61, 0.52];
        let triangles = [[0, 1, 4], [1, 2, 4], [2, 3, 4], [3, 0, 4]];
        let color = grey;
        let light16 = |inputs: &[f64]| {
            let level = (inputs.first().copied().unwrap_or(0.0) * 65_535.0)
                .round()
                .clamp(0.0, 65_535.0) as u16;
            [level; 3]
        };
        let draw = MeshDraw {
            positions: &positions,
            values: &values,
            components: 1,
            triangles: &triangles,
            color: &color,
            stop: None,
            scale: 1.0,
            most: MAX_MESH_WORK,
            edge_bits: 8,
            edge_rule: HardEdge::Half,
        };
        let region = (0, 0, 24, 24);
        let narrow = draw_mesh_over(&draw, region, region, &mut FillScratch::new())
            .expect("it fits the budget");
        let wide = draw_mesh_over_wide(&draw, &light16, region, region, &mut FillScratch::new())
            .expect("it fits the budget");
        assert_eq!(wide.coverage.data, narrow.coverage.data, "the silhouette");
        assert_eq!(wide.color, narrow.color, "the colour plane");
        let planes = wide.wide.as_ref().expect("the 16-bit plane");
        let mut refined = 0;
        for (light, color) in planes.iter().zip(&narrow.color) {
            for (channel, byte) in light.iter().zip(&color[..3]) {
                assert_eq!(
                    (channel >> 8) as u8,
                    *byte,
                    "a 16-bit channel tops out at its byte"
                );
                refined += usize::from((channel & 255) as u8 != *byte);
            }
        }
        assert!(refined > 0, "a ramp that refines no byte shows nothing");
        for y in 0..24 {
            for x in 0..24 {
                let (color, light) = wide
                    .at16(x, y)
                    .map_or((None, None), |(c, l)| (Some(c), Some(l)));
                assert_eq!(color, narrow.at(x, y), "({x}, {y})");
                if let (Some(color), Some(light)) = (color, light) {
                    assert_eq!((light[0] >> 8) as u8, color.r, "({x}, {y})");
                }
            }
        }

        // Composited as the renderer composites a mesh, each pixel at its
        // coverage over white: the 16-bit canvas's top bytes are the 8-bit
        // canvas, and a pixel covered whole holds the mesh's light exactly.
        let mut eight = Canvas::new(24, 24, PixelFormat::Rgba8, Color::WHITE);
        let mut sixteen = Canvas::new(24, 24, PixelFormat::Rgba16, Color::WHITE);
        let mut whole = 0;
        for y in 0..24 {
            for x in 0..24 {
                let coverage = wide.coverage.at(x, y);
                let Some(pixel) = wide.at16(x, y).filter(|_| coverage > 0) else {
                    continue;
                };
                let weight = f64::from(coverage) / 255.0;
                let (column, row) = (x as u32, y as u32);
                eight.blend_pixel_with(column, row, pixel.0, weight, BlendMode::Normal);
                sixteen.blend_pixel_light_with(column, row, pixel, weight, BlendMode::Normal);
                if coverage == 255 {
                    let light = pixel.1.map(|channel| channel as u16);
                    assert_eq!(
                        sixteen.pixel16(column, row),
                        Some(Color16 {
                            r: light[0],
                            g: light[1],
                            b: light[2],
                            a: 65_535,
                        }),
                        "({x}, {y}) covered whole"
                    );
                    whole += 1;
                }
            }
        }
        assert!(
            whole > 0,
            "a mesh with no pixel covered whole tests nothing"
        );
        assert_eq!(
            sixteen.narrowed().data,
            eight.data,
            "the composite's top bytes"
        );
    }

    /// **Milestone 2's exit criterion.** Two triangles sharing an edge
    /// interpolate colour across it with no seam.
    ///
    /// Two things are asserted, because only one of them is about the seam.
    /// The colour has to be continuous across the shared edge — which it is
    /// almost for free, since linear interpolation along an edge depends only
    /// on the two vertices both triangles share. The *coverage* is the part
    /// that goes wrong: filling each triangle separately gives about half
    /// coverage from each and about three quarters in total, and it is a
    /// visible pale line down the middle of the square.
    #[test]
    fn two_triangles_sharing_an_edge_have_no_seam_between_them() {
        // A 20 x 20 square split along its leading diagonal. The colour rises
        // left to right, so both triangles agree along the diagonal by
        // construction and any discontinuity there is the rasterizer's.
        let positions = [(0.0, 0.0), (20.0, 0.0), (20.0, 20.0), (0.0, 20.0)];
        let values = [0.0, 1.0, 1.0, 0.0];
        let buffer = draw(&positions, &values, &[[0, 1, 2], [0, 2, 3]], 20);

        for y in 0..20 {
            for x in 0..20 {
                assert_eq!(
                    buffer.coverage.at(x, y),
                    255,
                    "the square is solid: no seam at ({x}, {y})"
                );
                let pixel = buffer.at(x, y).expect("every pixel has a colour");
                // The ramp is linear in x, so the colour is decided by the
                // column alone. Two triangles that disagreed about the
                // diagonal would show as a row that is not flat.
                let want = ((x as f64 + 0.5) / 20.0 * 255.0).round() as i32;
                assert!(
                    (i32::from(pixel.r) - want).abs() <= 2,
                    "at ({x}, {y}) the colour is {} where the ramp says {want}",
                    pixel.r
                );
            }
        }
    }

    /// **A pixel whose centre is on an edge that two triangles share is one
    /// of theirs**, however the edge functions are rounded there, and has the
    /// colour that both have at it: not that of a pixel beside it, which is
    /// what a pixel of neither is spread.
    #[test]
    fn a_centre_on_a_shared_edge_is_one_of_its_triangles() {
        const SIZE: u32 = 48;
        // A ramp that is steep enough for the pixel beside to be another
        // colour, as light at the corners of all as the levels are there.
        let light = |(x, y): (f64, f64)| (x + 2.0 * y) / (3.0 * f64::from(SIZE));
        for step in 1..200u32 {
            // Along the diagonal, where the pixels' centres are, in steps
            // that are no round number of them.
            let side = f64::from(SIZE) * (1.0 + f64::from(step)) / 4095.0;
            let mut positions = Vec::new();
            let mut triangles = Vec::new();
            let mut from = 0.0;
            while from < f64::from(SIZE) {
                let to = from + side;
                let first = positions.len() as u32;
                positions.extend([(from, from), (to, from), (to, to), (from, to)]);
                triangles.extend([[first, first + 2, first + 1], [first + 2, first, first + 3]]);
                from = to;
            }
            let values: Vec<f64> = positions.iter().copied().map(light).collect();
            let buffer = draw(&positions, &values, &triangles, SIZE);
            for at in 0..SIZE as i32 {
                let pixel = buffer.at(at, at).expect("a colour").r;
                let centre = f64::from(at) + 0.5;
                let wanted = grey(&[light((centre, centre))]).r;
                assert!(
                    pixel.abs_diff(wanted) <= 1,
                    "steps of {side}, at {at}: {pixel} is not {wanted}"
                );
            }
        }
    }

    /// Triangles wound the other way still add rather than cancel.
    ///
    /// The shape of this test was decided by injection, and its first version
    /// was worthless. Deleting the winding normalization moved **no pixel
    /// anywhere in the workspace**, and the reason is worth writing down: two
    /// triangles that merely *share an edge* are disjoint, and their two
    /// crossings at that edge land on exactly the same `x` — the edge is built
    /// from the same two points, so the same slope and the same intercept come
    /// out whichever order the triangle names them. Opposite signs there
    /// cancel each other out of the sweep and leave the spans contiguous
    /// either way. The shared edge was never the case that needed normalizing.
    ///
    /// The case that does is an **overlap**. A clockwise triangle lying inside
    /// an anticlockwise one contributes -1 where the other contributes +1, the
    /// non-zero rule sees a winding of zero, and a hole is punched exactly the
    /// shape of the smaller triangle. A mesh stream is perfectly free to
    /// produce that: nothing in 8.7.4.5.5 requires a consistent orientation,
    /// and a folded gradient mesh overlaps itself by design.
    #[test]
    fn triangles_wound_the_other_way_do_not_punch_holes() {
        let positions = [
            (0.0, 0.0),
            (20.0, 0.0),
            (20.0, 20.0),
            (0.0, 20.0),
            // A smaller triangle well inside the square.
            (5.0, 5.0),
            (15.0, 6.0),
            (9.0, 15.0),
        ];
        let values = [0.5; 7];
        // The square anticlockwise, and the inner triangle the other way.
        let buffer = draw(&positions, &values, &[[0, 1, 2], [0, 2, 3], [4, 6, 5]], 20);
        for y in 0..20 {
            for x in 0..20 {
                assert_eq!(
                    buffer.coverage.at(x, y),
                    255,
                    "a hole at ({x}, {y}): an overlapping triangle wound the \
                     other way cancelled the winding underneath it"
                );
            }
        }
    }

    /// Colour is interpolated, not flat: a triangle whose corners differ is a
    /// gradient across its interior.
    #[test]
    fn colour_runs_across_a_triangle_rather_than_filling_it() {
        let positions = [(0.0, 0.0), (30.0, 0.0), (0.0, 30.0)];
        let values = [0.0, 1.0, 0.5];
        let buffer = draw(&positions, &values, &[[0, 1, 2]], 30);

        let corner = buffer.at(0, 0).expect("the dark corner").r;
        let far = buffer.at(28, 0).expect("the light corner").r;
        let low = buffer.at(0, 28).expect("the middle corner").r;
        assert!(corner < 20, "corner is {corner}");
        assert!(far > 230, "far is {far}");
        assert!((110..=145).contains(&low), "low is {low}");

        // And it is monotone along the top row, which a flat fill is not.
        let mut previous = 0;
        for x in 0..25 {
            let value = buffer.at(x, 0).expect("a colour").r;
            assert!(value >= previous, "the ramp went backwards at {x}");
            previous = value;
        }
    }

    /// The silhouette keeps its anti-aliasing, and the fringe has a colour to
    /// composite.
    #[test]
    fn the_outer_edge_is_soft_and_still_coloured() {
        // Half-pixel edges on the right and bottom.
        let positions = [(2.0, 2.0), (10.5, 2.0), (10.5, 10.5), (2.0, 10.5)];
        let values = [0.4, 0.4, 0.4, 0.4];
        let buffer = draw(&positions, &values, &[[0, 1, 2], [0, 2, 3]], 16);

        let edge = buffer.coverage.at(10, 5);
        assert!(
            (110..=145).contains(&edge),
            "a half-covered pixel should be near 128, got {edge}"
        );
        let colour = buffer.at(10, 5).expect("the fringe is coloured");
        assert_eq!(colour.r, 102, "and it is the mesh's colour, not black");
    }

    /// **A speck never paints over a pixel a triangle holds the centre of**:
    /// a triangle inside pixel (4, 4) and clear of its centre, drawn before
    /// and after one that holds the centre, leaves the pixel the colour
    /// interpolated at its centre, never its own centroid's; drawn alone, it
    /// gives the pixel its centroid's colour for the fringe spread.
    #[test]
    fn a_speck_never_paints_over_a_pixel_a_triangle_holds_the_centre_of() {
        let positions = [
            (0.0, 0.0),
            (10.0, 0.0),
            (0.0, 10.0),
            (4.1, 4.1),
            (4.3, 4.1),
            (4.1, 4.3),
        ];
        let values = [0.2, 0.6, 0.4, 1.0, 1.0, 1.0];
        let centre = draw(&positions, &values, &[[0, 1, 2]], 12)
            .at(4, 4)
            .expect("the big triangle holds the centre");
        assert_ne!(centre.r, 255, "the two colours differ");
        for triangles in [[[0, 1, 2], [3, 4, 5]], [[3, 4, 5], [0, 1, 2]]] {
            let buffer = draw(&positions, &values, &triangles, 12);
            assert_eq!(buffer.at(4, 4), Some(centre), "{triangles:?}");
        }
        let alone = draw(&positions, &values, &[[3, 4, 5]], 12);
        assert_eq!(
            alone.at(4, 4).map(|colour| colour.r),
            Some(255),
            "alone, its centroid"
        );
    }

    /// A mesh far larger than the region costs the region, not the mesh.
    #[test]
    fn a_mesh_is_bounded_by_the_region_it_is_drawn_into() {
        let positions = [(-1.0e6, -1.0e6), (1.0e6, -1.0e6), (0.0, 1.0e6)];
        let values = [0.0, 0.5, 1.0];
        let buffer = draw(&positions, &values, &[[0, 1, 2]], 8);
        assert_eq!(buffer.color.len(), 64);
        assert_eq!(buffer.coverage.at(4, 4), 255);
    }

    /// The budget refuses rather than running: a mesh of tall slivers costs
    /// almost no bounding box and a great deal of sweep, which is why the
    /// budget charges both.
    #[test]
    fn a_mesh_past_its_work_budget_is_refused_whole() {
        let mut positions = Vec::new();
        let mut values = Vec::new();
        let mut triangles = Vec::new();
        // Slivers one pixel wide and two thousand tall, stacked. Their
        // bounding boxes alone are 2e3 pixels each; the sweep term is what
        // makes them expensive.
        for index in 0..40_000u32 {
            let x = f64::from(index % 3);
            positions.push((x, 0.0));
            positions.push((x + 0.5, 0.0));
            positions.push((x, 2000.0));
            values.extend_from_slice(&[0.0, 0.5, 1.0]);
            let base = index * 3;
            triangles.push([base, base + 1, base + 2]);
        }

        let color = grey;
        let draw = MeshDraw {
            positions: &positions,
            values: &values,
            components: 1,
            triangles: &triangles,
            color: &color,
            stop: None,
            scale: 1.0,
            most: MAX_MESH_WORK,
            edge_bits: 8,
            edge_rule: HardEdge::Half,
        };
        assert!(
            draw_mesh(&draw, 0, 0, 2000, 2000, &mut FillScratch::new()).is_none(),
            "40 000 page-tall slivers is past any sane budget"
        );

        // And the same mesh into a region only a few rows tall fits, because
        // the budget is charged on the clamped boxes.
        assert!(draw_mesh(&draw, 0, 0, 8, 4, &mut FillScratch::new()).is_some());
    }

    /// Whether a mesh is affordable is a question about the mesh, so every
    /// scale answers it alike. Two thousand slivers a hundred units tall fit
    /// the budget at the space's own scale, and drawn eight times as large —
    /// eight times the rows their edges cross, more than sixty times the
    /// pixels in their boxes — they are drawn too, where a budget counted in
    /// device pixels refused them; forty thousand two thousand units tall are
    /// refused at both.
    #[test]
    fn a_mesh_is_drawn_or_refused_alike_at_every_scale() {
        for scale in [1.0, 8.0] {
            for (count, tall, drawn) in [(2_000u32, 100.0, true), (40_000, 2000.0, false)] {
                let mut positions = Vec::new();
                let mut values = Vec::new();
                let mut triangles = Vec::new();
                for index in 0..count {
                    let x = f64::from(index % 3);
                    positions.push((x * scale, 0.0));
                    positions.push(((x + 0.5) * scale, 0.0));
                    positions.push((x * scale, tall * scale));
                    values.extend_from_slice(&[0.0, 0.5, 1.0]);
                    let base = index * 3;
                    triangles.push([base, base + 1, base + 2]);
                }
                let color = grey;
                let draw = MeshDraw {
                    positions: &positions,
                    values: &values,
                    components: 1,
                    triangles: &triangles,
                    color: &color,
                    stop: None,
                    scale,
                    most: MAX_MESH_WORK,
                    edge_bits: 8,
                    edge_rule: HardEdge::Half,
                };
                let width = (4.0 * scale) as u32;
                let height = (tall * scale) as u32;
                assert_eq!(
                    draw_mesh(&draw, 0, 0, width, height, &mut FillScratch::new()).is_some(),
                    drawn,
                    "{count} slivers {tall} tall at {scale}x"
                );
            }
        }
    }

    /// Ruling 4's weaker half, checked here because a mesh has two passes and
    /// a spread between them: the same input twice is the same bytes.
    #[test]
    fn a_mesh_rasterizes_the_same_way_twice() {
        let positions = [(1.3, 2.7), (18.1, 4.4), (9.9, 17.5), (2.2, 15.1)];
        let values = [0.1, 0.9, 0.4, 0.7];
        let one = draw(&positions, &values, &[[0, 1, 2], [0, 2, 3]], 20);
        let two = draw(&positions, &values, &[[0, 1, 2], [0, 2, 3]], 20);
        assert_eq!(one.coverage.data, two.coverage.data);
        assert_eq!(one.color, two.color);
    }

    /// Degenerate input paints nothing rather than panicking (ruling 1).
    #[test]
    fn degenerate_triangles_are_dropped() {
        let positions = [
            (0.0, 0.0),
            (0.0, 0.0),
            (0.0, 0.0),
            (f64::NAN, 1.0),
            (2.0, f64::INFINITY),
        ];
        let values = [0.0; 5];
        let buffer = draw(&positions, &values, &[[0, 1, 2], [0, 3, 4], [9, 9, 9]], 8);
        assert!(buffer.coverage.data.iter().all(|&v| v == 0));
        assert!(buffer.color.iter().all(|p| p[3] == 0));
    }

    /// The colour pass where no row walks its span: every column of
    /// the clamped box, through the same inside test and weights, and the same
    /// centroid for a triangle that holds no pixel centre, written only into a
    /// pixel nothing painted. Kept as the reference
    /// `a_span_walk_paints_what_the_box_walk_paints` holds the span walk to.
    fn paint_triangles_by_box(
        draw: &MeshDraw<'_>,
        region: &Region,
        width: u32,
        color: &mut [[u8; 4]],
    ) {
        let mut mixed = vec![0.0f64; draw.components];
        for triangle in draw.triangles {
            if draw.stop.is_some_and(|stop| stop()) {
                return;
            }
            let Some(corners) = corners(draw, triangle) else {
                continue;
            };
            let area = signed_area(&corners);
            if !area.is_finite() || area == 0.0 {
                continue;
            }
            let Some(bounds) = clamped_box(&corners, region) else {
                continue;
            };
            let inputs: [&[f64]; 3] = [
                values_of(draw, triangle[0]),
                values_of(draw, triangle[1]),
                values_of(draw, triangle[2]),
            ];

            let [a, b, c] = corners;
            let mut painted = false;
            for py in bounds.y0..bounds.y1 {
                // Band granularity rather than row, for the reason `fill` gives:
                // a branch per row is a branch in the hottest loop, and sixteen
                // rows is tens of microseconds between one answer and the next.
                if (py - bounds.y0) % 16 == 0 && draw.stop.is_some_and(|stop| stop()) {
                    return;
                }
                let y = py as f64 + 0.5;
                for px in bounds.x0..bounds.x1 {
                    let x = px as f64 + 0.5;
                    // The three barycentric weights, each an edge function over
                    // the same denominator, so their signs agree whichever way the
                    // triangle is wound and the test is one comparison each.
                    let w0 = ((b.0 - x) * (c.1 - y) - (c.0 - x) * (b.1 - y)) / area;
                    let w1 = ((c.0 - x) * (a.1 - y) - (a.0 - x) * (c.1 - y)) / area;
                    let third = ((a.0 - x) * (b.1 - y) - (b.0 - x) * (a.1 - y)) / area;
                    if w0 < 0.0 || w1 < 0.0 || third < 0.0 {
                        continue;
                    }
                    let w2 = 1.0 - w0 - w1;
                    for (component, slot) in mixed.iter_mut().enumerate() {
                        let at = |v: &[f64]| v.get(component).copied().unwrap_or(0.0);
                        *slot = w0 * at(inputs[0]) + w1 * at(inputs[1]) + w2 * at(inputs[2]);
                    }
                    write(color, region, width, px, py, (draw.color)(&mixed));
                    painted = true;
                }
            }

            if !painted {
                // A triangle thinner than a pixel contains no pixel centre at all,
                // so the loop above wrote nothing while the coverage sweep still
                // found spans for it. Its centroid colour goes in the one pixel
                // its centroid falls in, which gives the fringe spread something
                // to work from; the coverage mask still decides what composites.
                let centroid = ((a.0 + b.0 + c.0) / 3.0, (a.1 + b.1 + c.1) / 3.0);
                for (component, slot) in mixed.iter_mut().enumerate() {
                    let at = |v: &[f64]| v.get(component).copied().unwrap_or(0.0);
                    *slot = (at(inputs[0]) + at(inputs[1]) + at(inputs[2])) / 3.0;
                }
                let px = centroid.0.floor().clamp(-1.0e18, 1.0e18) as i64;
                let py = centroid.1.floor().clamp(-1.0e18, 1.0e18) as i64;
                let unpainted = index_of(region, width, px, py)
                    .and_then(|index| color.get(index))
                    .is_some_and(|pixel| pixel[3] == 0);
                if px >= bounds.x0
                    && px < bounds.x1
                    && py >= bounds.y0
                    && py < bounds.y1
                    && unpainted
                {
                    write(color, region, width, px, py, (draw.color)(&mixed));
                }
            }
        }
    }

    /// A colour every input reaches, each channel a level of a linear
    /// mixture of them, so two walks that painted different pixels, or the
    /// same pixel from weights a level apart, paint differently.
    fn spread(inputs: &[f64]) -> Color {
        let input = |at: usize| inputs.get(at).copied().unwrap_or(0.5);
        let level = |value: f64| (value * 251.0).clamp(0.0, 255.0) as u8;
        Color {
            r: level(input(0)),
            g: level(input(1)),
            b: level(0.75 * input(0) + 0.25 * input(1)),
            a: 0xFF,
        }
    }

    /// A small deterministic generator for the cases below.
    struct Xorshift(u64);

    impl Xorshift {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        /// A number in `low..high`.
        fn within(&mut self, low: f64, high: f64) -> f64 {
            low + (high - low) * ((self.next() >> 11) as f64 / (1u64 << 53) as f64)
        }

        /// One of `choices`.
        fn pick<T: Copy>(&mut self, choices: &[T]) -> T {
            choices[(self.next() % choices.len() as u64) as usize]
        }
    }

    /// Runs both walks over one mesh in one region and holds them equal.
    fn both_walks_agree(
        positions: &[(f64, f64)],
        values: &[f64],
        triangles: &[[u32; 3]],
        rect: (i32, i32, u32, u32),
        case: &str,
    ) {
        let color = spread;
        let draw = MeshDraw {
            positions,
            values,
            components: 2,
            triangles,
            color: &color,
            stop: None,
            scale: 1.0,
            most: MAX_MESH_WORK,
            edge_bits: 8,
            edge_rule: HardEdge::Half,
        };
        let region = Region::of(rect);
        let pixels = (rect.2 as usize) * (rect.3 as usize);
        let mut spans = vec![[0u8; 4]; pixels];
        let mut boxes = vec![[0u8; 4]; pixels];
        paint_triangles(&draw, &region, rect.2, &mut spans);
        paint_triangles_by_box(&draw, &region, rect.2, &mut boxes);
        let _ = count::take();
        let _ = count::take_steps();
        // The same pixels painted, and each channel within a level: a span's
        // stepped weights are a few parts in 10^14 from the test's (ruling
        // 22).
        let apart = |at: usize| {
            let (s, b) = (spans[at], boxes[at]);
            (s[3] != 0) != (b[3] != 0) || (0..3).any(|channel| s[channel].abs_diff(b[channel]) > 1)
        };
        if let Some(first) = (0..pixels).find(|&at| apart(at)) {
            panic!(
                "{case}: the span walk painted {:?} and the box walk {:?} at pixel {first} of \
                 {rect:?}, over {positions:?} as {triangles:?}",
                spans[first], boxes[first]
            );
        }
    }

    /// **The pixels a span walk paints are the box walk's, and their colours
    /// within a level of the box walk's,** wherever rounding decides the
    /// inside test: over triangles
    /// at random, vertices on and beside pixel centres and pixel edges, edges
    /// a hair from level, slivers, specks, vertices far off the region and
    /// past the span reach, and regions far from the origin.
    #[test]
    fn a_span_walk_paints_what_the_box_walk_paints() {
        let mut rng = Xorshift(0x9e37_79b9_7f4a_7c15);
        let hair = [
            1e-14,
            1e-12,
            1e-9,
            1e-6,
            1.0 / 2048.0,
            1.0 / 1024.0,
            1.0 / 512.0,
        ];
        let far = [-1e300, -1e9, -70_000.0, 70_000.0, 1e6, 1e300];
        for round in 0..400 {
            // The region: at the origin, or far out where coordinates are
            // large but within reach, or past it.
            let (x0, y0) = rng.pick(&[(0, 0), (0, 0), (-40, 17), (30_000, -30_000), (65_500, 20)]);
            let rect = (x0, y0, 48, 40);
            let at = |along: f64, down: f64| (f64::from(x0) + along, f64::from(y0) + down);
            let mut positions = Vec::new();
            let kind = round % 8;
            for _ in 0..9 {
                let point = match kind {
                    // At random, some outside the region.
                    0 | 1 => {
                        let (along, down) = (rng.within(-12.0, 60.0), rng.within(-12.0, 52.0));
                        at(along, down)
                    }
                    // On a pixel centre or a pixel edge, either axis.
                    2 => {
                        let along = f64::from((rng.next() % 50) as u32) - 1.0;
                        let down = f64::from((rng.next() % 42) as u32) - 1.0;
                        let half = |rng: &mut Xorshift| rng.pick(&[0.0, 0.5]);
                        let (a, b) = (half(&mut rng), half(&mut rng));
                        at(along + a, down + b)
                    }
                    // A hair from a pixel centre's row.
                    3 => {
                        let along = rng.within(-4.0, 52.0);
                        let row = f64::from((rng.next() % 40) as u32) + 0.5;
                        let sign = rng.pick(&[-1.0, 1.0]);
                        let offset = sign * rng.pick(&hair);
                        at(along, row + offset)
                    }
                    // Specks: three points within a pixel.
                    4 => {
                        let (along, down) = (rng.within(0.0, 46.0), rng.within(0.0, 38.0));
                        let (dx, dy) = (rng.within(0.0, 1.0), rng.within(0.0, 1.0));
                        at(along + dx, down + dy)
                    }
                    // Vertices far off the region, past the span reach.
                    5 => {
                        if rng.next() % 3 == 0 {
                            (rng.pick(&far), rng.within(-4.0, 44.0) + f64::from(y0))
                        } else {
                            let (along, down) = (rng.within(-4.0, 52.0), rng.within(-4.0, 44.0));
                            at(along, down)
                        }
                    }
                    _ => (0.0, 0.0), // Laid out below.
                };
                positions.push(point);
            }
            let mut triangles: Vec<[u32; 3]> =
                (0..3).map(|t| [3 * t, 3 * t + 1, 3 * t + 2]).collect();
            match kind {
                // Edges a hair from level: two vertices far apart across the
                // region, their rows a hair apart, one of them on or beside a
                // pixel centre's row.
                6 => {
                    for t in 0..3 {
                        let row = f64::from((rng.next() % 40) as u32) + rng.pick(&[0.5, 0.25]);
                        let rise = rng.pick(&[0.0, 1e-15, 1e-13, 1e-10, 1e-7, 1.0 / 2048.0]);
                        let apex = rng.within(-30.0, 30.0);
                        let (left, right, top) = (
                            rng.within(-8.0, 10.0),
                            rng.within(38.0, 56.0),
                            rng.within(0.0, 48.0),
                        );
                        positions[3 * t] = at(left, row);
                        positions[3 * t + 1] = at(right, row + rise);
                        positions[3 * t + 2] = at(top, row + apex);
                    }
                }
                // Slivers: a third vertex a hair off the line through two.
                7 => {
                    for t in 0..3 {
                        let (ax, ay) = (rng.within(-6.0, 54.0), rng.within(-6.0, 46.0));
                        let (bx, by) = (rng.within(-6.0, 54.0), rng.within(-6.0, 46.0));
                        let share = rng.within(0.0, 1.0);
                        let (nx, ny) = (ay - by, bx - ax);
                        let off = rng.pick(&[0.0, 1e-12, 1e-6, 1e-3, 0.05, 0.3]);
                        positions[3 * t] = at(ax, ay);
                        positions[3 * t + 1] = at(bx, by);
                        positions[3 * t + 2] = at(
                            ax + share * (bx - ax) + off * nx,
                            ay + share * (by - ay) + off * ny,
                        );
                    }
                }
                _ => {}
            }
            // Shared vertices and overlaps as a mesh has them.
            triangles.push([0, 4, 8]);
            triangles.push([2, 3, 7]);
            let values: Vec<f64> = (0..positions.len() * 2)
                .map(|_| rng.within(0.0, 1.0))
                .collect();
            both_walks_agree(
                &positions,
                &values,
                &triangles,
                rect,
                &format!("round {round}"),
            );
        }
    }

    /// **P-14.2's exit.** A row of a triangle visits the pixel centres inside
    /// it and two columns more, not its clamped box: over three triangles
    /// whose vertices stand clear of every row's centre, the pixels visited
    /// are at most those inside plus two a row, and fewer than the box holds.
    #[test]
    fn a_triangle_visits_its_span_not_its_box() {
        let color = grey;
        let region = Region::of((0, 0, 64, 64));
        for corners in [
            [(2.3, 1.2), (61.7, 9.9), (30.1, 58.3)],
            [(60.6, 3.7), (4.2, 33.4), (59.1, 62.8)],
            [(10.2, 2.9), (13.8, 61.1), (52.4, 40.3)],
        ] {
            let values = [0.0, 0.5, 1.0];
            let draw = MeshDraw {
                positions: &corners,
                values: &values,
                components: 1,
                triangles: &[[0, 1, 2]],
                color: &color,
                stop: None,
                scale: 1.0,
                most: MAX_MESH_WORK,
                edge_bits: 8,
                edge_rule: HardEdge::Half,
            };
            let mut buffer = vec![[0u8; 4]; 64 * 64];
            let _ = count::take();
            paint_triangles(&draw, &region, 64, &mut buffer);
            let (rows, visited, inside) = count::take();
            let boxed = clamped_box(&corners, &region).expect("the triangle is in the region");
            let box_pixels = ((boxed.x1 - boxed.x0) * (boxed.y1 - boxed.y0)) as u64;
            assert_eq!(rows, (boxed.y1 - boxed.y0) as u64, "every row of the box");
            assert!(inside > 0, "{corners:?} holds pixel centres");
            assert!(
                visited <= inside + 2 * rows,
                "{corners:?}: {visited} visits for {inside} pixels inside over {rows} rows"
            );
            assert!(
                visited < box_pixels,
                "{corners:?}: {visited} visits, no fewer than the box's {box_pixels}"
            );
        }
    }

    /// The span of a row, and the rows walked whole: a row the crossings
    /// bound walks the columns between them and one more each side; a row
    /// the triangle misses walks none; a row within the clearance of a vertex,
    /// any row of a sliver, and any row of a triangle reaching past the span
    /// reach are walked across the whole box.
    #[test]
    fn a_row_walks_its_crossings_widened_or_the_whole_box() {
        let spans = |corners: [(f64, f64); 3]| Spans::new(&corners, signed_area(&corners));

        // Crossings at 10.25 and 20.371875 on the row at 20.5: centres from
        // column 10 to 19, and the columns 9 and 20 beside them.
        let right = spans([(10.25, 0.25), (30.75, 0.25), (10.25, 40.25)]);
        assert_eq!(right.columns(20.5), Some((9, 21)));
        assert_eq!(right.columns(41.5), Some((0, 0)), "below the triangle");

        let ordinary = spans([(2.3, 1.2), (61.7, 9.9), (30.1, 58.3)]);
        assert!(ordinary.columns(30.5).is_some());
        assert_eq!(ordinary.columns(0.5), Some((0, 0)), "above it");

        // A vertex on a row's centre, within the clearance of one, and just
        // outside it.
        let on = spans([(2.3, 10.5), (61.7, 1.9), (30.1, 58.3)]);
        assert_eq!(on.columns(10.5), None);
        assert!(on.columns(11.5).is_some());
        let within = spans([(2.3, 20.5 + 1.0 / 2048.0), (61.7, 1.9), (30.1, 58.3)]);
        assert_eq!(within.columns(20.5), None);
        let clear = spans([(2.3, 20.5 + 1.0 / 512.0), (61.7, 1.9), (30.1, 58.3)]);
        assert!(clear.columns(20.5).is_some());

        // A sliver, a third of a pixel wide over sixty rows: twice its area
        // is 2.95 against a height of 59.7.
        let sliver = spans([(0.3, 0.2), (60.7, 59.9), (30.6, 30.1)]);
        assert_eq!(sliver.columns(15.5), None);

        // A vertex past the span reach, either axis.
        let far = spans([(2.3, 1.2), (70_000.7, 9.9), (30.1, 58.3)]);
        assert_eq!(far.columns(5.5), None);
        let deep = spans([(2.3, -70_000.2), (61.7, 9.9), (30.1, 58.3)]);
        assert_eq!(deep.columns(5.5), None);
    }

    /// **P-14.4's exit.** A span divides once at most: the triangle's one
    /// division by its area, taken at its first span, and its weights stepped
    /// from there, over three triangles whose vertices stand clear of every
    /// row's centre and whose pixel centres stand clear of every edge.
    #[test]
    fn a_span_divides_once() {
        let color = grey;
        let region = Region::of((0, 0, 64, 64));
        for corners in [
            [(2.3, 1.2), (61.7, 9.9), (30.1, 58.3)],
            [(60.6, 3.7), (4.2, 33.4), (59.1, 62.8)],
            [(10.2, 2.9), (13.8, 61.1), (52.4, 40.3)],
        ] {
            let values = [0.0, 0.5, 1.0];
            let draw = MeshDraw {
                positions: &corners,
                values: &values,
                components: 1,
                triangles: &[[0, 1, 2]],
                color: &color,
                stop: None,
                scale: 1.0,
                most: MAX_MESH_WORK,
                edge_bits: 8,
                edge_rule: HardEdge::Half,
            };
            let mut buffer = vec![[0u8; 4]; 64 * 64];
            let _ = count::take();
            let _ = count::take_steps();
            paint_triangles(&draw, &region, 64, &mut buffer);
            let (spans, divided) = count::take_steps();
            let (_, _, inside) = count::take();
            assert!(spans > 40 && inside > 0, "{corners:?} walked {spans} spans");
            assert!(
                divided <= spans,
                "{corners:?}: {divided} divisions over {spans} spans"
            );
            assert_eq!(divided, 1, "{corners:?}: the triangle's one division");
        }
    }

    /// Three corners of one value paint that value at every pixel, to the
    /// bit: each input steps as `v2 + w0·(v0 − v2) + w1·(v1 − v2)`, whose
    /// differences are zero.
    #[test]
    fn three_corners_of_one_value_paint_that_value() {
        let positions = [(1.3, 0.7), (44.9, 6.1), (20.2, 39.6)];
        let values = [0.4, 0.4, 0.4];
        let buffer = draw(&positions, &values, &[[0, 1, 2]], 48);
        let mut seen = 0;
        for y in 0..48 {
            for x in 0..48 {
                if let Some(colour) = buffer.at(x, y) {
                    assert_eq!(colour.r, 102, "({x}, {y})");
                    seen += 1;
                }
            }
        }
        assert!(seen > 500, "{seen} pixels painted");
    }

    /// **Ruling 5.** A region's pixels are the page's: the weights restart at
    /// columns of the page frame, never at a region's edge, so a part of the
    /// page starting at any column paints the colours the whole page paints.
    #[test]
    fn a_part_of_the_page_steps_as_the_page_does() {
        let positions = [(-7.3, 2.2), (150.6, 13.9), (40.1, 70.4), (155.2, 66.0)];
        let values = [0.0, 0.2, 0.9, 0.3, 0.6, 1.0, 1.0, 0.1];
        let triangles = [[0, 1, 2], [1, 3, 2]];
        let color = spread;
        let draw = MeshDraw {
            positions: &positions,
            values: &values,
            components: 2,
            triangles: &triangles,
            color: &color,
            stop: None,
            scale: 1.0,
            most: MAX_MESH_WORK,
            edge_bits: 8,
            edge_rule: HardEdge::Half,
        };
        let mut page = vec![[0u8; 4]; 160 * 72];
        paint_triangles(&draw, &Region::of((0, 0, 160, 72)), 160, &mut page);
        for part in [
            (37, 5, 50, 30),
            (64, 0, 64, 72),
            (1, 40, 158, 9),
            (129, 17, 31, 55),
        ] {
            let (x0, y0, width, height) = part;
            let mut tile = vec![[0u8; 4]; (width * height) as usize];
            paint_triangles(
                &draw,
                &Region::of((x0, y0, width, height)),
                width,
                &mut tile,
            );
            for row in 0..height {
                for column in 0..width {
                    let on_page = ((y0 as u32 + row) * 160 + x0 as u32 + column) as usize;
                    assert_eq!(
                        tile[(row * width + column) as usize],
                        page[on_page],
                        "the part {part:?} at ({column}, {row})"
                    );
                }
            }
        }
        let _ = count::take();
        let _ = count::take_steps();
    }

    /// A triangle with no pixel centre inside still puts its centroid's
    /// colour in its centroid's pixel, as the box walk did: the span walk
    /// paints nothing more and nothing less of it.
    #[test]
    fn a_triangle_holding_no_centre_still_paints_its_centroid() {
        // Lying between two rows' centres.
        let positions = [(3.1, 4.6), (19.7, 4.8), (11.2, 4.9)];
        let values = [0.2, 0.2, 0.8, 0.8, 0.5, 0.5];
        both_walks_agree(
            &positions,
            &values,
            &[[0, 1, 2]],
            (0, 0, 24, 12),
            "a sliver",
        );
        let color = spread;
        let draw = MeshDraw {
            positions: &positions,
            values: &values,
            components: 2,
            triangles: &[[0, 1, 2]],
            color: &color,
            stop: None,
            scale: 1.0,
            most: MAX_MESH_WORK,
            edge_bits: 8,
            edge_rule: HardEdge::Half,
        };
        let mut buffer = vec![[0u8; 4]; 24 * 12];
        paint_triangles(&draw, &Region::of((0, 0, 24, 12)), 24, &mut buffer);
        let painted: Vec<usize> = (0..buffer.len()).filter(|&at| buffer[at][3] != 0).collect();
        // The centroid is (11.33..., 4.766...): column 11 of row 4.
        assert_eq!(painted, vec![4 * 24 + 11]);
        let _ = count::take();
    }

    /// **A mesh's silhouette takes its level and its rule** (RC-11.3), as an
    /// image's edge does.
    ///
    /// Two triangles meeting along a diagonal, off the grid: at every level
    /// from 1 to 8 the silhouette is the 8-bit one quantised by
    /// `Mask::quantise`, and at 0 bits under `HardEdge::Half` it is the 8-bit
    /// one hardened — what hardening the buffer after the draw gave — and in
    /// every case the colours are the 8-bit draw's, spread before the level
    /// is applied. Under `HardEdge::Centre` the silhouette is the triangles'
    /// path filled by the centre rule and under `HardEdge::AnyPart` by the
    /// any-part rule, every pixel either paints has a colour, and at 8 bits
    /// the rule is not read.
    #[test]
    fn a_mesh_silhouette_takes_its_level_and_its_rule() {
        let positions = [(1.3, 0.8), (17.6, 2.9), (9.1, 18.4), (2.2, 15.7)];
        let values = [0.0, 0.4, 1.0, 0.7];
        let triangles = [[0, 1, 2], [0, 2, 3]];
        let color = grey;
        let drawn = |edge_bits: u8, edge_rule: HardEdge| {
            let draw = MeshDraw {
                positions: &positions,
                values: &values,
                components: 1,
                triangles: &triangles,
                color: &color,
                stop: None,
                scale: 1.0,
                most: MAX_MESH_WORK,
                edge_bits,
                edge_rule,
            };
            draw_mesh(&draw, 0, 0, 20, 20, &mut FillScratch::new()).expect("it fits the budget")
        };

        let soft = drawn(8, HardEdge::Half);
        assert!(
            soft.coverage.data.iter().any(|v| *v != 0 && *v != 255),
            "the silhouette has partial pixels to quantise"
        );
        for bits in 0..=8u8 {
            let mut expected = soft.coverage.clone();
            expected.quantise(bits);
            let at = drawn(bits, HardEdge::Half);
            assert_eq!(
                at.coverage.data, expected.data,
                "the silhouette at {bits} bits"
            );
            assert_eq!(at.color, soft.color, "the colours at {bits} bits");
        }

        let centred = drawn(0, HardEdge::Centre);
        let mut path = Path::new();
        for triangle in &triangles {
            let [a, b, c] = triangle.map(|index| positions[index as usize]);
            path.move_to(a.0, a.1);
            path.line_to(b.0, b.1);
            path.line_to(c.0, c.1);
            path.close();
        }
        let want = crate::fill::fill_hard(
            &path,
            FillRule::NonZero,
            0,
            0,
            20,
            20,
            1.0,
            None,
            HardEdge::Centre,
        );
        assert_eq!(centred.coverage.data, want.data, "the triangles' centres");
        assert!(centred.coverage.data.contains(&255));
        for y in 0..20 {
            for x in 0..20 {
                if centred.coverage.at(x, y) == 255 {
                    assert!(centred.at(x, y).is_some(), "({x}, {y}) has a colour");
                }
            }
        }
        assert_eq!(
            drawn(8, HardEdge::Centre).coverage.data,
            soft.coverage.data,
            "at 8 bits the rule is not read"
        );

        // Under the any-part rule the silhouette is every pixel the
        // triangles meet: the path filled by that rule, holding every pixel
        // the soft silhouette and the centre rule reach, each with a colour.
        let touched = drawn(0, HardEdge::AnyPart);
        let want = crate::fill::fill_hard(
            &path,
            FillRule::NonZero,
            0,
            0,
            20,
            20,
            1.0,
            None,
            HardEdge::AnyPart,
        );
        assert_eq!(
            touched.coverage.data, want.data,
            "the pixels the triangles meet"
        );
        for y in 0..20 {
            for x in 0..20 {
                let reached = soft.coverage.at(x, y) > 0 || centred.coverage.at(x, y) == 255;
                assert!(
                    !reached || touched.coverage.at(x, y) == 255,
                    "({x}, {y}) is reached and not painted"
                );
                if touched.coverage.at(x, y) == 255 {
                    assert!(touched.at(x, y).is_some(), "({x}, {y}) has a colour");
                }
            }
        }
    }

    /// A draw of the mesh `positions`, `values` (three a vertex) and
    /// `triangles`, its light `color`, its silhouette at `bits` by `rule`.
    fn three_inputs<'a>(
        positions: &'a [(f64, f64)],
        values: &'a [f64],
        triangles: &'a [[u32; 3]],
        color: &'a dyn Fn(&[f64]) -> Color,
        bits: u8,
        rule: HardEdge,
    ) -> MeshDraw<'a> {
        MeshDraw {
            positions,
            values,
            components: 3,
            triangles,
            color,
            stop: None,
            scale: 1.0,
            most: MAX_MESH_WORK,
            edge_bits: bits,
            edge_rule: rule,
        }
    }

    /// **An N-component mesh interpolates each component as light does**
    /// (RC-04.14): a mesh of three inputs a vertex — four triangles about a
    /// centre, sharing their edges, with a silhouette off the pixel grid, and
    /// a sliver no pixel centre lies in — drawn in four tints a pixel, the
    /// first three each an input's level and the fourth fixed, has at every
    /// pixel the coverage and the painted pixels of a light draw of the same
    /// mesh, and in each input's channel the level a light draw of that input
    /// alone paints there, its fringe and its sliver's pixel among them: at 8
    /// and 3 bits of edge and at 0 by the centre rule, over the whole region
    /// and over a part of it. A draw in tints never asks for light.
    #[test]
    fn an_n_component_mesh_interpolates_each_component_as_light_does() {
        let positions = [
            (1.3, 2.1),
            (17.6, 1.4),
            (18.2, 15.7),
            (2.4, 16.9),
            (9.1, 8.3),
            (20.2, 3.1),
            (26.9, 3.3),
            (20.3, 3.4),
        ];
        let values = [
            0.0, 0.2, 1.0, //
            1.0, 0.4, 0.0, //
            0.3, 0.9, 0.5, //
            0.6, 0.0, 0.8, //
            0.5, 0.5, 0.25, //
            0.9, 0.1, 0.7, //
            0.2, 0.8, 0.4, //
            0.4, 0.6, 0.1,
        ];
        let triangles = [[0, 1, 4], [1, 2, 4], [2, 3, 4], [3, 0, 4], [5, 6, 7]];
        let level = |value: f64| (value * 255.0).clamp(0.0, 255.0) as u8;
        let paint = |inputs: &[f64], out: &mut [u8]| {
            for (channel, slot) in out.iter_mut().enumerate() {
                *slot = inputs.get(channel).map_or(77, |value| level(*value));
            }
        };
        let tints = MeshTints {
            channels: 4,
            tints: &paint,
        };
        let no_light = |_: &[f64]| -> Color { panic!("a draw in tints asked for light") };
        // The grey of one of the mesh's three inputs, as light.
        type Light = Box<dyn Fn(&[f64]) -> Color>;
        let greys: Vec<Light> = (0..3)
            .map(|input| {
                Box::new(move |inputs: &[f64]| {
                    let grey = level(inputs[input]);
                    Color {
                        r: grey,
                        g: grey,
                        b: grey,
                        a: 0xFF,
                    }
                }) as Light
            })
            .collect();
        let whole = (0, 0, 30, 24);
        for (bits, rule) in [
            (8, HardEdge::Half),
            (3, HardEdge::Half),
            (0, HardEdge::Centre),
        ] {
            for wanted in [whole, (5, 4, 13, 9)] {
                let what = format!("{bits} bits over {wanted:?}");
                let mut scratch = FillScratch::new();
                let tinted = draw_mesh_tints_over(
                    &three_inputs(&positions, &values, &triangles, &no_light, bits, rule),
                    &tints,
                    wanted,
                    whole,
                    &mut scratch,
                )
                .expect("it fits the budget");
                let lights: Vec<MeshBuffer> = greys
                    .iter()
                    .map(|grey| {
                        draw_mesh_over(
                            &three_inputs(
                                &positions,
                                &values,
                                &triangles,
                                grey.as_ref(),
                                bits,
                                rule,
                            ),
                            wanted,
                            whole,
                            &mut scratch,
                        )
                        .expect("it fits the budget")
                    })
                    .collect();
                let (x0, y0, width, height) = (
                    lights[0].coverage.x0,
                    lights[0].coverage.y0,
                    lights[0].coverage.width,
                    lights[0].coverage.height,
                );
                assert_eq!(
                    (
                        tinted.coverage.x0,
                        tinted.coverage.y0,
                        tinted.coverage.width,
                        tinted.coverage.height
                    ),
                    (x0, y0, width, height),
                    "{what}: the region"
                );
                assert_eq!(tinted.channels, 4, "{what}");
                assert_eq!(
                    tinted.tints.len(),
                    (width * height) as usize * 5,
                    "{what}: four tints and a painted byte a pixel"
                );
                let mut painted = 0;
                for y in y0..y0 + height as i32 {
                    for x in x0..x0 + width as i32 {
                        assert_eq!(
                            tinted.coverage.at(x, y),
                            lights[0].coverage.at(x, y),
                            "{what}: the coverage at ({x}, {y})"
                        );
                        let light: Vec<Option<Color>> =
                            lights.iter().map(|light| light.at(x, y)).collect();
                        match tinted.at(x, y) {
                            None => assert!(
                                light.iter().all(Option::is_none),
                                "{what}: ({x}, {y}) is painted in light alone"
                            ),
                            Some(got) => {
                                painted += 1;
                                let want: Vec<u8> = light
                                    .iter()
                                    .map(|colour| colour.expect("painted in light too").r)
                                    .chain([77])
                                    .collect();
                                assert_eq!(got, want.as_slice(), "{what}: at ({x}, {y})");
                            }
                        }
                    }
                }
                assert!(painted > 60, "{what}: the mesh painted {painted} pixels");
            }
        }
    }
}
