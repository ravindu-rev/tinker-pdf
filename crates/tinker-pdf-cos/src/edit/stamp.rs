//! Watermarks and stamps on existing pages: a resource registered on a page
//! that already has resources of its own, and a form XObject drawn over or
//! under what the page already draws.
//!
//! Three things make this harder than appending operators, and each has a
//! paragraph below: a page's `/Resources` may be inherited from the page tree
//! or shared by reference with other pages, so it is copied before it is
//! changed; the name a stamp is registered under must not be one the page
//! already uses; and the page's own content may leave the graphics state
//! changed, or a save, a text object or a marked-content sequence open, and a
//! stamp drawn after it would inherit the one and be drawn inside the other.

use std::collections::HashMap;
use std::ops::Range;

use tinker_pdf_filters::xxh64;

use super::unstamp::SAVE;
use super::DocumentEditor;
use crate::build::image::{image_xobject, name_globals};
use crate::build::{all_finite, is_box, FormXObject, ImageData};
use crate::copy::{Copies, CopyInto};
use crate::doc::CosDocument;
use crate::limits;
use crate::name::{Name, NameTable};
use crate::object::{Dict, ObjRef, Object};
use crate::operators::{path_goes_on, Next, Opened, Operator, Operators};
use crate::page_content::{upright, PageContent};
use crate::pages::{self, named_contents, Contents, ContentsEntry, Page};
use crate::resolve::Resolve;
use crate::write::{round_reals, written_matrix, StreamData, Written};

/// The matrix that leaves everything where it is.
const IDENTITY: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// Where [`DocumentEditor::stamp`] draws a form relative to the page's own
/// content.
///
/// A letterhead goes under the text of each page, and a mark of approval over it:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, Dict, DocumentBuilder, DocumentEditor, FormXObject, StampPlacement,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # for _ in 0..2 {
/// #     builder.add_page(200.0, 100.0, |page| page.raw(b"0 g 20 20 100 10 re f"));
/// # }
/// # let document = Arc::new(CosDocument::open(builder.finish())?);
/// # let mut editor = DocumentEditor::new(document);
/// let mut form = |content: &[u8]| {
///     let bbox = [0.0, 0.0, 200.0, 100.0];
///     let form = FormXObject { bbox, matrix: None, group: None, content };
///     editor.add_form(&form, Dict::new()).ok_or("not a form")
/// };
/// let head = form(b"0.9 0.9 1 rg 0 80 200 20 re f")?;
/// let mark = form(b"0 0.5 0 RG 150 10 40 20 re S")?;
/// for page in 0..editor.page_count() {
///     editor.stamp(page, head, StampPlacement::Under).ok_or("no such page")?;
/// }
/// editor.stamp(1, mark, StampPlacement::Over).ok_or("no such page")?;
/// assert_eq!(editor.page_forms(0).len(), 1);
/// assert_eq!(editor.page_forms(1).len(), 2);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StampPlacement {
    /// After the page's content, so the stamp paints **on top** of it: a
    /// "DRAFT" across the page, an approval mark.
    Over,
    /// Before the page's content, so the page paints on top of the stamp: a
    /// letterhead, a background, a watermark meant to sit behind text.
    Under,
}

/// A page of another document to be made a form XObject of
/// ([`DocumentEditor::import_pages_as_forms`]), and what the form is given.
///
/// A plan is laid over a page in a layer of its own, which a reader's user can turn off:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, Dict, DocumentBuilder, DocumentEditor, LayerUsage, Object, PageForm,
/// #     StampPlacement,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(400.0, 300.0, |_| {});
/// # let document = Arc::new(CosDocument::open(builder.finish())?);
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 150.0, |page| page.raw(b"20 20 160 110 re S"));
/// # let plans = CosDocument::open(builder.finish())?;
/// # let mut editor = DocumentEditor::new(document);
/// let layer = editor.add_layer("Wiring", true, &LayerUsage::default());
/// let plan = PageForm {
///     page: 0,
///     // Twice its size, in the corner of the page.
///     matrix: Some([2.0, 0.0, 0.0, 2.0, 0.0, 0.0]),
///     entries: Dict::from_entries([(editor.intern(b"OC"), Object::Ref(layer))]),
/// };
/// let forms = editor.import_pages_as_forms(&plans, &[plan]).ok_or("no such page")?;
/// let name = editor.stamp(0, forms[0], StampPlacement::Over).ok_or("no page")?;
/// assert_eq!(editor.page_forms(0), [(name, forms[0])]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default)]
pub struct PageForm {
    /// The page of the source, counted from zero.
    pub page: u32,
    /// What takes the page, in points from the origin of its space, to where
    /// the form is drawn, or none, which leaves it where it is: the form's
    /// `/Matrix` (8.10.2 Table 95), after the page's `/UserUnit`, where it has
    /// one.
    pub matrix: Option<[f64; 6]>,
    /// What the form's dictionary has besides what makes it one — an `/OC`, a
    /// `/PieceInfo` — in this document's names and objects, and a `/BBox`
    /// where the form's is to be another than the page's crop box.
    pub entries: Dict,
}

/// Operators that leave the graphics state as they found it once they are
/// done (8.4.4, Table 57): path construction and painting, the text-object
/// operators whose effects end at `ET`, marked content, and the two that
/// paint something self-contained.
///
/// `Do` is here because 8.10.1 brackets a form's content in an implicit
/// `q`/`Q`, and an image, `BI`'s as much, changes no parameter at all; `sh`
/// paints within the clip and changes nothing either. Everything **not** here
/// — `cm`, the colour operators, `gs`, `w`, the clip operators `W` and `W*`,
/// and the text *state* operators (`Tf`, `Tc`, `Tw`, `Tz`, `TL`, `Tr`, `Ts`),
/// whose values outlive `ET` — is a change a stamp drawn afterwards would
/// inherit. Two text operators that look like positioning are among them,
/// because Table 108 gives each a text-state side effect: `TD` is
/// `-ty TL tx ty Td` and sets the leading, and `"` sets the word and character
/// spacing.
///
/// `q`, `Q`, `BT`, `ET`, `BMC`, `BDC` and `EMC` are counted rather than
/// listed: what matters about them is whether each is closed.
pub const NEUTRAL: [&[u8]; 28] = [
    b"m", b"l", b"c", b"v", b"y", b"h", b"re", b"S", b"s", b"f", b"F", b"f*", b"B", b"B*", b"b",
    b"b*", b"n", b"Td", b"Tm", b"T*", b"Tj", b"TJ", b"'", b"MP", b"DP", b"Do", b"sh", b"BI",
];

/// What an over-stamp needs around a page's content to run in the page's
/// **initial** graphics state, outside every sequence the page opened.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Bracket {
    /// A `q` before the page's content: the content changes the state
    /// outside any `q` of its own, so only a save taken before it can put
    /// the initial state back.
    pub(super) open: bool,
    /// Operators after the page's content and before the stamp: `n` for a path
    /// nothing painted (8.5.3), a closer for everything the content left open,
    /// innermost first — `EMC` for a marked-content sequence, `ET` for a text
    /// object, `Q` for a save — and then the `Q` that matches [`Self::open`].
    pub(super) close: Vec<&'static [u8]>,
}

impl Bracket {
    /// What content that cannot be read gets: one `q`/`Q` pair around it,
    /// which isolates the stamp exactly when the content's own `q` and `Q`
    /// balance and nothing is left open — the most that can be done without
    /// knowing what the content does.
    pub(super) fn blind() -> Bracket {
        Bracket {
            open: true,
            close: vec![b"Q"],
        }
    }

