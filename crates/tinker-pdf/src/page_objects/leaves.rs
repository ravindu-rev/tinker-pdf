//! What a page draws without the forms that hold it: each object that is none, with the stream
//! that draws it, for a comparison of two pages ([`crate::VisualOptions::objects`]).

use std::cell::OnceCell;
use std::sync::Arc;

use tinker_pdf_content::objects as drawn;
use tinker_pdf_cos::{CosDocument, ObjRef};

use super::read::Source;
use super::{ObjectId, ObjectKind, PageObject, PageObjects};
use crate::resources::PageResources;

/// An object of a page that is no form.
pub(crate) struct Leaf<'o> {
    pub(crate) id: ObjectId,
    pub(crate) object: &'o PageObject,
    /// Which of [`Leaves::streams`] draws it.
    pub(crate) stream: usize,
}

/// A stream that draws something of a page: the page's own content, or a form's where that is
/// drawn.
pub(crate) struct Stream<'o> {
    /// What the names in it stand for.
    pub(crate) names: Arc<PageResources>,
    /// The transparency groups that what it draws is in, the outermost first: a group is drawn
    /// as one, in the state its form is.
    pub(crate) groups: Vec<&'o PageObject>,
    /// The form, and what is written in it; no form for the page's own content.
    form: Option<ObjRef>,
    written: OnceCell<Vec<u8>>,
}

/// What a page draws, its forms taken apart.
pub(crate) struct Leaves<'o> {
    source: &'o Source,
    /// In the order drawn.
    pub(crate) leaves: Vec<Leaf<'o>>,
    pub(crate) streams: Vec<Stream<'o>>,
}

impl PageObjects {
    /// What the page draws, its forms taken apart. `names` is what the names in its own content
    /// stand for.
    pub(crate) fn leaves(&self, names: Arc<PageResources>) -> Leaves<'_> {
        let mut leaves = Leaves {
            source: &self.source,
            leaves: Vec::new(),
            streams: Vec::new(),
        };
        let page = Stream {
            names,
            groups: Vec::new(),
            form: None,
            written: OnceCell::new(),
        };
        leaves.walk(self.objects(), &[], page);
        leaves
    }
}

impl<'o> Leaves<'o> {
    /// Adds what `stream` draws, `objects`, which is the page's own content or what the form at
    /// `path` holds.
    fn walk(&mut self, objects: &'o [PageObject], path: &[usize], stream: Stream<'o>) {
        let (own, names) = (self.streams.len(), Arc::clone(&stream.names));
        let groups = stream.groups.clone();
        self.streams.push(stream);
        for (place, object) in objects.iter().enumerate() {
            let id = ObjectId::within(path, place);
            let ObjectKind::Form {
                name,
                reference,
                children,
                ..
            } = &object.kind
            else {
                self.leaves.push(Leaf {
                    id,
                    object,
                    stream: own,
                });
                continue;
            };
            let inside = self.source.drawn_by(id.path());
            let is_group = inside.is_some_and(|stream| stream.group.is_some());
            let form = Stream {
                names: names
                    .form_resources(name)
                    .unwrap_or_else(|| Arc::clone(&names)),
                groups: groups
                    .iter()
                    .copied()
                    .chain(is_group.then_some(object))
                    .collect(),
                form: *reference,
                written: OnceCell::new(),
            };
            self.walk(children, id.path(), form);
        }
    }

    /// An inline image as it is written, from its `BI` on; nothing for what is none.
    pub(crate) fn written(&self, document: &CosDocument, leaf: &Leaf<'_>) -> &[u8] {
        let Some((place, path)) = leaf.id.path().split_last() else {
            return &[];
        };
        let drawn_by = self.source.drawn_by(path);
        let object = drawn_by.and_then(|stream| stream.objects.get(*place));
        let Some(drawn::ObjectKind::InlineImage { span, .. }) = object.map(|of| &of.kind) else {
            return &[];
        };
        let stream = self.streams.get(leaf.stream);
        let content = stream.map(|stream| match stream.form {
            None => &self.source.content.bytes,
            Some(form) => stream.written.get_or_init(|| {
                // What a form draws was read of it.
                document.stream_decoded_unrecorded(form).unwrap_or_default()
            }),
        });
        let written = content.and_then(|content| content.get(span.clone()));
        written.unwrap_or_default()
    }
}
