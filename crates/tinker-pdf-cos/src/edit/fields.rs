//! The fields of a document's form (12.7.2, 12.7.3.1) as their widgets leave its pages.
//!
//! The form lists its fields in a tree whose leaves are widgets, or fields that are their
//! one widget themselves. A field without a widget on a page is one nobody can fill in, so
//! it goes with the last that was on one, and so does whatever above it is then left with
//! nothing.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use super::structure::Words;
use super::{without, DocumentEditor};
use crate::appearance::subtype_of;
use crate::form::{acro_form_in, classify, FieldKind};
use crate::kids::Walked;
use crate::limits;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::{array_at, Resolve};

/// The tree of a form's fields.
#[derive(Default)]
pub(super) struct Fields {
    nodes: Vec<Node>,
    /// Where each object is among `nodes`.
    at: HashMap<u32, usize>,
    /// What each object is of: the nodes, and what a widget that is not among them says
    /// it is of.
    said: HashMap<u32, Said>,
    /// What some of them are called.
    words: Words,
}

/// What a field says of itself, and where it does not the nearest above it that does
/// (12.7.3.1).
#[derive(Clone, Copy, Default)]
struct Said {
    kind: Option<Name>,
    flags: Option<i64>,
    /// Whether its value is a state, of a button's, that is not `Off`.
    is_on: Option<bool>,
    /// The field that says what those who use it call it.
    called: Option<ObjRef>,
}

impl Said {
    fn or(self, above: Said) -> Said {
        Said {
            kind: self.kind.or(above.kind),
            flags: self.flags.or(above.flags),
            is_on: self.is_on.or(above.is_on),
            called: self.called.or(above.called),
        }
    }
}

/// A field, or a widget of one.
struct Node {
    r: ObjRef,
    is_widget: bool,
    /// Whether it is a field, by its name (12.7.3.2), and not a widget of the one above it
    /// alone.
    is_named: bool,
    /// How many nodes it lists, or more where not all of them were looked at.
    kids: usize,
    /// The nodes that list it, each as often as it does.
    parents: Vec<usize>,
}

impl Fields {
    /// The field that lists `r` under it, the first where several do.
    pub(super) fn above(&self, r: ObjRef) -> Option<ObjRef> {
        let node = self.nodes.get(*self.at.get(&r.num)?)?;
        let above = self.nodes.get(*node.parents.first()?)?;
        Some(above.r)
    }

    /// Whether the object `num` has others under it: it is a field for them too, whatever
    /// else it is.
    pub(super) fn has_more(&self, num: u32) -> bool {
        let node = self.at.get(&num).and_then(|at| self.nodes.get(*at));
        node.is_some_and(|node| node.kids > 0)
    }

    /// Which of the nodes are no more once those that `leave` are no widgets: they
    /// themselves, where they have nothing under them, and whatever is left with nothing.
    fn gone(&self, leave: &HashSet<u32>) -> HashSet<usize> {
        let leaves = |node: &Node| leave.contains(&node.r.num);
        let mut left: Vec<usize> = self.nodes.iter().map(|node| node.kids).collect();
        let nodes = self.nodes.iter().enumerate();
        let bare = nodes.filter(|(_, node)| node.kids == 0 && leaves(node));
        let mut going: Vec<usize> = bare.map(|(at, _)| at).collect();
        let mut gone = HashSet::new();
        while let Some(at) = going.pop() {
            let Some(node) = self.nodes.get(at).filter(|_| gone.insert(at)) else {
                continue;
            };
            for above in &node.parents {
                let (Some(left), Some(node)) = (left.get_mut(*above), self.nodes.get(*above))
                else {
                    continue;
                };
                *left = left.saturating_sub(1);
                if *left == 0 && (!node.is_widget || leaves(node)) {
                    going.push(*above);
                }
            }
        }
        gone
    }

    /// The other widgets of the fields that those that `leave` are widgets of.
    fn beside(&self, leave: &HashSet<u32>) -> HashSet<u32> {
        let nodes = self.nodes.iter();
        let widgets = nodes.filter(|node| node.is_widget && !node.is_named);
        let (gone, left): (Vec<&Node>, Vec<&Node>) =
            widgets.partition(|node| leave.contains(&node.r.num));
        let fields = gone.iter().flat_map(|node| &node.parents);
        let fields: HashSet<usize> = fields.copied().collect();
        let beside = left
            .into_iter()
            .filter(|node| node.parents.iter().any(|field| fields.contains(field)));
        beside.map(|node| node.r.num).collect()
    }
}

