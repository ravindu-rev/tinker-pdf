//! Dimensions (ISO 32000-1 12.5.6.7 and 12.5.6.9): the lines, polylines and polygons that
//! are on a drawing to show what they measure, and the captions that show it.
//!
//! Feature documentation: `docs/features/editing.md`.

use tinker_pdf_cos::{Dict, DocumentEditor, ObjRef, Object};

use super::page_dict;
use super::scale::{Measurement, Scales, Unmeasured};
use crate::annotate::{self, AnnotateError};
use crate::annotations::{Annotation, AnnotationKind, AnnotationPayload};
use crate::copies::value;

/// The `/IT` of a dimension of `kind` (Tables 175 and 178), where there are any.
fn dimension_intent(kind: &AnnotationKind) -> Option<&'static str> {
    match kind {
        AnnotationKind::Line => Some("LineDimension"),
        AnnotationKind::PolyLine => Some("PolyLineDimension"),
        AnnotationKind::Polygon => Some("PolygonDimension"),
        _ => None,
    }
}

impl Annotation {
    /// The same line, polyline or polygon as a dimension, which shows its
    /// [`Annotation::contents`] as its caption: a line on the line itself, where its
    /// payload says; a polyline on top of its longest side; and a polygon in its middle.
    /// An annotation of any other kind has no such intent, and is as it was.
    ///
    /// [`caption_dimension`] writes the caption: how long a line or a polyline is, and the
    /// area of a polygon.
    ///
    /// ```
    /// use tinker_pdf::Annotation;
    ///
    /// let wall = Annotation::line((72.0, 700.0), (300.0, 700.0)).dimension();
    /// assert_eq!(wall.intent.as_deref(), Some("LineDimension"));
    /// assert!(wall.is_dimension());
    /// ```
    #[must_use]
    pub fn dimension(mut self) -> Annotation {
        if let Some(intent) = dimension_intent(&self.kind) {
            self.intent = Some(intent.into());
            if let AnnotationPayload::Line { caption, .. } = &mut self.payload {
                *caption = true;
            }
        }
        self
    }

    /// Whether it is there to show what it measures: a line, a polyline or a polygon whose
    /// [`Annotation::intent`] is the one its table has for a dimension.
    #[must_use]
    pub fn is_dimension(&self) -> bool {
        self.intent.is_some() && self.intent.as_deref() == dimension_intent(&self.kind)
    }
}

/// Why a dimension has no new caption. It is as it was.
///
/// ```
/// # use tinker_pdf::measure::{self, CaptionError, Unmeasured};
/// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(288.0, 288.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// let line = Annotation::line((20.0, 20.0), (92.0, 20.0));
/// let plain = annotate::add(&mut editor, 0, &line)?;
/// let refused = measure::caption_dimension(&mut editor, plain);
/// assert_eq!(refused, Err(CaptionError::NotADimension));
/// // A dimension on a page that has no scale.
/// let dimension = annotate::add(&mut editor, 0, &line.dimension())?;
/// let refused = measure::caption_dimension(&mut editor, dimension);
/// assert_eq!(refused, Err(CaptionError::Unmeasured(Unmeasured::NoMeasure)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CaptionError {
    /// The annotation is no dimension ([`Annotation::is_dimension`]).
    ///
    /// Remedy: ask of a line, a polyline or a polygon that says it is a
    /// dimension (`Annotation::is_dimension`).
    NotADimension,
    /// Nothing says what it measures.
    Unmeasured(Unmeasured),
    /// The annotation cannot be written with it.
    Annotate(AnnotateError),
}

impl core::fmt::Display for CaptionError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            CaptionError::NotADimension => f.write_str("the annotation is no dimension"),
            CaptionError::Unmeasured(why) => write!(f, "it is not measured: {why}"),
            CaptionError::Annotate(why) => write!(f, "its caption was not written: {why}"),
        }
    }
}

impl std::error::Error for CaptionError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            CaptionError::NotADimension => None,
            CaptionError::Unmeasured(why) => Some(why),
            CaptionError::Annotate(why) => Some(why),
        }
    }
}