    /// What something drawn over or under `content`, what a page draws, needs around that: see
    /// [`Bracket::of`]. [`Bracket::blind`] where a stream of it does not decode, and `None` where
    /// nothing that is drawn after it would be seen, there being more of it than is read.
    pub(super) fn beside(content: &Contents, placement: StampPlacement) -> Option<Bracket> {
        if placement == StampPlacement::Under {
            return Some(Bracket::default());
        }
        (!content.is_cut).then(|| match content.is_whole() {
            true => Bracket::around(&content.bytes, None),
            false => Bracket::blind(),
        })
    }

    /// What an over-stamp needs around `parts`, what a page's content streams
    /// hold, run to their end. [`Bracket::blind`] whenever they cannot be
    /// followed.
    pub(super) fn of(parts: &[&[u8]]) -> Bracket {
        let mut content = Vec::with_capacity(parts.iter().map(|part| part.len() + 1).sum());
        for part in parts {
            content.extend_from_slice(part);
            // 7.8.2: the parts divide at token boundaries only if separated.
            content.push(b'\n');
        }
        Bracket::around(&content, None)
    }

    /// [`Bracket::of`] for `content` in one piece. With `stray`, a `Q` that has nothing
    /// to restore is put there, and the bracket is of the content without it.
    fn around(content: &[u8], mut stray: Option<&mut Vec<Range<usize>>>) -> Bracket {
        let mut operators = Operators::new(content);
        // What is open, outermost first, and how many of it are saves.
        let mut open: Vec<Opened> = Vec::new();
        let mut saves = 0usize;
        let (mut in_text, mut in_path) = (false, false);
        // Whether an operator outside every `q` changed the state.
        let mut changed = false;
        loop {
            let Operator { name, span } = match operators.next() {
                Next::Operator(operator) => operator,
                Next::Lost => return Bracket::blind(),
                Next::End => {
                    let ends = in_path.then_some(&b"n"[..]);
                    let closers = open.iter().rev().map(|opened| opened.closer());
                    let own = changed.then_some(&b"Q"[..]);
                    return Bracket {
                        open: changed,
                        close: ends.into_iter().chain(closers).chain(own).collect(),
                    };
                }
            };
            in_path = path_goes_on(name).unwrap_or(in_path);
            match name {
                b"q" => {
                    open.push(Opened::Save);
                    saves += 1;
                }
                // A `Q` with nothing to restore is an error some readers
                // ignore and others do not, which makes it content whose
                // state this cannot follow.
                b"Q" if saves == 0 => match &mut stray {
                    Some(stray) => stray.push(span),
                    None => return Bracket::blind(),
                },
                b"Q" => {
                    close_last(&mut open, Opened::Save);
                    saves -= 1;
                }
                // 9.4.1: text objects do not nest; a second `BT` is the same
                // object, and one `ET` ends it.
                b"BT" if !in_text => {
                    open.push(Opened::Text);
                    in_text = true;
                }
                b"BT" => {}
                b"ET" => {
                    close_last(&mut open, Opened::Text);
                    in_text = false;
                }
                b"BMC" | b"BDC" => open.push(Opened::Marked),
                // A stray `EMC` or `ET` closes nothing and changes no state,
                // so it costs a stamp nothing.
                b"EMC" => {
                    close_last(&mut open, Opened::Marked);
                }
                other if saves == 0 && !NEUTRAL.contains(&other) => changed = true,
                _ => {}
            }
            // Deeper than any reader follows — Annex C puts the `q` limit at
            // 28, and this repository's interpreter keeps 64 saves — so past
            // the parser's own nesting bound what a reader restores is its own
            // business. The bound also keeps `close_last`'s search short.
            if open.len() > limits::MAX_NEST_DEPTH as usize {
                return Bracket::blind();
            }
        }
    }
}

/// `content`, the whole of what a page draws, with `operators` after it: run in the
/// page's initial graphics state and outside everything the content opens, as
/// [`DocumentEditor::stamp`] runs a stamp over a page, but in the one stream.
///
/// For a pass that writes a page's content anew and draws something over it. A `Q` with
/// nothing to restore, which some readers ignore and others do not, is taken out of the
/// content, so that what is around it holds for either.
///
/// Plumbing, hidden as [`DocumentEditor::record_copy`] is and for its reason.
#[doc(hidden)]
#[must_use]
pub fn drawn_over(content: &[u8], operators: &[u8]) -> Vec<u8> {
    let mut stray = Vec::new();
    let bracket = Bracket::around(content, Some(&mut stray));
    let mut out = Vec::with_capacity(content.len().saturating_add(operators.len()));
    if bracket.open {
        out.extend_from_slice(SAVE);
    }
    let mut from = 0;
    for cut in stray {
        out.extend_from_slice(content.get(from..cut.start).unwrap_or_default());
        // The tokens either side of it stay two.
        out.push(b' ');
        from = cut.end;
    }
    out.extend_from_slice(content.get(from..).unwrap_or_default());
    for closer in &bracket.close {
        out.push(b'\n');
        out.extend_from_slice(closer);
    }
    out.push(b'\n');
    out.extend_from_slice(operators);
    out
}

impl DocumentEditor {
    /// Registers `object` in page `page`'s `/Resources /<category>` under a
    /// name the page does not already use, and returns that name.
    ///
    /// `category` is 7.8.3's sub-dictionary key — `XObject`, `Font`,
    /// `ExtGState`, `ColorSpace`, `Pattern`, `Shading`, `Properties` — and
    /// the name is `prefix` followed by the smallest number that makes it new
    /// in that sub-dictionary, so a stamp registered as `Stamp` on a page that
    /// already names a `Stamp0` becomes `Stamp1`.
    ///
    /// A logo is put on a page that may have resources of the same name:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, ImageData, Object};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// let logo = ImageData::Rgb8 { width: 2, height: 1, data: &[200, 0, 0, 0, 0, 200] };
    /// let logo = editor.add_image(&logo).ok_or("not an image")?;
    /// let name = editor.add_resource(0, b"XObject", b"Logo", Object::Ref(logo)).ok_or("no page")?;
    /// assert_eq!(name, b"Logo0");
    /// let drawn = format!("q 40 0 0 20 150 70 cm /{} Do Q", String::from_utf8_lossy(&name));
    /// assert!(editor.append_content(0, drawn.as_bytes()));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Copy on write
    ///
    /// The page's resource dictionary may not be the page's own. 7.7.3.4 lets
    /// a page inherit `/Resources` from the page tree, and a producer may point
    /// several pages at one indirect dictionary. Changing either in place
    /// would register the resource on pages nobody asked about. So the
    /// **effective** dictionary — the page's own, or the nearest ancestor's —
    /// is copied, the category's sub-dictionary copied with it, and the copy
    /// written onto this page directly. The shared or inherited original is
    /// not touched, and an incremental save carries the page and nothing else
    /// of the tree.
    ///
    /// Returns `None`, changing nothing, for a page that does not exist or is
    /// not a dictionary, or an empty `category`.
    pub fn add_resource(
        &mut self,
        page: u32,
        category: &[u8],
        prefix: &[u8],
        object: Object,
    ) -> Option<Vec<u8>> {
        let _entry = self.enter("add_resource");
        self.add_resources(page, category, prefix, vec![object])?
            .pop()
    }

