//! Stamps taken off a page again, or changed where they are.
//!
//! [`DocumentEditor::stamp`] adds content streams beside the page's own and
//! leaves those the objects they were, so what it added can be told from what
//! the page had for as long as the page's content is a page's: whoever has
//! joined the streams, or parted them elsewhere, since, the drawing is still
//! one `Do` of the name the stamp was registered under, alone in the
//! marked-content sequence it was given.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::ops::Range;

use super::save::refs_in;
use super::stamp::{drawn, opening, Bracket};
use super::{without, DocumentEditor};
use crate::lexer::TokenKind;
use crate::limits;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::operators::{Next, Operators};
use crate::pages::Contents;
use crate::resolve::Resolve;

/// The stream a stamp drawn over a page puts before the page's own, where
/// their content changes the state it is to run in.
pub(super) const SAVE: &[u8] = b"q\n";

impl DocumentEditor {
    /// Takes the stamp registered as `name` off page `page`, `name` being what
    /// [`DocumentEditor::stamp`] returned: every drawing of it in the page's
    /// content, with the marked-content sequence it is alone in
    /// ([`DocumentEditor::stamp_marked`]), and the resource itself.
    ///
    /// The page draws what it drew without the stamp. Where nothing but this
    /// editor's stamps has changed its content since, that is what it had: its
    /// own streams, with neither the stream that drew the stamp nor the `q`
    /// and the closers a stamp over the page may have needed around them, once
    /// no stamp is left that needs them. A stream the drawing shares with
    /// something else — another writer may have joined the page's streams into
    /// one — is written anew without it, and the old one stays what it was for
    /// any other page that draws it.
    ///
    /// Returns the objects the page names no longer, the form and the streams
    /// that are gone or written anew, for
    /// [`DocumentEditor::delete_unreached`]; or `None`, having changed
    /// nothing, for a page that does not exist, that has no form XObject by
    /// that name, or that has more content than is read
    /// ([`limits::MAX_PAGE_CONTENT`]) and may draw it there too.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, Dict, DocumentBuilder, DocumentEditor, FormXObject, StampPlacement,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"20 20 160 60 re S"));
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// let page = editor.page_ref(0).ok_or("no page")?;
    /// let own = editor.page_contents(page);
    /// # let draft = FormXObject {
    /// #     bbox: [0.0, 0.0, 200.0, 100.0],
    /// #     matrix: None,
    /// #     group: None,
    /// #     content: b"1 0 0 RG 0 0 m 200 100 l S",
    /// # };
    /// let draft = editor.add_form(&draft, Dict::new()).ok_or("not a form")?;
    /// let name = editor.stamp(0, draft, StampPlacement::Over).ok_or("no page")?;
    ///
    /// let loose = editor.unstamp(0, &name).ok_or("no such stamp")?;
    /// assert_eq!(editor.page_contents(page), own);
    /// assert!(loose.contains(&draft));
    /// // The form and the stream that drew it are of no use to anything.
    /// assert_eq!(editor.delete_unreached(&loose), 2);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn unstamp(&mut self, page: u32, name: &[u8]) -> Option<Vec<ObjRef>> {
        let _entry = self.enter("unstamp");
        let (reference, form) = self.stamped(page, name)?;
        let mut gone = vec![form];
        self.redraw(reference, name, None, &mut gone)?;
        self.rename(reference, name, None);
        Some(gone)
    }

    /// Has the stamp registered as `name` on page `page` draw `form` instead
    /// of the form it draws, in the marked-content sequence `marked` says
    /// ([`DocumentEditor::stamp_marked`]): under the same name and at the same
    /// place in the page's content, over and under what it was over and under.
    ///
    /// `form` stands in the page's default user space, as one that `stamp`
    /// draws does. Where the content before the drawing has made another space
    /// of that, which is what a change of the page's geometry since does, the
    /// page draws a copy of `form` whose `/Matrix` takes it back, and `form`
    /// itself is as it was, for the next page or for
    /// [`DocumentEditor::delete_unreached`].
    ///
    /// Returns the objects the page names no longer, as
    /// [`DocumentEditor::unstamp`] does; or `None`, having changed nothing,
    /// for a page that does not exist, draws no form XObject by that name or
    /// has more content than is read ([`limits::MAX_PAGE_CONTENT`]), for what
    /// `stamp_marked` refuses, and for a stamp that the content cuts
    /// where it is drawn, as that of a page does which has been put on larger
    /// paper since: `form` would be cut too. Such a one is taken off with
    /// `unstamp`, and `form` stamped.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, Dict, DocumentBuilder, DocumentEditor, FormXObject, StampPlacement,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// # let mut editor = DocumentEditor::new(document);
    /// let mut form = |content: &[u8]| {
    ///     let bbox = [0.0, 0.0, 200.0, 100.0];
    ///     let form = FormXObject { bbox, matrix: None, group: None, content };
    ///     editor.add_form(&form, Dict::new()).ok_or("not a form")
    /// };
    /// let [draft, last] = [form(b"0 0 m 200 100 l S")?, form(b"0 100 m 200 0 l S")?];
    /// let name = editor.stamp(0, draft, StampPlacement::Over).ok_or("no page")?;
    /// assert_eq!(editor.page_forms(0), [(name.clone(), draft)]);
    ///
    /// let loose = editor.restamp(0, &name, last, None).ok_or("no such stamp")?;
    /// assert_eq!(editor.page_forms(0), [(name, last)]);
    /// assert!(loose.contains(&draft) && !loose.contains(&last));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn restamp(
        &mut self,
        page: u32,
        name: &[u8],
        form: ObjRef,
        marked: Option<(&[u8], &Dict)>,
    ) -> Option<Vec<ObjRef>> {
        let _entry = self.enter("restamp");
        if !self.is_form(form) {
            return None;
        }
        let opening = opening(marked, self.doc.names_table())?;
        let (reference, old) = self.stamped(page, name)?;
        let standing = self.standing_of(reference, name);
        if standing.is_some_and(|standing| standing.cut) {
            return None;
        }
        let mut gone = Vec::new();
        if !self.redraw(reference, name, Some(&drawn(&opening, name)), &mut gone)? {
            return None;
        }
        let form = self.stood(form, standing);
        self.rename(reference, name, Some(form));
        if old != form {
            gone.push(old);
        }
        Some(gone)
    }

    /// Deletes those of `objects` that nothing in the document reaches any
    /// more, and with each what only it reached: the fonts and images of a
    /// form no page draws. Returns how many objects that is.
    ///
    /// A save writes every object there is unless it is asked to collect, so
    /// what an edit has cut loose stays in the file, and what it says with it,
    /// until it is deleted. This walks the whole document to know: call it
    /// once for all an edit cut loose.
    pub fn delete_unreached(&mut self, objects: &[ObjRef]) -> usize {
        let _entry = self.enter("delete_unreached");
        if objects.is_empty() {
            return 0;
        }
        let live = self.reached(&self.merged_trailer(), &BTreeMap::new());
        let mut queue = objects.to_vec();
        let mut seen = HashSet::new();
        let mut loose = Vec::new();
        while let Some(object) = queue.pop() {
            if live.contains(&object.num) || !seen.insert(object.num) {
                continue;
            }
            // 7.3.10: a reference to no object is one to null.
            let held = Resolve::get(self, object)
                .ok()
                .filter(|held| !held.is_null());
            if let Some(held) = held {
                refs_in(&held, &mut queue, 0);
                loose.push(object);
            }
        }
        for object in &loose {
            self.delete(*object);
        }
        loose.len()
    }

    /// Has every save from now on leave out the objects that nothing in the document leads
    /// to by then: what an edit let go of, and what earlier states of the document left
    /// behind before it was opened. An update has them deleted (7.5.6), and a rewrite has
    /// none of them.
    ///
    /// What a save writes is otherwise every object there is, unless it is asked to collect
    /// ([`crate::WriteOptions::garbage_collect`]). The document is read for it once, at each
    /// save, however many edits were made.
    ///
    /// Plumbing, hidden as [`DocumentEditor::record_copy`] is and for its reason: what a
    /// redaction takes out may be in one of them.
    #[doc(hidden)]
    pub fn shed_loose(&mut self) {
        let _entry = self.enter("shed_loose");
        if !self.sheds_loose {
            self.changes();
            self.sheds_loose = true;
        }
    }

    /// Deletes every object that nothing in the document leads to. None is where it has no
    /// catalog, which all of it is reached from (7.7.2).
    ///
    /// The streams that the file was written in (7.5.7, 7.5.8) are not among them: an update
    /// is appended to those, and a rewrite leaves them out by itself.
    pub(super) fn delete_loose(&mut self) {
        if self.catalog().is_none() {
            return;
        }
        let live = self.reached(&self.merged_trailer(), &BTreeMap::new());
        for num in self.object_numbers() {
            let object = ObjRef::new(num, 0);
            if live.contains(&num) {
                continue;
            }
            let is_there = Resolve::get(self, object).is_ok_and(|held| match &*held {
                Object::Null => false,
                Object::Stream(stream) => !self.is_container(&stream.dict),
                _ => true,
            });
            if is_there {
                self.delete(object);
            }
        }
    }

    /// The form XObjects page `page` can draw, each with the name its
    /// resources have it by, which for one that [`DocumentEditor::stamp`] drew
    /// is the name it returned. Empty for a page that does not exist.
    #[must_use]
    pub fn page_forms(&self, page: u32) -> Vec<(Vec<u8>, ObjRef)> {
        let named = self.page_ref(page).map(|page| self.xobjects(page));
        let named = named.unwrap_or_default();
        let forms = named.iter().filter_map(|(name, object)| {
            let form = object.as_objref().filter(|form| self.is_form(*form))?;
            Some((self.doc.name_bytes(*name)?.to_vec(), form))
        });
        forms.collect()
    }

    /// Page `page` and the form XObject its resources have as `name`.
    fn stamped(&self, page: u32, name: &[u8]) -> Option<(ObjRef, ObjRef)> {
        let reference = self.page_ref(page)?;
        let form = self.xobjects(reference).get_ref(self.intern(name))?;
        self.is_form(form).then_some((reference, form))
    }

    /// The external objects the resources of `page` name, its own or the ones
    /// it inherits.
    fn xobjects(&self, page: ObjRef) -> Dict {
        let Some(Object::Dict(page)) = self.get(page) else {
            return Dict::new();
        };
        let read = |value: &Object| value.as_dict().cloned();
        let resources = self.inherited(&page, Name::RESOURCES, read);
        let named = resources.map(|resources| {
            let named = self.resolve_key(&resources, self.intern(b"XObject"));
            named.as_dict().cloned().unwrap_or_default()
        });
        named.unwrap_or_default()
    }

    /// Has the page's resources have `form` as the XObject `name`, or none by
    /// that name, in a copy that is the page's own, as
    /// [`DocumentEditor::add_resource`] makes one.
    fn rename(&mut self, page: ObjRef, name: &[u8], form: Option<ObjRef>) {
        let Some(Object::Dict(mut dict)) = self.get(page) else {
            return;
        };
        let read = |value: &Object| value.as_dict().cloned();
        let Some(mut resources) = self.inherited(&dict, Name::RESOURCES, read) else {
            return;
        };
        let (key, name) = (self.intern(b"XObject"), self.intern(name));
        let table = self.resolve_key(&resources, key);
        let table = table.as_dict().cloned().unwrap_or_default();
        let table = match form {
            Some(form) => {
                let mut table = table;
                table.insert(name, Object::Ref(form));
                table
            }
            None => without(&table, name),
        };
        if table.is_empty() {
            resources = without(&resources, key);
        } else {
            resources.insert(key, Object::Dict(table));
        }
        // What the page would inherit is no page's own.
        let bare = without(&dict, Name::RESOURCES);
        if self.inherited(&bare, Name::RESOURCES, read).as_ref() == Some(&resources) {
            dict = bare;
        } else {
            dict.insert(Name::RESOURCES, Object::Dict(resources));
        }
        self.put(page, Object::Dict(dict));
    }

    /// Writes `with` for the first drawing of the XObject `name` in the
    /// content of `page`, or nothing for it, and nothing for any other.
    /// Returns whether there is one, and adds to `gone` the streams the page
    /// draws no longer; or `None`, having changed nothing, for a page with
    /// more content than is read.
    fn redraw(
        &mut self,
        page: ObjRef,
        name: &[u8],
        with: Option<&[u8]>,
        gone: &mut Vec<ObjRef>,
    ) -> Option<bool> {
        let content = self.joined_contents(page);
        if content.is_cut {
            return None;
        }
        let cuts = cuts(&content, name);
        if cuts.iter().all(Vec::is_empty) {
            return Some(false);
        }
        let (taken, mut with) = (with.is_none(), with);
        let mut parts = Vec::with_capacity(content.parts.len());
        for ((stream, span), cuts) in content.parts.iter().zip(&cuts) {
            let held = span.clone().and_then(|span| content.bytes.get(span));
            if cuts.is_empty() {
                parts.push(Part {
                    stream: Some(*stream),
                    content: held.map(Cow::Borrowed),
                });
                continue;
            }
            let left = cut(held.unwrap_or_default(), cuts, with.take());
            if !left.iter().all(|byte| is_space(*byte)) {
                parts.push(Part {
                    stream: None,
                    content: Some(Cow::Owned(left)),
                });
            }
        }
        if taken {
            // One round a stamp over content nothing here can follow, each of
            // which has a bracket of its own.
            for _ in 0..limits::MAX_NEST_DEPTH {
                if !unbracket(&mut parts) {
                    break;
                }
            }
        }
        // Only what the page is left with is written.
        let written = |part: Part| match part.stream {
            Some(stream) => stream,
            None => self.new_content(part.content.unwrap_or_default().into_owned()),
        };
        let parts: Vec<ObjRef> = parts.into_iter().map(written).collect();
        let kept = crate::sort::set(parts.iter().copied());
        let had = content.parts.iter().map(|(stream, _)| *stream);
        gone.extend(had.filter(|part| !kept.contains(part)));

        if let Some(Object::Dict(mut dict)) = self.get(page) {
            let mut parts = parts.into_iter().map(Object::Ref);
            match (parts.next(), parts.len()) {
                (None, _) => dict = without(&dict, Name::CONTENTS),
                (Some(only), 0) => {
                    dict.insert(Name::CONTENTS, only);
                }
                (Some(first), _) => {
                    let all = std::iter::once(first).chain(parts).collect();
                    dict.insert(Name::CONTENTS, Object::Array(all));
                }
            }
            self.put(page, Object::Dict(dict));
        }
        Some(true)
    }
}

