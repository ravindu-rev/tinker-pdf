//! Customizable `<select>`: which of its options is selected, and the copy of
//! that one which a `<selectedcontent>` holds.
//!
//! A `<selectedcontent>` in the button of a `<select>` shows the content of the
//! selected option, and it is the parser that puts it there: HTML §4.10.7 has a
//! select's options, their selectedness and what is copied when, §4.10.10 what
//! inserting, moving and closing an `<option>` does, and §4.10.17 the copy. One
//! method here for each of their algorithms, under the standard's name for it.
//!
//! **What a parser with scripting disabled never meets is not here**: a user who
//! picks an option, an attribute that changes, an option's *dirtiness*, which
//! only those two set, and the *source option* of a copy, whose selectedness is no
//! part of a tree. The microtask that updates a select once all of its options have
//! been moved about runs when the token that moved them has been handled.
//!
//! # What it costs a page that has none
//!
//! Nothing but a branch. No `<selectedcontent>` can come of a text without that
//! name in it, so the first `<select>` has the text looked through for the name
//! ([`Selects::has_begun`]), and a tree builder over a text that has neither keeps no
//! state here and takes no step.
//!
//! # What it costs one that has
//!
//! Selectedness is decided as each option is inserted. The standard goes over all of
//! a select's options for that, which would make a list of them cost its square; an
//! option is almost always inserted behind every other, and one there is decided by
//! the one that was selected before it ([`TreeBuilder::option_is_inserted`]). Only
//! what the adoption agency or a table moves inside a select goes over the options
//! again, and each node looked at is a unit of [`Limits::max_tokens`], as each node
//! of a copy is; the bytes a copy holds are spent from [`MAX_HTML_CLONE_BYTES`].
//!
//! [`Limits::max_tokens`]: crate::Limits::max_tokens
//! [`MAX_HTML_CLONE_BYTES`]: crate::limits::MAX_HTML_CLONE_BYTES

use std::collections::BTreeMap;

use super::{Element, Namespace, NodeData, TreeBuilder};

/// The name that has to be in a text for any of this to be of one.
const SELECTED_CONTENT: &str = "selectedcontent";

/// An `<option>` that has been inserted.
#[derive(Clone, Copy, Debug)]
struct OptionState {
    /// Its *selectedness*.
    is_selected: bool,
    /// Its *cached nearest ancestor select element*.
    select: Option<usize>,
}

/// A `<select>` that an option or a `<selectedcontent>` has been inserted in.
#[derive(Clone, Debug, Default)]
struct SelectState {
    /// The one option of its list whose selectedness is true.
    selected: Option<usize>,
    /// Its *pending selectedcontent update*.
    is_pending: bool,
    /// Its descendant `<selectedcontent>` elements that are not *disabled*.
    contents: Vec<usize>,
}

/// All that a parse knows of its selects.
#[derive(Debug, Default)]
pub(super) struct Selects<'a> {
    /// What is parsed, until the first select is met.
    unread: Option<&'a str>,
    /// Whether that has a `<selectedcontent>` in it at all, and a select.
    is_asked: bool,
    options: BTreeMap<usize, OptionState>,
    selects: BTreeMap<usize, SelectState>,
    /// The select that each `<selectedcontent>` is the copy of: its *cached
    /// select*, and none where it is disabled.
    contents: BTreeMap<usize, Option<usize>>,
    /// The selects whose update is queued.
    queued: Vec<usize>,
}

impl<'a> Selects<'a> {
    /// The state a parse of `text` begins with.
    pub(super) fn of(text: &'a str) -> Selects<'a> {
        Selects {
            unread: Some(text),
            ..Selects::default()
        }
    }

    /// A `<select>` has been inserted, and options may be in it from now on.
    pub(super) fn has_begun(&mut self) {
        let Some(text) = self.unread.take() else {
            return;
        };
        let name = SELECTED_CONTENT.as_bytes();
        let is_there = |at: &[u8]| at.eq_ignore_ascii_case(name);
        self.is_asked = text.as_bytes().windows(name.len()).any(is_there);
    }
}

impl TreeBuilder<'_> {
    // ---- When the parser calls ------------------------------------------

