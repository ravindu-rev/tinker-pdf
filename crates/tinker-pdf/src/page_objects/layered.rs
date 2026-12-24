//! The layer an edit list puts an object in: marked content round what draws the object, inside
//! whatever else that stands in, whose property list is the layer (8.11.3.2).
//!
//! What a hidden layer has in it sets the state it would set if it were shown, and draws nothing.
//! So what sets the state an object is drawn in may stand in the layer with it, and what comes
//! after both is drawn as it was either way.

use std::collections::BTreeSet;

use tinker_pdf_content::objects::{Object as Drawn, ObjectKind};
use tinker_pdf_content::{write_operation, Token};
use tinker_pdf_cos::{ObjRef, Object};

use super::rewrite::Rewrite;
use super::scope::Scope;
use super::{Edit, EditError};
use crate::resources::PageResources;
use crate::DocumentEditor;

/// How many of the layers round an object are looked through for the one it is to be put in, the
/// nearest first. One it stands in past them it is put in again, which draws nothing otherwise.
const LOOKED_THROUGH: usize = 64;

/// Refuses a list that puts an object in something that is no layer of the document.
pub(super) fn are_layers(editor: &DocumentEditor, edits: &[Edit]) -> Result<(), EditError> {
    let puts = edits.iter().filter_map(|edit| match edit {
        Edit::Layer { object, layer } => Some((object, *layer)),
        _ => None,
    });
    let layers: BTreeSet<ObjRef> = crate::sort::set(puts.clone().map(|(_, layer)| layer));
    if layers.is_empty() {
        return Ok(());
    }
    let Some(missing) = editor.first_no_layer(layers) else {
        return Ok(());
    };
    match puts.into_iter().find(|(_, layer)| *layer == missing) {
        Some((object, layer)) => Err(EditError::NoSuchLayer {
            object: object.clone(),
            layer,
        }),
        None => Ok(()),
    }
}

/// Has what draws the object at `index` be drawn in `layer` ([`Rewrite::layered`]), which the
/// resources of its stream then name; or as it is, where it stands in that already.
pub(super) fn put(
    rewrite: &mut Rewrite<'_>,
    index: usize,
    layer: ObjRef,
    editor: &DocumentEditor,
    scope: &mut Scope,
) {
    let read = rewrite.read;
    let names: &PageResources = &rewrite.stream.names;
    let object = read.objects.get(index);
    let is_in = object.is_some_and(|object| {
        let around = std::iter::successors(object.scope, |scope| {
            read.scopes.get(*scope).and_then(|scope| scope.around)
        });
        let scopes = around.filter_map(|scope| read.scopes.get(scope));
        let layers = scopes.filter(|scope| scope.tag == b"OC");
        let layers = layers.filter_map(|scope| scope.named.as_deref());
        let mut layers = layers.take(LOOKED_THROUGH);
        let intern = |bytes: &[u8]| editor.intern(bytes);
        let is_it = |named: Option<Object>| named == Some(Object::Ref(layer));
        layers.any(|name| is_it(names.entry(b"Properties", name, &intern)))
            || invoked(object).is_some_and(|name| is_it(names.layer_of(name, &intern)))
    });
    if is_in {
        return;
    }
    let name = scope.bind(editor, b"Properties", b"MC0", Object::Ref(layer));
    let mut opens = Vec::new();
    let operands = [Token::Name(b"OC".to_vec()), Token::Name(name)];
    write_operation(&mut opens, &operands, b"BDC");
    opens.pop();
    rewrite.layers.insert(index, opens);
}

/// The name `object` is drawn by, where it is an image or a form, which may have a layer of its
/// own (8.11.3.3).
fn invoked(object: &Drawn) -> Option<&[u8]> {
    match &object.kind {
        ObjectKind::Image(image) => Some(&image.name),
        ObjectKind::Form(form) => Some(&form.invoked.name),
        _ => None,
    }
}
