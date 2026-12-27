//! Drawing on the pages of an opened document with everything a new page is
//! drawn with.
//!
//! Feature documentation: `docs/features/editing.md`, *Drawing on a page*.
//!
//! A [`DocumentBuilder`] makes a document and a [`DocumentEditor`] changes
//! one, and what is drawn on a new page — a line of text, a path, an image, a
//! placed page — is wanted on an old one as well: a number in a corner, an
//! approval, a logo. [`Stamps`] holds a builder for that. A page drawn on it
//! is as large as the editor's page is shown and the same way up, and
//! [`Stamps::apply`] brings what was drawn into the document: each page's as a
//! form XObject (8.10) that [`DocumentEditor::stamp`] draws over the page or
//! under it, so the page's own content is not touched, with the fonts and the
//! images they share brought once and two that are alike drawn as one form.
//!
//! # What the document says of itself stays true
//!
//! A document whose catalog says its content is marked (14.7.1) has every
//! piece of it either in its structure or marked as an artifact (14.8.2.2),
//! and what is stamped on its pages is in no structure, so there it is an
//! artifact. A document that claims to be PDF/A is drawn on under that claim:
//! the builder refuses what its part of ISO 19005 forbids — a font that is
//! not embedded, a colour its output intent does not give a meaning, a
//! transparency in part 1 — as it refuses it in a document built under the
//! same profile, and [`DocumentBuilder::refusals`] says what.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use tinker_pdf_cos::pages::{self, Page};
use tinker_pdf_cos::write::StreamData;
use tinker_pdf_cos::{
    ArchivalLevel, ArchivalPart, ArchivalProfile, CosDocument, DeviceSpace, Dict, DocumentBuilder,
    DocumentEditor, ObjRef, Object, OpenError, PageBuilder, PageForm, Rect, Resolve,
    StampPlacement,
};

use crate::marks::Entries;
use crate::output_intents::intents_in;
use crate::pdfa::{claimed_part, Part};

/// The name of the one form a form made here draws, in its resources
/// ([`form_around`]).
pub(crate) const SHOWN: &[u8] = b"Shown";

/// What is to be drawn on the pages of an opened document, made with a
/// builder of its own.
///
/// ```
/// use tinker_pdf::{Document, DocumentBuilder, StampPlacement, Stamps, WriteOptions};
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// # let mut made = DocumentBuilder::new();
/// # made.add_page(200.0, 100.0, |_| {});
/// let document = Document::open(made.finish())?;
/// let mut editor = document.editor();
/// let mut stamps = Stamps::new(&editor)?;
/// stamps.draw(0, StampPlacement::Over, |_, page| page.fill_rect(10.0, 10.0, 80.0, 4.0, 0.5));
/// assert!(stamps.apply(&mut editor));
/// let stamped = editor.save(&WriteOptions::default());
/// # assert!(Document::open(stamped).is_ok());
/// # Ok(())
/// # }
/// ```
pub struct Stamps {
    /// The document as the editor had it when this was made.
    view: Arc<CosDocument>,
    /// The pages it had then, in order.
    pages: Vec<ObjRef>,
    builder: DocumentBuilder,
    /// The builder's pages, in the order they were pushed.
    drawn: Vec<Drawn>,
    /// Whether the document says its content is marked, so that what is in no
    /// structure is an artifact.
    marked: bool,
}

/// What one page of the builder is drawn on.
struct Drawn {
    /// The place the page had when this was made.
    index: u32,
    /// The page as it is shown to the page's own space.
    matrix: [f64; 6],
    placement: StampPlacement,
}

/// How one drawing is laid on its page ([`Stamps::lay`]).
#[derive(Default)]
pub(crate) struct Laying {
    /// What the form's dictionary has besides what makes it one.
    pub(crate) entries: Dict,
    /// The property list of the artifact it is, where it is one whatever the
    /// document says of itself.
    pub(crate) artifact: Option<Dict>,
    /// The name of the stamp on the page it is drawn in the place of.
    pub(crate) over: Option<Vec<u8>>,
}

