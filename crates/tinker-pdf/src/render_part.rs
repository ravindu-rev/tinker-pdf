//! One part of a page rendered on its own: a form XObject the page names, or
//! one of its annotations.
//!
//! # Through the page's own pipeline, and nothing beside it
//!
//! Ruling 5 is about tiles, and what it says generalises: a render of part of
//! a page is the page's pipeline with less in it, never a second
//! implementation. So both entry points here go through `Page::render_layer`,
//! which is the whole of what `Page::render` does — the same scale clamp, the
//! same view transform, the same canvas, the same `Renderer`, the same warnings
//! and the same conversion at the end — and differ from a page only in *what
//! is painted* and *which rectangle of the page is the default viewport*:
//!
//! - a form is painted by interpreting `/Name Do` with the identity matrix, so
//!   the interpreter reaches the form exactly as the page's own content does —
//!   `/Matrix`, the `/BBox` clip, a transparency group, `/OC`, its own
//!   `/Resources` — and the viewport is the form's bounding box on the page;
//! - an annotation is painted by the code `Page::render` draws every
//!   annotation with (`annots.rs`), and the viewport is its `/Rect`.
//!
//! Which is why each is **byte-equal to its rectangle of a page that draws it
//! and nothing else there**: `render_parts.rs` holds both to that.
//!
//! # How a part is named
//!
//! A form by its **resource name in the page's `/XObject` dictionary** — the
//! name the page's own content would `Do` it by, and the only name a form has
//! that means "as this page places it". A form reachable only from inside
//! another form's resources has no placement on the page to render it at, so
//! it is not addressable here. An annotation by its **index in `/Annots`**,
//! which is the index [`Page::annotations`] reports it at: `Annotation`'s
//! `reference` is `None` for a direct dictionary, so the index is the one
//! handle every entry has.
//!
//! # What comes back when a part cannot be drawn
//!
//! A typed [`RenderPartError`] rather than a blank bitmap. A page renders
//! whatever it can because a reader wants the page (ruling 2); a caller asking
//! for one part asked a question about that part, and a white rectangle is a
//! wrong answer that looks like a right one. Every reason `Page::render` has
//! for silently drawing nothing — a hidden flag, a pop-up, a reply, no
//! appearance, a collapsed box — is a named [`NotDrawn`] here.

use tinker_pdf_content::{interpret, FontSource, Matrix, TextDevice, TextPage, TextWarning};
use tinker_pdf_cos::appearance::AppearanceKind;
use tinker_pdf_cos::{marks_a_view, Dict, Listed, Object, Replies};

use crate::annotations::MAX_ANNOTS;
use crate::three_d::on_page::{is_3d, Artworks, Scenes, Sitting};
use crate::three_d::ArtworkRendering;
use crate::{annots, resources, Bitmap, Page, RenderOptions};

/// Why [`Page::render_form`] or [`Page::render_annotation`] drew nothing.
///
/// What there is instead of the picture of a note, in a list of a page's notes:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions};
/// use tinker_pdf::RenderPartError;
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let told = match page.render_annotation(3, &RenderOptions::default()) {
///     Ok(picture) => format!("{} by {} pixels", picture.width, picture.height),
///     Err(RenderPartError::AnnotationNotDrawn { why, .. }) => format!("Nothing: {why}."),
///     Err(other) => format!("No picture: {other}."),
/// };
/// assert_eq!(told, "No picture: no annotation at index 3: the page has 0.");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RenderPartError {
    /// The page's `/Resources` have no `/XObject` of this name.
    ///
    /// Remedy: name a form that the page's resources have.
    NoSuchXObject {
        /// The name asked for, as text (lossily, if it was not UTF-8).
        name: String,
    },
    /// The XObject is not a form: an image, a PostScript XObject, or a stream
    /// with no `/Subtype` (8.8, Table 87).
    ///
    /// Remedy: name a form: an image is read by `Page::images`.
    NotAForm {
        /// The name asked for.
        name: String,
        /// Its `/Subtype`, or `None` when it has none.
        subtype: Option<String>,
    },
    /// A form whose stream could not be read.
    ///
    /// Remedy: get a whole copy of the file.
    UnreadableForm {
        /// The name asked for.
        name: String,
    },
    /// There is no entry at this index of `/Annots`.
    ///
    /// Remedy: name an annotation that the page has. They count from 0.
    NoSuchAnnotation {
        /// The index asked for.
        index: usize,
        /// How many entries [`Page::annotations`] reports.
        count: usize,
    },
    /// The annotation exists and has nothing to draw.
    AnnotationNotDrawn {
        /// The index asked for.
        index: usize,
        /// Why.
        why: NotDrawn,
    },
}

