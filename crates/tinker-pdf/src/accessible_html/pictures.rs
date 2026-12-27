//! The pictures of the figures: where on its page a figure is, and that part of the
//! page drawn.
//!
//! A figure is whatever its page draws of it, an image, lines and letters among it, so
//! its picture is a part of the page as it is rendered and no image of the file. The
//! HTML is written first, with a mark where each picture goes, and then each page that
//! has any is rendered once, the part of it that they are in.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use tinker_pdf_cos::pages::Rect;
use tinker_pdf_cos::ObjRef;
use tinker_pdf_filters::{
    jpeg_encode, png_encode, JpegHuffman, JpegOptions, JpegPreset, JpegQuantisation, JpegSampling,
    JpegSource, JpegSourceColour, PngColour, PngSource,
};

use super::plan::Stand;
use crate::analysis::{part_boxes, pixel_box, PagePart};
use crate::export::tagged::Sheets;
use crate::export::text::Atom;
use crate::structure::{streams_alone, Places, StructElement, StructKid};
use crate::svg_out::base64;
use crate::{Document, Page, PixelFormat, PixelRegion, RenderOptions};

/// A box, in the default user space of its page: left, bottom, right and top.
pub(super) type Box4 = [f64; 4];

/// A place on a page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Spot {
    pub(super) page: u32,
    pub(super) rect: Box4,
    /// Whether an annotation draws any of it.
    pub(super) annotated: bool,
}

/// A picture that the HTML has a place for.
#[derive(Clone, Debug, PartialEq)]
struct Wanted {
    page: u32,
    region: PixelRegion,
    annotated: bool,
}

/// The pictures, as places are found for them.
pub(super) struct Pictures<'a> {
    document: &'a Document,
    places: &'a Places,
    objects: Arc<BTreeSet<ObjRef>>,
    options: RenderOptions,
    /// Where the parts of each page are drawn that was asked for one.
    drawn: BTreeMap<u32, PageBoxes>,
    /// The page last asked for.
    page: Option<Page>,
    wanted: Vec<Wanted>,
}

/// Where a page draws what the elements hold: the sequences by their places in the
/// tree's order, and the forms that are held whole.
#[derive(Default)]
struct PageBoxes {
    places: BTreeMap<u32, Box4>,
    forms: BTreeMap<ObjRef, Box4>,
}