impl DocumentEditor {
    /// The fields of the document's form, read once however many ways lead to one.
    pub(super) fn fields_of_the_form(&self) -> Fields {
        let mut fields = Fields::default();
        let Some(form) = acro_form_in(self) else {
            return fields;
        };
        let list = Resolve::resolve_key(self, &form, self.intern(b"Fields"));
        let listed = |list: &Object| -> Vec<ObjRef> {
            let list = list.as_array().unwrap_or_default();
            list.iter().filter_map(Object::as_objref).collect()
        };
        let mut walked = Walked::of(self.document());
        let mut next: VecDeque<(ObjRef, Option<usize>, Said)> = VecDeque::new();
        let first = listed(&list).into_iter();
        next.extend(first.map(|field| (field, None, Said::default())));
        while let Some((r, above, said)) = next.pop_front() {
            let Some((r, dict)) = self.dictionary_at(r) else {
                continue;
            };
            if let Some(above) = above.and_then(|above| fields.nodes.get_mut(above)) {
                above.kids = above.kids.saturating_add(1);
            }
            let new = fields.nodes.len();
            let at = *fields.at.entry(r.num).or_insert(new);
            if at == new {
                let said = self.said_by(Some(r), &dict).or(said);
                fields.said.insert(r.num, said);
                let mut held = None;
                let kids = array_at(self, &dict, Name::KIDS, &mut held);
                let (list, kids) = kids.unwrap_or_default();
                let whole = walked.follow(list.unwrap_or(r), kids.len());
                if whole {
                    let kids = kids.iter().filter_map(Object::as_objref);
                    next.extend(kids.map(|kid| (kid, Some(at), said)));
                }
                fields.nodes.push(Node {
                    r,
                    is_widget: subtype_of(self, &dict).as_deref() == Some(b"Widget"),
                    is_named: dict.contains_key(self.intern(b"T")),
                    // One whose kids are too many to be looked at is never without any.
                    kids: if whole { 0 } else { usize::MAX },
                    parents: Vec::new(),
                });
            }
            if let Some(node) = fields.nodes.get_mut(at) {
                node.parents.extend(above);
            }
        }
        fields
    }

    /// Whether the widget `annotation`, which is `own` where it is an object, is one of a
    /// signature field: as the form's fields have it, or as the nearest `/FT` up its
    /// `/Parent`s says (12.7.3.1).
    pub(super) fn is_of_a_signature(
        &self,
        fields: &mut Fields,
        own: Option<ObjRef>,
        annotation: &Dict,
    ) -> bool {
        let said = self.said_of(fields, own, annotation);
        let signature = self.intern(b"Sig");
        said.iter().any(|said| said.kind == Some(signature))
    }

    /// What the field of the widget `annotation` says, which is `own` where it is an
    /// object: by the fields up its `/Parent`s, which `fields` then knows of all on the
    /// way, and as the form's fields have it.
    fn said_of(&self, fields: &mut Fields, own: Option<ObjRef>, annotation: &Dict) -> [Said; 2] {
        let listed = own.and_then(|own| fields.said.get(&own.num)).copied();
        let mut way = Vec::new();
        let mut said = Said::default();
        let mut above = annotation.get_ref(Name::PARENT);
        for _ in 0..limits::MAX_NEST_DEPTH {
            let Some(field) = above else {
                break;
            };
            // Asked first: a field is read once, however many widgets say they are its.
            if let Some(known) = fields.said.get(&field.num) {
                said = *known;
                break;
            }
            let Some((r, dict)) = self.dictionary_at(field) else {
                break;
            };
            way.push((field.num, self.said_by(Some(r), &dict)));
            above = dict.get_ref(Name::PARENT);
        }
        for (num, own) in way.into_iter().rev() {
            said = own.or(said);
            fields.said.insert(num, said);
        }
        let said = self.said_by(own, annotation).or(said);
        [said, listed.unwrap_or_default()]
    }

