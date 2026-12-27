//! A page rendered in bands into a sink (RC-16.3;
//! `docs/design/banded-output.md`): [`Page::render_into`] and
//! [`DisplayList::render_into`] draw a page's rows a band at a time, each band
//! a region of the page in its one frame (ruling 5), and hand each to a
//! [`BandSink`] the moment it is drawn, keeping none; [`PngSink`] writes a
//! PNG as the bands arrive, through `tinker_pdf_filters::PngWriter`.
//!
//! # How a band is drawn
//!
//! Each band replays the page's display list as a region render, as
//! [`DisplayList::render`] draws a band of a page on threads: the list's
//! caches shared, the renderer's own for the band, the cuts kept out of every
//! run of image draws ([`DisplayList::image_runs`]) and each band's warnings
//! stamped with the ordinal of the call that met them, so they merge into
//! the list the page drawn whole reports ([`super::merged`]). A page the list
//! cannot replay band by band — one it does not retain, one whose recorded
//! parts do not replay alike, or one drawing the artwork of a 3D annotation — is
//! drawn whole, as [`DisplayList::render`] draws it, and handed over in bands of
//! its rows.

use std::borrow::Cow;
use std::io::{self, Write};
use std::sync::{Arc, OnceLock};

use tinker_pdf_filters::{png_with_profile, PngColour, PngLayout, PngRows, PngWriter};
use tinker_pdf_raster::toolbox::{self, Layout};

use super::{bands_of, merged, BandMet, DisplayList, Stamping, Stamps};
use crate::annots::Kinds;
use crate::optional::OptionalContent;
use crate::{
    handed_back, simulates_overprint, stats, BitmapSpace, Page, Parallelism, PixelFormat,
    PixelRegion, RenderOptions, RenderWarning, Stats, View,
};

/// The rows of a band when the caller asks for none (zero): at 300 dpi an
/// A4 page's 3 509 rows in fourteen bands.
///
/// How much a program has to hold of a page that is drawn in the bands nobody chose:
///
/// ```
/// use tinker_pdf::DEFAULT_BAND_ROWS;
///
/// let (width, height) = (2480usize, 3508usize); // An A4 page at 300 dots an inch.
/// let band = width * 3 * DEFAULT_BAND_ROWS as usize;
/// assert!(band * 13 < width * 3 * height);
/// ```
pub const DEFAULT_BAND_ROWS: u32 = 256;

/// The most pixels a side of a page rendered in bands may have: 134 217 727,
/// `i32::MAX / 16`, the farthest device row the filler reaches, counting its
/// sixteen sub-scanlines a row in 32 bits. A render in bands draws the page at
/// the asked scale whatever its area, as no band holds the page; a page whose
/// side would pass this at that scale is scaled down to fit, keeping its
/// aspect, and says so with `RenderWarning::PageScaledDown`, as a render
/// drawn whole does past `MAX_PAGE_PIXELS`. It is under PNG's own limit,
/// `2^31 − 1` (ISO/IEC 15948 11.2.2), and the Netpbm family states none, so
/// every sink draws one page.
///
/// Whether a banner can be drawn at all, before it is begun:
///
/// ```
/// use tinker_pdf::MAX_BANDED_SIDE;
///
/// let pixels = |metres: f64, dpi: f64| metres / 0.0254 * dpi;
/// assert!(pixels(100.0, 1200.0) < f64::from(MAX_BANDED_SIDE));
/// ```
pub const MAX_BANDED_SIDE: u32 = (i32::MAX / 16) as u32;