    /// The insertion steps and the post-connection steps of `node`, an element the
    /// parser has just inserted.
    pub(super) fn element_is_inserted(&mut self, node: usize) {
        if !self.selects.is_asked {
            return;
        }
        if self.is_html(node, "option") {
            self.option_is_inserted(node);
        } else if self.is_html(node, SELECTED_CONTENT) {
            self.content_is_inserted(node);
            self.content_is_connected(node);
        }
    }

    /// The *children parsed steps* of `node`, which has left the stack of open
    /// elements (§13.2.4.2, *finish parsing the children of an element*).
    pub(super) fn children_are_parsed(&mut self, node: usize) {
        if !self.selects.is_asked || self.halt {
            return;
        }
        if let Some(option) = self.selects.options.get(&node).copied() {
            let select = option.select.filter(|&select| !self.is_multiple(select));
            if let Some(select) = select.filter(|_| option.is_selected) {
                self.update_contents_of(select);
            }
        } else if self.selects.selects.contains_key(&node) && self.is_multiple(node) {
            self.copy_options_into_contents_of(node);
        }
    }

    /// Whether moving `node` may take an option or a `<selectedcontent>` out of its
    /// select: whether it stands in one.
    pub(super) fn is_in_a_select(&self, node: usize) -> bool {
        self.selects.is_asked
            && self
                .ancestors(node)
                .any(|ancestor| self.selects.selects.contains_key(&ancestor))
    }

    /// The removing steps of `root` and of all that is under it, which has just been
    /// taken out of its parent.
    pub(super) fn subtree_is_removed(&mut self, root: usize) {
        for node in self.of_selects_under(root) {
            if self.selects.options.contains_key(&node) {
                for select in self.update_nearest_select(node) {
                    self.queue_update_of(select);
                }
            } else {
                self.recalculate_disabledness(node);
            }
        }
    }

    /// The insertion steps of `root` and of all that is under it, and then the
    /// post-connection steps of them.
    pub(super) fn subtree_is_inserted(&mut self, root: usize) {
        let nodes = self.of_selects_under(root);
        for &node in &nodes {
            if self.selects.options.contains_key(&node) {
                let selects = self.update_nearest_select(node);
                if self.is_connected(node) {
                    for select in selects {
                        self.queue_update_of(select);
                    }
                }
            } else {
                self.content_is_inserted(node);
            }
        }
        for node in nodes {
            if self.selects.options.contains_key(&node) {
                self.option_is_connected(node);
            } else {
                self.content_is_connected(node);
            }
        }
    }

    /// Moves the children of `from` into `to`, each with the steps of its own move. Every
    /// one is a removal from the front of a list, which is spent as long as the list is.
    pub(super) fn move_children_one_by_one(&mut self, from: usize, to: usize) {
        while let Some(children) = self.nodes.get(from).map(|n| n.children.as_slice()) {
            let Some(&child) = children.first() else {
                return;
            };
            self.spend_many(children.len());
            if self.halt {
                return;
            }
            self.detach(child);
            self.subtree_is_removed(child);
            self.put_last(to, child);
            self.subtree_is_inserted(child);
        }
    }

    /// Every update that is queued, performed: the microtasks of a token.
    pub(super) fn perform_queued_updates(&mut self) {
        while let Some(select) = self.selects.queued.pop() {
            self.perform_pending_update_of(select);
        }
    }

    // ---- §4.10.10, the option element -----------------------------------