    /// [`DocumentEditor::add_resource`] for several objects of one category, with
    /// their names in their order; for none of them, nothing is changed.
    pub(super) fn add_resources(
        &mut self,
        page: u32,
        category: &[u8],
        prefix: &[u8],
        objects: Vec<Object>,
    ) -> Option<Vec<Vec<u8>>> {
        if category.is_empty() {
            return None;
        }
        if objects.is_empty() {
            return Some(Vec::new());
        }
        let reference = self.page_ref(page)?;
        let Some(Object::Dict(mut dict)) = DocumentEditor::get(self, reference) else {
            return None;
        };
        let mut resources = self.effective_resources(&dict);
        // What is copied onto the page keeps the numbers the file states.
        let table = self.resource_table(&resources, self.intern(category));
        let mut stated = Vec::new();
        for (_, value) in resources.iter().chain(table.iter()) {
            crate::write::long_reals(value, &mut stated);
        }
        let names = self.name_resources(&mut resources, category, prefix, objects)?;
        dict.insert(Name::RESOURCES, Object::Dict(resources));
        self.put_among(reference, Object::Dict(dict), stated);
        Some(names)
    }

    /// The `/Resources` the page `page` draws with, as this editor has it: its
    /// own, or the nearest ancestor's (7.7.3.4). A copy, whichever it is of.
    ///
    /// `None` for an object that is no dictionary.
    #[must_use]
    pub fn page_resources(&self, page: ObjRef) -> Option<Dict> {
        match DocumentEditor::get(self, page)? {
            Object::Dict(dict) => Some(self.effective_resources(&dict)),
            _ => None,
        }
    }