fn round(a: Box4, b: Box4) -> Box4 {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

impl<'a> Pictures<'a> {
    /// None yet, of `document` at `dpi` pixels an inch. Its elements claim what `places`
    /// has, and hold `objects` whole.
    pub(super) fn of(
        document: &'a Document,
        places: &'a Places,
        objects: Arc<BTreeSet<ObjRef>>,
        dpi: f64,
    ) -> Pictures<'a> {
        Pictures {
            document,
            places,
            objects,
            options: RenderOptions {
                annotations: false,
                format: PixelFormat::Rgb8,
                ..RenderOptions::at_dpi(dpi)
            },
            drawn: BTreeMap::new(),
            page: None,
            wanted: Vec::new(),
        }
    }

    fn page(&mut self, number: u32) -> Option<&Page> {
        if self.page.as_ref().is_none_or(|page| page.index() != number) {
            self.page = self.document.page(number);
        }
        self.page.as_ref()
    }

    /// Where `element` is that says it is in `stated` (14.8.5.4.3), on `page`: nowhere
    /// where that has no area on the page.
    pub(super) fn stated(&mut self, stated: Box4, page: u32) -> Option<Spot> {
        let (x0, y0, x1, y1) = self.page(page)?.crop_box();
        let [left, bottom, right, top] = stated;
        let is_seen = left.max(x0) < right.min(x1) && bottom.max(y0) < top.min(y1);
        is_seen.then_some(Spot {
            page,
            rect: stated,
            annotated: false,
        })
    }

    /// Where the pages draw what `element` holds, on the first page that has any of it,
    /// but for its caption and whatever else in it is a text of its own, where there is
    /// more; `on` is the page of an object that it holds whole and that says none itself.
    pub(super) fn drawn(
        &mut self,
        element: &StructElement,
        on: Option<u32>,
        sheets: &Sheets<'_>,
    ) -> Option<Spot> {
        let mut without = |texts: bool| {
            let mut spot: Option<Spot> = None;
            self.each(element, (on, texts), sheets, &mut |own| match &mut spot {
                None => spot = Some(own),
                Some(spot) if spot.page == own.page => {
                    spot.rect = round(spot.rect, own.rect);
                    spot.annotated |= own.annotated;
                }
                Some(_) => {}
            });
            spot
        };
        without(true).or_else(|| without(false))
    }

    fn each(
        &mut self,
        element: &StructElement,
        (on, without_texts): (Option<u32>, bool),
        sheets: &Sheets<'_>,
        found: &mut dyn FnMut(Spot),
    ) {
        let on = element.page.or(on);
        for kid in &element.kids {
            match kid {
                StructKid::Element(inner) => {
                    let is_text = Stand::of(&inner.standard_type) == Stand::Block;
                    if !(is_text && without_texts) {
                        self.each(inner, (on, without_texts), sheets, found);
                    }
                }
                StructKid::Content {
                    page, stream_owner, ..
                } => {
                    let page = page.or(self.places.unpaged());
                    if let Some(annotation) = stream_owner {
                        self.annotation(*annotation, page.or(on)).map(&mut *found);
                        continue;
                    }
                    let place = self.places.at(kid).zip(page);
                    let rect = place.and_then(|(place, page)| {
                        let rect = self.boxes(page).places.get(&place.at).copied();
                        rect.map(|rect| (page, rect))
                    });
                    if let Some((page, rect)) = rect {
                        found(Spot {
                            page,
                            rect,
                            annotated: false,
                        });
                    }
                }
                StructKid::Object(object) => {
                    let page = on.or(self.places.unpaged());
                    let mut any = false;
                    for drawing in sheets.objects.of(*object, page) {
                        let image = sheets.drawn.images.get(drawing);
                        let rect = sheets.drawn.bounds(Atom::Image(drawing));
                        if let Some((image, (x0, y0, x1, y1))) = image.zip(rect) {
                            any = true;
                            found(Spot {
                                page: image.at.page,
                                rect: [x0, y0, x1, y1],
                                annotated: false,
                            });
                        }
                    }
                    let form = page.and_then(|page| {
                        let rect = self.boxes(page).forms.get(object).copied();
                        rect.map(|rect| (page, rect))
                    });
                    if let Some((page, rect)) = form {
                        found(Spot {
                            page,
                            rect,
                            annotated: false,
                        });
                    } else if !any {
                        self.annotation(*object, page).map(&mut *found);
                    }
                }
            }
        }
    }

    /// Where the annotation `object` is, on its own page or on `page`.
    fn annotation(&mut self, object: ObjRef, page: Option<u32>) -> Option<Spot> {
        let doc = self.document.inner.as_ref();
        let held = doc.get(object).ok()?;
        let dict = held.as_dict()?;
        // Each annotation has a subtype, and no XObject its rectangle (Table 164).
        dict.get(doc.intern(b"Subtype"))?;
        let rect = Rect::read(doc, dict, doc.intern(b"Rect")).filter(|rect| !rect.is_empty())?;
        Some(Spot {
            page: page?,
            rect: [rect.x0, rect.y0, rect.x1, rect.y1],
            annotated: true,
        })
    }

    /// Where the parts of the page `number` are drawn.
    fn boxes(&mut self, number: u32) -> &PageBoxes {
        if !self.drawn.contains_key(&number) {
            let objects = Arc::clone(&self.objects);
            let options = self.options.clone();
            let parts = self
                .page(number)
                .map(|page| part_boxes(page, &options, &objects));
            let parts = parts.unwrap_or_default();
            let sequences = parts.keys().filter_map(|part| match part {
                PagePart::Sequence(stream, mcid) => Some((*mcid, *stream)),
                PagePart::Form(_) => None,
            });
            let alone = streams_alone(sequences);
            let mut boxes = PageBoxes::default();
            for (part, rect) in parts {
                match part {
                    PagePart::Sequence(stream, mcid) => {
                        if let Some(place) = self.places.of(number, stream, mcid, &alone) {
                            let own = boxes.places.entry(place.at).or_insert(rect);
                            *own = round(*own, rect);
                        }
                    }
                    PagePart::Form(form) => {
                        boxes.forms.insert(form, rect);
                    }
                }
            }
            self.drawn.insert(number, boxes);
        }
        self.drawn.entry(number).or_default()
    }

    /// Asks for the picture of what is at `spot`: its number, and how large it is in the
    /// pixels of CSS, 96 to an inch.
    pub(super) fn want(&mut self, spot: Spot) -> Option<(usize, u32, u32)> {
        let options = self.options.clone();
        let page = self.page(spot.page)?;
        let region = pixel_box(page, &options, spot.rect.into());
        let (_, applied) = page.scales(&options);
        if region.width == 0 || region.height == 0 || !(applied.is_finite() && applied > 0.0) {
            return None;
        }
        // `as` from a float saturates.
        let side =
            |pixels: u32| (f64::from(pixels) / applied * 96.0 / 72.0).round().max(1.0) as u32;
        let sides = (side(region.width), side(region.height));
        self.wanted.push(Wanted {
            page: spot.page,
            region,
            annotated: spot.annotated,
        });
        Some((self.wanted.len() - 1, sides.0, sides.1))
    }

    /// The pictures that were asked for, each as an address that holds it, and those
    /// after which `most` bytes of them were written, or that would pass it, as none.
    ///
    /// A picture costs its bytes, and at least one for every four of its pixels, which is
    /// what drawing it takes.
    pub(super) fn written(self, most: usize) -> Vec<Option<String>> {
        let mut out: Vec<Option<String>> = vec![None; self.wanted.len()];
        let mut left = most;
        let mut pages: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        for (at, wanted) in self.wanted.iter().enumerate() {
            pages.entry(wanted.page).or_default().push(at);
        }
        for (number, places) in pages {
            let wanted = || {
                places
                    .iter()
                    .filter_map(|at| Some((*at, self.wanted.get(*at)?)))
            };
            let whole = wanted().map(|(_, own)| own.region).reduce(both);
            let Some((page, whole)) = self.document.page(number).zip(whole).filter(|_| left > 0)
            else {
                continue;
            };
            let bitmap = page.render(&RenderOptions {
                region: Some(whole),
                annotations: wanted().any(|(_, own)| own.annotated),
                ..self.options.clone()
            });
            for (at, own) in wanted() {
                let pixels = u64::from(own.region.width) * u64::from(own.region.height);
                let least = usize::try_from(pixels / 4).unwrap_or(usize::MAX);
                let Some(rest) = left.checked_sub(least) else {
                    continue;
                };
                left = rest;
                let start = (own.region.y - whole.y) as usize * bitmap.stride
                    + (own.region.x - whole.x) as usize * 3;
                let samples = bitmap.data.get(start..).unwrap_or_default();
                let sides = (own.region.width, own.region.height);
                let Some(address) = coded(sides, bitmap.stride, samples) else {
                    continue;
                };
                if let Some(rest) = left.checked_sub(address.len().saturating_sub(least)) {
                    left = rest;
                    if let Some(slot) = out.get_mut(at) {
                        *slot = Some(address);
                    }
                }
            }
        }
        out
    }
}

