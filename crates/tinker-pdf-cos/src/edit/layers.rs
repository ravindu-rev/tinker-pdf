//! Optional content (8.11) on an existing document: which layers the default
//! configuration shows.

use super::{without, DocumentEditor};
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::Resolve;
use crate::text_string::encode_text_string;

/// The catalog's `/OCProperties` (8.11.4.2) and its default configuration,
/// taken out to be changed, each with its own number where it has one.
struct OptionalContent {
    properties_ref: Option<ObjRef>,
    properties: Dict,
    configuration_ref: Option<ObjRef>,
    configuration: Dict,
}

impl DocumentEditor {
    /// Shows or hides the optional content group at `group` in the
    /// document's **default configuration** — the catalog's `/OCProperties
    /// /D`, which is what a reader applies when it opens the file (8.11.4.3).
    ///
    /// Table 101 decides a group's state by `/BaseState` and then `/ON` and
    /// `/OFF`, so the group is taken out of both lists and put back into
    /// whichever one disagrees with `/BaseState`, if either does: a group
    /// shown under a base state of `/ON` is in neither list, which is the
    /// shape a producer would have written. An emptied list is removed rather
    /// than written empty.
    ///
    /// Each dictionary on the way is changed where it lives: an indirect
    /// `/OCProperties` or `/D` is replaced at its own number, a direct one is
    /// rewritten inside its parent, and the catalog goes through
    /// [`DocumentEditor::update_catalog`]. Nothing else in the document is
    /// touched, so an incremental save carries one or two objects.
    ///
    /// `/AS` (8.11.4.4), which asks a viewer to change states on events such
    /// as printing, is left as it is: it is a statement about those events,
    /// and not about the default this sets.
    ///
    /// Returns false, changing nothing, when the document declares no optional
    /// content or when `/OCGs` does not list `group` — a group the catalog
    /// never declared is not one of the document's layers, and 8.11.4.3's
    /// lists only mean anything for the ones it did.
    pub fn set_layer_visible(&mut self, group: ObjRef, visible: bool) -> bool {
        let Some(mut content) = self.optional_content() else {
            return false;
        };
        let listed = self.refs_in(content.properties.get(self.intern(b"OCGs")));
        if !listed.contains(&group) {
            return false;
        }
        self.show(&mut content.configuration, group, visible);
        // A configuration with a number of its own is replaced there, and then
        // nothing above it has changed and nothing above it is written.
        if let Some(reference) = content.configuration_ref {
            self.put(reference, Object::Dict(content.configuration));
            return true;
        }
        self.put_optional_content(content)
    }

    /// Lists `groups`, optional content groups written here, among the
    /// document's layers (8.11.4.2), the document's own first: each shown or
    /// hidden by the default configuration as its flag says, and named in
    /// that configuration's `/Order` where it has one. A group in no
    /// `/OCProperties` is one a reader shows whatever it was meant to be.
    ///
    /// A document with no layers gets the `/OCProperties` a new one with
    /// layers is written with (`DocumentBuilder::add_layer`).
    pub(super) fn list_layers(&mut self, groups: &[(ObjRef, bool)]) {
        if groups.is_empty() {
            return;
        }
        let every = |groups: &[(ObjRef, bool)]| -> Vec<Object> {
            groups
                .iter()
                .map(|(group, _)| Object::Ref(*group))
                .collect()
        };
        let mut content = self.optional_content().unwrap_or_else(|| {
            let mut configuration = Dict::new();
            let name = encode_text_string("Default", self.text_version());
            configuration.insert(self.intern(b"Name"), Object::String(name));
            configuration.insert(self.intern(b"Order"), Object::Array(Vec::new()));
            OptionalContent {
                properties_ref: None,
                properties: Dict::new(),
                configuration_ref: None,
                configuration,
            }
        });
        let groups_key = self.intern(b"OCGs");
        let mut listed = self.refs_in(content.properties.get(groups_key));
        listed.extend(groups.iter().map(|(group, _)| *group));
        let listed = listed.into_iter().map(Object::Ref).collect();
        content.properties.insert(groups_key, Object::Array(listed));
        let order_key = self.intern(b"Order");
        let order = Resolve::resolve_key(self, &content.configuration, order_key);
        if let Some(order) = order.as_array() {
            let mut order = order.to_vec();
            order.extend(every(groups));
            content
                .configuration
                .insert(order_key, Object::Array(order));
        }
        for (group, visible) in groups {
            self.show(&mut content.configuration, *group, *visible);
        }
        self.put_optional_content(content);
    }

