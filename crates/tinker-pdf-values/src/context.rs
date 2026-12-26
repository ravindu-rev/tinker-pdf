//! What a value is taken apart and put together in the presence of.

use std::any::Any;
use std::cell::OnceCell;
use std::sync::Arc;

use tinker_pdf::{
    CosDocument, Document, DocumentBuilder, DocumentEditor, GraftMap, Name, NameTable, Page,
};

/// A live object with a table of names (7.3.5): a [`Name`] of what it is asked
/// for is a number of that table's.
pub trait Names {
    /// The table.
    fn table(&self) -> Arc<NameTable>;
}

macro_rules! names {
    ($($type:ty: |$own:ident| $table:expr;)+) => {$(
        impl Names for $type {
            fn table(&self) -> Arc<NameTable> {
                let $own = self;
                $table
            }
        }
    )+};
}

names! {
    CosDocument: |own| own.name_table();
    Document: |own| own.cos().name_table();
    DocumentBuilder: |own| own.name_table();
    DocumentEditor: |own| own.name_table();
    // What it copies from.
    GraftMap: |own| own.source().name_table();
    Page: |own| own.name_table();
}

impl<T: Names + ?Sized> Names for Arc<T> {
    fn table(&self) -> Arc<NameTable> {
        (**self).table()
    }
}

impl<T: Names + ?Sized> Names for &T {
    fn table(&self) -> Arc<NameTable> {
        (**self).table()
    }
}

impl<T: Names + ?Sized> Names for &mut T {
    fn table(&self) -> Arc<NameTable> {
        (**self).table()
    }
}

/// What the values of one call need beside themselves: the table their names
/// are numbers of, and room for what a struct of borrowed parts lends from.
#[derive(Default)]
pub struct Cx {
    names: OnceCell<Arc<NameTable>>,
    kept: OnceCell<Box<Kept>>,
}

/// One thing kept, and the next.
struct Kept {
    own: Box<dyn Any>,
    next: OnceCell<Box<Kept>>,
}

impl Cx {
    /// For the values of one call: their names are numbers of a table of its
    /// own, where [`Cx::names_of`] gives it no other.
    #[must_use]
    pub fn new() -> Cx {
        Cx::default()
    }

    /// Takes the table of `own`, before anything is read or made.
    pub fn names_of(&self, own: &impl Names) {
        // One set already is the one the values so far are written with.
        let _ = self.names.set(own.table());
    }

    /// Another over the same names, which keeps nothing yet.
    #[must_use]
    pub fn again(&self) -> Cx {
        let names = OnceCell::new();
        let _ = names.set(Arc::clone(self.table()));
        Cx {
            names,
            kept: OnceCell::new(),
        }
    }

    fn table(&self) -> &Arc<NameTable> {
        self.names.get_or_init(|| Arc::new(NameTable::new()))
    }

    /// The bytes of a name, empty for one that is no number of the table's.
    #[must_use]
    pub fn spelled(&self, name: Name) -> Vec<u8> {
        let known = self.table().bytes(name);
        known.map_or_else(Vec::new, |bytes| bytes.to_vec())
    }

    /// The name those bytes are.
    #[must_use]
    pub fn named(&self, bytes: &[u8]) -> Name {
        self.table().intern(bytes)
    }

    /// Keeps `own` as long as this lasts, and lends it.
    pub fn keep<T: Any>(&self, own: T) -> &T {
        let mut slot = &self.kept;
        let mut own: Option<Box<dyn Any>> = Some(Box::new(own));
        loop {
            let kept = slot.get_or_init(|| {
                Box::new(Kept {
                    own: own.take().unwrap_or_else(|| Box::new(())),
                    next: OnceCell::new(),
                })
            });
            if own.is_none() {
                match kept.own.downcast_ref() {
                    Some(own) => return own,
                    // What was just put there is a `T`.
                    None => unreachable!("a slot holds what was put into it"),
                }
            }
            slot = &kept.next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Make, Node, Take};

    #[test]
    fn a_name_is_the_bytes_of_its_own_table() {
        let cx = Cx::new();
        let node = Node::Bytes(b"Ours".to_vec());
        let name = Name::make(&node, &cx).expect("bytes are a name");
        let bytes = |cx: &Cx| match name.take(cx) {
            Node::Bytes(bytes) => bytes,
            other => panic!("{} is no name", other.what()),
        };
        assert_eq!(bytes(&cx), b"Ours");
        assert_eq!(bytes(&cx.again()), b"Ours");
        // It means nothing to another table.
        assert_eq!(bytes(&Cx::new()), b"");

        let editor = DocumentBuilder::new();
        let cx = Cx::new();
        cx.names_of(&editor);
        let name = Name::make(&node, &cx).expect("bytes are a name");
        assert_eq!(editor.name_table().lookup(b"Ours"), Some(name));
        assert!(Name::make(&Node::Text("Ours".to_owned()), &cx).is_err());
    }

    #[test]
    fn what_is_kept_is_lent_as_long_as_the_context_lasts() {
        let cx = Cx::new();
        let first = cx.keep(vec![1_u8, 2]);
        let second = cx.keep(String::from("two"));
        assert_eq!(first, &[1, 2]);
        assert_eq!(second, "two");
    }
}