/// **Where a page rendered in bands goes** ([`Page::render_into`]): told the
/// page's size and layout, then handed each band as soon as it is drawn, top
/// to bottom, every row of the page in exactly one band, then told it has
/// had the last.
///
/// A band's rows are the render's, gone when the call returns: a sink keeps
/// what it needs of them and nothing else. An error a sink returns stops the
/// render at once, and the sink is not told [`BandSink::end`].
///
/// How dark a large page is, from its bands as they come, none of which is kept:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use std::io;
///
/// use tinker_pdf::{Band, BandSink, BandedPage, PixelFormat, RenderOptions};
///
/// #[derive(Default)]
/// struct Darkness {
///     ink: u64,
///     row: usize,
/// }
///
/// impl BandSink for Darkness {
///     fn begin(&mut self, page: &BandedPage) -> io::Result<()> {
///         self.row = page.width as usize;
///         Ok(())
///     }
///
///     fn band(&mut self, band: &Band<'_>) -> io::Result<()> {
///         let rows = band.data.chunks(band.stride).take(band.rows as usize);
///         self.ink += rows
///             .flat_map(|row| &row[..self.row])
///             .map(|&grey| u64::from(255 - grey))
///             .sum::<u64>();
///         Ok(())
///     }
///
///     fn end(&mut self) -> io::Result<()> {
///         Ok(())
///     }
/// }
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 50 100 re f"));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let options = RenderOptions { format: PixelFormat::Gray8, ..RenderOptions::default() };
/// let mut darkness = Darkness::default();
/// page.render_into(&options, 16, &mut darkness)?;
/// assert_eq!(darkness.ink, 50 * 100 * 255);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub trait BandSink {
    /// The page the bands will make up.
    ///
    /// # Errors
    /// Whatever the sink cannot write the page as; the render stops.
    fn begin(&mut self, page: &BandedPage) -> io::Result<()>;
    /// The next band.
    ///
    /// # Errors
    /// Whatever the sink cannot write; the render stops.
    fn band(&mut self, band: &Band<'_>) -> io::Result<()>;
    /// The last band has been handed over.
    ///
    /// # Errors
    /// Whatever the sink cannot finish.
    fn end(&mut self) -> io::Result<()>;
}

/// The page a [`BandSink`] is about to be handed: the view a render with the
/// same options draws — the page, or the region asked for — and the layout
/// its bands come in, which is the bitmap's a whole render hands back.
///
/// The first lines of a file for a picture whose rows have yet to come:
///
/// ```
/// use std::io::{self, Write};
///
/// use tinker_pdf::{Band, BandSink, BandedPage};
/// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions};
///
/// /// A PPM file, of a page that is asked for in its three colours.
/// struct Ppm(Vec<u8>);
///
/// impl BandSink for Ppm {
///     fn begin(&mut self, page: &BandedPage) -> io::Result<()> {
///         write!(self.0, "P6\n{} {}\n255\n", page.width, page.height)
///     }
/// #     fn band(&mut self, band: &Band<'_>) -> io::Result<()> {
/// #         self.0.write_all(band.data)
/// #     }
/// #     fn end(&mut self) -> io::Result<()> {
/// #         Ok(())
/// #     }
///     // `band` and `end` as they are.
/// }
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let mut file = Ppm(Vec::new());
/// page.render_into(&RenderOptions::default(), 0, &mut file)?;
/// assert!(file.0.starts_with(b"P6\n200 100\n255\n"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct BandedPage {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels: the rows the bands hold in all.
    pub height: u32,
    /// Where the view's left edge stands in the page's pixels: 0 for the
    /// page, the region's `x` for a region.
    pub left: u32,
    /// Where its top row stands: the first band's [`Band::top`].
    pub top: u32,
    /// How the bands store their pixels: the format [`Page::render`] hands
    /// back for the same options.
    pub format: PixelFormat,
    /// Whether each colour component has been multiplied by its alpha
    /// ([`RenderOptions::premultiplied`] on a format with one).
    pub premultiplied: bool,
    /// What the colour components are ([`crate::Bitmap::space`]).
    pub space: BitmapSpace,
}