    /// Makes `configuration` show `group` or hide it, by `/BaseState` and the
    /// exceptions to it.
    fn show(&self, configuration: &mut Dict, group: ObjRef, visible: bool) {
        let base_off = configuration
            .get_name(self.intern(b"BaseState"))
            .and_then(|n| self.doc.name_bytes(n))
            .is_some_and(|n| n.as_ref() == b"OFF");

        let on_key = self.intern(b"ON");
        let off_key = self.intern(b"OFF");
        let mut on: Vec<ObjRef> = self.refs_in(configuration.get(on_key));
        let mut off: Vec<ObjRef> = self.refs_in(configuration.get(off_key));
        on.retain(|r| *r != group);
        off.retain(|r| *r != group);
        match (visible, base_off) {
            (true, true) => on.push(group),
            (false, false) => off.push(group),
            _ => {}
        }
        for (key, list) in [(on_key, on), (off_key, off)] {
            if list.is_empty() {
                *configuration = without(configuration, key);
            } else {
                configuration.insert(
                    key,
                    Object::Array(list.into_iter().map(Object::Ref).collect()),
                );
            }
        }
    }

    /// The catalog's `/OCProperties` and its `/D`, or `None` for a document
    /// that declares no optional content.
    fn optional_content(&self) -> Option<OptionalContent> {
        let catalog = self.catalog()?;
        let (properties_ref, properties) =
            self.dict_at(catalog.get(self.intern(b"OCProperties")))?;
        let (configuration_ref, configuration) = self
            .dict_at(properties.get(self.intern(b"D")))
            .unwrap_or((None, Dict::new()));
        Some(OptionalContent {
            properties_ref,
            properties,
            configuration_ref,
            configuration,
        })
    }

    /// Writes `content` back, each dictionary where it lives.
    fn put_optional_content(&mut self, content: OptionalContent) -> bool {
        let OptionalContent {
            properties_ref,
            mut properties,
            configuration_ref,
            configuration,
        } = content;
        match configuration_ref {
            Some(reference) => self.put(reference, Object::Dict(configuration)),
            None => {
                properties.insert(self.intern(b"D"), Object::Dict(configuration));
            }
        }
        match properties_ref {
            Some(reference) => {
                self.put(reference, Object::Dict(properties));
                true
            }
            None => {
                let key = self.intern(b"OCProperties");
                self.update_catalog(|catalog| {
                    catalog.insert(key, Object::Dict(properties));
                })
            }
        }
    }

    /// A dictionary value as this editor has it, and its own number when it
    /// is indirect.
    fn dict_at(&self, value: Option<&Object>) -> Option<(Option<ObjRef>, Dict)> {
        match value? {
            Object::Ref(r) => {
                let object = Resolve::get(self, *r).ok()?;
                Some((Some(*r), object.as_dict()?.clone()))
            }
            Object::Dict(dict) => Some((None, dict.clone())),
            _ => None,
        }
    }

