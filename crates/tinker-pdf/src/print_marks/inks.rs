//! The inks a page is printed with, which are the ones its colour bars are in.

use std::sync::Arc;

use tinker_pdf_content::{
    interpret, ColorantKind, Device, Glyph, GraphicsState, Matrix, TextRenderMode,
};
use tinker_pdf_cos::pages::Page as CosPage;
use tinker_pdf_cos::CosDocument;
use tinker_pdf_raster::canvas::rgb_to_cmyk;

use super::plan::Bounds;
use crate::fonts::Faces;
use crate::separations::{defined_on_page, SpotDefinition, PROCESS_COLORANTS};
use crate::{
    Document, PixelRegion, RenderOptions, RenderWarning, SeparationOptions, SpotColorant, Usage,
};

/// How many pixels the longer side of a page is drawn at to see which inks it has:
/// enough that no line is lost, since one is drawn most of a pixel wide at any size.
const SIDE: f64 = 1024.0;

/// An ink of a page.
#[derive(Clone, Debug)]
pub(super) enum Ink {
    /// One of the four that a CMYK device has, by its place among them.
    Process(usize),
    /// Another, and where the page says what it looks like.
    Spot(Vec<u8>, SpotDefinition),
}

impl Ink {
    pub(super) fn name(&self) -> &[u8] {
        match self {
            Ink::Process(place) => PROCESS_COLORANTS.get(*place).copied().unwrap_or(b"Black"),
            Ink::Spot(name, _) => name,
        }
    }
}

/// The inks that a print of page `index` of `view` has something in within `cut`, a
/// box of the page as it is shown, in points: the process colorants in their order,
/// and the spots in the order the page names them.
///
/// They are read off the page's plates ([`crate::Page::separations`]), so that an ink
/// that the page only names is none of its own, and one that an image or a shading
/// has is. Text that no face at hand draws has the ink it is set in all the same.
pub(super) fn of_page(view: &Arc<CosDocument>, index: u32, cut: Bounds) -> Vec<Ink> {
    let document = Document {
        inner: Arc::clone(view).into(),
        fonts: Faces::of(None, true),
        metric_matching: true,
        outlines: Arc::default(),
        archive: None,
        gzip_layers: 0,
        late_fonts: false,
        handled_by: None,
        cache: None,
    };
    let Some(page) = document.page(index) else {
        return Vec::new();
    };
    let (width, height) = page.size();
    let longest = width.max(height);
    let scale = if longest > SIDE { SIDE / longest } else { 1.0 };
    let mut options = RenderOptions {
        scale,
        usage: Some(Usage::Print),
        ..RenderOptions::default()
    };
    let (across, down) = page.pixel_size(&options);
    let within = |at: f64, limit: u32| (at * scale).clamp(0.0, f64::from(limit));
    let [left, bottom, right, top] = cut;
    let (x0, x1) = (within(left, across).floor(), within(right, across).ceil());
    let (y0, y1) = (
        within(height - top, down).floor(),
        within(height - bottom, down).ceil(),
    );
    options.region = Some(PixelRegion::new(
        x0 as u32,
        y0 as u32,
        (x1 - x0).max(0.0) as u32,
        (y1 - y0).max(0.0) as u32,
    ));
    let drawn = page.separations(&SeparationOptions {
        render: options,
        ..SeparationOptions::default()
    });
    let plates = drawn.plates.iter();
    let mut used: Vec<&[u8]> = plates
        .filter(|plate| plate.tints.iter().any(|tint| *tint > 0))
        .map(|plate| plate.name.as_slice())
        .collect();
    let undrawn = drawn.warnings.iter().any(|warning| {
        matches!(
            warning,
            RenderWarning::UnreadableFont | RenderWarning::ScriptNotDrawn { .. }
        )
    });
    let mut lettering = Lettering::default();
    if undrawn {
        lettering.read(&page.doc, &page.inner);
        used.extend(lettering.inks.iter().map(Vec::as_slice));
    }
    let process = PROCESS_COLORANTS.iter().enumerate();
    let process = process
        .filter(|(_, name)| used.contains(*name))
        .map(|(place, _)| Ink::Process(place));
    let spots = defined_on_page(&page.doc, &page.inner).into_iter();
    let spots = spots
        .filter(|(SpotColorant { name, .. }, _)| used.contains(&name.as_slice()))
        .map(|(spot, definition)| Ink::Spot(spot.name, definition));
    process.chain(spots).collect()
}

/// The inks that a page's text is set in, by their names, read off the state each
/// glyph is shown in.
#[derive(Default)]
struct Lettering {
    inks: Vec<Vec<u8>>,
}

impl Lettering {
    fn read(&mut self, doc: &Arc<CosDocument>, page: &CosPage) {
        let content = crate::stats::content(doc, page, None);
        let resources = crate::resources::PageResources::new(doc, page, None);
        interpret(&content, Matrix::IDENTITY, self, &resources);
    }

    fn add(&mut self, name: &[u8]) {
        if !self.inks.iter().any(|had| had == name) {
            self.inks.push(name.to_vec());
        }
    }

    /// Adds the inks of a colour: those it names, or the process ones that its light
    /// is made with.
    fn paint(
        &mut self,
        colorants: Option<&tinker_pdf_content::ColorantTints>,
        ink: Option<[u8; 4]>,
        light: tinker_pdf_content::Rgb,
    ) {
        if let Some(colorants) = colorants {
            if !matches!(colorants.kind, ColorantKind::All | ColorantKind::None) {
                for tint in colorants.tints.iter().filter(|tint| !tint.zero) {
                    self.add(&tint.name);
                }
            }
            return;
        }
        let ink = ink.unwrap_or_else(|| {
            let (cyan, magenta, yellow, black) = rgb_to_cmyk(light.r, light.g, light.b);
            [cyan, magenta, yellow, black]
        });
        for (name, tint) in PROCESS_COLORANTS.iter().zip(ink) {
            if tint > 0 {
                self.add(name);
            }
        }
    }
}

impl Device for Lettering {
    fn composites_colorants(&self) -> bool {
        true
    }

    fn show_glyph(&mut self, glyph: &Glyph, state: &GraphicsState) {
        let mode = state.text.render_mode;
        let is_blank = glyph.text.chars().all(char::is_whitespace);
        if mode == TextRenderMode::Invisible || (is_blank && !glyph.text.is_empty()) {
            return;
        }
        if mode.fills() && state.fill_pattern.is_none() {
            let colorants = state.fill_colorants.as_deref();
            self.paint(colorants, state.fill_ink, state.fill_color);
        }
        if mode.strokes() && state.stroke_pattern.is_none() {
            let colorants = state.stroke_colorants.as_deref();
            self.paint(colorants, state.stroke_ink, state.stroke_color);
        }
    }
}
