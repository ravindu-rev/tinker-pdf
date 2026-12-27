//! Two documents compared by the pictures of their pages ([`Document::compare_visually`]), and
//! that written out ([`VisualComparison::serialize`]).

use std::fmt::Write as _;

use tinker_pdf_content::serialize::{json_bbox, json_string};

use super::pairs::paired;
use super::{
    VisualObject, VisualObjectChange, VisualObjectKind, VisualObjectPlace, VisualObjects,
    VisualOptions, VisualPage, VisualRegion, VisualSide,
};
use crate::compare::report::printed;
use crate::compare::{both_readable, CompareError, ComparisonFormat};
use crate::Document;

/// The version of the JSON object that [`VisualComparison::serialize`] writes. It changes when a
/// key changes meaning or goes away; a new key does not change it.
///
/// ```
/// # use tinker_pdf::{
/// #     ComparisonFormat, Document, DocumentBuilder, VisualOptions,
/// #     VISUAL_COMPARISON_FORMAT_VERSION,
/// # };
/// # let plan = |doors: &[f64]| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_page(100.0, 80.0, |page| {
/// #         page.fill_rect(10.0, 10.0, 80.0, 4.0, 0.0);
/// #         for x in doors {
/// #             page.fill_rect(*x, 14.0, 6.0, 20.0, 0.5);
/// #         }
/// #     });
/// #     Document::open(builder.finish())
/// # };
/// # let (old, new) = (plan(&[20.0])?, plan(&[60.0])?);
/// let comparison = old.compare_visually(&new, &VisualOptions::default())?;
/// let json = comparison.serialize(ComparisonFormat::Json);
/// let version = VISUAL_COMPARISON_FORMAT_VERSION;
/// assert!(json.contains(&format!("\"version\":{version}")));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub const VISUAL_COMPARISON_FORMAT_VERSION: u32 = 1;

/// What two documents look like beside each other, page by page: the answer of
/// [`Document::compare_visually`].
///
/// A page that was put in is a page more, and not a change of all that come after it:
///
/// ```
/// # use tinker_pdf::{
/// #     ComparisonFormat, Document, DocumentBuilder, VisualComparison, VisualOptions,
/// # };
/// # let document = |bars: &[f64]| {
/// #     let mut builder = DocumentBuilder::new();
/// #     for high in bars {
/// #         builder.add_page(100.0, 80.0, |page| page.fill_rect(10.0, 10.0, 80.0, *high, 0.5));
/// #     }
/// #     Document::open(builder.finish())
/// # };
/// # let (old, new) = (document(&[10.0, 30.0])?, document(&[10.0, 60.0, 30.0])?);
/// let comparison: VisualComparison = old.compare_visually(&new, &VisualOptions::default())?;
/// assert_eq!((comparison.pages.len(), comparison.is_same()), (3, false));
/// let told = comparison.serialize(ComparisonFormat::Text);
/// assert_eq!(told, "now page 2: inserted\n");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct VisualComparison {
    /// The pages of the two documents, each once and in order.
    pub pages: Vec<VisualPair>,
}

/// A page of one of two documents, with the page of the other that it was compared with where
/// there is one.
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, VisualOptions, VisualPair};
/// # let document = |bars: &[f64]| {
/// #     let mut builder = DocumentBuilder::new();
/// #     for high in bars {
/// #         builder.add_page(100.0, 80.0, |page| page.fill_rect(10.0, 10.0, 80.0, *high, 0.5));
/// #     }
/// #     Document::open(builder.finish())
/// # };
/// # let (old, new) = (document(&[10.0, 60.0, 30.0])?, document(&[10.0, 30.0])?);
/// // Which pages of the old document the new one has no page for.
/// let pages = old.compare_visually(&new, &VisualOptions::default())?.pages;
/// let gone = pages.iter().filter_map(|pair| match pair {
///     VisualPair::Removed(page) => Some(*page),
///     _ => None,
/// });
/// assert_eq!(gone.collect::<Vec<_>>(), [1]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum VisualPair {
    /// A page of each: what the two look like beside each other.
    Compared(VisualPage),
    /// A page that only the old document has, counted from 0.
    Removed(u32),
    /// A page that only the new document has, counted from 0.
    Added(u32),
}