    /// Puts `object` into `category` of `resources`, a resource dictionary its
    /// caller goes on to write, under a name the category does not use, and
    /// returns the name: what [`DocumentEditor::add_resource`] does to a page's,
    /// for a caller that decides several things before it writes any of them.
    ///
    /// Returns `None`, changing nothing, for an empty `category`.
    ///
    /// A form sets a line in the font its page has, and another in one the page has not:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, Dict, DocumentBuilder, DocumentEditor, FormXObject, Name, Object,
    /// #     StampPlacement,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F0", b"Helvetica");
    /// # builder.add_page(200.0, 100.0, |page| page.text(b"F0", 12.0, 20.0, 60.0, "Text"));
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// # let mut editor = DocumentEditor::new(document);
    /// # let named = |name: &[u8]| Object::Name(editor.intern(name));
    /// # let font = Dict::from_entries([
    /// #     (Name::TYPE, named(b"Font")),
    /// #     (Name::SUBTYPE, named(b"Type1")),
    /// #     (Name::BASE_FONT, named(b"Times-Bold")),
    /// # ]);
    /// let page = editor.page_ref(0).ok_or("no page")?;
    /// let mut resources = editor.page_resources(page).ok_or("no resources")?;
    /// let bold = editor.name_resource(&mut resources, b"Font", b"F", Object::Dict(font));
    /// assert_eq!(bold.as_deref(), Some(&b"F1"[..]), "the page's own is F0");
    ///
    /// let form = FormXObject {
    ///     bbox: [0.0, 0.0, 200.0, 50.0],
    ///     matrix: None,
    ///     group: None,
    ///     content: b"BT 12 TL 20 30 Td /F0 10 Tf (Checked) Tj T* /F1 10 Tf (Twice) Tj ET",
    /// };
    /// let form = editor.add_form(&form, resources).ok_or("not a form")?;
    /// assert!(editor.stamp(0, form, StampPlacement::Over).is_some());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn name_resource(
        &self,
        resources: &mut Dict,
        category: &[u8],
        prefix: &[u8],
        object: Object,
    ) -> Option<Vec<u8>> {
        self.name_resources(resources, category, prefix, vec![object])?
            .pop()
    }

    /// [`DocumentEditor::name_resource`] for several objects, with their names in
    /// their order.
    pub(super) fn name_resources(
        &self,
        resources: &mut Dict,
        category: &[u8],
        prefix: &[u8],
        objects: Vec<Object>,
    ) -> Option<Vec<Vec<u8>>> {
        if category.is_empty() {
            return None;
        }
        let category_key = self.intern(category);
        let mut table = self.resource_table(resources, category_key);

        // A table of `len` entries can hold at most `len` of the candidates, so the
        // objects' names are all among the first `len` and as many more as there are
        // objects.
        let mut candidates = (0..=table.len().saturating_add(objects.len())).map(|n| {
            let mut candidate = prefix.to_vec();
            candidate.extend_from_slice(n.to_string().as_bytes());
            candidate
        });
        let mut names = Vec::with_capacity(objects.len());
        for object in objects {
            let name = candidates.find(|name| table.get(self.intern(name)).is_none())?;
            table.insert(self.intern(&name), object);
            names.push(name);
        }
        resources.insert(category_key, Object::Dict(table));
        Some(names)
    }

    /// The dictionary `category` names in `resources`, wherever it stands;
    /// empty where there is none.
    pub(super) fn resource_table(&self, resources: &Dict, category: Name) -> Dict {
        match resources.get(category) {
            Some(value) => Resolve::resolve(self, value)
                .as_dict()
                .cloned()
                .unwrap_or_default(),
            None => Dict::new(),
        }
    }

    /// Draws the form XObject at `form` on page `page`, over or under what the
    /// page already draws, and returns the name it was registered under.
    ///
    /// The form is registered with [`DocumentEditor::add_resource`] — so the
    /// page's resources are copied before they are changed, and the name is
    /// new — and a content stream invoking it is added to the page's
    /// `/Contents` **array**. The page's own content streams are not rewritten
    /// and not copied: they stay the objects they were, byte for byte, which
    /// is what keeps an incremental save small and leaves a signature over
    /// them able to say the content it signed is still what the page draws.
    /// The form's own `/Matrix` places it in the page's default user space, a
    /// unit of which is as many points as the page's `/UserUnit` says; a caller
    /// wanting it elsewhere makes the form with a different matrix.
    ///
    /// # When the page's content is wrapped in `q` … `Q`
    ///
    /// A stamp drawn **over** the page runs in whatever graphics state the
    /// page's content left behind (8.4.2), and inside whatever it left open. A
    /// page ending with a `cm` outside any `q`/`Q` would scale and move the
    /// stamp; a clip would cut it; a `Tf` or a `TD` would change the text a
    /// stamp sets without choosing its own; an `/OC … BDC` never closed would
    /// hide the stamp with the layer. So the page's content is read first:
    ///
    /// - if every `q` has its `Q`, every `BT` its `ET` and every `BDC` or
    ///   `BMC` its `EMC`, and nothing outside a `q` changes the state — see
    ///   [`NEUTRAL`] — the stamp is simply appended;
    /// - otherwise the stamp's stream first closes what the content left
    ///   open, innermost first — an `EMC` per marked-content sequence, an
    ///   `ET` for a text object, a `Q` per save — and when the content changed
    ///   the state outside any `q` of its own, a new stream holding `q` goes
    ///   before the page's streams and one more `Q` after them. The stamp then
    ///   runs in the page's initial state, outside every sequence, and the
    ///   original streams are still untouched.
    ///
    /// An inline image's data is skipped to its `EI` as the interpreter skips
    /// it. Content that cannot be read at all — a stream that will not decode,
    /// or a `Q` with no `q` to restore, which readers disagree about — gets one
    /// `q` before and one `Q` after, and **that isolates the stamp only when
    /// the content's own operators balance**: nothing more can be said about
    /// content nothing here can follow.
    ///
    /// A stamp **under** the page needs no bracket at all: it runs first, in
    /// the page's initial state, and `Do` restores whatever the form changes
    /// (8.10.1) before the page's content starts.
    ///
    /// Returns `None`, changing nothing, for a page that does not exist, for a
    /// `form` that is not a form XObject stream, and for a stamp over a page
    /// with more content than is read ([`crate::limits::MAX_PAGE_CONTENT`]),
    /// after which nothing would be seen of it.
    pub fn stamp(&mut self, page: u32, form: ObjRef, placement: StampPlacement) -> Option<Vec<u8>> {
        let _entry = self.enter("stamp");
        self.stamp_marked(page, form, placement, None)
    }

    /// [`DocumentEditor::stamp`], with the form drawn in a marked-content
    /// sequence of its own (14.6): a tag — `Artifact`, for what is no part of
    /// the document's content (14.8.2.2) — and its property list, empty where
    /// the tag says it all.
    ///
    /// Returns `None`, changing nothing, for what `stamp` returns it for, and
    /// for a property list that refers to an object: a content stream has no
    /// way to say one (7.8.2).
    ///
    /// A mark that is no part of what a tagged document says, for whoever has it read to them:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     pages, CosDocument, Dict, DocumentBuilder, DocumentEditor, FormXObject,
    /// #     StampPlacement,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// # let mut editor = DocumentEditor::new(document);
    /// # let bar = FormXObject {
    /// #     bbox: [0.0, 0.0, 200.0, 100.0],
    /// #     matrix: None,
    /// #     group: None,
    /// #     content: b"0.8 g 0 0 200 10 re f",
    /// # };
    /// # let bar = editor.add_form(&bar, Dict::new()).ok_or("not a form")?;
    /// let artifact = Some((&b"Artifact"[..], &Dict::new()));
    /// let name = editor.stamp_marked(0, bar, StampPlacement::Over, artifact).ok_or("no page")?;
    /// let view = editor.view()?;
    /// let page = pages::at(&view, 0).ok_or("no page")?;
    /// let content = String::from_utf8(pages::content_bytes(&view, &page))?;
    /// let drawing = format!("/{} Do", String::from_utf8(name)?);
    /// assert!(content.contains("/Artifact BMC") && content.contains(&drawing));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn stamp_marked(
        &mut self,
        page: u32,
        form: ObjRef,
        placement: StampPlacement,
        marked: Option<(&[u8], &Dict)>,
    ) -> Option<Vec<u8>> {
        let _entry = self.enter("stamp_marked");
        if !self.is_form(form) {
            return None;
        }
        let opening = opening(marked, self.doc.names_table())?;
        let reference = self.page_ref(page)?;
        let bracket = self.bracket_beside(reference, placement)?;
        let name = self.add_resource(page, b"XObject", b"Stamp", Object::Ref(form))?;
        let mut invocation = drawn(&opening, &name);
        invocation.push(b'\n');
        self.run_beside(reference, &invocation, (placement, bracket))?;
        Some(name)
    }

    /// Runs `operators` over or under what page `page` draws, in the page's initial
    /// graphics state, from a content stream of their own: how
    /// [`DocumentEditor::stamp`] draws, whose documentation has the rest.
    /// `bracket` is what [`DocumentEditor::bracket_beside`] has for that.
    ///
    /// Returns `None`, changing nothing, where `page` is not a dictionary.
    pub(super) fn run_beside(
        &mut self,
        page: ObjRef,
        operators: &[u8],
        (placement, bracket): (StampPlacement, Bracket),
    ) -> Option<()> {
        let Some(Object::Dict(mut dict)) = DocumentEditor::get(self, page) else {
            return None;
        };
        let existing = self.page_contents(page);
        let mut run = Vec::with_capacity(operators.len() + 1 + 4 * bracket.close.len());
        for closer in &bracket.close {
            run.push(b'\n');
            run.extend_from_slice(closer);
        }
        run.push(b'\n');
        run.extend_from_slice(operators);
        let drawn = self.new_content(run);

        let mut parts = Vec::with_capacity(existing.len() + 2);
        match placement {
            StampPlacement::Under => {
                parts.push(drawn);
                parts.extend_from_slice(&existing);
            }
            StampPlacement::Over => {
                if bracket.open {
                    parts.push(self.new_content(SAVE.to_vec()));
                }
                parts.extend_from_slice(&existing);
                parts.push(drawn);
            }
        }

        dict.insert(
            Name::CONTENTS,
            Object::Array(parts.into_iter().map(Object::Ref).collect()),
        );
        self.put(page, Object::Dict(dict));
        Some(())
    }

    /// Writes a form XObject (8.10) as a new object and returns it, for
    /// [`DocumentEditor::stamp`] or anything else that draws one.
    ///
    /// `resources` is the form's own `/Resources`, whose values are this
    /// editor's objects — a font put with [`DocumentEditor::put`], say. The
    /// form's `/BBox`, `/Matrix` and `/Group` are
    /// [`crate::build::DocumentBuilder::add_form`]'s, checked the same way.
    ///
    /// Returns `None` for a degenerate `/BBox` or a non-finite `/Matrix`.
    pub fn add_form(&mut self, form: &FormXObject<'_>, resources: Dict) -> Option<ObjRef> {
        let _entry = self.enter("add_form");
        if !is_box(&form.bbox) || form.matrix.is_some_and(|m| !all_finite(&m)) {
            return None;
        }
        let mut dict = form_dict(self, &form.bbox, form.matrix, resources);
        if let Some(group) = form.group {
            let mut entry = Dict::new();
            entry.insert(
                self.intern(b"S"),
                Object::Name(self.intern(b"Transparency")),
            );
            entry.insert(
                self.intern(b"CS"),
                Object::Name(self.intern(group.color_space.pdf_name())),
            );
            if group.isolated {
                entry.insert(self.intern(b"I"), Object::Bool(true));
            }
            if group.knockout {
                entry.insert(self.intern(b"K"), Object::Bool(true));
            }
            dict.insert(self.intern(b"Group"), Object::Dict(entry));
        }
        for value in dict.values_mut() {
            round_reals(value, &[]);
        }
        if let Some(matrix) = form.matrix {
            let matrix = written_matrix(matrix).map(Object::Real);
            dict.insert(self.intern(b"Matrix"), Object::Array(matrix.to_vec()));
        }
        let reference = self.allocate();
        self.put_stream_stated(
            reference,
            StreamData {
                dict,
                data: form.content.to_vec(),
            },
        );
        Some(reference)
    }

    /// Writes an image XObject (8.9) as a new object, its soft mask as another,
    /// and returns the image's, for [`DocumentEditor::add_image_stamp`] or
    /// anything else that draws one.
    ///
    /// [`ImageData`] is [`crate::DocumentBuilder::add_image`]'s, checked the
    /// same way, so an image a codec's reader hands over —
    /// [`crate::png_image`], a JPEG's bytes — goes in as it is, its opacity
    /// with it. An image in a space the *builder* registers by a resource name
    /// ([`crate::ImageColorSpace::Icc`], `Tint` and `Cie`) is refused: an
    /// editor registers none, so the name says nothing here. The segments that
    /// JBIG2 images share are one object of all this editor adds.
    ///
    /// Returns `None`, changing nothing, for data that does not describe an
    /// image of the size it claims.
    pub fn add_image(&mut self, image: &ImageData<'_>) -> Option<ObjRef> {
        let _entry = self.enter("add_image");
        let written = image_xobject(self.doc.names_table(), image, &|_| None)?;
        let StreamData { mut dict, data } = written.image;
        let reference = self.allocate();
        if let Some(mask) = written.mask {
            let soft_mask = self.allocate();
            self.put_stream(soft_mask, mask);
            dict.insert(self.intern(b"SMask"), Object::Ref(soft_mask));
        }
        if let Some(segments) = written.globals {
            let globals = self.shared_segments(segments);
            name_globals(self.doc.names_table(), &mut dict, globals);
        }
        self.put_stream(reference, StreamData { dict, data });
        Some(reference)
    }

    /// The object that holds `segments`: the one an image added before names,
    /// while it is as it was written, or a new one.
    fn shared_segments(&mut self, segments: Vec<u8>) -> ObjRef {
        let held = self.segments.iter().find(|number| {
            matches!(self.overlay.get(number), Some(Written::Stream(held)) if held.dict.is_empty() && held.data == segments)
        });
        if let Some(number) = held {
            return ObjRef::new(*number, 0);
        }
        let reference = self.allocate();
        let stream = StreamData {
            dict: Dict::new(),
            data: segments,
        };
        self.put_stream(reference, stream);
        self.segments.push(reference.num);
        reference
    }

    /// Turns page `page` of another document into a form XObject in this one,
    /// and returns it — a letterhead or a watermark drawn once, in its own
    /// file, and stamped onto every page of this one:
    /// [`DocumentEditor::import_pages_as_forms`] for one page, with `matrix`
    /// as the form's `/Matrix`.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, StampPlacement};
    /// # let mut builder = DocumentBuilder::new();
    /// # for _ in 0..3 {
    /// #     builder.add_page(595.0, 842.0, |_| {});
    /// # }
    /// # let letter = Arc::new(CosDocument::open(builder.finish())?);
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(595.0, 842.0, |page| page.raw(b"0.9 0.9 1 rg 0 780 595 62 re f"));
    /// # let paper = CosDocument::open(builder.finish())?;
    /// let mut editor = DocumentEditor::new(letter);
    /// let head = editor.import_page_as_form(&paper, 0, None).ok_or("no such page")?;
    /// for page in 0..editor.page_count() {
    ///     editor.stamp(page, head, StampPlacement::Under).ok_or("no such page")?;
    /// }
    /// // Each page draws the one form there is.
    /// let drawn = (0..3).flat_map(|page| editor.page_forms(page));
    /// assert!(drawn.map(|(_, form)| form).eq([head; 3]));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn import_page_as_form(
        &mut self,
        source: &CosDocument,
        page: u32,
        matrix: Option<[f64; 6]>,
    ) -> Option<ObjRef> {
        let _entry = self.enter("import_page_as_form");
        let page = PageForm {
            page,
            matrix,
            entries: Dict::new(),
        };
        self.import_pages_as_forms(source, &[page])?.pop()
    }

    /// Turns pages of another document into form XObjects in this one, and
    /// returns them in the order asked for.
    ///
    /// A page's content streams are decoded and joined as its form's content,
    /// the form's `/BBox` is the page's crop box, its `/Group` the page's own,
    /// where it has one, and its resources are copied with everything they
    /// reach, renumbered into this document. What two of the pages draw with
    /// is copied once, and two forms that come out alike are one. `/Rotate`
    /// is **not** applied — a form has no such key — so a caller importing a
    /// rotated page states the turn in [`PageForm::matrix`]. It has no
    /// `/UserUnit` either: the form of a page that states one is as large, in
    /// points, as the page is on paper. The page's annotations stay behind.
    ///
    /// Two slides under each other on a sheet, each at half its size:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, DocumentBuilder, DocumentEditor, PageForm, StampPlacement,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 300.0, |_| {});
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// # let mut builder = DocumentBuilder::new();
    /// # for _ in 0..2 {
    /// #     builder.add_page(400.0, 300.0, |page| page.raw(b"20 20 360 260 re S"));
    /// # }
    /// # let slides = CosDocument::open(builder.finish())?;
    /// let mut editor = DocumentEditor::new(document);
    /// let half = |page, up| PageForm {
    ///     page,
    ///     matrix: Some([0.5, 0.0, 0.0, 0.5, 0.0, up]),
    ///     ..PageForm::default()
    /// };
    /// let slides = editor.import_pages_as_forms(&slides, &[half(0, 150.0), half(1, 0.0)]);
    /// for slide in slides.ok_or("no such pages")? {
    ///     editor.stamp(0, slide, StampPlacement::Over).ok_or("no sheet")?;
    /// }
    /// assert_eq!(editor.page_forms(0).len(), 2);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # What ties a page to its document
    ///
    /// Content drawn inside other content is no piece of the structure it was
    /// written for: marks that name an element of it (`/MCID`, 14.7.4.2) or say
    /// what is an artifact of the page it was on are left out, of the page's
    /// content and of every form it draws. A layer (8.11) comes along and is
    /// listed in this document's `/OCProperties`, shown or hidden as the
    /// source's default configuration has it; one of a page of this document's
    /// own is the layer it was. Whatever the content leaves open at its end is
    /// closed there.
    ///
    /// Returns `None` for a page the source does not have, a degenerate crop
    /// box, or a matrix that is not finite; and, having changed nothing, where
    /// something of the pages has not arrived (`docs/design/streaming-open.md`,
    /// *An edit*).
    pub fn import_pages_as_forms(
        &mut self,
        source: &CosDocument,
        pages: &[PageForm],
    ) -> Option<Vec<ObjRef>> {
        let _entry = self.enter("import_pages_as_forms");
        let made = self.if_whole(source, |editor| editor.forms_of(source, pages));
        made.ok()?
    }

    /// [`DocumentEditor::import_pages_as_forms`] of what is there of `source`.
    fn forms_of(&mut self, source: &CosDocument, pages: &[PageForm]) -> Option<Vec<ObjRef>> {
        let places = pages.iter().map(|page| page.page);
        let read = self.pages_to_draw(source, &places.collect::<Vec<u32>>())?;
        let mut matrices = pages.iter().filter_map(|page| page.matrix);
        if !matrices.all(|matrix| all_finite(&matrix)) {
            return None;
        }
        self.hold_encrypted(source);
        let mut copies = Copies::default();
        let mut made = HashMap::new();
        let mut forms = Vec::with_capacity(pages.len());
        for (wanted, (page, bbox)) in pages.iter().zip(read) {
            // What is copied keeps the numbers its document states, and what is
            // asked for is taken as an edit's numbers are.
            let unit = page.user_unit;
            let stays = (unit != 1.0).then_some(IDENTITY);
            let matrix = wanted.matrix.or(stays).map(|matrix| {
                let [a, b, c, d, e, f] = matrix;
                let [a, b, c, d] = [a, b, c, d].map(|ratio| ratio * unit);
                written_matrix([a, b, c, d, e, f])
            });
            let form = page_form(self, &mut copies, source, &page, &bbox, matrix)?;
            let StreamData { mut dict, data } = form;
            for (key, value) in wanted.entries.iter() {
                let mut value = value.clone();
                round_reals(&mut value, &[]);
                dict.insert(*key, value);
            }
            forms.push(self.form_once(&mut made, StreamData { dict, data }));
        }
        self.list_layers(&copies.layers());
        Some(forms)
    }

    /// Turns pages of another document into form XObjects that show what the
    /// pages show, and returns them in the order asked for: each within its
    /// crop box, turned as it is and as large in points as it is on paper, the
    /// corner shown at the lower left at the origin, with what it shows of its
    /// annotations over it.
    ///
    /// They are what [`crate::DocumentBuilder::add_placed_page`] makes of a page
    /// in a document that is built. What one is drawn on has no part in how it
    /// looks: it starts in the state a page starts in, whatever is in force
    /// there. Links and other annotations do nothing in it. What is copied, and
    /// what is left behind, is as [`DocumentEditor::import_pages_as_forms`] says.
    ///
    /// Returns `None` for a page the source does not have and for one whose crop
    /// box has no area; and, having changed nothing, where something of the pages
    /// has not arrived (`docs/design/streaming-open.md`, *An edit*).
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, Object};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(300.0, 300.0, |_| {});
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| {
    /// #     page.set_rotation(90);
    /// # });
    /// # let source = CosDocument::open(builder.finish())?;
    /// let mut editor = DocumentEditor::new(document);
    /// let shown = editor.import_shown_pages(&source, &[0]).ok_or("no such page")?;
    /// let form = editor.get(shown[0]).ok_or("no form")?;
    /// let matrix = form.as_dict().and_then(|form| form.get_array(editor.intern(b"Matrix")));
    /// let matrix: Vec<f64> = matrix.iter().copied().flatten().filter_map(Object::as_number).collect();
    /// // A page of 200 by 100 that is shown turned stands 200 high, its corner at the origin.
    /// assert_eq!(matrix, [0.0, -1.0, 1.0, 0.0, 0.0, 200.0]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn import_shown_pages(
        &mut self,
        source: &CosDocument,
        pages: &[u32],
    ) -> Option<Vec<ObjRef>> {
        let _entry = self.enter("import_shown_pages");
        let made = self.if_whole(source, |editor| editor.shown_forms_of(source, pages));
        made.ok()?
    }

    /// [`DocumentEditor::import_shown_pages`] of what is there of `source`.
    fn shown_forms_of(&mut self, source: &CosDocument, pages: &[u32]) -> Option<Vec<ObjRef>> {
        let read = self.pages_to_draw(source, pages)?;
        self.hold_encrypted(source);
        let mut copies = Copies::default();
        let mut made = HashMap::new();
        let mut forms = Vec::with_capacity(pages.len());
        for (page, bbox) in read {
            let content = PageContent::shown(self, &mut copies, source, &page)?;
            // Made of the crop box's numbers and the page's unit: the source's.
            let matrix = Some(upright(&page)).filter(|matrix| *matrix != IDENTITY);
            let mut dict = form_dict(self, &bbox, matrix, content.resources);
            if let Some(group) = content.group {
                dict.insert(self.intern(b"Group"), group);
            }
            let data = content.data;
            forms.push(self.form_once(&mut made, StreamData { dict, data }));
        }
        self.list_layers(&copies.layers());
        Some(forms)
    }

    /// The pages of `source` at `places`, each with its crop box, where every
    /// one of them is there and has an area to draw.
    fn pages_to_draw(&self, source: &CosDocument, places: &[u32]) -> Option<Vec<(Page, [f64; 4])>> {
        // Counting builds the source's page index, which each of many pages
        // is then looked up in rather than walked to.
        if places.len() > 1 {
            let _ = pages::count_counted(source, self.work.as_deref());
        }
        let read = places.iter().map(|place| {
            let page = pages::at_counted(source, *place, self.work.as_deref())?;
            let crop = page.crop_box;
            let bbox = [crop.x0, crop.y0, crop.x1, crop.y1];
            is_box(&bbox).then_some((page, bbox))
        });
        read.collect()
    }

    /// Writes `form`, or finds the one among those `made`, by the hashes of
    /// their contents, that is the same.
    fn form_once(&mut self, made: &mut HashMap<u64, Vec<ObjRef>>, form: StreamData) -> ObjRef {
        let alike = made.entry(xxh64(&form.data)).or_default();
        let same = alike.iter().find(|had| {
            let had = self.overlay.get(&had.num);
            matches!(had, Some(Written::Stream(had)) if had.dict == form.dict && had.data == form.data)
        });
        if let Some(same) = same {
            return *same;
        }
        let reference = self.allocate();
        self.put_stream_stated(reference, form);
        alike.push(reference);
        reference
    }

    /// The `/Resources` a page draws with: its own, or the nearest
    /// ancestor's (7.7.3.4), resolved. Empty when neither has one.
    pub(super) fn effective_resources(&self, page: &Dict) -> Dict {
        self.inherited(page, Name::RESOURCES, |value| value.as_dict().cloned())
            .unwrap_or_default()
    }

    /// Whether `form` is a form XObject stream as this editor has it.
    pub(super) fn is_form(&self, form: ObjRef) -> bool {
        if self.deleted.contains(&form.num) {
            return false;
        }
        let dict = match self.overlay.get(&form.num) {
            Some(Written::Stream(stream)) => stream.dict.clone(),
            Some(Written::Object(_)) => return false,
            None => match self.doc.get(form) {
                Ok(object) => match object.as_stream() {
                    Some(stream) => stream.dict.clone(),
                    None => return false,
                },
                Err(_) => return false,
            },
        };
        self.resolve_key(&dict, Name::SUBTYPE).as_name() == Some(self.intern(b"Form"))
    }

    /// The streams `page`'s `/Contents` names, in order, as this editor has the
    /// page: one stream or an array of them, either behind a reference
    /// ([`pages::contents`], whose rule this is).
    ///
    /// Empty for a page with no content, and for an object that is no page.
    #[must_use]
    pub fn page_contents(&self, page: ObjRef) -> Vec<ObjRef> {
        let Some(Object::Dict(dict)) = DocumentEditor::get(self, page) else {
            return Vec::new();
        };
        named_contents(dict.get(Name::CONTENTS), |named| {
            if self.deleted.contains(&named.num) {
                return None;
            }
            match self.overlay.get(&named.num) {
                Some(Written::Stream(_)) => Some(ContentsEntry::Stream),
                Some(Written::Object(object)) => Some(ContentsEntry::of(object)),
                None => self.doc.get(named).ok().map(|o| ContentsEntry::of(&o)),
            }
        })
    }

    /// The content of `page` as this editor has it: the streams
    /// [`DocumentEditor::page_contents`] lists, joined ([`Contents::joined`]).
    #[doc(hidden)]
    #[must_use]
    pub fn joined_contents(&self, page: ObjRef) -> Contents {
        let streams = self.page_contents(page);
        Contents::joined(&self.doc, page, streams, |part| self.stream_bytes(part))
    }

    /// [`Bracket::beside`] what `page` draws.
    pub(super) fn bracket_beside(
        &self,
        page: ObjRef,
        placement: StampPlacement,
    ) -> Option<Bracket> {
        match placement {
            StampPlacement::Under => Some(Bracket::default()),
            StampPlacement::Over => Bracket::beside(&self.joined_contents(page), placement),
        }
    }

    /// A new, unfiltered content stream holding `data`.
    pub(super) fn new_content(&mut self, data: Vec<u8>) -> ObjRef {
        let reference = self.allocate();
        self.put_stream(
            reference,
            StreamData {
                dict: Dict::new(),
                data,
            },
        );
        reference
    }
}

