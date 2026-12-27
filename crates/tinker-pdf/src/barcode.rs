//! Barcodes: the symbologies, and a symbol drawn on a builder's page
//! (`docs/design/barcodes.md`).
//!
//! An encoder takes a caller's data and returns a [`Symbol`], which knows
//! nothing of pages. [`draw`] writes one on a page as vector paths, at the
//! size a [`SymbolStyle`] asks for, and [`extent`] says how much room that
//! takes, its clear space and its text included.
//!
//! ```
//! use tinker_pdf::{barcode, DocumentBuilder};
//!
//! let symbol = barcode::intelligent_mail("01234567094987654321", "01234567891")?;
//! let style = barcode::SymbolStyle {
//!     font: Some(b"F1"),
//!     ..Default::default()
//! };
//! let mut builder = DocumentBuilder::new();
//! builder.add_base_font(b"F1", b"Helvetica");
//! builder.add_page(612.0, 792.0, |page| {
//!     let (width, _) = barcode::extent(&symbol, &style);
//!     assert!(barcode::draw(page, &symbol, 576.0 - width, 36.0, &style));
//! });
//! # Ok::<(), barcode::BarcodeError>(())
//! ```

use tinker_pdf_cos::build::PageBuilder;

pub use tinker_pdf_barcode::postal::{
    australia_post, intelligent_mail, japan_post, AustraliaPostFormat, CustomerInformation,
};
pub use tinker_pdf_barcode::reed_solomon::CodeError;
pub use tinker_pdf_barcode::{
    Bar, BarcodeError, ClearSpace, FourStateBars, Modules, Place, Rectangle, Symbol, Text,
};

/// How much of a line's height is below its baseline: room for the descenders
/// of any text face, and above it for its capitals and digits.
const BASELINE: f64 = 0.25;

/// How [`draw`] draws a symbol.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SymbolStyle<'a> {
    /// What the modules' own dimensions are multiplied by: at 1 they are the
    /// ones their post prints. The clear space is a length the post states
    /// whatever size the bars are printed at, and stays what it is.
    pub scale: f64,
    /// The font resource the human-readable text is set in. Without one the
    /// text is left out.
    pub font: Option<&'a [u8]>,
    /// The size the text is set at, in points.
    pub text_size: f64,
    /// What the modules and the text are filled with.
    pub ink: SymbolInk,
}

impl Default for SymbolStyle<'_> {
    /// A scale of 1, no text, 10 points where there is one, and black.
    fn default() -> Self {
        SymbolStyle {
            scale: 1.0,
            font: None,
            text_size: 10.0,
            ink: SymbolInk::Black,
        }
    }
}

/// What a symbol is filled with.
///
/// A code in the colour that the page is filling with, the blue of a letter's head:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions};
/// use tinker_pdf::barcode::{self, SymbolInk, SymbolStyle};
///
/// let symbol = barcode::intelligent_mail("01234567094987654321", "01234567891")?;
/// let style = SymbolStyle { ink: SymbolInk::Page, ..SymbolStyle::default() };
/// # let mut builder = DocumentBuilder::new();
/// builder.add_page(300.0, 100.0, |page| {
///     page.set_fill_rgb(0.0, 0.0, 0.6);
///     assert!(barcode::draw(page, &symbol, 20.0, 40.0, &style));
/// });
/// let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let picture = page.render(&RenderOptions::at_dpi(288.0));
/// assert!(picture.data.chunks_exact(3).any(|pixel| pixel == [0, 0, 153]));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SymbolInk {
    /// Black, whatever the page is filling with.
    #[default]
    Black,
    /// The colour the page is filling with, a spot colour's or a profile's.
    Page,
}

/// The width and the height `symbol` takes in `style`, in points: its modules,
/// the clear space round them, and a line of text above or below that where the
/// style sets any.
///
/// A line is as tall as the text's size. How far it runs is the face's, which
/// is not measured here: a line longer than the symbol is wide runs on past
/// its right edge.
pub fn extent(symbol: &Symbol, style: &SymbolStyle<'_>) -> (f64, f64) {
    let (width, height) = symbol.modules.size();
    let clear = symbol.clear_space;
    (
        points(clear.left) + points(width) * style.scale + points(clear.right),
        modules_from(symbol, style)
            + points(height) * style.scale
            + points(clear.above)
            + line(symbol, style, Place::Above),
    )
}

/// Draws `symbol` on `page`, the lower left corner of its [`extent`] at
/// (`x`, `y`) in points from the page's own.
///
/// The modules are one path, filled once. Filled one at a time, two that share
/// an edge would each leave part of the pixels it crosses unpainted, and a
/// light seam would run through the symbol. The text stands beyond the clear
/// space on its side, each piece from where its part of the modules starts.
/// The page's graphics state is left as it was.
///
/// Nothing is drawn beneath: a symbol is read by its dark modules against a
/// light ground, so on a page that is not white, fill the extent first.
///
/// Returns false, drawing nothing, for a position that is not finite, and for
/// a scale or a text size that is not a positive finite number.
pub fn draw(
    page: &mut PageBuilder,
    symbol: &Symbol,
    x: f64,
    y: f64,
    style: &SymbolStyle<'_>,
) -> bool {
    let positive = |value: f64| value.is_finite() && value > 0.0;
    if !(x.is_finite() && y.is_finite() && positive(style.scale) && positive(style.text_size)) {
        return false;
    }
    let left = x + points(symbol.clear_space.left);
    let bottom = y + modules_from(symbol, style);

    // The rectangles are written in millimetres and the matrix carries the
    // scale, so each is the very number the symbol states.
    let matrix = 72.0 / 25.4 * style.scale;
    let mut path = String::from("q ");
    if style.ink == SymbolInk::Black {
        path.push_str("0 g ");
    }
    path.push_str(&format!("q {matrix} 0 0 {matrix} {left} {bottom} cm\n"));
    for rectangle in symbol.modules.rectangles() {
        let [x, y, width, height] = [rectangle.x, rectangle.y, rectangle.width, rectangle.height]
            .map(|micrometres| f64::from(micrometres) / 1000.0);
        path.push_str(&format!("{x} {y} {width} {height} re\n"));
    }
    path.push_str("f Q");
    page.raw(path.as_bytes());

    if let Some(font) = style.font {
        let (_, height) = symbol.modules.size();
        let above = bottom + points(height) * style.scale + points(symbol.clear_space.above);
        for text in &symbol.text {
            let line = match text.place {
                Place::Above => above,
                Place::Below => y,
            };
            page.text(
                font,
                style.text_size,
                left + points(text.span.start) * style.scale,
                line + style.text_size * BASELINE,
                &text.characters,
            );
        }
    }
    page.raw(b"Q");
    true
}

/// A length of a symbol's, in points.
fn points(micrometres: u32) -> f64 {
    f64::from(micrometres) * 72.0 / 25_400.0
}

/// The height of the line of text at `place`, nothing where `style` sets none.
fn line(symbol: &Symbol, style: &SymbolStyle<'_>, place: Place) -> f64 {
    let any = style.font.is_some() && symbol.text.iter().any(|text| text.place == place);
    if any {
        style.text_size
    } else {
        0.0
    }
}

/// How far above the extent's lower edge the modules start.
fn modules_from(symbol: &Symbol, style: &SymbolStyle<'_>) -> f64 {
    line(symbol, style, Place::Below) + points(symbol.clear_space.below)
}