    /// The references an array value holds, the array itself resolved if it
    /// is indirect; anything that is not a reference is dropped, since
    /// 8.11.4's lists are lists of groups and a group is an indirect object.
    fn refs_in(&self, value: Option<&Object>) -> Vec<ObjRef> {
        let Some(value) = value else {
            return Vec::new();
        };
        let resolved = Resolve::resolve(self, value);
        resolved
            .as_array()
            .map(|items| items.iter().filter_map(Object::as_objref).collect())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::doc::CosDocument;

    fn editor(properties: &str, extra: &str) -> DocumentEditor {
        let bytes = format!(
            "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R {properties} >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] >>\nendobj\n\
10 0 obj\n<< /Type /OCG /Name (A) >>\nendobj\n\
11 0 obj\n<< /Type /OCG /Name (B) >>\nendobj\n\
{extra}\
trailer\n<< /Size 30 /Root 1 0 R >>\n%%EOF\n"
        );
        let doc = CosDocument::open(bytes.into_bytes()).expect("it opens");
        DocumentEditor::new(Arc::new(doc))
    }

    /// The configuration's `/ON` and `/OFF`, as reference numbers.
    fn lists(editor: &DocumentEditor) -> (Vec<u32>, Vec<u32>) {
        let catalog = editor.catalog().expect("a catalog");
        let properties = Resolve::resolve_key(editor, &catalog, editor.intern(b"OCProperties"));
        let configuration = Resolve::resolve_key(
            editor,
            properties.as_dict().expect("props"),
            editor.intern(b"D"),
        );
        let configuration = configuration.as_dict().expect("a /D").clone();
        let numbers = |key: &[u8]| -> Vec<u32> {
            editor
                .refs_in(configuration.get(editor.intern(key)))
                .iter()
                .map(|r| r.num)
                .collect()
        };
        (numbers(b"ON"), numbers(b"OFF"))
    }

    #[test]
    fn hiding_a_group_names_it_in_off_and_showing_it_takes_it_out() {
        let mut editor = editor("/OCProperties << /OCGs [10 0 R 11 0 R] /D << >> >>", "");
        assert!(editor.set_layer_visible(ObjRef::new(11, 0), false));
        assert_eq!(lists(&editor), (vec![], vec![11]));
        assert!(editor.set_layer_visible(ObjRef::new(10, 0), false));
        assert_eq!(lists(&editor), (vec![], vec![11, 10]));
        assert!(editor.set_layer_visible(ObjRef::new(11, 0), true));
        assert_eq!(lists(&editor), (vec![], vec![10]));
    }

    /// Under `/BaseState /OFF` showing a group is naming it in `/ON`.
    #[test]
    fn under_base_state_off_showing_a_group_names_it_in_on() {
        let mut editor = editor(
            "/OCProperties << /OCGs [10 0 R 11 0 R] /D 12 0 R >>",
            "12 0 obj\n<< /BaseState /OFF /OFF [10 0 R] >>\nendobj\n",
        );
        assert!(editor.set_layer_visible(ObjRef::new(10, 0), true));
        assert_eq!(lists(&editor), (vec![10], vec![]));
        // The indirect configuration was changed where it lives, and the
        // catalog was not touched.
        assert!(editor.overlay.contains_key(&12));
        assert!(!editor.overlay.contains_key(&1));
    }

    #[test]
    fn a_group_the_catalog_never_listed_is_refused() {
        let mut editor = editor("/OCProperties << /OCGs [10 0 R] /D << >> >>", "");
        assert!(!editor.set_layer_visible(ObjRef::new(11, 0), false));
        assert!(!editor.is_dirty());
        let mut none = editor_without_properties();
        assert!(!none.set_layer_visible(ObjRef::new(10, 0), false));
        assert!(!none.is_dirty());
    }

    fn editor_without_properties() -> DocumentEditor {
        editor("", "")
    }

    /// Groups brought in are listed after the document's own, each shown or
    /// hidden as it was where it came from, and put in the configuration's
    /// order where it has one.
    #[test]
    fn groups_brought_in_are_listed_as_they_were_shown() {
        /// The catalog's entries, and then the numbers `/OCGs`, `/Order`,
        /// `/ON` and `/OFF` hold after two groups were brought in.
        struct Case(&'static str, [&'static [u32]; 4]);
        for Case(entries, [groups, order, on, off]) in [
            Case("", [&[20, 21], &[20, 21], &[], &[21]]),
            Case(
                "/OCProperties << /OCGs [10 0 R] /D << /OFF [10 0 R] >> >>",
                [&[10, 20, 21], &[], &[], &[10, 21]],
            ),
            Case(
                "/OCProperties << /OCGs [10 0 R] /D << /BaseState /OFF /Order [10 0 R] >> >>",
                [&[10, 20, 21], &[10, 20, 21], &[20], &[]],
            ),
        ] {
            let mut editor = editor(entries, "");
            editor.list_layers(&[]);
            assert!(!editor.is_dirty(), "{entries}");
            editor.list_layers(&[(ObjRef::new(20, 0), true), (ObjRef::new(21, 0), false)]);
            assert_eq!(
                lists(&editor),
                (on.to_vec(), off.to_vec()),
                "the states of {entries}"
            );
            let content = editor.optional_content().expect("optional content");
            let numbers = |dict: &Dict, key: &[u8]| -> Vec<u32> {
                let refs = editor.refs_in(dict.get(editor.intern(key)));
                refs.iter().map(|r| r.num).collect()
            };
            assert_eq!(numbers(&content.properties, b"OCGs"), groups, "{entries}");
            assert_eq!(numbers(&content.configuration, b"Order"), order);
            let ordered = content.configuration.get(editor.intern(b"Order")).is_some();
            assert_eq!(ordered, !order.is_empty(), "an order in {entries}");
        }
    }

    /// A list the change empties is removed, since `/OFF []` is a statement
    /// where the absence is not.
    #[test]
    fn an_emptied_list_is_removed_not_written_empty() {
        let mut editor = editor(
            "/OCProperties << /OCGs [10 0 R] /D << /OFF [10 0 R] >> >>",
            "",
        );
        assert!(editor.set_layer_visible(ObjRef::new(10, 0), true));
        let catalog = editor.catalog().expect("a catalog");
        let properties = Resolve::resolve_key(&editor, &catalog, editor.intern(b"OCProperties"));
        let configuration = Resolve::resolve_key(
            &editor,
            properties.as_dict().expect("props"),
            editor.intern(b"D"),
        );
        let configuration = configuration.as_dict().expect("a /D");
        assert!(configuration.get(editor.intern(b"OFF")).is_none());
    }
}