/// Makes the caption of the dimension `reference` what it measures: how long a line or a
/// polyline is, and the area of a polygon, at the scale that [`crate::Page::scale_of`]
/// finds for it.
///
/// The caption is its `/Contents`; rich text of its, which would say something else, goes,
/// and a line's `/Cap` is set. Its appearance is drawn with it, as [`annotate::update`]
/// draws one. A dimension that says so already is left alone, and one that is changed, or
/// whose scale is, says what it did until this is called again.
///
/// ```
/// use tinker_pdf::measure::{self, NumberFormat, RectilinearMeasure, Viewport};
/// use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder};
///
/// let mut builder = DocumentBuilder::new();
/// builder.add_page(612.0, 792.0, |_| {});
/// let doc = Document::open(builder.finish())?;
/// let mut editor = doc.editor();
///
/// // A hundredth of what it shows: a point of the page is 100 / 72 of an inch.
/// let metres = |factor| vec![NumberFormat::new("m", factor)];
/// let scale = RectilinearMeasure::new(
///     "1:100",
///     metres(100.0 / 72.0 * 0.0254),
///     metres(1.0),
///     vec![NumberFormat::new("m²", 1.0)],
/// );
/// let plan = Viewport::new([0.0, 0.0, 612.0, 792.0]).with_measure(scale);
/// measure::add_viewport(&mut editor, 0, &plan)?;
///
/// let wall = Annotation::line((72.0, 700.0), (72.0, 556.0)).dimension();
/// let wall = annotate::add(&mut editor, 0, &wall)?;
/// assert_eq!(measure::caption_dimension(&mut editor, wall)?.text, "5.08 m");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// As [`CaptionError`] says, with nothing written.
pub fn caption_dimension(
    editor: &mut DocumentEditor,
    reference: ObjRef,
) -> Result<Measurement, CaptionError> {
    let _entry = editor.enter("measure::caption_dimension");
    let annotation = annotate::read(editor, reference);
    let annotation = annotation.ok_or(CaptionError::Annotate(AnnotateError::NoAnnotation))?;
    if !annotation.is_dimension() {
        return Err(CaptionError::NotADimension);
    }
    // One that no page has is on none of its viewports, and may have a measure of its own.
    let page = editor.page_of_annotation(reference);
    let page = page.and_then(|page| editor.get(page));
    let page = page.as_ref().and_then(Object::as_dict);
    let page = page.cloned().unwrap_or_default();
    let mut scales = Scales::of_page(editor, &page);
    let entry = Object::Ref(reference);
    let measured = measured_by(&mut scales, editor, &page, &entry, &annotation)?;
    if !says(&annotation, &measured.text) {
        caption(editor, reference, annotation, &measured.text)?;
    }
    Ok(measured)
}

/// What [`caption_dimensions`] made of one of a page's dimensions.
///
/// ```
/// # use tinker_pdf::measure::{self, Captioned, NumberFormat, RectilinearMeasure, Viewport};
/// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder};
/// # let metres = |factor: f64| vec![NumberFormat::new("m", factor)];
/// # let square_metres = vec![NumberFormat::new("m²", 1.0)];
/// # let drawing = metres(100.0 / 72.0 * 0.0254);
/// # let plan = RectilinearMeasure::new("1:100", drawing, metres(1.0), square_metres);
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(288.0, 288.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let whole = Viewport::new([0.0, 0.0, 288.0, 288.0]).with_measure(plan);
/// # measure::add_viewport(&mut editor, 0, &whole)?;
/// # annotate::add(&mut editor, 0, &Annotation::text((9.0, 9.0, 29.0, 29.0), "Oak"))?;
/// # annotate::add(&mut editor, 0, &Annotation::line((20.0, 20.0), (92.0, 20.0)).dimension())?;
/// // A note, and a dimension after it.
/// let done: Vec<Captioned> = measure::caption_dimensions(&mut editor, 0)?;
/// assert_eq!((done.len(), done[0].index), (1, 1));
/// let length = done[0].measured.as_ref().map(|length| length.text.as_str());
/// assert_eq!(length, Ok("2.54 m"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Captioned {
    /// Its place in the page's list, that of [`annotate::on_page`].
    pub index: usize,
    /// What it measures, which is what it says now, or why it is as it was.
    pub measured: Result<Measurement, CaptionError>,
}