/// Why an annotation that exists draws nothing — each a reason `Page::render`
/// skips one silently, named here because a caller asked for this one.
///
/// The flags and the layers an annotation is in are read for the render's usage
/// ([`crate::RenderOptions::usage`], `docs/design/render-usage.md`): `Hidden`
/// in every usage, `Invisible` on a subtype ISO 32000 does not define in every
/// usage, `NotPrinted` in a print render, `NoView` in any other, and
/// `OptionalContentOff` under the states the render's usage gives.
///
/// A note that is only for the screen, asked for as it will be printed:
///
/// ```
/// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder, RenderOptions};
/// use tinker_pdf::{NotDrawn, RenderPartError, Usage};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let mut note = Annotation::square((20.0, 20.0, 80.0, 80.0));
/// # note.colour = Some(vec![0.0, 0.0, 1.0]);
/// # note.flags = note.flags.with_print(false);
/// # annotate::add(&mut editor, 0, &note)?;
/// # let page = Document::open(editor.save(&Default::default()))?.page(0).ok_or("no page")?;
/// let printed = RenderOptions { usage: Some(Usage::Print), ..RenderOptions::default() };
/// let why = match page.render_annotation(0, &printed) {
///     Err(RenderPartError::AnnotationNotDrawn { why, .. }) => Some(why),
///     _ => None,
/// };
/// assert_eq!(why, Some(NotDrawn::NotPrinted));
/// assert!(page.render_annotation(0, &RenderOptions::default()).is_ok());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NotDrawn {
    /// The `/Annots` entry is not a dictionary.
    ///
    /// Remedy: repair the document first (`Document::repaired`), or remove that
    /// entry.
    NotADictionary,
    /// `/F` sets Hidden (12.5.3): never drawn, in any usage.
    ///
    /// Remedy: take the flag off with `DocumentEditor::update_annotation`,
    /// where it is to be seen.
    Hidden,
    /// `/F` sets Invisible on an annotation whose `/Subtype` is none ISO
    /// 32000 defines, or that has none (12.5.3): an unknown annotation,
    /// drawn in no usage.
    ///
    /// Remedy: take the flag off with `DocumentEditor::update_annotation`,
    /// where it is to be seen.
    Invisible,
    /// `/F` sets NoView in a render for the screen — no usage, view or
    /// export (12.5.3); a print render draws it where `/F` sets Print.
    ///
    /// Remedy: render for a print, or take the flag off with
    /// `DocumentEditor::update_annotation`.
    NoView,
    /// `/F` does not set Print, in a print render (12.5.3).
    ///
    /// Remedy: render for the screen, or set the flag with
    /// `DocumentEditor::update_annotation`.
    NotPrinted,
    /// The annotation's `/OC` (12.5.2 Table 166), or that of the form that is its
    /// appearance (8.10.2 Table 95), is off under the render's optional-content
    /// states (8.11.3.3).
    ///
    /// Remedy: turn the layer on, for the render or in the document
    /// (`DocumentEditor::set_layer_visible`).
    OptionalContentOff,
    /// A `/Popup`: the window its parent opens, not a mark on the page.
    ///
    /// Remedy: ask for the annotation that opens the window.
    Popup,
    /// A reply to another markup annotation of the page (12.5.6.2 Table 170, `/IRT`),
    /// which a reader does not show by itself but in the thread that one begins
    /// ([`crate::review`]). A subordinate of a group (`/RT /Group`) is none.
    ///
    /// Remedy: ask for the annotation that it answers.
    Reply,
    /// No `/Rect` that is four finite numbers enclosing some area.
    ///
    /// Remedy: give it a rectangle with `DocumentEditor::update_annotation`.
    NoRect,
    /// No normal appearance: no `/AP /N`, or an `/AS` naming a state the
    /// appearance dictionary does not have (12.5.5).
    ///
    /// Remedy: draw one with `DocumentEditor::redraw_annotation`.
    NoAppearance,
    /// An appearance stream that could not be decoded.
    ///
    /// Remedy: draw another with `DocumentEditor::redraw_annotation`.
    UnreadableAppearance,
    /// A `/BBox` and `/Matrix` that collapse to nothing, so there is no box to
    /// fit onto `/Rect` (12.5.5).
    ///
    /// Remedy: draw another with `DocumentEditor::redraw_annotation`.
    Degenerate,
    /// A 3D annotation whose artwork was to be drawn, by the render's options or
    /// because there is no normal appearance to draw, and cannot be: what a page
    /// reports as [`crate::RenderWarning::UndrawnArtwork`].
    ///
    /// Remedy: ask what is wrong with the artwork by `Page::artworks`.
    UndrawnArtwork,
    /// A markup annotation made for a view of a 3D annotation (13.6.6, `/ExData`)
    /// that is not what the page shows there: that annotation opens with another
    /// view, or shows its normal appearance, or is not on the page.
    ///
    /// Remedy: show the view that it is of, or make it again for the one that
    /// is shown.
    ViewNotShown,
}

