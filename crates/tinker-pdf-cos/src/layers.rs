//! What is authored of optional content (8.11) beside the layers themselves: content that several
//! layers decide about, the other ways a document's layers may be shown, and the order a reader
//! lists them in.
//!
//! A builder says these of the layers it hands out ([`crate::LayerId`]) and an editor of the
//! groups its document has ([`ObjRef`]). Both say them in the types here, whatever they name a
//! layer by, and both have them judged and written here.
//!
//! Feature documentation: `docs/features/document-model.md`, *Optional content*.

use std::collections::BTreeSet;

use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::text_string::encode_text_string;

/// How many arrays deep an expression and an order are written, which is as deep as both are read.
const MAX_DEPTH: usize = 16;

/// How many layers a membership is read to name, and how many operands an operator of an
/// expression is read to have: one of more is not understood.
const MAX_OPERANDS: usize = 256;

/// How many entries an order may have in all: the 4096 that are read, less the arrays that may be
/// open around the last of them, each of which counts as one while it is.
const MAX_ENTRIES: usize = 4096 - MAX_DEPTH;

/// How many layers the collections of a configuration are read to name in all, themselves among
/// them.
pub(crate) const MAX_COLLECTED: usize = 1 << 16;

/// How many of a document's other configurations are read.
pub(crate) const MAX_CONFIGURATIONS: usize = 256;

/// When content that several layers decide about is seen: what an optional content membership
/// dictionary says (8.11.2.2).
///
/// [`LayerMembership::when`] makes one of what is to hold. `DocumentBuilder::add_layer_membership`
/// and `DocumentEditor::add_layer_membership` write one, and what they return stands wherever a
/// layer does that content is put in.
///
/// A dimension on a plan of a house, which is of use only beside the wall and the pipe that it
/// is between:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, Object};
/// use tinker_pdf_cos::{LayerMembership, LayerPolicy};
///
/// let mut builder = DocumentBuilder::new();
/// let walls = builder.add_layer("Walls", true).ok_or("no layers")?;
/// let pipes = builder.add_layer("Pipes", true).ok_or("no layers")?;
/// let both = LayerMembership::new(LayerPolicy::AllOn, vec![walls, pipes]);
/// let dimension = builder.add_layer_membership(&both).ok_or("no such layers")?;
/// builder.add_page(200.0, 100.0, |page| {
///     page.optional(dimension, |page| page.raw(b"20 50 m 80 50 l S"));
/// });
/// # let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let resources = "/Root/Pages/Kids/0/Resources/Properties";
/// # let written = editor.object_at(resources)?;
/// # let (key, _) = written.as_dict().ok_or("no layers")?.entries().last().ok_or("no layers")?;
/// # let key = editor.document().name_bytes(*key).ok_or("no name")?;
/// # let policy = editor.object_at(&format!("{resources}/{}/P", String::from_utf8_lossy(&key)))?;
/// # assert_eq!(policy, Object::Name(editor.intern(b"AllOn")));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerMembership<L> {
    /// The layers that `policy` is about, `/OCGs`.
    pub layers: Vec<L>,
    /// How many of them have to be on, or off, `/P`.
    pub policy: LayerPolicy,
    /// What has to hold instead, `/VE`. A reader that knows it, which is one of PDF 1.6, goes by
    /// it alone; `layers` and `policy` are for one that does not, and may name none.
    pub expression: Option<LayerExpression<L>>,
}

/// How many of the layers of a [`LayerMembership`] have to be on, or off, for what is in it to be
/// seen (Table 99).
///
/// What a policy comes to, for a host that knows which layers are on:
///
/// ```
/// use tinker_pdf_cos::LayerPolicy;
///
/// let is_seen = |policy: LayerPolicy, on: &[bool]| match policy {
///     LayerPolicy::AllOn => on.iter().all(|on| *on),
///     LayerPolicy::AnyOn => on.iter().any(|on| *on),
///     LayerPolicy::AnyOff => on.iter().any(|on| !on),
///     LayerPolicy::AllOff => on.iter().all(|on| !on),
/// };
/// let (walls, pipes) = (true, false);
/// assert!(is_seen(LayerPolicy::default(), &[walls, pipes]));
/// assert!(!is_seen(LayerPolicy::AllOn, &[walls, pipes]));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LayerPolicy {
    /// Every one of them on.
    AllOn,
    /// One of them on, or more.
    #[default]
    AnyOn,
    /// One of them off, or more.
    AnyOff,
    /// Every one of them off.
    AllOff,
}

