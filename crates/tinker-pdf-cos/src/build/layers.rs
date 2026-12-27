//! The layers of a document being built (8.11), beside the content that is drawn in them: content
//! that several of them decide about, the other ways they may be shown, and the order they are
//! listed in.
//!
//! Feature documentation: `docs/features/creation.md`, *Layers*.

use super::{ArchivalRefusal, DocumentBuilder, LayerId};
use crate::layers::{
    clash, listed, Configuration, LayerBase, LayerEntry, LayerMembership, NewLayerConfiguration,
    Order, States, Writing, MAX_CONFIGURATIONS,
};
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};

/// What is said of the layers of a document being built.
#[derive(Default)]
pub(super) struct Layering {
    /// How many memberships there are.
    memberships: u32,
    /// The order they are listed in where the document is opened, where one is said.
    order: Option<Order>,
    /// The collections of which one at most is on, there and in each of `others` that has none of
    /// its own.
    collections: Vec<Vec<ObjRef>>,
    /// The layers that a reader's user cannot turn there.
    locked: Vec<ObjRef>,
    /// The other configurations.
    others: Vec<Configuration>,
}

/// What the configuration is called that a document opens in.
const OPENED: &str = "Default";

impl DocumentBuilder {
    /// Adds content that several layers decide about: an optional content membership dictionary
    /// (8.11.2.2). What it returns is drawn into with [`super::PageBuilder::optional`], as a
    /// layer is, by the pages begun after this call.
    ///
    /// Returns `None`, adding nothing, where `membership` names no layer, or something that is
    /// none of this builder's layers (a membership is no layer), and where its expression has an
    /// operator with nothing to hold, more operands of one than 256 or more operators in one
    /// another than sixteen, which nothing here would read back.
    ///
    /// A mark that a draft has and the finished drawing has not, whatever else is shown of it:
    ///
    /// ```
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder};
    /// use tinker_pdf_cos::{LayerExpression, LayerMembership};
    ///
    /// let mut builder = DocumentBuilder::new();
    /// let finished = builder.add_layer("Finished", false).ok_or("no layers")?;
    /// let is_draft = LayerExpression::Not(Box::new(LayerExpression::Layer(finished)));
    /// let draft = builder.add_layer_membership(&LayerMembership::when(is_draft));
    /// let draft = draft.ok_or("no such layer")?;
    /// builder.add_page(200.0, 100.0, |page| {
    ///     assert!(page.optional(draft, |page| page.raw(b"0 0 200 5 re f")));
    /// });
    /// # let doc = CosDocument::open(builder.finish())?;
    /// # let page = pages::at(&doc, 0).ok_or("no page")?;
    /// # let content = String::from_utf8(pages::content_bytes(&doc, &page))?;
    /// # assert!(content.starts_with("/OC /"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn add_layer_membership(
        &mut self,
        membership: &LayerMembership<LayerId>,
    ) -> Option<LayerId> {
        let dict = self.of_layers(|writing| writing.membership(membership))?;
        let id = LayerId {
            builder: self.serial,
            index: self.layering.memberships,
            is_membership: true,
        };
        self.layering.memberships = id.index.checked_add(1)?;
        let reference = self.allocate();
        self.objects.insert(reference.num, Object::Dict(dict));
        self.resources.properties.push((id.resource(), reference));
        Some(id)
    }

    /// Adds another way that the document's layers may be shown than the one it is opened in, an
    /// entry of `/Configs` (8.11.4.3), and returns its index among them, which is what a render
    /// chooses it by. Layers added after this call are in it as its `base` has them.
    ///
    /// Returns `None`, adding nothing:
    ///
    /// - where it has no name, or is to have a layer both on and off;
    /// - where it names something that is none of this builder's layers, and where there is no
    ///   layer yet;
    /// - where it has more than one layer on of a collection of which one at most may be, its own
    ///   or, where it has none, the document's ([`DocumentBuilder::set_radio_layers`]);
    /// - where its order or its collections are refused by
    ///   [`DocumentBuilder::set_layer_order`] and [`DocumentBuilder::set_radio_layers`];
    /// - past the 256 configurations that are read;
    /// - under an [`super::ArchivalProfile`], where another has its name, `Default` being that of
    ///   the way the document opens in. [`DocumentBuilder::refusals`] records
    ///   [`ArchivalRefusal::LayerConfigurationName`].
    ///
    /// A map that a reader may see by day or by night, and a second night that would have a layer
    /// both on and off:
    ///
    /// ```
    /// # use tinker_pdf_cos::DocumentBuilder;
    /// use tinker_pdf_cos::NewLayerConfiguration;
    ///
    /// let mut builder = DocumentBuilder::new();
    /// let streets = builder.add_layer("Streets", true).ok_or("no layers")?;
    /// let lamps = builder.add_layer("Lamps", false).ok_or("no layers")?;
    /// let day = NewLayerConfiguration { off: vec![lamps], ..NewLayerConfiguration::new("Day") };
    /// let night = NewLayerConfiguration::new("Night");
    /// assert_eq!(builder.add_layer_configuration(&day), Some(0));
    /// assert_eq!(builder.add_layer_configuration(&night), Some(1));
    ///
    /// let torn = NewLayerConfiguration { on: vec![streets], off: vec![streets], ..night };
    /// assert_eq!(builder.add_layer_configuration(&torn), None);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn add_layer_configuration(
        &mut self,
        configuration: &NewLayerConfiguration<LayerId>,
    ) -> Option<usize> {
        let new = self.of_layers(|writing| writing.configuration(configuration))?;
        let index = self.layering.others.len();
        if self.layers.is_empty() || index >= MAX_CONFIGURATIONS {
            return None;
        }
        let (opened, shown) = (self.opened_states().shown(), new.states.shown());
        let collections = new.collections.as_ref();
        let collections = collections.unwrap_or(&self.layering.collections);
        if clash(collections, |group| {
            shown.has_on(group, opened.has_on(group, true))
        }) {
            return None;
        }
        let mut others = self.layering.others.iter();
        let is_taken = new.name == OPENED || others.any(|other| other.name == new.name);
        if self.profile.is_some() && is_taken {
            self.refuse(ArchivalRefusal::LayerConfigurationName { name: new.name });
            return None;
        }
        self.layering.others.push(new);
        Some(index)
    }

    /// Sets the order a reader lists the document's layers in where it opens it, and in each
    /// configuration that has none of its own (`/Order`, 8.11.4.3): layers under one another, and
    /// texts that are none over what stands under them. A layer it does not name is not listed,
    /// though it is as much a layer. Without this call every layer is listed, one after another
    /// as they were added.
    ///
    /// Returns false, changing nothing, where `order` names something that is none of this
    /// builder's layers, and where it has more than 4080 entries or more than sixteen lists in
    /// one another, itself among them, which nothing here would read back.
    ///
    /// Under an [`super::ArchivalProfile`] an order has to name every layer (ISO 19005-2 6.9),
    /// which [`DocumentBuilder::finish_archival`] looks at.
    ///
    /// The pipes under a heading of their own, and the walls after them:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, Object, PdfString};
    /// use tinker_pdf_cos::LayerEntry;
    ///
    /// let mut builder = DocumentBuilder::new();
    /// let walls = builder.add_layer("Walls", true).ok_or("no layers")?;
    /// let water = builder.add_layer("Water", true).ok_or("no layers")?;
    /// let gas = builder.add_layer("Gas", true).ok_or("no layers")?;
    /// let line = |layer| LayerEntry::Layer(layer, Vec::new());
    /// let pipes = LayerEntry::Label("Pipes".to_string(), vec![line(water), line(gas)]);
    /// assert!(builder.set_layer_order(&[pipes, line(walls)]));
    ///
    /// builder.add_page(200.0, 100.0, |_| {});
    /// let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let heading = editor.object_at("/Root/OCProperties/D/Order/0/0")?;
    /// assert_eq!(heading, Object::String(PdfString::literal(b"Pipes".to_vec())));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_layer_order(&mut self, order: &[LayerEntry<LayerId>]) -> bool {
        let order = self.of_layers(|writing| writing.order(order));
        let is_one = order.is_some();
        self.layering.order = order.or(self.layering.order.take());
        is_one
    }

    /// Sets the collections of layers of which one at most is on at a time (`/RBGroups`,
    /// 8.11.4.3), where the document is opened and in each configuration that has none of its
    /// own: a reader that turns one on turns the others of it off. A layer may be in several.
    ///
    /// Returns false, changing nothing, where one names fewer than two layers or something that
    /// is none of this builder's; where they name more than 65 536 in all; and where more than
    /// one layer of one is on already, as the document opens or in a configuration that would
    /// have them.
    ///
    /// A page in two languages, one of which is shown at a time:
    ///
    /// ```
    /// # use tinker_pdf_cos::DocumentBuilder;
    /// let mut builder = DocumentBuilder::new();
    /// let english = builder.add_layer("English", true).ok_or("no layers")?;
    /// let german = builder.add_layer("Deutsch", false).ok_or("no layers")?;
    /// assert!(builder.set_radio_layers(&[vec![english, german]]));
    ///
    /// let french = builder.add_layer("Français", true).ok_or("no layers")?;
    /// // Two of them would be shown as the document opens.
    /// assert!(!builder.set_radio_layers(&[vec![english, german, french]]));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_radio_layers(&mut self, radio_groups: &[Vec<LayerId>]) -> bool {
        let Some(collections) = self.of_layers(|writing| writing.collections(radio_groups)) else {
            return false;
        };
        let opened = self.opened_states().shown();
        let mut others = self.layering.others.iter();
        let is_clashing = clash(&collections, |group| opened.has_on(group, true))
            || others.any(|other| {
                let shown = other.states.shown();
                other.collections.is_none()
                    && clash(&collections, |group| {
                        shown.has_on(group, opened.has_on(group, true))
                    })
            });
        if !is_clashing {
            self.layering.collections = collections;
        }
        !is_clashing
    }

    /// Keeps a reader's user from turning `layer` on or off where the document is opened
    /// (`/Locked`, 8.11.4.3). Another configuration says for itself which layers are so
    /// ([`NewLayerConfiguration::locked`]).
    ///
    /// Returns false, changing nothing, where `layer` is none of this builder's layers.
    ///
    /// A warning that stays where it is:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
    /// let mut builder = DocumentBuilder::new();
    /// let warning = builder.add_layer("Not to scale", true).ok_or("no layers")?;
    /// assert!(builder.lock_layer(warning));
    ///
    /// builder.add_page(200.0, 100.0, |page| {
    ///     page.optional(warning, |page| page.raw(b"0 0 200 5 re f"));
    /// });
    /// let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let locked = editor.object_at("/Root/OCProperties/D/Locked")?;
    /// assert_eq!(locked.as_array().map(|all| all.len()), Some(1));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn lock_layer(&mut self, layer: LayerId) -> bool {
        let group = self.group_of(layer);
        if let Some(group) = group.filter(|group| !self.layering.locked.contains(group)) {
            self.layering.locked.push(group);
        }
        group.is_some()
    }

    /// What `write` makes of what is said of this builder's layers.
    fn of_layers<T>(&self, write: impl FnOnce(&Writing<'_, LayerId>) -> T) -> T {
        write(&Writing {
            name: &|bytes| self.names.intern(bytes),
            group: &|layer| self.group_of(*layer),
            version: self.declared_version(),
        })
    }

    /// The optional content group that `layer` is; `None` of a membership, and of what another
    /// builder made.
    fn group_of(&self, layer: LayerId) -> Option<ObjRef> {
        let is_own = layer.builder == self.serial && !layer.is_membership;
        let own = self.layers.get(layer.index as usize).filter(|_| is_own);
        own.map(|(group, _)| *group)
    }

    /// The states the layers are in where the document is opened.
    fn opened_states(&self) -> States {
        let hidden = self.layers.iter().filter(|(_, visible)| !visible);
        States {
            base: LayerBase::On,
            on: Vec::new(),
            off: hidden.map(|(group, _)| *group).collect(),
        }
    }

    /// The catalog's `/OCProperties` (8.11.4.2), where the document has a layer: `/OCGs` lists
    /// every group; `/D` is the configuration that a reader applies as it opens the file, whose
    /// `/OFF` alone says what is hidden, its `/BaseState` being `/ON` as it has to be there; and
    /// `/Configs` has the others.
    pub(super) fn layer_properties(&self) -> Option<Dict> {
        let every: Vec<ObjRef> = self.layers.iter().map(|(group, _)| *group).collect();
        if every.is_empty() {
            return None;
        }
        let name = |bytes: &[u8]| -> Name { self.names.intern(bytes) };
        let version = self.declared_version();
        let said = &self.layering;
        let opened = Configuration {
            name: OPENED.to_string(),
            creator: None,
            states: self.opened_states(),
            order: Some(said.order.clone().unwrap_or_else(|| Order::of(&every))),
            collections: (!said.collections.is_empty()).then(|| said.collections.clone()),
            locked: said.locked.clone(),
        };
        let mut properties = Dict::new();
        properties.insert(name(b"OCGs"), listed(&every));
        properties.insert(name(b"D"), Object::Dict(opened.dict(&name, version)));
        if !said.others.is_empty() {
            let others = said.others.iter();
            let others = others.map(|other| Object::Dict(other.dict(&name, version)));
            properties.insert(name(b"Configs"), Object::Array(others.collect()));
        }
        Some(properties)
    }

    /// What ISO 19005-2 6.9 does not have of the orders the layers are listed in: that one leaves
    /// a layer out.
    pub(super) fn refused_order(&self) -> Option<ArchivalRefusal> {
        let is_short = |order: Option<&Order>| {
            order.is_some_and(|order| {
                let mut layers = self.layers.iter();
                layers.any(|(group, _)| !order.groups.contains(group))
            })
        };
        if is_short(self.layering.order.as_ref()) {
            return Some(ArchivalRefusal::LayerOrder {
                configuration: None,
            });
        }
        let mut others = self.layering.others.iter();
        let short = others.position(|other| is_short(other.order.as_ref()))?;
        Some(ArchivalRefusal::LayerOrder {
            configuration: Some(short),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{ArchivalLevel, ArchivalPart, ArchivalProfile, DeviceSpace, PageBuilder};
    use crate::layers::{LayerExpression, LayerPolicy};
    use crate::CosDocument;

    fn opened(builder: DocumentBuilder) -> CosDocument {
        crate::written_support::authored("a document of layers", builder.finish())
    }

    /// A builder of three layers, the second of them hidden.
    fn layered() -> (DocumentBuilder, [LayerId; 3]) {
        let mut builder = DocumentBuilder::new();
        let layers = [("A", true), ("B", false), ("C", true)];
        let layers = layers.map(|(name, shown)| builder.add_layer(name, shown).expect("a layer"));
        (builder, layers)
    }

    /// The catalog's `/OCProperties` as it is written.
    fn stated(doc: &CosDocument) -> String {
        let catalog = doc.catalog().expect("a catalog");
        let properties = doc.resolve_key(&catalog, doc.intern(b"OCProperties"));
        let mut out = Vec::new();
        crate::write::write_object(&mut out, &properties, doc.names_table());
        String::from_utf8(out).expect("text")
    }

    /// What several layers decide about is drawn into by a name of its own, and is no layer: it
    /// is in none of the lists of them, and nothing that asks for one takes it.
    #[test]
    fn a_membership_is_drawn_into_and_is_no_layer() {
        let (mut builder, [a, b, _]) = layered();
        let both = LayerMembership::new(LayerPolicy::AllOn, [a, b]);
        let both = builder.add_layer_membership(&both).expect("a membership");
        let neither = LayerExpression::Not(Box::new(LayerExpression::Or(vec![
            LayerExpression::Layer(a),
            LayerExpression::Layer(b),
        ])));
        let neither = LayerMembership::when(neither);
        let neither = builder
            .add_layer_membership(&neither)
            .expect("a membership");
        assert_ne!(both, neither);
        let draw = |page: &mut PageBuilder| page.raw(b"0 0 1 1 re f");
        builder.add_page(20.0, 20.0, |page| {
            for layer in [a, both, neither] {
                assert!(page.optional(layer, draw));
            }
        });

        for refused in [
            LayerMembership::new(LayerPolicy::AnyOn, [both]),
            LayerMembership::when(LayerExpression::Layer(both)),
            LayerMembership::new(LayerPolicy::AnyOn, []),
        ] {
            assert!(builder.add_layer_membership(&refused).is_none());
        }
        let named = |layer: LayerId| NewLayerConfiguration {
            on: vec![layer],
            ..NewLayerConfiguration::new("Named")
        };
        assert!(builder.add_layer_configuration(&named(both)).is_none());
        assert!(!builder.set_layer_order(&[LayerEntry::Layer(both, Vec::new())]));
        assert!(!builder.set_radio_layers(&[vec![a, both]]));
        assert!(!builder.lock_layer(both));

        let doc = opened(builder);
        let content = crate::pages::collect(&doc);
        let content = crate::pages::content_bytes(&doc, content.first().expect("a page"));
        assert_eq!(
            String::from_utf8_lossy(&content),
            "/OC /OC0 BDC\n0 0 1 1 re f\nEMC\n/OC /OM0 BDC\n0 0 1 1 re f\nEMC\n\
             /OC /OM1 BDC\n0 0 1 1 re f\nEMC\n\n"
        );
        assert_eq!(
            stated(&doc),
            "<</OCGs [3 0 R 4 0 R 5 0 R]/D <</Name (Default)/Order [3 0 R 4 0 R 5 0 R]\
             /OFF [4 0 R]>>>>"
        );
    }

    /// What another builder made is none of this one's layers, though this one has a layer at
    /// the same place.
    #[test]
    fn a_layer_of_another_builder_is_named_by_none() {
        let (mut builder, [a, ..]) = layered();
        let (_, [_, foreign, _]) = layered();
        let either = LayerMembership::new(LayerPolicy::AnyOn, [a, foreign]);
        assert!(builder.add_layer_membership(&either).is_none());
        let configuration = NewLayerConfiguration {
            locked: vec![foreign],
            ..NewLayerConfiguration::new("Named")
        };
        assert!(builder.add_layer_configuration(&configuration).is_none());
        assert!(!builder.set_layer_order(&[LayerEntry::Layer(foreign, Vec::new())]));
        assert!(!builder.set_radio_layers(&[vec![a, foreign]]));
        assert!(!builder.lock_layer(foreign));
        let doc = opened(builder);
        assert_eq!(
            stated(&doc),
            "<</OCGs [3 0 R 4 0 R 5 0 R]/D <</Name (Default)/Order [3 0 R 4 0 R 5 0 R]\
             /OFF [4 0 R]>>>>"
        );
    }

    /// Of a collection one layer at most is on, as the document opens and in every configuration
    /// that has the collection, whichever of the two is said first.
    #[test]
    fn one_layer_at_most_of_a_collection_is_on() {
        let named =
            |name: &str, base: LayerBase, on: &[LayerId], off: &[LayerId]| NewLayerConfiguration {
                base,
                on: on.to_vec(),
                off: off.to_vec(),
                ..NewLayerConfiguration::new(name)
            };
        let (mut builder, [a, b, c]) = layered();
        assert!(!builder.set_radio_layers(&[vec![a, c]]), "both are on");
        assert!(builder.set_radio_layers(&[vec![a, b], vec![b, c]]));
        let mut add = |configuration| builder.add_layer_configuration(&configuration);
        assert_eq!(add(named("All", LayerBase::On, &[], &[])), None);
        assert_eq!(add(named("Two", LayerBase::Off, &[b, c], &[])), None);
        assert_eq!(
            add(named("As opened", LayerBase::Unchanged, &[], &[])),
            Some(0)
        );
        assert_eq!(add(named("Its own", LayerBase::Unchanged, &[b], &[])), None);
        assert_eq!(add(named("One", LayerBase::Off, &[b], &[])), Some(1));
        let own = NewLayerConfiguration {
            radio_groups: Some(Vec::new()),
            ..named("Free", LayerBase::On, &[], &[])
        };
        assert_eq!(add(own), Some(2));

        // Those that have none of their own have the new ones, of which "One" has two on.
        assert!(builder.set_radio_layers(&[]));
        let mut add = |configuration| builder.add_layer_configuration(&configuration);
        assert_eq!(add(named("Two", LayerBase::Off, &[b, c], &[])), Some(3));
        assert!(!builder.set_radio_layers(&[vec![b, c]]));
        assert!(builder.set_radio_layers(&[vec![a, b]]));
        assert_eq!(
            stated(&opened(builder)),
            "<</OCGs [3 0 R 4 0 R 5 0 R]/D <</Name (Default)/Order [3 0 R 4 0 R 5 0 R]\
             /OFF [4 0 R]/RBGroups [[3 0 R 4 0 R]]>>/Configs [\
             <</Name (As opened)/BaseState /Unchanged>> \
             <</Name (One)/BaseState /OFF/ON [4 0 R]>> \
             <</Name (Free)/RBGroups []>> \
             <</Name (Two)/BaseState /OFF/ON [4 0 R 5 0 R]>>]>>"
        );
    }

    /// Without a layer there is no way to show them, and past the ones that are read there is no
    /// other.
    #[test]
    fn a_configuration_is_of_layers_and_of_those_that_are_read() {
        let mut none = DocumentBuilder::new();
        let any = NewLayerConfiguration::new("Any");
        assert_eq!(none.add_layer_configuration(&any), None);
        assert!(none.set_layer_order(&[]) && none.set_radio_layers(&[]));
        none.add_page(20.0, 20.0, |_| {});
        assert_eq!(stated(&opened(none)), "null");

        let (mut builder, _) = layered();
        for index in 0..MAX_CONFIGURATIONS {
            assert_eq!(builder.add_layer_configuration(&any), Some(index));
        }
        assert_eq!(builder.add_layer_configuration(&any), None);
    }

    /// ISO 19005-2 6.9: every configuration has a name that no other has, and an order that is
    /// said names every layer.
    #[test]
    fn an_archived_document_names_each_configuration_and_orders_every_layer() {
        let archival = || {
            let mut builder = DocumentBuilder::archival(ArchivalProfile {
                part: ArchivalPart::Two,
                level: Some(ArchivalLevel::B),
                destination_profile: vec![0; 128],
                destination_space: DeviceSpace::Rgb,
                output_condition: "sRGB".to_string(),
                language: None,
            });
            let layers = ["A", "B"].map(|name| builder.add_layer(name, true).expect("a layer"));
            (builder, layers)
        };
        let named = |name: &str| NewLayerConfiguration::new(name);
        let entry = |layer: LayerId| LayerEntry::Layer(layer, Vec::new());

        let (mut builder, [a, b]) = archival();
        assert_eq!(builder.add_layer_configuration(&named("Print")), Some(0));
        for taken in ["Print", "Default"] {
            assert_eq!(builder.add_layer_configuration(&named(taken)), None);
        }
        let taken = |name: &str| ArchivalRefusal::LayerConfigurationName {
            name: name.to_string(),
        };
        assert_eq!(builder.refusals(), &[taken("Print"), taken("Default")]);
        assert!(builder.set_layer_order(&[entry(b), entry(a)]));
        assert!(builder.finish_archival().is_ok());

        let (mut builder, [_, b]) = archival();
        assert!(builder.set_layer_order(&[entry(b)]));
        let short = ArchivalRefusal::LayerOrder {
            configuration: None,
        };
        assert_eq!(builder.finish_archival().err(), Some(short.clone()));
        assert_eq!(short.clause(), "6.9");

        let (mut builder, [a, _]) = archival();
        let configuration = NewLayerConfiguration {
            order: Some(vec![entry(a)]),
            ..named("One")
        };
        assert_eq!(builder.add_layer_configuration(&configuration), Some(0));
        let short = ArchivalRefusal::LayerOrder {
            configuration: Some(0),
        };
        assert_eq!(builder.finish_archival().err(), Some(short));
    }
}
