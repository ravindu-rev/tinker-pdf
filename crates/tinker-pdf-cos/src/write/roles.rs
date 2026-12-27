//! What the streams of a document are for, for a write that changes the filters
//! of some of them alone ([`WriteOptions::roles`]).
//!
//! The program of a font says nothing of being one: it is what a font
//! descriptor names. So is a thumbnail what its page names, and what JBIG2
//! images share what the parameters of their filter do. Any other image says
//! itself that it is one.

use std::collections::BTreeSet;

use super::chain::Lookup;
use super::{ObjectSet, WriteOptions, Written};
use crate::name::{Name, NameTable};
use crate::object::{Dict, Object};

/// Which streams a save compresses and undoes the filters of, by what they are
/// for ([`WriteOptions::roles`]).
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, DocumentEditor, ImageData, StreamRoles, WriteOptions,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # let grey = ImageData::Gray8 { width: 64, height: 64, data: &[128; 64 * 64] };
/// # builder.add_image(b"Im", &grey);
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.raw(&b"0 0 m 100 50 l S\n".repeat(100));
/// #     page.image(b"Im", 0.0, 0.0, 64.0, 64.0);
/// # });
/// # let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let size = |roles| {
///     let options = WriteOptions { compress: true, roles, ..WriteOptions::default() };
///     editor.save(&options).len()
/// };
/// // The pictures are compressed and what a page draws is left to be read.
/// let images = size(StreamRoles::IMAGES);
/// assert!(size(StreamRoles::ALL) < images);
/// assert!(images < size(StreamRoles::FONTS), "the document has no font to compress");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StreamRoles {
    /// The programs of fonts: what font descriptors name (9.9, Table 126).
    pub fonts: bool,
    /// Images: image XObjects, the masks of others among them (8.9.5), the
    /// thumbnails of pages (12.3.4), and the segments that JBIG2 images share
    /// (7.4.7).
    pub images: bool,
    /// Every other stream: content, embedded files, functions, character maps,
    /// colour profiles, metadata, and the containers a save makes of its own.
    pub others: bool,
}

impl StreamRoles {
    /// Every stream.
    pub const ALL: StreamRoles = StreamRoles {
        fonts: true,
        images: true,
        others: true,
    };

    /// The programs of fonts alone.
    pub const FONTS: StreamRoles = StreamRoles {
        images: false,
        others: false,
        ..StreamRoles::ALL
    };

    /// Images alone.
    pub const IMAGES: StreamRoles = StreamRoles {
        fonts: false,
        others: false,
        ..StreamRoles::ALL
    };
}

impl Default for StreamRoles {
    /// [`StreamRoles::ALL`].
    fn default() -> Self {
        StreamRoles::ALL
    }
}

/// Which streams a write changes the filters of, where that is not all of them:
/// the roles it was asked to, and what the document names in them.
#[derive(Debug)]
pub(crate) struct Roles {
    asked: StreamRoles,
    /// The streams font descriptors name.
    fonts: BTreeSet<u32>,
    /// Those that pages and filters name as images.
    images: BTreeSet<u32>,
}

impl Roles {
    /// Of a write by `options` whose document is yet to be read
    /// ([`Roles::read`]). `None` for one that changes the filters of no
    /// stream, or is asked to of them all.
    pub(crate) fn unread(options: &WriteOptions) -> Option<Roles> {
        let changes_any = options.compress || options.undo_filters;
        (changes_any && options.roles != StreamRoles::ALL).then(|| Roles {
            asked: options.roles,
            fonts: BTreeSet::new(),
            images: BTreeSet::new(),
        })
    }

    /// Of a write by `options` of a document that is `objects` ([`Roles::unread`]).
    pub(crate) fn of(
        options: &WriteOptions,
        objects: &ObjectSet,
        names: &NameTable,
    ) -> Option<Roles> {
        let mut roles = Roles::unread(options)?;
        roles.read_set(objects, names);
        Some(roles)
    }

    /// [`Roles::read`] over every object of `objects`.
    pub(crate) fn read_set(&mut self, objects: &ObjectSet, names: &NameTable) {
        for (_, entry) in objects.iter() {
            match entry {
                Written::Object(object) => self.read(object, names),
                Written::Stream(stream) => self.read_dict(&stream.dict, names),
            }
        }
    }

    /// Notes the streams that `object` names for what they are.
    pub(crate) fn read(&mut self, object: &Object, names: &NameTable) {
        match object {
            Object::Dict(dict) => self.read_dict(dict, names),
            Object::Stream(stream) => self.read_dict(&stream.dict, names),
            Object::Array(items) => self.read_all(items.iter().collect(), names),
            _ => {}
        }
    }

    fn read_dict(&mut self, dict: &Dict, names: &NameTable) {
        let mut within = Vec::new();
        self.note(dict, names, &mut within);
        self.read_all(within, names);
    }