    /// The insertion steps and the post-connection steps of an option that the parser
    /// made: no other is inserted with it, and nothing is under it yet.
    fn option_is_inserted(&mut self, option: usize) {
        let is_selected = self.has_attribute(option, "selected");
        let select = self.nearest_select(option);
        self.selects.options.insert(
            option,
            OptionState {
                is_selected,
                select,
            },
        );
        let Some(select) = select else { return };
        let before = self.select_state(select).selected;
        let mut has_changed = false;
        if !self.is_multiple(select) {
            has_changed = match before {
                // The later of two is the one that stays selected.
                Some(other) if is_selected => {
                    let kept = self.later_of(other, option);
                    let dropped = if kept == option { other } else { option };
                    self.set_selected(dropped, false);
                    self.select_state(select).selected = Some(kept);
                    true
                }
                Some(_) => false,
                None if is_selected => {
                    self.select_state(select).selected = Some(option);
                    false
                }
                // None before it is enabled, or that one would be selected.
                None if self.is_one_row(select) && !self.is_disabled(option) => {
                    self.set_selected(option, true);
                    self.select_state(select).selected = Some(option);
                    true
                }
                None => false,
            };
        }
        let is_selected = self
            .selects
            .options
            .get(&option)
            .is_some_and(|state| state.is_selected);
        if (is_selected || has_changed || self.is_multiple(select)) && self.is_connected(option) {
            self.queue_update_of(select);
        }
        self.option_is_connected(option);
    }

    /// The option's post-connection steps.
    fn option_is_connected(&mut self, option: usize) {
        let select = self.selects.options.get(&option).and_then(|o| o.select);
        let Some(select) = select.filter(|&select| !self.is_multiple(select)) else {
            return;
        };
        if self.select_state(select).is_pending {
            self.update_contents_of(select);
        }
    }

    /// *Update an option's nearest ancestor select*, and the selects whose copies need
    /// an update for it.
    fn update_nearest_select(&mut self, option: usize) -> Vec<usize> {
        let old = self.selects.options.get(&option).and_then(|o| o.select);
        let new = self.nearest_select(option);
        if let Some(state) = self.selects.options.get_mut(&option) {
            state.select = new;
        }
        let mut result = Vec::new();
        if old == new {
            return result;
        }
        for select in [old, new].into_iter().flatten() {
            let has_changed = self.set_selectedness_in(select);
            let is_selected = self
                .selects
                .options
                .get(&option)
                .is_some_and(|state| state.is_selected);
            if is_selected || has_changed || self.is_multiple(select) {
                result.push(select);
            }
        }
        result
    }

    /// *Get the nearest ancestor select*.
    fn nearest_select(&self, option: usize) -> Option<usize> {
        let mut is_in_a_group = false;
        for ancestor in self.ancestors(option) {
            let barriers = ["datalist", "hr", "option", SELECTED_CONTENT];
            if self.is_html_one_of(ancestor, &barriers) {
                return None;
            }
            if self.is_html(ancestor, "optgroup") {
                if is_in_a_group {
                    return None;
                }
                is_in_a_group = true;
            }
            if self.is_html(ancestor, "select") {
                return Some(ancestor);
            }
        }
        None
    }

    /// Whether the option is *disabled*: by its own attribute, or its group's.
    fn is_disabled(&self, option: usize) -> bool {
        if self.has_attribute(option, "disabled") {
            return true;
        }
        for ancestor in self.ancestors(option) {
            if self.is_html_one_of(ancestor, &["select", "hr", "datalist", "option"]) {
                return false;
            }
            if self.is_html(ancestor, "optgroup") {
                return self.has_attribute(ancestor, "disabled");
            }
        }
        false
    }

    // ---- §4.10.7, the select element ------------------------------------

    /// *Get the list of options*, in tree order.
    fn options_of(&mut self, select: usize) -> Vec<usize> {
        let mut options = Vec::new();
        // Each with whether it is in a group of the select's.
        let mut left = self.children_reversed(select, false);
        while let Some((node, is_in_a_group)) = left.pop() {
            self.spend();
            self.steps.one();
            if self.halt {
                break;
            }
            if self.selects.options.contains_key(&node) {
                options.push(node);
            }
            let is_a_group = self.is_html(node, "optgroup");
            let ends = ["select", "hr", "option", "datalist", SELECTED_CONTENT];
            if self.is_html_one_of(node, &ends) || (is_a_group && is_in_a_group) {
                continue;
            }
            left.extend(self.children_reversed(node, is_in_a_group || is_a_group));
        }
        options
    }

