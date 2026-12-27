//! What is known of a structure tree's elements before any of them is written: a
//! walk of its own, since an element is written round what it holds and has to be one
//! that may hold it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use tinker_pdf_cos::ObjRef;

use crate::export::tagged::{Class, Sheets};
use crate::structure::{Places, StructElement, StructKid, StructureTree};

/// How an element stands among others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stand {
    /// On lines of its own, wherever it is.
    Block,
    /// On lines of its own among blocks, and as a part of a line in a text.
    Either,
    /// As a part of a line.
    Line,
}

impl Stand {
    /// How an element of the standard type `kind` stands (14.8.4).
    pub(super) fn of(kind: &str) -> Stand {
        match Class::of(kind, 0) {
            Class::Group
            | Class::Block
            | Class::Heading(_)
            | Class::List
            | Class::Item
            | Class::Table
            | Class::Rows
            | Class::Caption => Stand::Block,
            Class::Note | Class::Unknown | Class::Formula | Class::Figure => Stand::Either,
            Class::Inline | Class::Label | Class::Through | Class::LeftOut => Stand::Line,
        }
    }
}

/// Whether an element of the standard type `kind` is an item of a list or of a table of
/// contents.
pub(super) fn is_item(kind: &str) -> bool {
    matches!(kind, "LI" | "TOCI")
}

/// Whether one is a list, or a table of contents, which is one.
pub(super) fn is_list(kind: &str) -> bool {
    matches!(kind, "L" | "TOC")
}

/// What an element holds, itself or in what it holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Holds(u8);

impl Holds {
    const NOTHING: Holds = Holds(0);
    /// What stands on lines of its own.
    pub(super) const BLOCKS: Holds = Holds(1);
    /// Rows or cells that are of no table in it.
    pub(super) const ROWS: Holds = Holds(2);
    /// Items that are of no list in it.
    pub(super) const ITEMS: Holds = Holds(4);
    /// Items with a label that is drawn as a text or a picture.
    pub(super) const LABELS: Holds = Holds(8);
    pub(super) const FIGURES: Holds = Holds(16);

    fn with(self, other: Holds) -> Holds {
        Holds(self.0 | other.0)
    }

    fn only(self, other: Holds) -> Holds {
        Holds(self.0 & other.0)
    }

    pub(super) fn has(self, other: Holds) -> bool {
        self.0 & other.0 != 0
    }
}

/// What is known of the elements, by their places in the tree's order.
#[derive(Default)]
pub(super) struct Plan {
    holds: Vec<Holds>,
    /// The elements that a cell names as its headers (14.8.5.7), by their identifiers:
    /// the first of each.
    pub(super) named: BTreeMap<Vec<u8>, usize>,
    /// The objects that some element holds whole (14.7.4.3).
    pub(super) objects: Arc<BTreeSet<ObjRef>>,
}

impl Plan {
    pub(super) fn of(tree: &StructureTree, places: &Places, sheets: &Sheets<'_>) -> Plan {
        let mut walk = Walk {
            places,
            sheets,
            plan: Plan {
                objects: Arc::new(places.objects.clone()),
                ..Plan::default()
            },
            identifiers: BTreeMap::new(),
            headers: BTreeSet::new(),
        };
        walk.kids(&tree.kids);
        let Walk {
            mut plan,
            mut identifiers,
            headers,
            ..
        } = walk;
        identifiers.retain(|id, _| headers.contains(id));
        let named = identifiers.into_iter().map(|(id, at)| (id.to_vec(), at));
        plan.named = named.collect();
        plan
    }

    /// Whether the element at `at` holds `what`.
    pub(super) fn holds(&self, at: usize, what: Holds) -> bool {
        self.holds.get(at).is_some_and(|holds| holds.has(what))
    }
}

struct Walk<'a, 's> {
    places: &'a Places,
    sheets: &'a Sheets<'s>,
    plan: Plan,
    /// The elements that have an identifier, and the identifiers that cells name.
    identifiers: BTreeMap<&'a [u8], usize>,
    headers: BTreeSet<&'a [u8]>,
}

impl<'a> Walk<'a, '_> {
    fn kids(&mut self, kids: &'a [StructKid]) -> Holds {
        let mut all = Holds::NOTHING;
        for kid in kids {
            if let StructKid::Element(element) = kid {
                all = all.with(self.element(element));
            }
        }
        all
    }

    /// Reads `element`, and says what the one round it holds by it.
    fn element(&mut self, element: &'a StructElement) -> Holds {
        let at = self.plan.holds.len();
        self.plan.holds.push(Holds::NOTHING);
        if let Some(id) = element.id.as_deref() {
            self.identifiers.entry(id).or_insert(at);
        }
        if let Some(table) = &element.table {
            self.headers.extend(table.headers.iter().map(Vec::as_slice));
        }
        let kind = element.standard_type.as_str();
        let mut own = self.kids(&element.kids);
        // What replaces an element is a text (14.9.4).
        if element.actual_text.is_some() {
            own = Holds::NOTHING;
        }
        let is_labelled = is_item(kind) && {
            element.kids.iter().any(|kid| match kid {
                StructKid::Element(own) => own.standard_type == "Lbl" && self.says(own),
                _ => false,
            })
        };
        if let Some(slot) = self.plan.holds.get_mut(at) {
            *slot = own;
        }

        let class = Class::of(kind, 0);
        if class == Class::LeftOut {
            return Holds::NOTHING;
        }
        let mut says = own.only(Holds::BLOCKS.with(Holds::FIGURES));
        // What groups rows or items is none to the table or the list that has them.
        if matches!(class, Class::Group | Class::Through | Class::Unknown) && !is_list(kind) {
            says = own;
        }
        if class == Class::Rows || matches!(kind, "TH" | "TD") {
            says = says.with(Holds::ROWS);
        }
        if is_item(kind) {
            says = says.with(Holds::ITEMS);
        }
        if is_labelled {
            says = says.with(Holds::LABELS);
        }
        if kind == "Figure" {
            says = says.with(Holds::FIGURES);
        }
        if Stand::of(kind) == Stand::Block {
            says = says.with(Holds::BLOCKS);
        }
        says
    }

    /// Whether the pages draw anything of `element`, or it states a text.
    fn says(&self, element: &StructElement) -> bool {
        element
            .actual_text
            .as_ref()
            .is_some_and(|text| !text.is_empty())
            || element.kids.iter().any(|kid| match kid {
                StructKid::Element(own) => self.says(own),
                StructKid::Content { .. } => {
                    let place = self.places.at(kid);
                    let atoms = place.and_then(|place| self.sheets.drawn.at.get(&place.at));
                    atoms.is_some_and(|atoms| !atoms.is_empty())
                }
                StructKid::Object(_) => false,
            })
    }
}
