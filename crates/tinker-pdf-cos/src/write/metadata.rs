//! The metadata of a document, for a write that is to leave it as it is
//! ([`WriteOptions::verbatim_metadata`]): the streams that hold it (14.3.2),
//! and the text of the dictionaries that do.

use std::collections::BTreeMap;

use super::ready::is_metadata;
use super::{ObjectSet, WriteOptions};
use crate::name::{Name, NameTable};
use crate::object::{Dict, Object};

/// A dictionary, a stream's or an object of its own, as the file it came from
/// spells it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Stated {
    /// What the text says.
    pub(crate) object: Object,
    /// It, from the first of its tokens to the last.
    pub(crate) text: Vec<u8>,
}

/// The dictionaries of a file that are written as they were spelled, wherever
/// they still say the same, by the numbers the file has them under.
pub(crate) type StatedObjects = BTreeMap<u32, Stated>;

/// What a write leaves as it is of the document's metadata.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Metadata<'a> {
    /// The stream the catalog names, which is one whatever it says of itself.
    stream: Option<u32>,
    pub(crate) stated: &'a StatedObjects,
}

impl<'a> Metadata<'a> {
    /// Of a write by `options` of `objects`, whose catalog is `catalog`. `None`
    /// for one that is not asked to leave it.
    pub(crate) fn of(
        options: &WriteOptions,
        objects: &'a ObjectSet,
        catalog: Option<&Dict>,
        names: &NameTable,
    ) -> Option<Metadata<'a>> {
        options.verbatim_metadata.then(|| Metadata {
            stream: catalog
                .and_then(|catalog| catalog.get_ref(names.lookup(b"Metadata")?))
                .map(|stream| stream.num),
            stated: &objects.stated,
        })
    }

    /// The dictionaries that keep their text, by the numbers `mapping` gives
    /// the objects.
    pub(crate) fn renumbered(&self, mapping: &BTreeMap<u32, u32>) -> StatedObjects {
        let to = |(num, stated): (&u32, &Stated)| Some((*mapping.get(num)?, stated.clone()));
        self.stated.iter().filter_map(to).collect()
    }

    /// Whether stream `num`, whose dictionary is `dict`, is of it.
    pub(crate) fn takes(&self, num: u32, dict: &Dict, names: &NameTable) -> bool {
        self.stream == Some(num) || is_metadata(dict, names)
    }
}