/// What has to hold of a document's layers for something to be seen: a visibility expression
/// (8.11.2.2).
///
/// Whether an expression holds, for a host that knows which layers are on:
///
/// ```
/// use tinker_pdf_cos::LayerExpression;
///
/// fn holds(expression: &LayerExpression<&str>, on: &[&str]) -> bool {
///     match expression {
///         LayerExpression::Layer(layer) => on.contains(layer),
///         LayerExpression::Not(one) => !holds(one, on),
///         LayerExpression::And(all) => all.iter().all(|one| holds(one, on)),
///         LayerExpression::Or(any) => any.iter().any(|one| holds(one, on)),
///     }
/// }
///
/// let no_draft = LayerExpression::Not(Box::new(LayerExpression::Layer("draft")));
/// let water = LayerExpression::And(vec![LayerExpression::Layer("water"), no_draft]);
/// assert!(holds(&water, &["water", "gas"]) && !holds(&water, &["water", "draft"]));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayerExpression<L> {
    /// This layer is on.
    Layer(L),
    /// This does not hold.
    Not(Box<LayerExpression<L>>),
    /// Every one of these holds, of which there has to be one.
    And(Vec<LayerExpression<L>>),
    /// One of these holds, or more.
    Or(Vec<LayerExpression<L>>),
}

/// Another way that a document's layers may be shown than the one it is opened in: an optional
/// content configuration, an entry of `/Configs` (8.11.4.3).
///
/// `DocumentBuilder::add_layer_configuration` and `DocumentEditor::add_layer_configuration`
/// write one, and return the index that a render chooses it by.
///
/// A plan of a house that opens with all of it, and that a plumber looks at with the pipes and
/// nothing else:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, Object};
/// use tinker_pdf_cos::{LayerBase, NewLayerConfiguration};
///
/// let mut builder = DocumentBuilder::new();
/// builder.add_layer("Walls", true).ok_or("no layers")?;
/// let pipes = builder.add_layer("Pipes", true).ok_or("no layers")?;
/// let plumber = NewLayerConfiguration {
///     base: LayerBase::Off,
///     on: vec![pipes],
///     ..NewLayerConfiguration::new("Plumber")
/// };
/// assert_eq!(builder.add_layer_configuration(&plumber), Some(0));
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let base = editor.object_at("/Root/OCProperties/Configs/0/BaseState")?;
/// # assert_eq!(base, Object::Name(editor.intern(b"OFF")));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewLayerConfiguration<L> {
    /// What a reader calls it. It has to say something.
    pub name: String,
    /// What made it.
    pub creator: Option<String>,
    /// How the layers are that neither `on` nor `off` names.
    pub base: LayerBase,
    /// The layers that are on in it.
    pub on: Vec<L>,
    /// The layers that are off in it.
    pub off: Vec<L>,
    /// The order it lists the layers in, or `None` for that of the way the document opens in.
    pub order: Option<Vec<LayerEntry<L>>>,
    /// Collections of layers of which one at most is on at a time: turning one on turns the
    /// others off. `None` for those of the way the document opens in.
    pub radio_groups: Option<Vec<Vec<L>>>,
    /// The layers that a reader's user cannot turn on or off in it.
    pub locked: Vec<L>,
}

impl<L> NewLayerConfiguration<L> {
    /// One that a reader calls `name`, in which every layer is on.
    pub fn new(name: impl Into<String>) -> NewLayerConfiguration<L> {
        NewLayerConfiguration {
            name: name.into(),
            creator: None,
            base: LayerBase::On,
            on: Vec::new(),
            off: Vec::new(),
            order: None,
            radio_groups: None,
            locked: Vec::new(),
        }
    }
}

/// How the layers are that a configuration does not name ([`NewLayerConfiguration::base`]).
///
/// How a layer is in a configuration that says nothing of it:
///
/// ```
/// use tinker_pdf_cos::LayerBase;
///
/// let is_on = |base: LayerBase, was_on: bool| match base {
///     LayerBase::On => true,
///     LayerBase::Off => false,
///     LayerBase::Unchanged => was_on,
/// };
/// let (walls, pipes) = (true, false);
/// assert_eq!([walls, pipes].map(|was_on| is_on(LayerBase::Unchanged, was_on)), [true, false]);
/// assert_eq!([walls, pipes].map(|was_on| is_on(LayerBase::Off, was_on)), [false, false]);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LayerBase {
    /// On.
    #[default]
    On,
    /// Off.
    Off,
    /// As they were before it.
    Unchanged,
}

