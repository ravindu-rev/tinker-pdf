//! `css-lists-3` §4's counters, walked over the element tree once the cascade
//! is done, and `css-counter-styles-3`'s predefined styles they are drawn in.
//!
//! # Why a second walk and not part of the cascade
//!
//! A counter's value at an element depends on every element **before** it in
//! the tree that generated a box — and whether an element generates a box is
//! its computed `display`, and its ancestors'. The cascade computes styles in
//! document order too, but a counter reset on an element is visible to that
//! element's *following siblings*, so the value at one element is not a
//! function of its ancestors' styles alone, which is all the cascade's one
//! pass has in hand. Doing it afterwards, over finished styles, is what keeps
//! the two questions apart.
//!
//! # The scope rule, in the shape it is implemented
//!
//! §4.5 states it as sets of counters copied from a parent, a preceding sibling
//! and the element before in tree order. It is implemented as the equivalent
//! stack: a counter instantiated on an element is **owned by that element's
//! parent**, is visible to the element, its descendants and its following
//! siblings, and is popped when its owner closes. §4.5's *"if innermost
//! counter's originating element is element or a previous sibling of element,
//! remove innermost counter"* is the case where the innermost instance of that
//! name has the same owner, and it is overwritten rather than nested — which
//! is why two sibling `<ol>`s each number from one rather than the second
//! nesting inside the first.
//!
//! `::before` is the originating element's first child and `::after` its last,
//! for §4.5's purposes as for layout's, so a `::before`'s `counter-increment`
//! is seen by the element's children and an `::after`'s by nothing after it.
//! An element that generates no box — `display: none`, or inside one — neither
//! changes a counter nor reads one (§4.3).
//!
//! # What it costs
//!
//! Every operation — an instantiation, an increment, a set, a value read — is
//! charged to the cascade's own work cap, [`crate::limits::MAX_SELECTOR_MATCHES`].
//! A stylesheet can name thousands of counters on every element; charging the
//! same budget the selectors spend bounds both the time and the instances live
//! at once (one at most per operation), and refuses such a book exactly as a
//! book whose selectors defeat the index is refused.
//!
//! # In a document that is given in parts
//!
//! The first element after those that are gone ([`crate::part`]) says what the
//! counters were after them, and the walk goes on from that. An element that
//! every part has after a list — a table's footer — reads the same in each, so
//! it may read no counter that something in the list has moved: what that comes
//! to is known when the list ends, and is refused by name before.

use std::collections::BTreeMap;

use crate::cascade::{ComputedStyle, Generated, Language, PseudoBox, StyleTree};
use crate::part;
use crate::property::{ContentItem, Display, ListStyleType, QuoteKeyword, Quotes};
use crate::quotes::pairs_of;
use crate::{Budget, Element, Refusal};

/// The counter `display: list-item` increments without being asked,
/// `css-lists-3` §4.6.
pub const LIST_ITEM: &str = "list-item";

/// One counter.
#[derive(Clone, Copy)]
struct Instance {
    /// The parent of the element that instantiated it; `None` for the root.
    owner: Option<usize>,
    value: i64,
    /// Whether something in a list has changed it since it was set outside of one.
    is_moved: bool,
}

/// The counters where an element begins, for a walk that goes on there over other
/// elements: each owner is how deep it is in what is open.
#[derive(Clone, Debug, Default)]
pub(crate) struct Counters {
    /// Every instance in the order they were made.
    instances: Vec<(String, Option<usize>, i64, bool)>,
    quote_depth: usize,
    is_quote_moved: bool,
}

/// The live counters at one point of the walk.
#[derive(Default)]
struct Scope {
    /// Per name, the instances in scope, outermost first.
    by_name: BTreeMap<String, Vec<Instance>>,
    /// Every instance pushed, in order, so that closing an element pops what it
    /// owns without searching.
    log: Vec<(String, Option<usize>)>,
    /// `css-content-3` §3.3's quote depth: how many `open-quote`s and
    /// `no-open-quote`s have been met in tree order, less the closes. One
    /// number for the whole document, which is what makes a `<q>` inside a
    /// `<q>` take the second pair.
    quote_depth: usize,
    /// Whether something in a list left the depth other than it was before it.
    is_quote_moved: bool,
    /// Whether the walk is in an element of a list, and whether it is in one that every
    /// part has after a list.
    is_listed: bool,
    is_after: bool,
    /// The element that it is at.
    at: usize,
}