/// One of a page's content streams: the object it is, or none where it is
/// still to be written, and what it holds, or none where that cannot be read.
struct Part<'c> {
    stream: Option<ObjRef>,
    content: Option<Cow<'c, [u8]>>,
}

impl Part<'_> {
    /// What a stamp over `parts` needs around them.
    fn bracket(parts: &[Part<'_>]) -> Bracket {
        let read = parts.iter().map(|part| part.content.as_deref());
        let read = read.collect::<Option<Vec<_>>>();
        read.map_or_else(Bracket::blind, |read| Bracket::of(&read))
    }
}

/// Takes the closers a stamp over the page put after its content, and the `q`
/// it put before, out of `parts`, where nothing follows them any more: a last
/// stream that is the closers of what is before it and nothing else. What is
/// before the `q` may have changed the state, as a `cm` that changes the
/// page's space does, but leaves nothing open. Returns whether it did.
fn unbracket(parts: &mut Vec<Part<'_>>) -> bool {
    let Some((last, before)) = parts.split_last() else {
        return false;
    };
    let Some(close) = last.content.as_deref().and_then(closers) else {
        return false;
    };
    let saved = before
        .iter()
        .position(|part| part.content.as_deref() == Some(SAVE));
    if let Some((at, (under, [_, own @ ..]))) = saved.map(|at| (at, before.split_at(at))) {
        let around = Bracket {
            open: true,
            close: close.clone(),
        };
        // All there is to close of it is the save that its changes need.
        let under = Part::bracket(under);
        let closed = under.close.len() == usize::from(under.open);
        if closed && Part::bracket(own) == around {
            parts.pop();
            parts.remove(at);
            return true;
        }
    }
    let follows = Part::bracket(before) == Bracket { open: false, close };
    if follows {
        parts.pop();
    }
    follows
}