/// A line of the list that a reader shows a document's layers in (`/Order`, Table 101).
///
/// The list of a reader's panel, each line as far in as it stands under others:
///
/// ```
/// use tinker_pdf_cos::LayerEntry;
///
/// fn lines(entries: &[LayerEntry<&str>], depth: usize, out: &mut Vec<String>) {
///     for entry in entries {
///         let (line, under) = match entry {
///             LayerEntry::Layer(layer, under) => (format!("[x] {layer}"), under),
///             LayerEntry::Label(label, under) => (label.clone(), under),
///         };
///         out.push(format!("{}{line}", "  ".repeat(depth)));
///         lines(under, depth + 1, out);
///     }
/// }
///
/// let pipes = ["Water", "Gas"].map(|layer| LayerEntry::Layer(layer, Vec::new()));
/// let panel = [LayerEntry::Label("Pipes".to_string(), pipes.to_vec())];
/// let mut shown = Vec::new();
/// lines(&panel, 0, &mut shown);
/// assert_eq!(shown, ["Pipes", "  [x] Water", "  [x] Gas"]);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayerEntry<L> {
    /// A layer, by its name, and what stands under it: its sublayers.
    Layer(L, Vec<LayerEntry<L>>),
    /// A text that is no layer, and what stands under it.
    Label(String, Vec<LayerEntry<L>>),
}

/// What a policy says of when an expression holds.
struct Stated<L> {
    /// The layers, each once.
    layers: Vec<L>,
    /// Whether they are to be on.
    on: bool,
    /// Whether all of them are to be, or any; `None` for a layer alone, of which the two say the
    /// same.
    all: Option<bool>,
    /// Whether it holds only where the expression does.
    is_all_of_it: bool,
}

impl<L: Clone + Ord> LayerExpression<L> {
    /// The most that a policy can say of when this holds, or does not where `holds` is false, and
    /// that holds wherever that does. `None` where there is nothing of the kind.
    fn stated(&self, holds: bool, depth: usize) -> Option<Stated<L>> {
        // What does not hold of all of them holds not of one, and the other way round.
        let (all, members) = match self {
            LayerExpression::Layer(layer) => {
                return Some(Stated {
                    layers: vec![layer.clone()],
                    on: holds,
                    all: None,
                    is_all_of_it: true,
                });
            }
            LayerExpression::Not(inner) if depth < MAX_DEPTH => {
                return inner.stated(!holds, depth + 1)
            }
            LayerExpression::And(members) => (holds, members),
            LayerExpression::Or(members) => (!holds, members),
            LayerExpression::Not(_) => return None,
        };
        if depth >= MAX_DEPTH {
            return None;
        }
        let members = members.iter().map(|member| member.stated(holds, depth + 1));
        let mut members: Vec<Option<Stated<L>>> = members.collect();
        if members.len() == 1 {
            return members.pop().flatten();
        }
        let count = members.len();
        let mut said: Vec<Stated<L>> = members.into_iter().flatten().collect();
        // Of several that hold together each holds, so those that go into one policy are one, and
        // the rest is left out: the layers that are on before those that are off. Of several of
        // which one holds each has to say something, and all of them of layers that are on, or
        // all of layers that are off.
        if all {
            let joins = |stated: &Stated<L>, on: bool| stated.on == on && stated.all != Some(false);
            let on = said.iter().any(|stated| joins(stated, true));
            if !on && !said.iter().any(|stated| joins(stated, false)) {
                let first = said.into_iter().next()?;
                return Some(Stated {
                    is_all_of_it: false,
                    ..first
                });
            }
            said.retain(|stated| joins(stated, on));
        }
        let on = said.first()?.on;
        if !all && (said.len() < count || said.iter().any(|stated| stated.on != on)) {
            return None;
        }
        let is_all_of_it = said.len() == count
            && said.iter().all(|stated| {
                let is_joined = stated.all.is_none_or(|its| its == all);
                stated.is_all_of_it && is_joined
            });
        let mut seen = BTreeSet::new();
        let layers = said.into_iter().flat_map(|stated| stated.layers);
        let layers: Vec<L> = layers.filter(|layer| seen.insert(layer.clone())).collect();
        Some(Stated {
            all: (layers.len() > 1).then_some(all),
            layers,
            on,
            is_all_of_it,
        })
    }
}

