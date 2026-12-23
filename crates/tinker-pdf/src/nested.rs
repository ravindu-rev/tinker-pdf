//! The content streams a page reaches that are no page's own: its forms, the
//! groups of its soft masks, the cells of its tiling patterns, the procedures
//! of its Type 3 fonts and its annotations' appearances, at any remove.
//!
//! What is reached is what the page's resources name, drawn or not: a rewriting
//! that leaves a stream drawing what it drew may be given every one, and what is
//! named and never drawn may be drawn by what is appended later.

use std::collections::HashSet;

use tinker_pdf_cos::{Dict, Name, ObjRef, Object, Resolve};

use crate::drawers::Way;
use crate::redact::appearance_streams;
use crate::DocumentEditor;

/// How far up the page tree an inherited entry is looked for (7.7.3.4): the
/// bound the page tree is read by.
const MAX_ANCESTORS: usize = tinker_pdf_cos::limits::MAX_NEST_DEPTH as usize;

/// What an object is read as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Role {
    /// A resource dictionary (7.8.3).
    Resources,
    /// One category of one, each of whose entries is read as another role.
    XObjects,
    Patterns,
    Fonts,
    States,
    Procedures,
    /// What an entry of a category is.
    XObject,
    Pattern,
    Font,
    State,
    /// A content stream itself, drawn so.
    Content(Way),
}

/// Which streams the pages of a document reach, one page after another.
#[derive(Debug, Default)]
pub(crate) struct Nested {
    /// What was read, and as what.
    read: HashSet<(Role, u32)>,
    /// The streams [`Nested::reached_by`] gave.
    given: HashSet<u32>,
}

impl Nested {
    /// The streams `page` reaches that no page asked about before it did.
    pub(crate) fn reached_by(&mut self, editor: &DocumentEditor, page: ObjRef) -> Vec<ObjRef> {
        let reached = self.reached(editor, page).into_iter();
        let each = reached.map(|(_, stream)| stream);
        each.filter(|stream| self.given.insert(stream.num))
            .collect()
    }

    /// The streams `page` reaches, each with a way it is named to be drawn, that
    /// no page asked about before it reached so.
    pub(crate) fn reached(&mut self, editor: &DocumentEditor, page: ObjRef) -> Vec<(Way, ObjRef)> {
        let mut found = Vec::new();
        let mut todo = Vec::new();
        if let Some((holder, resources)) = self.resources_of(editor, page) {
            // One that is no object of its own is known by the node it is in.
            if resources.as_objref().is_some() || self.read.insert((Role::Resources, holder.num)) {
                todo.push((Role::Resources, resources));
            }
        }
        if let Some(Object::Dict(page)) = editor.get(page) {
            let annotations = editor.resolve_key(&page, editor.intern(b"Annots"));
            for annotation in annotations.as_array().unwrap_or_default() {
                appearances(editor, annotation, &mut todo);
            }
        }
        while let Some((role, object)) = todo.pop() {
            let reference = object.as_objref();
            if reference.is_some_and(|at| !self.read.insert((role, at.num))) {
                continue;
            }
            let object = editor.resolve(&object);
            let Some(dict) = object.as_dict() else {
                continue;
            };
            if let Role::Content(way) = role {
                // An image is no content, whatever names it as if it were.
                let subtype = dict.get_name(editor.intern(b"Subtype"));
                if let Some(at) = reference.filter(|_| subtype != Some(editor.intern(b"Image"))) {
                    found.push((way, at));
                }
            }
            named(editor, role, reference, dict, &mut todo);
        }
        found
    }

    /// The `/Resources` of `page` as they are stated, and the node of the page
    /// tree that states them.
    pub(crate) fn resources_of(
        &self,
        editor: &DocumentEditor,
        page: ObjRef,
    ) -> Option<(ObjRef, Object)> {
        let parent = editor.intern(b"Parent");
        let mut at = page;
        for _ in 0..MAX_ANCESTORS {
            let node = editor.get(at)?;
            let node = node.as_dict()?;
            if let Some(resources) = node.get(Name::RESOURCES) {
                return Some((at, resources.clone()));
            }
            at = node.get(parent)?.as_objref()?;
        }
        None
    }
}

/// Adds to `todo` what `dict`, read as `role`, names that may hold content.
fn named(
    editor: &DocumentEditor,
    role: Role,
    reference: Option<ObjRef>,
    dict: &Dict,
    todo: &mut Vec<(Role, Object)>,
) {
    let mut names = |key: &[u8], role: Role| {
        if let Some(object) = dict.get(editor.intern(key)) {
            todo.push((role, object.clone()));
        }
    };
    let is = |key: &[u8], value: &[u8]| {
        let stated = editor.resolve_key(dict, editor.intern(key));
        stated.as_name() == Some(editor.intern(value))
    };
    let each = match role {
        Role::Resources => {
            names(b"XObject", Role::XObjects);
            names(b"Pattern", Role::Patterns);
            names(b"Font", Role::Fonts);
            names(b"ExtGState", Role::States);
            return;
        }
        Role::XObjects => Role::XObject,
        Role::Patterns => Role::Pattern,
        Role::Fonts => Role::Font,
        Role::States => Role::State,
        Role::Procedures => Role::Content(Way::Glyph),
        Role::XObject | Role::Pattern => {
            let (is_content, way) = match role {
                Role::XObject => (is(b"Subtype", b"Form"), Way::Invoked),
                _ => {
                    // A shading pattern may set a graphics state of its own.
                    names(b"ExtGState", Role::State);
                    let kind = editor.resolve_key(dict, editor.intern(b"PatternType"));
                    (kind.as_int() == Some(1), Way::Cell)
                }
            };
            if let (true, Some(at)) = (is_content, reference) {
                todo.push((Role::Content(way), Object::Ref(at)));
            }
            return;
        }
        Role::Font => {
            if is(b"Subtype", b"Type3") {
                names(b"CharProcs", Role::Procedures);
                names(b"Resources", Role::Resources);
            }
            return;
        }
        Role::State => {
            let mask = editor.resolve_key(dict, editor.intern(b"SMask"));
            if let Some(group) = mask.as_dict().and_then(|m| m.get(editor.intern(b"G"))) {
                todo.push((Role::Content(Way::Masks), group.clone()));
            }
            let font = editor.resolve_key(dict, editor.intern(b"Font"));
            if let Some(font) = font.as_array().and_then(<[Object]>::first) {
                todo.push((Role::Font, font.clone()));
            }
            return;
        }
        Role::Content(_) => {
            names(b"Resources", Role::Resources);
            return;
        }
    };
    todo.extend(dict.iter().map(|(_, object)| (each, object.clone())));
}

/// Adds to `todo` every appearance `annotation` can show (12.5.5): a stream, or
/// a dictionary of one for each state.
fn appearances(editor: &DocumentEditor, annotation: &Object, todo: &mut Vec<(Role, Object)>) {
    let annotation = editor.resolve(annotation);
    let Some(annotation) = annotation.as_dict() else {
        return;
    };
    let shown = editor.resolve_key(annotation, editor.intern(b"AP"));
    let Some(shown) = shown.as_dict() else {
        return;
    };
    for key in [b"N", b"R", b"D"] {
        if let Some(appearance) = shown.get(editor.intern(key)) {
            let streams = appearance_streams(editor, appearance).into_iter();
            let role = Role::Content(Way::Appearance);
            todo.extend(streams.map(|(_, at)| (role, Object::Ref(at))));
        }
    }
}