impl Stamps {
    /// Nothing yet, for the pages `editor` has now.
    ///
    /// # Errors
    ///
    /// [`DocumentEditor::view`]'s: a document whose bytes cannot all be
    /// fetched.
    pub fn new(editor: &DocumentEditor) -> Result<Stamps, OpenError> {
        let view = editor.view()?;
        // Counting builds the page index, which every page drawn on is then
        // looked up in rather than walked to.
        let _ = pages::count(&view);
        let pages = editor.page_refs();
        let builder = builder_for(&view);
        let marked = is_marked(&*view);
        Ok(Stamps {
            view,
            pages,
            builder,
            drawn: Vec::new(),
            marked,
        })
    }

    /// The builder what is drawn is made with: where a font, an image, a
    /// graphics state or a form is registered, before the page that names it
    /// is drawn.
    ///
    /// The same picture in the corner of every page, which the file has once:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, ImageData, StampPlacement, Stamps};
    /// # let mut made = DocumentBuilder::new();
    /// # for _ in 0..3 {
    /// #     made.add_page(200.0, 100.0, |_| {});
    /// # }
    /// # let mut editor = Document::open(made.finish())?.editor();
    /// let mut stamps = Stamps::new(&editor)?;
    /// let logo = ImageData::Gray8 { width: 2, height: 1, data: &[0, 128] };
    /// assert!(stamps.builder().add_image(b"Logo", &logo));
    /// for page in 0..editor.page_count() {
    ///     let (width, height) = stamps.page_size(page).ok_or("no page")?;
    ///     stamps.draw(page, StampPlacement::Over, |_, page| {
    ///         page.image(b"Logo", width - 30.0, height - 20.0, 20.0, 10.0);
    ///     });
    /// }
    /// assert!(stamps.apply(&mut editor));
    /// let document = Document::open(editor.save(&Default::default()))?;
    /// let pictures = document.pages().into_iter().map(|page| page.images()[0].reference);
    /// assert_eq!(pictures.collect::<std::collections::BTreeSet<_>>().len(), 1);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn builder(&mut self) -> &mut DocumentBuilder {
        &mut self.builder
    }

    /// How wide and how high page `index` is shown, in points: its crop box,
    /// turned as the page is. `None` past the last page.
    #[must_use]
    pub fn page_size(&self, index: u32) -> Option<(f64, f64)> {
        pages::at(&self.view, index).map(|page| page.size())
    }

    /// Draws on page `index`, over what the page draws or under it.
    ///
    /// `draw` is given the builder and a page as large as page `index` is
    /// shown ([`Stamps::page_size`]), in points, whose origin is the corner
    /// shown at the lower left and whose `y` goes up the page as it is read,
    /// whatever its `/Rotate`, its crop box and its `/UserUnit` are. What it
    /// draws beyond the page's edges is cut off there.
    ///
    /// Drawn after and drawn over is on top: two drawings on one page are laid
    /// in the order they were drawn, those over the page after its content and
    /// those under it before, the last one lowest.
    ///
    /// Returns `false`, having drawn nothing, past the last page.
    pub fn draw(
        &mut self,
        index: u32,
        placement: StampPlacement,
        draw: impl FnOnce(&mut DocumentBuilder, &mut PageBuilder),
    ) -> bool {
        let Some(page) = pages::at(&self.view, index) else {
            return false;
        };
        let (width, height) = page.size();
        let mut drawn = self.builder.begin_page(width, height);
        draw(&mut self.builder, &mut drawn);
        self.builder.push_page(drawn);
        self.drawn.push(Drawn {
            index,
            matrix: as_shown(&page),
            placement,
        });
        true
    }

    /// A builder for the pages of `editor`'s document, that
    /// [`Stamps::of_builder`] takes: one that refuses what the document's
    /// claims forbid (`tinker_pdf::Stamps`' *What the document says of itself
    /// stays true*).
    ///
    /// # Errors
    ///
    /// [`Stamps::new`]'s.
    pub fn builder_for(editor: &DocumentEditor) -> Result<DocumentBuilder, OpenError> {
        Ok(builder_for(&editor.view()?))
    }

    /// What `builder` has on its pages, each of them drawn on the page of
    /// `editor`'s document that `places` says, over what that draws or under
    /// it: [`Stamps::draw`] for a caller that has pages in hand and no function
    /// to draw them by.
    ///
    /// A page of the builder is as large as the one it is for is shown
    /// ([`Stamps::page_size`]), its origin at the corner shown at the lower
    /// left.
    ///
    /// `None` where there are not as many places as pages, and where one is
    /// past the last page of the document.
    ///
    /// Pages that somebody drew are laid over the pages of a document:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, StampPlacement, Stamps};
    /// # let mut made = DocumentBuilder::new();
    /// # made.add_page(200.0, 100.0, |_| {});
    /// # made.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = Document::open(made.finish())?.editor();
    /// let mut builder = Stamps::builder_for(&editor)?;
    /// builder.add_page(200.0, 100.0, |page| page.fill_rect(10.0, 10.0, 80.0, 4.0, 0.5));
    /// let places = [(1, StampPlacement::Under)];
    /// let stamps = Stamps::of_builder(&editor, builder, &places)?.ok_or("no such page")?;
    /// assert!(stamps.apply(&mut editor));
    ///
    /// // Two pages for one place are not laid at all.
    /// let mut two = Stamps::builder_for(&editor)?;
    /// two.add_page(200.0, 100.0, |_| {});
    /// two.add_page(200.0, 100.0, |_| {});
    /// assert!(Stamps::of_builder(&editor, two, &places)?.is_none());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`Stamps::new`]'s.
    pub fn of_builder(
        editor: &DocumentEditor,
        builder: DocumentBuilder,
        places: &[(u32, StampPlacement)],
    ) -> Result<Option<Stamps>, OpenError> {
        let mut stamps = Stamps::new(editor)?;
        let drawn = places.iter().map(|(index, placement)| {
            let page = pages::at(&stamps.view, *index)?;
            Some(Drawn {
                index: *index,
                matrix: as_shown(&page),
                placement: *placement,
            })
        });
        let drawn: Option<Vec<Drawn>> = drawn.collect();
        let Some(drawn) = drawn.filter(|drawn| drawn.len() == builder.pages_there()) else {
            return Ok(None);
        };
        (stamps.builder, stamps.drawn) = (builder, drawn);
        Ok(Some(stamps))
    }

    /// Puts everything drawn on the pages of `editor`, the editor this was
    /// made for: each on the page it was drawn on, wherever in the document
    /// that page is by now, and at that place alone where the document has the
    /// page at several ([`DocumentEditor::part_page`]).
    ///
    /// Returns whether all of it is there. A page the editor no longer has is
    /// passed over.
    pub fn apply(self, editor: &mut DocumentEditor) -> bool {
        let _entry = editor.enter("stamps::Stamps::apply");
        self.lay(editor, |_| Vec::new()).is_some()
    }

    /// [`Stamps::apply`], each drawing laid as `how` says of it: of the first
    /// first, once each of them has a page that is at no other place. Returns
    /// the objects the pages have no longer where a drawing took a stamp's
    /// place, or `None` where not all of it is there.
    pub(crate) fn lay(
        self,
        editor: &mut DocumentEditor,
        how: impl FnOnce(&DocumentEditor) -> Vec<Laying>,
    ) -> Option<Vec<ObjRef>> {
        let mut gone = Vec::new();
        if self.drawn.is_empty() {
            return Some(gone);
        }
        // What is drawn of an encrypted document is its plaintext here too.
        if self.builder.holds_encrypted() {
            editor.note_encrypted_source();
        }
        let made = CosDocument::open(self.builder.finish()).ok()?;
        // Where each page drawn on is by now.
        let had = told_apart(&self.pages);
        let now = told_apart(&editor.page_refs()).into_iter().zip(0u32..);
        let now: HashMap<(ObjRef, u32), u32> = now.collect();
        let places = self.drawn.iter().map(|drawn| {
            let place = had.get(drawn.index as usize)?;
            now.get(place).copied()
        });
        let places: Vec<Option<u32>> = places.collect();
        let drawn: Vec<u32> = places.iter().flatten().copied().collect();
        part_pages(editor, &drawn);
        let mut how = how(editor).into_iter();
        let mut wanted = Vec::with_capacity(self.drawn.len());
        let mut laid = Vec::with_capacity(self.drawn.len());
        for (page, drawn) in (0u32..).zip(&self.drawn) {
            let how = how.next().unwrap_or_default();
            wanted.push(PageForm {
                page,
                matrix: Some(drawn.matrix),
                entries: how.entries,
            });
            let artifact = how.artifact.or_else(|| self.marked.then(Dict::new));
            laid.push((drawn.placement, artifact, how.over));
        }
        let forms = editor.import_pages_as_forms(&made, &wanted)?;
        let mut all = true;
        for ((index, form), (placement, artifact, over)) in places.into_iter().zip(forms).zip(laid)
        {
            let marked = artifact.as_ref().map(|list| (&b"Artifact"[..], list));
            let how = (placement, marked);
            let old = index.and_then(|index| {
                let over = over.as_deref();
                stamp_over(editor, index, form, over, how)
            });
            all &= old.is_some();
            gone.extend(old.into_iter().flatten());
        }
        all.then_some(gone)
    }

    /// The document drawn on, as it was when this was made.
    pub(crate) fn view(&self) -> &CosDocument {
        &self.view
    }
}