    /// The *selectedness setting algorithm*, and whether it changed any.
    fn set_selectedness_in(&mut self, select: usize) -> bool {
        if self.is_multiple(select) {
            return false;
        }
        let mut has_changed = false;
        let (mut first_enabled, mut last_selected) = (None, None);
        for option in self.options_of(select) {
            let state = self.selects.options.get(&option);
            if state.is_some_and(|state| state.is_selected) {
                if let Some(before) = last_selected.replace(option) {
                    self.set_selected(before, false);
                    has_changed = true;
                }
            }
            if first_enabled.is_none() && !self.is_disabled(option) {
                first_enabled = Some(option);
            }
        }
        if last_selected.is_none() && self.is_one_row(select) {
            if let Some(option) = first_enabled {
                self.set_selected(option, true);
                last_selected = first_enabled;
                has_changed = true;
            }
        }
        self.select_state(select).selected = last_selected;
        has_changed
    }

    /// *Queue an update of a select's descendant selectedcontent elements*.
    fn queue_update_of(&mut self, select: usize) {
        if self.is_multiple(select) && self.open.contains(&select) {
            return;
        }
        let state = self.select_state(select);
        if state.is_pending || state.contents.is_empty() {
            return;
        }
        state.is_pending = true;
        self.selects.queued.push(select);
    }

    /// *Perform a select's pending selectedcontent update*.
    fn perform_pending_update_of(&mut self, select: usize) {
        if !self.select_state(select).is_pending {
            return;
        }
        if self.is_multiple(select) {
            self.copy_options_into_contents_of(select);
        } else {
            self.update_contents_of(select);
        }
    }

    /// The *display size* being 1.
    fn is_one_row(&self, select: usize) -> bool {
        let size = self.element(select).and_then(|e| e.attribute("size"));
        match size.and_then(non_negative_integer) {
            Some(size) => size == 1,
            None => !self.is_multiple(select),
        }
    }

    fn is_multiple(&self, select: usize) -> bool {
        self.has_attribute(select, "multiple")
    }

    // ---- §4.10.17, the selectedcontent element --------------------------

    /// *Update a select's descendant selectedcontent elements*.
    fn update_contents_of(&mut self, select: usize) {
        if self.is_multiple(select) {
            return;
        }
        let state = self.select_state(select);
        state.is_pending = false;
        let selected = state.selected;
        for content in state.contents.clone() {
            self.spend();
            self.empty(content);
            if let Some(option) = selected.filter(|_| !self.halt) {
                self.copy_children(option, content);
            }
        }
    }

    /// *Clone a select's options into its descendant selectedcontent elements*.
    fn copy_options_into_contents_of(&mut self, select: usize) {
        self.select_state(select).is_pending = false;
        if self.open.contains(&select) {
            return;
        }
        for content in self.select_state(select).contents.clone() {
            self.empty(content);
            for option in self.options_of(select) {
                let Some(copy) = self.copy_node(option) else {
                    return;
                };
                self.put_last(content, copy);
                self.copy_children(option, copy);
            }
        }
    }

    /// The insertion steps of a `<selectedcontent>`.
    fn content_is_inserted(&mut self, content: usize) {
        let select = self.recalculate_disabledness(content);
        if let Some(select) = select.filter(|_| self.is_connected(content)) {
            self.queue_update_of(select);
        }
    }

    /// Its post-connection steps.
    fn content_is_connected(&mut self, content: usize) {
        if let Some(Some(select)) = self.selects.contents.get(&content).copied() {
            self.perform_pending_update_of(select);
        }
    }

    /// *Recalculate a selectedcontent element's disabledness*, and the select it is a
    /// copy of the options of, none where it is disabled.
    fn recalculate_disabledness(&mut self, content: usize) -> Option<usize> {
        let mut select = None;
        for ancestor in self.ancestors(content) {
            if self.is_html(ancestor, "select") && select.is_none() {
                select = Some(ancestor);
            } else if self.is_html_one_of(ancestor, &["select", "option", SELECTED_CONTENT]) {
                select = None;
                break;
            }
        }
        let before = self.selects.contents.insert(content, select).flatten();
        if before != select {
            if let Some(before) = before {
                let contents = &mut self.select_state(before).contents;
                contents.retain(|&other| other != content);
            }
            if let Some(select) = select {
                self.select_state(select).contents.push(content);
            }
        }
        select
    }