/// One band: rows `top .. top + rows` of the page, `stride` bytes apart.
///
/// Which rows of a page each band has, for a program that sends them out of order:
///
/// ```
/// # use std::io;
/// # use tinker_pdf::{BandSink, BandedPage, Document, DocumentBuilder, RenderOptions};
/// use tinker_pdf::Band;
///
/// # struct Sent(Vec<std::ops::Range<u32>>);
/// fn rows(band: &Band<'_>) -> std::ops::Range<u32> {
///     band.top..band.top + band.rows
/// }
///
/// # impl BandSink for Sent {
/// #     fn begin(&mut self, _: &BandedPage) -> io::Result<()> {
/// #         Ok(())
/// #     }
/// #     fn band(&mut self, band: &Band<'_>) -> io::Result<()> {
/// #         self.0.push(rows(band));
/// #         Ok(())
/// #     }
/// #     fn end(&mut self) -> io::Result<()> {
/// #         Ok(())
/// #     }
/// # }
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// # let mut sink = Sent(Vec::new());
/// page.render_into(&RenderOptions::default(), 40, &mut sink)?;
/// assert_eq!(sink.0, [0..40, 40..80, 80..100]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct Band<'a> {
    /// The page row the band's first row is.
    pub top: u32,
    /// How many rows it holds: the rows asked for, more where a run of
    /// images would have been cut, or what the view has left.
    pub rows: u32,
    /// Bytes from the start of one row to the start of the next.
    pub stride: usize,
    /// The rows.
    pub data: &'a [u8],
}

/// What a render in bands reports once its sink has had the last band: what
/// the bitmap of the same render drawn whole carries.
///
/// What a render has to say once its last band is out:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::{BandedRender, PngSink, RenderOptions};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"20 20 60 60 re f /Missing Do"));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let mut file = PngSink::new(Vec::new());
/// let options = RenderOptions { stats: true, ..RenderOptions::default() };
/// let done: BandedRender = page.render_into(&options, 32, &mut file)?;
/// assert_eq!(done.warnings.len(), page.render(&options).warnings.len());
/// assert_eq!(done.stats.map(|stats| stats.pixels_rendered), Some(200 * 100));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct BandedRender {
    /// What the renderer could not do exactly (ruling 2), as the page drawn
    /// whole reports it.
    pub warnings: Vec<RenderWarning>,
    /// What the render counted, when [`RenderOptions::stats`] asked.
    pub stats: Option<Stats>,
}

impl Page {
    /// **The page rendered in bands into `sink`**
    /// (`docs/design/banded-output.md`): each band `rows` rows of the view —
    /// the page, or [`RenderOptions::region`] — drawn as a region of the page
    /// and handed to the sink as soon as it is drawn, so a render holds one
    /// band and what the sink keeps rather than the page. The rows of every
    /// band but the last are `rows`, or [`DEFAULT_BAND_ROWS`] for zero, more
    /// where a cut would fall inside a run of image draws and moves past it;
    /// the last takes what is left, and a height past the view's is the
    /// view in one band.
    ///
    /// The page is recorded once for the call, as [`Page::render`] records a
    /// page it draws in bands, and every other option applies as it does
    /// there; the bands are drawn one after another on the caller whatever
    /// [`RenderOptions::parallelism`] asks. The bands make up, byte for byte,
    /// the bitmap [`Page::render`] hands back for the same options, and the
    /// warnings and stats it carries come back here. After the cancel token
    /// fires each band is drawn as a cancelled render draws, and every band
    /// is still handed over.
    ///
    /// **The page is held by its sides, not its area** (RC-16.5): no band
    /// holds the page, so a page whose area at the asked scale passes
    /// `MAX_PAGE_PIXELS`, which [`Page::render`] scales down to fit, is drawn
    /// here at the asked scale, each side up to [`MAX_BANDED_SIDE`]; a side
    /// past that is scaled down, keeping the page's aspect, and says so with
    /// `RenderWarning::PageScaledDown`. [`Page::pixel_size`] keeps the area's
    /// answer.
    ///
    /// # Errors
    /// The first error the sink returns, which stops the render there.
    ///
    /// A page of a large plan as a file, of which no more than a band is held:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions};
    /// use tinker_pdf::PngSink;
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"20 20 60 60 re f"));
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let options = RenderOptions::at_dpi(150.0);
    /// let mut file = PngSink::new(Vec::new()); // Or one that goes to the disk.
    /// page.render_into(&options, 64, &mut file)?;
    /// assert_eq!(Some(file.into_inner()), page.render(&options).to_png());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn render_into(
        &self,
        options: &RenderOptions,
        rows: u32,
        sink: &mut dyn BandSink,
    ) -> io::Result<BandedRender> {
        let proofed = self.proofed(options);
        let colorants = simulates_overprint(options, proofed.proof.as_ref());
        self.display_list_at(
            options.usage,
            &options.layers,
            options.magnification,
            colorants,
            proofed.proof.as_ref(),
        )
        .render_into(options, rows, sink)
    }
}