/// The numbers of the objects of `objects` that hold metadata in a dictionary
/// of theirs: the information dictionary `trailer` names (14.3.3), and the
/// streams that are metadata.
pub(crate) fn holders(
    objects: &ObjectSet,
    trailer: &Dict,
    metadata: &Metadata<'_>,
    names: &NameTable,
) -> Vec<u32> {
    let info = trailer.get_ref(Name::INFO).map(|info| info.num);
    let of_it = |(num, entry): (&u32, &super::Written)| {
        let is_one = match entry {
            super::Written::Object(_) => Some(*num) == info,
            super::Written::Stream(stream) => metadata.takes(*num, &stream.dict, names),
        };
        is_one.then_some(*num)
    };
    objects.iter().filter_map(of_it).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::ObjRef;
    use crate::write::{rewrite, StreamData};
    use crate::CosDocument;

    /// A document of `objects`, numbered from one, each as it is spelled here.
    fn document(objects: &[&str]) -> CosDocument {
        let mut out = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
        for (num, object) in (1..).zip(objects) {
            table += &format!("{:010} 00000 n \n", out.len());
            out.extend(format!("{num} 0 obj{object}\nendobj\n").into_bytes());
        }
        let at = out.len();
        let size = objects.len() + 1;
        table += &format!("trailer\n<</Size {size}/Root 1 0 R>>\nstartxref\n{at}\n%%EOF\n");
        out.extend(table.into_bytes());
        CosDocument::open(out).expect("it opens")
    }

    /// The text of a dictionary is all of it and nothing beside, wherever the
    /// file has it, and there is none to repeat where it takes a repair to
    /// read or the object is no dictionary.
    #[test]
    fn a_dictionary_has_the_text_it_came_with() {
        for (given, wanted) in [
            (" << /A 1 >> ", Some("<< /A 1 >>")),
            ("<</A(x)%c\n>>", Some("<</A(x)%c\n>>")),
            ("%before\r<<>>%after", Some("<<>>")),
            (
                "\n<< /A 1 /Length 2 >>\nstream\nab\nendstream",
                Some("<< /A 1 /Length 2 >>"),
            ),
            ("\n<</A 1", None),
            ("\n<</A 1/B>>", None),
            (" [<</A 1>>]", None),
            (" (text)", None),
        ] {
            let doc = document(&["<</Type/Catalog>>", given, " null"]);
            let stated = doc.stated(2);
            let text = stated.as_ref().map(|stated| stated.text.clone());
            let text = text.map(|text| String::from_utf8(text).expect("ASCII"));
            assert_eq!(text.as_deref(), wanted, "{given}");
            if let Some(stated) = stated {
                let object = doc.get(ObjRef::new(2, 0)).expect("it");
                assert_eq!(stated.object.as_dict(), object.as_dict(), "{given}");
            }
            assert_eq!(doc.stated(3), None);
            assert_eq!(doc.stated(4), None);
        }
    }

    /// In a container too, which holds the text of what is left as it is among
    /// the objects it spells itself.
    #[test]
    fn a_container_holds_a_dictionary_as_it_came() {
        let doc = document(&["<</Type/Catalog>>", " << /A 1.0 /B ( ) >>", " <</A 1.0>>"]);
        let names = doc.names_table();
        let mut objects = ObjectSet::new();
        for num in 1..=3 {
            let object = doc.get(ObjRef::new(num, 0)).expect("it");
            objects.insert(num, Object::clone(&object));
        }
        for num in [2, 3] {
            objects.state(num, doc.stated(num).expect("its text"));
        }
        // That of an object which says otherwise by now is not its text.
        objects.insert(3, Object::Dict(Dict::new()));
        let options = WriteOptions {
            object_streams: true,
            verbatim_metadata: true,
            ..WriteOptions::default()
        };
        let packed = |options: &WriteOptions| {
            let written = rewrite(&objects, doc.trailer(), options, names);
            CosDocument::open(written).expect("it opens")
        };
        let written = packed(&options);
        let container = written.stream_decoded(ObjRef::new(4, 0)).expect("one");
        let container = String::from_utf8(container).expect("ASCII");
        assert!(
            container.ends_with("<< /A 1.0 /B ( ) >> <<>> "),
            "{container}"
        );
        let text = |doc: &CosDocument| doc.stated(2).map(|stated| stated.text);
        assert_eq!(text(&written), text(&doc));

        let as_the_rest = packed(&WriteOptions {
            verbatim_metadata: false,
            ..options
        });
        let spelled = text(&as_the_rest).expect("its text");
        assert_eq!(String::from_utf8_lossy(&spelled), "<</A 1/B ( )>>");
    }

    /// What is metadata is so by its type, or by the catalog's having it so.
    #[test]
    fn metadata_is_what_says_so_or_is_named_so() {
        let names = NameTable::new();
        let kind = names.intern(b"Metadata");
        let one = |entries: &[(Name, Object)]| -> Dict { entries.iter().cloned().collect() };
        let bare = one(&[]);
        let typed = one(&[(Name::TYPE, Object::Name(kind))]);
        let mut objects = ObjectSet::new();
        for (num, dict) in [(2, &bare), (3, &bare), (4, &typed)] {
            let dict = dict.clone();
            objects.insert_stream(
                num,
                StreamData {
                    dict,
                    data: Vec::new(),
                },
            );
        }
        objects.insert(5, Object::Dict(bare.clone()));
        objects.insert(6, Object::Dict(typed));
        let catalog = one(&[(kind, Object::Ref(ObjRef::new(2, 0)))]);
        let trailer = one(&[(Name::INFO, Object::Ref(ObjRef::new(5, 0)))]);
        let options = |verbatim_metadata| WriteOptions {
            verbatim_metadata,
            ..WriteOptions::default()
        };
        let metadata = Metadata::of(&options(true), &objects, Some(&catalog), &names);
        let metadata = metadata.expect("it is to be left");
        assert_eq!(holders(&objects, &trailer, &metadata, &names), [2, 4, 5]);
        assert!(Metadata::of(&options(false), &objects, Some(&catalog), &names).is_none());
    }
}