    /// *Clone an option's children* into `target`, but for what is *excluded from a
    /// selectedcontent*.
    fn copy_children(&mut self, option: usize, target: usize) {
        let mut left: Vec<(usize, usize)> = self
            .children_reversed(option, false)
            .into_iter()
            .map(|(child, _)| (child, target))
            .collect();
        while let Some((node, parent)) = left.pop() {
            if self.is_excluded(node) {
                continue;
            }
            // Two texts are never beside each other in this tree, and are where what
            // stood between them is excluded.
            if let Some(NodeData::Text(text)) = self.nodes.get(node).map(|n| &n.data) {
                let text = text.clone();
                if !self.charge_copy(text.len(), 0) {
                    return;
                }
                let last = self.nodes.get(parent).and_then(|n| n.children.last());
                if let Some(&last) = last {
                    if let Some(NodeData::Text(before)) =
                        self.nodes.get_mut(last).map(|n| &mut n.data)
                    {
                        before.push_str(&text);
                        continue;
                    }
                }
                let copy = self.new_node(NodeData::Text(text));
                self.put_last(parent, copy);
                continue;
            }
            let Some(copy) = self.copy_node(node) else {
                return;
            };
            self.put_last(parent, copy);
            left.extend(
                self.children_reversed(node, false)
                    .into_iter()
                    .map(|(child, _)| (child, copy)),
            );
            // A template's cloning steps clone its contents.
            let contents = |node| self.element(node).and_then(|e| e.template_contents);
            if let (Some(from), Some(to)) = (contents(node), contents(copy)) {
                left.extend(
                    self.children_reversed(from, false)
                        .into_iter()
                        .map(|(child, _)| (child, to)),
                );
            }
        }
    }

    /// *Is excluded from a selectedcontent*.
    fn is_excluded(&self, node: usize) -> bool {
        self.is_html_one_of(node, &["script", "frame", "iframe", "embed", "object"])
            || self.is_in(node, Namespace::Svg, &["script"])
    }

    /// A copy of `node` without its children, charged as a clone of a formatting
    /// element is; `None` where that stops the parse.
    fn copy_node(&mut self, node: usize) -> Option<usize> {
        let data = self.nodes.get(node)?.data.clone();
        let (bytes, attributes) = match &data {
            NodeData::Element(element) => (attribute_bytes(element), element.attributes.len()),
            NodeData::Text(text) | NodeData::Comment(text) => (text.len(), 0),
            NodeData::Document | NodeData::Fragment | NodeData::Doctype { .. } => (0, 0),
        };
        if !self.charge_copy(bytes, attributes) {
            return None;
        }
        let has_contents = matches!(
            &data,
            NodeData::Element(Element {
                template_contents: Some(_),
                ..
            })
        );
        let copy = self.new_node(data);
        if has_contents {
            let contents = self.new_node(NodeData::Fragment);
            if let Some(NodeData::Element(element)) = self.nodes.get_mut(copy).map(|n| &mut n.data)
            {
                element.template_contents = Some(contents);
            }
        }
        (!self.halt).then_some(copy)
    }

    // ---- The tree -------------------------------------------------------

    /// The option that `later_of` two of one select, of which `new` has just been
    /// inserted, comes last in tree order.
    fn later_of(&self, old: usize, new: usize) -> usize {
        // An option is a leaf of its select's list, so neither holds the other, and
        // below their nearest common ancestor each has a branch of its own.
        let line = |node: usize| {
            let mut line: Vec<usize> = self.ancestors(node).collect();
            line.insert(0, node);
            line
        };
        let (old_line, new_line) = (line(old), line(new));
        let mut branches = old_line.iter().rev().zip(new_line.iter().rev());
        let mut parent = None;
        let apart = branches.find(|(a, b)| {
            let is_apart = a != b;
            if !is_apart {
                parent = Some(**a);
            }
            is_apart
        });
        let (Some((&old_branch, &new_branch)), Some(parent)) = (apart, parent) else {
            return new;
        };
        // What was inserted last is almost always last.
        let siblings = self.nodes.get(parent).map(|n| n.children.as_slice());
        let last = siblings.unwrap_or_default().iter().rev().find(|&&child| {
            self.steps.one();
            child == old_branch || child == new_branch
        });
        if last == Some(&old_branch) {
            old
        } else {
            new
        }
    }

