//! Optional content (8.11) on an existing document: which layers it has, which
//! the default configuration shows, and the layers this editor makes for what it
//! draws. The other configurations, and what else one says, are
//! [`configurations`]'s, and what is in a layer by an entry of its own
//! [`members`]'s.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use super::{without, Applied, DocumentEditor};
use crate::dest::{ActionTarget, LayerChange, LayerState};
use crate::layers::{LayerBase, States};
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object, PdfString};
use crate::resolve::{behind, Resolve};
use crate::text_string::encode_text_string;
use crate::warn::WarningKind;

mod configurations;
mod members;

/// What a layer is for: the entries of its group's usage dictionary (8.11.4.4,
/// Table 102) that say on which occasions it is shown, whatever a reader has
/// it as, and what of a page it is.
///
/// A mark on every print of a document that nobody sees on a screen:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, DocumentEditor, LayerUsage, Object, PageElement,
/// #     PrintElement,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let usage = LayerUsage {
///     view: Some(false),
///     print: Some(true),
///     element: Some(PageElement::Foreground),
///     printed: Some(PrintElement::Watermark),
///     ..LayerUsage::default()
/// };
/// let copy = editor.add_layer("Copy", false, &usage);
/// assert!(editor.is_layer(copy));
/// let of = |entry: &str| editor.object_at(&format!("/Root/OCProperties/OCGs/0/Usage/{entry}"));
/// assert_eq!(of("View/ViewState")?, Object::Name(editor.intern(b"OFF")));
/// assert_eq!(of("Print/PrintState")?, Object::Name(editor.intern(b"ON")));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayerUsage {
    /// Whether it is shown on a screen, or `None` for as the reader has it.
    pub view: Option<bool>,
    /// Whether it is printed.
    pub print: Option<bool>,
    /// Whether it is there when the document is saved in a format without
    /// layers.
    pub export: Option<bool>,
    /// What of a page it is.
    pub element: Option<PageElement>,
    /// What of a print it is.
    pub printed: Option<PrintElement>,
}

/// What of a page a layer is ([`LayerUsage::element`]).
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, DocumentEditor, LayerUsage, Object, PageElement,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let element = Some(PageElement::Background);
/// let paper = editor.add_layer("Paper", true, &LayerUsage { element, ..LayerUsage::default() });
/// let Some(Object::Dict(group)) = editor.get(paper) else {
///     return Err("a layer is a dictionary".into());
/// };
/// let usage = group.get_dict(editor.intern(b"Usage"));
/// assert!(usage.is_some_and(|usage| usage.contains_key(editor.intern(b"PageElement"))));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageElement {
    /// Its header or its footer.
    HeaderFooter,
    /// Something over what it says: a watermark.
    Foreground,
    /// Something under it.
    Background,
    /// A logo.
    Logo,
}

/// What of a print a layer is ([`LayerUsage::printed`]): what one who prints
/// is asked about by name.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, DocumentEditor, LayerUsage, Object, PrintElement,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let marks = LayerUsage {
///     printed: Some(PrintElement::PrintersMarks),
///     ..LayerUsage::default()
/// };
/// editor.add_layer("Marks", true, &marks);
/// let said = editor.object_at("/Root/OCProperties/OCGs/0/Usage/Print/Subtype")?;
/// assert_eq!(said, Object::Name(editor.intern(b"PrintersMarks")));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrintElement {
    /// The overlaps of neighbouring inks.
    Trapping,
    /// Marks for the printer: where to cut, what is in register.
    PrintersMarks,
    /// A watermark.
    Watermark,
}

/// An occasion a layer's usage speaks of: the name `/AS` gives the event, the
/// key of the usage dictionary's entry, and the key of the state in it.
const OCCASIONS: [(&[u8], &[u8]); 3] = [
    (b"View", b"ViewState"),
    (b"Print", b"PrintState"),
    (b"Export", b"ExportState"),
];

/// The catalog's `/OCProperties` (8.11.4.2) and its default configuration,
/// taken out to be changed, each with its own number where it has one.
struct OptionalContent {
    properties_ref: Option<ObjRef>,
    properties: Dict,
    configuration_ref: Option<ObjRef>,
    configuration: Dict,
}

/// A layer of this editor's own: what is in it is seen as it says in every configuration
/// of the document, whatever a reader's user does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum OwnLayer {
    /// Seen nowhere.
    Hidden,
    /// Seen where the page is printed, and nowhere else.
    Print,
    /// Seen everywhere but there.
    Screen,
}

impl OwnLayer {
    /// Every one there is.
    pub(super) const ALL: [OwnLayer; 3] = [OwnLayer::Hidden, OwnLayer::Print, OwnLayer::Screen];

