//! The ways that a document's layers may be shown (8.11.4.3): the one it opens in, the others
//! that a reader offers, and which of them is which; and the content that several layers decide
//! about (8.11.2.2).

use std::collections::{BTreeSet, HashSet};

use super::{list, without, DocumentEditor, OptionalContent};
use crate::edit::save::refs_in;
use crate::layers::{
    clash, collected, LayerBase, LayerEntry, LayerMembership, NewLayerConfiguration, States,
    Writing, MAX_COLLECTED, MAX_CONFIGURATIONS,
};
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::{behind, Resolve};

/// The configurations beside the one a document opens in: what `/Configs` holds, and the array's
/// own number where it has one.
struct Others {
    at: Option<ObjRef>,
    entries: Vec<Object>,
}

/// What the configurations beside the one a document opens in have of it, of what they do not
/// say themselves: each of the two keys that they have it for, with its value if there is one.
type Inherited = Vec<(Name, Option<Object>)>;

impl DocumentEditor {
    /// Adds content that several of the document's layers decide about: an optional content
    /// membership dictionary (8.11.2.2). The object returned is what the `/OC` of a form, an
    /// image or an annotation names, as it does a layer.
    ///
    /// Returns `None`, adding nothing, where `membership` names no layer, or something the
    /// document does not list as one of its layers, and where its expression has an operator with
    /// nothing to hold, more operands of one than 256 or more operators in one another than
    /// sixteen, which nothing here would read back.
    ///
    /// Measures that are there while both the plan and what is measured are:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     annot, CosDocument, DocumentBuilder, DocumentEditor, LayerMembership, LayerPolicy,
    /// #     LayerUsage, Rect,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let rect = Rect { x0: 20.0, y0: 20.0, x1: 60.0, y1: 40.0 };
    /// # let note = annot::text_note(editor.document(), rect, "3.40 m", false);
    /// # let measure = editor.add_annotation(0, note).ok_or("no page")?;
    /// let usage = LayerUsage::default();
    /// let layers = ["Plan", "Pipes"].map(|name| editor.add_layer(name, true, &usage));
    /// let both = LayerMembership::new(LayerPolicy::AllOn, layers);
    /// let both = editor.add_layer_membership(&both).ok_or("no such layers")?;
    /// assert!(editor.is_layer(both));
    /// assert!(editor.set_layer_of(measure, Some(both)));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn add_layer_membership(&mut self, membership: &LayerMembership<ObjRef>) -> Option<ObjRef> {
        let _entry = self.enter("add_layer_membership");
        let content = self.optional_content()?;
        let dict = self.of_layers(&content, |writing| writing.membership(membership))?;
        let reference = self.allocate();
        self.put(reference, Object::Dict(dict));
        Some(reference)
    }

    /// Adds another way that the document's layers may be shown than the one it opens in, after
    /// those it has in `/Configs` (8.11.4.3), and returns its index among them, which is what a
    /// render chooses it by.
    ///
    /// A layer that the document locks where it opens, and lists nowhere there, is one that a
    /// reader's user is not to turn or to know of. Where `configuration` does not name it, it is
    /// in it as it is where the document opens: on or off, locked, and turned for a print, say,
    /// where it is there.
    ///
    /// Returns `None`, adding nothing:
    ///
    /// - where it has no name, or is to have a layer both on and off;
    /// - where it names something that the document does not list as one of its layers, and where
    ///   it lists none;
    /// - where it has more than one layer on of a collection of which one at most may be, its own
    ///   or, where it has none, that of the way the document opens in;
    /// - where its order or its collections are refused by [`DocumentEditor::set_layer_order`]
    ///   and [`DocumentEditor::set_radio_layers`];
    /// - past the 256 configurations that are read.
    ///
    /// ISO 19005-2 has each configuration have a name that no other has, and has each order name
    /// every layer (6.9); this adds what it is asked for.
    ///
    /// A plan has a way of being shown for each trade, and opens in that of the plumbers:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, DocumentBuilder, DocumentEditor, LayerBase, LayerUsage,
    /// #     NewLayerConfiguration, Object,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let usage = LayerUsage::default();
    /// let [pipes, wires] = ["Pipes", "Wires"].map(|name| editor.add_layer(name, true, &usage));
    /// for (name, layer) in [("Plumbers", pipes), ("Electricians", wires)] {
    ///     let trade = NewLayerConfiguration {
    ///         base: LayerBase::Off,
    ///         on: vec![layer],
    ///         ..NewLayerConfiguration::new(name)
    ///     };
    ///     editor.add_layer_configuration(&trade).ok_or("not written")?;
    /// }
    /// assert!(editor.choose_layer_configuration(0));
    /// let hidden = editor.object_at("/Root/OCProperties/D/OFF")?;
    /// assert_eq!(hidden, Object::Array(vec![Object::Ref(wires)]));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn add_layer_configuration(
        &mut self,
        configuration: &NewLayerConfiguration<ObjRef>,
    ) -> Option<usize> {
        let _entry = self.enter("add_layer_configuration");
        let mut content = self.optional_content()?;
        let mut new = self.of_layers(&content, |writing| writing.configuration(configuration))?;
        let mut others = self.others(&content);
        let index = others.entries.len();
        let layers = self.layers_of(&content);
        if layers.is_empty() || index >= MAX_CONFIGURATIONS {
            return None;
        }
        let opened = self.states_in(&content.configuration).shown();

        let mut named: BTreeSet<ObjRef> = BTreeSet::new();
        for groups in [&new.states.on, &new.states.off, &new.locked] {
            named.extend(groups);
        }
        named.extend(new.order.iter().flat_map(|order| &order.groups));
        let mut apart = self.kept_apart(&content.configuration);
        apart.retain(|group| !named.contains(group) && layers.contains(group));
        for group in &apart {
            let list = match opened.has_on(*group, true) {
                true => &mut new.states.on,
                false => &mut new.states.off,
            };
            list.push(*group);
            new.locked.push(*group);
        }

        let inherited = match new.collections {
            Some(_) => None,
            None => self.collections_in(&content.configuration),
        };
        let shown = new.states.shown();
        let collections = new.collections.as_ref().or(inherited.as_ref());
        if collections.is_some_and(|collections| {
            clash(collections, |group| {
                shown.has_on(group, opened.has_on(group, true))
            })
        }) {
            return None;
        }

        let mut dict = new.dict(&|bytes| self.intern(bytes), self.text_version());
        let told = self.told_of(&content.configuration, &crate::sort::set(apart));
        if !told.is_empty() {
            dict.insert(self.intern(b"AS"), Object::Array(told));
        }
        let reference = self.allocate();
        self.put(reference, Object::Dict(dict));
        others.entries.push(Object::Ref(reference));
        if self.set_others(&mut content.properties, others) {
            self.put_properties(content.properties_ref, content.properties);
        }
        Some(index)
    }

    /// Takes the configuration at `index` of those beside the one the document opens in out of
    /// it (`/Configs`, 8.11.4.3), with the objects that nothing else names. The ones after it
    /// are at one less from then on.
    ///
    /// Returns false, changing nothing, where there is none at `index`.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, DocumentBuilder, DocumentEditor, LayerUsage, NewLayerConfiguration,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # editor.add_layer("Notes", true, &LayerUsage::default());
    /// for name in ["Draft", "Print", "Archive"] {
    ///     editor.add_layer_configuration(&NewLayerConfiguration::new(name));
    /// }
    /// assert!(editor.remove_layer_configuration(1));
    /// assert!(editor.remove_layer_configuration(1), "the third is the second now");
    /// assert!(!editor.remove_layer_configuration(1));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn remove_layer_configuration(&mut self, index: usize) -> bool {
        let _entry = self.enter("remove_layer_configuration");
        let Some(mut content) = self.optional_content() else {
            return false;
        };
        let mut others = self.others(&content);
        if index >= others.entries.len().min(MAX_CONFIGURATIONS) {
            return false;
        }
        let mut gone = Vec::from_iter(others.at);
        refs_in(&others.entries.remove(index), &mut gone, 0);
        if self.set_others(&mut content.properties, others) {
            self.put_properties(content.properties_ref, content.properties);
        }
        self.delete_unreached(&gone);
        true
    }

    /// Has the document open in the configuration at `index` of those beside the one it opens in
    /// now, which takes its place among them.
    ///
    /// Each layer is as that configuration has it from the document's opening on: where it leaves
    /// layers as they are, they stay as they were where the document opened. Every configuration
    /// lists the layers in the order it did, and has the collections it had. One that leaves
    /// layers as they are does so from the way the document now opens in.
    ///
    /// Returns false, changing nothing, where there is no configuration at `index`, and where it
    /// is for something else than viewing (`/Intent`), which the one that a document opens in is
    /// always for (Table 101).
    pub fn choose_layer_configuration(&mut self, index: usize) -> bool {
        let _entry = self.enter("choose_layer_configuration");
        let Some(mut content) = self.optional_content() else {
            return false;
        };
        let mut others = self.others(&content);
        let entry = others.entries.get(index);
        let entry = entry.filter(|_| index < MAX_CONFIGURATIONS);
        let Some((mut at, chosen)) = self.dict_at(entry) else {
            return false;
        };
        if !self.is_for_viewing(&chosen) {
            return false;
        }
        let was_at = content.configuration_ref;
        if at.is_some() && at == was_at {
            return true;
        }
        let mut was = std::mem::take(&mut content.configuration);
        let (opened, inherited) = self.as_opened(&chosen, &was, &self.layers_of(&content));
        self.settle_inherited(&mut others, index, &inherited);

        for (key, _) in &inherited {
            if !self.says(&was, *key) {
                was.insert(*key, list(Vec::new()));
            }
        }
        if self.states_in(&was).base == LayerBase::Unchanged {
            // Nothing is before the way that a document opens in, so what it leaves is on.
            was = without(&was, self.intern(b"BaseState"));
        }
        // A list of every way there is has the one that the document opened in already, and the
        // chosen one stays in it. In any other the one takes the other's place.
        let mut entries = others.entries.iter().map(Object::as_objref);
        let has_every = was_at.is_some() && entries.any(|entry| entry == was_at);
        if has_every && at.is_none() {
            at = Some(self.allocate());
        }
        let mut put = |at: Option<ObjRef>, configuration: Dict| match at {
            Some(at) => {
                self.put(at, Object::Dict(configuration));
                Object::Ref(at)
            }
            None => Object::Dict(configuration),
        };
        let (was, opened) = (put(was_at, was), put(at, opened));
        if let Some(entry) = others.entries.get_mut(index) {
            *entry = if has_every { opened.clone() } else { was };
        }
        content.properties.insert(self.intern(b"D"), opened);
        self.set_others(&mut content.properties, others);
        self.put_properties(content.properties_ref, content.properties)
    }

    /// Sets the order that a configuration lists the document's layers in (`/Order`, 8.11.4.3):
    /// layers under one another, and texts that are none over what stands under them. `None` is
    /// the configuration that the document opens in, and `Some` that of the others at this index.
    ///
    /// A layer that `order` does not name is not listed, though it is as much a layer. No order
    /// lists none, where the document opens; and leaves another configuration that one's order.
    ///
    /// Returns false, changing nothing, where there is no such configuration; where `order` names
    /// something that the document does not list as one of its layers; and where it has more than
    /// 4080 entries or more than sixteen lists in one another, itself among them, which nothing
    /// here would read back.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, DocumentBuilder, DocumentEditor, LayerEntry, LayerUsage,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let usage = LayerUsage::default();
    /// let [water, power, notes] =
    ///     ["Water", "Power", "Notes"].map(|name| editor.add_layer(name, true, &usage));
    /// // The first two under a heading, which is no layer.
    /// let services = vec![LayerEntry::Layer(water, vec![]), LayerEntry::Layer(power, vec![])];
    /// let order = [
    ///     LayerEntry::Layer(notes, vec![]),
    ///     LayerEntry::Label("Services".to_string(), services),
    /// ];
    /// assert!(editor.set_layer_order(None, Some(&order)));
    /// let label = editor.object_at("/Root/OCProperties/D/Order/1/0")?;
    /// assert!(label.as_string().is_some_and(|label| label.bytes == b"Services"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_layer_order(
        &mut self,
        configuration: Option<usize>,
        order: Option<&[LayerEntry<ObjRef>]>,
    ) -> bool {
        let _entry = self.enter("set_layer_order");
        self.change_configuration(configuration, |editor, content, changed| {
            let key = editor.intern(b"Order");
            let Some(order) = order else {
                *changed = without(changed, key);
                return true;
            };
            let Some(order) = editor.of_layers(content, |writing| writing.order(order)) else {
                return false;
            };
            changed.insert(key, Object::Array(order.entries));
            true
        })
    }

    /// Sets the collections of layers of which one at most is on at a time in a configuration
    /// (`/RBGroups`, 8.11.4.3): `None` is the one that the document opens in, and `Some` that of
    /// the others at this index. A reader that turns one on turns the others of it off, and so
    /// does [`DocumentEditor::set_layer_visible`]. A layer may be in several.
    ///
    /// No collections are none, where the document opens; and leave another configuration that
    /// one's.
    ///
    /// Returns false, changing nothing, where there is no such configuration; where a collection
    /// names fewer than two layers, or something that the document does not list as one of its
    /// layers; where they name more than 65 536 in all; and where more than one layer of one is
    /// on already in a configuration that would have them.
    pub fn set_radio_layers(
        &mut self,
        configuration: Option<usize>,
        radio_groups: Option<&[Vec<ObjRef>]>,
    ) -> bool {
        let _entry = self.enter("set_radio_layers");
        self.change_configuration(configuration, |editor, content, changed| {
            let key = editor.intern(b"RBGroups");
            let written = radio_groups.map(|radio_groups| {
                editor.of_layers(content, |writing| writing.collections(radio_groups))
            });
            let collections = match written {
                Some(Some(collections)) => collections,
                Some(None) => return false,
                None if configuration.is_none() => Vec::new(),
                None => {
                    let inherited = editor.collections_in(&content.configuration);
                    inherited.unwrap_or_default()
                }
            };
            let opened = editor.states_in(&content.configuration).shown();
            let is_clashing = |configuration: &Dict| {
                let shown = editor.states_in(configuration).shown();
                clash(&collections, |group| {
                    shown.has_on(group, opened.has_on(group, true))
                })
            };
            if is_clashing(changed) {
                return false;
            }
            if configuration.is_none() {
                let others = editor.others(content);
                let mut others = others.entries.iter().take(MAX_CONFIGURATIONS);
                if others.any(|other| {
                    let other = editor.dict_at(Some(other));
                    other.is_some_and(|(_, other)| !editor.says(&other, key) && is_clashing(&other))
                }) {
                    return false;
                }
            }
            // To have none, a configuration beside the first has to say so.
            let says_none = configuration.is_some() && radio_groups.is_some();
            if collections.is_empty() && !says_none || radio_groups.is_none() {
                *changed = without(changed, key);
            } else {
                changed.insert(key, collected(&collections));
            }
            true
        })
    }

    /// Keeps a reader's user from turning `group` on or off in a configuration, or lets them
    /// again (`/Locked`, 8.11.4.3): `None` is the configuration that the document opens in, and
    /// `Some` that of the others at this index, each of which says it for itself.
    ///
    /// Returns false, changing nothing, where there is no such configuration, and where the
    /// document does not list `group` as one of its layers.
    ///
    /// In the way that a print shop has a document shown, its marks are on for good:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, DocumentBuilder, DocumentEditor, LayerUsage, NewLayerConfiguration,
    /// #     Object,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let marks = editor.add_layer("Marks", false, &LayerUsage::default());
    /// let print = editor.add_layer_configuration(&NewLayerConfiguration::new("Print"));
    /// assert!(print.is_some());
    /// assert!(editor.set_layer_visible_in(print, marks, true));
    /// assert!(editor.set_layer_locked(print, marks, true));
    /// let locked = editor.object_at("/Root/OCProperties/Configs/0/Locked")?;
    /// assert_eq!(locked, Object::Array(vec![Object::Ref(marks)]));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_layer_locked(
        &mut self,
        configuration: Option<usize>,
        group: ObjRef,
        locked: bool,
    ) -> bool {
        let _entry = self.enter("set_layer_locked");
        self.change_configuration(configuration, |editor, content, changed| {
            if !editor.layers_of(content).contains(&group) {
                return false;
            }
            let key = editor.intern(b"Locked");
            let mut groups = editor.refs_in(changed.get(key));
            if groups.contains(&group) == locked {
                return true;
            }
            groups.retain(|other| *other != group);
            groups.extend(locked.then_some(group));
            if groups.is_empty() {
                *changed = without(changed, key);
            } else {
                changed.insert(key, list(groups));
            }
            true
        })
    }

    /// Shows or hides the layer `group` in a configuration as
    /// [`DocumentEditor::set_layer_visible`] does in the one that the document opens in, which is
    /// `None` here; `Some` is that of the others at this index (`/Configs`, 8.11.4.3).
    ///
    /// Returns false, changing nothing, where there is no such configuration, and where the
    /// document does not list `group` as one of its layers.
    pub fn set_layer_visible_in(
        &mut self,
        configuration: Option<usize>,
        group: ObjRef,
        visible: bool,
    ) -> bool {
        let _entry = self.enter("set_layer_visible_in");
        self.change_configuration(configuration, |editor, content, changed| {
            if !editor.layers_of(content).contains(&group) {
                return false;
            }
            let mut turned = vec![(group, visible)];
            if visible {
                let own = editor.collections_in(changed);
                let collections = own.or_else(|| editor.collections_in(&content.configuration));
                let mut collections = collections.unwrap_or_default();
                collections.retain(|collection| collection.contains(&group));
                let mut others: BTreeSet<ObjRef> = collections.into_iter().flatten().collect();
                others.remove(&group);
                // One that leaves layers as they are may come after any that has them on.
                let shown = editor.states_in(changed).shown();
                others.retain(|other| shown.has_on(*other, true));
                turned.extend(others.into_iter().map(|other| (other, false)));
            }
            editor.show(changed, &turned);
            true
        })
    }

    /// Changes the configuration at `index` of those beside the one the document opens in, or
    /// that one where it is `None`, as `change` does, where it lives. False, changing nothing,
    /// where there is none, and where `change` says so.
    pub(super) fn change_configuration(
        &mut self,
        index: Option<usize>,
        change: impl FnOnce(&DocumentEditor, &OptionalContent, &mut Dict) -> bool,
    ) -> bool {
        let Some(mut content) = self.optional_content() else {
            return false;
        };
        let mut others = self.others(&content);
        let found = match index {
            None => Some((content.configuration_ref, content.configuration.clone())),
            Some(index) if index < MAX_CONFIGURATIONS => self.dict_at(others.entries.get(index)),
            Some(_) => None,
        };
        let Some((at, had)) = found else {
            return false;
        };
        let mut configuration = had.clone();
        if !change(self, &content, &mut configuration) {
            return false;
        }
        if configuration == had {
            return true;
        }
        let configuration = Object::Dict(configuration);
        // One with a number of its own is replaced there, and then nothing above it has changed
        // and nothing above it is written.
        if let Some(at) = at {
            self.put(at, configuration);
            return true;
        }
        match index {
            None => {
                content.properties.insert(self.intern(b"D"), configuration);
            }
            Some(index) => {
                if let Some(entry) = others.entries.get_mut(index) {
                    *entry = configuration;
                }
                if !self.set_others(&mut content.properties, others) {
                    return true;
                }
            }
        }
        self.put_properties(content.properties_ref, content.properties)
    }

    /// What `write` makes of what is said of the layers that `content` lists.
    fn of_layers<T>(
        &self,
        content: &OptionalContent,
        write: impl FnOnce(&Writing<'_, ObjRef>) -> T,
    ) -> T {
        let layers = self.layers_of(content);
        write(&Writing {
            name: &|bytes| self.intern(bytes),
            group: &|group| layers.contains(group).then_some(*group),
            version: self.text_version(),
        })
    }

    /// The groups that `content` lists as the document's layers.
    pub(super) fn layers_of(&self, content: &OptionalContent) -> BTreeSet<ObjRef> {
        crate::sort::set(self.refs_in(content.properties.get(self.intern(b"OCGs"))))
    }

    /// What `content` has in `/Configs`.
    fn others(&self, content: &OptionalContent) -> Others {
        let value = content.properties.get(self.intern(b"Configs"));
        let own = value.and_then(Object::as_objref);
        let own = own.and_then(|own| self.object_behind(own));
        let own = own.filter(|(_, entries)| entries.as_array().is_some());
        let entries = match &own {
            Some((_, entries)) => entries.as_array(),
            None => value.and_then(Object::as_array),
        };
        Others {
            entries: entries.unwrap_or_default().to_vec(),
            at: own.map(|(at, _)| at),
        }
    }

    /// Has the configurations beside the first be `others`, where they live, and says whether
    /// that is in `properties`, which is written nowhere yet. Without any there is no `/Configs`.
    fn set_others(&mut self, properties: &mut Dict, others: Others) -> bool {
        let key = self.intern(b"Configs");
        match others.at {
            _ if others.entries.is_empty() => *properties = without(properties, key),
            Some(at) => {
                self.put(at, Object::Array(others.entries));
                return false;
            }
            None => {
                properties.insert(key, Object::Array(others.entries));
            }
        }
        true
    }

    /// Whether `configuration` says anything at `key`: a null value is an absent one (7.3.9).
    fn says(&self, configuration: &Dict, key: Name) -> bool {
        !Resolve::resolve_key(self, configuration, key).is_null()
    }

    /// Which layers `configuration` has on and which off.
    pub(super) fn states_in(&self, configuration: &Dict) -> States {
        let base = Resolve::resolve_key(self, configuration, self.intern(b"BaseState"));
        let base = base.as_name().and_then(|base| self.doc.name_bytes(base));
        States {
            base: match base.as_deref() {
                Some(b"OFF") => LayerBase::Off,
                Some(b"Unchanged") => LayerBase::Unchanged,
                _ => LayerBase::On,
            },
            on: self.refs_in(configuration.get(self.intern(b"ON"))),
            off: self.refs_in(configuration.get(self.intern(b"OFF"))),
        }
    }

    /// The collections that `configuration` says of its own, each with a layer in it once, as far
    /// as they are read; `None` where it says nothing of any.
    pub(super) fn collections_in(&self, configuration: &Dict) -> Option<Vec<Vec<ObjRef>>> {
        let value = Resolve::resolve_key(self, configuration, self.intern(b"RBGroups"));
        if value.is_null() {
            return None;
        }
        let mut left = MAX_COLLECTED;
        let mut collections = Vec::new();
        for entry in value.as_array().unwrap_or_default() {
            let Some(rest) = left.checked_sub(1) else {
                break;
            };
            let entry = Resolve::resolve(self, entry);
            let members = entry.as_array().unwrap_or_default().iter().take(rest);
            left = rest - members.len();
            let mut met = HashSet::new();
            let groups = members.filter_map(Object::as_objref);
            collections.push(groups.filter(|group| met.insert(*group)).collect());
        }
        Some(collections)
    }

    /// The layers that `configuration` locks and lists nowhere in its order.
    fn kept_apart(&self, configuration: &Dict) -> Vec<ObjRef> {
        let mut open = Vec::from_iter(configuration.get(self.intern(b"Order")).cloned());
        let (mut met, mut listed) = (BTreeSet::new(), BTreeSet::new());
        while let Some(value) = open.pop() {
            let own = value.as_objref();
            if own.is_some_and(|own| !met.insert(own)) {
                continue;
            }
            match Resolve::resolve(self, &value).as_array() {
                Some(entries) => open.extend(entries.iter().cloned()),
                None => listed.extend(own),
            }
        }
        let mut locked = self.refs_in(configuration.get(self.intern(b"Locked")));
        let mut seen = BTreeSet::new();
        locked.retain(|group| !listed.contains(group) && seen.insert(*group));
        locked
    }

    /// The entries of `configuration`'s `/AS` (8.11.4.4) that say when one of `groups` is turned,
    /// of these alone.
    fn told_of(&self, configuration: &Dict, groups: &BTreeSet<ObjRef>) -> Vec<Object> {
        let key = self.intern(b"OCGs");
        let told = Resolve::resolve_key(self, configuration, self.intern(b"AS"));
        let told = told.as_array().unwrap_or_default().iter();
        let told = told.filter_map(|entry| {
            let (_, mut entry) = self.dict_at(Some(entry))?;
            let mut turned = self.refs_in(entry.get(key));
            turned.retain(|group| groups.contains(group));
            if turned.is_empty() {
                return None;
            }
            entry.insert(key, list(turned));
            Some(Object::Dict(entry))
        });
        told.collect()
    }

    /// Whether `configuration` is for viewing, and for nothing else (Table 101).
    fn is_for_viewing(&self, configuration: &Dict) -> bool {
        let view = self.intern(b"View");
        let intents = Resolve::resolve_key(self, configuration, self.intern(b"Intent"));
        let is_view = |intent: &Object| intent.as_name() == Some(view);
        match &*intents {
            Object::Null => true,
            Object::Array(intents) => {
                let mut each = intents.iter().map(|intent| behind(self, intent, is_view));
                !intents.is_empty() && each.all(|is_view| is_view)
            }
            intent => is_view(intent),
        }
    }

    /// `chosen` as the configuration that a document of these `layers` opens in, which `was` is
    /// so far, and what the ones beside it have of `was` that they would not of `chosen`.
    fn as_opened(&self, chosen: &Dict, was: &Dict, layers: &BTreeSet<ObjRef>) -> (Dict, Inherited) {
        let (before, after) = (self.states_in(was), self.states_in(chosen));
        // A base state is of the layers: anything else is off by being named alone.
        let named = States {
            base: LayerBase::Unchanged,
            ..after.clone()
        };
        let (first, second, named) = (before.shown(), after.shown(), named.shown());
        let mut seen = BTreeSet::new();
        let off = layers.iter().chain(&after.off).chain(&before.off).copied();
        let off = off.filter(|group| {
            let states = match layers.contains(group) {
                true => &second,
                false => &named,
            };
            seen.insert(*group) && !states.has_on(*group, first.has_on(*group, true))
        });
        let off: Vec<ObjRef> = off.collect();

        let mut opened = chosen.clone();
        for key in [&b"BaseState"[..], b"ON", b"OFF"] {
            opened = without(&opened, self.intern(key));
        }
        if !off.is_empty() {
            opened.insert(self.intern(b"OFF"), list(off));
        }
        let mut inherited = Vec::new();
        for key in [&b"Order"[..], b"RBGroups"] {
            let key = self.intern(key);
            let had = was.get(key).filter(|_| self.says(was, key));
            if !self.says(chosen, key) {
                if let Some(had) = had {
                    opened.insert(key, had.clone());
                }
            } else if chosen.get(key) != had {
                inherited.push((key, had.cloned()));
            }
        }
        (opened, inherited)
    }

    /// Has each of `others` but the one at `chosen` say itself what it has of `inherited`.
    fn settle_inherited(&mut self, others: &mut Others, chosen: usize, inherited: &Inherited) {
        let mut inherited = inherited.clone();
        for index in 0..others.entries.len().min(MAX_CONFIGURATIONS) {
            let entry = others.entries.get(index).filter(|_| index != chosen);
            let Some((at, mut configuration)) = self.dict_at(entry) else {
                continue;
            };
            let mut is_changed = false;
            for (key, value) in &mut inherited {
                if self.says(&configuration, *key) {
                    continue;
                }
                // One object for all that have it, since it may be long.
                let value = value.get_or_insert_with(|| list(Vec::new()));
                if value.as_array().is_some_and(|value| !value.is_empty()) {
                    let at = self.allocate();
                    self.put(at, std::mem::replace(value, Object::Ref(at)));
                }
                configuration.insert(*key, value.clone());
                is_changed = true;
            }
            let configuration = Object::Dict(configuration);
            match (at, others.entries.get_mut(index)) {
                _ if !is_changed => {}
                (Some(at), _) => self.put(at, configuration),
                (None, Some(entry)) => *entry = configuration,
                (None, None) => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::super::tests::{editor, stated};
    use super::*;
    use crate::layers::{LayerExpression, LayerPolicy};

    const A: ObjRef = ObjRef::new(10, 0);
    const B: ObjRef = ObjRef::new(11, 0);
    const C: ObjRef = ObjRef::new(12, 0);
    /// A group that the document does not list.
    const NONE: ObjRef = ObjRef::new(13, 0);

    /// An editor of a document with the layers A, B and C, their configurations `rest`.
    fn layered(rest: &str, extra: &str) -> DocumentEditor {
        editor(
            &format!("/OCProperties << /OCGs [10 0 R 11 0 R 12 0 R] {rest} >>"),
            &format!(
                "12 0 obj\n<< /Type /OCG /Name (C) >>\nendobj\n\
                 13 0 obj\n<< /Type /OCG /Name (Unlisted) >>\nendobj\n\
                 {extra}29 0 obj\nnull\nendobj\n"
            ),
        )
    }

    fn layer(group: ObjRef) -> LayerEntry<ObjRef> {
        LayerEntry::Layer(group, Vec::new())
    }

    /// Which layers are on in each configuration, the one the document opens in first, worked
    /// out from what is written (Table 101), with each one's order and collections.
    fn shown(editor: &DocumentEditor) -> Vec<(BTreeMap<u32, bool>, String, String)> {
        let content = editor.optional_content().expect("layers");
        let layers = editor.refs_in(content.properties.get(editor.intern(b"OCGs")));
        let written = |dict: &Dict, key: &[u8]| {
            let value = Resolve::resolve_key(editor, dict, editor.intern(key));
            let mut out = Vec::new();
            crate::write::write_object(&mut out, &value, editor.document().names_table());
            String::from_utf8(out).expect("text")
        };
        let mut first: BTreeMap<u32, bool> = layers.iter().map(|group| (group.num, true)).collect();
        let default = content.configuration.clone();
        let others = editor.others(&content).entries;
        let others = others.iter().map(|other| {
            let (_, other) = editor.dict_at(Some(other)).expect("a configuration");
            other
        });
        let mut all = Vec::new();
        for (at, configuration) in std::iter::once(default.clone()).chain(others).enumerate() {
            let mut states = first.clone();
            let base = written(&configuration, b"BaseState");
            if base != "/Unchanged" {
                for group in &layers {
                    states.insert(group.num, base != "/OFF");
                }
            }
            for (key, on) in [(&b"ON"[..], true), (b"OFF", false)] {
                for group in editor.refs_in(configuration.get(editor.intern(key))) {
                    states.insert(group.num, on);
                }
            }
            if at == 0 {
                first = states.clone();
            }
            let own = |key: &[u8]| match written(&configuration, key) {
                absent if absent == "null" && at > 0 => written(&default, key),
                own => own,
            };
            let own = |key: &[u8]| own(key).replace("null", "[]");
            all.push((states, own(b"Order"), own(b"RBGroups")));
        }
        all
    }

    /// Content that several layers decide about is written for what it says, and for nothing
    /// that the document does not list.
    #[test]
    fn a_membership_is_an_object_of_its_own() {
        use LayerExpression::{And, Layer, Not, Or};
        let written = |membership: LayerMembership<ObjRef>| {
            let mut editor = layered("/D << >>", "");
            let at = editor.add_layer_membership(&membership)?;
            let mut out = Vec::new();
            let object = editor.get(at).expect("the membership");
            crate::write::write_object(&mut out, &object, editor.document().names_table());
            Some(String::from_utf8(out).expect("text"))
        };
        let of = |policy, layers: &[ObjRef]| LayerMembership::new(policy, layers);
        for (membership, expected) in [
            (of(LayerPolicy::AnyOn, &[A, B, A]), "/OCGs [10 0 R 11 0 R]"),
            (of(LayerPolicy::AllOff, &[C]), "/OCGs [12 0 R]/P /AllOff"),
            (
                LayerMembership::when(And(vec![Layer(A), Layer(B)])),
                "/OCGs [10 0 R 11 0 R]/P /AllOn",
            ),
            (
                LayerMembership::when(And(vec![Layer(A), Not(Box::new(Layer(B)))])),
                "/OCGs [10 0 R]/VE [/And 10 0 R [/Not 11 0 R]]",
            ),
            (
                LayerMembership::when(Or(vec![Layer(A), Not(Box::new(Layer(B)))])),
                "/VE [/Or 10 0 R [/Not 11 0 R]]",
            ),
            (
                LayerMembership {
                    expression: Some(Layer(C)),
                    ..of(LayerPolicy::AnyOff, &[A])
                },
                "/OCGs [10 0 R]/P /AnyOff/VE [/Or 12 0 R]",
            ),
        ] {
            let expected = format!("<</Type /OCMD{expected}>>");
            assert_eq!(written(membership), Some(expected));
        }
        assert_eq!(written(of(LayerPolicy::AnyOn, &[A, NONE])), None);
        assert_eq!(written(LayerMembership::when(Layer(NONE))), None);
        let mut none = editor("", "");
        assert!(none
            .add_layer_membership(&of(LayerPolicy::AnyOn, &[A]))
            .is_none());
        assert!(!none.is_dirty());
    }

    /// A configuration is added after those there are, wherever they live, with what is said of
    /// it, and with the layers that a reader is not to show anyone as they are.
    #[test]
    fn a_configuration_is_added_after_those_there_are() {
        let new = NewLayerConfiguration {
            creator: Some("A test".to_string()),
            base: LayerBase::Off,
            on: vec![A, A],
            order: Some(vec![LayerEntry::Label(
                "All".to_string(),
                vec![layer(A), layer(C)],
            )]),
            ..NewLayerConfiguration::new("Neue Ü")
        };
        let text = "<</Name (Neue Ü)/Creator (A test)/Order [[(All) 10 0 R 12 0 R]]\
                    /BaseState /OFF/ON [10 0 R";
        for (rest, extra, before, index, others) in [
            ("/D << >>", "", "/D <<>>", 0, ""),
            (
                "/D 20 0 R /Configs [<< /Name (Other) >> 7]",
                "20 0 obj\n<< /Name (Default) >>\nendobj\n",
                "/D <</Name (Default)>>",
                2,
                "<</Name (Other)>> 7 ",
            ),
            (
                "/D << >> /Configs 20 0 R",
                "20 0 obj\n[<< /Name (Other) >>]\nendobj\n",
                "/D <<>>",
                1,
                "<</Name (Other)>> ",
            ),
        ] {
            let mut editor = layered(rest, extra);
            assert_eq!(editor.add_layer_configuration(&new), Some(index), "{rest}");
            let configs = format!("/Configs [{others}{text}]>>]");
            let expected = format!("<</OCGs [10 0 R 11 0 R 12 0 R]{before}{configs}>>");
            assert_eq!(stated(&editor), expected, "{rest}");
            // An array of its own is changed where it is, and nothing above it.
            assert_eq!(
                editor.has_changed(ObjRef::new(1, 0)),
                !rest.ends_with("20 0 R")
            );
        }

        // C is locked and in no order, so that nobody is to turn it: it is off here too, and on
        // where the page is printed.
        let mut editor = layered(
            "/D << /Order [10 0 R [(More) 11 0 R]] /OFF [12 0 R] /Locked [12 0 R 11 0 R] \
             /AS [<< /Event /Print /Category [/Print] /OCGs [11 0 R 12 0 R] >> \
             << /Event /View /Category [/View] /OCGs [11 0 R] >>] >>",
            "",
        );
        let all_on = NewLayerConfiguration::new("All on");
        assert_eq!(editor.add_layer_configuration(&all_on), Some(0));
        let told = "<</Name (All on)/OFF [12 0 R]/Locked [12 0 R]\
                    /AS [<</Event /Print/Category [/Print]/OCGs [12 0 R]>>]>>";
        assert!(
            stated(&editor).ends_with(&format!("/Configs [{told}]>>")),
            "{}",
            stated(&editor)
        );
        // One that is named is as it is said.
        let named = NewLayerConfiguration {
            on: vec![C],
            ..NewLayerConfiguration::new("C on")
        };
        assert_eq!(editor.add_layer_configuration(&named), Some(1));
        assert!(stated(&editor).ends_with(&format!("[{told} <</Name (C on)>>]>>")));
    }

    /// What cannot be is not added: nothing is changed.
    #[test]
    fn a_configuration_that_cannot_be_is_not_added() {
        let new = || NewLayerConfiguration::<ObjRef>::new("New");
        let refused = [
            NewLayerConfiguration::new(""),
            NewLayerConfiguration {
                on: vec![NONE],
                ..new()
            },
            NewLayerConfiguration {
                on: vec![A],
                off: vec![A],
                ..new()
            },
            NewLayerConfiguration {
                locked: vec![NONE],
                ..new()
            },
            NewLayerConfiguration {
                order: Some(vec![layer(NONE)]),
                ..new()
            },
            NewLayerConfiguration {
                radio_groups: Some(vec![vec![A]]),
                ..new()
            },
            // Every layer is on, and of A and B one may be.
            new(),
            NewLayerConfiguration {
                base: LayerBase::Off,
                on: vec![A, B],
                ..new()
            },
            NewLayerConfiguration {
                radio_groups: Some(vec![vec![B, C]]),
                ..new()
            },
        ];
        let rest = "/D << /RBGroups [[10 0 R 11 0 R] 5] /OFF [11 0 R] >>";
        for refused in &refused {
            let mut editor = layered(rest, "");
            assert_eq!(editor.add_layer_configuration(refused), None, "{refused:?}");
            assert!(!editor.is_dirty(), "{refused:?}");
        }
        let mut editor = layered(rest, "");
        let as_opened = NewLayerConfiguration {
            base: LayerBase::Unchanged,
            ..new()
        };
        for index in 0..MAX_CONFIGURATIONS {
            assert_eq!(editor.add_layer_configuration(&as_opened), Some(index));
        }
        assert_eq!(editor.add_layer_configuration(&as_opened), None);
        for rest in ["", "/OCProperties << /OCGs [] /D << >> >>"] {
            assert_eq!(
                super::tests::editor(rest, "").add_layer_configuration(&new()),
                None
            );
        }
    }

    /// A configuration goes with what nothing else names, and `/Configs` with the last.
    #[test]
    fn a_configuration_is_taken_out() {
        let mut editor = layered(
            "/D << /Name (Default) >> /Configs 20 0 R",
            "20 0 obj\n[21 0 R << /Name (Second) /Order 22 0 R >>]\nendobj\n\
             21 0 obj\n<< /Name (First) /Order 23 0 R >>\nendobj\n\
             22 0 obj\n[10 0 R]\nendobj\n\
             23 0 obj\n[11 0 R]\nendobj\n",
        );
        assert!(!editor.remove_layer_configuration(2));
        assert!(!editor.is_dirty());
        assert!(editor.remove_layer_configuration(0));
        assert_eq!(
            stated(&editor),
            "<</OCGs [10 0 R 11 0 R 12 0 R]/D <</Name (Default)>>\
             /Configs [<</Name (Second)/Order [10 0 R]>>]>>"
        );
        let is_gone = |editor: &DocumentEditor, number: u32| {
            editor.get(ObjRef::new(number, 0)) == Some(Object::Null)
        };
        assert!(is_gone(&editor, 21) && is_gone(&editor, 23) && !is_gone(&editor, 22));
        assert!(editor.remove_layer_configuration(0));
        assert_eq!(
            stated(&editor),
            "<</OCGs [10 0 R 11 0 R 12 0 R]/D <</Name (Default)>>>>"
        );
        assert!(is_gone(&editor, 20) && is_gone(&editor, 22) && !is_gone(&editor, 10));
        assert!(!editor.remove_layer_configuration(0));
    }

    /// The configuration that is chosen is the one the document opens in, the one it opened in
    /// has its place, and each shows, lists and collects what it did, whatever it left to the
    /// other to say.
    #[test]
    fn the_configuration_chosen_takes_the_place_of_the_first() {
        for (rest, extra) in [
            (
                "/D << /Name (Default) /Order [10 0 R 11 0 R] /RBGroups [[10 0 R 11 0 R]] \
                 /OFF [10 0 R] >> /Configs [<< /Name (All) /RBGroups [] >> \
                 << /Name (None) /BaseState /OFF >> << /Name (Same) /BaseState /Unchanged \
                 /ON [12 0 R] /Order [12 0 R] >>]",
                "",
            ),
            (
                "/D 20 0 R /Configs 24 0 R",
                "20 0 obj\n<< /Name (Default) /OFF [12 0 R] >>\nendobj\n\
                 21 0 obj\n<< /Name (First) /Order 25 0 R /RBGroups [[11 0 R 12 0 R]] \
                 /OFF [11 0 R] >>\nendobj\n\
                 22 0 obj\n<< /Name (Second) /BaseState /OFF /ON [10 0 R] /Order null >>\nendobj\n\
                 24 0 obj\n[21 0 R 22 0 R << /BaseState /OFF >>]\nendobj\n\
                 25 0 obj\n[[(Text) 10 0 R] 11 0 R]\nendobj\n",
            ),
            // The first of them is the one that the document opens in.
            (
                "/D 20 0 R /Configs [20 0 R << /Name (Direct) /OFF [10 0 R 13 0 R] >> 21 0 R]",
                "20 0 obj\n<< /Name (Default) /Order [12 0 R] >>\nendobj\n\
                 21 0 obj\n<< /Name (First) /BaseState /OFF /Order [10 0 R] >>\nendobj\n",
            ),
            ("/Configs [<< /OFF [10 0 R] >>]", ""),
        ] {
            let count = shown(&layered(rest, extra)).len() - 1;
            for chosen in 0..count {
                let mut editor = layered(rest, extra);
                let before = shown(&editor);
                assert!(
                    editor.choose_layer_configuration(chosen),
                    "{chosen} of {rest}"
                );
                let after = shown(&editor);
                assert_eq!(after.len(), before.len());
                let (first, others) = after.split_first().expect("the first");
                assert_eq!(first, &before[chosen + 1], "{chosen} of {rest}");
                let has_every = rest.contains("[20 0 R");
                for (index, (after, before)) in others.iter().zip(&before[1..]).enumerate() {
                    let is_first = index == chosen && !has_every;
                    let expected = if is_first {
                        &shown(&layered(rest, extra))[0]
                    } else {
                        before
                    };
                    // What leaves a layer as it is does so from the new first one, as every one
                    // does with a group that the document does not list and it does not name.
                    let relative = rest.contains("/Unchanged") && index == 2 && !is_first;
                    let layers = |states: &BTreeMap<u32, bool>| -> Vec<(u32, bool)> {
                        let listed = |(group, _): &(u32, bool)| *group != NONE.num;
                        let states = states.iter().map(|(group, on)| (*group, *on));
                        states.filter(listed).collect()
                    };
                    if !relative {
                        let (after, expected) = (layers(&after.0), layers(&expected.0));
                        assert_eq!(after, expected, "{index}, {chosen} of {rest}");
                    }
                    assert_eq!(
                        (&after.1, &after.2),
                        (&expected.1, &expected.2),
                        "{index}, {chosen}"
                    );
                }
                // The first says it all itself, in the one way it may.
                let content = editor.optional_content().expect("layers");
                for key in [&b"BaseState"[..], b"ON"] {
                    assert!(content.configuration.get(editor.intern(key)).is_none());
                }
            }
        }
    }

    /// Choosing the one that the document opens in changes nothing, and one that is for another
    /// intent than viewing cannot be chosen.
    #[test]
    fn a_document_opens_in_a_configuration_for_viewing() {
        let mut editor = layered(
            "/D 20 0 R /Configs [20 0 R 5 << /Intent /Design >> << /Intent [] >> \
             << /Intent [/View /All] >> << /Intent [/View] >>]",
            "20 0 obj\n<< /Name (Default) >>\nendobj\n",
        );
        assert!(editor.choose_layer_configuration(0));
        for none in [1, 2, 3, 4, 6] {
            assert!(!editor.choose_layer_configuration(none), "{none}");
        }
        assert!(!editor.is_dirty());
        assert!(editor.choose_layer_configuration(5));
        assert_eq!(
            stated(&editor),
            "<</OCGs [10 0 R 11 0 R 12 0 R]/D <</Intent [/View]>>/Configs [<</Name (Default)>> 5 \
             <</Intent /Design>> <</Intent []>> <</Intent [/View /All]>> <</Intent [/View]>>]>>"
        );
    }

    /// An order, the collections, a lock and a state are said in the configuration they are
    /// asked for in, and taken back leave it as another has them.
    #[test]
    fn a_configuration_is_changed_where_it_is() {
        let rest = "/D << /OFF [11 0 R] >> /Configs [20 0 R << /BaseState /OFF >> \
                    << /BaseState /Unchanged >>]";
        let mut editor = layered(rest, "20 0 obj\n<< /Name (First) >>\nendobj\n");
        let order = [
            LayerEntry::Layer(A, vec![layer(B)]),
            LayerEntry::Label("X".into(), vec![]),
        ];
        assert!(editor.set_layer_order(Some(0), Some(&order)));
        assert!(
            !editor.has_changed(ObjRef::new(1, 0)),
            "the object it is alone"
        );
        assert!(editor.set_layer_order(None, Some(&[layer(C)])));
        assert!(editor.set_layer_locked(Some(1), B, true));
        assert!(editor.set_layer_locked(Some(1), B, true));
        assert!(editor.set_layer_locked(None, C, true) && editor.set_layer_locked(None, C, false));
        for (configuration, group, visible) in [
            (1, A, true),
            (1, C, true),
            (1, C, false),
            (2, A, true),
            (2, B, false),
            (0, C, false),
        ] {
            assert!(editor.set_layer_visible_in(Some(configuration), group, visible));
        }
        let others = "<</Name (First)/Order [10 0 R [11 0 R] [(X)]]/OFF [12 0 R]>> \
                      <</BaseState /OFF/Locked [11 0 R]/ON [10 0 R]>> \
                      <</BaseState /Unchanged/ON [10 0 R]/OFF [11 0 R]>>";
        let with = |first: &str, others: &str| {
            let first = format!("/D <</OFF [11 0 R]{first}>>");
            format!("<</OCGs [10 0 R 11 0 R 12 0 R]{first}/Configs [{others}]>>")
        };
        assert_eq!(stated(&editor), with("/Order [12 0 R]", others));

        // As it opens B is off, and in the others one of the two at most is on.
        assert!(!editor.set_radio_layers(None, Some(&[vec![A, C]])));
        assert!(
            !editor.set_radio_layers(None, Some(&[vec![A, B]])),
            "the first has both on"
        );
        assert!(editor.set_radio_layers(Some(0), Some(&[])));
        assert!(editor.set_radio_layers(None, Some(&[vec![A, B]])));
        assert!(
            !editor.set_radio_layers(Some(0), None),
            "it would have both on"
        );
        // Turned on, B turns A off, where the two are a collection.
        for configuration in [None, Some(0), Some(1), Some(2)] {
            assert!(editor.set_layer_visible_in(configuration, B, true));
        }
        assert_eq!(
            stated(&editor),
            "<</OCGs [10 0 R 11 0 R 12 0 R]/D <</OFF [10 0 R]/Order [12 0 R]\
             /RBGroups [[10 0 R 11 0 R]]>>/Configs [\
             <</Name (First)/Order [10 0 R [11 0 R] [(X)]]/OFF [12 0 R]/RBGroups []>> \
             <</BaseState /OFF/Locked [11 0 R]/ON [11 0 R]>> \
             <</BaseState /Unchanged/ON [11 0 R]/OFF [10 0 R]>>]>>"
        );
        assert!(editor.set_radio_layers(None, None));
        assert!(editor.set_radio_layers(Some(0), None));
        assert!(editor.set_layer_order(Some(0), None));
        assert!(editor.set_layer_order(None, None));
        let left = stated(&editor);
        assert!(
            !left.contains("/RBGroups") && !left.contains("/Order"),
            "{left}"
        );

        let was = stated(&editor);
        for refused in [
            editor.set_layer_order(Some(3), None),
            editor.set_layer_order(None, Some(&[layer(NONE)])),
            editor.set_radio_layers(None, Some(&[vec![A, NONE]])),
            editor.set_radio_layers(Some(1), Some(&[vec![A]])),
            editor.set_layer_locked(None, NONE, true),
            editor.set_layer_visible_in(Some(9), A, true),
            editor.set_layer_visible_in(None, NONE, true),
        ] {
            assert!(!refused);
        }
        assert_eq!(stated(&editor), was);
    }
}