    /// The ancestors of `node`, its parent first.
    fn ancestors(&self, node: usize) -> impl Iterator<Item = usize> + '_ {
        let parent = |node: usize| self.nodes.get(node).and_then(|n| n.parent);
        std::iter::successors(parent(node), move |&at| {
            self.steps.one();
            parent(at)
        })
    }

    /// Whether `node` is *connected*: in the document, and not in the contents of a
    /// template.
    fn is_connected(&self, node: usize) -> bool {
        self.ancestors(node).last() == Some(0)
    }

    /// The options and the `<selectedcontent>` elements at `root` and under it, in tree
    /// order.
    fn of_selects_under(&mut self, root: usize) -> Vec<usize> {
        let mut found = Vec::new();
        let mut left = vec![root];
        while let Some(node) = left.pop() {
            self.spend();
            self.steps.one();
            if self.halt {
                break;
            }
            if self.selects.options.contains_key(&node) || self.selects.contents.contains_key(&node)
            {
                found.push(node);
            }
            let children = self.children_reversed(node, false);
            left.extend(children.into_iter().map(|(child, _)| child));
        }
        found
    }

    /// The children of `node`, the last first, as a walk in tree order pushes them,
    /// each with `with`.
    fn children_reversed<T: Copy>(&self, node: usize, with: T) -> Vec<(usize, T)> {
        let children = self.nodes.get(node).map(|n| n.children.as_slice());
        let reversed = children.unwrap_or_default().iter().rev();
        reversed.map(|&child| (child, with)).collect()
    }

    fn put_last(&mut self, parent: usize, node: usize) {
        if let Some(parent) = self.nodes.get_mut(parent) {
            parent.children.push(node);
        }
        if let Some(node) = self.nodes.get_mut(node) {
            node.parent = Some(parent);
        }
    }

    /// Takes the children of `node` out of the tree.
    fn empty(&mut self, node: usize) {
        let children = self.nodes.get_mut(node).map(|n| &mut n.children);
        for child in children.map(std::mem::take).unwrap_or_default() {
            if let Some(child) = self.nodes.get_mut(child) {
                child.parent = None;
            }
        }
    }

    fn has_attribute(&self, node: usize, name: &str) -> bool {
        self.element(node)
            .is_some_and(|e| e.attribute(name).is_some())
    }

    fn set_selected(&mut self, option: usize, is_selected: bool) {
        if let Some(state) = self.selects.options.get_mut(&option) {
            state.is_selected = is_selected;
        }
    }

    fn select_state(&mut self, select: usize) -> &mut SelectState {
        self.selects.selects.entry(select).or_default()
    }
}

fn attribute_bytes(element: &Element) -> usize {
    let bytes = element
        .attributes
        .iter()
        .map(|a| a.name.len() + a.value.len());
    bytes.sum()
}

/// §2.3.4.2's *rules for parsing non-negative integers*, as far as an answer tells 1
/// from any other: one past what a `u32` holds is a number like any that is not 1.
fn non_negative_integer(text: &str) -> Option<u32> {
    let text = text.trim_start_matches(super::SPACE);
    let digits = text.strip_prefix('+').unwrap_or(text);
    // Minus nought is no negative number.
    let (digits, is_negative) = match text.strip_prefix('-') {
        Some(digits) => (digits, true),
        None => (digits, false),
    };
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    let digits = digits.get(..end).filter(|digits| !digits.is_empty())?;
    let value = digits.parse().unwrap_or(u32::MAX);
    (!is_negative || value == 0).then_some(value)
}