/// The closers `content` is, where it is written as a stamp over a page leaves
/// them once it is gone, and holds nothing else.
fn closers(content: &[u8]) -> Option<Vec<&'static [u8]>> {
    let lines = content.strip_prefix(b"\n")?.strip_suffix(b"\n")?;
    lines
        .split(|byte| *byte == b'\n')
        .map(|line| {
            let closers: [&[u8]; 4] = [b"Q", b"ET", b"EMC", b"n"];
            closers.into_iter().find(|closer| *closer == line)
        })
        .collect()
}

/// Where each of the streams of a page's `content` draws the XObject `name`,
/// or some of a drawing that goes on in the next.
fn cuts(content: &Contents, name: &[u8]) -> Vec<Vec<Range<usize>>> {
    // 7.8.2: they are one stream, parted between any two tokens.
    let (drawn, all) = drawings(&content.bytes, name);
    let spans = content.parts.iter();
    let spans = spans.map(|(_, span)| span.clone().unwrap_or_default());
    if !all || drawn.is_empty() {
        // Something of it cannot be followed, and it may be nothing of the
        // stream the drawing is in.
        let part = |span: Range<usize>| content.bytes.get(span).unwrap_or_default();
        return spans.map(|span| drawings(part(span), name).0).collect();
    }
    let within = |span: Range<usize>| {
        let of = |at: usize| at.min(span.end).saturating_sub(span.start);
        // They stand in order, and none in another.
        let first = drawn.partition_point(|drawn| drawn.end <= span.start);
        let drawn = drawn.get(first..).unwrap_or_default().iter();
        let drawn = drawn.take_while(|drawn| drawn.start < span.end);
        drawn
            .map(|drawn| of(drawn.start)..of(drawn.end))
            .filter(|cut| !cut.is_empty())
            .collect()
    };
    spans.map(within).collect()
}

