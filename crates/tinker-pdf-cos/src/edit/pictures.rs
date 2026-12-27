//! The pictures an annotation is given (12.5.5): a form for each of its appearances and
//! for each state it can be in (Table 168), made by whoever gives it or of what a page
//! draws.

use super::layers::OwnLayer;
use super::looks::{Look, Numbers};
use super::painting::{paints, Painting};
use super::save::refs_in;
use super::stamp::{form_dict, page_form};
use super::{without, DocumentEditor};
use crate::appearance::{rect_of, unsaid, AppearanceKind, Art, Frame, Turned};
use crate::build::is_box;
use crate::copy::{Copies, CopyInto};
use crate::doc::CosDocument;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::on_page;
use crate::pages::{Page, Rect};
use crate::resolve::Resolve;
use crate::write::StreamData;

/// What a page shows, as [`DocumentEditor::set_annotation_drawing`] makes a picture of
/// it: its content, and over that its annotations.
#[derive(Clone, Copy)]
pub struct PageDrawing<'a> {
    /// The document the page is of.
    pub source: &'a CosDocument,
    /// The page.
    pub page: &'a Page,
    /// The annotations that are shown, by where each is in the page's `/Annots`.
    pub annotations: &'a [usize],
    /// Whether what an object says is optional content (8.11) is shown: a group or a
    /// membership dictionary, or a reference to one. `None` for any other object.
    pub shows: &'a dyn Fn(&Object) -> Option<bool>,
}

impl core::fmt::Debug for PageDrawing<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("PageDrawing")
            .field("page", &self.page.reference)
            .field("annotations", &self.annotations)
            .finish_non_exhaustive()
    }
}

/// An annotation that is to be given a picture.
struct Bearer {
    r: ObjRef,
    now: Dict,
    /// What it is before that, and the look it has then, where it is not to stay as it
    /// is.
    first: Option<(Dict, Look)>,
    rect: Rect,
    turned: Option<Turned>,
}

impl Bearer {
    /// The frame `picture` is shown by where the annotation stands, `Some(None)` where it
    /// needs none, and `None` where nothing is seen of it.
    fn frame(&self, doc: &dyn Resolve, picture: ObjRef) -> Option<Option<Frame>> {
        let art = Art::given(doc, picture, self.rect)?;
        let turned = self.turned.as_ref();
        Some(turned.and_then(|turned| art.frame(doc, self.rect, Some(turned))))
    }
}