impl VisualComparison {
    /// Whether the two documents look the same: each page of the one has a page of the other
    /// beside it, and the two are the same ([`VisualPage::is_same`]).
    #[must_use]
    pub fn is_same(&self) -> bool {
        let is_same = |pair: &VisualPair| match pair {
            VisualPair::Compared(page) => page.is_same(),
            VisualPair::Removed(_) | VisualPair::Added(_) => false,
        };
        self.pages.iter().all(is_same)
    }

    /// The comparison written out in `format`.
    ///
    /// # [`ComparisonFormat::Json`]
    ///
    /// All of it: one object of `format`, which is `tinker-pdf/visual-comparison`, `version` and
    /// `pages`, a page a line. A page has its sides, `old` and `new`, one of them `null` where
    /// only the other document has the page. A side has its `page`, counted from 0, and where two
    /// pages were compared its `width` and `height` in pixels and its `warnings`, each a line to
    /// be read. Beside the sides there are then the `scale`, the `gap` and the `shift`, of two
    /// numbers; the `regions`, each with its `pixels` — the first column and row, the width and
    /// the height — its rectangles `old` and `new`, how many of its pixels are `differing` and the
    /// `greatest` difference; and the `objects`, `null` where they were not asked for: how many
    /// are `unread`, and the `changes`, each with its `kind` — `path`, `text`, `image` or
    /// `shading` — its `text` where it is that, its `change` — `added`, `removed`, `moved` or
    /// `altered` — and where the two pages have it, `old` and `new`, each the `object`'s place
    /// among the page's objects, a list of numbers, and its `rect`, or `null`.
    ///
    /// # [`ComparisonFormat::Text`]
    ///
    /// Lines to be read. The first line of a page that is not the same is which it is and what
    /// became of it, `page 2, now page 3: changed`, its number in the old document and, where it
    /// is another, in the new one, counted from 1, or `inserted` or `deleted` where only one of
    /// them has it. What differs follows, each after two spaces: the sizes of the pictures, by
    /// how much the page is shifted, the regions and the objects, with their rectangles in the
    /// old page's space and, after `now`, in the new one's where that is another, as `72,700,
    /// 120.5,712` is written without the space. The warnings stand at the end. Where all is the
    /// same there is the line `nothing changed`. A control character is written as U+FFFD.
    #[must_use]
    pub fn serialize(&self, format: ComparisonFormat) -> String {
        let mut out = String::new();
        match format {
            ComparisonFormat::Json => self.json(&mut out),
            ComparisonFormat::Text => self.lines(&mut out),
        }
        out
    }

    fn json(&self, out: &mut String) {
        let _ = write!(
            out,
            "{{\"format\":\"tinker-pdf/visual-comparison\",\
             \"version\":{VISUAL_COMPARISON_FORMAT_VERSION},\"pages\":["
        );
        for (at, pair) in self.pages.iter().enumerate() {
            out.push_str(if at > 0 { ",\n" } else { "\n" });
            let _ = match pair {
                VisualPair::Compared(page) => {
                    json_page(out, page);
                    Ok(())
                }
                VisualPair::Removed(page) => {
                    write!(out, "{{\"old\":{{\"page\":{page}}},\"new\":null}}")
                }
                VisualPair::Added(page) => {
                    write!(out, "{{\"old\":null,\"new\":{{\"page\":{page}}}}}")
                }
            };
        }
        out.push_str("\n]}\n");
    }

    fn lines(&self, out: &mut String) {
        if self.is_same() {
            out.push_str("nothing changed\n");
        }
        let number = |page: u32| u64::from(page) + 1;
        for pair in &self.pages {
            let _ = match pair {
                VisualPair::Compared(page) => {
                    if !page.is_same() {
                        write_page(out, page);
                    }
                    Ok(())
                }
                VisualPair::Removed(page) => writeln!(out, "page {}: deleted", number(*page)),
                VisualPair::Added(page) => writeln!(out, "now page {}: inserted", number(*page)),
            };
        }
        for pair in &self.pages {
            let VisualPair::Compared(page) = pair else {
                continue;
            };
            for (which, side) in [("old", &page.old), ("new", &page.new)] {
                for warning in &side.warnings {
                    let page = number(side.page);
                    let _ = writeln!(
                        out,
                        "warning: page {page} of the {which} document: {warning:?}"
                    );
                }
            }
        }
    }
}