    fn read_all(&mut self, mut within: Vec<&Object>, names: &NameTable) {
        while let Some(object) = within.pop() {
            match object {
                Object::Dict(dict) => self.note(dict, names, &mut within),
                Object::Array(items) => within.extend(items),
                _ => {}
            }
        }
    }

    /// Notes what the entries of `dict` name, and puts the ones that name
    /// nothing in `within`, to be read in their turn.
    fn note<'o>(&mut self, dict: &'o Dict, names: &NameTable, within: &mut Vec<&'o Object>) {
        let images = [names.lookup(b"Thumb"), names.lookup(b"JBIG2Globals")];
        for (key, value) in dict.iter() {
            match value {
                Object::Ref(named) => match *key {
                    Name::FONT_FILE | Name::FONT_FILE2 | Name::FONT_FILE3 => {
                        self.fonts.insert(named.num);
                    }
                    key if images.contains(&Some(key)) => {
                        self.images.insert(named.num);
                    }
                    _ => {}
                },
                Object::Dict(_) | Object::Array(_) => within.push(value),
                _ => {}
            }
        }
    }

    /// Whether the write changes the filters of stream `num`, whose dictionary
    /// is `dict`.
    pub(super) fn take(
        &self,
        num: u32,
        dict: &Dict,
        names: &NameTable,
        lookup: &dyn Lookup,
    ) -> bool {
        let is_image = || {
            let kind = dict.get(Name::SUBTYPE);
            let kind = kind.and_then(|kind| lookup.look(kind).as_name());
            kind.is_some() && kind == names.lookup(b"Image")
        };
        if self.fonts.contains(&num) {
            self.asked.fonts
        } else if self.images.contains(&num) || is_image() {
            self.asked.images
        } else {
            self.asked.others
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::write::StreamData;

    /// Every stream of a document is of one role, however deep in an object it
    /// is named for it and whatever it says of itself; and a write that changes
    /// no filter, or every stream's, asks after none.
    #[test]
    fn a_stream_is_for_what_names_it() {
        let names = NameTable::new();
        let object = |text: &str| {
            let mut sink = crate::warn::WarningSink::new();
            let parsed = crate::parse::parse_object_at(text.as_bytes(), 0, &names, &mut sink);
            assert!(sink.take().is_empty(), "{text}");
            parsed.object
        };
        let mut objects = ObjectSet::new();
        for (num, text) in [
            (1, "<</Type/FontDescriptor/FontFile 10 0 R>>"),
            (
                2,
                "[<</FontDescriptor<</FontFile2 11 0 R>>>>[<</FontFile3 12 0 R>>]]",
            ),
            (3, "<</Type/Page/Thumb 13 0 R/Contents 14 0 R>>"),
            (4, "/Image"),
        ] {
            objects.insert(num, object(text));
        }
        let shared =
            "<</Filter[/JBIG2Decode]/DecodeParms[<</JBIG2Globals 15 0 R>>]/Subtype/Image>>";
        for (num, text) in [
            (10, "<</Length1 3>>"),
            (11, "<<>>"),
            (12, "<</Subtype/Type1C>>"),
            (13, "<</Width 1>>"),
            (14, "<<>>"),
            (15, "<<>>"),
            (16, shared),
            (17, "<</Type/XObject/Subtype 4 0 R>>"),
            (
                18,
                "<</Type/XObject/Subtype/Form/Resources<</Font 1 0 R>>>>",
            ),
        ] {
            let dict = object(text).as_dict().expect("a dictionary").clone();
            let data = Vec::new();
            objects.insert_stream(num, StreamData { dict, data });
        }

        let taken = |roles: StreamRoles| -> Vec<u32> {
            let options = WriteOptions {
                compress: true,
                roles,
                ..WriteOptions::default()
            };
            let roles = Roles::of(&options, &objects, &names).expect("not every role");
            let streams = objects.iter().filter_map(|(num, entry)| match entry {
                Written::Stream(stream) => Some((*num, &stream.dict)),
                Written::Object(_) => None,
            });
            streams
                .filter(|(num, dict)| roles.take(*num, dict, &names, &objects))
                .map(|(num, _)| num)
                .collect()
        };
        assert_eq!(taken(StreamRoles::FONTS), [10, 11, 12]);
        assert_eq!(taken(StreamRoles::IMAGES), [13, 15, 16, 17]);
        let others = StreamRoles {
            fonts: false,
            images: false,
            others: true,
        };
        assert_eq!(taken(others), [14, 18]);
        let none = StreamRoles {
            others: false,
            ..others
        };
        assert_eq!(taken(none), []);

        let every = WriteOptions {
            compress: true,
            ..WriteOptions::default()
        };
        assert!(Roles::unread(&every).is_none());
        let unchanged = WriteOptions {
            roles: StreamRoles::FONTS,
            ..WriteOptions::default()
        };
        assert!(Roles::unread(&unchanged).is_none());
    }
}
