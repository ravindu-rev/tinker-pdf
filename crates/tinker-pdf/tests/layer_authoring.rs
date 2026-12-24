//! What is authored of optional content beside the layers themselves (ED-40), by a builder and by
//! an editor: read back from the bytes as it was said, and drawn as the reader decides it.
//!
//! The states a test expects are worked out here, from what was asked for and the tables of
//! ISO 32000-1, 8.11, and never asked of the engine.

use tinker_pdf::{
    Document, DocumentBuilder, LayerBase, LayerConfiguration, LayerEntry, LayerExpression,
    LayerMembership, LayerNode, LayerOptions, LayerPolicy, LayerTree, LayerUsage,
    NewLayerConfiguration, RenderOptions, WriteMode, WriteOptions,
};
use tinker_pdf_cos::{decode_text_string, Object};

mod render_support;
use render_support::pixel;
mod written_support;
use written_support::authored;

const PAGE: f64 = 100.0;

/// The layers of these documents, and whether each is on as they are opened.
const LAYERS: [(&str, bool); 4] = [
    ("Base", true),
    ("Deutsch", true),
    ("Français — été", false),
    ("Notes", true),
];

/// `value` with what it refers to in its place: a layer by its name, and everything else as it
/// stands, a key first and then what it has.
fn stated(document: &Document, value: &Object) -> String {
    let doc = document.cos();
    let name = |name| {
        let bytes = doc.name_bytes(name).expect("a name");
        String::from_utf8(bytes.to_vec()).expect("text")
    };
    let value = doc.resolve(value);
    let list = |items: &mut dyn Iterator<Item = String>| items.collect::<Vec<_>>().join(" ");
    match &*value {
        Object::Name(value) => name(*value),
        Object::String(text) => format!("'{}'", decode_text_string(&text.bytes)),
        Object::Array(items) => {
            let mut items = items.iter().map(|item| stated(document, item));
            format!("[{}]", list(&mut items))
        }
        Object::Dict(dict) => {
            let kind = doc.resolve_key(dict, doc.intern(b"Type"));
            if kind.as_name() == Some(doc.intern(b"OCG")) {
                let name = doc.resolve_key(dict, doc.intern(b"Name"));
                return decode_text_string(&name.as_string().expect("a name").bytes);
            }
            let mut entries = dict.iter().map(|(key, value)| {
                let value = stated(document, value);
                format!("{} {value}", name(*key))
            });
            format!("<{}>", list(&mut entries))
        }
        other => format!("{other:?}"),
    }
}

/// The catalog's `/OCProperties`, as [`stated`] has it.
fn properties(document: &Document) -> String {
    let doc = document.cos();
    let catalog = doc.catalog().expect("a catalog");
    let properties = catalog.get(doc.intern(b"OCProperties"));
    stated(document, properties.expect("layers"))
}

/// What is said of four layers here, however a layer is named: the memberships, the
/// configurations beside the first, and of that one the order and the collections.
struct Said<L> {
    memberships: Vec<LayerMembership<L>>,
    configurations: Vec<NewLayerConfiguration<L>>,
    order: Vec<LayerEntry<L>>,
    radio_groups: Vec<Vec<L>>,
}