impl Document {
    /// Where the pages of this document and of `new` look different.
    ///
    /// The pages are paired in the order they come in, so that pages that look alike are
    /// together: a page that was put in or taken out is one that only the one document has, and
    /// not a difference in every page after it. Where the documents have as many pages at a
    /// place that have nothing in common, they are paired one after the other. Each pair is
    /// compared by [`Page::compare_visually`](crate::Page::compare_visually), where pages of two
    /// sizes are said to be laid on each other. The picture of one that is not the same is
    /// [`Page::compare_overlaid`](crate::Page::compare_overlaid)'s to make.
    ///
    /// # Errors
    ///
    /// [`CompareError::Unreadable`] where one of the two is encrypted and was not opened.
    ///
    /// ```
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// use tinker_pdf::{ComparisonFormat, Document, VisualOptions};
    /// # use tinker_pdf::DocumentBuilder;
    /// # let plan = |doors: &[f64]| {
    /// #     let mut builder = DocumentBuilder::new();
    /// #     builder.add_page(100.0, 80.0, |page| {
    /// #         page.fill_rect(10.0, 10.0, 80.0, 4.0, 0.0);
    /// #         for x in doors {
    /// #             page.fill_rect(*x, 14.0, 6.0, 20.0, 0.5);
    /// #         }
    /// #     });
    /// #     Document::open(builder.finish())
    /// # };
    /// # let (old, new) = (plan(&[20.0])?, plan(&[60.0])?);
    /// // Two plans of one floor, on the second of which a door is elsewhere.
    /// let comparison = old.compare_visually(&new, &VisualOptions::default())?;
    /// assert!(!comparison.is_same());
    /// let told = comparison.serialize(ComparisonFormat::Text);
    /// assert!(told.starts_with("page 1: changed"));
    /// # Ok(())
    /// # }
    /// ```
    pub fn compare_visually(
        &self,
        new: &Document,
        options: &VisualOptions,
    ) -> Result<VisualComparison, CompareError> {
        both_readable(self, new)?;
        let compared = paired(self, new, options)
            .into_iter()
            .filter_map(|(of_old, of_new)| {
                let both = of_old.zip(of_new);
                let pages = both.and_then(|(one, other)| self.page(one).zip(new.page(other)));
                match (pages, of_old, of_new) {
                    (Some((page, other)), ..) => {
                        Some(VisualPair::Compared(page.compare_visually(&other, options)))
                    }
                    (None, Some(page), _) => Some(VisualPair::Removed(page)),
                    (None, None, page) => page.map(VisualPair::Added),
                }
            });
        Ok(VisualComparison {
            pages: compared.collect(),
        })
    }
}

fn json_page(out: &mut String, page: &VisualPage) {
    for (which, side) in [("{\"old\":", &page.old), (",\"new\":", &page.new)] {
        let VisualSide {
            page,
            width,
            height,
            warnings,
        } = side;
        let _ = write!(
            out,
            "{which}{{\"page\":{page},\"width\":{width},\"height\":{height},\"warnings\":["
        );
        for (at, warning) in warnings.iter().enumerate() {
            if at > 0 {
                out.push(',');
            }
            json_string(out, &format!("{warning:?}"));
        }
        out.push_str("]}");
    }
    let (across, down) = page.shift;
    let _ = write!(
        out,
        ",\"scale\":{},\"gap\":{},\"shift\":[{},{}],\"regions\":[",
        number(page.scale),
        number(page.gap),
        number(across),
        number(down),
    );
    for (at, region) in page.regions.iter().enumerate() {
        let VisualRegion {
            pixels,
            old,
            new,
            differing,
            greatest,
        } = region;
        let _ = write!(
            out,
            "{}{{\"pixels\":[{},{},{},{}],\"old\":",
            if at > 0 { "," } else { "" },
            pixels.x,
            pixels.y,
            pixels.width,
            pixels.height
        );
        json_bbox(out, Some(*old));
        out.push_str(",\"new\":");
        json_bbox(out, Some(*new));
        let _ = write!(out, ",\"differing\":{differing},\"greatest\":{greatest}}}");
    }
    out.push_str("],\"objects\":");
    match &page.objects {
        None => out.push_str("null"),
        Some(VisualObjects { changes, unread }) => {
            let _ = write!(out, "{{\"unread\":{unread},\"changes\":[");
            for (at, object) in changes.iter().enumerate() {
                if at > 0 {
                    out.push(',');
                }
                json_object(out, object);
            }
            out.push_str("]}");
        }
    }
    out.push('}');
}