impl DocumentEditor {
    /// Has the annotation `r` shown by the form XObject `form`, as its appearance of
    /// `kind`: for the state `state`, which its `/AS` names while it is in that, or
    /// whatever its state where that is `None` (Table 168).
    ///
    /// 12.5.5 fits the form to the annotation's `/Rect`, and to the box that is turned
    /// where the annotation stands so ([`crate::appearance::turned`]), which it goes on
    /// doing. It takes the place of the one there was: one for a state that of one for
    /// them all, and the other way round. An annotation without an `/AS` is in the first
    /// state it is given a picture for, and one with no picture for any has no `/AS`.
    /// Whatever of its look is out of date is drawn anew before that, and one with no
    /// normal appearance is given the one this engine draws, which an appearance
    /// dictionary cannot be without.
    ///
    /// The picture is somebody else's from then on, and stands for as long as
    /// [`DocumentEditor::update_annotation`] has one stand.
    ///
    /// Returns false, changing nothing, for a `form` that is no form XObject, for an `r`
    /// that is no annotation, that has a `/Rect` nothing is seen in, or that is a pop-up,
    /// which 12.5.6.14 forbids an appearance, and for a `kind` beside the normal one of an
    /// annotation that has none and that nothing is drawn of.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::appearance::AppearanceKind;
    /// # use tinker_pdf_cos::{
    /// #     annot, CosDocument, Dict, DocumentBuilder, DocumentEditor, FormXObject, Object, Rect,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let rect = Rect { x0: 20.0, y0: 30.0, x1: 60.0, y1: 70.0 };
    /// # let red = annot::Color { r: 0.8, g: 0.0, b: 0.0 };
    /// # let square = annot::square(editor.document(), rect, red, 2.0);
    /// # let square = editor.add_annotation(0, square).ok_or("no page")?;
    /// // A square is filled while the pointer is over it.
    /// let filled = FormXObject {
    ///     bbox: [0.0, 0.0, 10.0, 10.0],
    ///     matrix: None,
    ///     group: None,
    ///     content: b"0.8 0 0 rg 0 0 10 10 re f",
    /// };
    /// let filled = editor.add_form(&filled, Dict::new()).ok_or("not a form")?;
    /// assert!(editor.set_annotation_appearance(square, AppearanceKind::Rollover, None, filled));
    /// let over = editor.entry_at("/Root/Pages/Kids/0/Annots/0/AP/R")?;
    /// assert_eq!(over, Object::Ref(filled));
    ///
    /// assert!(editor.remove_annotation_appearance(square, AppearanceKind::Rollover, None));
    /// // The one it is printed as is one that it cannot be without.
    /// assert!(!editor.remove_annotation_appearance(square, AppearanceKind::Normal, None));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_annotation_appearance(
        &mut self,
        r: ObjRef,
        kind: AppearanceKind,
        state: Option<&[u8]>,
        form: ObjRef,
    ) -> bool {
        let _entry = self.enter("set_annotation_appearance");
        let state = state.map(|state| self.intern(state));
        let Some(bearer) = self.bearer(r, kind).filter(|_| self.is_form(form)) else {
            return false;
        };
        let Some(frame) = bearer.frame(self, form) else {
            return false;
        };
        self.show_by(bearer, kind, state, (form, frame), Numbers::default());
        true
    }

    /// [`DocumentEditor::set_annotation_appearance`] with a picture of what a page shows,
    /// upright as the page is: the page's content as
    /// [`DocumentEditor::import_page_as_form`] makes a form of it, turned as its `/Rotate`
    /// says, and over that the normal appearances of those of its annotations that
    /// `drawing` names, as 12.5.5 paints them.
    ///
    /// Optional content is as `drawing` shows it, in whatever configuration the document
    /// is opened: what is shown is in no layer any more, and what is not is in one that
    /// this editor adds to the document for it, which is off and locked. It is in the
    /// file, for all that nobody sees it.
    ///
    /// Everything it takes is the annotation's own, and goes with its look.
    ///
    /// Returns false, changing nothing, where that does, for a page without an area, and
    /// where something of the page has not arrived (`docs/design/streaming-open.md`, *An
    /// edit*).
    ///
    /// Plumbing, hidden as [`DocumentEditor::record_copy`] is and for its reason:
    /// the facade's `annotate::set_appearance` gives it the page it takes.
    #[doc(hidden)]
    pub fn set_annotation_drawing(
        &mut self,
        r: ObjRef,
        kind: AppearanceKind,
        state: Option<&[u8]>,
        drawing: &PageDrawing<'_>,
    ) -> bool {
        let _entry = self.enter("set_annotation_drawing");
        let drawn = self.if_whole(drawing.source, |editor| {
            editor.show_drawing(r, kind, state, drawing)
        });
        drawn.unwrap_or(false)
    }

    /// [`DocumentEditor::set_annotation_drawing`] of what is there of its page.
    fn show_drawing(
        &mut self,
        r: ObjRef,
        kind: AppearanceKind,
        state: Option<&[u8]>,
        drawing: &PageDrawing<'_>,
    ) -> bool {
        let state = state.map(|state| self.intern(state));
        let Some(bearer) = self.bearer(r, kind) else {
            return false;
        };
        let mut taking = Taking {
            editor: self,
            numbers: Numbers::default(),
            shows: drawing.shows,
            hiding: None,
        };
        let form = taking.form(drawing);
        let Taking {
            numbers, hiding, ..
        } = taking;
        let picture = form.and_then(|form| {
            let frame = bearer.frame(self, form)?;
            let hide = |group| self.make_own_layer(OwnLayer::Hidden, group);
            let hidden = hiding.is_none_or(hide);
            hidden.then_some((form, frame))
        });
        let Some(picture) = picture else {
            self.give_back(numbers);
            return false;
        };
        self.hold_encrypted(drawing.source);
        self.show_by(bearer, kind, state, picture, numbers);
        true
    }

    /// Takes the appearance of `kind` from the annotation `r`: the one for the state
    /// `state`, or the one or all of them that it has where that is `None`. It is shown by
    /// its normal one there (Table 168). An annotation that then has no picture for any
    /// state has no `/AS`, and whatever of its look is out of date is drawn anew.
    ///
    /// Returns false, changing nothing, for one that `r` does not have, and for the last
    /// normal one, which an appearance dictionary cannot be without:
    /// [`DocumentEditor::redraw_annotation`] has this engine's take its place.
    pub fn remove_annotation_appearance(
        &mut self,
        r: ObjRef,
        kind: AppearanceKind,
        state: Option<&[u8]>,
    ) -> bool {
        let _entry = self.enter("remove_annotation_appearance");
        let state = state.map(|state| self.intern(state));
        let there = self
            .dictionary_at(r)
            .filter(|(_, now)| self.appearances_less(now, kind, state).is_some());
        let Some((r, _)) = there else {
            return false;
        };
        self.refresh(r);
        // Gone with a look that was out of date, or not.
        if let Some((r, now)) = self.dictionary_at(r) {
            if let Some(left) = self.appearances_less(&now, kind, state) {
                self.put_appearances(r, now, left, Numbers::default());
            }
        }
        true
    }

    /// The annotation `r`, where it can be given an appearance of `kind`.
    fn bearer(&self, r: ObjRef, kind: AppearanceKind) -> Option<Bearer> {
        let (r, now) = self.dictionary_at(r)?;
        let subtype = Resolve::resolve_key(self, &now, Name::SUBTYPE).as_name()?;
        if subtype == self.intern(b"Popup") {
            return None;
        }
        let basis = self.basis(r, &now);
        let mut first = self.look_anew(Some(r), &now, basis.as_ref());
        let normal = match &first {
            Some((_, look)) => !look.is_none(),
            None => self.is_normal(&self.appearances_of(&now)),
        };
        if kind != AppearanceKind::Normal && !normal {
            first = Some((now.clone(), self.own_look(&now)?));
        }
        Some(Bearer {
            r,
            first,
            rect: rect_of(self, &now)?,
            turned: self.turned(&now),
            now,
        })
    }

    /// Shows `bearer` by a picture, in its frame where it needs one, as its appearance of
    /// `kind` for `state`. What `numbers` are of is the picture.
    fn show_by(
        &mut self,
        bearer: Bearer,
        kind: AppearanceKind,
        state: Option<Name>,
        (picture, frame): (ObjRef, Option<Frame>),
        mut numbers: Numbers,
    ) {
        let Bearer { r, now, first, .. } = bearer;
        // One that this editor drew is no longer its own to write over.
        self.drawings.let_go(vec![picture.num], &self.overlay);
        let mut annotation = now;
        if let Some((given, look)) = first {
            self.wear(r, &annotation, given, look, true);
            if let Some((_, worn)) = self.dictionary_at(r) {
                annotation = worn;
            }
        }
        let form = match frame {
            Some(frame) => {
                let painted = self.painted_for(picture, &frame, &mut numbers);
                self.write_frame(painted, &frame, &mut numbers)
            }
            None => picture,
        };
        let key = self.intern(kind.key());
        let mut appearances = self.appearances_of(&annotation);
        let value = match state {
            Some(state) => {
                let mut states = self.states_of(&appearances, key).unwrap_or_default();
                states.insert(state, Object::Ref(form));
                let shown = self.intern(b"AS");
                let now = Resolve::resolve_key(self, &annotation, shown).as_name();
                if now.is_none() {
                    annotation.insert(shown, Object::Name(state));
                }
                Object::Dict(states)
            }
            None => Object::Ref(form),
        };
        appearances.insert(key, value);
        self.put_appearances(r, annotation, appearances, numbers);
    }

    /// Writes `annotation`, the object `r`, with `appearances` as its `/AP`, and nothing of
    /// a look this editor drew or made that they do not have. What `numbers` are of is of
    /// that look.
    fn put_appearances(
        &mut self,
        r: ObjRef,
        mut annotation: Dict,
        appearances: Dict,
        numbers: Numbers,
    ) {
        // Table 164: `/AS` is of an annotation that has one of these for a state.
        let stated = AppearanceKind::ALL.iter().any(|kind| {
            let key = self.intern(kind.key());
            self.states_of(&appearances, key).is_some()
        });
        if !stated {
            annotation = without(&annotation, self.intern(b"AS"));
        }
        annotation.insert(self.intern(b"AP"), Object::Dict(appearances));
        let annotation = Object::Dict(annotation);
        let mut named = Vec::new();
        refs_in(&annotation, &mut named, 0);
        self.put_stated(r, annotation);
        self.settle(r, numbers);
        self.sweep_look(r, named.into_iter().map(|r| r.num).collect());
    }

    /// The appearance dictionary of `annotation`, empty where it has none.
    pub(super) fn appearances_of(&self, annotation: &Dict) -> Dict {
        let key = self.intern(b"AP");
        let value = annotation.get(key);
        let value = value.filter(|value| self.stream_named(value).is_none());
        let appearances = value.map(|value| Resolve::resolve(self, value));
        let appearances = appearances.as_deref().and_then(Object::as_dict);
        appearances.cloned().unwrap_or_default()
    }

    /// What `appearances` has for each state under `key`; `None` for one appearance
    /// whatever the state, and for none.
    pub(super) fn states_of(&self, appearances: &Dict, key: Name) -> Option<Dict> {
        let value = appearances
            .get(key)
            .filter(|value| self.stream_named(value).is_none())?;
        Resolve::resolve(self, value).as_dict().cloned()
    }

    /// Whether `appearances` has a normal one, for one state at least.
    fn is_normal(&self, appearances: &Dict) -> bool {
        let key = self.intern(AppearanceKind::Normal.key());
        let is_stream = |value: &Object| self.stream_named(value).is_some();
        appearances.get(key).is_some_and(is_stream)
            || self
                .states_of(appearances, key)
                .is_some_and(|states| states.iter().any(|(_, value)| is_stream(value)))
    }

    /// The appearance dictionary of `annotation` without what
    /// [`DocumentEditor::remove_annotation_appearance`] takes from it, or `None` as that
    /// has it.
    fn appearances_less(
        &self,
        annotation: &Dict,
        kind: AppearanceKind,
        state: Option<Name>,
    ) -> Option<Dict> {
        let key = self.intern(kind.key());
        let mut appearances = self.appearances_of(annotation);
        let left = match state {
            None => Dict::new(),
            Some(state) => {
                let states = self.states_of(&appearances, key)?;
                states.get(state)?;
                without(&states, state)
            }
        };
        appearances.get(key)?;
        if left.is_empty() {
            appearances = without(&appearances, key);
        } else {
            appearances.insert(key, Object::Dict(left));
        }
        self.is_normal(&appearances).then_some(appearances)
    }
}