impl core::fmt::Display for NotDrawn {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            NotDrawn::NotADictionary => "the entry is not a dictionary",
            NotDrawn::Hidden => "its Hidden flag hides it",
            NotDrawn::Invisible => "its Invisible flag hides an annotation of an unknown type",
            NotDrawn::NoView => "its NoView flag keeps it off the screen",
            NotDrawn::NotPrinted => "its Print flag is clear and the render is for print",
            NotDrawn::OptionalContentOff => "its optional content is off",
            NotDrawn::Popup => "it is a pop-up window",
            NotDrawn::Reply => "it is a reply, shown with what it answers",
            NotDrawn::NoRect => "it has no usable /Rect",
            NotDrawn::NoAppearance => "it has no normal appearance",
            NotDrawn::UnreadableAppearance => "its appearance stream cannot be read",
            NotDrawn::Degenerate => "its appearance box collapses to nothing",
            NotDrawn::UndrawnArtwork => {
                "its 3D artwork cannot be drawn and no normal appearance stands for it"
            }
            NotDrawn::ViewNotShown => "it is made for a view of a 3D annotation that is not shown",
        })
    }
}

impl core::fmt::Display for RenderPartError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            RenderPartError::NoSuchXObject { name } => {
                write!(f, "the page has no XObject named /{name}")
            }
            RenderPartError::NotAForm { name, subtype } => match subtype {
                Some(subtype) => write!(f, "/{name} is a /{subtype} XObject, not a form"),
                None => write!(f, "/{name} has no /Subtype, so it is not a form"),
            },
            RenderPartError::UnreadableForm { name } => {
                write!(f, "the form /{name} could not be read")
            }
            RenderPartError::NoSuchAnnotation { index, count } => {
                write!(f, "no annotation at index {index}: the page has {count}")
            }
            RenderPartError::AnnotationNotDrawn { index, why } => {
                write!(f, "annotation {index} draws nothing: {why}")
            }
        }
    }
}

impl std::error::Error for RenderPartError {}