/// The picture that is `sides` large and whose rows of red, green and blue are `stride`
/// bytes apart in `samples`, as an address that holds it: a PNG, which is its pixels, or
/// a JPEG where those make nothing smaller, as a photograph's do.
fn coded((width, height): (u32, u32), stride: usize, samples: &[u8]) -> Option<String> {
    let png = png_encode(&PngSource {
        width,
        height,
        colour: PngColour::Rgb,
        stride,
        data: samples,
    });
    let png = png.ok()?;
    let half = u64::from(width) * u64::from(height) * 3 / 2;
    let jpeg = (png.len() as u64 > half).then(|| {
        let source = JpegSource {
            width,
            height,
            colour: JpegSourceColour::Rgb,
            stride,
            data: samples,
        };
        let options = JpegOptions {
            quantisation: JpegQuantisation::Preset(JpegPreset::AnnexKQuartered),
            sampling: JpegSampling::FourFourFour,
            huffman: JpegHuffman::Optimised,
            ..JpegOptions::default()
        };
        jpeg_encode(&source, &options).ok()
    });
    let jpeg = jpeg.flatten().filter(|jpeg| jpeg.len() < png.len());
    let (kind, bytes) = jpeg.map_or(("png", png), |jpeg| ("jpeg", jpeg));
    Some(format!("data:image/{kind};base64,{}", base64(&bytes)))
}

/// The smallest region that has both.
fn both(a: PixelRegion, b: PixelRegion) -> PixelRegion {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    let right = a.x.saturating_add(a.width).max(b.x.saturating_add(b.width));
    let foot =
        a.y.saturating_add(a.height)
            .max(b.y.saturating_add(b.height));
    PixelRegion::new(x, y, right - x, foot - y)
}
