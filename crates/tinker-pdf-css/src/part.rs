//! A document that is given in parts.
//!
//! [`cascade`](crate::cascade::cascade) takes every element of a document. A table whose
//! rows come one after the other, and are let go of when the pages that they are on are
//! done, is cascaded **in parts** instead: each is an ordinary slice of elements, without
//! the rows that are gone and without those that are to come. The styles are those that
//! the elements have in the whole document. So an element whose siblings are not all there
//! says so ([`Element::listed`]), and the first after those that are gone says what they
//! were ([`Element::passed`]): how many and of what names, which of the selectors they
//! match that a style sheet can ask of a sibling ([`Asks`]), and what the counters were
//! after them.
//!
//! **A question about what is still to come is refused by name**
//! ([`Refusal::StillToCome`]), in whichever part it is asked, and also where that part
//! could answer it: it is what the style sheet asks that is refused, and not where a part
//! ends. `tr:nth-last-child(2)` is such a question, and so is `tbody:last-child` of a
//! table without a footer. `tr:last-child` is none, for the last row that is there is
//! styled again when another comes ([`Listed::Tentative`]).

use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use crate::cascade::{Sheet, StyleTree};
use crate::counter::Counters;
use crate::selector::{match_from, matches_any, Combinator, PseudoClass, Scope, Selector};
use crate::{Budget, Element, Refusal};

/// How the siblings of an element come, in a document that is given in parts.
///
/// A **list** is a run of siblings of one name that come one after the other. Those that
/// are gone are the first of it, and at least one is there in every part.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Listed {
    /// The element is in every part, and it is known what comes after it.
    #[default]
    No,
    /// It is one of a list, and the last that there is so far is styled again with the
    /// next: until then its style is not used.
    Tentative,
    /// It is one of a list, and its style is used before the next is there.
    Settled,
    /// It is in every part, and what comes after it is in the last part alone.
    Followed,
}

impl Listed {
    /// Whether the element is one of a list.
    pub(crate) fn is_member(self) -> bool {
        matches!(self, Listed::Tentative | Listed::Settled)
    }
}

/// What the selectors of some sheets can ask of an element that is not there any more:
/// whether it matches what is left of a `+` or a `~`, or a list that `:nth-child()` counts
/// by.
#[derive(Debug, Default)]
pub struct Asks {
    /// What is left of each sibling combinator, as a selector of its own.
    prefixes: Vec<Selector>,
    lists: Vec<Vec<Selector>>,
    /// Which of both have a digest.
    by_digest: HashMap<u64, Vec<usize>>,
}

