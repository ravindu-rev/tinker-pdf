//! What an encoder returns: the modules, the clear space around them and the
//! text printed with them.

use std::ops::Range;

/// A symbol, for a caller to draw at the scale it wants.
///
/// ```
/// use tinker_pdf_barcode::postal::intelligent_mail;
/// use tinker_pdf_barcode::{Modules, Symbol};
///
/// let symbol: Symbol = intelligent_mail("01234567094987654321", "01234567891")?;
/// // How wide and how high it is drawn with the space round it, in millimetres.
/// let ((width, height), clear) = (symbol.modules.size(), symbol.clear_space);
/// let drawn = (clear.left + width + clear.right, clear.above + height + clear.below);
/// assert_eq!((drawn.0 / 1000, drawn.1 / 1000), (80, 5));
/// assert!(matches!(symbol.modules, Modules::FourState(_)));
/// # Ok::<(), tinker_pdf_barcode::BarcodeError>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    /// The dark modules.
    pub modules: Modules,
    /// The unprinted space around the modules, at the least the symbol's
    /// specification allows.
    pub clear_space: ClearSpace,
    /// The human-readable text, empty where the symbology defines none. The
    /// face and the size are the caller's, and leaving it out takes nothing
    /// from what the symbol says.
    pub text: Vec<Text>,
}

/// A symbol's dark modules, in the shape its symbology is printed in. Each
/// shape states the unit its measures are in.
///
/// ```
/// use tinker_pdf_barcode::postal::intelligent_mail;
/// use tinker_pdf_barcode::Modules;
///
/// let modules: Modules = intelligent_mail("01234567094987654321", "")?.modules;
/// let (width, height) = modules.size();
/// // Every rectangle that is to be black lies within that.
/// let all = modules.rectangles();
/// assert!(all.iter().all(|bar| bar.x + bar.width <= width && bar.y + bar.height <= height));
/// assert_eq!(all.len(), 65);
/// # Ok::<(), tinker_pdf_barcode::BarcodeError>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Modules {
    /// Bars of four heights: the postal codes.
    FourState(FourStateBars),
}

impl Modules {
    /// The width and the height the modules take, in the unit of their shape.
    pub fn size(&self) -> (u32, u32) {
        match self {
            Modules::FourState(bars) => bars.size(),
        }
    }

    /// The rectangles the dark modules are, in the unit of their shape, from
    /// the lower left corner of the space [`Modules::size`] gives.
    pub fn rectangles(&self) -> Vec<Rectangle> {
        match self {
            Modules::FourState(bars) => bars.rectangles(),
        }
    }
}

/// One dark rectangle: its lower left corner, up and to the right of the
/// modules' own, and its size.
///
/// ```
/// use tinker_pdf_barcode::postal::intelligent_mail;
/// use tinker_pdf_barcode::Rectangle;
///
/// let symbol = intelligent_mail("01234567094987654321", "01234567891")?;
/// // The first as a page's content draws it, in points: 72 to an inch of 25 400 micrometres.
/// let Rectangle { x, y, width, height } = symbol.modules.rectangles()[0];
/// let [x, y, width, height] = [x, y, width, height].map(|side| f64::from(side) * 72.0 / 25_400.0);
/// let content = format!("{x:.2} {y:.2} {width:.2} {height:.2} re f");
/// assert_eq!(content, "0.00 3.49 1.44 6.95 re f");
/// # Ok::<(), tinker_pdf_barcode::BarcodeError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rectangle {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// A row of four-state bars. Measures are lengths, in micrometres, since a
/// post prints them as lengths: at a scale of 1 they are the post's own.
///
/// Every bar crosses the tracking region. An ascender runs `ascent` above it,
/// a descender `descent` below it, and a full bar both.
///
/// ```
/// use tinker_pdf_barcode::postal::intelligent_mail;
/// use tinker_pdf_barcode::{Bar, FourStateBars, Modules};
///
/// let symbol = intelligent_mail("01234567094987654321", "01234567891")?;
/// let Modules::FourState(bars) = &symbol.modules else { panic!("a post's bars") };
/// let FourStateBars { bars, pitch, width, .. } = bars;
/// assert_eq!(bars[..4], [Bar::Ascender, Bar::Ascender, Bar::Descender, Bar::Tracker]);
/// // Half a millimetre of ink and a little more of paper, over and over.
/// assert_eq!((*width, *pitch - *width), (508, 647));
/// # Ok::<(), tinker_pdf_barcode::BarcodeError>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FourStateBars {
    /// The bars, from left to right.
    pub bars: Vec<Bar>,
    /// From the left edge of a bar to the left edge of the next.
    pub pitch: u32,
    /// A bar's width.
    pub width: u32,
    /// The height of the tracking region, which is a tracker's whole height.
    pub tracker: u32,
    /// How far an ascender runs above the tracking region.
    pub ascent: u32,
    /// How far a descender runs below the tracking region.
    pub descent: u32,
}

impl FourStateBars {
    fn size(&self) -> (u32, u32) {
        let bars = u32::try_from(self.bars.len()).unwrap_or(u32::MAX);
        let width = bars.checked_sub(1).map_or(0, |steps| {
            steps.saturating_mul(self.pitch).saturating_add(self.width)
        });
        let height = self.descent.saturating_add(self.tracker);
        (width, height.saturating_add(self.ascent))
    }