/// Has the page at `index` draw `form`: in the place of the stamp `over`, where
/// that is given and the page can draw something else there, and otherwise over
/// or under all it draws, as `how` says with the marked-content sequence it is
/// drawn in. `over` is on the page no more.
///
/// Returns the objects the page names no longer, `form` itself among them where
/// the page may draw a copy of it, or `None` where it does not draw it.
pub(crate) fn stamp_over(
    editor: &mut DocumentEditor,
    index: u32,
    form: ObjRef,
    over: Option<&[u8]>,
    (placement, marked): (StampPlacement, Option<(&[u8], &Dict)>),
) -> Option<Vec<ObjRef>> {
    let mut gone = Vec::new();
    if let Some(name) = over {
        if let Some(mut old) = editor.restamp(index, name, form, marked) {
            old.push(form);
            return Some(old);
        }
        gone = match editor.unstamp(index, name) {
            Some(gone) => gone,
            // It is there, and cannot be taken off.
            None if editor.page_forms(index).iter().any(|(had, _)| had == name) => return None,
            None => Vec::new(),
        };
    }
    editor.stamp_marked(index, form, placement, marked)?;
    Some(gone)
}

/// A form of `editor`'s with the box `bounds` that draws the form `shown` as
/// `state` leaves it, and has `more` in its dictionary and in its resources.
pub(crate) fn form_around(
    editor: &mut DocumentEditor,
    shown: ObjRef,
    bounds: [f64; 4],
    state: Vec<u8>,
    more: impl FnOnce(&mut Entries<'_>),
    resources: impl FnOnce(&mut Entries<'_>),
) -> ObjRef {
    let mut form = Entries::new(editor);
    form.name(b"Type", b"XObject");
    form.name(b"Subtype", b"Form");
    form.numbers(b"BBox", &bounds);
    more(&mut form);
    form.within(b"Resources", |entries| {
        entries.within(b"XObject", |names| names.put(SHOWN, Object::Ref(shown)));
        resources(entries);
    });
    let dict = form.dict;
    let data = [&state, &b"/"[..], SHOWN, b" Do"].concat();
    let form = editor.allocate();
    editor.put_stream(form, StreamData { dict, data });
    form
}

/// Something in its place on a page, by the form that draws it there
/// ([`InPlace::form`]).
pub(crate) struct InPlace {
    /// The form of what it is.
    pub(crate) shown: ObjRef,
    /// What takes that to its place on the page as it is shown, in units of the
    /// page's own space.
    pub(crate) matrix: [f64; 6],
    /// The box of what it draws there, in the same units.
    pub(crate) bounds: [f64; 4],
    /// How much it hides of what is under it: all of it at 1.
    pub(crate) opacity: f64,
    /// The optional content group of the layer it is in.
    pub(crate) group: Option<ObjRef>,
    /// What else the dictionary of the form has.
    pub(crate) entries: Dict,
}

impl InPlace {
    /// The form that draws it on `page`, and on every page that is shown
    /// [`alike`].
    pub(crate) fn form(&self, editor: &mut DocumentEditor, page: &Page) -> ObjRef {
        let faded = self.opacity < 1.0;
        let [a, b, c, d, e, f] = self.matrix;
        let state = if faded { "/Faded gs " } else { "" };
        let content = format!("{state}{a} {b} {c} {d} {e} {f} cm ").into_bytes();
        let more = |form: &mut Entries<'_>| {
            form.numbers(b"Matrix", &shown_in(page.crop_box, page.rotation));
            if let Some(group) = self.group {
                form.put(b"OC", Object::Ref(group));
            }
            for (key, value) in self.entries.iter() {
                form.dict.insert(*key, value.clone());
            }
        };
        let resources = |resources: &mut Entries<'_>| {
            if faded {
                resources.within(b"ExtGState", |states| {
                    states.within(b"Faded", |state| {
                        state.name(b"Type", b"ExtGState");
                        state.put(b"ca", Object::Real(self.opacity));
                        state.put(b"CA", Object::Real(self.opacity));
                    });
                });
            }
        };
        form_around(editor, self.shown, self.bounds, content, more, resources)
    }
}