/// The dictionary of a form XObject of `into`.
pub(super) fn form_dict<T: CopyInto>(
    into: &T,
    bbox: &[f64; 4],
    matrix: Option<[f64; 6]>,
    resources: Dict,
) -> Dict {
    let real = |values: &[f64]| Object::Array(values.iter().map(|v| Object::Real(*v)).collect());
    let mut dict = Dict::new();
    dict.insert(Name::TYPE, Object::Name(into.symbol(b"XObject")));
    dict.insert(into.symbol(b"Subtype"), Object::Name(into.symbol(b"Form")));
    dict.insert(into.symbol(b"BBox"), real(bbox));
    if let Some(matrix) = matrix {
        dict.insert(into.symbol(b"Matrix"), real(&matrix));
    }
    dict.insert(Name::RESOURCES, Object::Dict(resources));
    dict
}

/// The form XObject of `into` that draws what the content of `page` of `source` does,
/// with everything that is drawn with copied by `copies`
/// ([`DocumentEditor::import_pages_as_forms`]).
pub(super) fn page_form<T: CopyInto>(
    into: &mut T,
    copies: &mut Copies,
    source: &CosDocument,
    page: &pages::Page,
    bbox: &[f64; 4],
    matrix: Option<[f64; 6]>,
) -> Option<StreamData> {
    let content = PageContent::drawn(into, copies, source, page, false)?;
    let mut dict = form_dict(into, bbox, matrix, content.resources);
    if let Some(group) = content.group {
        dict.insert(into.symbol(b"Group"), group);
    }
    let data = content.data;
    Some(StreamData { dict, data })
}