impl Page {
    /// One form XObject the page names, rendered on its own, where the page
    /// places it.
    ///
    /// `name` is the form's resource name in the page's `/XObject` dictionary,
    /// without the slash and with any `#xx` escapes already decoded — `b"Fm0"`
    /// for `/Fm0`. The form is drawn with the identity matrix, which is where a
    /// page that says `/Fm0 Do` with no `cm` in front of it draws it: its own
    /// `/Matrix`, its `/BBox` clip, a transparency group and `/OC` all apply,
    /// because the page's interpreter is what draws it.
    ///
    /// The bitmap is the form's bounding box on the page — `/BBox` through
    /// `/Matrix`, in the page's pixels, rounded outward and trimmed to the page
    /// — unless `options.region` names a rectangle, which then wins exactly as
    /// it does for [`Page::render`]. A form with no `/BBox` gets the whole page.
    /// Everything else in `options` means what it means for a page;
    /// `annotations` has nothing to draw.
    ///
    /// **It is byte-equal to the same rectangle of the page** when the page
    /// draws that form there and nothing else, which is the test that holds it.
    ///
    /// # Errors
    ///
    /// [`RenderPartError::NoSuchXObject`], [`RenderPartError::NotAForm`] with
    /// its `/Subtype`, or [`RenderPartError::UnreadableForm`].
    ///
    /// A drawing that a page is made of, by the name that the page has for it:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, FormXObject, RenderOptions};
    /// # let mut builder = DocumentBuilder::new();
    /// # let seal = FormXObject {
    /// #     bbox: [20.0, 20.0, 60.0, 80.0],
    /// #     matrix: None,
    /// #     group: None,
    /// #     content: b"0 0 200 100 re f",
    /// # };
    /// # builder.add_form(b"Seal", &seal);
    /// # builder.add_page(200.0, 100.0, |page| {
    /// #     page.form(b"Seal");
    /// # });
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let seal = page.render_form(b"Seal", &RenderOptions::default())?;
    /// assert_eq!((seal.width, seal.height), (40, 60), "as large as its own box");
    /// assert!(page.render_form(b"Signature", &RenderOptions::default()).is_err());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn render_form(
        &self,
        name: &[u8],
        options: &RenderOptions,
    ) -> Result<Bitmap, RenderPartError> {
        let text = || String::from_utf8_lossy(name).into_owned();
        // One operation for the whole door, this scope's reading of the name
        // included: it is work the door does before the render starts, and
        // the form it reads here is the one the render's `Do` draws.
        let op = self.render_operation(options, options.usage);
        let resources = crate::resources::PageResources::new_in(
            &self.doc,
            &self.inner,
            self.fonts.as_ref(),
            op.clone(),
        );
        let subtype = resources
            .xobject_subtype(name)
            .ok_or_else(|| RenderPartError::NoSuchXObject { name: text() })?;
        if subtype.as_deref() != Some(b"Form".as_slice()) {
            return Err(RenderPartError::NotAForm {
                name: text(),
                subtype: subtype.map(|s| String::from_utf8_lossy(&s).into_owned()),
            });
        }
        let form = resources
            .form(name)
            .ok_or_else(|| RenderPartError::UnreadableForm { name: text() })?;

        // `/BBox` in form space, through `/Matrix` into the page's default
        // space — which is user space here, the form being placed with the
        // identity — as the axis-aligned rectangle of its four corners.
        let frame = form.bbox.map(|[x0, y0, x1, y1]| {
            bounds([(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| form.matrix.apply(x, y)))
        });

        let mut content = b"/".to_vec();
        content.extend_from_slice(&escaped(name));
        content.extend_from_slice(b" Do");
        Ok(
            self.render_layer(options, frame, op, |renderer, resources| {
                through_controls!(options.cull, options.black, renderer, |device| {
                    interpret(&content, Matrix::IDENTITY, device, resources);
                });
            }),
        )
    }

    /// One of the page's annotations, rendered on its own over the page's
    /// white.
    ///
    /// `index` is its position in `/Annots`, which is its position in
    /// [`Page::annotations`]. It is drawn by the code [`Page::render`] draws
    /// every annotation with — its flags and `/OC` read for `options.usage`
    /// (12.5.3), 12.5.5's fit of the normal appearance onto `/Rect`, the
    /// `/BBox` clip, the appearance's own resources, and `/NoZoom` and
    /// `/NoRotate` placed for `options.magnification` and the page's `/Rotate`,
    /// and a 3D annotation's artwork in place of its appearance where
    /// `options.artwork` has it so — and the bitmap is `/Rect`, placed as the
    /// appearance is, in the
    /// page's pixels, rounded outward and trimmed to the page, unless
    /// `options.region` names a rectangle. `options.annotations`, `widgets`,
    /// `other_annotations` and `content` are not consulted: asking for one
    /// annotation is asking for it drawn alone, where the usage draws it.
    ///
    /// **It is byte-equal to the same rectangle of the page rendered with
    /// annotations on**, where the page draws nothing else there.
    ///
    /// # Errors
    ///
    /// [`RenderPartError::NoSuchAnnotation`] for an index past the list, and
    /// [`RenderPartError::AnnotationNotDrawn`] with the [`NotDrawn`] reason for
    /// an entry that exists and draws nothing.
    ///
    /// Each note of a page as a small picture, to be listed beside it:
    ///
    /// ```
    /// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder, RenderOptions};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// # for mut note in [
    /// #     Annotation::square((20.0, 20.0, 80.0, 60.0)),
    /// #     Annotation::circle((90.0, 20.0, 120.0, 50.0)),
    /// # ] {
    /// #     note.colour = Some(vec![0.0, 0.0, 1.0]);
    /// #     annotate::add(&mut editor, 0, &note)?;
    /// # }
    /// # let page = Document::open(editor.save(&Default::default()))?.page(0).ok_or("no page")?;
    /// let mut sizes = Vec::new();
    /// for index in 0..page.annotations().len() {
    ///     let picture = page.render_annotation(index, &RenderOptions::default())?;
    ///     sizes.push((picture.width, picture.height));
    /// }
    /// assert_eq!(sizes, [(60, 40), (30, 30)]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn render_annotation(
        &self,
        index: usize,
        options: &RenderOptions,
    ) -> Result<Bitmap, RenderPartError> {
        self.render_annotation_appearance(index, AppearanceKind::Normal, options)
    }

    /// [`Page::render_annotation`], with the annotation shown by its appearance of
    /// `kind` (12.5.5): the rollover one, for while the pointer is over it, or the down
    /// one, for while it is pressed.
    ///
    /// That is the one for the state its `/AS` names, where it has one for each of a
    /// number of states. An annotation that has none is shown by its normal one, which is
    /// the default of the other two (Table 168); and so is one that has none for the
    /// state it is in, of which the standard says nothing. [`Annotation::appearances`]
    /// says which there are.
    ///
    /// A render of the page, [`Page::render`] and the rest, shows every annotation by its
    /// normal one. A 3D annotation that `options.artwork` has show its artwork shows that
    /// here too, in the place of whichever is asked for.
    ///
    /// [`Annotation::appearances`]: crate::Annotation::appearances
    ///
    /// # Errors
    ///
    /// As [`Page::render_annotation`].
    ///
    /// What a button looks like while the pointer is over it, which is as it always looks where it
    /// has nothing for that:
    ///
    /// ```
    /// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder, RenderOptions};
    /// use tinker_pdf::AppearanceKind;
    ///
    /// # let mut lit = DocumentBuilder::new();
    /// # lit.add_page(60.0, 40.0, |page| page.raw(b"1 0.8 0 rg 0 0 60 40 re f"));
    /// # let lit = Document::open(lit.finish())?.page(0).ok_or("no page")?.display_list();
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// # let mut button = Annotation::square((20.0, 20.0, 80.0, 60.0));
    /// # button.colour = Some(vec![0.0, 0.0, 1.0]);
    /// # let button = annotate::add(&mut editor, 0, &button)?;
    /// # annotate::set_appearance(&mut editor, button, AppearanceKind::Rollover, None, &lit)?;
    /// # let page = Document::open(editor.save(&Default::default()))?.page(0).ok_or("no page")?;
    /// let shown = |kind| page.render_annotation_appearance(0, kind, &RenderOptions::default());
    /// let always = page.render_annotation(0, &RenderOptions::default())?;
    /// assert_eq!(shown(AppearanceKind::Normal)?.data, always.data);
    /// assert_ne!(shown(AppearanceKind::Rollover)?.data, always.data);
    /// assert_eq!(shown(AppearanceKind::Down)?.data, always.data, "it has none for this");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn render_annotation_appearance(
        &self,
        index: usize,
        kind: AppearanceKind,
        options: &RenderOptions,
    ) -> Result<Bitmap, RenderPartError> {
        let entries = self.annots_entries();
        let dict = self.annotation_dict(&entries, index)?;
        let annotation = Listed {
            dict: &dict,
            place: index,
            replies: &Replies::among(&entries),
        };
        let not_drawn = |why| RenderPartError::AnnotationNotDrawn { index, why };

        // The operation is made before the appearance is decoded, so the
        // decode counts too.
        let op = self.render_operation(options, options.usage);
        let doc = &self.doc;
        let scope = self.inner.resources.as_ref();
        let prepared = annots::prepare(doc, scope, &annotation, kind, &op);
        let (mut artwork, mut markup) = (None, None);
        if is_3d(doc, &dict) && options.artwork != ArtworkRendering::Never {
            let mut artworks = Artworks::of(doc, &self.inner, &entries);
            artwork = annots::artwork_of(doc, &annotation, &op, &prepared, &mut artworks);
        } else if let (Ok(appearance), true) = (&prepared, marks_a_view(&**doc, &dict)) {
            let asked = options.artwork;
            let mut artworks = Artworks::of(doc, &self.inner, &entries);
            markup = annots::markup_of(doc, &dict, appearance, &op, asked, &mut artworks);
            if markup.is_none() {
                return Err(not_drawn(NotDrawn::ViewNotShown));
            }
        }
        // 12.5.3's `/NoZoom` and `/NoRotate` move the box with the appearance.
        let placement = annots::Placement::new(options.magnification, self.inner.rotation);
        let rect = match (&prepared, &artwork) {
            (Ok(appearance), _) => appearance.placed_rect(placement),
            (Err(_), Some(artwork)) => artwork.placed_rect(placement),
            (Err(why), None) => return Err(not_drawn(*why)),
        };
        let mut undrawn = None;
        let bitmap = self.render_layer(options, Some(rect), op, |renderer, resources| {
            let mut sitting = Sitting {
                doc,
                provider: self.fonts.as_ref(),
                op: resources.operation(),
                placement,
                asked: options.artwork,
                scenes: &mut Scenes::default(),
            };
            through_controls!(options.cull, options.black, renderer, |device| {
                let markup = markup.as_ref();
                if markup.is_some_and(|markup| !markup.is_seen(index, &mut sitting, device)) {
                    undrawn = Some(NotDrawn::ViewNotShown);
                    return;
                }
                let artwork = artwork.as_ref();
                let artwork = artwork.is_some_and(|artwork| artwork.draw(&mut sitting, device));
                match &prepared {
                    _ if artwork => {}
                    Ok(appearance) => annots::draw_prepared(
                        doc,
                        appearance,
                        sitting.provider,
                        device,
                        sitting.op,
                        placement,
                    ),
                    Err(_) => undrawn = Some(NotDrawn::UndrawnArtwork),
                }
            });
        });
        match undrawn {
            Some(why) => Err(not_drawn(why)),
            None => Ok(bitmap),
        }
    }

    /// The text one of the page's annotations draws, read as
    /// [`Page::text`] reads the page's own.
    ///
    /// `index` is its position in `/Annots`, as for
    /// [`Page::render_annotation`], and what is read is exactly what that
    /// draws with the default [`RenderOptions`], but that of a 3D annotation it
    /// is always the normal appearance, and that a markup made for a view of one is
    /// read whether or not that view is shown: its flags and the layers it is
    /// in read for a render with no usage (12.5.3), the normal appearance in its
    /// `/AS` state, 12.5.5's fit onto `/Rect`, its `/BBox` clip, its names resolved
    /// in its own `/Resources`, or the page's where it brings none, and `/NoZoom` and
    /// `/NoRotate` placed for a
    /// magnification of 1 and the page's `/Rotate`. The characters are in
    /// page user space, y upward, as [`Page::text`]'s are, and each line is in
    /// logical order (ruling 14). A sequence the appearance opens is in the
    /// appearance stream, so its characters carry that stream's reference,
    /// packed `num << 16 | gen`, as [`TextChar::stream`](crate::TextChar)
    /// (14.7.4.2), and a structure element naming it there finds them. A font
    /// the appearance names and cannot resolve is a
    /// [`TextWarning::UnknownFont`]. [`Page::text`] reads none of it.
    ///
    /// # Errors
    ///
    /// [`Page::render_annotation`]'s: [`RenderPartError::NoSuchAnnotation`]
    /// for an index past the list, and [`RenderPartError::AnnotationNotDrawn`]
    /// with the [`NotDrawn`] reason for an entry that draws nothing.
    ///
    /// What was written into the boxes on a page, as they show it:
    ///
    /// ```
    /// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// # let paper = (20.0, 20.0, 180.0, 60.0);
    /// # annotate::add(&mut editor, 0, &Annotation::free_text(paper, "Paid", "/Helv 12 Tf 0 g"))?;
    /// # let page = Document::open(editor.save(&Default::default()))?.page(0).ok_or("no page")?;
    /// let boxes = page.annotations().len();
    /// let mut lines = Vec::new();
    /// for index in 0..boxes {
    ///     lines.push(page.annotation_text(index)?.plain_text().trim().to_string());
    /// }
    /// assert_eq!(lines, ["Paid"]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn annotation_text(&self, index: usize) -> Result<TextPage, RenderPartError> {
        let entries = self.annots_entries();
        let annotation = Listed {
            dict: &self.annotation_dict(&entries, index)?,
            place: index,
            replies: &Replies::among(&entries),
        };
        // A text extraction's operation, as `Page::text`'s: no glyph a font
        // does not carry is reported, and no provider is consulted.
        let op = resources::Operation::new(None).reporting_no_glyphs();
        let scope = self.inner.resources.as_ref();
        let kind = AppearanceKind::Normal;
        let appearance = annots::prepare(&self.doc, scope, &annotation, kind, &op)
            .map_err(|why| RenderPartError::AnnotationNotDrawn { index, why })?;
        let placement = annots::Placement::new(1.0, self.inner.rotation);
        let mut device = self.ending_lines_with_cells(TextDevice::new());
        let missing =
            annots::read_prepared(&self.doc, &appearance, None, &mut device, &op, placement);
        for name in missing {
            device.warn(TextWarning::UnknownFont { name });
        }
        let mut page = device.finish();
        self.put_in_logical_order(&mut page);
        Ok(page)
    }

    /// The annotation dictionary at `index` of `entries`, the page's `/Annots`, as
    /// [`Page::render_annotation`] and [`Page::annotation_text`] look it up.
    fn annotation_dict(&self, entries: &[Object], index: usize) -> Result<Dict, RenderPartError> {
        let count = entries.len().min(MAX_ANNOTS);
        let entry = entries
            .get(index)
            .filter(|_| index < count)
            .ok_or(RenderPartError::NoSuchAnnotation { index, count })?;
        let annotation = self.doc.resolve(entry);
        let annotation = annotation.as_dict().cloned();
        annotation.ok_or(RenderPartError::AnnotationNotDrawn {
            index,
            why: NotDrawn::NotADictionary,
        })
    }

    /// The page's `/Annots` array, resolved, or nothing.
    pub(crate) fn annots_entries(&self) -> Vec<Object> {
        let Ok(object) = self.doc.get(self.inner.reference) else {
            return Vec::new();
        };
        let Some(dict) = object.as_dict() else {
            return Vec::new();
        };
        self.doc
            .resolve_key(dict, self.doc.intern(b"Annots"))
            .as_array()
            .map(<[Object]>::to_vec)
            .unwrap_or_default()
    }
}