/// What two pages have in common on which one thing is in its place by the same
/// form: the crop box, the turn and the unit.
pub(crate) fn alike(page: &Page) -> [u64; 6] {
    let crop = page.crop_box;
    let [x0, y0, x1, y1] = [crop.x0, crop.y0, crop.x1, crop.y1].map(f64::to_bits);
    let turn = u64::from(page.rotation);
    [x0, y0, x1, y1, turn, page.user_unit.to_bits()]
}

/// Whether `document` says that its content is marked (14.7.1), or has a
/// structure: what is drawn on its pages is an artifact then, as everything
/// outside the structure is (14.8.2.2).
pub(crate) fn is_marked(document: &dyn Resolve) -> bool {
    document.catalog().is_some_and(|catalog| {
        let info = document.resolve_key(&catalog, document.intern(b"MarkInfo"));
        let marked = info.as_dict().map(|info| {
            let marked = document.resolve_key(info, document.intern(b"Marked"));
            marked.as_bool() == Some(true)
        });
        marked == Some(true) || catalog.get(document.intern(b"StructTreeRoot")).is_some()
    })
}

/// A builder of what is to be drawn on `document`'s pages: under what the
/// document claims to keep to.
pub(crate) fn builder_for(document: &Arc<CosDocument>) -> DocumentBuilder {
    match profile_of(document) {
        Some(profile) => DocumentBuilder::archival(profile),
        None => DocumentBuilder::new(),
    }
}