/// What opens the marked-content sequence a stamp is drawn in: its tag and
/// property list, and nothing where it is drawn in none. `None` for a list
/// that refers to an object.
pub(super) fn opening(marked: Option<(&[u8], &Dict)>, names: &NameTable) -> Option<Vec<u8>> {
    let mut opening = Vec::new();
    let Some((tag, properties)) = marked else {
        return Some(opening);
    };
    crate::write::write_name(&mut opening, tag);
    if properties.is_empty() {
        opening.extend_from_slice(b" BMC\n");
        return Some(opening);
    }
    let mut properties = Object::Dict(properties.clone());
    if refers(&properties, 0) {
        return None;
    }
    // In a dictionary of the file its numbers would be rounded as it is put.
    crate::write::round_reals(&mut properties, &[]);
    opening.push(b' ');
    crate::write::write_object(&mut opening, &properties, names);
    opening.extend_from_slice(b" BDC\n");
    Some(opening)
}

/// The drawing of the XObject `name` in the sequence `opening` opens.
pub(super) fn drawn(opening: &[u8], name: &[u8]) -> Vec<u8> {
    let mut drawn = opening.to_vec();
    crate::write::write_name(&mut drawn, name);
    drawn.extend_from_slice(b" Do");
    if !opening.is_empty() {
        drawn.extend_from_slice(b"\nEMC");
    }
    drawn
}