fn digest(value: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

impl Asks {
    /// Everything that the selectors of these sheets ask.
    #[must_use]
    pub fn of(sheets: &[Sheet<'_>]) -> Asks {
        let mut asks = Asks::default();
        for (_, sheet) in sheets {
            for selector in sheet.rules.iter().flat_map(|rule| &rule.selectors) {
                asks.add(selector);
            }
        }
        asks
    }

    fn add(&mut self, selector: &Selector) {
        for (at, combinator) in selector.combinators.iter().enumerate() {
            let is_sibling = matches!(
                combinator,
                Combinator::NextSibling | Combinator::SubsequentSibling
            );
            if is_sibling && self.prefix(selector, at).is_none() {
                let prefix = Selector {
                    compounds: selector.compounds[..=at].to_vec(),
                    combinators: selector.combinators[..at].to_vec(),
                    pseudo_element: None,
                    specificity: selector.specificity,
                };
                let digest = digest(&(&prefix.compounds[..], &prefix.combinators[..]));
                let known = self.by_digest.entry(digest).or_default();
                known.push(self.prefixes.len());
                self.prefixes.push(prefix);
            }
        }
        let classes = selector
            .compounds
            .iter()
            .flat_map(|one| &one.pseudo_classes);
        for class in classes {
            match class {
                PseudoClass::NthChildOf(_, list) => {
                    if self.list(list).is_none() {
                        let known = self.by_digest.entry(digest(list)).or_default();
                        known.push(self.lists.len());
                        self.lists.push(list.clone());
                    }
                    list.iter().for_each(|selector| self.add(selector));
                }
                PseudoClass::NthLastChildOf(_, list)
                | PseudoClass::Not(list)
                | PseudoClass::Is(list)
                | PseudoClass::Where(list) => {
                    list.iter().for_each(|selector| self.add(selector));
                }
                PseudoClass::Has(list) => {
                    list.iter().for_each(|one| self.add(&one.selector));
                }
                _ => {}
            }
        }
    }

    /// Which of the prefixes the selector is up to `compound`.
    fn prefix(&self, selector: &Selector, compound: usize) -> Option<usize> {
        let compounds = selector.compounds.get(..=compound)?;
        let combinators = selector.combinators.get(..compound)?;
        let known = self.by_digest.get(&digest(&(compounds, combinators)))?;
        let is_it = |at: &usize| {
            let prefix = self.prefixes.get(*at);
            prefix.is_some_and(|one| one.compounds == compounds && one.combinators == combinators)
        };
        known.iter().copied().find(is_it)
    }

    fn list(&self, list: &Vec<Selector>) -> Option<usize> {
        let known = self.by_digest.get(&digest(list))?;
        let is_it = |at: &usize| self.lists.get(*at) == Some(list);
        known.iter().copied().find(is_it)
    }
}

/// What stood before an element among its siblings, and is not among the elements any
/// more. It is of the size that the sheets make it, and the same after one element and
/// after a million.
#[derive(Clone, Debug)]
pub struct Passed {
    asks: Arc<Asks>,
    /// How many there were, and how many of each name.
    pub(crate) elements: i64,
    names: BTreeMap<String, i64>,
    /// Which of [`Asks::prefixes`] the last of them matches, and which any of them.
    last: Vec<bool>,
    any: Vec<bool>,
    /// How many of them match each of [`Asks::lists`].
    among: Vec<i64>,
    /// Whether anything in them is painted under something else.
    pub(crate) is_painted: bool,
    /// The counters after them.
    pub(crate) counters: Counters,
}

impl Passed {
    /// What is passed before anything is.
    #[must_use]
    pub fn new(asks: &Arc<Asks>) -> Passed {
        Passed {
            elements: 0,
            names: BTreeMap::new(),
            last: vec![false; asks.prefixes.len()],
            any: vec![false; asks.prefixes.len()],
            among: vec![0; asks.lists.len()],
            is_painted: false,
            counters: Counters::default(),
            asks: Arc::clone(asks),
        }
    }

    /// Whether nothing is.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.elements == 0
    }

    /// Notes that the element at `index` is not among the elements of the next part. It is
    /// the next sibling of the last that was noted, or the first of its list; and the
    /// element after it says what this comes to ([`Element::passed`]).
    ///
    /// # Errors
    /// A [`Refusal`], as [`crate::selector::matches`].
    pub fn pass<E: Element>(
        &mut self,
        elements: &[E],
        tree: &StyleTree,
        index: usize,
        budget: &mut Budget,
    ) -> Result<(), Refusal> {
        let Some(element) = elements.get(index) else {
            return Ok(());
        };
        let asks = Arc::clone(&self.asks);
        for (at, prefix) in asks.prefixes.iter().enumerate() {
            let left = prefix.compounds.len() - 1;
            let is_match = match_from(prefix, left, elements, index, None, budget)?;
            self.last[at] = is_match;
            self.any[at] |= is_match;
        }
        for (at, list) in asks.lists.iter().enumerate() {
            self.among[at] += i64::from(matches_any(list, elements, index, budget)?);
        }
        self.elements += 1;
        match self.names.get_mut(element.local_name()) {
            Some(count) => *count += 1,
            None => {
                self.names.insert(element.local_name().to_owned(), 1);
            }
        }
        self.is_painted |= crate::cascade::is_painted_in(elements, &tree.styles, index);
        Ok(())
    }

    /// Notes that the next part goes on with the element at `index`, the one after the
    /// last that was noted: the counters there are those that it begins with.
    ///
    /// # Errors
    /// A [`Refusal`]: the budget.
    pub fn goes_on_at<E: Element>(
        &mut self,
        elements: &[E],
        tree: &mut StyleTree,
        index: usize,
        budget: &mut Budget,
    ) -> Result<(), Refusal> {
        self.counters = crate::counter::before(elements, tree, index, budget)?;
        Ok(())
    }

    pub(crate) fn of_name(&self, name: &str) -> i64 {
        self.names.get(name).copied().unwrap_or(0)
    }

    pub(crate) fn of_list(&self, list: &Vec<Selector>) -> Option<i64> {
        self.among.get(self.asks.list(list)?).copied()
    }

    /// Whether the last of them matches the selector up to `compound`, where the sheets
    /// ask for that.
    pub(crate) fn last_matches(&self, selector: &Selector, compound: usize) -> Option<bool> {
        self.last
            .get(self.asks.prefix(selector, compound)?)
            .copied()
    }

    /// Whether any of them does.
    pub(crate) fn any_matches(&self, selector: &Selector, compound: usize) -> Option<bool> {
        self.any.get(self.asks.prefix(selector, compound)?).copied()
    }
}

/// The refusal of a question about siblings of an element that are still to come.
pub(crate) fn still_to_come(element: usize, asked: &'static str) -> Refusal {
    Refusal::StillToCome { element, asked }
}

/// Whether an element of the list that `member` is of matches the selector up to
/// `compound`, where that is the same for each that there can be: what is asked of them
/// is no more than their name, and what they are in.
pub(crate) fn matches_each<E: Element>(
    selector: &Selector,
    compound: usize,
    elements: &[E],
    member: usize,
    scope: Option<Scope>,
    budget: &mut Budget,
) -> Result<Option<bool>, Refusal> {
    let asked = &selector.compounds[compound];
    let name = elements[member].local_name();
    if asked
        .type_name
        .as_deref()
        .is_some_and(|asked| asked != name)
    {
        return Ok(Some(false));
    }
    let is_of_one = !asked.ids.is_empty()
        || !asked.classes.is_empty()
        || !asked.attributes.is_empty()
        || !asked.pseudo_classes.is_empty();
    let left = compound.checked_sub(1);
    match left.map(|left| selector.combinators[left]) {
        _ if is_of_one || scope.is_some() => Ok(None),
        Some(Combinator::NextSibling | Combinator::SubsequentSibling) => Ok(None),
        None | Some(Combinator::Child | Combinator::Descendant) => {
            match_from(selector, compound, elements, member, scope, budget).map(Some)
        }
    }
}