/// The axis-aligned rectangle of four points, as `(x0, y0, x1, y1)`.
fn bounds(corners: [(f64, f64); 4]) -> (f64, f64, f64, f64) {
    let mut out = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    for (x, y) in corners {
        out = (out.0.min(x), out.1.min(y), out.2.max(x), out.3.max(y));
    }
    out
}

/// A name's bytes as a content stream spells them (7.3.5): regular characters
/// as they are, and everything else — white space, a delimiter, `#` itself,
/// and any byte outside `!`..`~` — as `#` and two hex digits, so that the name
/// the interpreter reads back is the name the caller gave.
fn escaped(name: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(name.len());
    for &byte in name {
        let regular = (0x21..=0x7E).contains(&byte)
            && !matches!(
                byte,
                b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%' | b'#'
            );
        if regular {
            out.push(byte);
        } else {
            out.extend_from_slice(format!("#{byte:02X}").as_bytes());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_escaped_so_the_interpreter_reads_it_back() {
        assert_eq!(escaped(b"Fm0"), b"Fm0");
        assert_eq!(escaped(b"a b"), b"a#20b");
        assert_eq!(escaped(b"x#y/z"), b"x#23y#2Fz");
        assert_eq!(escaped(&[0x00, 0xFF]), b"#00#FF");
    }
}