/// Makes each page at one of `places` that `editor`'s document has at another
/// place as well a page of its own there ([`DocumentEditor::part_page`]).
pub(crate) fn part_pages(editor: &mut DocumentEditor, places: &[u32]) {
    let pages = told_apart(&editor.page_refs());
    let again = pages.iter().filter(|(_, before)| *before > 0);
    let again: HashSet<ObjRef> = again.map(|(page, _)| *page).collect();
    for index in places {
        let page = pages.get(*index as usize);
        if page.is_some_and(|(page, _)| again.contains(page)) {
            editor.part_page(*index);
        }
    }
}

/// Each of `pages` with how many places before it have the same page: what a
/// place is known by where a document has one page at several.
fn told_apart(pages: &[ObjRef]) -> Vec<(ObjRef, u32)> {
    let mut before: HashMap<ObjRef, u32> = HashMap::new();
    let of = pages.iter().map(|page| {
        let before = before.entry(*page).or_insert(0);
        *before += 1;
        (*page, *before - 1)
    });
    of.collect()
}

/// The profile a document that claims to be PDF/A is drawn on under: the part
/// it claims and the destination profile of its PDF/A output intent (ISO
/// 19005-1 6.2.2). One with no such intent has given no device colour a
/// meaning, and grey alone is let through.
///
/// The claim of level A is the document's own, which drawing on it keeps by
/// marking what is drawn an artifact; the builder's pages are no document of
/// it, and are held to level B.
pub(crate) fn profile_of(document: &Arc<CosDocument>) -> Option<ArchivalProfile> {
    let part = match claimed_part(document)? {
        Part::One => ArchivalPart::One,
        Part::Two => ArchivalPart::Two,
        Part::Three => ArchivalPart::Three,
        Part::Four => ArchivalPart::Four,
    };
    let intents = document.catalog();
    let intents = intents.map(|catalog| intents_in(document, &catalog));
    let intent = intents.unwrap_or_default().into_iter().find(|intent| {
        intent.subtype.as_deref() == Some("GTS_PDFA1") && intent.destination_profile.is_some()
    });
    let (destination_space, output_condition) = match &intent {
        Some(intent) => (
            match intent.components {
                Some(3) => DeviceSpace::Rgb,
                Some(4) => DeviceSpace::Cmyk,
                _ => DeviceSpace::Gray,
            },
            intent.output_condition_identifier.clone(),
        ),
        None => (DeviceSpace::Gray, None),
    };
    let profile = intent.and_then(|intent| intent.destination_profile);
    Some(ArchivalProfile {
        part,
        level: (part != ArchivalPart::Four).then_some(ArchivalLevel::B),
        destination_profile: profile
            .and_then(|profile| document.stream_decoded(profile).ok())
            .unwrap_or_default(),
        destination_space,
        output_condition: output_condition.unwrap_or_default(),
        language: None,
    })
}