fn said<L: Clone + Ord>([base, german, french, notes]: [L; 4]) -> Said<L> {
    use LayerExpression::{And, Layer, Not, Or};
    let entry = |layer: &L| LayerEntry::Layer(layer.clone(), Vec::new());
    let label = |text: &str, under| LayerEntry::Label(text.to_string(), under);
    let of = |policy, layers: &[&L]| {
        let layers: Vec<L> = layers.iter().map(|layer| (*layer).clone()).collect();
        LayerMembership::new(policy, layers)
    };
    let only = |layer: &L| Layer(layer.clone());
    let without = |layer: &L| Not(Box::new(Layer(layer.clone())));
    Said {
        memberships: vec![
            of(LayerPolicy::AnyOn, &[&german, &french]),
            of(LayerPolicy::AllOn, &[&base, &notes]),
            of(LayerPolicy::AnyOff, &[&base, &notes]),
            of(LayerPolicy::AllOff, &[&german, &french]),
            LayerMembership::when(Not(Box::new(Or(vec![only(&german), only(&french)])))),
            LayerMembership::when(And(vec![only(&base), without(&notes)])),
            LayerMembership::when(Or(vec![
                without(&base),
                And(vec![
                    only(&german),
                    Not(Box::new(And(vec![only(&notes), only(&base)]))),
                ]),
            ])),
        ],
        configurations: vec![
            NewLayerConfiguration {
                creator: Some("The drawing office".to_string()),
                off: vec![german.clone(), notes.clone()],
                ..NewLayerConfiguration::new("Français")
            },
            NewLayerConfiguration {
                base: LayerBase::Off,
                on: vec![base.clone()],
                order: Some(vec![entry(&base)]),
                radio_groups: Some(Vec::new()),
                locked: vec![base.clone(), notes.clone()],
                ..NewLayerConfiguration::new("Plan alone")
            },
            NewLayerConfiguration {
                base: LayerBase::Unchanged,
                off: vec![notes.clone()],
                radio_groups: Some(vec![vec![notes.clone(), french.clone()]]),
                ..NewLayerConfiguration::new("No notes")
            },
        ],
        order: vec![
            LayerEntry::Layer(base.clone(), vec![entry(&notes)]),
            label("Sprache", vec![entry(&german), entry(&french)]),
            label("End", Vec::new()),
        ],
        radio_groups: vec![vec![german, french]],
    }
}

/// What the memberships of [`said`] are, read back.
const MEMBERSHIPS: [&str; 7] = [
    "<Type OCMD OCGs [Deutsch Français — été]>",
    "<Type OCMD OCGs [Base Notes] P AllOn>",
    "<Type OCMD OCGs [Base Notes] P AnyOff>",
    "<Type OCMD OCGs [Deutsch Français — été] P AllOff>",
    "<Type OCMD OCGs [Deutsch Français — été] P AllOff>",
    "<Type OCMD OCGs [Base] VE [And Base [Not Notes]]>",
    "<Type OCMD VE [Or [Not Base] [And Deutsch [Not [And Notes Base]]]]>",
];

/// What the rest of [`said`] is, read back.
const PROPERTIES: &str = "<OCGs [Base Deutsch Français — été Notes] \
     D <Name 'Default' Order [Base [Notes] ['Sprache' Deutsch Français — été] ['End']] \
     OFF [Français — été] RBGroups [[Deutsch Français — été]] Locked [Base]> \
     Configs [<Name 'Français' Creator 'The drawing office' OFF [Deutsch Notes]> \
     <Name 'Plan alone' Order [Base] BaseState OFF ON [Base] RBGroups [] Locked [Base Notes]> \
     <Name 'No notes' BaseState Unchanged OFF [Notes] RBGroups [[Notes Français — été]]>]>";

/// Four layers with all that [`said`] says of them, by a builder; what is in each membership is
/// drawn as a square of its own, the `n`th at `x` of ten times `n`.
fn built() -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    let layers = LAYERS.map(|(name, shown)| builder.add_layer(name, shown).expect("a layer"));
    let said = said(layers);
    let memberships = said.memberships.iter();
    let memberships = memberships.map(|membership| builder.add_layer_membership(membership));
    let memberships: Vec<_> = memberships
        .map(|added| added.expect("a membership"))
        .collect();
    assert!(builder.set_layer_order(&said.order));
    assert!(builder.set_radio_layers(&said.radio_groups));
    assert!(builder.lock_layer(layers[0]));
    for (index, configuration) in said.configurations.iter().enumerate() {
        assert_eq!(builder.add_layer_configuration(configuration), Some(index));
    }
    builder.add_page(PAGE, PAGE, |page| {
        for (at, membership) in memberships.iter().enumerate() {
            assert!(page.optional(*membership, |page| {
                page.fill_rect(at as f64 * 10.0, 0.0, 10.0, 10.0, 0.0);
            }));
        }
    });
    builder.finish()
}