impl<L> LayerMembership<L> {
    /// Content that is seen as `policy` has it of `layers`.
    pub fn new(policy: LayerPolicy, layers: impl Into<Vec<L>>) -> LayerMembership<L> {
        LayerMembership {
            layers: layers.into(),
            policy,
            expression: None,
        }
    }
}

impl<L: Clone + Ord> LayerMembership<L> {
    /// Content that is seen where `expression` holds.
    ///
    /// Where a policy says the same of layers it is all that is said, which every reader of
    /// layers understands. Where none does, `expression` is said, and beside it, for a reader
    /// that knows no expression, the most that a policy can say without hiding from it what
    /// others see; which may be nothing.
    ///
    /// What a policy can say, and what none can:
    ///
    /// ```
    /// use tinker_pdf_cos::{LayerExpression, LayerMembership, LayerPolicy};
    ///
    /// let is_on = LayerExpression::Layer;
    /// let either = LayerMembership::when(LayerExpression::Or(vec![is_on("water"), is_on("gas")]));
    /// assert_eq!((either.policy, either.expression), (LayerPolicy::AnyOn, None));
    ///
    /// let no_draft = LayerExpression::Not(Box::new(is_on("draft")));
    /// let expression = LayerExpression::And(vec![is_on("water"), no_draft]);
    /// let final_water = LayerMembership::when(expression.clone());
    /// assert_eq!(final_water.expression, Some(expression)); // No policy says this.
    /// ```
    #[must_use]
    pub fn when(expression: LayerExpression<L>) -> LayerMembership<L> {
        let Some(stated) = expression.stated(true, 0) else {
            return LayerMembership {
                layers: Vec::new(),
                policy: LayerPolicy::default(),
                expression: Some(expression),
            };
        };
        LayerMembership {
            layers: stated.layers,
            policy: match (stated.on, stated.all) {
                (true, Some(true)) => LayerPolicy::AllOn,
                (true, _) => LayerPolicy::AnyOn,
                (false, Some(false)) => LayerPolicy::AnyOff,
                (false, _) => LayerPolicy::AllOff,
            },
            expression: (!stated.is_all_of_it).then_some(expression),
        }
    }
}

/// Which layers a configuration has on and which off (Table 101).
#[derive(Clone, Debug, Default)]
pub(crate) struct States {
    pub(crate) base: LayerBase,
    pub(crate) on: Vec<ObjRef>,
    pub(crate) off: Vec<ObjRef>,
}

impl States {
    pub(crate) fn shown(&self) -> Shown {
        Shown {
            base: self.base,
            on: crate::sort::set(self.on.iter().copied()),
            off: crate::sort::set(self.off.iter().copied()),
        }
    }
}

/// The states a configuration has layers in, to be asked of any number of them.
#[derive(Debug)]
pub(crate) struct Shown {
    base: LayerBase,
    on: BTreeSet<ObjRef>,
    off: BTreeSet<ObjRef>,
}

impl Shown {
    /// Whether it has `group` on, which was on `before` it or was not: off where both of its
    /// lists name it, as it is drawn.
    pub(crate) fn has_on(&self, group: ObjRef, before: bool) -> bool {
        if self.off.contains(&group) {
            return false;
        }
        self.on.contains(&group)
            || match self.base {
                LayerBase::On => true,
                LayerBase::Off => false,
                LayerBase::Unchanged => before,
            }
    }
}

/// Whether more than one layer of one of `collections`, each of which names a layer once, is on:
/// what their being a collection keeps from happening (Table 101).
pub(crate) fn clash(collections: &[Vec<ObjRef>], is_on: impl Fn(ObjRef) -> bool) -> bool {
    collections.iter().any(|collection| {
        let mut on = collection.iter().filter(|group| is_on(**group));
        on.nth(1).is_some()
    })
}

/// A configuration to be written, its layers the groups they are.
#[derive(Clone, Debug)]
pub(crate) struct Configuration {
    pub(crate) name: String,
    pub(crate) creator: Option<String>,
    pub(crate) states: States,
    pub(crate) order: Option<Order>,
    pub(crate) collections: Option<Vec<Vec<ObjRef>>>,
    pub(crate) locked: Vec<ObjRef>,
}