impl DisplayList {
    /// [`Page::render_into`] from this recording: each band replays the list
    /// as a region render, the list's caches shared by every band.
    ///
    /// A render the list does not draw by replaying itself — another usage,
    /// or layer options or a magnification whose states are not the list's —
    /// is drawn from the page recorded for it, as [`Page::render_into`]
    /// draws; one through another soft proof, or simulating overprint where
    /// the list carries no colorants, from the recording
    /// [`DisplayList::render`] keeps for it. A list that is not retained, a
    /// render leaving out a part recorded before one it draws on a page whose
    /// recording spent its group budget, and a page drawing the artwork of a 3D
    /// annotation are drawn whole, as [`DisplayList::render`] draws them, and
    /// handed over in bands of their rows.
    ///
    /// # Errors
    /// The first error the sink returns, which stops the render there.
    ///
    /// One recording in two sizes, neither of which is held whole:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, PngSink, RenderOptions};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"20 20 60 60 re f"));
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let list = page.display_list();
    /// let mut files = Vec::new();
    /// for dpi in [72.0, 300.0] {
    ///     let mut file = PngSink::new(Vec::new());
    ///     list.render_into(&RenderOptions::at_dpi(dpi), 0, &mut file)?;
    ///     files.push(file.into_inner());
    /// }
    /// assert!(files[0].len() < files[1].len());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn render_into(
        &self,
        options: &RenderOptions,
        rows: u32,
        sink: &mut dyn BandSink,
    ) -> io::Result<BandedRender> {
        let serial = RenderOptions {
            parallelism: Parallelism::Serial,
            ..options.clone()
        };
        if !self.is_retained() {
            return self.whole_into(&serial, rows, sink);
        }
        if options.usage != self.usage {
            return self.page.render_into(&serial, rows, sink);
        }
        let proof = self.page.proofed(options).proof;
        if proof != self.proof {
            return self
                .through(proof.as_ref())
                .render_into(options, rows, sink);
        }
        if simulates_overprint(options, proof.as_ref()) && !self.colorants {
            return self.inked().render_into(options, rows, sink);
        }
        // Another configuration, or another magnification where the list's
        // states read a `/Zoom` entry, replays the list where its states are
        // the list's, bound once here; and is drawn from the page recorded
        // for it where they are not.
        let compared =
            (options.layers != self.layers || self.magnification_moves(options)).then(|| {
                let op = self.page.render_operation(&serial, self.usage);
                let alike = self.states.get() == Some(op.optional(&self.page.doc));
                (op, alike)
            });
        if compared.as_ref().is_some_and(|(_, alike)| !alike) {
            return self.page.render_into(&serial, rows, sink);
        }
        if !self.parts_replay_alike(options) || self.takes_an_artwork(Kinds::of(options)) {
            return self.whole_into(&serial, rows, sink);
        }
        let shared = compared
            .map(|(op, _)| op.states(&self.page.doc))
            .or_else(|| {
                (!options.layers.overrides.is_empty()).then(|| {
                    self.page
                        .render_operation(&serial, self.usage)
                        .states(&self.page.doc)
                })
            });
        self.replayed_into(options, rows, shared.as_ref(), sink)
    }

    /// The list replayed a band at a time into `sink`: each band a region of
    /// the page in its one frame, its warnings stamped by the call that met
    /// them and merged into the page's, and handed over as soon as it is
    /// drawn.
    fn replayed_into(
        &self,
        options: &RenderOptions,
        rows: u32,
        shared: Option<&Arc<OnceLock<OptionalContent>>>,
        sink: &mut dyn BandSink,
    ) -> io::Result<BandedRender> {
        let page = &self.page;
        // Held by each side, not by its area: no band holds the page.
        let sheet = page.sheet().in_bands();
        let View {
            scale,
            applied,
            full_width,
            full_height,
            view,
            asked,
        } = sheet.view(options, None);
        if view.width == 0 || view.height == 0 {
            let serial = RenderOptions {
                parallelism: Parallelism::Serial,
                ..options.clone()
            };
            return self.whole_into(&serial, rows, sink);
        }
        let format = handed_back(options, self.proof.as_ref());
        sink.begin(&banded_page(options, view, format))?;
        let base = sheet.base_at(applied);
        let runs = self.image_runs(options, &base, (full_width, full_height));
        let bands = bands_of(view, &band_cuts(&runs, view, rows));
        let work = stats::tally(options.stats);
        // One simulation of overprint for every band, made once, its plates
        // planned for the page at the size the bands draw it.
        let simulation = simulates_overprint(options, self.proof.as_ref())
            .then(|| page.simulation_sized((full_width, full_height), options.format));
        let mut parts = Vec::with_capacity(bands.len());
        for (index, band) in bands.iter().enumerate() {
            let mut op = page.operation(
                work.clone(),
                self.usage,
                &options.layers,
                options.magnification,
            );
            if let Some(states) = shared {
                op = op.sharing(Arc::clone(states));
            }
            let resources = self.resources.for_operation(op);
            let band_options = RenderOptions {
                region: Some(*band),
                parallelism: Parallelism::Serial,
                ..options.clone()
            };
            // Every band replays the same calls and answers them alike, so
            // the first band's draws are the page's, counted once.
            let draws = if index == 0 {
                stats::Draws::Counted
            } else {
                stats::Draws::Elsewhere
            };
            let mut stamps = Stamps::default();
            let layer = page.draw_layer_on(
                sheet,
                &band_options,
                None,
                &resources,
                draws,
                simulation.clone(),
                |renderer, resources| {
                    let mut stamping = Stamping {
                        renderer,
                        resources,
                        ordinal: 0,
                        stamps: Stamps::default(),
                    };
                    self.replay_onto(options, &mut stamping, resources);
                    stamps = stamping.stamps;
                },
            );
            sink.band(&Band {
                top: band.y,
                rows: band.height,
                stride: layer.pixels.stride,
                data: &layer.pixels.data,
            })?;
            parts.push(BandMet {
                met: layer.met,
                stamps,
            });
        }
        sink.end()?;
        let warnings = merged(
            &parts,
            (applied < scale).then_some((scale, applied)),
            asked
                .filter(|requested| *requested != view)
                .map(|requested| (requested, view)),
        );
        Ok(BandedRender {
            warnings,
            stats: work.as_ref().map(|work| work.stats()),
        })
    }

    /// The view drawn whole, as [`DisplayList::render`] draws it with
    /// `serial`, and handed to `sink` in bands of `rows` of its rows.
    fn whole_into(
        &self,
        serial: &RenderOptions,
        rows: u32,
        sink: &mut dyn BandSink,
    ) -> io::Result<BandedRender> {
        let bitmap = self.render(serial);
        let view = self.page.view(serial, None).view;
        sink.begin(&BandedPage {
            width: bitmap.width,
            height: bitmap.height,
            left: view.x,
            top: view.y,
            format: bitmap.format,
            premultiplied: bitmap.premultiplied,
            space: bitmap.space.clone(),
        })?;
        let rows = if rows == 0 { DEFAULT_BAND_ROWS } else { rows };
        let mut first = 0u32;
        while first < bitmap.height {
            let count = rows.min(bitmap.height - first);
            let start = (first as usize).saturating_mul(bitmap.stride);
            let end = start
                .saturating_add((count as usize).saturating_mul(bitmap.stride))
                .min(bitmap.data.len());
            sink.band(&Band {
                top: view.y.saturating_add(first),
                rows: count,
                stride: bitmap.stride,
                data: bitmap.data.get(start..end).unwrap_or(&[]),
            })?;
            first += count;
        }
        sink.end()?;
        Ok(BandedRender {
            warnings: bitmap.warnings,
            stats: bitmap.stats,
        })
    }
}