impl Scope {
    /// §4.5's *instantiate a counter*.
    fn instantiate(
        &mut self,
        name: &str,
        value: i64,
        owner: Option<usize>,
        budget: &mut Budget,
    ) -> Result<(), Refusal> {
        budget.spend_match()?;
        let stack = self.by_name.entry(name.to_owned()).or_default();
        let made = Instance {
            owner,
            value,
            is_moved: self.is_listed,
        };
        match stack.last_mut() {
            // The innermost instance came from this element or a previous
            // sibling: §4.5 removes it, and a new one at the same depth with
            // the same owner is that instance overwritten.
            Some(held) if held.owner == owner => *held = made,
            _ => {
                stack.push(made);
                self.log.push((name.to_owned(), owner));
            }
        }
        Ok(())
    }

    /// Refuses to read what a list has changed where the rest of it is still to come.
    fn is_known(&self, is_moved: bool) -> Result<(), Refusal> {
        match is_moved && self.is_after {
            true => Err(part::still_to_come(self.at, "counter()")),
            false => Ok(()),
        }
    }

    /// The value of the innermost instance.
    fn read(
        &mut self,
        name: &str,
        owner: Option<usize>,
        budget: &mut Budget,
    ) -> Result<i64, Refusal> {
        let held = *self.innermost(name, owner, budget)?;
        self.is_known(held.is_moved)?;
        Ok(held.value)
    }

    /// Changes the value of the innermost instance.
    fn change(
        &mut self,
        name: &str,
        owner: Option<usize>,
        budget: &mut Budget,
        to: impl Fn(i64) -> i64,
    ) -> Result<(), Refusal> {
        let is_listed = self.is_listed;
        let held = self.innermost(name, owner, budget)?;
        held.value = to(held.value);
        held.is_moved |= is_listed;
        Ok(())
    }

    /// The innermost instance, instantiated at zero where there is none —
    /// §4.3's and §4.8's shared fallback.
    fn innermost(
        &mut self,
        name: &str,
        owner: Option<usize>,
        budget: &mut Budget,
    ) -> Result<&mut Instance, Refusal> {
        budget.spend_match()?;
        let stack = self.by_name.entry(name.to_owned()).or_default();
        if stack.is_empty() {
            stack.push(Instance {
                owner,
                value: 0,
                is_moved: false,
            });
            self.log.push((name.to_owned(), owner));
        }
        // At least one: the branch above pushed one where there was none.
        let last = stack.len() - 1;
        Ok(&mut stack[last])
    }

    /// Every instance in scope, outermost first, for `counters()`.
    fn all(
        &mut self,
        name: &str,
        owner: Option<usize>,
        budget: &mut Budget,
    ) -> Result<Vec<i64>, Refusal> {
        self.innermost(name, owner, budget)?;
        let held = self.by_name.get(name).map_or(&[][..], Vec::as_slice);
        self.is_known(held.iter().any(|one| one.is_moved))?;
        let values: Vec<i64> = held.iter().map(|one| one.value).collect();
        for _ in 1..values.len() {
            budget.spend_match()?;
        }
        Ok(values)
    }

    /// The walk is at an element, or at the end of it.
    fn goes_to(&mut self, element: &Open) {
        self.at = element.at;
        self.is_listed = element.is_listed;
        self.is_after = element.is_after;
    }

    /// An element's subtree has ended: what its children instantiated goes.
    fn close(&mut self, element: usize) {
        while let Some((name, owner)) = self.log.last() {
            if *owner != Some(element) {
                break;
            }
            if let Some(stack) = self.by_name.get_mut(name) {
                stack.pop();
            }
            self.log.pop();
        }
    }

    /// One box's `counter-reset`, `counter-increment` and `counter-set`, in
    /// that order (§4.2 to §4.4), with §4.6's implicit `list-item` increment.
    fn apply(
        &mut self,
        style: &ComputedStyle,
        owner: Option<usize>,
        list_item: bool,
        budget: &mut Budget,
    ) -> Result<(), Refusal> {
        for change in &style.counter_reset {
            self.instantiate(&change.name, i64::from(change.value), owner, budget)?;
        }
        let mut list_item_named = false;
        for change in &style.counter_increment {
            list_item_named |= change.name == LIST_ITEM;
            let by = i64::from(change.value);
            self.change(&change.name, owner, budget, |value| {
                value.saturating_add(by)
            })?;
        }
        if list_item && !list_item_named {
            self.change(LIST_ITEM, owner, budget, |value| value.saturating_add(1))?;
        }
        for change in &style.counter_set {
            self.change(&change.name, owner, budget, |_| i64::from(change.value))?;
        }
        Ok(())
    }