fn json_object(out: &mut String, object: &VisualObject) {
    let _ = write!(out, "{{\"kind\":\"{}\"", kind(&object.kind));
    if let VisualObjectKind::Text(text) = &object.kind {
        out.push_str(",\"text\":");
        json_string(out, text);
    }
    let _ = write!(out, ",\"change\":\"{}\"", change(object.change));
    for (which, place) in [("old", &object.old), ("new", &object.new)] {
        let _ = write!(out, ",\"{which}\":");
        let Some(VisualObjectPlace { object, rect }) = place else {
            out.push_str("null");
            continue;
        };
        let path = object.path().iter().map(usize::to_string);
        let path = path.collect::<Vec<_>>().join(",");
        let _ = write!(out, "{{\"object\":[{path}],\"rect\":");
        json_bbox(out, Some(*rect));
        out.push('}');
    }
    out.push('}');
}

/// A number of a report, at three places at most.
fn number(value: f64) -> String {
    let mut out = String::new();
    json_bbox(&mut out, Some((value, 0.0, 0.0, 0.0)));
    let first = out.trim_start_matches('[').split(',').next();
    first.unwrap_or_default().to_owned()
}

/// A rectangle in a line, as `tpdf` reads one.
fn rectangle(rect: (f64, f64, f64, f64)) -> String {
    let mut out = String::new();
    json_bbox(&mut out, Some(rect));
    out.trim_matches(['[', ']']).to_owned()
}

/// Two rectangles in a line, the old page's and the new one's where that is another.
fn rectangles(old: Option<(f64, f64, f64, f64)>, new: Option<(f64, f64, f64, f64)>) -> String {
    match (old.map(rectangle), new.map(rectangle)) {
        (Some(old), Some(new)) if old != new => format!("{old}, now {new}"),
        (Some(old), _) => old,
        (None, Some(new)) => format!("now {new}"),
        (None, None) => String::new(),
    }
}

fn kind(kind: &VisualObjectKind) -> &'static str {
    match kind {
        VisualObjectKind::Path => "path",
        VisualObjectKind::Text(_) => "text",
        VisualObjectKind::Image => "image",
        VisualObjectKind::Shading => "shading",
    }
}

fn change(change: VisualObjectChange) -> &'static str {
    match change {
        VisualObjectChange::Added => "added",
        VisualObjectChange::Removed => "removed",
        VisualObjectChange::Moved => "moved",
        VisualObjectChange::Altered => "altered",
    }
}