/// The page a render of `options` hands its sink: `view` in `format`, the
/// format handed back, premultiplied where the options ask and it has an
/// alpha, and its components a destination's device values or what the
/// format holds.
fn banded_page(options: &RenderOptions, view: PixelRegion, format: PixelFormat) -> BandedPage {
    BandedPage {
        width: view.width,
        height: view.height,
        left: view.x,
        top: view.y,
        format,
        premultiplied: options.premultiplied && format.has_alpha(),
        space: match &options.destination {
            Some(destination) => BitmapSpace::Device {
                data_space: destination.data_space(),
                profile: destination.shared_profile(),
            },
            None => BitmapSpace::of_format(format),
        },
    }
}

/// Where the bands of `view` are cut, `rows` rows apart (zero reads as
/// [`DEFAULT_BAND_ROWS`]): each band's nominal cut at its top plus `rows`,
/// moved to the nearest row no run of `runs` has rows on both sides of — the
/// lower of two as near — and kept below the view's end and past the band's
/// top; a cut with no such row is dropped, and the band runs to the view's
/// end. A cut is the first row of the band below it.
///
/// Parallelism's planner's rule for which rows a cut may be
/// (`docs/design/parallelism.md`, "Bands of one page"), fed this sink's rows
/// rather than an even split: a band holding a run of two image draws or
/// more grows by the run's rows, so no run is drawn on two canvases.
fn band_cuts(runs: &[(u32, u32)], view: PixelRegion, rows: u32) -> Vec<u32> {
    let rows = if rows == 0 { DEFAULT_BAND_ROWS } else { rows };
    // The rows no cut may be, as inclusive ranges, merged where they meet:
    // every row strictly inside a run.
    let mut blocked: Vec<(u32, u32)> = runs
        .iter()
        .filter(|(top, bottom)| bottom.saturating_sub(*top) >= 2)
        .map(|&(top, bottom)| (top + 1, bottom - 1))
        .collect();
    crate::sort::ascending(&mut blocked);
    let mut ranges: Vec<(u32, u32)> = Vec::with_capacity(blocked.len());
    for (from, to) in blocked {
        match ranges.last_mut() {
            Some(last) if from <= last.1.saturating_add(1) => last.1 = last.1.max(to),
            _ => ranges.push((from, to)),
        }
    }
    let inside = |row: u32| {
        let at = ranges.partition_point(|&(from, _)| from <= row);
        at.checked_sub(1)
            .and_then(|at| ranges.get(at))
            .filter(|&&(_, to)| row <= to)
            .copied()
    };
    let end = view.y.saturating_add(view.height);
    let mut placed = Vec::new();
    let mut top = view.y;
    while let Some(want) = top.checked_add(rows).filter(|&want| want < end) {
        let cut = match inside(want) {
            None => Some(want),
            Some((from, to)) => {
                let below = from.checked_sub(1).filter(|&row| row > top);
                let above = to.checked_add(1).filter(|&row| row < end);
                match (below, above) {
                    (Some(below), Some(above)) => {
                        Some(if above.abs_diff(want) < below.abs_diff(want) {
                            above
                        } else {
                            below
                        })
                    }
                    (below, above) => below.or(above),
                }
            }
        };
        let Some(cut) = cut else { break };
        placed.push(cut);
        top = cut;
    }
    placed
}

