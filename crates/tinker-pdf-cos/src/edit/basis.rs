//! What the look an annotation has is a look of, and the looks that are out of date.
//!
//! An annotation is changed by [`DocumentEditor::update_annotation`], which sees to its
//! look there and then, or by any other write of its dictionary or of an object that
//! refers to. The editor holds every change it makes, so nothing has to be told of one:
//! a look is out of date where what its annotation asks for ([`asked`]) is not what that
//! asked for when the look was drawn, was given, or was found to be right. For an
//! annotation of the file that none of this has happened to, it is what the file says.

use std::collections::HashMap;
use std::sync::Arc;

use super::journal::{JournalError, Reader, Stored, Writer};
use super::looks::{stand_alike, Look};
use super::overlay::AsOpened;
use super::shared::{Part, Shared, SharedSet, Weigh};
use super::DocumentEditor;
use crate::appearance::{asked, is_described, is_own, normal_form, turned, Asked, Turned};
use crate::doc::CosDocument;
use crate::object::{Dict, ObjRef, Object};
use crate::pages::Rect;
use crate::resolve::Resolve;

/// What a look is a look of: an annotation as it was.
#[derive(Clone, Debug)]
pub(super) struct Basis {
    annotation: Dict,
    /// Whether that is as the file has it, and not as this editor did.
    opened: bool,
    /// The look, its normal appearance.
    form: Option<ObjRef>,
    /// How it stood.
    pub(super) turned: Option<Turned>,
    /// What it asked for of a look this engine draws, and of somebody else's.
    own: Asked,
    theirs: Asked,
}

impl Basis {
    fn of(doc: &dyn Resolve, annotation: &Dict, opened: bool) -> Self {
        let turned = turned(doc, annotation);
        Self {
            annotation: annotation.clone(),
            opened,
            form: normal_form(doc, annotation),
            own: asked(doc, annotation, turned.as_ref(), true),
            theirs: asked(doc, annotation, turned.as_ref(), false),
            turned,
        }
    }

    /// Whether this engine draws the same for an annotation that `asks` for that and
    /// stands as `turned` says.
    pub(super) fn is_drawn_as(&self, asks: &Asked, turned: Option<&Turned>) -> bool {
        self.own == *asks && stand_alike(self.turned.as_ref(), turned)
    }

    /// Whether somebody else's picture of it is one of an annotation that `asks` for that,
    /// however it stands.
    pub(super) fn shows(&self, asks: &Asked) -> bool {
        self.theirs == *asks
    }

    /// Whether `form`, which is this look, is what this engine draws for it. One with an
    /// object of its own that has changed since cannot be drawn as it was, and so is not.
    pub(super) fn is_own(&self, editor: &DocumentEditor, form: ObjRef) -> bool {
        if self.opened {
            return is_own(&AsOpened(editor), &self.annotation, form);
        }
        let asks = asked(editor, &self.annotation, self.turned.as_ref(), true);
        asks == self.own && is_own(editor, &self.annotation, form)
    }
}

/// The looks this editor drew, was given or has found to be right, by their annotation.
#[derive(Clone, Debug, Default)]
pub(super) struct Bases {
    of: Shared<Arc<Basis>>,
    /// The annotations that each form is the look of.
    forms: Shared<SharedSet>,
}

impl Stored for Asked {
    /// One that is not whole is like no other, whatever its digest is.
    fn write(&self, out: &mut Writer<'_>) -> Result<(), JournalError> {
        let digest = self.digest();
        out.flag(digest.is_some());
        out.bytes(&digest.unwrap_or_default());
        Ok(())
    }

    fn read(from: &mut Reader<'_>) -> Result<Self, JournalError> {
        let is_whole = from.flag()?;
        let digest = from.array()?;
        Ok(Asked::of_digest(is_whole.then_some(digest)))
    }
}

impl Stored for Turned {
    fn write(&self, out: &mut Writer<'_>) -> Result<(), JournalError> {
        let Turned { rect, cos, sin } = self;
        for real in [rect.x0, rect.y0, rect.x1, rect.y1, *cos, *sin] {
            out.real(real);
        }
        Ok(())
    }

    fn read(from: &mut Reader<'_>) -> Result<Self, JournalError> {
        Ok(Turned {
            rect: Rect {
                x0: from.real()?,
                y0: from.real()?,
                x1: from.real()?,
                y1: from.real()?,
            },
            cos: from.real()?,
            sin: from.real()?,
        })
    }
}

impl Stored for Basis {
    fn write(&self, out: &mut Writer<'_>) -> Result<(), JournalError> {
        let Basis {
            annotation,
            opened,
            form,
            turned,
            own,
            theirs,
        } = self;
        annotation.write(out)?;
        out.flag(*opened);
        form.write(out)?;
        turned.write(out)?;
        own.write(out)?;
        theirs.write(out)
    }

    fn read(from: &mut Reader<'_>) -> Result<Self, JournalError> {
        Ok(Basis {
            annotation: Dict::read(from)?,
            opened: from.flag()?,
            form: Stored::read(from)?,
            turned: Stored::read(from)?,
            own: Asked::read(from)?,
            theirs: Asked::read(from)?,
        })
    }
}

impl Bases {
    /// Writes to a journal's file what these have that `was` has not.
    pub(super) fn write_after(&self, was: &Self, out: &mut Writer<'_>) -> Result<(), JournalError> {
        // Which annotations a form is the look of is told by each of them.
        out.changes(&was.of, &self.of)
    }