/// An order to be written.
#[derive(Clone, Debug, Default)]
pub(crate) struct Order {
    pub(crate) entries: Vec<Object>,
    /// The groups in it.
    pub(crate) groups: BTreeSet<ObjRef>,
}

impl Order {
    /// `groups` one after another.
    pub(crate) fn of(groups: &[ObjRef]) -> Order {
        Order {
            entries: groups.iter().copied().map(Object::Ref).collect(),
            groups: crate::sort::set(groups.iter().copied()),
        }
    }
}

/// What it takes to write what is said of the layers of a document.
pub(crate) struct Writing<'w, L> {
    /// The name that bytes are.
    pub(crate) name: &'w dyn Fn(&[u8]) -> Name,
    /// The group that a layer is; `None` of one that is no layer of the document.
    pub(crate) group: &'w dyn Fn(&L) -> Option<ObjRef>,
    /// The version of PDF that texts are written for.
    pub(crate) version: (u8, u8),
}

/// The groups as an array.
pub(crate) fn listed(groups: &[ObjRef]) -> Object {
    Object::Array(groups.iter().copied().map(Object::Ref).collect())
}

/// The collections as an array of arrays.
pub(crate) fn collected(collections: &[Vec<ObjRef>]) -> Object {
    let collections = collections.iter().map(|collection| listed(collection));
    Object::Array(collections.collect())
}