/// The same by an editor, in a document that had no layer: the document, and the names its page
/// has for the memberships.
fn edited(mode: WriteMode) -> (Vec<u8>, Vec<Vec<u8>>) {
    let mut builder = DocumentBuilder::new();
    builder.add_page(PAGE, PAGE, |page| page.fill_rect(0.0, 0.0, 1.0, 1.0, 0.0));
    let document = authored("a page of no layer", builder.finish());
    let mut editor = document.editor();
    let usage = LayerUsage::default();
    let layers = LAYERS.map(|(name, shown)| editor.add_layer(name, shown, &usage));
    let said = said(layers);
    let memberships = said.memberships.iter();
    let memberships = memberships.map(|membership| editor.add_layer_membership(membership));
    let memberships: Vec<_> = memberships
        .map(|added| added.expect("a membership"))
        .collect();
    assert!(editor.set_layer_order(None, Some(&said.order)));
    assert!(editor.set_radio_layers(None, Some(&said.radio_groups)));
    assert!(editor.set_layer_locked(None, layers[0], true));
    for (index, configuration) in said.configurations.iter().enumerate() {
        assert_eq!(editor.add_layer_configuration(configuration), Some(index));
    }
    // A membership that nothing names is not kept, so the page's resources name each.
    let names = memberships.into_iter().map(|membership| {
        let named = editor.add_resource(0, b"Properties", b"MC", Object::Ref(membership));
        named.expect("a name")
    });
    let names = names.collect();
    let options = WriteOptions {
        mode,
        ..WriteOptions::default()
    };
    (editor.save(&options), names)
}

/// What the first page has the name `name` for among what its content may be marked with, as
/// [`stated`] has it.
fn marked_by(document: &Document, name: &[u8]) -> String {
    let doc = document.cos();
    let pages = tinker_pdf_cos::pages::collect(doc);
    let resources = pages[0].resources.as_ref().expect("resources");
    let named = doc.resolve_key(resources, doc.intern(b"Properties"));
    let named = named.as_dict().expect("the layers a page names");
    stated(document, named.get(doc.intern(name)).expect("a name"))
}

/// A group of a tree with no sublayer, by its name and whether it is on.
fn node(document: &Document, name: &str, visible: bool, children: Vec<LayerNode>) -> LayerNode {
    let layers = document.layers();
    let layer = layers.iter().find(|layer| layer.name == name);
    LayerNode::Group {
        reference: layer.expect("a layer").reference,
        name: name.to_string(),
        visible,
        children,
    }
}