    /// What a reader calls it.
    fn name(self) -> &'static [u8] {
        match self {
            OwnLayer::Hidden => b"Hidden",
            OwnLayer::Print => b"Print only",
            OwnLayer::Screen => b"Screen only",
        }
    }

    /// Whether it is on as a document is opened.
    fn is_on(self) -> bool {
        self == OwnLayer::Screen
    }

    /// The state a print has it in, where that is another.
    fn printed(self) -> Option<&'static [u8]> {
        match self {
            OwnLayer::Hidden => None,
            OwnLayer::Print => Some(b"ON"),
            OwnLayer::Screen => Some(b"OFF"),
        }
    }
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
    /// Of a collection of layers of which one at most is on at a time
    /// (`/RBGroups`, 8.11.4.3), turning one on turns the others off, as a
    /// reader does; turning one off turns nothing on.
    ///
    /// `/AS` (8.11.4.4), which asks a viewer to change states on events such
    /// as printing, is left as it is: it is a statement about those events,
    /// and not about the default this sets.
    ///
    /// [`DocumentEditor::set_layer_visible_in`] does the same in the other
    /// configurations a document may have.
    ///
    /// Returns false, changing nothing, when the document declares no optional
    /// content or when `/OCGs` does not list `group` — a group the catalog
    /// never declared is not one of the document's layers, and 8.11.4.3's
    /// lists only mean anything for the ones it did.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, LayerUsage, Object};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let usage = LayerUsage::default();
    /// let texts = ["English", "Deutsch"].map(|name| editor.add_layer(name, false, &usage));
    /// // One of the two at a time.
    /// assert!(editor.set_radio_layers(None, Some(&[texts.to_vec()])));
    /// assert!(editor.set_layer_visible(texts[0], true));
    /// assert!(editor.set_layer_visible(texts[1], true));
    /// let off = editor.object_at("/Root/OCProperties/D/OFF")?;
    /// assert_eq!(off, Object::Array(vec![Object::Ref(texts[0])]));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_layer_visible(&mut self, group: ObjRef, visible: bool) -> bool {
        let _entry = self.enter("set_layer_visible");
        self.set_layer_visible_in(None, group, visible)
    }

    /// Sets the states of layers as a set-OCG-state action does (12.6.4.12): `changes` one
    /// after the other, each from what those before it left, and written as
    /// [`DocumentEditor::set_layer_visible`] writes one, to the default configuration.
    ///
    /// With `preserve_radio` a layer that is shown hides the others of each collection of
    /// `/RBGroups` that it is in (8.11.4.3 Table 101): "if a group is set to ON (either by ON
    /// or Toggle) during processing of the State array, any other groups belonging to the same
    /// radio-button group shall be turned OFF". One that is hidden has no effect on the rest,
    /// and neither has one that `/OCGs` does not list, which is missing. `/Locked` is no
    /// matter here: it is what a user cannot change by the interface.
    pub(super) fn set_layer_states(
        &mut self,
        changes: &[LayerChange],
        preserve_radio: bool,
    ) -> Applied {
        let mut applied = Applied::default();
        let (mut listed, mut before) = (Vec::new(), HashMap::new());
        let mut radio = RadioGroups::default();
        if let Some(content) = self.optional_content() {
            listed = self.refs_in(content.properties.get(self.intern(b"OCGs")));
            // There is nothing before it that `/Unchanged` could leave.
            let shown = self.states_in(&content.configuration).shown();
            let shown = listed
                .iter()
                .map(|group| (*group, shown.has_on(*group, true)));
            before = shown.collect();
            if preserve_radio {
                let collections = self.collections_in(&content.configuration);
                radio = RadioGroups::of(collections.unwrap_or_default(), &before);
            }
        }
        let mut states = before.clone();
        let mut unknown = HashSet::new();
        for change in changes {
            let Some(is_shown) = states.get(&change.layer).copied() else {
                if unknown.insert(change.layer) {
                    applied.missing.push(ActionTarget::Object(change.layer));
                }
                continue;
            };
            let shows = match change.to {
                LayerState::On => true,
                LayerState::Off => false,
                LayerState::Toggle => !is_shown,
            };
            if shows && !radio.hide_others(change.layer, &mut states) {
                self.doc.warn_once(None, WarningKind::ActionsTruncated);
                break;
            }
            states.insert(change.layer, shows);
        }

        // Each once, though `/OCGs` lists it again.
        let is_other = |group: &ObjRef| {
            let was = before.remove(group);
            was.is_some() && was.as_ref() != states.get(group)
        };
        applied.changed = listed.into_iter().filter(is_other).collect();
        let states: Vec<_> = applied
            .changed
            .iter()
            .map(|group| (*group, states[group]))
            .collect();
        if !states.is_empty() {
            self.change_configuration(None, |editor, _, configuration| {
                editor.show(configuration, &states);
                true
            });
        }
        applied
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
        self.show(&mut content.configuration, groups);
        self.put_optional_content(content);
    }

    /// Adds a layer: an optional content group named `name`, listed after the
    /// ones the document has, shown by its default configuration or hidden as
    /// `visible` says. Returns the group, which is what the `/OC` of a form,
    /// an image or an annotation names (8.11.3.3), as
    /// [`DocumentEditor::set_layer_of`] has it.
    ///
    /// What `usage` says of an occasion the configuration's `/AS` asks a
    /// reader to follow by itself (8.11.4.4): a layer that is not printed goes
    /// when the document is printed and comes back after it.
    ///
    /// ISO 19005-1 allows no layer in a document that conforms to it, and
    /// 19005-2 and 19005-3 none with an occasion (6.9); this adds what it is
    /// asked for.
    ///
    /// A frame round a page in a layer that is hidden until a reader's user asks for it:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, Dict, DocumentBuilder, DocumentEditor, FormXObject, LayerUsage,
    /// #     StampPlacement,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let frame = FormXObject {
    /// #     bbox: [0.0, 0.0, 200.0, 100.0],
    /// #     matrix: None,
    /// #     group: None,
    /// #     content: b"5 5 190 90 re S",
    /// # };
    /// let frame = editor.add_form(&frame, Dict::new()).ok_or("not a form")?;
    /// let layer = editor.add_layer("Frame", false, &LayerUsage::default());
    /// assert!(editor.set_layer_of(frame, Some(layer)));
    /// editor.stamp(0, frame, StampPlacement::Over).ok_or("no page")?;
    ///
    /// // Out of the document's layers again, which has the frame shown to everybody.
    /// assert!(editor.remove_layer(layer));
    /// assert!(!editor.is_layer(layer));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn add_layer(&mut self, name: &str, visible: bool, usage: &LayerUsage) -> ObjRef {
        let _entry = self.enter("add_layer");
        let mut group = Dict::new();
        group.insert(Name::TYPE, Object::Name(self.intern(b"OCG")));
        let name = encode_text_string(name, self.text_version());
        group.insert(self.intern(b"Name"), Object::String(name));
        let states = [usage.view, usage.print, usage.export];
        let printed = usage.printed.map(|printed| match printed {
            PrintElement::Trapping => &b"Trapping"[..],
            PrintElement::PrintersMarks => b"PrintersMarks",
            PrintElement::Watermark => b"Watermark",
        });
        let element = usage.element.map(|element| match element {
            PageElement::HeaderFooter => &b"HF"[..],
            PageElement::Foreground => b"FG",
            PageElement::Background => b"BG",
            PageElement::Logo => b"L",
        });
        let mut entries = Dict::new();
        let mut entry = |occasion: &[u8], kind: Option<&[u8]>, state: Option<(&[u8], bool)>| {
            let mut entry = Dict::new();
            if let Some(kind) = kind {
                entry.insert(self.intern(b"Subtype"), Object::Name(self.intern(kind)));
            }
            if let Some((key, on)) = state {
                let state = self.intern(if on { b"ON" } else { b"OFF" });
                entry.insert(self.intern(key), Object::Name(state));
            }
            if !entry.is_empty() {
                entries.insert(self.intern(occasion), Object::Dict(entry));
            }
        };
        for ((occasion, key), state) in OCCASIONS.into_iter().zip(states) {
            let kind = printed.filter(|_| occasion == b"Print");
            entry(occasion, kind, state.map(|on| (key, on)));
        }
        entry(b"PageElement", element, None);
        if !entries.is_empty() {
            group.insert(self.intern(b"Usage"), Object::Dict(entries));
        }
        let reference = self.allocate();
        self.put(reference, Object::Dict(group));
        self.list_layers(&[(reference, visible)]);
        if let Some(mut content) = self.optional_content() {
            for ((occasion, _), state) in OCCASIONS.into_iter().zip(states) {
                if state.is_some() {
                    self.follow(&mut content.configuration, occasion, reference);
                }
            }
            if states.iter().any(Option::is_some) {
                self.put_optional_content(content);
            }
        }
        reference
    }

    /// Has `configuration`'s `/AS` give `group` the state its usage says for
    /// `occasion` (8.11.4.4, Table 103): with the groups it does so for
    /// already, or in an entry of its own.
    fn follow(&mut self, configuration: &mut Dict, occasion: &[u8], group: ObjRef) {
        let key = self.intern(b"AS");
        let had = Resolve::resolve_key(self, configuration, key);
        let mut entries = had.as_array().unwrap_or_default().to_vec();
        let occasion = self.intern(occasion);
        let (event, category) = (self.intern(b"Event"), self.intern(b"Category"));
        let groups = self.intern(b"OCGs");
        let joined = entries.iter().position(|entry| {
            let entry = Resolve::resolve(self, entry);
            entry.as_dict().is_some_and(|entry| {
                let categories = Resolve::resolve_key(self, entry, category);
                Resolve::resolve_key(self, entry, event).as_name() == Some(occasion)
                    && categories.as_array() == Some(&[Object::Name(occasion)][..])
            })
        });
        let had = joined.and_then(|at| self.dict_at(entries.get(at)));
        let (reference, mut entry) = had.unwrap_or_default();
        let mut listed = self.refs_in(entry.get(groups));
        listed.push(group);
        entry.insert(event, Object::Name(occasion));
        entry.insert(groups, list(listed));
        entry.insert(category, Object::Array(vec![Object::Name(occasion)]));
        match (reference, joined.and_then(|at| entries.get_mut(at))) {
            (Some(reference), _) => return self.put(reference, Object::Dict(entry)),
            (None, Some(joined)) => *joined = Object::Dict(entry),
            (None, None) => entries.push(Object::Dict(entry)),
        }
        configuration.insert(key, Object::Array(entries));
    }

    /// Takes the layer whose group is `group` out of the document's layers and
    /// out of every configuration it has. A document whose last layer it was
    /// has no `/OCProperties` any more.
    ///
    /// What is drawn in the layer stays where it is, and is shown from now on:
    /// a group that is not listed hides nothing. The group itself stays too,
    /// for what names it ([`DocumentEditor::delete_unreached`] deletes it
    /// where nothing does).
    ///
    /// Returns false, changing nothing, where the document has no such layer.
    pub fn remove_layer(&mut self, group: ObjRef) -> bool {
        let _entry = self.enter("remove_layer");
        let Some(mut content) = self.optional_content() else {
            return false;
        };
        let groups = self.intern(b"OCGs");
        let mut listed = self.refs_in(content.properties.get(groups));
        if !listed.contains(&group) {
            return false;
        }
        listed.retain(|listed| *listed != group);
        if listed.is_empty() {
            let key = self.intern(b"OCProperties");
            let dropped = [content.properties_ref, content.configuration_ref];
            let dropped: Vec<ObjRef> = dropped.into_iter().flatten().collect();
            let done = self.update_catalog(|catalog| *catalog = without(catalog, key));
            self.delete_unreached(&dropped);
            return done;
        }
        content.properties.insert(groups, list(listed));
        let mut from = Unlisting {
            group,
            met: HashMap::new(),
            gone: Vec::new(),
        };
        content.configuration = self.without_layer(&content.configuration, &mut from);
        let key = self.intern(b"Configs");
        let others = Resolve::resolve_key(self, &content.properties, key);
        if let Some(others) = others.as_array() {
            let mut left = Vec::with_capacity(others.len());
            for other in others {
                let Some((reference, configuration)) = self.dict_at(Some(other)) else {
                    left.push(other.clone());
                    continue;
                };
                let configuration = Object::Dict(self.without_layer(&configuration, &mut from));
                match reference {
                    Some(reference) => {
                        self.put(reference, configuration);
                        left.push(other.clone());
                    }
                    None => left.push(configuration),
                }
            }
            content.properties.insert(key, Object::Array(left));
        }
        let done = self.put_optional_content(content);
        self.delete_unreached(&from.gone);
        done
    }

    /// `configuration` with nothing in it that names the group (Table 101): a
    /// list with no other in it goes, but for `/Order`, without which a reader
    /// lists what it will.
    fn without_layer(&mut self, configuration: &Dict, from: &mut Unlisting) -> Dict {
        let listing: [&[u8]; 4] = [b"ON", b"OFF", b"Locked", b"RBGroups"];
        let listing = listing.map(|key| self.intern(key));
        let (order, follows) = (self.intern(b"Order"), self.intern(b"AS"));
        let mut left = Dict::new();
        for (key, value) in configuration.iter() {
            let kept = if listing.contains(key) {
                self.list_without(value, from, 0)
            } else if *key == order {
                let kept = self.list_without(value, from, 0);
                Some(kept.unwrap_or_else(|| list(Vec::new())))
            } else if *key == follows {
                self.follows_without(value, from)
            } else {
                Some(value.clone())
            };
            if let Some(kept) = kept {
                left.insert(*key, kept);
            }
        }
        left
    }

    /// The array `value`, or whatever it is, without the group in it or in an
    /// array it holds, each array changed where it lives; `None` where that
    /// leaves none that names a group.
    fn list_without(&mut self, value: &Object, from: &mut Unlisting, depth: u32) -> Option<Object> {
        let (own, members) = match value {
            Object::Ref(reference) if *reference == from.group => return None,
            Object::Ref(reference) => {
                if let Some(stays) = from.met.get(reference) {
                    return stays.then(|| value.clone());
                }
                // Until it is known to go: where arrays name one another in a
                // circle, it is met again within itself.
                from.met.insert(*reference, true);
                let (members, at) = self.list_in(Some(value));
                (at.map(|at| (*reference, at)), members)
            }
            Object::Array(members) => (None, members.clone()),
            _ => return Some(value.clone()),
        };
        if depth >= MAX_NESTED {
            return Some(value.clone());
        }
        let mut left = Vec::with_capacity(members.len());
        for member in &members {
            left.extend(self.list_without(member, from, depth + 1));
        }
        if left == members {
            return Some(value.clone());
        }
        // A list in `/Order` may start with a text, the name of the rest of
        // it, which is no layer by itself.
        let is_text = |member: &Object| behind(self, member, |member| member.as_string().is_some());
        let names = !left.iter().all(is_text);
        match (names, own) {
            (true, None) => Some(Object::Array(left)),
            (true, Some((_, at))) => {
                self.put(at, Object::Array(left));
                Some(value.clone())
            }
            (false, None) => None,
            (false, Some((reference, _))) => {
                from.met.insert(reference, false);
                from.gone.push(reference);
                None
            }
        }
    }

    /// `/AS`, the array `value`, without the group in any of its entries, each
    /// changed where it lives; an entry with no other goes, and `/AS` with its
    /// last.
    fn follows_without(&mut self, value: &Object, from: &mut Unlisting) -> Option<Object> {
        let resolved = Resolve::resolve(self, value);
        let entries = resolved.as_array()?;
        let groups = self.intern(b"OCGs");
        let mut left = Vec::with_capacity(entries.len());
        for entry in entries {
            let Some((reference, mut dict)) = self.dict_at(Some(entry)) else {
                left.push(entry.clone());
                continue;
            };
            let mut listed = self.refs_in(dict.get(groups));
            if !listed.contains(&from.group) {
                left.push(entry.clone());
                continue;
            }
            listed.retain(|listed| *listed != from.group);
            if listed.is_empty() {
                from.gone.extend(reference);
                continue;
            }
            dict.insert(groups, list(listed));
            match reference {
                Some(reference) => {
                    self.put(reference, Object::Dict(dict));
                    left.push(entry.clone());
                }
                None => left.push(Object::Dict(dict)),
            }
        }
        if left == entries {
            return Some(value.clone());
        }
        from.gone.extend(value.as_objref());
        (!left.is_empty()).then_some(Object::Array(left))
    }

    /// Makes `configuration` show each of `groups` or hide it, as its flag
    /// says, by `/BaseState` and the exceptions to it.
    fn show(&self, configuration: &mut Dict, groups: &[(ObjRef, bool)]) {
        let States {
            base,
            mut on,
            mut off,
        } = self.states_in(configuration);
        let turned = crate::sort::set(groups.iter().map(|(group, _)| *group));
        on.retain(|group| !turned.contains(group));
        off.retain(|group| !turned.contains(group));
        for (group, visible) in groups {
            match visible {
                true if base != LayerBase::On => on.push(*group),
                false if base != LayerBase::Off => off.push(*group),
                _ => {}
            }
        }
        for (key, groups) in [(&b"ON"[..], on), (b"OFF", off)] {
            let key = self.intern(key);
            if groups.is_empty() {
                *configuration = without(configuration, key);
            } else {
                configuration.insert(key, list(groups));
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
        self.put_properties(properties_ref, properties)
    }

    /// Writes the catalog's `/OCProperties` back where it lives, at `at` where
    /// that is an object of its own.
    fn put_properties(&mut self, at: Option<ObjRef>, properties: Dict) -> bool {
        match at {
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

    /// A group that is `layer`: the one this editor made for that, where it is still so,
    /// or a number for another, which [`DocumentEditor::make_own_layer`] makes one.
    pub(super) fn own_layer(&mut self, layer: OwnLayer) -> ObjRef {
        let made = self.drawings.layers.get(&layer).copied();
        made.filter(|group| self.is_as_made(layer, *group))
            .unwrap_or_else(|| {
                Arc::make_mut(&mut self.drawings.layers).remove(&layer);
                self.allocate()
            })
    }

    /// Whether the document's default configuration has `group`, which it lists, as
    /// `layer` is.
    fn is_as_made(&self, layer: OwnLayer, group: ObjRef) -> bool {
        let catalog = self.catalog().unwrap_or_default();
        let properties = Resolve::resolve_key(self, &catalog, self.intern(b"OCProperties"));
        let Some(properties) = properties.as_dict() else {
            return false;
        };
        let configuration = Resolve::resolve_key(self, properties, self.intern(b"D"));
        let Some(configuration) = configuration.as_dict() else {
            return false;
        };
        let named = |dict: &Dict, key: &[u8]| {
            let named = self.refs_in(dict.get(self.intern(key)));
            named.contains(&group)
        };
        let is_on = (self.is_base_on(configuration) || named(configuration, b"ON"))
            && !named(configuration, b"OFF");
        let told = Resolve::resolve_key(self, configuration, self.intern(b"AS"));
        let is_told = told.as_array().unwrap_or_default().iter().any(|entry| {
            let entry = Resolve::resolve(self, entry);
            entry.as_dict().is_some_and(|entry| named(entry, b"OCGs"))
        });
        named(properties, b"OCGs") && is_on == layer.is_on() && is_told == layer.printed().is_some()
    }

    /// Whether `configuration` has a group on that neither of its lists names
    /// (Table 101).
    fn is_base_on(&self, configuration: &Dict) -> bool {
        let base = Resolve::resolve_key(self, configuration, self.intern(b"BaseState"));
        let base = base.as_name().and_then(|base| self.doc.name_bytes(base));
        base.is_none_or(|base| base.as_ref() == b"ON")
    }

    /// Makes `group`, which [`DocumentEditor::own_layer`] gave, a group that every
    /// configuration of the document has as `layer` is: on or off, locked, so that a
    /// reader's user cannot turn it (8.11.4.3), and where a print has it otherwise turned
    /// for that by an `/AS` entry (8.11.4.4), as the group's `/Usage` says. None of them
    /// has it in its `/Order`, which is what a reader lists its layers by, and it has the
    /// intents of all of them, since a group counts in a configuration only where they
    /// have one in common (8.11.2.3).
    ///
    /// Returns false, changing nothing, where the document has no catalog.
    pub(super) fn make_own_layer(&mut self, layer: OwnLayer, group: ObjRef) -> bool {
        if self.drawings.layers.get(&layer) == Some(&group) {
            return true;
        }
        let Some(catalog) = self.catalog() else {
            return false;
        };
        let key = self.intern(b"OCProperties");
        let (at, mut properties) = self.dict_at(catalog.get(key)).unwrap_or_default();
        let all = self.intern(b"OCGs");
        let listed = Resolve::resolve_key(self, &properties, all);
        let mut listed = listed
            .as_array()
            .map(<[Object]>::to_vec)
            .unwrap_or_default();
        listed.push(Object::Ref(group));
        properties.insert(all, Object::Array(listed));

        let mut making = Making {
            layer,
            group,
            done: BTreeSet::new(),
            intents: BTreeSet::from([b"View".to_vec()]),
        };
        let key_of_default = self.intern(b"D");
        let default = properties.get(key_of_default).cloned();
        if let Some(default) = self.settle_layer(default.as_ref(), &mut making) {
            properties.insert(key_of_default, default);
        }
        let key_of_others = self.intern(b"Configs");
        let others = Resolve::resolve_key(self, &properties, key_of_others);
        if let Some(others) = others.as_array() {
            let mut others = others.to_vec();
            for other in &mut others {
                if self.dict_at(Some(other)).is_some() {
                    if let Some(now) = self.settle_layer(Some(other), &mut making) {
                        *other = now;
                    }
                }
            }
            properties.insert(key_of_others, Object::Array(others));
        }

        let mut dict = Dict::from_iter([
            (Name::TYPE, Object::Name(self.intern(b"OCG"))),
            (
                self.intern(b"Name"),
                Object::String(PdfString::literal(layer.name().to_vec())),
            ),
        ]);
        if let Some(state) = layer.printed() {
            let state = Object::Name(self.intern(state));
            let print = Dict::from_iter([(self.intern(b"PrintState"), state)]);
            let usage = Dict::from_iter([(self.intern(b"Print"), Object::Dict(print))]);
            dict.insert(self.intern(b"Usage"), Object::Dict(usage));
        }
        if making.intents.len() > 1 {
            let intents = making.intents.iter();
            let intents = intents.map(|intent| Object::Name(self.intern(intent)));
            dict.insert(self.intern(b"Intent"), Object::Array(intents.collect()));
        }
        self.put(group, Object::Dict(dict));
        match at {
            Some(at) => self.put(at, Object::Dict(properties)),
            None => {
                self.update_catalog(|catalog| {
                    catalog.insert(key, Object::Dict(properties));
                });
            }
        }
        Arc::make_mut(&mut self.drawings.layers).insert(layer, group);
        true
    }

    /// Has the configuration `value` have the group of `making` as its layer is. One that
    /// is an object of its own is changed where it is, and so is a list of it that is; the
    /// one that takes the place of any other is returned.
    fn settle_layer(&mut self, value: Option<&Object>, making: &mut Making) -> Option<Object> {
        let (at, mut configuration) = self.dict_at(value).unwrap_or_default();
        if at.is_some_and(|at| !making.done.insert(at)) {
            return None;
        }
        let intents = Resolve::resolve_key(self, &configuration, self.intern(b"Intent"));
        let intents = match &*intents {
            Object::Array(intents) => {
                let named = |intent: &Object| behind(self, intent, Object::as_name);
                intents.iter().filter_map(named).collect()
            }
            intent => Vec::from_iter(intent.as_name()),
        };
        let intents = intents
            .into_iter()
            .filter_map(|name| self.doc.name_bytes(name));
        making.intents.extend(intents.map(|intent| intent.to_vec()));
        let group = Object::Ref(making.group);
        let state = match making.layer.is_on() {
            true => (!self.is_base_on(&configuration)).then_some(&b"ON"[..]),
            false => Some(&b"OFF"[..]),
        };
        let mut lists: Vec<(&[u8], Object)> = Vec::from_iter(state.map(|key| (key, group.clone())));
        lists.push((b"Locked", group.clone()));
        if making.layer.printed().is_some() {
            let print = Object::Name(self.intern(b"Print"));
            let told = Dict::from_iter([
                (self.intern(b"Event"), print.clone()),
                (self.intern(b"Category"), Object::Array(vec![print])),
                (self.intern(b"OCGs"), Object::Array(vec![group])),
            ]);
            lists.push((b"AS", Object::Dict(told)));
        }
        for (key, entry) in lists {
            let key = self.intern(key);
            let list = configuration.get(key);
            let own = list
                .and_then(Object::as_objref)
                .and_then(|r| self.object_behind(r));
            let own = own.filter(|(_, list)| list.as_array().is_some());
            let list = match &own {
                Some((_, list)) => list.as_array(),
                None => list.and_then(Object::as_array),
            };
            let mut list = list.map(<[Object]>::to_vec).unwrap_or_default();
            list.push(entry);
            match own {
                Some((own, _)) if !making.done.insert(own) => {}
                Some((own, _)) => self.put(own, Object::Array(list)),
                None => {
                    configuration.insert(key, Object::Array(list));
                }
            }
        }
        match at {
            Some(at) => {
                self.put(at, Object::Dict(configuration));
                None
            }
            None => Some(Object::Dict(configuration)),
        }
    }

    /// A dictionary value as this editor has it, and its own number when it
    /// is indirect.
    fn dict_at(&self, value: Option<&Object>) -> Option<(Option<ObjRef>, Dict)> {
        self.dictionary_of(value?)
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

/// How deep the arrays of an `/Order` are read (8.11.4.3): one nested deeper
/// is left as it is.
const MAX_NESTED: u32 = 16;

/// How often, in all, the changes of one action look at a collection of `/RBGroups`: each
/// that shows a layer looks at every one that the layer is in. The changes past that are
/// not made, which [`WarningKind::ActionsTruncated`] says.
const MAX_RADIO_TURNS: usize = 1 << 24;

/// The collections of `/RBGroups`, of which one layer is shown at a time (Table 101).
#[derive(Default)]
struct RadioGroups {
    /// Of each collection, all of its groups that may be shown: once one is shown through
    /// it, that one alone.
    shown: Vec<Vec<ObjRef>>,
    /// Which of the collections each group is in.
    of: HashMap<ObjRef, Vec<usize>>,
    /// How often one may still be looked at.
    turns: usize,
}

impl RadioGroups {
    /// The `collections`, of layers that are as `states` has them.
    fn of(collections: Vec<Vec<ObjRef>>, states: &HashMap<ObjRef, bool>) -> RadioGroups {
        let mut radio = RadioGroups {
            turns: MAX_RADIO_TURNS,
            ..RadioGroups::default()
        };
        for mut collection in collections {
            for group in &collection {
                let within = radio.of.entry(*group).or_default();
                within.push(radio.shown.len());
            }
            collection.retain(|group| states.get(group) == Some(&true));
            radio.shown.push(collection);
        }
        radio
    }

    /// Turns off, in `states`, the others of each collection that `group` is in, as `group`
    /// is turned on. False, turning none, where the collections have been looked at as often
    /// as they may be.
    fn hide_others(&mut self, group: ObjRef, states: &mut HashMap<ObjRef, bool>) -> bool {
        let Some(collections) = self.of.get(&group) else {
            return true;
        };
        let Some(left) = self.turns.checked_sub(collections.len()) else {
            return false;
        };
        self.turns = left;
        for collection in collections {
            let shown = &mut self.shown[*collection];
            for other in shown.drain(..).filter(|other| *other != group) {
                states.insert(other, false);
            }
            shown.push(group);
        }
        true
    }
}

/// A group being taken out of the lists of a document's configurations.
struct Unlisting {
    group: ObjRef,
    /// The references met in them, each looked at once: whether what it names
    /// is still to be listed.
    met: HashMap<ObjRef, bool>,
    /// The objects that were lists of this group alone.
    gone: Vec<ObjRef>,
}

fn list(groups: Vec<ObjRef>) -> Object {
    Object::Array(groups.into_iter().map(Object::Ref).collect())
}

/// A group that is being made a layer in every configuration of a document.
struct Making {
    layer: OwnLayer,
    group: ObjRef,
    /// The configurations, and the lists of them, that have it.
    done: BTreeSet<ObjRef>,
    /// The intents of the configurations, and its own.
    intents: BTreeSet<Vec<u8>>,
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::doc::CosDocument;

    pub(super) fn editor(properties: &str, extra: &str) -> DocumentEditor {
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

    /// What an action makes of the layers: which it changes, which it names that are none,
    /// and the default configuration's `/ON` and `/OFF` after it.
    fn set(editor: &mut DocumentEditor, changes: &[(u32, LayerState)], radio: bool) -> Told {
        let changes = changes.iter().map(|(layer, to)| LayerChange {
            layer: ObjRef::new(*layer, 0),
            to: *to,
        });
        let applied = editor.set_layer_states(&changes.collect::<Vec<_>>(), radio);
        assert!(applied.skipped.is_empty());
        let changed = applied.changed.iter().map(|group| group.num).collect();
        let missing = applied.missing.into_iter().map(|target| match target {
            ActionTarget::Object(group) => group.num,
            ActionTarget::Field(name) => panic!("{name} is no layer"),
        });
        (changed, missing.collect(), lists(editor))
    }

    type Told = (Vec<u32>, Vec<u32>, (Vec<u32>, Vec<u32>));

    /// 12.6.4.12: the states are set one after the other, a toggle from what those before it
    /// left, whatever `/BaseState` the exceptions are to.
    #[test]
    fn layers_are_set_one_after_the_other() {
        use LayerState::{Off, On, Toggle};

        let groups = "/OCGs [10 0 R 11 0 R 12 0 R 11 0 R]";
        let more = "12 0 obj\n<< /Type /OCG /Name (C) >>\nendobj\n";
        let mut shown = editor(
            &format!("/OCProperties << {groups} /D << /ON [11 0 R] /OFF [11 0 R 12 0 R] >> >>"),
            more,
        );
        let changes = [
            (11, Toggle),
            (12, Toggle),
            (12, Toggle),
            (10, Off),
            (3, On),
            (3, Off),
        ];
        let told = set(&mut shown, &changes, true);
        assert_eq!(told, (vec![10, 11], vec![3], (vec![], vec![12, 10])));

        let mut hidden = editor(
            &format!("/OCProperties << {groups} /D 13 0 R >>"),
            &format!("{more}13 0 obj\n<< /BaseState /OFF /ON [11 0 R] >>\nendobj\n"),
        );
        let told = set(&mut hidden, &[(10, Toggle), (11, Off), (12, Off)], true);
        assert_eq!(told, (vec![10, 11], vec![], (vec![10], vec![])));

        // What is set as it is changes nothing, and a document without layers has none.
        let mut as_it_is = editor(&format!("/OCProperties << {groups} >>"), more);
        let told = as_it_is.set_layer_states(&[], true);
        assert_eq!(told, Applied::default());
        let on = [LayerChange {
            layer: ObjRef::new(10, 0),
            to: On,
        }];
        assert_eq!(as_it_is.set_layer_states(&on, true), Applied::default());
        assert!(!as_it_is.is_dirty());
        let mut none = editor("", "");
        let told = none.set_layer_states(&[on[0], on[0]], true);
        assert_eq!(told.missing, [ActionTarget::Object(ObjRef::new(10, 0))]);
        assert!(!none.is_dirty());
    }

    /// 12.6.4.12 Table 213, `/PreserveRB`: one that is shown hides the others of each
    /// collection that it is in, whether they are listed there directly or by reference, and
    /// one that is hidden shows none.
    #[test]
    fn a_layer_that_is_shown_hides_the_others_of_its_radio_groups() {
        use LayerState::{Off, On, Toggle};

        let new = || {
            editor(
                "/OCProperties << /OCGs [10 0 R 11 0 R 12 0 R 13 0 R] /D << /OFF [12 0 R 13 0 R] \
                 /RBGroups [[10 0 R 11 0 R 12 0 R 9 0 R] 14 0 R /None [11 0 R] ] >> >>",
                "12 0 obj\n<< /Type /OCG /Name (C) >>\nendobj\n\
                 13 0 obj\n<< /Type /OCG /Name (D) >>\nendobj\n\
                 14 0 obj\n[13 0 R 10 0 R]\nendobj\n",
            )
        };
        let off = |changes: &[(u32, LayerState)], radio| set(&mut new(), changes, radio).2 .1;
        assert_eq!(off(&[(12, On)], true), [13, 10, 11]);
        assert_eq!(off(&[(12, On)], false), [13]);
        // Both that `/D` shows of one collection, until one of them is set.
        assert_eq!(off(&[(10, On)], true), [12, 13, 11]);
        assert_eq!(off(&[(13, Toggle)], true), [12, 10]);
        assert_eq!(off(&[(13, On), (12, On)], true), [10, 11]);
        assert_eq!(off(&[(13, On), (12, On), (10, Toggle)], true), [12, 13, 11]);
        assert_eq!(off(&[(10, Off), (11, Off)], true), [12, 13, 10, 11]);
        assert_eq!(
            off(&[(9, On)], true),
            [12, 13],
            "one that is no layer hides none"
        );
    }

    /// Any number of changes may show a layer that is in any number of collections.
    #[test]
    fn the_radio_groups_are_looked_at_so_often() {
        let group = |number| ObjRef::new(number, 0);
        let mut states = HashMap::from([(group(10), true), (group(11), true)]);
        let mut radio = RadioGroups {
            shown: vec![vec![group(10), group(11)]; 3],
            of: HashMap::from([(group(10), vec![0, 1, 2]), (group(11), vec![0, 1, 2])]),
            turns: 7,
        };
        assert!(radio.hide_others(group(10), &mut states));
        assert!(!states[&group(11)]);
        states.insert(group(11), true);
        assert!(radio.hide_others(group(11), &mut states));
        assert!(!states[&group(10)]);
        assert!(radio.hide_others(group(12), &mut states), "it is in none");
        assert!(!radio.hide_others(group(10), &mut states));
        assert!(states[&group(11)], "nothing is done by halves");

        let entries = "14 0 R ".repeat(3);
        let editor = editor(
            &format!("/OCProperties << /OCGs [10 0 R 11 0 R] /D << /RBGroups [{entries}] >> >>"),
            "14 0 obj\n[10 0 R 11 0 R]\nendobj\n",
        );
        let content = editor.optional_content().expect("layers");
        let listed = [group(10), group(11)];
        let collections = editor.collections_in(&content.configuration);
        let radio = RadioGroups::of(
            collections.unwrap(),
            &listed.map(|group| (group, true)).into(),
        );
        assert_eq!(radio.shown, vec![listed.to_vec(); 3]);
        assert_eq!(radio.of[&group(11)], [0, 1, 2]);
        assert_eq!(radio.turns, MAX_RADIO_TURNS);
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

    /// A layer of this editor's own is seen as it says in each configuration there is,
    /// whatever that has groups it does not name, and nobody can turn it; where it is not
    /// so any longer, another is made.
    #[test]
    fn a_layer_of_the_editor_s_own_is_so_in_every_configuration() {
        for (layer, name, usage) in [
            (OwnLayer::Hidden, "Hidden", None),
            (OwnLayer::Print, "Print only", Some("ON")),
            (OwnLayer::Screen, "Screen only", Some("OFF")),
        ] {
            let mut editor = editor(
                "/OCProperties << /OCGs [10 0 R 11 0 R] /D << /Order [10 0 R] /AS 13 0 R >> \
                 /Configs [<< /BaseState /OFF /ON [10 0 R] >> << /BaseState /Unchanged >> \
                 12 0 R] >>",
                "12 0 obj\n<< /Intent /Design /Locked [10 0 R] >>\nendobj\n\
                 13 0 obj\n[<< /Event /View /Category [/View] /OCGs [10 0 R] >>]\nendobj\n",
            );
            let group = editor.own_layer(layer);
            assert!(editor.make_own_layer(layer, group));
            assert_eq!(editor.own_layer(layer), group, "it is the one that is made");
            assert!(editor.make_own_layer(layer, group));

            let text = |editor: &DocumentEditor, value: Option<&Object>| {
                let value = value.map(|value| Resolve::resolve(editor, value));
                let mut text = Vec::new();
                if let Some(value) = value {
                    crate::write::write_object(&mut text, &value, editor.doc.names_table());
                }
                String::from_utf8(text).expect("text")
            };
            let (_, made) = editor.dictionary_at(group).expect("the group");
            assert_eq!(text(&editor, made.get(Name::TYPE)), "/OCG");
            assert_eq!(
                text(&editor, made.get(editor.intern(b"Name"))),
                format!("({name})")
            );
            let says = usage.map(|state| format!("<</Print <</PrintState /{state}>>>>"));
            let told = text(&editor, made.get(editor.intern(b"Usage")));
            assert_eq!(told, says.unwrap_or_default());

            let catalog = editor.catalog().expect("a catalog");
            let properties = editor.intern(b"OCProperties");
            let properties = Resolve::resolve_key(&editor, &catalog, properties);
            let properties = properties.as_dict().expect("the properties");
            let configs = Resolve::resolve_key(&editor, properties, editor.intern(b"Configs"));
            let default = properties.get(editor.intern(b"D")).cloned();
            let all = default.into_iter();
            let all = all.chain(configs.as_array().expect("a list").iter().cloned());
            for (at, configuration) in all.enumerate() {
                let configuration = Resolve::resolve(&editor, &configuration);
                let configuration = configuration.as_dict().expect("a configuration");
                let named = |key: &[u8]| {
                    let named = editor.refs_in(configuration.get(editor.intern(key)));
                    named.contains(&group)
                };
                let is_on = layer == OwnLayer::Screen;
                // The second and the third have what they do not name off, or as it was.
                assert_eq!(
                    named(b"ON"),
                    is_on && matches!(at, 1 | 2),
                    "{layer:?}, {at}"
                );
                assert_eq!(named(b"OFF"), !is_on, "{layer:?}, {at}");
                assert!(named(b"Locked") && !named(b"Order"), "{layer:?}, {at}");
                let told = Resolve::resolve_key(&editor, configuration, editor.intern(b"AS"));
                let told = told.as_array().unwrap_or_default();
                let own = told.last().filter(|_| usage.is_some());
                let expected = own.map(|_| {
                    let num = group.num;
                    format!("<</Event /Print/Category [/Print]/OCGs [{num} 0 R]>>")
                });
                assert_eq!(text(&editor, own), expected.unwrap_or_default());
                let others = usize::from(at == 0);
                assert_eq!(told.len(), others + usize::from(usage.is_some()));
            }

            assert!(editor.set_layer_visible(group, layer != OwnLayer::Screen));
            assert_ne!(editor.own_layer(layer), group, "it is no such layer now");
        }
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

    /// The catalog's `/OCProperties` with everything it reaches written out in
    /// its place, but for the groups; and the objects the editor has.
    pub(super) fn stated(editor: &DocumentEditor) -> String {
        fn direct(editor: &DocumentEditor, value: &Object, depth: u32) -> Object {
            if let Object::Ref(r) = value {
                let object = editor.get(*r).unwrap_or(Object::Null);
                let group = object.as_dict().is_some_and(|dict| {
                    dict.get_name(Name::TYPE) == Some(editor.intern(b"OCG")) || depth > 6
                });
                return match group || object.is_null() {
                    true => value.clone(),
                    false => direct(editor, &object, depth + 1),
                };
            }
            match value {
                Object::Array(items) => {
                    let items = items.iter().map(|item| direct(editor, item, depth + 1));
                    Object::Array(items.collect())
                }
                Object::Dict(dict) => {
                    let mut out = Dict::new();
                    for (key, value) in dict.iter() {
                        out.insert(*key, direct(editor, value, depth + 1));
                    }
                    Object::Dict(out)
                }
                _ => value.clone(),
            }
        }
        let catalog = editor.catalog().expect("a catalog");
        let mut out = Vec::new();
        if let Some(properties) = catalog.get(editor.intern(b"OCProperties")) {
            let whole = direct(editor, properties, 0);
            crate::write::write_object(&mut out, &whole, editor.document().names_table());
        }
        // A text string is in an encoding that has a character for each byte (7.9.2.2).
        out.into_iter().map(char::from).collect()
    }

    /// A layer added is one of the document's with what its usage asks for,
    /// and taken away it leaves the others as they were.
    #[test]
    fn a_layer_is_added_and_taken_away_again() {
        let usage = LayerUsage {
            view: Some(false),
            print: Some(true),
            export: None,
            element: Some(PageElement::Background),
            printed: Some(PrintElement::Watermark),
        };
        let following = "/AS [<</Event /View/OCGs [30 0 R]/Category [/View]>> \
                         <</Event /Print/OCGs [30 0 R]/Category [/Print]>>]";
        for (entries, extra, added) in [
            (
                "",
                "",
                format!(
                    "<</OCGs [30 0 R]/D <</Name (Default)/Order [30 0 R]/OFF [30 0 R]\
                     {following}>>>>"
                ),
            ),
            (
                "/OCProperties << /OCGs [10 0 R 11 0 R] /D << /BaseState /OFF /ON [10 0 R] >> >>",
                "",
                format!(
                    "<</OCGs [10 0 R 11 0 R 30 0 R]/D <</BaseState /OFF/ON [10 0 R]\
                     {following}>>>>"
                ),
            ),
            (
                "/OCProperties 12 0 R",
                "12 0 obj\n<< /OCGs 13 0 R /D 14 0 R >>\nendobj\n\
                 13 0 obj\n[10 0 R 11 0 R]\nendobj\n\
                 14 0 obj\n<< /Order [(All) 10 0 R] /AS [15 0 R] >>\nendobj\n\
                 15 0 obj\n<< /Event /View /Category [/View] /OCGs [10 0 R] >>\nendobj\n",
                "<</OCGs [10 0 R 11 0 R 30 0 R]/D <</Order [(All) 10 0 R 30 0 R]\
                 /AS [<</Event /View/Category [/View]/OCGs [10 0 R 30 0 R]>> \
                 <</Event /Print/OCGs [30 0 R]/Category [/Print]>>]/OFF [30 0 R]>>>>"
                    .to_owned(),
            ),
        ] {
            let mut editor = editor(entries, &format!("{extra}29 0 obj\nnull\nendobj\n"));
            let had = stated(&editor);
            let group = editor.add_layer("Entwurf \u{e9}", false, &usage);
            assert_eq!(group, ObjRef::new(30, 0));
            assert_eq!(stated(&editor), added, "{entries}");
            let mut written = Vec::new();
            let object = editor.get(group).expect("the group");
            crate::write::write_object(&mut written, &object, editor.document().names_table());
            assert_eq!(
                String::from_utf8_lossy(&written),
                "<</Type /OCG/Name (Entwurf \u{fffd})/Usage <</View <</ViewState /OFF>>\
                 /Print <</Subtype /Watermark/PrintState /ON>>\
                 /PageElement <</Subtype /BG>>>>>>"
            );
            assert!(editor.set_layer_visible(group, true));

            assert!(editor.remove_layer(group));
            assert_eq!(stated(&editor), had, "{entries}");
            assert!(!editor.remove_layer(group));
            assert_eq!(editor.delete_unreached(&[group]), 1);
        }
    }

    /// A layer with nothing to follow is listed and no more.
    #[test]
    fn a_layer_of_no_usage_is_listed_alone() {
        let mut editor = editor("", "29 0 obj\nnull\nendobj\n");
        let group = editor.add_layer("Notes", true, &LayerUsage::default());
        assert_eq!(
            stated(&editor),
            "<</OCGs [30 0 R]/D <</Name (Default)/Order [30 0 R]>>>>"
        );
        let group = editor.get(group).expect("the group");
        assert!(group
            .as_dict()
            .is_some_and(|group| group.get(editor.intern(b"Usage")).is_none()));
    }

    /// A group is taken out of every list that names it, each changed where it
    /// lives, whatever the lists hold besides and however they name each
    /// other.
    #[test]
    fn a_group_is_taken_out_of_every_list_that_names_it() {
        let mut editor = editor(
            "/OCProperties << /OCGs [10 0 R 11 0 R] /D 12 0 R /Configs [13 0 R << /OFF [11 0 R] \
             /Name (c) >> 5 99 0 R] >>",
            "12 0 obj\n<< /Name (d) /ON [11 0 R] /OFF 14 0 R /Locked [11 0 R 10 0 R] \
             /Order [10 0 R [(Of A) 11 0 R] 15 0 R 16 0 R 15 0 R] \
             /RBGroups [[11 0 R 10 0 R] [11 0 R]] /AS 17 0 R >>\nendobj\n\
             13 0 obj\n<< /Order [11 0 R] /BaseState /ON >>\nendobj\n\
             14 0 obj\n[11 0 R]\nendobj\n\
             15 0 obj\n[(Of B) 11 0 R 10 0 R 15 0 R]\nendobj\n\
             16 0 obj\n[(None) 11 0 R]\nendobj\n\
             17 0 obj\n[18 0 R << /Event /Print /OCGs [11 0 R] /Category [/Print] >> 7]\nendobj\n\
             18 0 obj\n<< /Event /View /OCGs [11 0 R 10 0 R] /Category [/View /Zoom] >>\nendobj\n",
        );
        assert!(editor.remove_layer(ObjRef::new(11, 0)));
        let written = |number: u32| {
            let mut out = Vec::new();
            let object = editor.get(ObjRef::new(number, 0)).unwrap_or(Object::Null);
            crate::write::write_object(&mut out, &object, editor.document().names_table());
            String::from_utf8(out).expect("text")
        };
        assert_eq!(
            written(12),
            "<</Name (d)/Locked [10 0 R]/Order [10 0 R 15 0 R 15 0 R]/RBGroups [[10 0 R]]\
             /AS [18 0 R 7]>>"
        );
        assert_eq!(written(13), "<</Order []/BaseState /ON>>");
        assert_eq!(written(15), "[(Of B) 10 0 R 15 0 R]");
        assert_eq!(
            written(18),
            "<</Event /View/OCGs [10 0 R]/Category [/View /Zoom]>>"
        );
        // What listed the group and nothing else is gone.
        for gone in [14, 16, 17] {
            assert_eq!(written(gone), "null", "{gone}");
        }
        let catalog = editor.catalog().expect("a catalog");
        let properties = Resolve::resolve_key(&editor, &catalog, editor.intern(b"OCProperties"));
        let mut out = Vec::new();
        crate::write::write_object(&mut out, &properties, editor.document().names_table());
        assert_eq!(
            String::from_utf8(out).expect("text"),
            "<</OCGs [10 0 R]/D 12 0 R/Configs [13 0 R <</Name (c)>> 5 99 0 R]>>"
        );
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