    /// The counters as they are, with what is open.
    fn snapshot(&self, open: &[Open]) -> Counters {
        let mut taken: BTreeMap<&str, usize> = BTreeMap::new();
        let instances = self.log.iter().filter_map(|(name, owner)| {
            let nth = taken.entry(name.as_str()).or_insert(0);
            let held = self.by_name.get(name)?.get(*nth)?;
            *nth += 1;
            let depth = open.iter().position(|one| Some(one.at) == *owner);
            Some((name.clone(), depth, held.value, held.is_moved))
        });
        Counters {
            instances: instances.collect(),
            quote_depth: self.quote_depth,
            is_quote_moved: self.is_quote_moved,
        }
    }

    /// Goes on from what the counters were after elements that are gone.
    fn restore(&mut self, counters: &Counters, open: &[Open]) {
        self.by_name.clear();
        self.log.clear();
        for (name, depth, value, is_moved) in &counters.instances {
            let owner = depth.and_then(|depth| open.get(depth)).map(|one| one.at);
            self.by_name
                .entry(name.clone())
                .or_default()
                .push(Instance {
                    owner,
                    value: *value,
                    is_moved: *is_moved,
                });
            self.log.push((name.clone(), owner));
        }
        self.quote_depth = counters.quote_depth;
        self.is_quote_moved = counters.is_quote_moved;
    }

    /// One quote keyword: the mark it produces, and the depth moved.
    ///
    /// `css-content-3` §3.3: an open mark is the pair at the current depth —
    /// the last pair where the depth is past the list — and then the depth
    /// rises; a close lowers it first and then takes that level's close mark,
    /// and a close at depth zero produces nothing and stays at zero. Under
    /// `none` the depth still moves, so the marks a later `quotes` declares
    /// sit at the depth the document says. Under `auto` the pairs are those of
    /// the `language`.
    fn quote(
        &mut self,
        keyword: QuoteKeyword,
        quotes: &Quotes,
        language: Option<&Language>,
    ) -> String {
        let pick = |depth: usize, open: bool| -> String {
            match quotes {
                Quotes::Pairs(pairs) => pairs
                    .get(depth)
                    .or(pairs.last())
                    .map(|(o, c)| if open { o.clone() } else { c.clone() })
                    .unwrap_or_default(),
                Quotes::Auto => {
                    let [outer, inner] = pairs_of(language.map(Language::as_str));
                    let (o, c) = if depth == 0 { outer } else { inner };
                    String::from(if open { o } else { c })
                }
                Quotes::None => String::new(),
            }
        };
        match keyword {
            QuoteKeyword::Open => {
                let mark = pick(self.quote_depth, true);
                self.quote_depth = self.quote_depth.saturating_add(1);
                mark
            }
            QuoteKeyword::NoOpen => {
                self.quote_depth = self.quote_depth.saturating_add(1);
                String::new()
            }
            QuoteKeyword::Close => match self.quote_depth.checked_sub(1) {
                Some(depth) => {
                    self.quote_depth = depth;
                    pick(depth, false)
                }
                None => String::new(),
            },
            QuoteKeyword::NoClose => {
                self.quote_depth = self.quote_depth.saturating_sub(1);
                String::new()
            }
        }
    }

    /// Writes what the `content` of a box that the element at `at` generates comes to: its
    /// text, and where in that its pictures are.
    ///
    /// Its quotation marks are those that the text round the element has, where they are left
    /// to its language: *"the content language of the parent (or, if there is no parent, of the
    /// element itself)"* (`css-content-3` §2.4.1), so that a quotation in another language than
    /// what it is in has the marks of that (§2.4.2's note).
    fn write<E: Element>(
        &mut self,
        generated: &mut PseudoBox,
        (elements, styles): (&[E], &[ComputedStyle]),
        at: usize,
        budget: &mut Budget,
    ) -> Result<(), Refusal> {
        let owner = Some(at);
        let Some(element) = elements.get(at) else {
            return Ok(());
        };
        let around = styles.get(element.parent().unwrap_or(at));
        let language = around.and_then(|style| style.language.as_ref());
        let quotes = &generated.style.quotes;
        let mut text = String::new();
        let mut pictures = Vec::new();
        for item in &generated.content {
            match item {
                ContentItem::Text(literal) => text.push_str(literal),
                // §2.4: an attribute the element does not carry contributes
                // the empty string, which is the specification's own answer.
                ContentItem::Attr(name) => text.push_str(element.attribute(name).unwrap_or("")),
                ContentItem::Picture(image) => pictures.push((text.len(), image.clone())),
                ContentItem::Counter { name, style } => {
                    let value = self.read(name, owner, budget)?;
                    text.push_str(&represent(value, *style));
                }
                ContentItem::Quote(keyword) => {
                    if matches!(keyword, QuoteKeyword::Open | QuoteKeyword::Close) {
                        self.is_known(self.is_quote_moved)?;
                    }
                    text.push_str(&self.quote(*keyword, quotes, language));
                }
                ContentItem::Counters {
                    name,
                    separator,
                    style,
                } => {
                    let values = self.all(name, owner, budget)?;
                    for (index, value) in values.iter().enumerate() {
                        if index > 0 {
                            text.push_str(separator);
                        }
                        text.push_str(&represent(*value, *style));
                    }
                }
            }
        }
        (generated.text, generated.pictures) = (text, pictures);
        Ok(())
    }
}