/// What is authored re-reads as it was said, by a builder and by an editor, in a document
/// written anew and in an update of one; and each is one that the strict validator has nothing
/// to say of ([`authored`]).
#[test]
fn layer_structures_re_read_as_written() {
    let document = authored("layers with all that is said of them, built", built());
    assert_eq!(properties(&document), PROPERTIES);
    for (at, expected) in MEMBERSHIPS.iter().enumerate() {
        let name = format!("OM{at}");
        assert_eq!(&marked_by(&document, name.as_bytes()), expected);
    }
    let read = document;

    for mode in [WriteMode::Rewrite, WriteMode::Incremental] {
        let (bytes, names) = edited(mode);
        let document = authored("layers with all that is said of them, edited", bytes);
        assert_eq!(properties(&document), PROPERTIES, "{mode:?}");
        for (name, expected) in names.iter().zip(MEMBERSHIPS) {
            assert_eq!(marked_by(&document, name), expected, "{mode:?}");
        }
        assert_eq!(document.layer_configurations(), read.layer_configurations());
    }

    // And by the readers that a caller has.
    let configuration = |name: &str, creator: Option<&str>| {
        Some(LayerConfiguration {
            name: Some(name.to_string()),
            creator: creator.map(str::to_string),
        })
    };
    assert_eq!(
        read.layer_configurations(),
        [
            configuration("Français", Some("The drawing office")),
            configuration("Plan alone", None),
            configuration("No notes", None),
        ]
    );
    let label = |text: &str, children| LayerNode::Label {
        text: text.to_string(),
        children,
    };
    let tree = |[base, german, french, notes]: [bool; 4]| LayerTree {
        nodes: vec![
            node(
                &read,
                "Base",
                base,
                vec![node(&read, "Notes", notes, Vec::new())],
            ),
            label(
                "Sprache",
                vec![
                    node(&read, "Deutsch", german, Vec::new()),
                    node(&read, "Français — été", french, Vec::new()),
                ],
            ),
            label("End", Vec::new()),
        ],
        cut: false,
    };
    assert_eq!(read.layer_tree(None), tree([true, true, false, true]));
    assert_eq!(read.layer_tree(Some(0)), tree([true, false, true, false]));
    let plan = LayerTree {
        nodes: vec![node(&read, "Base", true, Vec::new())],
        cut: false,
    };
    assert_eq!(read.layer_tree(Some(1)), plan);
    assert_eq!(read.layer_tree(Some(2)), tree([true, true, false, false]));
}

/// Whether what `membership` says is seen where the layers of the bits of `on` are on
/// (8.11.2.2).
fn is_seen(membership: &LayerMembership<usize>, on: usize) -> bool {
    fn holds(expression: &LayerExpression<usize>, on: usize) -> bool {
        match expression {
            LayerExpression::Layer(layer) => on & (1 << layer) != 0,
            LayerExpression::Not(operand) => !holds(operand, on),
            LayerExpression::And(operands) => operands.iter().all(|operand| holds(operand, on)),
            LayerExpression::Or(operands) => operands.iter().any(|operand| holds(operand, on)),
        }
    }
    if let Some(expression) = &membership.expression {
        return holds(expression, on);
    }
    let mut on = membership.layers.iter().map(|layer| on & (1 << layer) != 0);
    match membership.policy {
        LayerPolicy::AllOn => on.all(|on| on),
        LayerPolicy::AnyOn => on.any(|on| on),
        LayerPolicy::AnyOff => on.any(|on| !on),
        LayerPolicy::AllOff => on.all(|on| !on),
    }
}

/// What is in a membership is drawn where what was said of it holds, whichever of its layers are
/// on, and hidden where it does not.
#[test]
fn a_membership_shows_what_is_in_it_where_what_it_says_holds() {
    let document = authored("squares in memberships", built());
    let page = document.page(0).expect("a page");
    let layers = document.layers();
    let memberships = said([0usize, 1, 2, 3]).memberships;
    for on in 0..16 {
        // The first layer is locked where the document opens, and of two one is on at a time: a
        // configuration that has neither says each state by itself.
        let overrides = layers.iter().enumerate();
        let overrides = overrides.map(|(at, layer)| (layer.reference, on & (1 << at) != 0));
        let options = RenderOptions {
            layers: LayerOptions {
                configuration: Some(2),
                overrides: overrides.collect(),
                ..LayerOptions::default()
            },
            ..RenderOptions::default()
        };
        // Of the notes and the French one is on in it.
        if on & 0b1100 == 0b1100 {
            continue;
        }
        let bitmap = page.render(&options);
        for (at, membership) in memberships.iter().enumerate() {
            let seen = pixel(&bitmap, at as u32 * 10 + 5, PAGE as u32 - 5) == (0, 0, 0);
            assert_eq!(seen, is_seen(membership, on), "{at} where {on:04b} are on");
        }
    }
}

