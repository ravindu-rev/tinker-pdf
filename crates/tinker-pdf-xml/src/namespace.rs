//! The namespace bindings in scope, by prefix, and the namespaces they are of.
//!
//! Namespaces in XML §6.1: a declaration's scope is the element it is on and
//! everything inside it, and an inner declaration of a prefix shadows an outer
//! one until the inner element closes. So each prefix keeps a stack of its
//! bindings, innermost last, and the scope as a whole keeps the order they
//! were made in, so that closing an element unbinds exactly what it bound and
//! a shadowed binding comes back.
//!
//! **A lookup is one probe of one prefix's stack**, however many other
//! bindings are in scope. A search of every binding in scope, innermost
//! first, cost each name as many steps as there were bindings declared inside
//! the one it found — and an element nested a few hundred deep under elements
//! declaring a few hundred prefixes each holds tens of thousands of bindings
//! in front of every unprefixed name, which looks up the default namespace
//! (`tests/complexity.rs` holds both shapes to the size-scaling law). Nothing
//! iterates the map, so the order its hasher gives it never reaches an answer.
//!
//! **And a namespace is gone through where it is declared, and nowhere else.**
//! A declaration is a namespace's length long once, and any number of names may
//! be in it. So a binding is to a [`Namespace`], which has a number: two that the
//! same characters name have the same, whatever prefixes they are bound to and
//! however the source spells them, and two names of one element are told apart by
//! it. What it is called is shared, so that a name which is in it copies nothing.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use crate::XML_NAMESPACE;

/// Every namespace binding in scope.
#[derive(Debug, Default)]
pub(crate) struct Scope<'a> {
    /// Each prefix's bindings, innermost last. `""` is the default namespace,
    /// and a `None` is a prefix its innermost declaration undeclared.
    by_prefix: HashMap<&'a str, Vec<Option<Namespace<'a>>>>,
    /// Every prefix bound, in the order its binding was made.
    order: Vec<&'a str>,
    /// The number of each namespace that was declared so far, whether or not it
    /// is in scope still.
    numbers: HashMap<Uri<'a>, usize>,
}

/// A namespace that a name is in.
#[derive(Clone)]
pub(crate) struct Namespace<'a> {
    /// Which it is of those that the document declares: 0 is the one that `xml`
    /// is bound to.
    number: usize,
    uri: Uri<'a>,
}

/// What a namespace is called, held so that a copy of it is no copy of that.
#[derive(Clone, Eq)]
enum Uri<'a> {
    /// As the source has it.
    Literal(&'a str),
    /// With the references in it resolved.
    Resolved(Arc<str>),
}

impl Uri<'_> {
    fn as_str(&self) -> &str {
        match self {
            Uri::Literal(uri) => uri,
            Uri::Resolved(uri) => uri,
        }
    }
}

impl PartialEq for Uri<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Hash for Uri<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

impl Namespace<'_> {
    /// The one that `xml` is bound to, always, without a declaration.
    pub(crate) const XML: Namespace<'static> = Namespace {
        number: 0,
        uri: Uri::Literal(XML_NAMESPACE),
    };

    pub(crate) fn number(&self) -> usize {
        self.number
    }

    pub(crate) fn as_str(&self) -> &str {
        self.uri.as_str()
    }
}

/// As what it is called.
impl fmt::Debug for Namespace<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

impl fmt::Debug for Uri<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

impl<'a> Scope<'a> {
    /// Binds `prefix` to the namespace that is called `uri`, shadowing its outer
    /// bindings: the one place that goes through what a namespace is called.
    pub(crate) fn bind(&mut self, prefix: &'a str, uri: Option<Cow<'a, str>>) {
        let namespace = uri.map(|uri| {
            let uri = match uri {
                Cow::Borrowed(uri) => Uri::Literal(uri),
                Cow::Owned(uri) => Uri::Resolved(uri.into()),
            };
            let next = self.numbers.len() + 1;
            let number = *self.numbers.entry(uri.clone()).or_insert(next);
            Namespace { number, uri }
        });
        self.by_prefix.entry(prefix).or_default().push(namespace);
        self.order.push(prefix);
    }