    /// Makes these what [`Bases::write_after`] was called on.
    pub(super) fn read_after(&mut self, from: &mut Reader<'_>) -> Result<(), JournalError> {
        from.each_change(|_, annotation, basis: Option<Arc<Basis>>| {
            let annotation = ObjRef::new(annotation, 0);
            match basis {
                Some(basis) => self.set_shared(annotation, basis),
                None if self.of.contains_key(&annotation.num) => self.forget(annotation),
                None => return Err(JournalError::Damaged),
            }
            Ok(())
        })
    }
}

impl Weigh for Basis {
    fn weight(&self) -> usize {
        self.annotation.weight()
    }
}

impl Part for Bases {
    fn is_same(&self, other: &Self) -> bool {
        self.of.is_same(&other.of) && self.forms.is_same(&other.forms)
    }

    fn beyond(&self, other: Option<&Self>) -> usize {
        self.of.beyond(other.map(|other| &other.of))
            + self.forms.beyond(other.map(|other| &other.forms))
    }
}

impl Bases {
    pub(super) fn set(&mut self, annotation: ObjRef, basis: Basis) {
        self.set_shared(annotation, Arc::new(basis));
    }

    fn set_shared(&mut self, annotation: ObjRef, basis: Arc<Basis>) {
        self.forget(annotation);
        if let Some(form) = basis.form {
            let mut shown = self.forms.remove(&form.num).unwrap_or_default();
            shown.insert(annotation.num);
            self.forms.insert(form.num, shown);
        }
        self.of.insert(annotation.num, basis);
    }

    pub(super) fn forget(&mut self, annotation: ObjRef) {
        let gone = self.of.remove(&annotation.num);
        let Some(form) = gone.and_then(|basis| basis.form) else {
            return;
        };
        if let Some(mut shown) = self.forms.remove(&form.num) {
            shown.remove(&annotation.num);
            if !shown.is_empty() {
                self.forms.insert(form.num, shown);
            }
        }
    }

    /// Takes note that the object `num` has just been written: a look that it was is now
    /// what its writer means it to be a look of.
    pub(super) fn wrote(&mut self, num: u32) {
        for annotation in self.forms.remove(&num).iter().flat_map(SharedSet::iter) {
            self.of.remove(&annotation);
        }
    }
}

/// The annotations a page of the file holds in place, which have no number to be known
/// by.
struct Held {
    /// The page's `/Annots`.
    list: Vec<Object>,
    /// Those with each look, and those with none.
    by_look: HashMap<Option<ObjRef>, Alike>,
}

/// The annotations with one look, by where each is in the list.
struct Alike {
    first: usize,
    /// By what each asks for.
    by_asked: HashMap<[u8; 32], usize>,
}

impl Held {
    fn of(doc: &CosDocument, page: ObjRef) -> Self {
        let list = annotations_of(doc, page);
        let mut by_look = HashMap::new();
        for (index, annotation) in list.iter().enumerate() {
            let Object::Dict(annotation) = annotation else {
                continue;
            };
            let alike = by_look.entry(normal_form(doc, annotation));
            let alike = alike.or_insert_with(|| Alike {
                first: index,
                by_asked: HashMap::new(),
            });
            let turned = turned(doc, annotation);
            if let Some(asks) = asked(doc, annotation, turned.as_ref(), true).digest() {
                alike.by_asked.entry(asks).or_insert(index);
            }
        }
        Self { list, by_look }
    }

    fn at(&self, index: usize) -> Option<&Dict> {
        match self.list.get(index) {
            Some(Object::Dict(annotation)) => Some(annotation),
            _ => None,
        }
    }
}

/// The `/Annots` of the page `page` of the file.
fn annotations_of(doc: &CosDocument, page: ObjRef) -> Vec<Object> {
    let page = doc.get(page).ok();
    let Some(page) = page.as_deref().and_then(Object::as_dict) else {
        return Vec::new();
    };
    let list = doc.resolve_key(page, doc.intern(b"Annots"));
    list.as_array().map(<[Object]>::to_vec).unwrap_or_default()
}

impl DocumentEditor {
    /// What the look of the annotation `r`, which is `now`, is a look of. One that
    /// neither this editor nor the file knows is of the annotation as it is: whoever
    /// wrote the one wrote the other. `None` for an annotation without a look that was
    /// not so in the file.
    pub(super) fn basis(&self, r: ObjRef, now: &Dict) -> Option<Basis> {
        let form = normal_form(self, now);
        let known = self.drawings.bases.of.get(&r.num);
        if let Some(basis) = known.filter(|basis| basis.form == form) {
            return Some(Basis::clone(basis));
        }
        let opened = self.doc.get(r).ok();
        let opened = opened
            .as_deref()
            .and_then(Object::as_dict)
            .filter(|opened| normal_form(&*self.doc, opened) == form);
        match opened.filter(|_| self.is_as_opened(form)) {
            Some(opened) => Some(Basis::of(&*self.doc, opened, true)),
            None => form.map(|_| Basis::of(self, now, false)),
        }
    }

    /// Whether the look `form` is the file's, or there is none.
    fn is_as_opened(&self, form: Option<ObjRef>) -> bool {
        form.is_none_or(|form| !self.has_changed(form))
    }