/// An element that the walk is in.
#[derive(Clone, Copy)]
struct Open {
    at: usize,
    /// Whether it generates a box.
    boxed: bool,
    /// Whether it is in an element of a list, or is one, and whether it is in one that
    /// comes after a list, or is that.
    is_listed: bool,
    is_after: bool,
    /// The quote depth where it began.
    quotes: usize,
}

/// Walks the tree, writing every generated box's text and every list item's
/// marker into `generated`.
///
/// `elements` is in document order, parents before children, which the cascade
/// has already checked; `styles` and `generated` are parallel to it.
pub(crate) fn resolve<E: Element>(
    elements: &[E],
    styles: &[ComputedStyle],
    generated: &mut [Generated],
    budget: &mut Budget,
) -> Result<(), Refusal> {
    let (mut scope, mut open) = walk((elements, styles), generated, elements.len(), budget)?;
    while let Some(top) = open.pop() {
        finish((elements, styles), generated, &mut scope, top, budget)?;
    }
    Ok(())
}

/// The counters where the element at `index` begins.
pub(crate) fn before<E: Element>(
    elements: &[E],
    tree: &mut StyleTree,
    index: usize,
    budget: &mut Budget,
) -> Result<Counters, Refusal> {
    let StyleTree {
        styles, generated, ..
    } = tree;
    // What it writes is what is there.
    let of = (elements, styles.as_slice());
    let (mut scope, mut open) = walk(of, generated, index, budget)?;
    let element = elements.get(index);
    let parent = element.and_then(Element::parent);
    close_to(parent, of, generated, &mut scope, &mut open, budget)?;
    if let Some(passed) = element.and_then(Element::passed) {
        // Nothing more than what was gone before this part is before the element.
        scope.restore(&passed.counters, &open);
    }
    Ok(scope.snapshot(&open))
}

/// Ends the elements that are open down to `parent`.
fn close_to<E: Element>(
    parent: Option<usize>,
    of: (&[E], &[ComputedStyle]),
    generated: &mut [Generated],
    scope: &mut Scope,
    open: &mut Vec<Open>,
    budget: &mut Budget,
) -> Result<(), Refusal> {
    while let Some(&top) = open.last() {
        if Some(top.at) == parent {
            break;
        }
        open.pop();
        finish(of, generated, scope, top, budget)?;
    }
    Ok(())
}

/// The walk over the elements before `end`. Returns the counters there and the open
/// elements, outermost first.
fn walk<E: Element>(
    (elements, styles): (&[E], &[ComputedStyle]),
    generated: &mut [Generated],
    end: usize,
    budget: &mut Budget,
) -> Result<(Scope, Vec<Open>), Refusal> {
    let mut scope = Scope::default();
    let mut open: Vec<Open> = Vec::new();
    for at in 0..end.min(elements.len()) {
        let parent = elements[at].parent();
        close_to(
            parent,
            (elements, styles),
            generated,
            &mut scope,
            &mut open,
            budget,
        )?;
        let Some(style) = styles.get(at) else {
            continue;
        };
        if let Some(passed) = elements[at].passed() {
            scope.restore(&passed.counters, &open);
        }
        let outer = open.last();
        let is_member = elements[at].listed().is_member();
        let previous = elements[at].previous_sibling();
        let is_next = previous.is_some_and(|previous| elements[previous].listed().is_member());
        let is_after = outer.is_some_and(|outer| outer.is_after) || (is_next && !is_member);
        let element = Open {
            at,
            boxed: outer.is_none_or(|outer| outer.boxed) && style.display != Display::None,
            is_listed: outer.is_some_and(|outer| outer.is_listed) || is_member,
            is_after,
            quotes: scope.quote_depth,
        };
        open.push(element);
        if !element.boxed {
            continue;
        }
        scope.goes_to(&element);
        let list_item = style.display == Display::ListItem;
        scope.apply(style, parent, list_item, budget)?;
        let marker = if list_item {
            let value = scope.read(LIST_ITEM, parent, budget)?;
            Some(marker_text(style.list_style_type, value))
        } else {
            None
        };
        let Some(slot) = generated.get_mut(at) else {
            continue;
        };
        slot.marker = marker;
        if let Some(before) = slot.before.as_mut() {
            if before.style.display != Display::None {
                scope.apply(&before.style, Some(at), false, budget)?;
                scope.write(before, (elements, styles), at, budget)?;
            }
        }
    }
    Ok((scope, open))
}