    /// What `dict`, which is `own` where it is an object, says itself of a field.
    fn said_by(&self, own: Option<ObjRef>, dict: &Dict) -> Said {
        let value = |key: &[u8]| Resolve::resolve_key(self, dict, self.intern(key));
        let state = value(b"V").as_name();
        Said {
            kind: value(b"FT").as_name(),
            flags: value(b"Ff").as_int(),
            is_on: state.map(|state| state != self.intern(b"Off")),
            called: own.filter(|_| value(b"TU").as_string().is_some()),
        }
    }

    /// The attributes that say what the content in the place of the widget `annotation` was
    /// (14.8.5.6), which is `own`, in a document of `version`: which sort of field it was
    /// of, whether that was ticked, and what those who used it called it.
    pub(super) fn print_field(
        &mut self,
        fields: &mut Fields,
        (own, annotation): (ObjRef, &Dict),
        version: (u8, u8),
    ) -> Dict {
        let [said, listed] = self.said_of(fields, Some(own), annotation);
        let said = said.or(listed);
        let flags = said.flags.unwrap_or(0);
        let kind = said.kind.map(|kind| classify(self, kind, flags));
        let is_new = version >= (2, 0);
        let role: Option<&[u8]> = match kind.unwrap_or(FieldKind::Unknown) {
            FieldKind::PushButton => Some(b"pb"),
            FieldKind::Radio => Some(b"rb"),
            FieldKind::Checkbox => Some(b"cb"),
            FieldKind::ListBox if is_new => Some(b"lb"),
            FieldKind::Text | FieldKind::ComboBox | FieldKind::ListBox | FieldKind::Signature => {
                Some(b"tv")
            }
            FieldKind::Unknown => None,
        };
        let name = |name: &[u8]| Object::Name(self.intern(name));
        let mut attributes = Dict::from_iter([(self.intern(b"O"), name(b"PrintField"))]);
        if let Some(role) = role {
            attributes.insert(self.intern(b"Role"), name(role));
        }
        if matches!(kind, Some(FieldKind::Radio | FieldKind::Checkbox)) {
            let state = Resolve::resolve_key(self, annotation, self.intern(b"AS")).as_name();
            let state = state.map(|state| state != self.intern(b"Off"));
            let is_on = state.or(said.is_on).unwrap_or(false);
            let key: &[u8] = if is_new { b"Checked" } else { b"checked" };
            let value: &[u8] = if is_on { b"on" } else { b"off" };
            attributes.insert(self.intern(key), name(value));
        }
        let called = self.intern(b"TU");
        let words = match said.called {
            // Said by the widget itself, whose alone it is.
            Some(field) if field == own => annotation.get(called).cloned(),
            Some(field) => self.words_of(field, called, &mut fields.words),
            None => None,
        };
        if let Some(words) = words {
            attributes.insert(self.intern(b"Desc"), words);
        }
        attributes
    }

    /// Takes the widgets that `leave`, which are on no page any more, out of the form
    /// whose fields are `fields`, with what is then a field no more, and the form itself
    /// where nothing is left of it. Another widget of such a field that no page has keeps
    /// nothing of it, and leaves too.
    ///
    /// An `/XFA`, which describes the whole form anew (12.7.8), describes one that is not
    /// there any more, and goes.
    pub(super) fn leave_form(&mut self, fields: &Fields, leave: &HashSet<u32>) {
        let mut leave = leave.clone();
        leave.extend(self.unlisted(fields.beside(&leave)));
        let gone = fields.gone(&leave);
        let nodes = || gone.iter().filter_map(|at| fields.nodes.get(*at));
        let nums: HashSet<u32> = nodes().map(|node| node.r.num).collect();
        let above = nodes().flat_map(|node| node.parents.iter().copied());
        let own = leave.iter().filter_map(|num| fields.at.get(num).copied());
        let changed: BTreeSet<usize> = above.chain(own).filter(|at| !gone.contains(at)).collect();
        for node in changed.into_iter().filter_map(|at| fields.nodes.get(at)) {
            let Some((r, mut dict)) = self.dictionary_at(node.r) else {
                continue;
            };
            match self.less(&dict, Name::KIDS, &nums) {
                Some(kids) if kids.is_empty() => dict = without(&dict, Name::KIDS),
                Some(kids) => {
                    dict.insert(Name::KIDS, Object::Array(kids));
                }
                None => {}
            }
            // A field that has others under it was a widget itself.
            if leave.contains(&r.num) {
                for key in [&b"Subtype"[..], b"Rect", b"AP", b"AS", b"F", b"P"] {
                    dict = without(&dict, self.intern(key));
                }
            }
            self.put_stated(r, Object::Dict(dict));
        }
        self.form_less(&nums);
    }