/// Does what [`caption_dimension`] does for every dimension of page `page`, in the order
/// of its list.
///
/// Every dimension of a drawing says what it measures, a room its area and a wall its length:
///
/// ```
/// # use tinker_pdf::measure::{self, NumberFormat, RectilinearMeasure, Viewport};
/// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder};
/// # let metres = |factor: f64| vec![NumberFormat::new("m", factor)];
/// # let square_metres = vec![NumberFormat::new("m²", 1.0)];
/// # let drawing = metres(100.0 / 72.0 * 0.0254);
/// # let plan = RectilinearMeasure::new("1:100", drawing, metres(1.0), square_metres);
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(288.0, 288.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let whole = Viewport::new([0.0, 0.0, 288.0, 288.0]).with_measure(plan);
/// # measure::add_viewport(&mut editor, 0, &whole)?;
/// let room = [(20.0, 20.0), (164.0, 20.0), (164.0, 92.0), (20.0, 92.0)];
/// for drawn in [Annotation::polygon(&room), Annotation::line(room[0], room[1])] {
///     annotate::add(&mut editor, 0, &drawn.dimension())?;
/// }
/// measure::caption_dimensions(&mut editor, 0)?;
/// let list = annotate::on_page(&editor, 0).ok_or("no page")?.annotations;
/// let said = list.iter().map(|one| one.contents.as_deref().unwrap_or_default());
/// assert_eq!(said.collect::<Vec<_>>(), ["12.9 m²", "5.08 m"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`AnnotateError::NoPage`].
pub fn caption_dimensions(
    editor: &mut DocumentEditor,
    page: u32,
) -> Result<Vec<Captioned>, AnnotateError> {
    let _entry = editor.enter("measure::caption_dimensions");
    let (_, dict) = page_dict(editor, page).map_err(|_| AnnotateError::NoPage)?;
    let mut scales = Scales::of_page(editor, &dict);
    let mut held = None;
    let entries = value(editor, &dict, b"Annots", &mut held).and_then(Object::as_array);
    let entries = entries.unwrap_or_default().to_vec();
    let (mut said, mut first) = (Vec::new(), 0);
    while first < entries.len() {
        let listed = annotate::on_page_from(editor, page, first).ok_or(AnnotateError::NoPage)?;
        let next = first + listed.annotations.len().max(1);
        let places = (first..).zip(listed.annotations);
        for (index, annotation) in places.filter(|(_, annotation)| annotation.is_dimension()) {
            let entry = entries.get(index).unwrap_or(&Object::Null);
            let measured = measured_by(&mut scales, editor, &dict, entry, &annotation);
            let measured = measured.and_then(|measured| {
                if !says(&annotation, &measured.text) {
                    let reference = annotate::reference_of(editor, page, index);
                    let reference = reference.ok_or(AnnotateError::NoAnnotation);
                    let reference = reference.map_err(CaptionError::Annotate)?;
                    caption(editor, reference, annotation, &measured.text)?;
                }
                Ok(measured)
            });
            said.push(Captioned { index, measured });
        }
        first = next;
    }
    Ok(said)
}

/// What `annotation`, the dimension that `entry` of `page`'s `/Annots` is, measures.
fn measured_by(
    scales: &mut Scales,
    editor: &DocumentEditor,
    page: &Dict,
    entry: &Object,
    annotation: &Annotation,
) -> Result<Measurement, CaptionError> {
    let scale = scales.of(editor, page, entry, annotation);
    let measured = scale.and_then(|scale| match annotation.kind {
        AnnotationKind::Polygon => scale.area_of(annotation),
        _ => scale.length_of(annotation),
    });
    measured.map_err(CaptionError::Unmeasured)
}

/// Whether `annotation` shows `text` and nothing else.
fn says(annotation: &Annotation, text: &str) -> bool {
    let is_shown = !matches!(
        annotation.payload,
        AnnotationPayload::Line { caption: false, .. }
    );
    is_shown && annotation.rich_text.is_none() && annotation.contents.as_deref() == Some(text)
}

/// Writes `annotation`, which `reference` is, with `text` for its caption.
fn caption(
    editor: &mut DocumentEditor,
    reference: ObjRef,
    mut annotation: Annotation,
    text: &str,
) -> Result<(), CaptionError> {
    annotation.contents = Some(text.to_owned());
    annotation.rich_text = None;
    if let AnnotationPayload::Line { caption, .. } = &mut annotation.payload {
        *caption = true;
    }
    annotate::update(editor, reference, &annotation).map_err(CaptionError::Annotate)
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::*;

    /// The three that are drawn along points can be one, by the name its own table has.
    #[test]
    fn a_line_a_polyline_and_a_polygon_can_be_dimensions() {
        let points = [(0.0, 0.0), (30.0, 0.0), (30.0, 40.0)];
        for (annotation, intent) in [
            (Annotation::line(points[0], points[1]), "LineDimension"),
            (Annotation::polyline(&points), "PolyLineDimension"),
            (Annotation::polygon(&points), "PolygonDimension"),
        ] {
            assert!(!annotation.is_dimension());
            let mut other = annotation.clone();
            other.intent = Some("Dimension".into());
            assert!(!other.is_dimension());
            let dimension = other.dimension();
            assert!(dimension.is_dimension());
            assert_eq!(dimension.intent.as_deref(), Some(intent));
            if let AnnotationPayload::Line { caption, .. } = dimension.payload {
                assert!(caption, "a line has an entry that says so");
            }
        }
        // Another's name makes none, and no other kind has one.
        let mut line = Annotation::line(points[0], points[1]);
        line.intent = Some("PolygonDimension".into());
        assert!(!line.is_dimension());
        let mut square = Annotation::square((0.0, 0.0, 30.0, 40.0));
        square.intent = Some("LineDimension".into());
        assert!(!square.is_dimension());
        assert_eq!(square.clone().dimension(), square);
    }

    /// A refusal says what it is, and what it comes from.
    #[test]
    fn a_refusal_says_why() {
        let unmeasured = CaptionError::Unmeasured(Unmeasured::NoFormats("A"));
        assert_eq!(
            unmeasured.to_string(),
            "it is not measured: its measure has no number formats at /A"
        );
        assert!(unmeasured.source().is_some());
        let unwritten = CaptionError::Annotate(AnnotateError::NoAnnotation);
        assert!(unwritten
            .to_string()
            .starts_with("its caption was not written: "));
        assert!(unwritten.source().is_some());
        assert!(CaptionError::NotADimension.source().is_none());
    }
}