/// Where `content` draws the XObject `name`, each with the marked-content
/// sequence it is all of, and whether the content could be read to its end.
fn drawings(content: &[u8], name: &[u8]) -> (Vec<Range<usize>>, bool) {
    let mut operators = Operators::new(content);
    let mut found: Vec<Range<usize>> = Vec::new();
    // The start of the sequence the operator before opened, and of the one the
    // drawing before is the first thing in.
    let (mut opened, mut around) = (None, None);
    loop {
        let operator = match operators.next() {
            Next::Operator(operator) => operator,
            Next::End => return (found, true),
            Next::Lost => return (found, false),
        };
        if let (b"EMC", Some(start), Some(last)) = (operator.name, around, found.last_mut()) {
            *last = start..operator.span.end;
        }
        around = None;
        let operand = operators.operands().last().map(|operand| &operand.kind);
        if operator.name == b"Do" && matches!(operand, Some(TokenKind::Name(of)) if of == name) {
            around = opened;
            found.push(operator.span.clone());
        }
        opened = matches!(operator.name, b"BMC" | b"BDC").then_some(operator.span.start);
    }
}

/// `content` without `cuts`, and `with` for the first of them. A line that
/// was nothing but a cut is no line of what is left.
fn cut(content: &[u8], cuts: &[Range<usize>], with: Option<&[u8]>) -> Vec<u8> {
    let mut out = Vec::with_capacity(content.len() + with.map_or(0, <[u8]>::len));
    let (mut from, mut with) = (0, with);
    for cut in cuts {
        out.extend_from_slice(content.get(from..cut.start).unwrap_or_default());
        from = cut.end;
        if let Some(with) = with.take() {
            out.extend_from_slice(with);
        } else if out.last().is_none_or(|byte| *byte == b'\n') && content.get(from) == Some(&b'\n')
        {
            from += 1;
        }
    }
    out.extend_from_slice(content.get(from..).unwrap_or_default());
    out
}

