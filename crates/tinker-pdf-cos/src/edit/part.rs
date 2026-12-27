//! A page that a document has at several places, given an object of its own at
//! one of them.
//!
//! A page has one place in the page tree (7.7.3.2). A document may name one
//! page object at two all the same, and a reader shows it at both; and what an
//! edit makes of the page it then makes of it at both.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashSet};

use super::shared::Part;
use super::{without, DocumentEditor};
use crate::limits;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::pages;
use crate::resolve::Resolve;
use crate::trees;

/// What of a field that is its own widget the widget has when they are parted
/// (12.7.3.1): the entries of an annotation (12.5.2, Table 164) and of a
/// widget (12.5.6.19, Table 188), but for `/Parent` and `/AA`.
const OF_THE_WIDGET: [&[u8]; 23] = [
    b"Type",
    b"Subtype",
    b"Rect",
    b"Contents",
    b"P",
    b"NM",
    b"M",
    b"F",
    b"AP",
    b"AS",
    b"Border",
    b"C",
    b"StructParent",
    b"OC",
    b"AF",
    b"ca",
    b"CA",
    b"BM",
    b"Lang",
    b"H",
    b"MK",
    b"A",
    b"BS",
];

/// The triggers of a field's additional actions (12.6.3, Table 196). Any other
/// in a field that is its own widget is the widget's.
const OF_THE_FIELD: [&[u8]; 4] = [b"K", b"F", b"V", b"C"];

/// How many places a save gives a page of its own each, and how many bytes the
/// objects of all of them may come to: a few bytes of a file list a page as often
/// as they like, whatever is on it.
const MOST_PLACES: usize = 1 << 10;
const MOST_OF_THEM: usize = 1 << 24;