    /// [`DocumentEditor::basis`] of an annotation that the page `page` holds in place, at
    /// `index` of its `/Annots`.
    pub(super) fn basis_in_place(&self, page: ObjRef, index: usize, now: &Dict) -> Option<Basis> {
        // One nobody has touched is where it was.
        let opened = annotations_of(&self.doc, page);
        let opened = opened
            .get(index)
            .filter(|_| self.is_as_opened(normal_form(self, now)));
        match opened {
            Some(Object::Dict(opened)) if opened == now => {
                Some(Basis::of(&*self.doc, opened, true))
            }
            _ => self.basis_among(&Held::of(&self.doc, page), index, now),
        }
    }

    /// [`DocumentEditor::basis_in_place`] where the file's page holds what is `held`:
    /// that which asks for the same with the same look, whatever its place in the list is
    /// now, and for one that has changed that which had the same look, the one that was
    /// where it is before any other.
    fn basis_among(&self, held: &Held, index: usize, now: &Dict) -> Option<Basis> {
        let (doc, form) = (&*self.doc, normal_form(self, now));
        let alike = held.by_look.get(&form);
        let Some(alike) = alike.filter(|_| self.is_as_opened(form)) else {
            return form.map(|_| Basis::of(self, now, false));
        };
        let asks = asked(self, now, self.turned(now).as_ref(), true).digest();
        let same = asks.and_then(|asks| alike.by_asked.get(&asks)).copied();
        let was = match (same, form) {
            (Some(same), _) => same,
            (None, None) => return None,
            (None, form) => {
                let there = held.at(index).map(|there| normal_form(doc, there));
                if there == Some(form) {
                    index
                } else {
                    alike.first
                }
            }
        };
        Some(Basis::of(doc, held.at(was)?, true))
    }

    /// Takes note that the look `r` has is a look of it as it is now.
    pub(super) fn note_basis(&mut self, r: ObjRef) {
        if let Some((r, now)) = self.dictionary_at(r) {
            let basis = Basis::of(self, &now, false);
            self.drawings.bases.set(r, basis);
        }
    }