    /// The innermost binding of `prefix`: `None` when it was never bound, or
    /// when its innermost declaration undeclared it.
    pub(crate) fn lookup(&self, prefix: &str) -> Option<Namespace<'a>> {
        self.by_prefix.get(prefix)?.last()?.clone()
    }

    /// What the innermost binding of `prefix` is called, as [`Scope::lookup`]
    /// finds it.
    pub(crate) fn bound(&self, prefix: &str) -> Option<&str> {
        let namespace = self.by_prefix.get(prefix)?.last()?.as_ref()?;
        Some(namespace.as_str())
    }

    /// The first, by its characters, of the prefixes that have one and that
    /// `namespace` is bound to. Every binding in scope is asked, so this is for
    /// a caller that asks for a namespace and not for a name.
    pub(crate) fn prefix_of(&self, namespace: &str) -> Option<&str> {
        let named = self.by_prefix.iter().filter(|(prefix, stack)| {
            let innermost = stack.last().and_then(Option::as_ref);
            !prefix.is_empty() && innermost.is_some_and(|its| its.as_str() == namespace)
        });
        named.map(|(prefix, _)| *prefix).min()
    }

    /// Unbinds the last `count` bindings made, which brings back whatever
    /// each of them shadowed.
    pub(crate) fn unbind(&mut self, count: usize) {
        for _ in 0..count {
            let Some(prefix) = self.order.pop() else {
                return;
            };
            if let Some(stack) = self.by_prefix.get_mut(prefix) {
                stack.pop();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `prefix` is bound to in `scope`.
    fn called(scope: &Scope<'_>, prefix: &str) -> Option<String> {
        let namespace = scope.lookup(prefix)?;
        Some(namespace.as_str().to_owned())
    }

    #[test]
    fn an_inner_binding_shadows_an_outer_one_until_it_is_unbound() {
        let mut scope = Scope::default();
        scope.bind("p", Some(Cow::Borrowed("urn:outer")));
        scope.bind("", Some(Cow::Borrowed("urn:default")));
        assert_eq!(called(&scope, "p").as_deref(), Some("urn:outer"));
        scope.bind("p", Some(Cow::Borrowed("urn:inner")));
        assert_eq!(called(&scope, "p").as_deref(), Some("urn:inner"));
        assert_eq!(called(&scope, "").as_deref(), Some("urn:default"));
        scope.unbind(1);
        assert_eq!(called(&scope, "p").as_deref(), Some("urn:outer"));
        scope.unbind(2);
        assert_eq!(called(&scope, "p"), None);
        assert_eq!(called(&scope, ""), None);
    }

    #[test]
    fn an_undeclared_prefix_looks_up_as_unbound_and_comes_back_when_closed() {
        let mut scope = Scope::default();
        scope.bind("p", Some(Cow::Borrowed("urn:a")));
        scope.bind("p", None);
        assert_eq!(called(&scope, "p"), None);
        scope.unbind(1);
        assert_eq!(called(&scope, "p").as_deref(), Some("urn:a"));
    }

    #[test]
    fn one_element_binding_one_prefix_twice_unbinds_both() {
        // `xmlns="a" xmlns:="b"` both bind the default namespace.
        let mut scope = Scope::default();
        scope.bind("", Some(Cow::Borrowed("urn:root")));
        scope.bind("", Some(Cow::Borrowed("urn:a")));
        scope.bind("", Some(Cow::Borrowed("urn:b")));
        assert_eq!(called(&scope, "").as_deref(), Some("urn:b"));
        scope.unbind(2);
        assert_eq!(called(&scope, "").as_deref(), Some("urn:root"));
    }

    #[test]
    fn unbinding_more_than_was_bound_stops_at_empty() {
        let mut scope = Scope::default();
        scope.bind("q", Some(Cow::Borrowed("urn:q")));
        scope.unbind(5);
        assert_eq!(called(&scope, "q"), None);
        scope.bind("q", Some(Cow::Borrowed("urn:again")));
        assert_eq!(called(&scope, "q").as_deref(), Some("urn:again"));
    }

    /// The number of a namespace is that of what it is called: whatever it is
    /// bound to, however its characters came about, and whether or not a binding
    /// to it is in scope when it is declared again.
    #[test]
    fn one_namespace_has_one_number_however_it_is_declared() {
        let mut scope = Scope::default();
        let number = |scope: &Scope<'_>, prefix: &str| {
            let namespace = scope.lookup(prefix).expect("it is bound");
            namespace.number()
        };
        scope.bind("a", Some(Cow::Borrowed("urn:x&y")));
        scope.bind("b", Some(Cow::Owned("urn:x&y".to_owned())));
        scope.bind("c", Some(Cow::Borrowed("urn:x")));
        assert_eq!(number(&scope, "a"), number(&scope, "b"));
        assert_ne!(number(&scope, "a"), number(&scope, "c"));
        let first = number(&scope, "a");
        scope.unbind(3);
        scope.bind("d", Some(Cow::Borrowed("urn:x&y")));
        assert_eq!(number(&scope, "d"), first);
        assert_ne!(first, Namespace::XML.number());
    }

    /// Every name that is in a namespace has the one copy that its declaration
    /// made of what it is called, where that is not as the source has it.
    #[test]
    fn a_namespace_is_copied_by_its_declaration_and_by_no_lookup() {
        let mut scope = Scope::default();
        scope.bind("p", Some(Cow::Owned("urn:x&y".to_owned())));
        let (first, second) = (scope.lookup("p"), scope.lookup("p"));
        let (first, second) = (first.expect("bound"), second.expect("bound"));
        assert!(std::ptr::eq(first.as_str(), second.as_str()));
    }
}