impl DocumentEditor {
    /// Makes the page at `index` a page of its own, where the document has the
    /// same page object at another place too. What is changed on the page at
    /// `index` after this is changed at no other place, and until then nothing
    /// looks or reads otherwise than it did.
    ///
    /// The first of the places keeps the object there was, since that is where
    /// what names the page leads: a destination, an article. The other has a
    /// copy of it, with the same content and the same resources. One page
    /// alone may have an annotation (12.5.2), so the copy has copies of the
    /// page's: of a widget, another widget of the same field. What the
    /// structure tree says of the page's content and annotations it says of
    /// the copy's as well (14.7.4).
    ///
    /// Returns the page that is at `index` after this, which is the one that
    /// was, with nothing changed, for a page at one place. `None` past the
    /// last page.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, Object, WriteOptions};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let kid = editor.entry_at("/Root/Pages/Kids/0")?;
    /// # editor.set_entry("/Root/Pages/Kids", Object::Array(vec![kid.clone(), kid]))?;
    /// # editor.set_entry("/Root/Pages/Count", Object::Int(2))?;
    /// # let twice = Arc::new(CosDocument::open(editor.save(&WriteOptions::default()))?);
    /// let mut editor = DocumentEditor::new(twice);
    /// assert_eq!(editor.page_ref(0), editor.page_ref(1), "one page at two places");
    /// let own = editor.part_page(1).ok_or("no such page")?;
    /// assert_ne!(editor.page_ref(0), Some(own));
    ///
    /// editor.rotate_page(1, 90);
    /// assert_eq!(editor.page_rotation(0), Some(0));
    /// assert_eq!(editor.page_rotation(1), Some(90));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn part_page(&mut self, index: u32) -> Option<ObjRef> {
        let _entry = self.enter("part_page");
        let page = self.page_ref(index)?;
        let order = (0usize..).zip(self.page_refs());
        let places: Vec<usize> = order
            .filter(|(_, other)| *other == page)
            .map(|(place, _)| place)
            .collect();
        let dict = match self.get(page) {
            Some(Object::Dict(dict)) if places.len() > 1 => dict,
            _ => return Some(page),
        };
        let own = self.second_page(page, &dict);
        let at = index as usize;
        let first = places.first() == Some(&at);
        let order = self.ensure_order();
        for place in places {
            if let Some(entry) = order.get_mut(place).filter(|_| (place == at) != first) {
                *entry = own;
            }
        }
        Some(if first { page } else { own })
    }

    /// This editor as a linearized file is written of it where the document has
    /// a page at several places: one over the same document, holding the same
    /// edits, that has a page of its own at each
    /// ([`DocumentEditor::part_page`]).
    ///
    /// `None` where every page is at one place, and where there is too much to
    /// make ([`MOST_PLACES`], [`MOST_OF_THEM`]): then there is no such file of
    /// the document, and a save writes an ordinary one.
    pub(super) fn with_pages_apart(&self) -> Option<DocumentEditor> {
        let order = self.page_refs();
        let mut met = HashSet::with_capacity(order.len());
        let again = (0u32..).zip(&order);
        let again = again.filter(|(_, page)| !met.insert(**page));
        let again: Vec<u32> = again
            .map(|(place, _)| place)
            .take(MOST_PLACES + 1)
            .collect();
        if again.is_empty() || again.len() > MOST_PLACES {
            return None;
        }
        let mut apart = self.twin();
        for place in again {
            apart.part_page(place)?;
            if apart.overlay.map().beyond(Some(self.overlay.map())) > MOST_OF_THEM {
                return None;
            }
        }
        Some(apart)
    }

    /// A copy of `page`, whose dictionary is `dict`, that is a page as well.
    fn second_page(&mut self, page: ObjRef, dict: &Dict) -> ObjRef {
        let own = self.allocate();
        // It is to hang from the root of the page tree, so it states what the
        // nodes above the page hand it. An article's beads are on one page
        // each (12.4.3), and that is the page there was.
        let mut copy = without(dict, self.intern(b"B"));
        self.state_above(dict, &mut copy);
        let parted = self.part_fields(page);
        let annotations = self.second_annotations(page, own, &mut copy);
        // Here and below, every number of a copy is the document's own.
        self.put_stated(own, Object::Dict(copy.clone()));
        self.record_copy(own, page);
        self.second_content(page, own, &copy, &annotations, &parted);
        own
    }

    /// Has `copy`, a copy of the page whose dictionary is `page`, state what the nodes above that
    /// hand it (7.7.3.4), each as it is written there.
    pub(super) fn state_above(&self, page: &Dict, copy: &mut Dict) {
        let keys = pages::inheritable_keys(&self.doc);
        let mut had = pages::stated(self, page);
        let mut above = page.get_ref(Name::PARENT);
        for _ in 0..=limits::MAX_NEST_DEPTH {
            let says = |node: &Dict| (pages::stated(self, node), node.get_ref(Name::PARENT));
            let Some((stated, next)) = above.and_then(|above| self.reading(above, says)) else {
                break;
            };
            for ((key, had), value) in keys.iter().zip(&mut had).zip(stated) {
                if let (None, Some(value)) = (&had, value) {
                    copy.insert(*key, value.clone());
                    *had = Some(value);
                }
            }
            above = next;
        }
    }

    /// Parts each form field that is its own widget on `page` into the two
    /// (12.7.3.1), so that it can have another widget. Returns each widget
    /// that is one now under the field it was.
    fn part_fields(&mut self, page: ObjRef) -> BTreeMap<u32, ObjRef> {
        let mut parted = BTreeMap::new();
        self.part_fields_on(page, |_| true, &mut parted);
        parted
    }

    /// [`DocumentEditor::part_fields`] of those that are `wanted`, into `parted`, which has
    /// those of other pages.
    fn part_fields_on(
        &mut self,
        page: ObjRef,
        wanted: impl Fn(ObjRef) -> bool,
        parted: &mut BTreeMap<u32, ObjRef>,
    ) {
        let annots = self.intern(b"Annots");
        let Some(Object::Dict(mut dict)) = self.get(page) else {
            return;
        };
        let list = self.resolve_key(&dict, annots);
        let mut list = list.as_array().unwrap_or_default().to_vec();
        let mut is_other = false;
        for entry in &mut list {
            let field = Resolve::object_named(self, entry).filter(|field| wanted(*field));
            let Some(field) = field else {
                continue;
            };
            let known = parted.get(&field.num).copied();
            let Some(widget) = known.or_else(|| self.part_field(field)) else {
                continue;
            };
            parted.insert(field.num, widget);
            *entry = Object::Ref(widget);
            is_other = true;
        }
        if is_other {
            dict.insert(annots, Object::Array(list));
            self.put(page, Object::Dict(dict));
        }
    }

    /// Parts each of `fields` that is its own widget into the two (12.7.3.1), on whichever of
    /// `pages` it is, and has the structure tree name the widget where it named the two
    /// (14.7.4.3).
    ///
    /// Returns each widget that is one now, by the number that it had with the field.
    pub(super) fn part_merged(
        &mut self,
        fields: impl Iterator<Item = ObjRef>,
        pages: &[ObjRef],
    ) -> BTreeMap<u32, ObjRef> {
        let fields: BTreeMap<u32, ObjRef> = fields.map(|field| (field.num, field)).collect();
        let mut parted = BTreeMap::new();
        for page in pages {
            self.part_fields_on(*page, |field| fields.contains_key(&field.num), &mut parted);
        }
        // One that is on none of them has a widget all the same.
        for field in fields.into_values() {
            if !parted.contains_key(&field.num) {
                let widget = self.part_field(field);
                parted.extend(widget.map(|widget| (field.num, widget)));
            }
        }
        self.name_the_widgets(&parted);
        parted
    }

    /// Has the structure tree say the widgets of `parted` where it says the fields that they
    /// were with (14.7.4.3): each has with it by which element that is.
    fn name_the_widgets(&mut self, parted: &BTreeMap<u32, ObjRef>) {
        let key = |name: &[u8]| self.intern(name);
        let [root, tree, parent] =
            [&b"StructTreeRoot"[..], b"ParentTree", b"StructParent"].map(key);
        let [kids, named] = [&b"K"[..], b"Obj"].map(key);
        let mut keys = BTreeSet::new();
        for widget in parted.values() {
            if let Some(Object::Dict(widget)) = self.get(*widget) {
                keys.extend(self.resolve_key(&widget, parent).as_int());
            }
        }
        let catalog = self.catalog().unwrap_or_default();
        let root = self.resolve_key(&catalog, root);
        let tree = root.as_dict().and_then(|root| root.get(tree));
        let Some(tree) = tree.filter(|_| !keys.is_empty()) else {
            return;
        };
        let elements = trees::number_tree_of(self, tree).into_iter();
        let elements = elements.filter(|(key, _)| keys.contains(key));
        let elements: BTreeSet<ObjRef> = elements
            .filter_map(|(_, element)| element.as_objref())
            .collect();
        for element in elements {
            let Some(Object::Dict(mut dict)) = self.get(element) else {
                continue;
            };
            let mut items = match self.resolve_key(&dict, kids).as_ref() {
                Object::Array(items) => items.clone(),
                _ => dict.get(kids).cloned().into_iter().collect(),
            };
            let mut is_other = false;
            for item in &mut items {
                let held = self.resolve(item);
                let Object::Dict(held) = held.as_ref() else {
                    continue;
                };
                let widget = held.get_ref(named).and_then(|field| parted.get(&field.num));
                if let Some(widget) = widget {
                    let mut now = held.clone();
                    now.insert(named, Object::Ref(*widget));
                    *item = Object::Dict(now);
                    is_other = true;
                }
            }
            if is_other {
                dict.insert(kids, Object::Array(items));
                self.put(element, Object::Dict(dict));
            }
        }
    }

    /// Parts the field at `field` and its own widget, and returns the widget. `None` for one
    /// that is not both.
    fn part_field(&mut self, field: ObjRef) -> Option<ObjRef> {
        let names = [&b"T"[..], b"FT"].map(|name| self.intern(name));
        let Some(Object::Dict(merged)) = self.get(field) else {
            return None;
        };
        if !self.is_widget(&merged) || !names.iter().any(|name| merged.contains_key(*name)) {
            return None;
        }
        let (mut of_field, mut of_widget) = self.halves(&merged);
        let widget = self.allocate();
        of_widget.insert(Name::PARENT, Object::Ref(field));
        self.put_stated(widget, Object::Dict(of_widget));
        if self.push_to_list(&mut of_field, Name::KIDS, Object::Ref(widget)) {
            self.put(field, Object::Dict(of_field));
        }
        Some(widget)
    }

    /// What of `merged`, a field that is its own widget (12.7.3.1), is the field's, and what
    /// is the widget's.
    pub(super) fn halves(&self, merged: &Dict) -> (Dict, Dict) {
        let actions = self.intern(b"AA");
        let (mut of_field, mut of_widget) = (Dict::new(), Dict::new());
        let has = |keys: &[&[u8]], key: Name, editor: &DocumentEditor| {
            let name = editor.doc.name_bytes(key);
            name.is_some_and(|name| keys.contains(&&*name))
        };
        for (key, value) in merged.iter() {
            if *key == actions {
                let actions = self.resolve(value);
                let (mut fields, mut widgets) = (Dict::new(), Dict::new());
                for (trigger, action) in actions.as_dict().into_iter().flat_map(Dict::iter) {
                    let side = match has(&OF_THE_FIELD, *trigger, self) {
                        true => &mut fields,
                        false => &mut widgets,
                    };
                    side.insert(*trigger, action.clone());
                }
                for (side, actions) in [(&mut of_field, fields), (&mut of_widget, widgets)] {
                    if !actions.is_empty() {
                        side.insert(*key, Object::Dict(actions));
                    }
                }
            } else {
                let side = match has(&OF_THE_WIDGET, *key, self) {
                    true => &mut of_widget,
                    false => &mut of_field,
                };
                side.insert(*key, value.clone());
            }
        }
        (of_field, of_widget)
    }

    pub(super) fn is_widget(&self, annotation: &Dict) -> bool {
        self.resolve_key(annotation, Name::SUBTYPE).as_name() == Some(self.intern(b"Widget"))
    }

    /// Gives `copy`, the dictionary of the page at `own`, copies of the
    /// annotations of `page`. Returns each of them under what it is a copy of.
    fn second_annotations(
        &mut self,
        page: ObjRef,
        own: ObjRef,
        copy: &mut Dict,
    ) -> BTreeMap<ObjRef, ObjRef> {
        let [annots, popup, on] = [&b"Annots"[..], b"Popup", b"P"].map(|key| self.intern(key));
        let mut copies = BTreeMap::new();
        let Some(Object::Dict(dict)) = self.get(page) else {
            return copies;
        };
        if !dict.contains_key(annots) {
            return copies;
        }
        let list = self.resolve_key(&dict, annots);
        let mut list = list.as_array().unwrap_or_default().to_vec();
        // Each has its number before any is copied: one names another as its
        // pop-up, or as what it answers (12.5.6.2).
        let mut met: Vec<ObjRef> = list.iter().filter_map(Object::as_objref).collect();
        while let Some(annotation) = met.pop() {
            let Some(Object::Dict(dict)) = self.get(annotation) else {
                continue;
            };
            if let Entry::Vacant(entry) = copies.entry(annotation) {
                entry.insert(self.allocate());
                met.extend(dict.get_ref(popup));
            }
        }
        for (annotation, second) in &copies {
            let Some(Object::Dict(mut dict)) = self.get(*annotation) else {
                continue;
            };
            for value in dict.values_mut() {
                if let Some(other) = value.as_objref().and_then(|value| copies.get(&value)) {
                    *value = Object::Ref(*other);
                }
            }
            if dict.contains_key(on) {
                dict.insert(on, Object::Ref(own));
            }
            let field = dict.get_ref(Name::PARENT);
            if let Some(field) = field.filter(|_| self.is_widget(&dict)) {
                self.another_widget(field, *annotation, *second);
            }
            self.put_stated(*second, Object::Dict(dict));
            self.record_copy(*second, *annotation);
        }
        for entry in &mut list {
            if let Some(second) = entry.as_objref().and_then(|entry| copies.get(&entry)) {
                *entry = Object::Ref(*second);
            }
        }
        copy.insert(annots, Object::Array(list));
        copies
    }

    /// Makes `second` a widget of `field`, as `widget` is one.
    fn another_widget(&mut self, field: ObjRef, widget: ObjRef, second: ObjRef) {
        let Some(Object::Dict(mut dict)) = self.get(field) else {
            return;
        };
        // A button's `/Opt` has what each of its widgets stands for, by their
        // places (12.7.4.2.3); a choice's has what there is to choose.
        let options = self.intern(b"Opt");
        let kind = self.intern(b"FT");
        let kind = self.inherited(&dict, kind, Object::as_name);
        let kids = self.resolve_key(&dict, Name::KIDS);
        let place = kids.as_array().unwrap_or_default().iter();
        let place = place
            .map(Object::as_objref)
            .position(|kid| kid == Some(widget));
        let stands_for = self.resolve_key(&dict, options);
        let stands_for = place.and_then(|place| stands_for.as_array()?.get(place).cloned());
        if let Some(value) = stands_for.filter(|_| kind == Some(self.intern(b"Btn"))) {
            self.push_to_list(&mut dict, options, value);
        }
        self.push_to_list(&mut dict, Name::KIDS, Object::Ref(second));
        self.put(field, Object::Dict(dict));
    }

    /// Has the structure tree say of the content of the page at `own`, whose
    /// dictionary is `copy`, and of its annotations, what it says of those of
    /// `page`, which `annotations` has them under: every element that has an
    /// item there has one here (14.7.4). An item that is a field in `parted` is
    /// the widget that was parted from it.
    fn second_content(
        &mut self,
        page: ObjRef,
        own: ObjRef,
        copy: &Dict,
        annotations: &BTreeMap<ObjRef, ObjRef>,
        parted: &BTreeMap<u32, ObjRef>,
    ) {
        let [root, tree, parents, parent] = [
            &b"StructTreeRoot"[..],
            b"ParentTree",
            b"StructParents",
            b"StructParent",
        ]
        .map(|key| self.intern(key));
        let catalog = self.catalog().unwrap_or_default();
        let root = self.resolve_key(&catalog, root);
        let Some(tree) = root.as_dict().and_then(|root| root.get(tree)) else {
            return;
        };

        // The keys of the page's content and its annotations, and of the forms
        // and images it draws: of a form's content, or of either as a whole.
        let mut keys = BTreeSet::new();
        let mut seen = HashSet::new();
        let mut open = vec![copy.clone()];
        while let Some(drawing) = open.pop() {
            for key in [parents, parent] {
                keys.extend(self.resolve_key(&drawing, key).as_int());
            }
            let resources = self.resolve_key(&drawing, Name::RESOURCES);
            let Some(resources) = resources.as_dict() else {
                continue;
            };
            let drawn = self.resolve_key(resources, Name::XOBJECT);
            let drawn = drawn.as_dict().into_iter().flat_map(Dict::iter);
            for object in drawn.filter_map(|(_, object)| object.as_objref()) {
                if seen.insert(object.num) {
                    match self.get(object) {
                        Some(Object::Stream(stream)) => open.push(stream.dict),
                        Some(Object::Dict(dict)) => open.push(dict),
                        _ => {}
                    }
                }
            }
        }
        for annotation in annotations.keys() {
            if let Some(Object::Dict(annotation)) = self.get(*annotation) {
                keys.extend(self.resolve_key(&annotation, parent).as_int());
            }
        }
        if keys.is_empty() {
            return;
        }

        let mut elements = BTreeSet::new();
        for (key, value) in trees::number_tree_of(self, tree) {
            if !keys.contains(&key) {
                continue;
            }
            let listed = self.resolve(&value);
            match listed.as_array() {
                Some(listed) => elements.extend(listed.iter().filter_map(Object::as_objref)),
                None => elements.extend(value.as_objref()),
            }
        }
        for element in elements {
            self.second_items(element, (page, own), annotations, parted);
        }
    }

    /// Gives `element` an item on the page at `own` for each it has on `page`,
    /// after all it has (14.7.4.1).
    fn second_items(
        &mut self,
        element: ObjRef,
        (page, own): (ObjRef, ObjRef),
        annotations: &BTreeMap<ObjRef, ObjRef>,
        parted: &BTreeMap<u32, ObjRef>,
    ) {
        let key = |name: &[u8]| self.intern(name);
        let [kids, on, sequence, object] = [&b"K"[..], b"Pg", b"MCR", b"OBJR"].map(key);
        let [identifier, named] = [&b"MCID"[..], b"Obj"].map(key);
        let Some(Object::Dict(mut dict)) = self.get(element) else {
            return;
        };
        let here = self.page_of_element(&dict, on);
        let mut items = match self.resolve_key(&dict, kids).as_ref() {
            Object::Array(items) => items.clone(),
            Object::Null => return,
            _ => dict.get(kids).cloned().into_iter().collect(),
        };
        let mut more = Vec::new();
        for item in &mut items {
            let held = self.resolve(item);
            let mut second = match held.as_ref() {
                Object::Int(number) if here == Some(page) => {
                    let mut second = Dict::new();
                    second.insert(Name::TYPE, Object::Name(sequence));
                    second.insert(identifier, Object::Int(*number));
                    second
                }
                Object::Dict(held) => {
                    let kind = self.resolve_key(held, Name::TYPE).as_name();
                    let mut second = held.clone();
                    if kind == Some(object) {
                        if let Some(widget) = held.get_ref(named).and_then(|r| parted.get(&r.num)) {
                            second.insert(named, Object::Ref(*widget));
                            *item = Object::Dict(second.clone());
                        }
                    }
                    let copied = second.get_ref(named).and_then(|r| annotations.get(&r));
                    let copied = copied.filter(|_| kind == Some(object));
                    if let Some(copied) = copied {
                        second.insert(named, Object::Ref(*copied));
                    } else if !(kind == Some(sequence) || kind == Some(object))
                        || held.get_ref(on).or(here) != Some(page)
                    {
                        continue;
                    }
                    second
                }
                _ => continue,
            };
            second.insert(on, Object::Ref(own));
            more.push(Object::Dict(second));
        }
        if more.is_empty() {
            return;
        }
        items.extend(more);
        dict.insert(kids, Object::Array(items));
        self.put(element, Object::Dict(dict));
    }

    /// The page the content of a structure element is on, which one that says
    /// none has from the nearest above it that does.
    pub(super) fn page_of_element(&self, element: &Dict, on: Name) -> Option<ObjRef> {
        let above = self.intern(b"P");
        let mut element = element.clone();
        for _ in 0..=limits::MAX_NEST_DEPTH {
            if let Some(page) = element.get_ref(on) {
                return Some(page);
            }
            match self.get(element.get_ref(above)?) {
                Some(Object::Dict(dict)) => element = dict,
                _ => return None,
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::CosDocument;
    use crate::write::write_object;
    use std::sync::Arc;

    /// A document of `objects`, the first of them its catalog, whose next
    /// object is 40.
    fn editor(objects: &[(u32, &str)]) -> DocumentEditor {
        let mut bytes = String::from("%PDF-1.7\n");
        for (number, object) in objects {
            bytes.push_str(&format!("{number} 0 obj\n{object}\nendobj\n"));
        }
        bytes.push_str("39 0 obj\nnull\nendobj\n");
        bytes.push_str("trailer\n<< /Size 40 /Root 1 0 R >>\n%%EOF\n");
        let doc = CosDocument::open(bytes.into_bytes()).expect("it opens");
        DocumentEditor::new(Arc::new(doc))
    }

    /// What object `number` is by now, as it is written.
    fn written(editor: &DocumentEditor, number: u32) -> String {
        let object = editor.get(ObjRef::new(number, 0)).expect("the object");
        let mut out = Vec::new();
        write_object(&mut out, &object, editor.document().names_table());
        String::from_utf8(out).expect("it is text")
    }

    /// **A page made one of its own is all that the page was**: it states what
    /// the page tree handed it, its annotations are its own and name one
    /// another, a field has a widget on each, and the structure has the
    /// content of both.
    #[test]
    fn a_page_of_its_own_has_its_own_annotations_and_its_own_content() {
        let mut editor = editor(&[
            (
                1,
                "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [7 0 R 10 0 R] >> \
                 /StructTreeRoot 20 0 R >>",
            ),
            (
                2,
                "<< /Type /Pages /Count 2 /Kids [3 0 R 3 0 R] /MediaBox [0 0 90 90] /Rotate 90 >>",
            ),
            (
                3,
                "<< /Type /Page /Parent 2 0 R /Annots 14 0 R /B [15 0 R] /StructParents 0 \
                 /Resources << /XObject << /Fm 9 0 R >> >> >>",
            ),
            (5, "<< /Type /Annot /Subtype /Text /P 3 0 R /Popup 6 0 R >>"),
            (6, "<< /Type /Annot /Subtype /Popup /Parent 5 0 R >>"),
            (
                7,
                "<< /Type /Annot /Subtype /Widget /P 3 0 R /T (a) /FT /Tx /V (x) /MK << >> \
                 /AA << /K 16 0 R /E 17 0 R >> /StructParent 2 /Producer /Kept >>",
            ),
            (8, "<< /Type /Annot /Subtype /Widget /Parent 10 0 R /AS /0 >>"),
            (
                9,
                "<< /Type /XObject /Subtype /Form /BBox [0 0 9 9] /StructParents 1 /Length 1 >>\n\
                 stream\nn\nendstream",
            ),
            (10, "<< /T (b) /FT /Btn /Opt [(one)] /Kids [8 0 R] >>"),
            (
                13,
                "<< /Type /Annot /Subtype /Link /P 3 0 R /StructParent 3 >>",
            ),
            (14, "[5 0 R 7 0 R 8 0 R 13 0 R << /Subtype /Square >> null]"),
            (15, "<< /P 3 0 R >>"),
            (
                20,
                "<< /Type /StructTreeRoot /K 21 0 R /ParentTree << /Nums [0 [22 0 R 23 0 R 26 0 R] \
                 1 [24 0 R] 2 25 0 R 3 26 0 R 4 [27 0 R]] >> >>",
            ),
            (21, "<< /S /Document /P 20 0 R /Pg 3 0 R /K [22 0 R 23 0 R] >>"),
            (22, "<< /S /P /P 21 0 R /K 0 >>"),
            (23, "<< /S /P /P 21 0 R /K [<< /Type /MCR /Pg 3 0 R /MCID 1 >>] >>"),
            (
                24,
                "<< /S /P /P 21 0 R /Pg 30 0 R /K [5 << /Type /MCR /Pg 3 0 R /Stm 9 0 R /MCID 0 >>] >>",
            ),
            (25, "<< /S /Form /P 21 0 R /K << /Type /OBJR /Obj 7 0 R >> >>"),
            (
                26,
                "<< /S /Link /P 21 0 R /Pg 3 0 R /K [2 << /Type /OBJR /Obj 13 0 R >> 27 0 R] >>",
            ),
            (27, "<< /S /Span /P 26 0 R /K 3 >>"),
        ]);
        let own = editor.part_page(1).expect("the page");
        assert_eq!(own.num, 40);
        assert_eq!(editor.page_refs(), [ObjRef::new(3, 0), own]);
        for (number, expected) in [
            // The pages. The first keeps its beads and its annotations, but
            // for the field that was its own widget.
            (
                3,
                "<</Type /Page/Parent 2 0 R/Annots [5 0 R 41 0 R 8 0 R 13 0 R <</Subtype /Square>> \
                 null]/B [15 0 R]/StructParents 0/Resources <</XObject <</Fm 9 0 R>>>>>>",
            ),
            (
                40,
                "<</Type /Page/Parent 2 0 R/Annots [45 0 R 44 0 R 43 0 R 42 0 R \
                 <</Subtype /Square>> null]/StructParents 0/Resources <</XObject <</Fm 9 0 R>>>>\
                 /MediaBox [0 0 90 90]/Rotate 90>>",
            ),
            // A note and its pop-up.
            (45, "<</Type /Annot/Subtype /Text/P 40 0 R/Popup 46 0 R>>"),
            (46, "<</Type /Annot/Subtype /Popup/Parent 45 0 R>>"),
            (5, "<</Type /Annot/Subtype /Text/P 3 0 R/Popup 6 0 R>>"),
            // The field, and its two widgets.
            (
                7,
                "<</T (a)/FT /Tx/V (x)/AA <</K 16 0 R>>/Producer /Kept/Kids [41 0 R 44 0 R]>>",
            ),
            (
                41,
                "<</Type /Annot/Subtype /Widget/P 3 0 R/MK <<>>/AA <</E 17 0 R>>/StructParent 2\
                 /Parent 7 0 R>>",
            ),
            (
                44,
                "<</Type /Annot/Subtype /Widget/P 40 0 R/MK <<>>/AA <</E 17 0 R>>/StructParent 2\
                 /Parent 7 0 R>>",
            ),
            // The button, with what its new widget stands for.
            (10, "<</T (b)/FT /Btn/Opt [(one) (one)]/Kids [8 0 R 43 0 R]>>"),
            (43, "<</Type /Annot/Subtype /Widget/Parent 10 0 R/AS /0>>"),
            (42, "<</Type /Annot/Subtype /Link/P 40 0 R/StructParent 3>>"),
            // The structure: a number is of the page its element or the
            // nearest above it says, and one that is of another page is left.
            (
                22,
                "<</S /P/P 21 0 R/K [0 <</Type /MCR/MCID 0/Pg 40 0 R>>]>>",
            ),
            (
                23,
                "<</S /P/P 21 0 R/K [<</Type /MCR/Pg 3 0 R/MCID 1>> \
                 <</Type /MCR/Pg 40 0 R/MCID 1>>]>>",
            ),
            (
                24,
                "<</S /P/P 21 0 R/Pg 30 0 R/K [5 <</Type /MCR/Pg 3 0 R/Stm 9 0 R/MCID 0>> \
                 <</Type /MCR/Pg 40 0 R/Stm 9 0 R/MCID 0>>]>>",
            ),
            (
                25,
                "<</S /Form/P 21 0 R/K [<</Type /OBJR/Obj 41 0 R>> \
                 <</Type /OBJR/Obj 44 0 R/Pg 40 0 R>>]>>",
            ),
            (
                26,
                "<</S /Link/P 21 0 R/Pg 3 0 R/K [2 <</Type /OBJR/Obj 13 0 R>> 27 0 R \
                 <</Type /MCR/MCID 2/Pg 40 0 R>> <</Type /OBJR/Obj 42 0 R/Pg 40 0 R>>]>>",
            ),
            (27, "<</S /Span/P 26 0 R/K 3>>"),
        ] {
            assert_eq!(written(&editor, number), expected, "{number}");
        }
        let fields: Vec<usize> = editor.fields().iter().map(|f| f.widgets.len()).collect();
        assert_eq!(fields, [2, 2]);
    }

    /// The copies have the numbers the document states, however closely: the
    /// page's own and those the page tree hands it, an annotation's, and those
    /// of a widget parted from its field.
    #[test]
    fn a_page_of_its_own_keeps_its_numbers() {
        let mut editor = editor(&[
            (1, "<< /Pages 2 0 R /AcroForm << /Fields [6 0 R] >> >>"),
            (
                2,
                "<< /Type /Pages /Count 2 /Kids [3 0 R 3 0 R] /MediaBox [0 0 90.1234567891 90] >>",
            ),
            (
                3,
                "<< /Type /Page /Parent 2 0 R /Annots [5 0 R 6 0 R] /UserUnit 1.0000000125 >>",
            ),
            (5, "<< /Subtype /Square /Rect [0 0 9.00048828125 9] >>"),
            (
                6,
                "<< /Subtype /Widget /T (a) /FT /Tx /Rect [0 0 7.00048828125 7] >>",
            ),
        ]);
        let own = editor.part_page(1).expect("the page");
        assert_eq!(own.num, 40);
        for (number, expected) in [
            (
                40,
                "<</Type /Page/Parent 2 0 R/Annots [43 0 R 42 0 R]/UserUnit 1.0000000125\
                 /MediaBox [0 0 90.1234567891 90]>>",
            ),
            (
                41,
                "<</Subtype /Widget/Rect [0 0 7.00048828125 7]/Parent 6 0 R>>",
            ),
            (
                42,
                "<</Subtype /Widget/Rect [0 0 7.00048828125 7]/Parent 6 0 R>>",
            ),
            (43, "<</Subtype /Square/Rect [0 0 9.00048828125 9]>>"),
        ] {
            assert_eq!(written(&editor, number), expected, "{number}");
        }
    }

    /// A page with nothing around it is parted as well, one that is no page is
    /// left, and nothing written wrongly makes parting fail.
    #[test]
    fn what_a_page_does_not_have_is_no_obstacle() {
        for (more, objects) in [
            ("", vec![]),
            ("/Annots 5 0 R", vec![]),
            (
                "/Annots [3 0 R 5 0 R (x)]",
                vec![(5, "<< /Popup 5 0 R /Parent 5 0 R >>")],
            ),
            (
                "/Annots [5 0 R]",
                vec![(5, "<< /Subtype /Widget /T (a) /Kids 5 0 R /AA 3 >>")],
            ),
            (
                "/Annots [5 0 R]",
                vec![(5, "<< /Subtype /Widget /Parent 9 0 R >>")],
            ),
            ("/StructParents 0", vec![(5, "<< /K 5 0 R /P 5 0 R >>")]),
            (
                "/StructParents 1",
                vec![(5, "<< /K [1 (x) null] /P 5 0 R >>")],
            ),
        ] {
            let page = format!("<< /Type /Page /Parent 2 0 R {more} >>");
            let mut all = vec![
                (1, "<< /Pages 2 0 R /StructTreeRoot << /ParentTree << /Nums [0 5 0 R 1 [5 0 R] 2] >> >> >>"),
                (2, "<< /Type /Pages /Count 3 /Kids [3 0 R 3 0 R 3 0 R] >>"),
                (3, page.as_str()),
            ];
            all.extend(objects);
            let mut editor = editor(&all);
            let own = editor.part_page(0).expect("the page");
            assert_eq!(own.num, 3, "{more}");
            let order = editor.page_refs();
            assert_eq!((order[0], order[1]), (own, order[2]), "{more}");
            assert_ne!(order[1], own, "{more}");
        }
    }
}