impl<L> Writing<'_, L> {
    fn text(&self, text: &str) -> Object {
        Object::String(encode_text_string(text, self.version))
    }

    /// The groups that `layers` are, each once; `None` where one is no layer.
    fn groups(&self, layers: &[L]) -> Option<Vec<ObjRef>> {
        let mut seen = BTreeSet::new();
        let mut groups = Vec::with_capacity(layers.len());
        for layer in layers {
            let group = (self.group)(layer)?;
            if seen.insert(group) {
                groups.push(group);
            }
        }
        Some(groups)
    }

    /// The dictionary that says `membership`; `None` where it names what is no layer, or none at
    /// all, and where its expression is none or more than is read.
    pub(crate) fn membership(&self, membership: &LayerMembership<L>) -> Option<Dict> {
        let groups = self.groups(&membership.layers)?;
        if groups.len() > MAX_OPERANDS || (groups.is_empty() && membership.expression.is_none()) {
            return None;
        }
        let mut dict = Dict::new();
        dict.insert(Name::TYPE, Object::Name((self.name)(b"OCMD")));
        if !groups.is_empty() {
            dict.insert((self.name)(b"OCGs"), listed(&groups));
            let policy = match membership.policy {
                LayerPolicy::AnyOn => None,
                LayerPolicy::AllOn => Some(&b"AllOn"[..]),
                LayerPolicy::AnyOff => Some(&b"AnyOff"[..]),
                LayerPolicy::AllOff => Some(&b"AllOff"[..]),
            };
            if let Some(policy) = policy {
                dict.insert((self.name)(b"P"), Object::Name((self.name)(policy)));
            }
        }
        if let Some(expression) = &membership.expression {
            let expression = match expression {
                // An expression is an array, which a layer alone is not.
                LayerExpression::Layer(layer) => {
                    self.operation(b"Or", vec![Object::Ref((self.group)(layer)?)])
                }
                expression => self.expression(expression, 0)?,
            };
            dict.insert((self.name)(b"VE"), expression);
        }
        Some(dict)
    }

    fn operation(&self, operator: &[u8], operands: Vec<Object>) -> Object {
        let operator = Object::Name((self.name)(operator));
        Object::Array(std::iter::once(operator).chain(operands).collect())
    }

    /// `expression` as an operand is written, `depth` arrays in.
    fn expression(&self, expression: &LayerExpression<L>, depth: usize) -> Option<Object> {
        let (operator, operands) = match expression {
            LayerExpression::Layer(layer) => return (self.group)(layer).map(Object::Ref),
            LayerExpression::Not(operand) => (&b"Not"[..], std::slice::from_ref(&**operand)),
            LayerExpression::And(operands) => (&b"And"[..], &operands[..]),
            LayerExpression::Or(operands) => (&b"Or"[..], &operands[..]),
        };
        if depth >= MAX_DEPTH || operands.is_empty() || operands.len() > MAX_OPERANDS {
            return None;
        }
        let operands = operands
            .iter()
            .map(|operand| self.expression(operand, depth + 1));
        Some(self.operation(operator, operands.collect::<Option<Vec<Object>>>()?))
    }

    /// `entries` as an order; `None` where one is no layer, and where there are more, or stand
    /// further in one another, than are read.
    pub(crate) fn order(&self, entries: &[LayerEntry<L>]) -> Option<Order> {
        let (mut count, mut groups) = (0, BTreeSet::new());
        let entries = self.entries(entries, 1, (&mut count, &mut groups))?;
        Some(Order { entries, groups })
    }

    /// The entries of an array of an order that is the `depth`th in, itself counted.
    fn entries(
        &self,
        entries: &[LayerEntry<L>],
        depth: usize,
        (count, groups): (&mut usize, &mut BTreeSet<ObjRef>),
    ) -> Option<Vec<Object>> {
        if depth > MAX_DEPTH {
            return None;
        }
        let mut out = Vec::with_capacity(entries.len());
        for entry in entries {
            *count += 1;
            if *count > MAX_ENTRIES {
                return None;
            }
            let (LayerEntry::Layer(_, under) | LayerEntry::Label(_, under)) = entry;
            let label = match entry {
                LayerEntry::Layer(layer, _) => {
                    let group = (self.group)(layer)?;
                    groups.insert(group);
                    out.push(Object::Ref(group));
                    None
                }
                LayerEntry::Label(text, _) => Some(self.text(text)),
            };
            // What stands under a layer is an array after it, and under a text an array that
            // begins with it.
            if label.is_some() || !under.is_empty() {
                let under = self.entries(under, depth + 1, (count, groups))?;
                out.push(Object::Array(label.into_iter().chain(under).collect()));
            }
        }
        Some(out)
    }

    /// The collections that `radio_groups` are; `None` where one has no two layers or names what
    /// is none, and where they name more than are read.
    pub(crate) fn collections(&self, radio_groups: &[Vec<L>]) -> Option<Vec<Vec<ObjRef>>> {
        let mut count = 0usize;
        let mut collections = Vec::with_capacity(radio_groups.len());
        for layers in radio_groups {
            count = count.saturating_add(layers.len()).saturating_add(1);
            let groups = self.groups(layers)?;
            if groups.len() < 2 || count > MAX_COLLECTED {
                return None;
            }
            collections.push(groups);
        }
        Some(collections)
    }

    /// `configuration` with its layers the groups they are; `None` where it has no name, where
    /// one of its layers is none, where one is to be both on and off, and where its order or its
    /// collections cannot be written.
    pub(crate) fn configuration(
        &self,
        configuration: &NewLayerConfiguration<L>,
    ) -> Option<Configuration> {
        let states = States {
            base: configuration.base,
            on: self.groups(&configuration.on)?,
            off: self.groups(&configuration.off)?,
        };
        let on: BTreeSet<ObjRef> = crate::sort::set(states.on.iter().copied());
        if configuration.name.is_empty() || states.off.iter().any(|group| on.contains(group)) {
            return None;
        }
        let order = match &configuration.order {
            Some(order) => Some(self.order(order)?),
            None => None,
        };
        let collections = match &configuration.radio_groups {
            Some(radio_groups) => Some(self.collections(radio_groups)?),
            None => None,
        };
        Some(Configuration {
            name: configuration.name.clone(),
            creator: configuration.creator.clone(),
            states,
            order,
            collections,
            locked: self.groups(&configuration.locked)?,
        })
    }
}