    fn rectangles(&self) -> Vec<Rectangle> {
        let mut x: u32 = 0;
        self.bars
            .iter()
            .map(|bar| {
                let (below, above) = match bar {
                    Bar::Tracker => (0, 0),
                    Bar::Ascender => (0, self.ascent),
                    Bar::Descender => (self.descent, 0),
                    Bar::Full => (self.descent, self.ascent),
                };
                let rectangle = Rectangle {
                    x,
                    y: self.descent - below,
                    width: self.width,
                    height: below.saturating_add(self.tracker).saturating_add(above),
                };
                x = x.saturating_add(self.pitch);
                rectangle
            })
            .collect()
    }
}

/// The four states of a bar.
///
/// ```
/// use tinker_pdf_barcode::postal::{australia_post, CustomerInformation};
/// use tinker_pdf_barcode::{Bar, Modules};
///
/// // A customer's own coding, given as the bars it comes to.
/// let own = [Bar::Full, Bar::Tracker, Bar::Ascender, Bar::Descender];
/// let symbol = australia_post("39549554", CustomerInformation::Bars(&own), None)?;
/// let Modules::FourState(bars) = &symbol.modules else { panic!("a post's bars") };
/// assert!(bars.bars.windows(4).any(|four| four == own));
/// # Ok::<(), tinker_pdf_barcode::BarcodeError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bar {
    /// The tracking region alone.
    Tracker,
    /// The tracking region and above it.
    Ascender,
    /// The tracking region and below it.
    Descender,
    /// The tracking region, above it and below it.
    Full,
}

impl Bar {
    /// The bar with an ascender, a descender, both or neither.
    pub(crate) fn new(ascender: bool, descender: bool) -> Bar {
        match (ascender, descender) {
            (false, false) => Bar::Tracker,
            (true, false) => Bar::Ascender,
            (false, true) => Bar::Descender,
            (true, true) => Bar::Full,
        }
    }
}

/// The space on each side of a symbol's modules that must stay unprinted, in
/// the unit of their shape.
///
/// Beside four-state bars it is a length a post states whatever size the bars
/// are printed at, so it does not shrink or grow with them.
///
/// ```
/// use tinker_pdf_barcode::postal::intelligent_mail;
/// use tinker_pdf_barcode::ClearSpace;
///
/// // An eighth of an inch on either side, in micrometres, however large the bars are drawn.
/// let ClearSpace { left, right, .. } = intelligent_mail("01234567094987654321", "")?.clear_space;
/// assert_eq!((left, right), (25_400 / 8, 25_400 / 8));
/// # Ok::<(), tinker_pdf_barcode::BarcodeError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ClearSpace {
    pub left: u32,
    pub right: u32,
    pub above: u32,
    pub below: u32,
}

/// One piece of a symbol's human-readable text.
///
/// ```
/// use tinker_pdf_barcode::postal::intelligent_mail;
/// use tinker_pdf_barcode::{Place, Text};
///
/// let symbol = intelligent_mail("01234567094987654321", "01234")?;
/// let [Text { characters, place, span }] = &symbol.text[..] else { panic!("one line of it") };
/// assert_eq!((characters.as_str(), *place), ("01 234 567094 987654321 01234", Place::Above));
/// // Set over all of the bars.
/// assert_eq!(*span, 0..symbol.modules.size().0);
/// # Ok::<(), tinker_pdf_barcode::BarcodeError>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    /// What it says.
    pub characters: String,
    /// Which side of the modules it stands on.
    pub place: Place,
    /// The part of the modules' width it is set against, starting where that
    /// starts, in the unit of their shape.
    pub span: Range<u32>,
}

/// Where a piece of text stands: beyond the clear space on that side.
///
/// ```
/// use tinker_pdf_barcode::postal::intelligent_mail;
/// use tinker_pdf_barcode::Place;
///
/// let symbol = intelligent_mail("01234567094987654321", "")?;
/// // Where the text begins, up from the foot of the bars.
/// let (height, clear) = (symbol.modules.size().1, symbol.clear_space);
/// let foot = match symbol.text[0].place {
///     Place::Above => i64::from(height + clear.above),
///     Place::Below => -i64::from(clear.below),
/// };
/// assert_eq!(foot, 3_683 + 712);
/// # Ok::<(), tinker_pdf_barcode::BarcodeError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    /// Over the modules.
    Above,
    /// Under the modules.
    Below,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bar of each state stands on the tracking region, a pitch from the
    /// last, and the size is the space all of them take.
    #[test]
    fn four_state_bars_stand_on_the_tracking_region() {
        let modules = Modules::FourState(FourStateBars {
            bars: vec![Bar::Full, Bar::Descender, Bar::Ascender, Bar::Tracker],
            pitch: 10,
            width: 4,
            tracker: 5,
            ascent: 7,
            descent: 3,
        });
        assert_eq!(modules.size(), (34, 15));
        let at = |x, y, height| Rectangle {
            x,
            y,
            width: 4,
            height,
        };
        assert_eq!(
            modules.rectangles(),
            [at(0, 0, 15), at(10, 0, 8), at(20, 3, 12), at(30, 3, 5)]
        );
    }
}