/// **A sink writing a PNG file** (ISO/IEC 15948) into `W` as the bands
/// arrive, through `tinker_pdf_filters::PngWriter`: the signature and IHDR at
/// [`BandSink::begin`], each band's IDAT chunks as they close, and the last
/// and IEND at [`BandSink::end`]. The file is [`crate::Bitmap::to_png`]'s for the
/// page the bands make up, byte for byte: each band is converted as `to_png`
/// converts a page, a pixel at a time — sixteen bits as their top bytes,
/// premultiplied colour straightened, a blue-first order red first, ink and
/// Lab as RGBA — into a copy of its rows where it converts, and the four
/// layouts PNG has are handed through as they are; a destination's grey or
/// RGB device values carry their profile in an `iCCP` chunk after IHDR. What
/// `to_png` writes no file for — plates, and a CMYK destination's values —
/// `begin` refuses, as it refuses a page with no pixels.
///
/// The writer's state is three rows, the deflater's fixed tables and the
/// chunk being filled (`docs/design/banded-output.md`). A band is handed to
/// the writer a row at a time and what each row closes is written to `W` at
/// once, so the sink holds no more than one write appends, and nothing of a
/// band but the copy of its rows a conversion makes.
///
/// A file written as it is drawn, and what became of the writer it went into:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions};
/// use tinker_pdf::{Bitmap, PngSink};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"20 20 60 60 re f"));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let mut sink = PngSink::new(Vec::new());
/// page.render_into(&RenderOptions::default(), 10, &mut sink)?;
/// let file: Vec<u8> = sink.into_inner();
/// let read = Bitmap::from_png(&file)?;
/// assert_eq!((read.width, read.height), (200, 100));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct PngSink<W: Write> {
    out: W,
    writer: Option<PngWriter>,
    /// The page `begin` was told of: each band's layout.
    page: Option<BandedPage>,
    /// What a call appends, written to `out` before it returns.
    chunks: Vec<u8>,
}