    /// Draws again the look of each annotation of page `page` that is out of date, and of
    /// no other, and returns those annotations in the order of the page's `/Annots`.
    ///
    /// A look is out of date where its annotation asks for another than when it was
    /// drawn: where that, or an object it refers to, has been written since by
    /// [`DocumentEditor::put`], or by anything else but
    /// [`DocumentEditor::update_annotation`], which draws it there and then. What becomes
    /// of it is what that does with it: this engine's own drawing, or a picture that is no
    /// longer true, is drawn anew, standing turned as it did, and is taken out where
    /// nothing is then drawn; a picture that is still true stands, and so does an `/AP`
    /// that was written with the change. An annotation that has none is given one where it
    /// is new or is to show something else than it did, and one the file has without is
    /// otherwise left so: [`DocumentEditor::redraw_annotation`] gives it one.
    ///
    /// Nothing is out of date after it until something is changed. An annotation the page
    /// holds in place is made an object of its own as it is drawn. One whose dictionary has
    /// more in it than is read of one is taken for changed where it has been written at
    /// all.
    ///
    /// Only this editor has what is drawn. The file it was opened from is as it was, and
    /// what [`DocumentEditor::save`] writes has it.
    ///
    /// `None` for a page there is not.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{annot, CosDocument, DocumentBuilder, DocumentEditor, Object, Rect};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let red = annot::Color { r: 0.8, g: 0.0, b: 0.0 };
    /// # for x0 in [20.0, 80.0] {
    /// #     let rect = Rect { x0, y0: 30.0, x1: x0 + 40.0, y1: 70.0 };
    /// #     let square = annot::square(editor.document(), rect, red, 2.0);
    /// #     editor.add_annotation(0, square).ok_or("no page")?;
    /// # }
    /// // The line of the second is made thicker, and nothing but its dictionary says so yet.
    /// editor.set_entry("/Root/Pages/Kids/0/Annots/1/BS/W", Object::Int(5))?;
    /// let drawn = editor.refresh_annotations(0).ok_or("no page")?;
    /// assert_eq!(drawn, [editor.annotation_object(0, 1).ok_or("no annotation")?]);
    /// assert_eq!(editor.refresh_annotations(0), Some(vec![]), "nothing is out of date");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn refresh_annotations(&mut self, page: u32) -> Option<Vec<ObjRef>> {
        let _entry = self.enter("refresh_annotations");
        let (reference, mut dict) = self.page_dict(page)?;
        let mut drawn = Vec::new();
        if self.overlay.is_empty() && self.deleted.is_empty() {
            return Some(drawn);
        }
        let mut list = self.annotations_of(&dict);
        let (mut held, mut moved) = (None, false);
        for (index, entry) in list.iter_mut().enumerate() {
            match entry {
                Object::Ref(r) => drawn.extend(self.refresh(*r)),
                Object::Dict(now) => {
                    let held = held.get_or_insert_with(|| Held::of(&self.doc, reference));
                    let basis = self.basis_among(held, index, now);
                    if let Some((annotation, look)) = self.look_anew(None, now, basis.as_ref()) {
                        let r = self.allocate();
                        self.wear(r, now, annotation, look, true);
                        *entry = Object::Ref(r);
                        moved = true;
                        drawn.push(r);
                    }
                }
                _ => {}
            }
        }
        if moved {
            dict.insert(self.intern(b"Annots"), Object::Array(list));
            self.put(reference, Object::Dict(dict));
        }
        Some(drawn)
    }

    /// Draws the look of `r` where it is out of date, and returns the object it is, where
    /// it did.
    pub(super) fn refresh(&mut self, r: ObjRef) -> Option<ObjRef> {
        let (r, now) = self.dictionary_at(r)?;
        let basis = self.basis(r, &now);
        if let Some((annotation, look)) = self.look_anew(Some(r), &now, basis.as_ref()) {
            self.wear(r, &now, annotation, look, true);
            return Some(r);
        }
        if basis.is_none_or(|basis| !basis.opened) {
            self.note_basis(r);
        }
        None
    }

    /// The annotation `now`, which is the object `r` where it is one, as it is to be with
    /// the look that takes the place of the one it has, a look of `basis`; `None` where
    /// that is not out of date, or there is none and nothing to be drawn.
    pub(super) fn look_anew(
        &self,
        r: Option<ObjRef>,
        now: &Dict,
        basis: Option<&Basis>,
    ) -> Option<(Dict, Look)> {
        let turned = self.turned(now);
        let asks = asked(self, now, turned.as_ref(), true);
        let written = || r.is_some_and(|r| self.overlay.contains_key(&r.num));
        if basis.is_some_and(|basis| basis.is_drawn_as(&asks, turned.as_ref()))
            || asks.digest().is_none() && !written()
        {
            return None;
        }
        let mut annotation = now.clone();
        let look = self.look_after(r, now, basis, &mut annotation, turned)?;
        let another = !matches!(look, Look::Stands);
        let bare = look.is_none() && !now.contains_key(self.intern(b"AP"));
        (another && !bare).then_some((annotation, look))
    }

    /// Draws the look of the annotation `r` as this engine draws it, whether or not the
    /// one it has is out of date, in the place of every appearance it has: for one the
    /// file has without any, and for one whose picture is not to be somebody else's any
    /// longer. It stands turned as it did.
    ///
    /// Only this editor has what is drawn, as [`DocumentEditor::refresh_annotations`]
    /// says.
    ///
    /// Returns false, changing nothing, for an `r` that is no annotation, and for one that
    /// nothing is drawn of: a widget, a link, a pop-up, one that
    /// [`crate::appearance::UNDETERMINED_SUBTYPES`] names, and one whose entries are
    /// malformed or leave nothing to be seen.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     annot, CosDocument, DocumentBuilder, DocumentEditor, Rect, WriteOptions,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let rect = Rect { x0: 20.0, y0: 30.0, x1: 60.0, y1: 70.0 };
    /// # let red = annot::Color { r: 0.8, g: 0.0, b: 0.0 };
    /// # let square = annot::square(editor.document(), rect, red, 2.0);
    /// # editor.add_annotation(0, square).ok_or("no page")?;
    /// # editor.remove_entry("/Root/Pages/Kids/0/Annots/0/AP")?;
    /// # let file = editor.save(&WriteOptions::default());
    /// // A file has an annotation without a look, which each reader draws as it will.
    /// let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(file)?));
    /// let square = editor.annotation_object(0, 0).ok_or("no annotation")?;
    /// assert!(editor.object_at("/Root/Pages/Kids/0/Annots/0/AP").is_err());
    /// assert!(editor.redraw_annotation(square));
    /// assert!(editor.object_at("/Root/Pages/Kids/0/Annots/0/AP/N").is_ok());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn redraw_annotation(&mut self, r: ObjRef) -> bool {
        let _entry = self.enter("redraw_annotation");
        let Some((r, now)) = self.dictionary_at(r) else {
            return false;
        };
        let Some(look) = self.own_look(&now) else {
            return false;
        };
        self.wear(r, &now, now.clone(), look, true);
        true
    }

    /// The look this engine draws for the annotation `now`, standing as it does; `None`
    /// where nothing is drawn of it.
    pub(super) fn own_look(&self, now: &Dict) -> Option<Look> {
        let look = is_described(self, now)
            .then(|| self.drawn(now, self.turned(now), normal_form(self, now), Vec::new()));
        look.flatten().filter(|look| !look.is_none())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::super::looks::tests::{
        add, change, content, dictionary, editor, normal, quarter, stand, SQUARE, THEIRS,
    };
    use super::*;
    use crate::appearance::tests::parsed;
    use crate::appearance::{Art, OneLine};
    use crate::write::WriteOptions;
    use crate::written_support::authored;

    fn r(num: u32) -> ObjRef {
        ObjRef::new(num, 0)
    }

    /// Writes `r` with `entries` over what it has, as whoever knows of no look does.
    fn put(editor: &mut DocumentEditor, r: ObjRef, entries: &str) {
        let mut dict = dictionary(editor, r);
        let entries = parsed(&editor.doc, &format!("<< {entries} >>"));
        for (key, value) in entries.iter() {
            dict.insert(*key, value.clone());
        }
        editor.put_stated(r, Object::Dict(dict));
    }

    /// An editor of the file `editor` saves.
    fn opened(what: &str, editor: &DocumentEditor) -> DocumentEditor {
        let saved = authored(what, editor.save(&WriteOptions::default()));
        DocumentEditor::new(Arc::new(saved))
    }

    fn drawn(editor: &DocumentEditor, r: ObjRef) -> String {
        content(editor, normal(editor, r).expect("it is drawn"))
    }

    /// Whoever writes an annotation, or what it refers to, need not say so: its look is
    /// drawn again, once, and nobody else's is; in the editor that drew it, and in one of
    /// the file that was saved with it.
    #[test]
    fn a_look_is_drawn_again_where_it_is_out_of_date_and_nowhere_else() {
        let (_, mut editor) = editor(&[THEIRS, "<< /W 2 >>"]);
        let styled = add(
            &mut editor,
            "<< /Type /Annot /Subtype /Circle /Rect [10 10 110 60] /C [1 0 0] /BS 5 0 R >>",
        );
        let plain = add(&mut editor, SQUARE);
        let ours = add(&mut editor, SQUARE);
        let theirs = add(
            &mut editor,
            "<< /Type /Annot /Subtype /Stamp /Rect [10 10 110 60] /AP << /N 4 0 R >> >>",
        );
        let link = add(
            &mut editor,
            "<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] /Dest [3 0 R /Fit] >>",
        );
        for (saved, width, colour) in [(false, 7, "0 0 1"), (true, 5, "0 1 0")] {
            if saved {
                editor = opened("annotations with looks", &editor);
            }
            assert_eq!(editor.refresh_annotations(0), Some(Vec::new()));
            let was = [ours, theirs].map(|r| normal(&editor, r));

            let style = parsed(&editor.doc, &format!("<< /W {width} >>"));
            editor.put(r(5), Object::Dict(style));
            put(&mut editor, plain, &format!("/C [{colour}]"));
            for r in [ours, theirs, link] {
                put(&mut editor, r, "/Rect [30 30 130 80] /Contents (A)");
            }
            assert_eq!(
                editor.refresh_annotations(0),
                Some(vec![styled, plain]),
                "{width}"
            );
            assert!(drawn(&editor, styled).contains(&format!("\n{width} w\n")));
            assert!(drawn(&editor, plain).contains(&format!("{colour} RG")));
            assert_eq!([ours, theirs].map(|r| normal(&editor, r)), was);

            let numbers = editor.changed_numbers();
            assert_eq!(editor.refresh_annotations(0), Some(Vec::new()), "{width}");
            assert_eq!(editor.changed_numbers(), numbers, "{width}");
        }
        assert_eq!(editor.refresh_annotations(1), None);
    }

    /// A look that the file has is known for this engine's by whoever draws rich text for
    /// the editor, as the one of an annotation that has none is.
    #[test]
    fn a_look_of_rich_text_is_known_in_the_file_that_has_it() {
        let (_, mut editor) = editor(&[]);
        editor.set_rich_texts(Arc::new(OneLine));
        let text = "<< /Type /Annot /Subtype /FreeText /Rect [10 10 110 60] /RC (Rich) \
                    /DA (/Helv 9 Tf 0 g) /Contents (Plain) >>";
        let r = add(&mut editor, text);
        assert!(drawn(&editor, r).contains("(Rich|"));
        let mut editor = opened("a rich text", &editor);
        let is_own = |editor: &DocumentEditor| {
            let basis = editor.basis(r, &dictionary(editor, r)).expect("a look");
            basis.is_own(editor, normal(editor, r).expect("it is drawn"))
        };
        assert!(!is_own(&editor));
        editor.set_rich_texts(Arc::new(OneLine));
        assert!(is_own(&editor));
    }

    /// An annotation the file has bare stays so until it is to show something else than it
    /// did; one that is new is given a look; and one of which nothing is drawn is not one
    /// that was.
    #[test]
    fn a_bare_annotation_is_drawn_once_it_is_changed() {
        let (_, mut editor) = editor(&[
            "<< /Subtype /Square /Rect [10 10 110 60] /C 7 0 R >>",
            "<< /Subtype /Circle /Rect [10 10 110 60] /C 7 0 R >>",
            "<< /Subtype /Link /Rect [0 0 9 9] >>",
            "[1 0 0]",
        ]);
        put(&mut editor, r(3), "/Annots [4 0 R 5 0 R 6 0 R]");
        assert_eq!(editor.refresh_annotations(0), Some(Vec::new()));
        for num in [4, 5] {
            put(&mut editor, r(num), "/T (A) /Rect [20 20 120 70]");
        }
        put(&mut editor, r(6), "/C [0 0 1]");
        assert_eq!(editor.refresh_annotations(0), Some(Vec::new()));

        put(&mut editor, r(5), "/C [0 0 1]");
        let new = editor.allocate();
        let square = parsed(&editor.doc, SQUARE);
        editor.put(new, Object::Dict(square));
        let list = format!("/Annots [{} 0 R 4 0 R 5 0 R 6 0 R]", new.num);
        put(&mut editor, r(3), &list);
        assert_eq!(editor.refresh_annotations(0), Some(vec![new, r(5)]));
        assert!(drawn(&editor, r(5)).contains("0 0 1 RG"));
        assert_eq!(normal(&editor, r(4)), None);

        // The colour it refers to is the one it has.
        let green = [0.0, 1.0, 0.0].map(Object::Real).to_vec();
        editor.put(r(7), Object::Array(green));
        assert_eq!(editor.refresh_annotations(0), Some(vec![r(4)]));
        assert!(drawn(&editor, r(4)).contains("0 1 0 RG"));

        // Nothing is drawn of one without a colour, which is a change of one that had a
        // look and none of one that has not.
        for drawn in [vec![r(5)], Vec::new()] {
            put(&mut editor, r(5), "/C null /IC null");
            assert_eq!(editor.refresh_annotations(0), Some(drawn));
            assert_eq!(normal(&editor, r(5)), None);
        }
    }

    /// Whoever writes an appearance with a change has seen to it: it is of the annotation
    /// as it is then, and stands until that is another.
    #[test]
    fn a_look_written_with_a_change_is_of_what_was_changed() {
        let (_, mut editor) = editor(&[THEIRS]);
        let square = add(&mut editor, SQUARE);
        put(&mut editor, square, "/C [0 0 1] /AP << /N 4 0 R >>");
        assert_eq!(editor.refresh_annotations(0), Some(Vec::new()));
        assert_eq!(normal(&editor, square), Some(r(4)));
        put(&mut editor, square, "/T (A)");
        assert_eq!(editor.refresh_annotations(0), Some(Vec::new()));
        put(&mut editor, square, "/C [0 1 0]");
        assert_eq!(editor.refresh_annotations(0), Some(vec![square]));
        assert!(drawn(&editor, square).contains("0 1 0 RG"));

        // Nor is a look that is written over by somebody one of what it was.
        let form = normal(&editor, square).expect("it is drawn");
        put(&mut editor, square, "/C [1 0 1]");
        let theirs = crate::write::StreamData {
            dict: parsed(&editor.doc, "<< /Subtype /Form /BBox [0 0 100 50] >>"),
            data: b"1 0 1 RG 0 0 100 50 re S".to_vec(),
        };
        editor.put_stream(form, theirs);
        assert_eq!(editor.refresh_annotations(0), Some(Vec::new()));
        assert_eq!(normal(&editor, square), Some(form));
    }

    /// A picture stands for as long as it is one of its annotation, and one for the
    /// pointer stands beside this engine's own; what is drawn stands as the annotation did.
    #[test]
    fn a_picture_stands_or_is_drawn_over() {
        let (_, mut editor) = editor(&[THEIRS, THEIRS]);
        let has = |editor: &DocumentEditor, annotation: ObjRef| -> Vec<(String, Option<ObjRef>)> {
            let dict = dictionary(editor, annotation);
            let appearances = dict.get_dict(editor.intern(b"AP")).expect("an appearance");
            let name = |key| editor.doc.name_bytes(key).expect("a name").to_vec();
            let each = appearances.iter().map(|(key, value)| {
                let key = String::from_utf8(name(*key)).expect("text");
                (key, value.as_objref())
            });
            each.collect()
        };
        let down = ("D".to_owned(), Some(r(5)));

        // This engine's own square, and somebody's picture of it held down.
        let square = add(&mut editor, SQUARE);
        let own = normal(&editor, square).expect("it is drawn");
        let own = ("N".to_owned(), Some(own));
        put(
            &mut editor,
            square,
            &format!("/AP << /N {} 0 R /D 5 0 R >>", own.1.expect("a form").num),
        );
        assert_eq!(editor.refresh_annotations(0), Some(Vec::new()));
        put(&mut editor, square, "/T (A)");
        assert_eq!(editor.refresh_annotations(0), Some(Vec::new()));
        put(&mut editor, square, "/C [0 0 1]");
        assert_eq!(editor.refresh_annotations(0), Some(vec![square]));
        assert_eq!(has(&editor, square), [own], "of a red square");

        // A stamp's look is this engine's; what colour it is says nothing of a picture.
        let stamp = add(
            &mut editor,
            "<< /Type /Annot /Subtype /Stamp /Rect [10 10 110 60] /Name /Final >>",
        );
        let own = ("N".to_owned(), normal(&editor, stamp));
        let both = format!("/AP << /N {} 0 R /D 5 0 R >>", own.1.expect("a form").num);
        put(&mut editor, stamp, &both);
        assert_eq!(editor.refresh_annotations(0), Some(Vec::new()));
        put(&mut editor, stamp, "/C [0 0 1]");
        assert_eq!(editor.refresh_annotations(0), Some(vec![stamp]));
        assert_eq!(has(&editor, stamp), [own.clone(), down], "of any colour");
        put(&mut editor, stamp, "/Name /Draft");
        assert_eq!(editor.refresh_annotations(0), Some(vec![stamp]));
        assert_eq!(has(&editor, stamp), [own]);

        // Somebody's stamp is one of any colour and of one name, and stands as it did.
        let stamp = add(
            &mut editor,
            "<< /Type /Annot /Subtype /Stamp /Rect [10 10 110 60] /AP << /N 4 0 R >> >>",
        );
        let turn = quarter([10.0, 10.0, 110.0, 60.0]);
        assert!(stand(&mut editor, stamp, "", Some(turn)));
        let framed = drawn(&editor, stamp);
        put(&mut editor, stamp, "/C [0 0 1]");
        assert_eq!(editor.refresh_annotations(0), Some(Vec::new()));
        assert_eq!(drawn(&editor, stamp), framed);
        put(&mut editor, stamp, "/Name /Draft");
        assert_eq!(editor.refresh_annotations(0), Some(vec![stamp]));
        let now = dictionary(&editor, stamp);
        assert_eq!(editor.turned(&now), Some(turn));
        assert!(drawn(&editor, stamp).starts_with("0 0 1 RG\n"));
    }

    /// How an annotation stands is no part of what a picture shows, and how large it is
    /// before it is turned is. A `/Rect` that puts what stood turned out of square stands
    /// it upright: this engine's look is drawn so, and a picture is out of its frame.
    #[test]
    fn a_look_stands_turned_or_upright() {
        let (_, mut editor) = editor(&[THEIRS]);
        let ours = add(&mut editor, SQUARE);
        let theirs = SQUARE.replace(" >>", " /AP << /N 4 0 R >> >>");
        let theirs = add(&mut editor, &theirs);
        let stamp = add(
            &mut editor,
            "<< /Type /Annot /Subtype /Stamp /Rect [10 10 110 60] /AP << /N 4 0 R >> >>",
        );
        let all = [ours, theirs, stamp];
        let eighth = |rect: [f64; 4]| Turned {
            cos: 0.5f64.sqrt(),
            sin: 0.5f64.sqrt(),
            ..quarter(rect)
        };
        let how = |editor: &DocumentEditor, r| editor.turned(&dictionary(editor, r));
        let turn = eighth([10.0, 10.0, 110.0, 60.0]);
        for r in all {
            assert!(stand(&mut editor, r, "", Some(turn)));
        }
        let framed = |editor: &DocumentEditor, r| {
            let form = normal(editor, r).expect("a look");
            Art::framed(editor, form).map(|art| art.form())
        };
        assert_eq!(
            all.map(|r| framed(&editor, r)),
            [None, Some(r(4)), Some(r(4))]
        );
        assert_eq!(editor.refresh_annotations(0), Some(Vec::new()));

        // Twice as large, by somebody who knows of no turn.
        let large = eighth([-40.0, -15.0, 160.0, 85.0]);
        let Rect { x0, y0, x1, y1 } = large.around();
        for r in all {
            put(&mut editor, r, &format!("/Rect [{x0} {y0} {x1} {y1}]"));
        }
        assert_eq!(editor.refresh_annotations(0), Some(vec![ours, theirs]));
        for r in all {
            let now = how(&editor, r).expect("it stands turned");
            assert!(now.is_drawn_as(&large) && (now.rect.width() - 200.0).abs() < 1e-6);
        }
        assert!(drawn(&editor, ours).contains("-39.5 -14.5 199 99 re"));
        assert_eq!(all.map(|r| framed(&editor, r)), [None, None, Some(r(4))]);

        // As large as each is before it is turned.
        for r in all {
            put(&mut editor, r, "/Rect [10 10 210 110]");
            assert_eq!(how(&editor, r), None);
        }
        assert_eq!(editor.refresh_annotations(0), Some(all.to_vec()));
        for r in [ours, theirs] {
            assert!(drawn(&editor, r).contains("10.5 10.5 199 99 re"));
        }
        assert_eq!(normal(&editor, stamp), Some(r(4)));
        assert_eq!(all.map(|r| how(&editor, r)), [None; 3]);
        assert_eq!(editor.refresh_annotations(0), Some(Vec::new()));
    }

    /// The annotations a page of the file has in place are known by where they are and by
    /// what they are: one is found again wherever it has gone in the list, and only what
    /// has changed is drawn, and made an object as it is.
    #[test]
    fn annotations_in_place_are_told_apart() {
        let (_, mut editor) = editor(&[THEIRS]);
        let square = |colour: &str, entries: &str| {
            format!(
                "<< /Type /Annot /Subtype /Square /Rect [10 10 110 60] /C [{colour}] {entries} >>"
            )
        };
        let theirs = "/AP << /N 4 0 R >>";
        let (red, blue) = (square("1 0 0", theirs), square("0 0 1", theirs));
        let bare = square("0 0 1", "");
        let page = |annotations: &[&str]| format!("/Annots [{}]", annotations.join(" "));
        put(&mut editor, r(3), &page(&[&red, &blue, &bare]));
        let file = opened("annotations in place", &editor);
        let listed = |editor: &DocumentEditor| {
            let page = dictionary(editor, r(3));
            editor.annotations_of(&page)
        };

        // One before them all, which is new, and each of them where the next was.
        let mut editor = DocumentEditor::new(Arc::clone(&file.doc));
        assert_eq!(editor.refresh_annotations(0), Some(Vec::new()));
        let green = square("0 1 0", "");
        put(&mut editor, r(3), &page(&[&green, &red, &blue, &bare]));
        let before = listed(&editor);
        let new = editor.refresh_annotations(0).expect("there is a page");
        assert_eq!(new.len(), 1);
        assert!(drawn(&editor, new[0]).contains("0 1 0 RG"));
        let after = listed(&editor);
        assert_eq!(after[0], Object::Ref(new[0]));
        assert_eq!(after[1..], before[1..]);
        assert_eq!(editor.refresh_annotations(0), Some(Vec::new()));

        // One of them changed: a picture of a red square is none of a green one, and what
        // was bare is given the look it is to have.
        for (index, now) in [(0, square("0 1 0", theirs)), (2, square("0 1 0", ""))] {
            let mut editor = DocumentEditor::new(Arc::clone(&file.doc));
            let mut list = [red.as_str(), &blue, &bare];
            list[index] = &now;
            put(&mut editor, r(3), &page(&list));
            let changed = editor.refresh_annotations(0).expect("there is a page");
            assert_eq!(changed.len(), 1, "{index}");
            assert_eq!(listed(&editor)[index], Object::Ref(changed[0]));
            assert!(drawn(&editor, changed[0]).contains("0 1 0 RG"), "{index}");
            assert_eq!(editor.refresh_annotations(0), Some(Vec::new()), "{index}");
        }

        // Made an object, it is the one it was, and is known by its number from then on.
        let mut editor = DocumentEditor::new(Arc::clone(&file.doc));
        let made = [0, 2].map(|index| editor.annotation_object(0, index).expect("it is there"));
        assert_eq!(editor.refresh_annotations(0), Some(Vec::new()));
        for r in made {
            put(&mut editor, r, "/C [0 1 0]");
        }
        assert_eq!(editor.refresh_annotations(0), Some(made.to_vec()));
    }

    /// What a look is a look of is undone with the look.
    #[test]
    fn a_rollback_leaves_what_was_out_of_date_so() {
        let (_, mut editor) = editor(&[]);
        let square = add(&mut editor, SQUARE);
        put(&mut editor, square, "/C [0 0 1]");
        let undone: Result<(), ()> = editor.transaction(|editor| {
            assert_eq!(editor.refresh_annotations(0), Some(vec![square]));
            Err(())
        });
        assert_eq!(undone, Err(()));
        assert!(drawn(&editor, square).contains("1 0 0 RG"));
        assert_eq!(editor.refresh_annotations(0), Some(vec![square]));
        assert!(drawn(&editor, square).contains("0 0 1 RG"));
    }

    /// One that has more in it than is read of one is taken for changed where it has been
    /// written, and is left where nobody has.
    #[test]
    fn one_that_is_not_read_whole_is_changed_where_it_is_written() {
        let stroke = format!("[{}]", "1 ".repeat(1 << 10));
        let (_, mut editor) = editor(&[
            &stroke,
            "<< /Type /Annot /Subtype /Ink /Rect [0 0 9 9] /C [1 0 0] /AP << /N 6 0 R >> >>",
            THEIRS,
        ]);
        let mut ink = dictionary(&editor, r(5));
        let strokes = vec![Object::Ref(r(4)); (1 << 10) + 1];
        ink.insert(editor.intern(b"InkList"), Object::Array(strokes));
        editor.put(r(5), Object::Dict(ink));
        put(&mut editor, r(3), "/Annots [5 0 R]");
        let file = opened("an endless stroke", &editor);
        let mut editor = DocumentEditor::new(Arc::clone(&file.doc));
        put(&mut editor, r(3), "/Rotate 0");
        assert_eq!(editor.refresh_annotations(0), Some(Vec::new()));
        put(&mut editor, r(5), "/T (A)");
        assert_eq!(editor.refresh_annotations(0), Some(vec![r(5)]));
        assert_ne!(normal(&editor, r(5)), Some(r(6)));
    }

    /// An annotation is drawn anew because it is asked for: one that is bare, one whose
    /// picture is somebody else's, and one that stands turned, which it goes on doing.
    #[test]
    fn an_annotation_is_redrawn_when_that_is_asked_for() {
        let (_, mut editor) = editor(&[
            THEIRS,
            "<< /Type /Annot /Subtype /Square /Rect [10 10 110 60] /C [1 0 0] >>",
        ]);
        put(&mut editor, r(3), "/Annots [5 0 R]");
        assert!(editor.redraw_annotation(r(5)));
        assert!(drawn(&editor, r(5)).contains("1 0 0 RG"));
        assert_eq!(editor.refresh_annotations(0), Some(Vec::new()));

        let stamp = add(
            &mut editor,
            "<< /Type /Annot /Subtype /Stamp /Rect [10 10 110 60] /Name /Final \
             /AP << /N << /On 4 0 R >> /D 4 0 R >> /AS /On >>",
        );
        let turn = quarter([10.0, 10.0, 110.0, 60.0]);
        assert!(stand(&mut editor, stamp, "", Some(turn)));
        assert!(editor.redraw_annotation(stamp));
        let now = dictionary(&editor, stamp);
        let appearances = now.get_dict(editor.intern(b"AP")).expect("an appearance");
        assert_eq!(appearances.len(), 1);
        assert!(!now.contains_key(editor.intern(b"AS")));
        assert_eq!(editor.turned(&now), Some(turn));
        assert!(change(&mut editor, stamp, "/C [0 0 1]"));
        assert!(drawn(&editor, stamp).starts_with("0 0 1 RG\n"));

        let numbers = editor.changed_numbers();
        for bare in [
            "<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] /Dest [3 0 R /Fit] >>",
            "<< /Type /Annot /Subtype /Square /Rect [0 0 9 9] /BS << /W 0 >> >>",
            "<< /Type /Annot /Subtype /Widget /Rect [0 0 9 9] /AP << /N 4 0 R >> >>",
        ] {
            let bare = add(&mut editor, bare);
            let was = dictionary(&editor, bare);
            assert!(!editor.redraw_annotation(bare));
            assert_eq!(dictionary(&editor, bare), was);
        }
        assert_eq!(editor.changed_numbers().len(), numbers.len() + 3);
        assert!(!editor.redraw_annotation(r(4)));
        assert!(!editor.redraw_annotation(r(99)));
    }
}