impl Configuration {
    /// The dictionary that says it (Table 101): of the layers that are as its base has them
    /// nothing, and of its order and its collections nothing where they are the default's.
    pub(crate) fn dict(&self, name: &dyn Fn(&[u8]) -> Name, version: (u8, u8)) -> Dict {
        let text = |text: &str| Object::String(encode_text_string(text, version));
        let mut dict = Dict::new();
        dict.insert(name(b"Name"), text(&self.name));
        if let Some(creator) = &self.creator {
            dict.insert(name(b"Creator"), text(creator));
        }
        if let Some(order) = &self.order {
            dict.insert(name(b"Order"), Object::Array(order.entries.clone()));
        }
        let States { base, on, off } = &self.states;
        let base_state = match base {
            LayerBase::On => None,
            LayerBase::Off => Some(&b"OFF"[..]),
            LayerBase::Unchanged => Some(&b"Unchanged"[..]),
        };
        if let Some(base_state) = base_state {
            dict.insert(name(b"BaseState"), Object::Name(name(base_state)));
        }
        if *base != LayerBase::On && !on.is_empty() {
            dict.insert(name(b"ON"), listed(on));
        }
        if *base != LayerBase::Off && !off.is_empty() {
            dict.insert(name(b"OFF"), listed(off));
        }
        if let Some(collections) = &self.collections {
            dict.insert(name(b"RBGroups"), collected(collections));
        }
        if !self.locked.is_empty() {
            dict.insert(name(b"Locked"), listed(&self.locked));
        }
        dict
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Expression = LayerExpression<u8>;

    /// Whether `expression` holds where the layers of the bits of `on` are on.
    fn holds(expression: &Expression, on: u8) -> bool {
        match expression {
            LayerExpression::Layer(layer) => on & (1 << layer) != 0,
            LayerExpression::Not(operand) => !holds(operand, on),
            LayerExpression::And(operands) => operands.iter().all(|operand| holds(operand, on)),
            LayerExpression::Or(operands) => operands.iter().any(|operand| holds(operand, on)),
        }
    }

    /// Whether what `membership` says beside an expression lets content be seen (Table 99).
    fn is_seen(membership: &LayerMembership<u8>, on: u8) -> bool {
        let mut on = membership.layers.iter().map(|layer| on & (1 << layer) != 0);
        membership.layers.is_empty()
            || match membership.policy {
                LayerPolicy::AllOn => on.all(|on| on),
                LayerPolicy::AnyOn => on.any(|on| on),
                LayerPolicy::AnyOff => on.any(|on| !on),
                LayerPolicy::AllOff => on.all(|on| !on),
            }
    }

    fn layer(layer: u8) -> Expression {
        LayerExpression::Layer(layer)
    }

    fn not(expression: Expression) -> Expression {
        LayerExpression::Not(Box::new(expression))
    }

    /// What a policy says is said by one, whichever way it is asked for, and by nothing else.
    #[test]
    fn a_policy_says_what_it_can() {
        use LayerExpression::{And, Or};
        use LayerPolicy::{AllOff, AllOn, AnyOff, AnyOn};
        let all = || vec![layer(0), layer(1), layer(2)];
        let none = || all().into_iter().map(not).collect::<Vec<Expression>>();
        for (expression, policy, layers) in [
            (layer(1), AnyOn, vec![1]),
            (not(layer(1)), AllOff, vec![1]),
            (And(vec![layer(1)]), AnyOn, vec![1]),
            (Or(vec![not(layer(1))]), AllOff, vec![1]),
            (And(all()), AllOn, vec![0, 1, 2]),
            (Or(all()), AnyOn, vec![0, 1, 2]),
            (not(And(all())), AnyOff, vec![0, 1, 2]),
            (not(Or(all())), AllOff, vec![0, 1, 2]),
            (And(none()), AllOff, vec![0, 1, 2]),
            (Or(none()), AnyOff, vec![0, 1, 2]),
            (not(And(none())), AnyOn, vec![0, 1, 2]),
            (not(not(Or(all()))), AnyOn, vec![0, 1, 2]),
            (
                Or(vec![layer(2), Or(vec![layer(0), layer(2)])]),
                AnyOn,
                vec![2, 0],
            ),
        ] {
            let expected = LayerMembership::new(policy, layers);
            assert_eq!(
                LayerMembership::when(expression.clone()),
                expected,
                "{expression:?}"
            );
        }
        // The third example of 8.11.2.2, of which a policy can say nothing: it holds where the
        // second layer is off, and where any of the others is on.
        let example = Or(vec![
            layer(0),
            not(layer(1)),
            And(vec![layer(2), layer(3), layer(4)]),
        ]);
        let membership = LayerMembership::when(example.clone());
        assert_eq!(
            (&membership.layers[..], membership.policy),
            (&[][..], AnyOn)
        );
        assert_eq!(membership.expression, Some(example));
    }

    /// Whatever is asked for, what is said beside an expression is never false where that holds,
    /// and an expression that is not said is what the policy says.
    #[test]
    fn a_policy_beside_an_expression_hides_nothing_of_it() {
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = |below: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % below
        };
        fn made(next: &mut dyn FnMut(u64) -> u64, depth: u32) -> Expression {
            let kind = if depth == 0 { 0 } else { next(5) };
            let operands = |next: &mut dyn FnMut(u64) -> u64| -> Vec<Expression> {
                let count = 1 + next(3);
                (0..count).map(|_| made(next, depth - 1)).collect()
            };
            match kind {
                0 => LayerExpression::Layer(next(4) as u8),
                1 => LayerExpression::Not(Box::new(made(next, depth - 1))),
                2 => LayerExpression::And(operands(next)),
                _ => LayerExpression::Or(operands(next)),
            }
        }
        let (mut plain, mut beside, mut alone) = (0, 0, 0);
        for _ in 0..4000 {
            let expression = made(&mut next, 3);
            let membership = LayerMembership::when(expression.clone());
            match &membership.expression {
                None => plain += 1,
                Some(_) if membership.layers.is_empty() => alone += 1,
                Some(_) => beside += 1,
            }
            for on in 0..16 {
                let (holds, seen) = (holds(&expression, on), is_seen(&membership, on));
                match membership.expression {
                    None => assert_eq!(seen, holds, "{expression:?} of {on:04b}"),
                    Some(_) => assert!(seen || !holds, "{expression:?} of {on:04b}"),
                }
            }
        }
        // Each of the three is met.
        assert!(plain > 100 && beside > 100 && alone > 100);
    }

