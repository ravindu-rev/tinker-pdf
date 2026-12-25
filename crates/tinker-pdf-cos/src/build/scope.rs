//! A layout that is written into a document as it comes, as a document of its own in it
//! (`docs/design/layout-api.md`, *A table of any length*).
//!
//! Its fonts and pictures have names, its elements keys, and what it says an order; and a
//! caller that has put others into the builder has given them the same ones. So such a
//! layout has a [`Scope`]: within it the names are its own and its numbers are told from
//! everyone else's, and what comes to the document after it reads after it.

use std::collections::{BTreeMap, BTreeSet};
use std::mem::{swap, take};

use tinker_pdf_filters::ImageOrientation;

use super::{holds, Composite, DocumentBuilder, ResourceSet, Target};
use crate::dest::DestKind;
use crate::object::ObjRef;

/// A number that a caller gives, with the scope it is of: two of one scope are as they are
/// given, and one of a later scope is after them all.
pub(super) type Scoped = (u32, u64);

/// The scope of the numbers that are given.
#[derive(Clone, Copy, Default)]
pub(super) struct Numbers {
    /// Of an element's key and a place's number.
    pub(super) keys: u32,
    /// Of where something reads.
    pub(super) order: u32,
}

/// The names and numbers of a layout in a document that has others
/// ([`DocumentBuilder::scope`]).
#[doc(hidden)]
#[derive(Default)]
pub struct Scope {
    resources: ResourceSet,
    groups: BTreeSet<Vec<u8>>,
    composite: BTreeMap<Vec<u8>, Composite>,
    separations: BTreeMap<Vec<u8>, (Vec<u8>, ObjRef)>,
    numbers: Numbers,
}

impl Scope {
    /// Forgets every name but those of its fonts, and what one of those stood for before it
    /// was given to another. The pages that there are have what they name.
    pub fn keep_fonts(&mut self) {
        let named = crate::sort::map(take(&mut self.resources.fonts));
        self.resources = ResourceSet {
            fonts: named.into_iter().collect(),
            ..ResourceSet::default()
        };
        self.groups.clear();
        self.separations.clear();
    }
}

/// An image that is in a document, for a name to stand for again
/// ([`DocumentBuilder::image_named`]).
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WrittenImage {
    at: ObjRef,
    orientation: ImageOrientation,
}

impl DocumentBuilder {
    /// A scope with nothing in it. What this builder is given out of it from here on reads
    /// after what is in it.
    #[doc(hidden)]
    pub fn scope(&mut self) -> Scope {
        let number = self.numbers.order.saturating_add(1);
        self.numbers.order = number.saturating_add(1);
        Scope {
            numbers: Numbers {
                keys: number,
                order: number,
            },
            ..Scope::default()
        }
    }

    /// Has `inside` give this builder what is of `scope`: a page that it begins has the names
    /// and the numbers of that, and they stay with it.
    #[doc(hidden)]
    pub fn within<T>(
        &mut self,
        scope: &mut Scope,
        inside: impl FnOnce(&mut DocumentBuilder) -> T,
    ) -> T {
        self.exchange(scope);
        let out = inside(self);
        self.exchange(scope);
        out
    }

    fn exchange(&mut self, scope: &mut Scope) {
        swap(&mut self.resources, &mut scope.resources);
        swap(&mut self.groups, &mut scope.groups);
        swap(&mut self.composite, &mut scope.composite);
        swap(&mut self.separations, &mut scope.separations);
        swap(&mut self.numbers, &mut scope.numbers);
    }

    /// The image that `resource` stands for, if it is one.
    #[doc(hidden)]
    #[must_use]
    pub fn image_named(&self, resource: &[u8]) -> Option<WrittenImage> {
        let mut named = self.resources.images.iter().rev();
        let (_, at) = named.find(|(name, _)| name == resource)?;
        let orientation = self.resources.turned.get(resource).copied();
        (!holds(&self.resources.forms, resource)).then(|| WrittenImage {
            at: *at,
            orientation: orientation.unwrap_or(ImageOrientation::TopLeft),
        })
    }

    /// Has `resource` stand for an image that is in this document already.
    #[doc(hidden)]
    pub fn name_image(&mut self, resource: &[u8], image: WrittenImage) {
        self.resources.images.push((resource.to_vec(), image.at));
        self.orient_image(resource, image.orientation);
    }

    /// What a link leads to that is not on a page yet, by a number of the scope it is in: the
    /// page that [`DocumentBuilder::put_place`] says, and nothing if it never does.
    #[doc(hidden)]
    #[must_use]
    pub fn place_ahead(&self, number: u64) -> Target {
        Target::Place((self.numbers.keys, number))
    }