/// What a page shows as it is taken into an editor for the picture of an annotation:
/// under the numbers of that one's look, and with what is optional content (8.11) as it is
/// shown. What is shown is in no layer there, and what is not is in one that is hidden.
struct Taking<'e, 'd> {
    editor: &'e mut DocumentEditor,
    numbers: Numbers,
    shows: &'d dyn Fn(&Object) -> Option<bool>,
    /// The group that hides what is not shown, where something was not.
    hiding: Option<ObjRef>,
}

impl CopyInto for Taking<'_, '_> {
    fn next_number(&mut self) -> ObjRef {
        self.numbers.next(self.editor)
    }

    fn symbol(&self, bytes: &[u8]) -> Name {
        self.editor.symbol(bytes)
    }

    fn write(&mut self, at: ObjRef, object: Object) {
        CopyInto::write(self.editor, at, object);
    }

    fn write_stream(&mut self, at: ObjRef, stream: StreamData) {
        CopyInto::write_stream(self.editor, at, stream);
    }

    fn written(&self, at: ObjRef) -> Option<&Dict> {
        self.editor.written(at)
    }

    fn copying(&mut self, source: &CosDocument, from: ObjRef, to: ObjRef) {
        CopyInto::copying(self.editor, source, from, to);
    }

    fn instead(&mut self, _source: &CosDocument, value: &Object) -> Option<Object> {
        if (self.shows)(value)? {
            // 8.11.2.2: a membership that names no group has no effect on what is seen.
            let membership = Object::Name(self.symbol(b"OCMD"));
            return Some(Object::Dict(Dict::from_iter([(Name::TYPE, membership)])));
        }
        let hiding = match self.hiding {
            Some(group) => group,
            None => self.editor.own_layer(OwnLayer::Hidden),
        };
        self.hiding = Some(hiding);
        Some(Object::Ref(hiding))
    }
}

impl Taking<'_, '_> {
    /// Writes `form` as an object of its own.
    fn put(&mut self, form: StreamData) -> ObjRef {
        let at = self.next_number();
        self.write_stream(at, form);
        at
    }

