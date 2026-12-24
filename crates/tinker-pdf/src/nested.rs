//! The content streams a page reaches that are no page's own: its forms, the
//! groups of its soft masks, the cells of its tiling patterns, the procedures
//! of its Type 3 fonts and its annotations' appearances, at any remove.
//!
//! What is reached is what the page's resources name, drawn or not: a rewriting
//! that leaves a stream drawing what it drew may be given every one, and what is
//! named and never drawn may be drawn by what is appended later.

use std::collections::HashSet;
use std::sync::Arc;

use tinker_pdf_cos::appearance::streams_of;
use tinker_pdf_cos::{Dict, Name, ObjRef, Object, Resolve};

use crate::drawers::Way;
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

/// An object that is to be read as what its role says.
struct Met {
    role: Role,
    object: Object,
    /// The resources that name it, where some do.
    around: Option<Arc<Object>>,
}

/// A stream that a page reaches.
pub(crate) struct Reached {
    /// A way it is named to be drawn.
    pub(crate) way: Way,
    pub(crate) stream: ObjRef,
    /// The resources that name it so, which its own names stand in where it brings
    /// none: of an appearance, the page's.
    pub(crate) around: Option<Arc<Object>>,
}

/// A Type 3 font (9.6.5) that a page reaches.
#[derive(Debug)]
pub(crate) struct ShownFont {
    /// `None` where it is written into the resources that name it.
    pub(crate) object: Option<ObjRef>,
    pub(crate) dict: Dict,
}

/// Which streams the pages of a document reach, one page after another.
#[derive(Debug, Default)]
pub(crate) struct Nested {
    /// What was read, and as what.
    read: HashSet<(Role, u32)>,
    /// The streams [`Nested::reached_by`] gave.
    given: HashSet<u32>,
    /// The Type 3 fonts among it, in the order they were met.
    fonts: Vec<ShownFont>,
    /// The resources among it.
    resources: Vec<Arc<Object>>,
}

impl Nested {
    /// The streams `page` reaches that no page asked about before it did.
    pub(crate) fn reached_by(&mut self, editor: &DocumentEditor, page: ObjRef) -> Vec<ObjRef> {
        let reached = self.reached(editor, page).into_iter();
        let each = reached.map(|reached| reached.stream);
        each.filter(|stream| self.given.insert(stream.num))
            .collect()
    }

    /// The streams `page` reaches that no page asked about before it reached so.
    pub(crate) fn reached(&mut self, editor: &DocumentEditor, page: ObjRef) -> Vec<Reached> {
        let mut todo = Vec::new();
        let mut around = None;
        if let Some((holder, resources)) = self.resources_of(editor, page) {
            around = Some(editor.resolve(&resources));
            // One that is no object of its own is known by the node it is in.
            if resources.as_objref().is_some() || self.read.insert((Role::Resources, holder.num)) {
                todo.push(Met {
                    role: Role::Resources,
                    object: resources,
                    around: None,
                });
            }
        }
        if let Some(Object::Dict(page)) = editor.get(page) {
            let annotations = editor.resolve_key(&page, editor.intern(b"Annots"));
            for annotation in annotations.as_array().unwrap_or_default() {
                appearances(editor, annotation, around.as_ref(), &mut todo);
            }
        }
        self.follow(editor, todo)
    }

    /// The streams that `from` reaches by the resources it brings, and it before them,
    /// that nothing asked about before reached so.
    pub(crate) fn reached_from(&mut self, editor: &DocumentEditor, from: Reached) -> Vec<Reached> {
        let Reached {
            way,
            stream,
            around,
        } = from;
        let met = Met {
            role: Role::Content(way),
            object: Object::Ref(stream),
            around,
        };
        self.follow(editor, vec![met])
    }

    /// The streams among `todo`, and what they and the rest of it name, that were not
    /// reached so before.
    fn follow(&mut self, editor: &DocumentEditor, mut todo: Vec<Met>) -> Vec<Reached> {
        let mut found = Vec::new();
        while let Some(Met {
            role,
            object,
            around,
        }) = todo.pop()
        {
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
                let subtype = editor.resolve_key(dict, Name::SUBTYPE).as_name();
                if let Some(stream) = reference.filter(|_| subtype != Some(editor.intern(b"Image")))
                {
                    found.push(Reached {
                        way,
                        stream,
                        around: around.clone(),
                    });
                }
            }
            if role == Role::Font && is_type_3(editor, dict) {
                self.fonts.push(ShownFont {
                    object: reference,
                    dict: dict.clone(),
                });
            }
            let around = match role {
                Role::Resources => {
                    self.resources.push(Arc::clone(&object));
                    Some(Arc::clone(&object))
                }
                _ => around,
            };
            named(editor, role, reference, dict, around.as_ref(), &mut todo);
        }
        found
    }

    /// The Type 3 fonts that the pages asked about reach, one that is an object of its
    /// own once, and one after what names it; and the resources that they reach, each once.
    pub(crate) fn fonts_and_resources(self) -> (Vec<ShownFont>, Vec<Arc<Object>>) {
        (self.fonts, self.resources)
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

fn is_type_3(editor: &DocumentEditor, font: &Dict) -> bool {
    let subtype = editor.resolve_key(font, Name::SUBTYPE);
    subtype.as_name() == Some(editor.intern(b"Type3"))
}

/// Adds to `todo` what `dict`, read as `role` and in the resources `around`, names that
/// may hold content.
fn named(
    editor: &DocumentEditor,
    role: Role,
    reference: Option<ObjRef>,
    dict: &Dict,
    around: Option<&Arc<Object>>,
    todo: &mut Vec<Met>,
) {
    let met = |role: Role, object: &Object| Met {
        role,
        object: object.clone(),
        around: around.cloned(),
    };
    let mut names = |key: &[u8], role: Role| {
        if let Some(object) = dict.get(editor.intern(key)) {
            todo.push(met(role, object));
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
                todo.push(met(Role::Content(way), &Object::Ref(at)));
            }
            return;
        }
        Role::Font => {
            if is_type_3(editor, dict) {
                names(b"CharProcs", Role::Procedures);
                names(b"Resources", Role::Resources);
            }
            return;
        }
        Role::State => {
            let mask = editor.resolve_key(dict, editor.intern(b"SMask"));
            if let Some(group) = mask.as_dict().and_then(|m| m.get(editor.intern(b"G"))) {
                todo.push(met(Role::Content(Way::Masks), group));
            }
            let font = editor.resolve_key(dict, editor.intern(b"Font"));
            if let Some(font) = font.as_array().and_then(<[Object]>::first) {
                todo.push(met(Role::Font, font));
            }
            return;
        }
        Role::Content(_) => {
            names(b"Resources", Role::Resources);
            return;
        }
    };
    todo.extend(dict.iter().map(|(_, object)| met(each, object)));
}

/// Adds to `todo` every appearance `annotation`, of a page whose resources are `around`,
/// can show (12.5.5): a stream, or a dictionary of one for each state.
fn appearances(
    editor: &DocumentEditor,
    annotation: &Object,
    around: Option<&Arc<Object>>,
    todo: &mut Vec<Met>,
) {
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
            let streams = streams_of(editor, appearance).into_iter();
            todo.extend(streams.map(|(_, at)| Met {
                role: Role::Content(Way::Appearance),
                object: Object::Ref(at),
                around: around.cloned(),
            }));
        }
    }
}