/// Removes the innermost `kind` from `open`, and says whether there was one.
///
/// The innermost of that kind rather than the innermost of all: content that
/// interleaves a save with a marked-content sequence still closes each where
/// a reader closes it.
fn close_last(open: &mut Vec<Opened>, kind: Opened) -> bool {
    match open.iter().rposition(|opened| *opened == kind) {
        Some(at) => {
            open.remove(at);
            true
        }
        None => false,
    }
}

/// Whether `value` holds a reference to an object, or is nested deeper than
/// anything here is followed.
fn refers(value: &Object, depth: u32) -> bool {
    match value {
        _ if depth > limits::MAX_NEST_DEPTH => true,
        Object::Ref(_) | Object::Stream(_) => true,
        Object::Array(items) => items.iter().any(|item| refers(item, depth + 1)),
        Object::Dict(dict) => dict.iter().any(|(_, item)| refers(item, depth + 1)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    /// An editor over a one-page document whose content is `content`, and the page.
    fn editor(content: &str) -> (DocumentEditor, ObjRef) {
        let bytes = format!(
            "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
trailer\n<< /Size 5 /Root 1 0 R >>\n%%EOF\n",
            content.len()
        );
        let doc = CosDocument::open(bytes.into_bytes()).expect("it opens");
        (DocumentEditor::new(Arc::new(doc)), ObjRef::new(3, 0))
    }

    /// A page turned into a form says what its file does, number for number, but for
    /// what ties an object to that file's structure tree (14.7.4.4).
    #[test]
    fn a_page_is_a_form_in_the_numbers_of_its_file() {
        let source = "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 59.527559055 9.12345678] /StructParents 0 \
/Group 5 0 R /Resources << /ExtGState << /G << /ca 0.123456789 >> >> \
/XObject << /StructParent 4 0 R >> >> >>\nendobj\n\
4 0 obj\n<< /Subtype /Form /BBox [0 0 1.23456789 1] /StructParent 7 /StructParents 1 /Length 0 >>\n\
stream\n\nendstream\nendobj\n\
5 0 obj\n<< /S /Transparency /CS /DeviceRGB /I true >>\nendobj\n\
trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n";
        let source = CosDocument::open(source.as_bytes()).expect("it opens");
        let (mut editor, _) = editor("");
        let form = editor
            .import_page_as_form(&source, 0, None)
            .expect("a page");

        let numbers = |dict: &Dict, key: &[u8]| -> Vec<f64> {
            let array = Resolve::resolve_key(&editor, dict, editor.intern(key));
            let array = array.as_array().expect("an array");
            array.iter().filter_map(Object::as_number).collect()
        };
        let within = |dict: &Dict, key: &[u8]| -> Dict {
            let value = Resolve::resolve_key(&editor, dict, editor.intern(key));
            value.as_dict().expect("a dictionary").clone()
        };
        let object = DocumentEditor::get(&editor, form).expect("it is written");
        let form = object.as_dict().expect("a form");
        assert_eq!(numbers(form, b"BBox"), [0.0, 0.0, 59.527559055, 9.12345678]);
        let group = within(form, b"Group");
        let entry = |key: &[u8]| group.get(editor.intern(key)).cloned();
        assert_eq!(entry(b"I"), Some(Object::Bool(true)));
        assert_eq!(
            entry(b"CS"),
            Some(Object::Name(editor.intern(b"DeviceRGB")))
        );

        let resources = within(form, b"Resources");
        let state = within(&within(&resources, b"ExtGState"), b"G");
        assert_eq!(state.get_number(editor.intern(b"ca")), Some(0.123456789));
        // The name of a resource, and not a key of the structure tree's.
        let inner = within(&within(&resources, b"XObject"), b"StructParent");
        assert_eq!(numbers(&inner, b"BBox"), [0.0, 0.0, 1.23456789, 1.0]);
        for tie in [&b"StructParent"[..], b"StructParents"] {
            assert!(!inner.contains_key(editor.intern(tie)));
        }
    }

    fn bracket(content: &str) -> Bracket {
        let (editor, page) = editor(content);
        let bracket = editor.bracket_beside(page, StampPlacement::Over);
        bracket.expect("it is read")
    }

    fn balanced(content: &str) -> bool {
        // Nothing before the page's content and nothing after it: the stamp
        // simply follows.
        bracket(content) == Bracket::default()
    }

    #[test]
    fn content_that_restores_what_it_changes_is_left_alone() {
        assert!(balanced(""));
        assert!(balanced("q 2 0 0 2 0 0 cm 1 0 0 rg 0 0 1 1 re f Q"));
        assert!(balanced("0 0 m 1 1 l S /Fm0 Do /Sh0 sh BT (x) Tj ET"));
        assert!(balanced(
            "q q 0.5 g Q 1 w Q /P <</MCID 0>> BDC 0 0 1 1 re f EMC"
        ));
        assert!(
            balanced("q (a Q string) Tj Q"),
            "a Q inside a string is text"
        );
        assert!(
            balanced("BT 0 -20 Td T* (x) ' ET"),
            "Td, T* and ' move within the text object only"
        );
        assert!(
            balanced("q /P BMC Q EMC"),
            "interleaved, and each closed where a reader closes it"
        );
        assert!(balanced("ET EMC"), "a stray closer closes nothing");
        // An inline image is skipped to its `EI` as the interpreter skips it,
        // so bytes in its data that spell operators are not counted.
        assert!(balanced("BI /W 1 /H 1 /BPC 8 /CS /G ID \u{0} EI"));
        assert!(balanced("BI /W 2 /H 1 /BPC 8 /CS /G ID q  EI"));
    }

    #[test]
    fn content_that_leaves_its_state_changed_is_not() {
        for content in [
            "2 0 0 2 0 0 cm",
            "1 0 0 rg 0 0 1 1 re f",
            "q 0 0 1 1 re f",
            "0 0 1 1 re f Q",
            "0 0 10 10 re W n",
            "BT /F1 12 Tf (x) Tj ET",
            "1 2 (x) \"",
            // Table 108: `TD` is `-ty TL tx ty Td`, and `TL` outlives `ET`.
            "BT 0 -20 TD ET",
            "/OC /L BDC 0 0 1 1 re f",
            "BI /W 1 /H 1 /BPC 8 /CS /G ID \u{0} EI 2 0 0 2 0 0 cm",
        ] {
            assert!(!balanced(content), "{content:?}");
        }
    }

    /// What the content left open is closed innermost first, and a `q` goes
    /// before it only when something outside every `q` changed the state —
    /// in which case one more `Q` follows the closers.
    #[test]
    fn what_is_left_open_is_closed_innermost_first() {
        let cases: [(&str, bool, &[&[u8]]); 11] = [
            ("q 0 0 1 1 re f", false, &[b"Q"]),
            ("/OC /L BDC 0 0 1 1 re f", false, &[b"EMC"]),
            ("q /P BMC BT (x) Tj", false, &[b"ET", b"EMC", b"Q"]),
            ("BT BT (x) Tj", false, &[b"ET"]),
            // The review's two pages: a `cm` before an unclosed `q`, whose
            // `Q` alone would restore the scaled state; and a layer opened
            // and never closed, which would hide the stamp with it.
            ("2 0 0 2 0 0 cm q 0 0 1 rg", true, &[b"Q", b"Q"]),
            ("/OC /L BDC 0 0 1 rg 5 5 10 10 re f", true, &[b"EMC", b"Q"]),
            ("BT 0 -20 TD ET", true, &[b"Q"]),
            ("1 w q /P BMC", true, &[b"EMC", b"Q", b"Q"]),
            // A path nothing paints: a stamp that paints one of its own would
            // paint it too, and set the clip it was to be.
            ("0 0 m 1 1 l", false, &[b"n"]),
            ("0 0 m 1 1 l S q 0 0 1 1 re", false, &[b"n", b"Q"]),
            ("0 0 1 1 re W", true, &[b"n", b"Q"]),
        ];
        for (content, open, close) in cases {
            assert_eq!(
                bracket(content),
                Bracket {
                    open,
                    close: close.to_vec()
                },
                "{content:?}"
            );
        }
    }

    /// Content this cannot follow gets one pair around it and no more.
    #[test]
    fn content_that_cannot_be_followed_is_bracketed_blind() {
        assert_eq!(bracket("0 0 1 1 re f Q"), Bracket::blind(), "Q underflows");
        assert_eq!(bracket("ID EI"), Bracket::blind(), "image data with no BI");
        assert_eq!(
            bracket(&"q ".repeat(limits::MAX_NEST_DEPTH as usize + 1)),
            Bracket::blind(),
            "deeper than any reader follows"
        );
        assert_eq!(
            bracket(&"q ".repeat(limits::MAX_NEST_DEPTH as usize))
                .close
                .len(),
            limits::MAX_NEST_DEPTH as usize,
            "and as deep as that is followed"
        );
    }

    /// Content with something drawn over it in the one stream is bracketed as the page
    /// would be, and loses a `Q` that has nothing to restore.
    #[test]
    fn something_is_drawn_over_content_in_the_one_stream() {
        let over = |content: &str| {
            let out = drawn_over(content.as_bytes(), b"0 0 1 1 re f\n");
            String::from_utf8(out).expect("text")
        };
        assert_eq!(over("q Q\n"), "q Q\n\n0 0 1 1 re f\n");
        assert_eq!(over("1 w q"), "q\n1 w q\nQ\nQ\n0 0 1 1 re f\n");
        assert_eq!(over("q Q Q 1 w Q"), "q\nq Q   1 w  \nQ\n0 0 1 1 re f\n");
        assert_eq!(over("Q ID"), "q\n  ID\nQ\n0 0 1 1 re f\n");
    }

    #[test]
    fn a_name_is_the_prefix_and_the_smallest_free_number() {
        let (mut editor, _) = editor("");
        let first = editor.add_resource(0, b"XObject", b"Stamp", Object::Null);
        let second = editor.add_resource(0, b"XObject", b"Stamp", Object::Null);
        assert_eq!(first.as_deref(), Some(&b"Stamp0"[..]));
        assert_eq!(second.as_deref(), Some(&b"Stamp1"[..]));
    }

    /// A caller names several things in a copy of the page's resources before
    /// it writes one: each past the names the page has and the ones named since,
    /// and nothing of the document changed.
    #[test]
    fn a_resource_is_named_in_the_callers_copy() {
        let (mut editor, _) = editor("");
        let page = ObjRef::new(3, 0);
        assert_eq!(editor.page_resources(page), Some(Dict::new()));
        editor.add_resource(0, b"ExtGState", b"GS", Object::Null);
        let revision = editor.revision();

        let mut resources = editor.page_resources(page).expect("the page has them");
        let mut named = |category: &[u8], object: i64| {
            editor.name_resource(&mut resources, category, b"GS", Object::Int(object))
        };
        assert_eq!(named(b"ExtGState", 1).as_deref(), Some(&b"GS1"[..]));
        assert_eq!(named(b"ExtGState", 2).as_deref(), Some(&b"GS2"[..]));
        assert_eq!(named(b"Font", 3).as_deref(), Some(&b"GS0"[..]));
        assert_eq!(named(b"", 4), None);
        let states = resources.get_dict(editor.intern(b"ExtGState"));
        let states = states.expect("the category's own");
        assert_eq!(states.get_int(editor.intern(b"GS2")), Some(2));
        assert_eq!(editor.revision(), revision, "the page is as it was");
        assert_ne!(editor.page_resources(page), Some(resources));
        assert_eq!(editor.page_resources(ObjRef::new(99, 0)), None);
    }
}