    /// Writes the form that shows what `drawing` does, upright.
    fn form(&mut self, drawing: &PageDrawing<'_>) -> Option<ObjRef> {
        let page = drawing.page;
        let Rect { x0, y0, x1, y1 } = page.crop_box;
        let bbox = [x0, y0, x1, y1];
        if !is_box(&bbox) {
            return None;
        }
        let mut copies = Copies::default();
        let content = page_form(self, &mut copies, drawing.source, page, &bbox, None)?;
        let content = self.put(content);
        let painting = self.annotations(&mut copies, drawing);
        // The page as it is shown is turned clockwise (Table 30, `/Rotate`).
        let (turn, bbox): (Option<[i8; 4]>, _) = match page.rotation {
            90 => (Some([0, -1, 1, 0]), [y0, -x1, y1, -x0]),
            180 => (Some([-1, 0, 0, -1]), [-x1, -y1, -x0, -y0]),
            270 => (Some([0, 1, -1, 0]), [-y1, x0, -y0, x1]),
            _ => (None, bbox),
        };
        if painting.is_empty() && turn.is_none() {
            return Some(content);
        }

        let mut data = Vec::new();
        if let Some([a, b, c, d]) = turn {
            data.extend_from_slice(format!("{a} {b} {c} {d} 0 0 cm\n").as_bytes());
        }
        data.extend_from_slice(format!("/{PAGE} Do\n").as_bytes());
        data.extend_from_slice(&painting.content());
        let resources = painting.resources(self.editor, Some((PAGE, content)));
        let dict = form_dict(self, &bbox.map(|value| value + 0.0), None, resources);
        Some(self.put(StreamData { dict, data }))
    }

    /// The annotations `drawing` shows, for its page's space, their forms copied by
    /// `copies`.
    fn annotations(&mut self, copies: &mut Copies, drawing: &PageDrawing<'_>) -> Painting {
        let (source, page) = (drawing.source, drawing.page);
        let mut painting = Painting::default();
        let own = source.get(page.reference).ok();
        let Some(own) = own.as_deref().and_then(Object::as_dict) else {
            return painting;
        };
        let list = source.resolve_key(own, source.intern(b"Annots"));
        let list = list.as_array().unwrap_or_default();
        for entry in drawing.annotations.iter().filter_map(|at| list.get(*at)) {
            let annotation = source.resolve(entry);
            let shown = annotation
                .as_dict()
                .and_then(|annotation| on_page::shown(source, annotation, page.rotation));
            let Some(shown) = shown else {
                continue;
            };
            // Whatever layer it is in is shown, so it is painted in none.
            painting.add(paints(source, &shown), &shown, |shown, group| {
                let unsaid = unsaid(source, shown.form, shown.matrix, page.crop_box, group)?;
                let copy = if unsaid.is_empty() {
                    copies.value(self, source, &Object::Ref(shown.form), 0)
                } else {
                    copies.saying(self, source, shown.form, unsaid)
                };
                copy?.as_objref()
            });
        }
        painting
    }
}