    /// Says that the place of this number is on the page at `index`, positioned as `view`
    /// says. The first to be said of one stands.
    #[doc(hidden)]
    pub fn put_place(&mut self, number: u64, index: u32, view: DestKind) {
        let place = (self.numbers.keys, number);
        self.places.entry(place).or_insert((index, view));
        self.note_place(place);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{ImageData, StreamedBuilder};
    use crate::dest::{links, Action, Destination};
    use crate::name::Name;
    use crate::object::{Dict, Object};
    use crate::write::WriteOptions;
    use crate::written_support::authored;
    use crate::CosDocument;

    const MARK: &[u8] = b"0 0 1 1 re f";

    fn streamed(builder: DocumentBuilder) -> StreamedBuilder<Vec<u8>> {
        let options = WriteOptions::default();
        builder
            .stream_to(Vec::new(), &options)
            .expect("nothing is refused")
    }

    /// What `calls` build, written whole and to a sink.
    fn both(what: &str, calls: impl Fn(&mut DocumentBuilder)) -> [CosDocument; 2] {
        let mut builder = DocumentBuilder::new();
        calls(&mut builder);
        let whole = authored(&format!("{what}, whole"), builder.finish());
        let mut builder = streamed(DocumentBuilder::new());
        calls(&mut builder);
        let file = builder.finish().expect("a vector takes it");
        [whole, authored(&format!("{what}, streamed"), file)]
    }

    fn entry(doc: &CosDocument, dict: &Dict, path: &[&[u8]]) -> Object {
        let mut at = Object::Dict(dict.clone());
        for key in path {
            let dict = at.as_dict().cloned().unwrap_or_default();
            at = (*doc.resolve_key(&dict, doc.intern(key))).clone();
        }
        at
    }

    /// What each page's `/Resources` have under `kind`, by name.
    fn named(doc: &CosDocument, kind: &[u8]) -> Vec<Vec<(String, Object)>> {
        let pages = (0..crate::pages::count(doc)).map(|at| {
            let page = crate::pages::at(doc, at).expect("a page");
            let page = doc.get(page.reference).expect("it is there");
            let page = page.as_dict().expect("a dictionary");
            let held = entry(doc, page, &[b"Resources", kind]);
            let held = held.as_dict().cloned().unwrap_or_default();
            let mut held: Vec<(String, Object)> = held
                .iter()
                .map(|(name, held)| {
                    let name = doc.name_bytes(*name).expect("a name");
                    (String::from_utf8_lossy(&name).into_owned(), held.clone())
                })
                .collect();
            held.sort_by(|one, other| one.0.cmp(&other.0));
            held
        });
        pages.collect()
    }

    /// **Two that say one name mean two things.** A layout that has fonts and pictures under
    /// the names that its caller has given others draws with its own, and the caller after it
    /// with those that it had. What it forgets of its pictures the pages before have, and an
    /// image that is in the file already is named again and not written again.
    #[test]
    fn a_scope_has_names_of_its_own() {
        let image = |data: &'static [u8]| ImageData::Gray8 {
            width: 2,
            height: 2,
            data,
        };
        let [dark, light] = [&[0; 4], &[255; 4]];
        let docs = both("names of a scope", |builder| {
            let draw = |builder: &mut DocumentBuilder| {
                builder.add_page(50.0, 50.0, |page| {
                    page.text(b"F", 9.0, 5.0, 5.0, "drawn");
                    page.image(b"Im", 5.0, 5.0, 9.0, 9.0);
                });
            };
            builder.add_base_font(b"F", b"Helvetica");
            assert!(builder.add_image(b"Im", &image(dark)));
            draw(builder);
            let mut scope = builder.scope();
            let held = builder.within(&mut scope, |builder| {
                assert_eq!(builder.image_named(b"Im"), None);
                builder.add_base_font(b"F", b"Times-Roman");
                builder.add_base_font(b"F", b"Courier");
                assert!(builder.add_image(b"Im", &image(light)));
                assert!(builder.orient_image(b"Im", ImageOrientation::RightTop));
                draw(builder);
                builder.image_named(b"Im").expect("it was given one")
            });
            scope.keep_fonts();
            assert_eq!(scope.resources.fonts.len(), 1, "the one that it stands for");
            builder.within(&mut scope, |builder| {
                assert_eq!(builder.image_named(b"Im"), None, "it is forgotten");
                builder.name_image(b"Im", held);
                assert_eq!(builder.image_named(b"Im"), Some(held));
                draw(builder);
            });
            draw(builder);
        });
        for doc in docs {
            let fonts: Vec<Object> = named(&doc, b"Font")
                .into_iter()
                .map(|fonts| {
                    assert_eq!(fonts.len(), 1, "one name");
                    let font = doc.resolve(&fonts[0].1);
                    entry(&doc, font.as_dict().expect("a font"), &[b"BaseFont"])
                })
                .collect();
            let name = |name: &[u8]| Object::Name(doc.intern(name));
            let [sans, mono] = [name(b"Helvetica"), name(b"Courier")];
            assert_eq!(fonts, [sans.clone(), mono.clone(), mono, sans]);
            let images = named(&doc, b"XObject");
            let image = |page: usize| images[page][0].1.as_objref().expect("it is there");
            assert!(images.iter().all(|images| images.len() == 1), "one name");
            assert_ne!(image(0), image(1));
            assert_eq!((image(1), image(0)), (image(2), image(3)));
        }
    }