impl<W: Write> PngSink<W> {
    /// A sink writing its file into `out`.
    pub fn new(out: W) -> PngSink<W> {
        PngSink {
            out,
            writer: None,
            page: None,
            chunks: Vec::new(),
        }
    }

    /// The writer the file went into.
    pub fn into_inner(self) -> W {
        self.out
    }

    /// Writes what the last call appended to `out`.
    fn drain(&mut self) -> io::Result<()> {
        self.out.write_all(&self.chunks)?;
        self.chunks.clear();
        Ok(())
    }
}

impl<W: Write> core::fmt::Debug for PngSink<W> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("PngSink")
            .field("page", &self.page)
            .field("writing", &self.writer.is_some())
            .finish_non_exhaustive()
    }
}

impl<W: Write> BandSink for PngSink<W> {
    fn begin(&mut self, page: &BandedPage) -> io::Result<()> {
        let colour = png_colour(page.format)
            .ok_or_else(|| refused("plates carry tints of colorants and no light to write"))?;
        if matches!(&page.space, BitmapSpace::Device { data_space, .. } if data_space == b"CMYK") {
            return Err(refused(
                "PNG has no colour type for a CMYK destination's values",
            ));
        }
        let layout = PngLayout {
            width: page.width,
            height: page.height,
            colour,
        };
        let writer = PngWriter::new(&layout, &mut self.chunks).map_err(refused)?;
        if let BitmapSpace::Device { profile, .. } = &page.space {
            self.chunks = png_with_profile(&self.chunks, b"ICC profile", profile)
                .ok_or_else(|| refused("the profile's chunk could not be written"))?;
        }
        self.drain()?;
        self.writer = Some(writer);
        self.page = Some(page.clone());
        Ok(())
    }

    fn band(&mut self, band: &Band<'_>) -> io::Result<()> {
        let (Some(writer), Some(page)) = (self.writer.as_mut(), self.page.as_ref()) else {
            return Err(refused("a band before the page began"));
        };
        let layout = Layout {
            format: page.format,
            width: page.width,
            height: band.rows,
            stride: band.stride,
            premultiplied: page.premultiplied,
        };
        let (stride, data) = png_rows(&layout, band.data)
            .ok_or_else(|| refused("the band does not hold the rows it says"))?;
        // A row at a time, each row's closed chunks written out before the
        // next: so what the sink holds is what one write appends, never a
        // band's chunks. The writer writes the same bytes whatever rows it is
        // handed at once.
        for row in 0..band.rows as usize {
            let at = row.saturating_mul(stride);
            writer
                .rows(
                    &PngRows {
                        rows: 1,
                        stride,
                        data: data.get(at..).unwrap_or(&[]),
                    },
                    &mut self.chunks,
                )
                .map_err(refused)?;
            let (out, chunks) = (&mut self.out, &mut self.chunks);
            out.write_all(chunks)?;
            chunks.clear();
        }
        Ok(())
    }

    fn end(&mut self) -> io::Result<()> {
        let writer = self
            .writer
            .take()
            .ok_or_else(|| refused("the end of a page that did not begin"))?;
        writer.finish(&mut self.chunks).map_err(refused)?;
        self.page = None;
        self.drain()?;
        self.out.flush()
    }
}

/// An error a sink returns for a page or a band it cannot write.
fn refused(reason: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, reason)
}