/// What takes a point of `page` as it is shown, in points from the corner at its
/// lower left, to the page's own space, a unit of which is `/UserUnit` points.
pub(crate) fn as_shown(page: &Page) -> [f64; 6] {
    let [a, b, c, d, e, f] = shown_in(page.crop_box, page.rotation);
    let [a, b, c, d] = [a, b, c, d].map(|ratio| ratio / page.user_unit);
    [a, b, c, d, e, f]
}

/// What takes a point of a page of which `bounds` is shown, turned by so many
/// degrees, to the page's own space, from the corner at its lower left and in
/// the units of that space: `/Rotate` turns the page clockwise (7.7.3.3), so
/// this turns back.
pub(crate) fn shown_in(bounds: Rect, turned: u16) -> [f64; 6] {
    let Rect { x0, y0, x1, y1 } = bounds;
    match turned {
        90 => [0.0, 1.0, -1.0, 0.0, x1, y0],
        180 => [-1.0, 0.0, 0.0, -1.0, x1, y1],
        270 => [0.0, -1.0, 1.0, 0.0, x0, y1],
        _ => [1.0, 0.0, 0.0, 1.0, x0, y0],
    }
}

/// What undoes [`shown_in`]: from the page's own space to the page as it is
/// shown.
pub(crate) fn to_shown(bounds: Rect, turned: u16) -> [f64; 6] {
    let Rect { x0, y0, x1, y1 } = bounds;
    match turned {
        90 => [0.0, -1.0, 1.0, 0.0, -y0, x1],
        180 => [-1.0, 0.0, 0.0, -1.0, x1, y1],
        270 => [0.0, 1.0, -1.0, 0.0, y1, -x0],
        _ => [1.0, 0.0, 0.0, 1.0, -x0, -y0],
    }
}

/// The box around `bounds`, a left, a bottom, a right and a top, through
/// `matrix`.
pub(crate) fn turned(bounds: [f64; 4], [a, b, c, d, e, f]: [f64; 6]) -> [f64; 4] {
    let [left, bottom, right, top] = bounds;
    let corners = [(left, bottom), (right, bottom), (right, top), (left, top)];
    let across = corners.map(|(x, y)| a * x + c * y + e);
    let up = corners.map(|(x, y)| b * x + d * y + f);
    let least = |of: [f64; 4]| of.into_iter().fold(f64::INFINITY, f64::min);
    let most = |of: [f64; 4]| of.into_iter().fold(f64::NEG_INFINITY, f64::max);
    [least(across), least(up), most(across), most(up)]
}