/// An element's subtree has ended: its `::after`, then its scope.
fn finish<E: Element>(
    (elements, styles): (&[E], &[ComputedStyle]),
    generated: &mut [Generated],
    scope: &mut Scope,
    element: Open,
    budget: &mut Budget,
) -> Result<(), Refusal> {
    let at = element.at;
    if element.boxed {
        scope.goes_to(&element);
        if let Some(after) = generated.get_mut(at).and_then(|slot| slot.after.as_mut()) {
            if after.style.display != Display::None {
                scope.apply(&after.style, Some(at), false, budget)?;
                scope.write(after, (elements, styles), at, budget)?;
            }
        }
    }
    let is_member = elements[at].listed().is_member();
    scope.is_quote_moved |= is_member && scope.quote_depth != element.quotes;
    scope.close(at);
    Ok(())
}

/// A counter value in a predefined counter style, `css-counter-styles-3` §6,
/// without a suffix — what `counter()` produces.
///
/// The alphabetic and additive styles have a **range**, and a value outside it
/// is drawn in the fallback style, `decimal` (§2.2): `lower-alpha` has no
/// zero and `lower-roman` stops at 3 999. A cyclic style draws every value,
/// negative ones included, as its one symbol.
#[must_use]
pub fn represent(value: i64, style: ListStyleType) -> String {
    match style {
        ListStyleType::None => String::new(),
        ListStyleType::Disc => "\u{2022}".to_string(),
        ListStyleType::Circle => "\u{25e6}".to_string(),
        ListStyleType::Square => "\u{25aa}".to_string(),
        ListStyleType::Decimal => value.to_string(),
        ListStyleType::LowerAlpha => alphabetic(value, b'a'),
        ListStyleType::UpperAlpha => alphabetic(value, b'A'),
        ListStyleType::LowerRoman => roman(value).to_lowercase(),
        ListStyleType::UpperRoman => roman(value),
    }
}

/// A list item's marker text: [`represent`] with the style's suffix.
///
/// §6's suffix is `". "` for the numeric, alphabetic and additive styles and
/// `" "` for the cyclic ones; the space is left to whoever places the marker,
/// because an `outside` marker is set clear of the box by a gap of its own and
/// an `inside` one by the space, and a marker carrying both would be set twice
/// as far from its text.
#[must_use]
pub fn marker_text(style: ListStyleType, value: i64) -> String {
    match style {
        ListStyleType::None => String::new(),
        ListStyleType::Disc | ListStyleType::Circle | ListStyleType::Square => {
            represent(value, style)
        }
        ListStyleType::Decimal
        | ListStyleType::LowerAlpha
        | ListStyleType::UpperAlpha
        | ListStyleType::LowerRoman
        | ListStyleType::UpperRoman => format!("{}.", represent(value, style)),
    }
}

/// Bijective base 26: 1 is `a`, 26 is `z`, 27 is `aa`. **Not** ordinary base
/// 26: there is no digit for zero, which is why zero and the negatives fall
/// back to decimal.
fn alphabetic(value: i64, first: u8) -> String {
    if value < 1 {
        return value.to_string();
    }
    let mut out = Vec::new();
    let mut n = value;
    while n > 0 {
        let digit = (n - 1) % 26;
        // In 0..26 by the line above, so the addition stays a letter.
        out.push(first + digit as u8);
        n = (n - 1) / 26;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// Additive Roman numerals over §6's range, 1 to 3 999; decimal outside it.
fn roman(value: i64) -> String {
    const TABLE: [(i64, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    if !(1..=3_999).contains(&value) {
        return value.to_string();
    }
    let mut out = String::new();
    let mut n = value;
    for (step, sign) in TABLE {
        while n >= step {
            out.push_str(sign);
            n -= step;
        }
    }
    out
}