    /// The entries of the array `key` of `dict` that are none of the objects `nums`;
    /// `None` where that is all of them.
    fn less(&self, dict: &Dict, key: Name, nums: &HashSet<u32>) -> Option<Vec<Object>> {
        let list = Resolve::resolve_key(self, dict, key);
        let list = list.as_array()?;
        let is_gone = |entry: &&Object| {
            let num = self.number_of(entry);
            !num.is_some_and(|num| nums.contains(&num))
        };
        let left: Vec<Object> = list.iter().filter(is_gone).cloned().collect();
        (left.len() < list.len()).then_some(left)
    }

    /// Has the form's own dictionary list none of the fields `nums`, and the catalog no
    /// form that is left with none.
    fn form_less(&mut self, nums: &HashSet<u32>) {
        if acro_form_in(self).is_none() {
            return;
        }
        let Some((home, mut form)) = self.acroform() else {
            return;
        };
        let xfa = self.intern(b"XFA");
        let mut changed = form.contains_key(xfa);
        form = without(&form, xfa);
        let fields = self.intern(b"Fields");
        for key in [fields, self.intern(b"CO")] {
            if let Some(left) = self.less(&form, key, nums) {
                changed = true;
                form.insert(key, Object::Array(left));
            }
        }
        let left = Resolve::resolve_key(self, &form, fields);
        let is_there = |field: &Object| {
            let field = field.as_objref().and_then(|r| self.dictionary_at(r));
            field.is_some()
        };
        let is_empty = !left.as_array().unwrap_or_default().iter().any(is_there);
        let (own, renders) = (self.intern(b"AcroForm"), self.intern(b"NeedsRendering"));
        if changed && is_empty && !self.has_free_text() {
            self.update_catalog(|catalog| *catalog = without(catalog, own));
        } else if changed {
            if is_empty {
                // What a free text annotation's `/DA` names its font by (12.7.3.3).
                let kept = [&b"DR"[..], b"DA", b"Q"].map(|key| self.intern(key));
                let stays = |key: &Name| *key == fields || kept.contains(key);
                let entries = form.iter().filter(|(key, _)| stays(key));
                form = entries.map(|(key, value)| (*key, value.clone())).collect();
            }
            self.put_acroform(home, form);
        }
        if self
            .catalog()
            .is_some_and(|catalog| catalog.contains_key(renders))
        {
            self.update_catalog(|catalog| *catalog = without(catalog, renders));
        }
    }

    /// Whether some page has a free text annotation.
    fn has_free_text(&self) -> bool {
        self.some_page_lists(|entry| {
            let annotation = Resolve::resolve(self, entry);
            let annotation = annotation.as_dict();
            annotation
                .and_then(|dict| subtype_of(self, dict))
                .as_deref()
                == Some(b"FreeText")
        })
    }

    /// Those of the objects `nums` that no page lists.
    fn unlisted(&self, mut nums: HashSet<u32>) -> HashSet<u32> {
        if !nums.is_empty() {
            self.some_page_lists(|entry| {
                self.number_of(entry).is_some_and(|num| nums.remove(&num)) && nums.is_empty()
            });
        }
        nums
    }