/// Writes the lines of a page that is not the same.
fn write_page(out: &mut String, page: &VisualPage) {
    let [old, new] = [&page.old, &page.new].map(|side| u64::from(side.page) + 1);
    let _ = write!(out, "page {old}");
    if old != new {
        let _ = write!(out, ", now page {new}");
    }
    out.push_str(": changed\n");
    let size = |side: &VisualSide| format!("{} x {}", side.width, side.height);
    let (size, size_new) = (size(&page.old), size(&page.new));
    if size != size_new {
        let _ = writeln!(out, "  size {size} pixels, now {size_new}");
    }
    let (across, down) = page.shift;
    if page.shift != (0.0, 0.0) {
        let _ = writeln!(out, "  shifted by {},{}", number(across), number(down));
    }
    for region in &page.regions {
        let _ = writeln!(
            out,
            "  region {}: {} pixels differ, by {} at most",
            rectangles(Some(region.old), Some(region.new)),
            region.differing,
            region.greatest
        );
    }
    let Some(VisualObjects { changes, unread }) = &page.objects else {
        return;
    };
    for object in changes {
        let rect = |place: &Option<VisualObjectPlace>| place.as_ref().map(|place| place.rect);
        let _ = write!(
            out,
            "  {} {} {}",
            kind(&object.kind),
            change(object.change),
            rectangles(rect(&object.old), rect(&object.new))
        );
        if let VisualObjectKind::Text(text) = &object.kind {
            let _ = write!(out, ": {}", printed(text));
        }
        out.push('\n');
    }
    if *unread > 0 {
        let _ = writeln!(out, "  {unread} objects were not read");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page_objects::ObjectId;
    use crate::{PixelRegion, RenderWarning};

    fn side(page: u32, width: u32, warnings: Vec<RenderWarning>) -> VisualSide {
        VisualSide {
            page,
            width,
            height: 400,
            warnings,
        }
    }

    fn page(old: VisualSide, new: VisualSide) -> VisualPage {
        VisualPage {
            old,
            new,
            scale: 2.0,
            gap: 4.0,
            shift: (0.0, 0.0),
            regions: Vec::new(),
            objects: None,
        }
    }

    /// Of every kind of page, difference and object one at least.
    fn all() -> VisualComparison {
        let at = |object: &[usize], x: f64| {
            let mut path = object.iter();
            let first = ObjectId::from(*path.next().expect("a place"));
            Some(VisualObjectPlace {
                object: path.fold(first, |id, place| id.child(*place)),
                rect: (x, 20.0, x + 30.5, 31.0004),
            })
        };
        let object = |kind, change, old, new| VisualObject {
            kind,
            change,
            old,
            new,
        };
        let region = |x: u32, moved: f64| VisualRegion {
            pixels: PixelRegion::new(x, 40, 61, 22),
            old: (f64::from(x), 20.0, 40.5, 31.0),
            new: (f64::from(x) + moved, 20.0, 40.5 + moved, 31.0),
            differing: 340,
            greatest: 255,
        };
        let words = VisualObjectKind::Text("the \"rent\"\u{1B}[2J".to_owned());
        let mut changed = page(side(2, 600, Vec::new()), side(3, 500, Vec::new()));
        changed.shift = (3.25, -0.5);
        changed.gap = 9.5;
        changed.regions = vec![region(10, 0.0), region(12, 1.5)];
        changed.objects = Some(VisualObjects {
            changes: vec![
                object(
                    words,
                    VisualObjectChange::Moved,
                    at(&[4, 0], 10.0),
                    at(&[7], 60.0),
                ),
                object(
                    VisualObjectKind::Path,
                    VisualObjectChange::Removed,
                    at(&[1], 10.0),
                    None,
                ),
                object(
                    VisualObjectKind::Image,
                    VisualObjectChange::Added,
                    None,
                    at(&[2], 10.0),
                ),
                object(
                    VisualObjectKind::Shading,
                    VisualObjectChange::Altered,
                    at(&[3], 10.0),
                    at(&[3], 10.0),
                ),
            ],
            unread: 5,
        });
        let warned = side(0, 600, vec![RenderWarning::EmptyTextClip]);
        VisualComparison {
            pages: vec![
                VisualPair::Compared(page(side(0, 600, Vec::new()), warned)),
                VisualPair::Removed(1),
                VisualPair::Added(1),
                VisualPair::Added(2),
                VisualPair::Compared(changed),
            ],
        }
    }

    /// Every difference as a line, pages from 1, and a place said once that both pages have.
    #[test]
    fn a_visual_comparison_is_lines_to_be_read() {
        assert_eq!(
            all().serialize(ComparisonFormat::Text),
            "page 2: deleted\n\
             now page 2: inserted\n\
             now page 3: inserted\n\
             page 3, now page 4: changed\n\
             \u{20} size 600 x 400 pixels, now 500 x 400\n\
             \u{20} shifted by 3.25,-0.5\n\
             \u{20} region 10,20,40.5,31: 340 pixels differ, by 255 at most\n\
             \u{20} region 12,20,40.5,31, now 13.5,20,42,31: 340 pixels differ, by 255 at most\n\
             \u{20} text moved 10,20,40.5,31, now 60,20,90.5,31: the \"rent\"\u{FFFD}[2J\n\
             \u{20} path removed 10,20,40.5,31\n\
             \u{20} image added now 10,20,40.5,31\n\
             \u{20} shading altered 10,20,40.5,31\n\
             \u{20} 5 objects were not read\n\
             warning: page 1 of the new document: EmptyTextClip\n"
        );
        let same = page(side(0, 600, Vec::new()), side(1, 600, Vec::new()));
        let mut same = VisualComparison {
            pages: vec![VisualPair::Compared(same)],
        };
        assert!(same.is_same() && !all().is_same());
        assert_eq!(same.serialize(ComparisonFormat::Text), "nothing changed\n");
        same.pages.push(VisualPair::Added(2));
        assert!(!same.is_same());
    }

    /// The JSON a caller parses, byte for byte: its keys are a promise that
    /// [`VISUAL_COMPARISON_FORMAT_VERSION`] makes.
    #[test]
    fn a_visual_comparison_is_one_json_object() {
        let side = |page: u32, width: u32, warnings: &str| {
            format!(
                "{{\"page\":{page},\"width\":{width},\"height\":400,\"warnings\":[{warnings}]}}"
            )
        };
        let at = |object: &str, x: &str| format!("{{\"object\":[{object}],\"rect\":[{x}]}}");
        let place = "10,20,40.5,31";
        assert_eq!(
            all().serialize(ComparisonFormat::Json),
            format!(
                "{{\"format\":\"tinker-pdf/visual-comparison\",\"version\":1,\"pages\":[\n\
                 {{\"old\":{},\"new\":{},\"scale\":2,\"gap\":4,\"shift\":[0,0],\"regions\":[],\
                 \"objects\":null}},\n\
                 {{\"old\":{{\"page\":1}},\"new\":null}},\n\
                 {{\"old\":null,\"new\":{{\"page\":1}}}},\n\
                 {{\"old\":null,\"new\":{{\"page\":2}}}},\n\
                 {{\"old\":{},\"new\":{},\"scale\":2,\"gap\":9.5,\"shift\":[3.25,-0.5],\
                 \"regions\":[{{\"pixels\":[10,40,61,22],\"old\":[{place}],\"new\":[{place}],\
                 \"differing\":340,\"greatest\":255}},{{\"pixels\":[12,40,61,22],\
                 \"old\":[12,20,40.5,31],\"new\":[13.5,20,42,31],\"differing\":340,\
                 \"greatest\":255}}],\"objects\":{{\"unread\":5,\"changes\":[\
                 {{\"kind\":\"text\",\"text\":\"the \\\"rent\\\"\\u001b[2J\",\"change\":\"moved\",\
                 \"old\":{},\"new\":{}}},\
                 {{\"kind\":\"path\",\"change\":\"removed\",\"old\":{},\"new\":null}},\
                 {{\"kind\":\"image\",\"change\":\"added\",\"old\":null,\"new\":{}}},\
                 {{\"kind\":\"shading\",\"change\":\"altered\",\"old\":{},\"new\":{}}}]}}}}\n\
                 ]}}\n",
                side(0, 600, ""),
                side(0, 600, "\"EmptyTextClip\""),
                side(2, 600, ""),
                side(3, 500, ""),
                at("4,0", place),
                at("7", "60,20,90.5,31"),
                at("1", place),
                at("2", place),
                at("3", place),
                at("3", place),
            )
        );
        assert_eq!(
            VisualComparison::default().serialize(ComparisonFormat::Json),
            "{\"format\":\"tinker-pdf/visual-comparison\",\"version\":1,\"pages\":[\n]}\n"
        );
    }
}