/// The colour type a page of `format` is written as, `to_png`'s table:
/// grey and grey with alpha, RGB for the opaque light orders, RGBA for the
/// others; `None` for plates.
fn png_colour(format: PixelFormat) -> Option<PngColour> {
    Some(match format.narrow() {
        PixelFormat::Gray8 => PngColour::Grey,
        PixelFormat::GrayA8 => PngColour::GreyAlpha,
        PixelFormat::Rgb8 | PixelFormat::Bgr8 => PngColour::Rgb,
        PixelFormat::Rgba8 | PixelFormat::Bgra8 | PixelFormat::CmykA8 | PixelFormat::LabA8 => {
            PngColour::Rgba
        }
        _ => return None,
    })
}

/// A band's rows as the PNG holds them, and their stride: sixteen bits as
/// their top bytes, then, as `to_png` writes a page, the rows as they stand
/// where they are one of PNG's layouts straight, and otherwise straightened,
/// reordered or converted to that layout a pixel at a time. `None` where the
/// rows are not a picture.
fn png_rows<'a>(layout: &Layout, data: &'a [u8]) -> Option<(usize, Cow<'a, [u8]>)> {
    if layout.format.is_wide() {
        let (narrow, bytes) = crate::netpbm::top_bytes(layout, data)?;
        let (stride, rows) = png_rows(&narrow, &bytes)?;
        return Some((stride, Cow::Owned(rows.into_owned())));
    }
    let target = match png_colour(layout.format)? {
        PngColour::Grey => PixelFormat::Gray8,
        PngColour::GreyAlpha => PixelFormat::GrayA8,
        PngColour::Rgb => PixelFormat::Rgb8,
        PngColour::Rgba => PixelFormat::Rgba8,
    };
    if !layout.is_picture(data.len()) {
        return None;
    }
    if layout.format == target && !(layout.premultiplied && layout.format.has_alpha()) {
        return Some((layout.stride, Cow::Borrowed(data)));
    }
    let (made, bytes) = toolbox::convert(layout, data, target, false)?;
    Some((made.stride, Cow::Owned(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(y: u32, height: u32) -> PixelRegion {
        PixelRegion::new(0, y, 10, height)
    }

    /// With no run in the way every band but the last is `rows` rows, the
    /// last takes what is left, and zero reads as the default.
    #[test]
    fn bands_are_the_rows_asked_for_and_the_last_takes_the_rest() {
        assert_eq!(band_cuts(&[], view(0, 100), 37), vec![37, 74]);
        assert_eq!(band_cuts(&[], view(5, 100), 37), vec![42, 79]);
        assert_eq!(band_cuts(&[], view(0, 74), 37), vec![37]);
        assert_eq!(band_cuts(&[], view(0, 36), 37), Vec::<u32>::new());
        assert_eq!(band_cuts(&[], view(0, 3), 1), vec![1, 2]);
        assert_eq!(band_cuts(&[], view(0, 600), 0), vec![256, 512]);
    }

    /// A cut that would fall inside a run of image draws moves to the
    /// nearest row the run leaves, the lower of two as near; a band that
    /// cannot be cut runs to the view's end.
    #[test]
    fn a_cut_inside_a_run_moves_past_it() {
        // A run on rows 30..50: a cut at 37 moves up to 30, the nearer.
        assert_eq!(band_cuts(&[(30, 50)], view(0, 100), 37), vec![30, 67]);
        // On rows 20..45: 45 is nearer than 20.
        assert_eq!(band_cuts(&[(20, 45)], view(0, 100), 37), vec![45, 82]);
        // Equally near, the lower: rows 27..47 around 37.
        assert_eq!(band_cuts(&[(27, 47)], view(0, 100), 37), vec![27, 64]);
        // A run from the band's top can only be cut after.
        assert_eq!(band_cuts(&[(0, 60)], view(0, 100), 37), vec![60, 97]);
        // A run to the view's end leaves the band to run there.
        assert_eq!(band_cuts(&[(20, 100)], view(0, 100), 37), vec![20]);
        assert_eq!(band_cuts(&[(0, 100)], view(0, 100), 37), Vec::<u32>::new());
        // A run of one row constrains nothing.
        assert_eq!(band_cuts(&[(36, 37)], view(0, 100), 37), vec![37, 74]);
    }
}