/// The name a picture of a page draws the page's own content by.
const PAGE: &str = "TpdfPage";

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::super::looks::tests::{
        add, change, content, dictionary, editor, normal, quarter, stand, SQUARE, THEIRS,
    };
    use super::*;
    use crate::appearance::tests::{form_doc, parsed};
    use crate::appearance::turned;
    use crate::pages;
    use AppearanceKind::{Down, Normal, Rollover};

    fn r(num: u32) -> ObjRef {
        ObjRef::new(num, 0)
    }

    /// Every form `annotation` has, as its key and its state, in the order they are there.
    fn forms(editor: &DocumentEditor, annotation: ObjRef) -> Vec<(String, ObjRef)> {
        let text = |name: Name| {
            let name = editor.doc.name_bytes(name).expect("a name");
            String::from_utf8(name.to_vec()).expect("text")
        };
        let mut forms = Vec::new();
        let appearances = editor.appearances_of(&dictionary(editor, annotation));
        for (key, value) in appearances.iter() {
            match editor.states_of(&appearances, *key) {
                Some(states) => forms.extend(states.iter().map(|(state, form)| {
                    let name = format!("{} {}", text(*key), text(*state));
                    (name, form.as_objref().expect("a form"))
                })),
                None => forms.push((text(*key), value.as_objref().expect("a form"))),
            }
        }
        forms
    }

    fn state(editor: &DocumentEditor, annotation: ObjRef) -> Option<String> {
        let annotation = dictionary(editor, annotation);
        let state = annotation.get_name(editor.intern(b"AS"))?;
        let state = editor.doc.name_bytes(state)?.to_vec();
        String::from_utf8(state).ok()
    }

    /// A picture takes the place of the one there was of its kind, and nothing else: one
    /// for a state that of one for them all, which `/AS` is there for.
    #[test]
    fn a_picture_is_given_for_each_appearance_and_each_state() {
        let (_, mut editor) = editor(&[THEIRS, THEIRS]);
        let square = add(&mut editor, SQUARE);
        let own = normal(&editor, square).expect("it is drawn");
        let had = editor.changed_numbers();
        let named = |names: &[(&str, ObjRef)]| -> Vec<(String, ObjRef)> {
            let named = names.iter().map(|(name, form)| ((*name).to_owned(), *form));
            named.collect()
        };

        assert!(editor.set_annotation_appearance(square, Down, None, r(4)));
        assert!(editor.set_annotation_appearance(square, Rollover, None, r(5)));
        let all = named(&[("N", own), ("D", r(4)), ("R", r(5))]);
        assert_eq!(forms(&editor, square), all);
        assert_eq!(editor.changed_numbers(), had, "the pictures are the file's");
        assert_eq!(editor.refresh_annotations(0), Some(Vec::new()));
        // What it has of this engine's is so still, and somebody's picture of a red square
        // is none of a blue one.
        assert!(change(&mut editor, square, "/C [0 0 1]"));
        assert_eq!(forms(&editor, square), named(&[("N", own)]));
        assert!(content(&editor, own).contains("0 0 1 RG"));

        // Each state has its own, and is chosen among by the one `/AS` names.
        assert!(editor.set_annotation_appearance(square, Down, Some(b"On"), r(4)));
        assert_eq!(state(&editor, square).as_deref(), Some("On"));
        assert!(editor.set_annotation_appearance(square, Normal, Some(b"Off"), r(5)));
        assert_eq!(state(&editor, square).as_deref(), Some("On"));
        assert!(!editor.changed_numbers().contains(&own.num), "it is gone");
        assert!(editor.set_annotation_appearance(square, Normal, Some(b"On"), r(4)));
        let all = named(&[("N Off", r(5)), ("N On", r(4)), ("D On", r(4))]);
        assert_eq!(forms(&editor, square), all);
        assert_eq!(normal(&editor, square), Some(r(4)));

        // One is taken from it, and then the last of those for a state.
        assert!(editor.remove_annotation_appearance(square, Normal, Some(b"On")));
        assert_eq!(normal(&editor, square), None, "it has none for that");
        for (kind, state) in [
            (Normal, Some(b"On".as_slice())),
            (Normal, Some(b"Off")),
            (Normal, None),
            (Down, Some(b"Off")),
            (Rollover, None),
        ] {
            let was = dictionary(&editor, square);
            assert!(!editor.remove_annotation_appearance(square, kind, state));
            assert_eq!(dictionary(&editor, square), was);
        }
        assert!(editor.set_annotation_appearance(square, Normal, None, r(5)));
        assert_eq!(state(&editor, square).as_deref(), Some("On"));
        assert!(editor.remove_annotation_appearance(square, Down, Some(b"On")));
        assert_eq!(state(&editor, square), None);
        assert_eq!(forms(&editor, square), named(&[("N", r(5))]));
    }

    /// The state an annotation is in stays the one it says, where that is an object of its
    /// own (7.3.10) too, when another has a picture given to it.
    #[test]
    fn a_picture_for_another_state_leaves_the_one_that_is_shown() {
        let stamp = "<< /Type /Annot /Subtype /Stamp /Rect [0 0 9 9] /AS 5 0 R \
                     /AP << /N << /On 4 0 R >> >> >>";
        let (_, mut editor) = editor(&[THEIRS, "/On", stamp]);
        assert_eq!(normal(&editor, r(6)), Some(r(4)));
        assert!(editor.set_annotation_appearance(r(6), Normal, Some(b"Off"), r(4)));
        let shown = dictionary(&editor, r(6)).get_ref(editor.intern(b"AS"));
        assert_eq!(shown, Some(r(5)));
        assert_eq!(normal(&editor, r(6)), Some(r(4)));
    }

    /// One that has no normal appearance is given this engine's, which one for the pointer
    /// has to stand beside; and what is out of date is drawn before that.
    #[test]
    fn a_picture_for_the_pointer_stands_beside_a_normal_one() {
        let (_, mut editor) = editor(&[THEIRS, SQUARE, SQUARE]);
        let page = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots {} >>",
            "[5 0 R 6 0 R]"
        );
        let page = parsed(&editor.doc, &page);
        editor.put(r(3), Object::Dict(page));
        assert!(editor.set_annotation_appearance(r(5), Down, None, r(4)));
        let own = normal(&editor, r(5)).expect("it is drawn");
        assert!(content(&editor, own).contains("1 0 0 RG"));
        assert_eq!(forms(&editor, r(5))[1], ("D".to_owned(), r(4)));

        let blue = [0.0, 0.0, 1.0].map(Object::Real).to_vec();
        let mut square = dictionary(&editor, r(5));
        square.insert(editor.intern(b"C"), Object::Array(blue));
        editor.put_stated(r(5), Object::Dict(square));
        assert!(editor.set_annotation_appearance(r(5), Rollover, None, r(4)));
        let own = normal(&editor, r(5)).expect("it is drawn");
        assert!(content(&editor, own).contains("0 0 1 RG"));
        let kinds: Vec<String> = forms(&editor, r(5))
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(kinds, ["N", "R"], "the one held down was of a red one");
        assert_eq!(editor.refresh_annotations(0), Some(Vec::new()));

        // This engine's own look, given it for another appearance, is somebody's from then
        // on: what is drawn next is not drawn over it.
        assert!(editor.set_annotation_appearance(r(6), Normal, None, own));
        assert!(change(&mut editor, r(5), "/C [0 1 0]"));
        assert!(content(&editor, own).contains("0 0 1 RG"));
        assert_ne!(normal(&editor, r(5)), Some(own));
        assert!(editor.set_annotation_appearance(r(5), Down, None, own));
        let green = normal(&editor, r(5)).expect("it is drawn");
        assert!(editor.set_annotation_appearance(r(5), Rollover, None, green));
        assert!(change(&mut editor, r(5), "/C [1 0 0]"));
        assert!(content(&editor, green).contains("0 1 0 RG"));
    }

    /// What cannot be given a picture is as it was.
    #[test]
    fn a_picture_nothing_can_show_is_refused() {
        let image = "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray \
                     /BitsPerComponent 8 /Length 1 >>\nstream\n0\nendstream";
        let flat = THEIRS.replace("[0 0 100 50]", "[0 0 0 50]");
        let (_, mut editor) = editor(&[THEIRS, image, &flat]);
        let square = add(&mut editor, SQUARE);
        let cases = [
            (square, Normal, r(5)),
            (square, Normal, r(6)),
            (square, Normal, square),
            (square, Normal, r(99)),
            (r(99), Normal, r(4)),
            (r(4), Normal, r(4)),
        ];
        let mut refused = Vec::from(cases);
        for (annotation, kind) in [
            ("<< /Type /Annot /Subtype /Popup /Rect [0 0 9 9] >>", Normal),
            ("<< /Type /Annot /Rect [0 0 9 9] >>", Normal),
            (
                "<< /Type /Annot /Subtype /Square /Rect [0 0 9 0] >>",
                Normal,
            ),
            ("<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] >>", Down),
            (
                "<< /Type /Annot /Subtype /Widget /Rect [0 0 9 9] >>",
                Rollover,
            ),
            (
                "<< /Type /Annot /Subtype /Square /Rect [0 0 9 9] /C null >>",
                Down,
            ),
        ] {
            refused.push((add(&mut editor, annotation), kind, r(4)));
        }
        let numbers = editor.changed_numbers();
        for (annotation, kind, form) in refused {
            let was = Resolve::get(&editor, annotation).ok();
            assert!(!editor.set_annotation_appearance(annotation, kind, None, form));
            assert_eq!(Resolve::get(&editor, annotation).ok(), was);
        }
        assert_eq!(editor.changed_numbers(), numbers);
        // A link and a widget have one as any other has.
        for subtype in ["Link", "Widget"] {
            let annotation = format!("<< /Type /Annot /Subtype /{subtype} /Rect [0 0 9 9] >>");
            let annotation = add(&mut editor, &annotation);
            for kind in AppearanceKind::ALL {
                assert!(editor.set_annotation_appearance(annotation, kind, None, r(4)));
            }
            assert_eq!(forms(&editor, annotation).len(), 3, "{subtype}");
        }
    }

    /// One that stands turned goes on doing so, whatever it is shown by, and every picture
    /// it is given goes back to being itself when it no longer does.
    #[test]
    fn a_picture_stands_as_its_annotation_does() {
        let (_, mut editor) = editor(&[THEIRS]);
        let square = add(&mut editor, SQUARE);
        let turn = quarter([10.0, 10.0, 110.0, 60.0]);
        assert!(stand(&mut editor, square, "", Some(turn)));
        for (kind, state) in [
            (Down, None),
            (Normal, Some(b"On".as_slice())),
            (Normal, None),
        ] {
            assert!(editor.set_annotation_appearance(square, kind, state, r(4)));
            let now = dictionary(&editor, square);
            assert_eq!(turned(&editor, &now), Some(turn), "{kind:?} {state:?}");
        }
        let framed = forms(&editor, square);
        assert_eq!(framed.len(), 2);
        for (name, form) in framed {
            let art = Art::framed(&editor, form).expect("a frame");
            assert_eq!(art.form(), r(4), "{name}");
        }
        assert!(stand(&mut editor, square, "/Rect [10 10 110 60]", None));
        assert!(forms(&editor, square).iter().all(|(_, form)| *form == r(4)));
        assert_eq!(editor.changed_numbers(), [3, square.num]);
    }

    /// A document with one page: `page` is what that has beside its box, 60 by 40 from
    /// (10, 20), and `objects` are from the fourth on.
    fn source(page: &str, objects: &[&str]) -> CosDocument {
        let doc = form_doc("", objects);
        let mut editor = DocumentEditor::new(Arc::new(doc));
        let page = format!("<< /Type /Page /Parent 2 0 R /MediaBox [10 20 70 60] {page} >>");
        let page = parsed(&editor.doc, &page);
        editor.put(r(3), Object::Dict(page));
        crate::written_support::authored("a page", editor.save(&Default::default()))
    }

    /// What `drawing` shows, given to a stamp of `editor`'s that is as large.
    fn drawn(
        editor: &mut DocumentEditor,
        source: &CosDocument,
        annotations: &[usize],
        shows: &dyn Fn(&Object) -> Option<bool>,
    ) -> (ObjRef, ObjRef) {
        let stamp = add(
            editor,
            "<< /Type /Annot /Subtype /Stamp /Rect [0 0 60 40] /AP << /N 4 0 R >> >>",
        );
        let page = pages::at_counted(source, 0, None).expect("a page");
        let drawing = PageDrawing {
            source,
            page: &page,
            annotations,
            shows,
        };
        assert!(editor.set_annotation_drawing(stamp, Normal, None, &drawing));
        (stamp, normal(editor, stamp).expect("its picture"))
    }

    const NO_LAYERS: &dyn Fn(&Object) -> Option<bool> = &|_| None;

    fn numbers(doc: &dyn Resolve, dict: &Dict, key: &[u8]) -> Vec<f64> {
        let array = doc.resolve_key(dict, doc.intern(key));
        let array = array.as_array().unwrap_or_default();
        array.iter().filter_map(Object::as_number).collect()
    }

    /// A page's picture is the page as a form, which goes with the look it is, whatever it
    /// takes of the file.
    #[test]
    fn a_picture_of_a_page_goes_with_its_annotation() {
        let (_, mut editor) = editor(&[THEIRS]);
        let page = source(
            "/Resources << /XObject << /A 4 0 R >> >> /Contents 5 0 R",
            &[THEIRS, "<< /Length 5 >>\nstream\n/A Do\nendstream"],
        );
        let before = editor.changed_numbers();
        let (stamp, form) = drawn(&mut editor, &page, &[], NO_LAYERS);
        assert_eq!(content(&editor, form).trim(), "/A Do");
        let object = Resolve::get(&editor, form).expect("a form");
        let dict = object.as_dict().expect("a form");
        assert_eq!(numbers(&editor, dict, b"BBox"), [10.0, 20.0, 70.0, 60.0]);
        // The page, the stamp, the form and the form that draws.
        let one = editor.changed_numbers().len();
        assert_eq!(one, before.len() + 4);

        // Given another it has that alone, and nothing is left of either in the end.
        let page = pages::at_counted(&page, 0, None).map(|at| (page, at));
        let (page, at) = page.expect("a page");
        let drawing = PageDrawing {
            source: &page,
            page: &at,
            annotations: &[],
            shows: NO_LAYERS,
        };
        for _ in 0..3 {
            assert!(editor.set_annotation_drawing(stamp, Normal, None, &drawing));
            assert_eq!(editor.changed_numbers().len(), one);
        }
        assert!(editor.set_annotation_drawing(stamp, Down, Some(b"On"), &drawing));
        assert_eq!(editor.changed_numbers().len(), one + 2);
        assert!(editor.remove_annotation_appearance(stamp, Down, None));
        assert_eq!(editor.changed_numbers().len(), one);
        assert!(change(&mut editor, stamp, "/Name /Final"));
        assert_eq!(editor.changed_numbers().len(), one - 1, "this engine's");
        assert!(editor.set_annotation_drawing(stamp, Normal, None, &drawing));
        assert!(editor.set_annotation_appearance(stamp, Normal, None, r(4)));
        assert_eq!(editor.changed_numbers(), [3, stamp.num]);
    }

    /// A page that is shown turned is drawn turned by the content of its picture, whose
    /// matrix would have the annotation stand so.
    #[test]
    fn a_picture_of_a_turned_page_is_upright() {
        for (rotation, matrix, bbox) in [
            (90, "0 -1 1 0", [20.0, -70.0, 60.0, -10.0]),
            (180, "-1 0 0 -1", [-70.0, -60.0, -10.0, -20.0]),
            (270, "0 1 -1 0", [-60.0, 10.0, -20.0, 70.0]),
        ] {
            let (_, mut editor) = editor(&[THEIRS]);
            let page = source(&format!("/Rotate {rotation}"), &[]);
            let (stamp, form) = drawn(&mut editor, &page, &[], NO_LAYERS);
            let expected = format!("{matrix} 0 0 cm\n/TpdfPage Do\n");
            assert_eq!(content(&editor, form), expected);
            let object = Resolve::get(&editor, form).expect("a form");
            let dict = object.as_dict().expect("a form");
            assert_eq!(numbers(&editor, dict, b"BBox"), bbox, "{rotation}");
            assert_eq!(turned(&editor, &dictionary(&editor, stamp)), None);
        }
    }

    /// The annotations that are shown are painted over the page's content as 12.5.5 has
    /// it, one of them upright on a page that is not, which its `/F`, an object of its own,
    /// says, and one in its blend mode.
    #[test]
    fn a_picture_of_a_page_has_the_annotations_it_shows() {
        let square = |entries: &str| {
            format!("<< /Type /Annot /Subtype /Stamp /Rect [20 30 40 40] /AP << /N 4 0 R >> {entries} >>")
        };
        let list = [
            square(""),
            square("/BM /Multiply"),
            "<< /Type /Annot /Subtype /Square /Rect [20 30 40 40] >>".to_owned(),
            square("/F 5 0 R"),
            square("/F 2"),
            square("/BM /Multiply /Name /Draft"),
        ];
        let page = source(
            &format!("/Rotate 90 /Annots [{}]", list.join(" ")),
            &[THEIRS, "16"],
        );
        let (_, mut editor) = editor(&[THEIRS]);
        let before = editor.changed_numbers();
        let (_, form) = drawn(&mut editor, &page, &[0, 1, 2, 3, 5, 99], NO_LAYERS);
        assert_eq!(
            content(&editor, form),
            "0 -1 1 0 0 0 cm\n/TpdfPage Do\n\
             q 0.2 0 0 0.2 20 30 cm /TpdfFlat0 Do Q\n\
             q 0.2 0 0 0.2 20 30 cm /TpdfBlend0 gs /TpdfFlat1 Do Q\n\
             q 0 0.2 -0.2 0 30 40 cm /TpdfFlat0 Do Q\n\
             q 0.2 0 0 0.2 20 30 cm /TpdfBlend0 gs /TpdfFlat1 Do Q\n"
        );
        // One form for those in `Normal`, and one copy of it that is a group; and the page.
        let object = Resolve::get(&editor, form).expect("a form");
        let resources = object.as_dict().expect("a form").get_dict(Name::RESOURCES);
        let resources = resources.expect("resources").clone();
        let forms = resources
            .get_dict(editor.intern(b"XObject"))
            .expect("forms");
        let form_at = |name: &str| forms.get_ref(editor.intern(name.as_bytes())).expect(name);
        assert_eq!(forms.len(), 3);
        assert_ne!(form_at("TpdfFlat0"), form_at("TpdfFlat1"));
        // The page and the stamp, the picture, the page's form and those two.
        assert_eq!(editor.changed_numbers().len(), before.len() + 6);
    }

    /// Layers are as they were shown: what was is in none, and what was not is in one that
    /// is off and locked in every configuration, which one layer is for all pictures.
    #[test]
    fn what_a_picture_does_not_show_is_in_a_layer_that_is_off() {
        let layered = "/Resources << /Properties << /A 4 0 R /B 5 0 R /C << /Lang (en) >> >> \
                       /XObject << /D 6 0 R >> >>";
        let hidden = THEIRS.replace("/Length", "/OC << /Type /OCMD /OCGs 5 0 R >> /Length");
        let page = source(
            layered,
            &[
                "<< /Type /OCG /Name (Shown) >>",
                "<< /Type /OCG /Name (Not) >>",
                &hidden,
            ],
        );
        let shows = |object: &Object| -> Option<bool> {
            let dict = page.resolve(object);
            let kind = dict.as_dict()?.get_name(Name::TYPE)?;
            let kind = page.name_bytes(kind)?;
            let group = object.as_objref();
            match kind.as_ref() {
                b"OCG" => Some(group == Some(ObjRef::new(4, 0))),
                b"OCMD" => Some(false),
                _ => None,
            }
        };
        let (_, mut editor) = editor(&[
            THEIRS,
            "<< /Type /OCG /Name (Own) >>",
            "<< /OCGs [5 0 R] /D 7 0 R /Configs [7 0 R << /Intent [/Design /Own] /OFF 8 0 R >> 9] >>",
            "<< /Order [5 0 R] /Locked [5 0 R] >>",
            "[5 0 R]",
        ]);
        assert!(editor.update_catalog(|_| {}));
        let properties = editor.intern(b"OCProperties");
        assert!(editor.update_catalog(|catalog| {
            catalog.insert(properties, Object::Ref(ObjRef::new(6, 0)));
        }));
        let (_, form) = drawn(&mut editor, &page, &[], &shows);
        let at = |editor: &DocumentEditor, path: &[&[u8]], from: ObjRef| -> Object {
            let mut value = Object::Ref(from);
            for key in path {
                let dict = Resolve::resolve(editor, &value);
                let dict = dict.as_dict().expect("a dictionary");
                value = dict.get(editor.intern(key)).expect("an entry").clone();
            }
            value
        };
        let list = |editor: &DocumentEditor, path: &[&[u8]]| -> Vec<u32> {
            let list = Resolve::resolve(editor, &at(editor, path, r(6)));
            let list = list.as_array().unwrap_or_default();
            list.iter()
                .filter_map(Object::as_objref)
                .map(|r| r.num)
                .collect()
        };
        let layers: [&[u8]; 2] = [b"Resources", b"Properties"];
        let free = at(&editor, &[layers[0], layers[1], b"A"], form);
        assert_eq!(free, Object::Dict(parsed(&editor.doc, "<< /Type /OCMD >>")));
        let group = at(&editor, &[layers[0], layers[1], b"B"], form);
        let group = group.as_objref().expect("a group");
        assert_eq!(
            at(&editor, &[b"Resources", b"XObject", b"D", b"OC"], form),
            Object::Ref(group)
        );
        let kept = at(&editor, &[layers[0], layers[1], b"C"], form);
        assert_eq!(kept, Object::Dict(parsed(&editor.doc, "<< /Lang (en) >>")));

        assert_eq!(list(&editor, &[b"OCGs"]), [5, group.num]);
        assert_eq!(list(&editor, &[b"D", b"OFF"]), [group.num]);
        assert_eq!(list(&editor, &[b"D", b"Locked"]), [5, group.num]);
        assert_eq!(list(&editor, &[b"D", b"Order"]), [5]);
        let others = Resolve::resolve(&editor, &at(&editor, &[b"Configs"], r(6)));
        let others = others.as_array().expect("configurations").to_vec();
        assert_eq!(
            (others.len(), &others[0], &others[2]),
            (3, &Object::Ref(r(7)), &Object::Int(9))
        );
        let own = others[1].as_dict().expect("a configuration");
        assert_eq!(own.get(editor.intern(b"OFF")), Some(&Object::Ref(r(8))));
        let off = Resolve::get(&editor, r(8)).expect("a list");
        assert_eq!(off.as_array().map(<[Object]>::len), Some(2));
        let made = dictionary(&editor, group);
        let intents = made.get_array(editor.intern(b"Intent")).expect("intents");
        let intents: Vec<_> = intents
            .iter()
            .filter_map(Object::as_name)
            .filter_map(|name| editor.doc.name_bytes(name))
            .map(|name| String::from_utf8(name.to_vec()).expect("text"))
            .collect();
        assert_eq!(intents, ["Design", "Own", "View"]);

        // The next picture's is the same, unless somebody has had it shown since.
        let numbers = editor.changed_numbers();
        let (_, second) = drawn(&mut editor, &page, &[], &shows);
        let of = |editor: &DocumentEditor, form| {
            at(editor, &[b"Resources", b"Properties", b"B"], form).as_objref()
        };
        assert_eq!(of(&editor, second), Some(group));
        assert_eq!(list(&editor, &[b"OCGs"]), [5, group.num]);
        assert!(editor.changed_numbers().len() > numbers.len());
        assert!(editor.set_layer_visible(group, true));
        let (_, third) = drawn(&mut editor, &page, &[], &shows);
        let another = of(&editor, third).expect("a group");
        assert_ne!(another, group);
        assert_eq!(list(&editor, &[b"OCGs"]), [5, group.num, another.num]);
        assert_eq!(list(&editor, &[b"D", b"OFF"]), [another.num]);
    }

    /// A page that has no layers of its own is given what hides one, and a picture that
    /// cannot be made leaves nothing behind.
    #[test]
    fn a_picture_that_cannot_be_made_leaves_nothing() {
        let page = source(
            "/Resources << /Properties << /A 4 0 R >> >>",
            &["<< /Type /OCG /Name (Not) >>"],
        );
        let shows = |object: &Object| object.as_objref().map(|_| false);
        let (_, mut editor) = editor(&[THEIRS]);
        let at = pages::at_counted(&page, 0, None).expect("a page");
        let popup = add(&mut editor, "<< /Subtype /Popup /Rect [0 0 9 9] >>");
        let stamp = add(
            &mut editor,
            "<< /Subtype /Stamp /Rect [0 0 60 40] /AP << /N 4 0 R >> >>",
        );
        let numbers = editor.changed_numbers();
        let flat = Page {
            crop_box: Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 0.0,
                y1: 9.0,
            },
            ..at.clone()
        };
        let drawing = PageDrawing {
            source: &page,
            page: &at,
            annotations: &[],
            shows: &shows,
        };
        let empty = PageDrawing {
            page: &flat,
            ..drawing
        };
        assert!(!editor.set_annotation_drawing(popup, Normal, None, &drawing));
        assert!(!editor.set_annotation_drawing(stamp, Normal, None, &empty));
        assert_eq!(editor.changed_numbers(), numbers);

        assert!(editor.set_annotation_drawing(stamp, Normal, None, &drawing));
        let catalog = editor.catalog().expect("a catalog");
        let properties = catalog.get_dict(editor.intern(b"OCProperties"));
        let group = editor.drawings.layers[&OwnLayer::Hidden];
        let hides = format!(
            "<< /OCGs [{0} 0 R] /D << /OFF [{0} 0 R] /Locked [{0} 0 R] >> >>",
            group.num
        );
        assert_eq!(properties, Some(&parsed(&editor.doc, &hides)));
        assert_eq!(dictionary(&editor, group).len(), 2);
    }
}