    /// The type and the text of each of the outermost elements of a structure's one, which is
    /// what their pages' content is told by here: the operator that each has for its own.
    fn read(doc: &CosDocument) -> Vec<String> {
        let catalog = doc.catalog().expect("a catalog");
        let kids = entry(doc, &catalog, &[b"StructTreeRoot", b"K"]);
        let kids = kids.as_array().expect("a structure").to_vec();
        let document = doc.resolve(kids.first().expect("one"));
        let kids = entry(doc, document.as_dict().expect("one"), &[b"K"]);
        let kids = kids.as_array().expect("some are in it").to_vec();
        let told = kids.iter().map(|kid| {
            let element = doc.resolve(kid);
            let element = element.as_dict().expect("an element");
            let kids = entry(doc, element, &[b"K"]);
            let pages = |kid: &Object| match kid {
                Object::Int(_) => element.get_ref(doc.intern(b"Pg")),
                kid => kid.as_dict().and_then(|kid| kid.get_ref(doc.intern(b"Pg"))),
            };
            let on = kids.as_array().unwrap_or_default().iter().map(|kid| {
                let page = pages(kid);
                let mut all = (0..crate::pages::count(doc))
                    .map(|at| crate::pages::at(doc, at).expect("a page").reference);
                let at = all.position(|at| Some(at) == page).expect("a page of it");
                at.to_string()
            });
            let on: Vec<String> = on.collect();
            let kind = match entry(doc, element, &[b"S"]) {
                Object::Name(name) => doc.name_bytes(name).expect("a name").to_vec(),
                _ => Vec::new(),
            };
            format!("{} {}", String::from_utf8_lossy(&kind), on.join(" "))
        });
        told.collect()
    }

    /// **Two that say one number mean two things**, and what comes after a layout reads after
    /// it: of elements that its caller and it give the same keys and orders each is its own,
    /// those of the caller's own before and after are one, and the caller's later ones read
    /// in the order it gives them and not before what is in between.
    #[test]
    fn a_scope_has_numbers_of_its_own() {
        let docs = both("numbers of a scope", |builder| {
            let draw = |builder: &mut DocumentBuilder, kind: &[u8], drawn: &[(u64, u64)]| {
                builder.add_page(50.0, 50.0, |page| {
                    for (key, order) in drawn {
                        page.tagged_keyed(kind, *key, *order, |page| page.raw(MARK));
                    }
                });
            };
            draw(builder, b"P", &[(1, 10), (2, 20)]);
            let mut scope = builder.scope();
            for drawn in [&[(1, 5), (2, 1)][..], &[(2, 1), (3, 9)]] {
                builder.within(&mut scope, |builder| draw(builder, b"H1", drawn));
            }
            draw(builder, b"H2", &[(7, 4), (6, 3), (2, 2)]);
        });
        for doc in docs {
            let expected = ["P 0", "P 0 3", "H1 1 2", "H1 1", "H1 2", "H2 3", "H2 3"];
            assert_eq!(read(&doc), expected);
        }
    }

    /// **A link waits for its place**: it leads to the page that the place is said to be on,
    /// before or after it is drawn, with an explicit destination, and one whose place is
    /// never said is not written. The number of a place is of its scope.
    #[test]
    fn a_link_leads_to_a_place_once_it_is_said() {
        let view = DestKind::Xyz {
            left: None,
            top: Some(30.0),
            zoom: None,
        };
        let docs = both("links to places", |builder| {
            let mut scope = builder.scope();
            let link = |builder: &mut DocumentBuilder, places: &[u64]| {
                let targets: Vec<Target> =
                    places.iter().map(|at| builder.place_ahead(*at)).collect();
                builder.add_page(50.0, 50.0, |page| {
                    page.raw(MARK);
                    for (at, target) in targets.iter().enumerate() {
                        assert!(page.link(at as f64, 0.0, 9.0, 9.0, target));
                    }
                });
            };
            builder.within(&mut scope, |builder| link(builder, &[1, 2, 3]));
            // Another's place of the same number.
            link(builder, &[2]);
            builder.within(&mut scope, |builder| {
                builder.put_place(2, 0, view);
                link(builder, &[1, 2]);
                builder.put_place(1, 2, view);
                builder.put_place(1, 0, DestKind::Fit);
                assert!(builder.dangling_destinations().is_empty());
            });
        });
        for doc in docs {
            let pages: Vec<ObjRef> = (0..3)
                .map(|at| crate::pages::at(&doc, at).expect("a page").reference)
                .collect();
            let told: Vec<Vec<Option<Action>>> = pages
                .iter()
                .map(|page| links(&doc, *page).into_iter().map(|link| link.target))
                .map(Iterator::collect)
                .collect();
            let to = |page: usize| {
                Some(Action::GoTo(Destination::Explicit {
                    page_index: u32::try_from(page).ok(),
                    page_ref: Some(pages[page]),
                    kind: view,
                }))
            };
            assert_eq!(told, [vec![to(2), to(0)], vec![], vec![to(2), to(0)]]);
            let catalog = doc.catalog().expect("a catalog");
            assert_eq!(catalog.get(doc.intern(b"Names")), None);
            assert_ne!(catalog.get(Name::PAGES), None);
        }
    }
}