/// White space (7.2.2 Table 1).
fn is_space(byte: u8) -> bool {
    matches!(byte, 0 | b'\t' | b'\n' | 0x0c | b'\r' | b' ')
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::doc::CosDocument;
    use crate::edit::{PageLayout, StampPlacement};
    use crate::pages::Rect;
    use crate::write::{StreamData, Written};

    /// An editor over one page whose content is `parts`, a stream each: the
    /// objects from 10 on. Objects 5 and 6 are forms, and the page inherits
    /// its resources, which name the first of them `/Fm`.
    fn editor(parts: &[&str]) -> DocumentEditor {
        editor_of(parts, "")
    }

    /// The same, the page having `own` too.
    fn editor_of(parts: &[&str], own: &str) -> DocumentEditor {
        let streams: String = (10..)
            .zip(parts)
            .map(|(number, part)| {
                let length = part.len();
                format!(
                    "{number} 0 obj\n<< /Length {length} >>\nstream\n{part}\nendstream\nendobj\n"
                )
            })
            .collect();
        let named: Vec<String> = (10..)
            .zip(parts)
            .map(|(number, _)| format!("{number} 0 R"))
            .collect();
        let contents = match named.as_slice() {
            [] => String::new(),
            [one] => format!("/Contents {one}"),
            all => format!("/Contents [{}]", all.join(" ")),
        };
        let form = |number: u32| {
            format!(
                "{number} 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 9 9] /Length 1 >>\n\
                 stream\nn\nendstream\nendobj\n"
            )
        };
        let bytes = format!(
            "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R]\n\
             /Resources << /XObject << /Fm 5 0 R >> >> >>\nendobj\n\
             3 0 obj\n<< /Type /Page /Parent 2 0 R {own} /MediaBox [0 0 9 9] {contents} >>\nendobj\n\
             {}{}{streams}trailer\n<< /Size 40 /Root 1 0 R >>\n%%EOF\n",
            form(5),
            form(6),
        );
        let bytes = bytes.into_bytes();
        DocumentEditor::new(Arc::new(CosDocument::open(bytes).expect("it opens")))
    }

    fn page(editor: &DocumentEditor) -> Dict {
        match editor.get(ObjRef::new(3, 0)) {
            Some(Object::Dict(page)) => page,
            other => panic!("{other:?}"),
        }
    }

    /// The page's content as its streams have it, one after another.
    fn content(editor: &DocumentEditor) -> Vec<String> {
        let parts = editor.page_contents(ObjRef::new(3, 0));
        let read = parts.iter().map(|part| editor.stream_bytes(*part));
        read.map(|part| String::from_utf8(part.expect("read")).expect("text"))
            .collect()
    }

    const FORM: ObjRef = ObjRef { num: 5, gen: 0 };
    const OTHER: ObjRef = ObjRef { num: 6, gen: 0 };

    /// Whatever the page's content does to its state or leaves open, the page
    /// is what it was once the stamps on it are gone, in whichever order they
    /// go: the streams it had, and the resources, its own or the ones it
    /// inherits.
    #[test]
    fn a_stamp_taken_off_leaves_the_page_as_it_was() {
        let contents: [&[&str]; 8] = [
            &[],
            &["0 0 5 5 re f"],
            &["0 0 5 5 re f", "q 1 0 0 rg 0 0 1 1 re f Q"],
            &["2 0 0 2 0 0 cm 0 0 5 5 re f"],
            &["q 0 0 5 5 re f", "BT (x) Tj"],
            &["2 0 0 2 0 0 cm q /P BMC", "0 0 5 5 re f"],
            // More closed than opened, which nothing can follow.
            &["Q 0 0 5 5 re f"],
            // A page bracketed by its own writer.
            &["q\n", "2 0 0 2 0 0 cm", "Q\n"],
        ];
        let own = [
            "",
            "/Resources << >>",
            "/Resources << /Font << >> /XObject << /Fm 6 0 R >> >>",
        ];
        let (over, under) = (StampPlacement::Over, StampPlacement::Under);
        let of = contents.iter().zip(own.iter().cycle());
        for (parts, own) in of.chain([(&contents[1], &own[0]), (&contents[3], &own[1])]) {
            for placed in [
                [over, over, under],
                [under, over, over],
                [under, under, over],
            ] {
                for order in [[0, 1, 2], [2, 1, 0], [1, 0, 2], [1, 2, 0]] {
                    let mut editor = editor_of(parts, own);
                    let had = page(&editor);
                    let names = placed.map(|place| editor.stamp(0, FORM, place));
                    for at in order {
                        let name = names[at].as_deref().expect("a form and a page");
                        let gone = editor.unstamp(0, name).expect("it is there");
                        assert!(gone.contains(&FORM));
                        assert!(editor.unstamp(0, name).is_none(), "once");
                    }
                    let what = format!("{own} {parts:?}, {placed:?}, {order:?}");
                    assert_eq!(page(&editor), had, "{what}");
                }
            }
        }
    }

    /// What a stamp that is still there needs stays.
    #[test]
    fn the_bracket_stays_for_the_stamps_that_need_it() {
        let mut editor = editor(&["2 0 0 2 0 0 cm"]);
        let mut stamp = || editor.stamp(0, FORM, StampPlacement::Over).expect("a form");
        let (first, second) = (stamp(), stamp());
        assert!(editor.unstamp(0, &first).is_some());
        assert_eq!(
            content(&editor),
            ["q\n", "2 0 0 2 0 0 cm", "\nQ\n", "\n/Stamp1 Do\n"]
        );
        assert!(editor.unstamp(0, &second).is_some());
        assert_eq!(content(&editor), ["2 0 0 2 0 0 cm"]);
    }

    /// Another writer may join a page's streams, or part them anywhere
    /// between two tokens (7.8.2), and put things around them: the drawing is
    /// found, with the sequence it is all of, and the rest stands.
    #[test]
    fn a_drawing_is_found_in_whatever_streams_it_is() {
        let cases: [(&[&str], &[&str]); 9] = [
            // One stream of it all, or a sequence parted between streams.
            (
                &["0 0 5 5 re f\n/Artifact <</Type /Pagination>> BDC\n/Fm Do\nEMC\nq Q"],
                &["0 0 5 5 re f\nq Q"],
            ),
            (
                &["1 w /Artifact <</Type", "/Pagination>> BDC", "/Fm Do EMC f"],
                &["1 w ", " f"],
            ),
            (&["/Artifact BMC /Fm", "Do", "EMC"], &[]),
            // In a sequence with something else, it is not all of it.
            (
                &["/Artifact BMC /Fm Do 0 0 1 1 re f EMC"],
                &["/Artifact BMC  0 0 1 1 re f EMC"],
            ),
            (
                &["/OC /L BDC /Artifact BMC /Fm Do EMC EMC"],
                &["/OC /L BDC  EMC"],
            ),
            (&["q 1 0 0 1 0 0 cm /Fm Do Q"], &["q 1 0 0 1 0 0 cm  Q"]),
            // Every drawing of it, and none that only looks like one.
            (&["/Fm Do", "f /Fm Do f"], &["f  f"]),
            (
                &["(/Fm Do) Tj /Fm2 Do BI /W 1 ID /Fm Do EI /F#6d Do"],
                &["(/Fm Do) Tj /Fm2 Do BI /W 1 ID /Fm Do EI "],
            ),
            // The stream before it cannot be followed.
            (&["ID (", "/Artifact BMC\n/Fm Do\nEMC\n"], &["ID ("]),
        ];
        for (parts, left) in cases {
            let mut editor = editor(parts);
            let gone = editor.unstamp(0, b"Fm").expect("a form of the page's");
            assert_eq!(content(&editor), left, "{parts:?}");
            // What is gone is what the page no longer names, and the streams
            // it had are not written over.
            let kept = editor.page_contents(ObjRef::new(3, 0));
            for (number, _) in (10..).zip(parts) {
                let part = ObjRef::new(number, 0);
                assert_ne!(gone.contains(&part), kept.contains(&part), "{parts:?}");
                assert!(!editor.overlay.contains_key(&number), "{parts:?}");
            }
        }
    }

    /// A stamp drawn anew is where it was, under the name it had.
    #[test]
    fn a_stamp_is_changed_where_it_is() {
        let mut editor = editor(&["2 0 0 2 0 0 cm"]);
        let mut stamp = |form| {
            let place = StampPlacement::Over;
            let tag = Some((&b"Artifact"[..], Dict::new()));
            let marked = tag.as_ref().map(|(tag, list)| (*tag, list));
            editor.stamp_marked(0, form, place, marked).expect("a form")
        };
        let (first, second) = (stamp(FORM), stamp(FORM));
        let mut list = Dict::new();
        list.insert(editor.intern(b"Type"), Object::Name(editor.intern(b"Page")));
        // Worked out, so to a millionth, as in a dictionary of the file.
        list.insert(editor.intern(b"Third"), Object::Real(1.0 / 3.0));
        let marked = Some((&b"Artifact"[..], &list));
        let gone = editor
            .restamp(0, &first, OTHER, marked)
            .expect("it is there");
        assert!(gone.contains(&FORM));
        assert_eq!(
            content(&editor),
            [
                "q\n",
                "2 0 0 2 0 0 cm",
                "\nQ\n/Artifact <</Type /Page/Third 0.333333>> BDC\n/Stamp0 Do\nEMC\n",
                "\n/Artifact BMC\n/Stamp1 Do\nEMC\n",
            ]
        );
        let forms = |editor: &DocumentEditor, name: &[u8]| editor.stamped(0, name).map(|at| at.1);
        assert_eq!(forms(&editor, &first), Some(OTHER));
        assert_eq!(forms(&editor, &second), Some(FORM));

        // What is refused changes nothing: no form, a list no content stream
        // can hold, a form the page does not draw.
        list.insert(editor.intern(b"X"), Object::Ref(FORM));
        let had = (page(&editor), content(&editor));
        assert!(editor.restamp(0, &first, ObjRef::new(1, 0), None).is_none());
        let refers = Some((&b"Artifact"[..], &list));
        assert!(editor.restamp(0, &first, FORM, refers).is_none());
        assert!(editor.restamp(0, b"Fm", OTHER, None).is_none());
        assert!(editor.restamp(1, &first, OTHER, None).is_none());
        assert_eq!((page(&editor), content(&editor)), had);
    }

    /// Where the space of the page has been changed since, a stamp drawn anew
    /// stands in the one there is by now, and one taken off leaves the page
    /// what it would be if it had never been there.
    #[test]
    fn a_stamp_is_changed_in_the_space_the_page_has_by_then() {
        let mut editor = editor(&["2 0 0 2 0 0 cm"]);
        let over = StampPlacement::Over;
        let name = editor.stamp(0, FORM, over).expect("a form");
        assert!(editor.change_spaces(&[(0, [1.0, 0.0, 0.0, 1.0, -3.0, -4.0])]));
        let drawn = |editor: &DocumentEditor| editor.stamped(0, &name).expect("a form").1;
        assert!(editor.restamp(0, &name, OTHER, None).is_some());
        let copy = drawn(&editor);
        assert_ne!(copy, OTHER);
        let Some(Object::Dict(dict)) = editor.get(copy) else {
            panic!("a form");
        };
        let matrix = dict.get_array(editor.intern(b"Matrix"));
        let matrix: Vec<f64> = matrix
            .expect("a matrix")
            .iter()
            .filter_map(Object::as_number)
            .collect();
        assert_eq!(matrix, [1.0, 0.0, 0.0, 1.0, 3.0, 4.0]);
        // Asked for again, it is the copy there is.
        assert!(editor.restamp(0, &name, OTHER, None).is_some());
        assert_eq!(drawn(&editor), copy);
        // One put there since is in no other space.
        let since = editor.stamp(0, FORM, over).expect("a form");
        assert!(editor.restamp(0, &since, OTHER, None).is_some());
        assert_eq!(editor.stamped(0, &since).expect("a form").1, OTHER);

        assert!(editor.unstamp(0, &since).is_some());
        assert!(editor.unstamp(0, &name).is_some());
        assert_eq!(content(&editor), ["1 0 0 1 -3 -4 cm\n", "2 0 0 2 0 0 cm"]);
    }

    /// Where what a page draws has been cut since, a stamp cannot be drawn
    /// anew where it is, and is taken off like any other.
    #[test]
    fn a_stamp_that_is_cut_is_not_drawn_anew_where_it_is() {
        let mut editor = editor(&["2 0 0 2 0 0 cm"]);
        let placements = [StampPlacement::Over, StampPlacement::Under];
        let names = placements.map(|place| editor.stamp(0, FORM, place).expect("a form"));
        let layout = PageLayout {
            page: 0,
            matrix: [1.0, 0.0, 0.0, 1.0, 3.0, 4.0],
            boxes: Vec::new(),
            cut: Some(Rect {
                x0: 3.0,
                y0: 4.0,
                x1: 13.0,
                y1: 24.0,
            }),
        };
        assert!(editor.lay_out_pages(&[layout]));
        let cut = "3 4 10 20 re W n\n1 0 0 1 3 4 cm\n";
        assert_eq!(content(&editor)[0], cut);
        for name in &names {
            assert!(editor.restamp(0, name, OTHER, None).is_none());
            assert_eq!(editor.stamped(0, name).expect("it is there").1, FORM);
        }
        // One put there since is not.
        let since = editor.stamp(0, FORM, StampPlacement::Over).expect("a form");
        assert!(editor.restamp(0, &since, OTHER, None).is_some());
        for name in [&since, &names[0], &names[1]] {
            assert!(editor.unstamp(0, name).is_some());
        }
        assert_eq!(content(&editor), [cut, "2 0 0 2 0 0 cm"]);
    }

    /// A stream that would hold nothing but what is taken out next is never
    /// written: with what was cut loose deleted, nothing is left of a stamp.
    #[test]
    fn a_stamp_taken_off_leaves_no_stream_behind() {
        let (over, under) = (StampPlacement::Over, StampPlacement::Under);
        for parts in ["0 0 5 5 re f", "2 0 0 2 0 0 cm f", "BT (x) Tj", "Q f"] {
            for placed in [&[over][..], &[under], &[over, over], &[under, over]] {
                let mut editor = editor(&[parts]);
                let stamp = |place: &StampPlacement| editor.stamp(0, FORM, *place);
                let names: Vec<_> = placed.iter().map(stamp).collect();
                let mut gone = Vec::new();
                for name in names {
                    let name = name.expect("a form and a page");
                    gone.extend(editor.unstamp(0, &name).expect("it is there"));
                }
                editor.delete_unreached(&gone);
                let streams = editor.overlay.iter().filter_map(|(number, written)| {
                    matches!(written, Written::Stream(_)).then_some(number)
                });
                let left: Vec<u32> = streams.collect();
                assert!(left.is_empty(), "{parts}, {placed:?}: {left:?}");
            }
        }
    }

    /// What only the objects given reached goes with them, and nothing the
    /// document still reaches.
    #[test]
    fn what_nothing_reaches_is_deleted() {
        let mut editor = editor(&["f"]);
        let mut put = |object| {
            let at = editor.allocate();
            editor.put(at, object);
            at
        };
        let shared = put(Object::Int(1));
        let own = put(Object::Array(vec![Object::Ref(shared), Object::Ref(FORM)]));
        let absent = ObjRef::new(39, 0);
        let mut resources = Dict::new();
        let held = Object::Array(vec![Object::Ref(own), Object::Ref(absent)]);
        resources.insert(editor.intern(b"Font"), held);
        let form = editor.allocate();
        let (dict, data) = (resources.clone(), b"n".to_vec());
        editor.put_stream(form, StreamData { dict, data });
        editor.update_catalog(|catalog| {
            catalog.insert(Name::INFO, Object::Ref(shared));
        });

        assert_eq!(editor.delete_unreached(&[]), 0);
        assert_eq!(editor.delete_unreached(&[shared, FORM, absent]), 0);
        assert_eq!(editor.delete_unreached(&[form]), 2, "it, and the array");
        assert!(matches!(editor.get(shared), Some(Object::Int(1))));
        assert!(!editor.overlay.contains_key(&own.num));
        assert!(!matches!(
            editor.overlay.get(&form.num),
            Some(Written::Stream(_))
        ));
        assert_eq!(editor.delete_unreached(&[form]), 0, "once");
    }

    /// A save writes every object there is, and none that nothing leads to once it is asked
    /// to: neither what an edit let go of, nor what the document came with and has nowhere;
    /// and both are there yet for whoever goes on editing.
    #[test]
    fn a_save_leaves_out_what_nothing_leads_to_where_that_is_asked() {
        use crate::write::{WriteMode, WriteOptions};
        use crate::written_support::rewritten;
        let there = |editor: &DocumentEditor| {
            let is_there = |num: &u32| {
                let held = editor.get(ObjRef::new(*num, 0));
                held.is_some_and(|held| !held.is_null())
            };
            let numbers = editor.object_numbers().into_iter();
            numbers.filter(is_there).collect::<Vec<u32>>()
        };
        let numbers = |editor: &DocumentEditor, options: &WriteOptions| {
            let bytes = editor.save(options);
            let document = rewritten("what nothing leads to", editor.doc.bytes(), &bytes);
            there(&DocumentEditor::new(Arc::new(document)))
        };
        let rewrite = WriteOptions::default();
        let update = WriteOptions {
            mode: WriteMode::Incremental,
            ..rewrite.clone()
        };
        let mut editor = editor(&["f"]);
        let bare = without(&page(&editor), Name::CONTENTS);
        editor.put(ObjRef::new(3, 0), Object::Dict(bare));
        let made = editor.allocate();
        editor.put(made, Object::Int(1));
        let all = vec![1, 2, 3, 5, 6, 10, made.num];
        let saved = editor.checkpoint();
        assert_eq!(numbers(&editor, &rewrite), all);

        editor.shed_loose();
        for options in [&rewrite, &update] {
            let left = numbers(&editor, options);
            assert_eq!(left, [1, 2, 3, 5], "{:?}", options.mode);
        }
        assert_eq!(there(&editor), all);
        editor.restore(&saved);
        let restored = numbers(&editor, &rewrite);
        assert_eq!(restored, all, "a rollback has it asked no more");

        // Where nothing says what the document has, all of it stays.
        let bytes = b"%PDF-1.7\n4 0 obj\n(x)\nendobj\ntrailer\n<< /Size 5 >>\n%%EOF\n".to_vec();
        if let Ok(document) = CosDocument::open(bytes) {
            let mut editor = DocumentEditor::new(Arc::new(document));
            editor.delete_loose();
            assert_eq!(there(&editor), [4]);
        }
    }
}