    /// Whether `is_it` is so of an annotation that some page lists, asked of one after
    /// another until it is.
    fn some_page_lists(&self, mut is_it: impl FnMut(&Object) -> bool) -> bool {
        let annots = self.intern(b"Annots");
        let mut read = HashSet::new();
        self.page_refs().into_iter().any(|page| {
            let Some((_, page)) = self.dictionary_at(page) else {
                return false;
            };
            // An array that many pages share is read for the first of them.
            let shared = page.get_ref(annots);
            if shared.is_some_and(|shared| !read.insert(shared)) {
                return false;
            }
            self.annotations_of(&page).iter().any(&mut is_it)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::doc::CosDocument;
    use crate::text_string::decode_text_string;

    /// A document whose form has `entries`, on a page that lists `annots`, with `objects`
    /// from the fifth on.
    fn editor(entries: &str, annots: &str, objects: &[&str]) -> DocumentEditor {
        let mut file = format!(
            "%PDF-1.7\n\
             1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm 4 0 R /NeedsRendering true >>\n\
             endobj\n2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
             3 0 obj\n<< /Type /Page /Parent 2 0 R /Annots [{annots}] >>\nendobj\n\
             4 0 obj\n<< {entries} >>\nendobj\n"
        );
        for (i, object) in objects.iter().enumerate() {
            file.push_str(&format!("{} 0 obj\n{object}\nendobj\n", i + 5));
        }
        file.push_str("trailer\n<< /Size 40 /Root 1 0 R >>\n%%EOF\n");
        let doc = CosDocument::open(file.into_bytes()).expect("it opens");
        DocumentEditor::new(Arc::new(doc))
    }

    fn r(num: u32) -> ObjRef {
        ObjRef::new(num, 0)
    }

    /// The fields 5 to 14, from the root down: one of two widgets, one that is its widget,
    /// two signatures under a name, and one that is its widget and has another besides.
    const FIELDS: [&str; 10] = [
        "<< /T (a) /FT /Tx /Kids [6 0 R 7 0 R] >>",
        "<< /Subtype /Widget /Parent 5 0 R >>",
        "<< /Subtype /Widget /Parent 5 0 R >>",
        "<< /T (b) /FT /Btn /Subtype /Widget /AP << >> >>",
        "<< /T (c) /Kids [10 0 R 11 0 R] >>",
        "<< /T (d) /FT /Sig /Subtype /Widget /Parent 9 0 R >>",
        "<< /T (e) /FT 15 0 R /Kids [12 0 R] /Parent 9 0 R >>",
        "<< /Subtype /Widget /Parent 11 0 R >>",
        "<< /T (f) /FT /Tx /Subtype /Widget /Rect [0 0 9 9] /Kids [14 0 R] >>",
        "<< /T (g) /Subtype /Widget /Parent 13 0 R >>",
    ];

    const FORM: &str = "/Fields [5 0 R 8 0 R 9 0 R 13 0 R] /CO [8 0 R 14 0 R] /DR << >> \
                        /DA (/F 0 Tf) /Q 1 /NeedAppearances true /SigFlags 1 /XFA (all of it)";

    /// The form in short: each field with the kids it has, one that is no widget in
    /// brackets; what the form lists, and what it calculates.
    fn form(editor: &DocumentEditor) -> String {
        let listed = |of: &Dict, key: &[u8]| {
            let list = Resolve::resolve_key(editor, of, editor.intern(key));
            let list = list.as_array().map(<[Object]>::to_vec).unwrap_or_default();
            let numbers = list.iter().filter_map(Object::as_objref);
            numbers.map(|r| r.num).collect::<Vec<_>>()
        };
        let joined = |numbers: &[u32]| {
            let numbers: Vec<_> = numbers.iter().map(u32::to_string).collect();
            numbers.join(" ")
        };
        let Some(root) = acro_form_in(editor) else {
            return "none".to_owned();
        };
        let mut said = Vec::new();
        let mut next: VecDeque<u32> = listed(&root, b"Fields").into();
        while let Some(num) = next.pop_front() {
            let (_, dict) = editor.dictionary_at(r(num)).expect("a field");
            let kids = listed(&dict, b"Kids");
            next.extend(&kids);
            let shown = match subtype_of(editor, &dict) {
                Some(_) => num.to_string(),
                None => format!("({num})"),
            };
            said.push(format!("{shown}: {}", joined(&kids)));
        }
        let (fields, order) = (listed(&root, b"Fields"), listed(&root, b"CO"));
        format!(
            "{}; {}; {}",
            said.join(", "),
            joined(&fields),
            joined(&order)
        )
    }

    /// A field goes with its last widget, a name with the last field under it, and the form
    /// with the last of those; what stays is what it was.
    #[test]
    fn a_field_goes_with_its_last_widget() {
        let whole = "(5): 6 7, 8: , (9): 10 11, 13: 14, 6: , 7: , 10: , (11): 12, 14: , 12: ";
        let every = [6, 7, 8, 10, 12, 13, 14];
        for (leave, left) in [
            (&[][..], format!("{whole}; 5 8 9 13; 8 14")),
            (
                &[6],
                "(5): 7, 8: , (9): 10 11, 13: 14, 7: , 10: , (11): 12, 14: , 12: ; 5 8 9 13; 8 14"
                    .into(),
            ),
            (
                &[7, 6],
                "8: , (9): 10 11, 13: 14, 10: , (11): 12, 14: , 12: ; 8 9 13; 8 14".into(),
            ),
            (
                &[8, 12],
                "(5): 6 7, (9): 10, 13: 14, 6: , 7: , 10: , 14: ; 5 9 13; 14".into(),
            ),
            (
                &[10, 12],
                "(5): 6 7, 8: , 13: 14, 6: , 7: , 14: ; 5 8 13; 8 14".into(),
            ),
            // One that has another under it is a field without a widget, and one that is
            // left with none is its own still.
            (
                &[13],
                "(5): 6 7, 8: , (9): 10 11, (13): 14, 6: , 7: , 10: , (11): 12, 14: , 12: ; \
                 5 8 9 13; 8 14"
                    .into(),
            ),
            (&[14, 6, 7, 10, 12], "8: , 13: ; 8 13; 8".into()),
            (&[13, 14, 6, 7, 10, 12], "8: ; 8; 8".into()),
            // What is no widget of the form's is none of its fields.
            (&[3, 5, 30], format!("{whole}; 5 8 9 13; 8 14")),
            (&every, "none".into()),
        ] {
            let left_on = every.iter().filter(|num| !leave.contains(num));
            let left_on: Vec<_> = left_on.map(|num| format!("{num} 0 R")).collect();
            let mut editor = editor(FORM, &left_on.join(" "), &FIELDS);
            let was = form(&editor);
            assert_eq!(was, format!("{whole}; 5 8 9 13; 8 14"));
            let fields = editor.fields_of_the_form();
            editor.leave_form(&fields, &leave.iter().copied().collect());
            assert_eq!(form(&editor), left, "without {leave:?}");

            let catalog = editor.catalog().expect("a catalog");
            let says = |of: &Dict, key: &[u8]| of.contains_key(editor.intern(key));
            assert!(!says(&catalog, b"NeedsRendering"), "without {leave:?}");
            let Some(root) = acro_form_in(&editor) else {
                assert!(!says(&catalog, b"AcroForm"));
                continue;
            };
            assert!(!says(&root, b"XFA"), "without {leave:?}");
            for key in [&b"DR"[..], b"DA", b"Q", b"NeedAppearances", b"SigFlags"] {
                assert!(says(&root, key), "without {leave:?}");
            }
        }
    }

    /// A widget that no page has keeps no field whose last widget on a page goes, and one
    /// that another page has does. A field that none of them is of stays, wherever it is.
    #[test]
    fn a_widget_that_no_page_has_keeps_no_field() {
        let rest = "8: , (9): 10 11, 13: 14";
        for (listed, leave, left) in [
            (
                "8 0 R",
                6,
                format!("{rest}, 10: , (11): 12, 14: , 12: ; 8 9 13; 8 14"),
            ),
            (
                "8 0 R 7 0 R",
                6,
                format!("(5): 7, {rest}, 7: , 10: , (11): 12, 14: , 12: ; 5 8 9 13; 8 14"),
            ),
            // The other of the two under the name is a field by itself.
            (
                "",
                12,
                "(5): 6 7, 8: , (9): 10, 13: 14, 6: , 7: , 10: , 14: ; 5 8 9 13; 8 14".into(),
            ),
        ] {
            let mut editor = editor(FORM, listed, &FIELDS);
            let fields = editor.fields_of_the_form();
            editor.leave_form(&fields, &HashSet::from([leave]));
            assert_eq!(form(&editor), left, "{leave} beside {listed:?}");
        }
    }

    /// A form without a field is there for as long as a free text annotation has its font
    /// by it (12.7.3.3), and is no more than that.
    #[test]
    fn a_form_that_a_text_is_set_by_stays_for_that() {
        for (annotation, stays) in [
            ("<< /Subtype /FreeText /DA (/F 9 Tf) >>", true),
            ("<< /Subtype /Square >>", false),
        ] {
            let field = "<< /T (b) /FT /Tx /Subtype /Widget >>";
            let mut editor = editor(
                &FORM.replace("[5 0 R 8 0 R 9 0 R 13 0 R]", "[5 0 R 9 0 R]"),
                "6 0 R 5 0 R",
                &[field, annotation],
            );
            let fields = editor.fields_of_the_form();
            editor.leave_form(&fields, &HashSet::from([5]));
            let left = acro_form_in(&editor).map(|left| {
                let mut keys: Vec<_> = left
                    .iter()
                    .filter_map(|(key, _)| editor.doc.name_bytes(*key))
                    .map(|key| String::from_utf8_lossy(&key).into_owned())
                    .collect();
                keys.sort();
                keys
            });
            let kept = ["DA", "DR", "Fields", "Q"].map(String::from).to_vec();
            assert_eq!(left, stays.then_some(kept), "{annotation}");
        }
    }

    /// A tree that is no tree is read to an end, and nothing goes that anything else has.
    #[test]
    fn a_form_whose_fields_go_round_is_read_to_an_end() {
        let mut editor = editor(
            "/Fields [5 0 R 6 0 R 9 0 R]",
            "",
            &[
                "<< /T (a) /Kids [7 0 R 5 0 R] >>",
                "<< /T (b) /Kids [7 0 R 7 0 R] >>",
                "<< /T (c) /FT /Tx /Subtype /Widget >>",
                "<< /T (d) >>",
                "<< /T (e) /Kids 8 0 R >>",
            ],
        );
        let fields = editor.fields_of_the_form();
        assert_eq!(fields.nodes.len(), 4);
        editor.leave_form(&fields, &HashSet::from([7]));
        // The first has itself under it still, and the last never had anything.
        assert_eq!(form_fields(&editor), [5, 9]);
        let (_, own) = editor.dictionary_at(r(5)).expect("a field");
        assert_eq!(own.get_array(Name::KIDS).map(<[Object]>::len), Some(1));
    }

    fn form_fields(editor: &DocumentEditor) -> Vec<u32> {
        let form = acro_form_in(editor).expect("a form");
        let fields = form.get_array(editor.intern(b"Fields"));
        let fields = fields.expect("its fields").iter();
        fields
            .filter_map(|r| r.as_objref().map(|r| r.num))
            .collect()
    }

    /// A widget is a signature's by its field's type, which is what the fields above it say
    /// where it does not (12.7.3.1), whether the form lists it or it only says whose it is.
    #[test]
    fn a_widget_is_a_signature_s_by_its_field() {
        let mut objects = FIELDS.to_vec();
        objects.extend([
            "/Sig",
            // 16 to 19: a widget that no field lists, and some that no form does.
            "<< /Subtype /Widget /Parent 11 0 R >>",
            "<< /Subtype /Widget /Parent 18 0 R >>",
            "<< /T (h) /FT /Sig >>",
            "<< /Subtype /Widget /FT /Tx /Parent 11 0 R >>",
            // Listed by a signature, and saying nothing of whose it is.
            "<< /Subtype /Widget >>",
            // Round and round.
            "<< /Subtype /Widget /Parent 22 0 R >>",
            "<< /Parent 21 0 R >>",
        ]);
        objects[6] = "<< /T (e) /FT 15 0 R /Kids [12 0 R 20 0 R] /Parent 9 0 R >>";
        let editor = editor(FORM, "", &objects);
        let mut fields = editor.fields_of_the_form();
        for (num, signs) in [
            (6, false),
            (8, false),
            (10, true),
            (12, true),
            (14, false),
            (16, true),
            (17, true),
            (19, false),
            (20, true),
            (21, false),
            (17, true),
        ] {
            let (own, dict) = editor.dictionary_at(r(num)).expect("a widget");
            let is = editor.is_of_a_signature(&mut fields, Some(own), &dict);
            assert_eq!(is, signs, "{num}");
        }
        let held = crate::appearance::tests::parsed(&editor.doc, "<< /FT /Sig /Subtype /Widget >>");
        assert!(editor.is_of_a_signature(&mut fields, None, &held));
    }

    /// The content in a widget's place says which sort of field that was of, by its own
    /// type and flags or by those of the nearest field above it, whether it was ticked, by
    /// what it showed or else by the field's value, and what the field is called; in the
    /// words of ISO 32000-1 or of ISO 32000-2 (14.8.5.6), as the document is of.
    #[test]
    fn what_a_field_was_is_said_of_its_content() {
        const WIDGETS: [(&str, &str, &str); 14] = [
            ("/Parent 5 0 R", "tv, (A name)", "tv, (A name)"),
            (
                "/Parent 5 0 R /TU (Its own)",
                "tv, (Its own)",
                "tv, (Its own)",
            ),
            (
                "/FT /Btn /AS /Yes /TU (Yes?)",
                "cb on, (Yes?)",
                "cb on, (Yes?)",
            ),
            ("/FT /Btn /AS /Off /V /Yes", "cb off", "cb off"),
            ("/FT /Btn /V /Yes", "cb on", "cb on"),
            ("/FT /Btn", "cb off", "cb off"),
            (
                "/Parent 6 0 R /AS /One",
                "rb on, (One of them)",
                "rb on, (One of them)",
            ),
            (
                "/Parent 6 0 R /AS /Off",
                "rb off, (One of them)",
                "rb off, (One of them)",
            ),
            ("/FT /Btn /Ff 65536 /AS /Yes", "pb", "pb"),
            ("/FT /Ch /Ff 131072", "tv", "tv"),
            ("/FT /Ch", "tv", "lb"),
            ("/FT /Sig", "tv", "tv"),
            ("/FT /Other", "", ""),
            ("", "", ""),
        ];
        let mut objects = vec![
            "<< /T (a) /FT /Tx /TU (A name) >>".to_owned(),
            "<< /T (b) /FT /Btn /Ff 32768 /V /One /TU (One of them) >>".to_owned(),
        ];
        let widgets = WIDGETS.iter();
        objects.extend(widgets.map(|(widget, ..)| format!("<< /Subtype /Widget {widget} >>")));
        let objects: Vec<&str> = objects.iter().map(String::as_str).collect();
        let mut editor = editor("/Fields []", "", &objects);
        let mut fields = editor.fields_of_the_form();
        let mut said_by = Vec::new();
        for (at, (_, old, new)) in WIDGETS.iter().enumerate() {
            let (own, dict) = editor.dictionary_at(r(at as u32 + 7)).expect("a widget");
            for (version, expected) in [((1, 7), old), ((2, 0), new)] {
                let said = editor.print_field(&mut fields, (own, &dict), version);
                let mut value = |key: &[u8]| {
                    let value = said.get(editor.intern(key))?;
                    said_by.extend(value.as_objref());
                    let value = Resolve::resolve(&editor, value);
                    let name = value.as_name().and_then(|name| editor.doc.name_bytes(name));
                    let text = value.as_string();
                    let text = text.map(|text| format!("({})", decode_text_string(&text.bytes)));
                    let name = name.map(|name| String::from_utf8_lossy(&name).into_owned());
                    name.or(text)
                };
                assert_eq!(value(b"O").as_deref(), Some("PrintField"));
                let (key, other) = match version {
                    (1, _) => (&b"checked"[..], &b"Checked"[..]),
                    _ => (&b"Checked"[..], &b"checked"[..]),
                };
                assert_eq!(value(other), None);
                let kind = [value(b"Role"), value(key)].into_iter().flatten();
                let kind = kind.collect::<Vec<_>>().join(" ");
                let all = [Some(kind), value(b"Desc")].into_iter().flatten();
                let all = all.collect::<Vec<_>>().join(", ");
                assert_eq!(all, **expected, "{:?} in {version:?}", WIDGETS[at].0);
            }
        }
        // What two widgets have of the field above them is one object for each field.
        said_by.sort();
        said_by.dedup();
        assert_eq!(said_by.len(), 2);
    }
}