    /// Of an expression nested deeper than is read nothing is said but itself, which nothing
    /// writes.
    #[test]
    fn what_is_not_read_is_not_written() {
        let names = crate::name::NameTable::new();
        let writing = Writing {
            name: &|bytes| names.intern(bytes),
            group: &|layer: &u8| (*layer < 8).then(|| ObjRef::new(u32::from(*layer) + 10, 0)),
            version: (1, 7),
        };
        let nested = |depth: usize| {
            (0..depth).fold(layer(1), |inner, _| {
                LayerExpression::And(vec![inner, not(layer(2))])
            })
        };
        // The innermost `Not` is one further in.
        let is_written = |expression: Expression| {
            let membership = LayerMembership {
                expression: Some(expression),
                ..LayerMembership::new(LayerPolicy::AnyOn, [])
            };
            writing.membership(&membership).is_some()
        };
        assert!(is_written(nested(MAX_DEPTH - 1)));
        assert!(!is_written(nested(MAX_DEPTH)));
        assert!(!is_written(LayerExpression::Or(Vec::new())));
        assert!(!is_written(layer(8)));
        let wide = |count: usize| LayerExpression::Or(vec![layer(1); count]);
        assert!(is_written(wide(MAX_OPERANDS)) && !is_written(wide(MAX_OPERANDS + 1)));
        let of_none = LayerMembership::new(LayerPolicy::AllOn, []);
        assert!(writing.membership(&of_none).is_none());
        assert!(LayerMembership::when(nested(40)).expression.is_some());

        let entries = |count: usize| vec![LayerEntry::Layer(1, Vec::new()); count];
        assert!(writing.order(&entries(MAX_ENTRIES)).is_some());
        assert!(writing.order(&entries(MAX_ENTRIES + 1)).is_none());
        assert!(writing.order(&[LayerEntry::Layer(9, Vec::new())]).is_none());
        let within = |depth: usize| {
            (1..depth).fold(entries(1), |under, _| {
                vec![LayerEntry::Label("A".to_string(), under)]
            })
        };
        assert!(writing.order(&within(MAX_DEPTH)).is_some());
        assert!(writing.order(&within(MAX_DEPTH + 1)).is_none());

        assert!(writing.collections(&[vec![1, 2], vec![2, 3]]).is_some());
        for refused in [vec![vec![1]], vec![vec![1, 1]], vec![vec![1, 8]]] {
            assert!(writing.collections(&refused).is_none(), "{refused:?}");
        }
        let many: Vec<Vec<u8>> = vec![vec![1, 2, 3]; MAX_COLLECTED / 4];
        assert!(writing.collections(&many).is_some());
        assert!(writing
            .collections(&[many, vec![vec![1, 2]]].concat())
            .is_none());

        let configuration = NewLayerConfiguration::new("Of both");
        assert!(writing.configuration(&configuration).is_some());
        let both = NewLayerConfiguration {
            on: vec![1, 2],
            off: vec![2],
            ..configuration.clone()
        };
        assert!(writing.configuration(&both).is_none());
        let of_no_name = NewLayerConfiguration {
            name: String::new(),
            ..configuration
        };
        assert!(writing.configuration(&of_no_name).is_none());
    }
}