/// What is written at the bounds of what is read is read whole: an order of as many entries and
/// as deep as one may be, and an expression as wide and as deep.
#[test]
fn what_is_written_is_read_whole() {
    let mut builder = DocumentBuilder::new();
    let layer = builder.add_layer("One", false).expect("a layer");
    let entries = |count: usize| vec![LayerEntry::Layer(layer, Vec::new()); count];
    let deep = (2..16).fold(entries(4066), |under, _| {
        vec![LayerEntry::Label("Under".to_string(), under)]
    });
    let past = |mut order: Vec<LayerEntry<_>>| {
        order.extend(entries(1));
        order
    };
    assert!(builder.set_layer_order(&deep));
    assert!(
        !builder.set_layer_order(&past(deep)),
        "one more than are read"
    );
    let one = || LayerExpression::Layer(layer);
    let not = |expression| LayerExpression::Not(Box::new(expression));
    let deep = (0..16).fold(one(), |inner, _| not(inner));
    let wide = LayerExpression::And(vec![one(); 256]);
    for expression in [not(deep.clone()), LayerExpression::And(vec![one(); 257])] {
        let refused = LayerMembership {
            expression: Some(expression),
            ..LayerMembership::new(LayerPolicy::AnyOn, [])
        };
        assert!(builder.add_layer_membership(&refused).is_none());
    }
    // Beside each stands what does not hold of it, for a reader that cannot read it.
    let memberships = [deep, wide].map(|expression| {
        let membership = LayerMembership {
            expression: Some(expression),
            ..LayerMembership::new(LayerPolicy::AllOff, [layer])
        };
        builder
            .add_layer_membership(&membership)
            .expect("a membership")
    });
    builder.add_page(PAGE, PAGE, |page| {
        for (at, membership) in memberships.into_iter().enumerate() {
            assert!(page.optional(membership, |page| {
                page.fill_rect(at as f64 * 10.0, 0.0, 10.0, 10.0, 0.0);
            }));
        }
    });
    let document = authored("a long order and long expressions", builder.finish());
    let tree = document.layer_tree(None);
    assert!(!tree.cut);
    let mut nodes = &tree.nodes;
    let mut depth = 1;
    while let [LayerNode::Label { children, .. }] = &nodes[..] {
        nodes = children;
        depth += 1;
    }
    assert_eq!((depth, nodes.len()), (15, 4066));
    let bitmap = document
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default());
    for x in [5, 15] {
        assert_eq!(
            pixel(&bitmap, x, PAGE as u32 - 5),
            (255, 255, 255),
            "the layer is off"
        );
    }
}

/// The editor's changes of what a document has: the configuration that is chosen is the one it
/// opens in, and turning a layer on turns off the others of its collection, as a reader does.
#[test]
fn a_document_is_opened_in_the_configuration_chosen() {
    let document = authored("layers, before one is chosen", built());
    let tree = |document: &Document, at| document.layer_tree(at);
    let mut editor = document.editor();
    assert!(editor.choose_layer_configuration(0));
    let saved = authored(
        "layers, the first configuration chosen",
        editor.save(&WriteOptions::default()),
    );
    assert_eq!(tree(&saved, None), tree(&document, Some(0)));
    assert_eq!(tree(&saved, Some(0)), tree(&document, None));
    assert_eq!(tree(&saved, Some(1)), tree(&document, Some(1)));
    let states = |document: &Document| -> Vec<bool> {
        let layers = document.layers();
        layers.iter().map(|layer| layer.visible).collect()
    };
    assert_eq!(states(&saved), [true, false, true, false]);

    let mut editor = saved.editor();
    let german = saved.layers()[1].reference;
    assert!(editor.set_layer_visible(german, true));
    let saved = authored(
        "layers, another turned on",
        editor.save(&WriteOptions::default()),
    );
    assert_eq!(states(&saved), [true, true, false, false]);
}
