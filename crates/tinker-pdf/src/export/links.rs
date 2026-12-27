//! The links of a document's pages: where each goes, and what of a page it is round
//! (`docs/design/markdown-export.md`, "Links").
//!
//! A link annotation is live over areas of its page (12.5.6.5), and a character is
//! the link's where the middle of it lies in one of them. One that a `Link` element
//! of the structure tree holds beside a text, by an `/OBJR` (14.7.4.3), is that
//! element's: what the element claims is the link's and nothing else is.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};

use tinker_pdf_content::Quad;
use tinker_pdf_cos::dest::{areas_stated, each_link, link_areas};
use tinker_pdf_cos::{decode_text_string, Action, Destination, Dict, ObjRef, Object, Resolver};

use super::{ExportWarning, LinkTarget};
use crate::annotations::MAX_ANNOTS;
use crate::links::holds;
use crate::resources::Operation;
use crate::structure::{StructElement, StructKid};
use crate::{annots, Page};

/// The most quadrilaterals that are read for the links of a page, those that no reader
/// can use among them.
const MAX_AREAS: usize = 1 << 16;

/// How many times it is asked, for all that a page draws, whether an area holds it.
/// Links lie beside one another, so a character asks a few times; only a page whose
/// links are heaped on one another comes near it.
const MAX_ASKED: usize = 1 << 26;

/// The most bytes that are copied of where links go, as a document states them, past the
/// first [`FREE`] of each copy. A file states a place once, for all the links that go
/// there and for all the parts of a text that each of those is round, and a copy for each
/// would turn a file of kilobytes into gigabytes.
const MAX_COPIED: usize = 64 << 20;

/// What a copy of where a link goes has for nothing: more than most have, so that no
/// document is out of room for the number of its links.
const FREE: usize = 256;

/// A link of a page that was read.
#[derive(Clone, Copy, Debug)]
struct Link {
    page: u32,
    /// Its place among what [`Page::links`] lists.
    index: usize,
    /// The annotation it is, where an element holds that beside a text.
    of_element: Option<ObjRef>,
    /// Where it goes, in [`Links::places`]; `None` where that is nowhere an export
    /// can say.
    target: Option<u32>,
    /// Whether it is round anything the export has.
    held: bool,
}

/// A place that links go to.
struct Place {
    target: LinkTarget,
    /// How many bytes the document states it in.
    bytes: usize,
    /// The page of the first link that goes there.
    page: u32,
}

/// The links of the pages read.
#[derive(Default)]
pub(crate) struct Links {
    /// Where they go, each place once, and the number each is known by.
    places: Vec<Place>,
    numbers: BTreeMap<LinkTarget, u32>,
    links: Vec<Link>,
    /// The annotations that elements hold beside a text.
    claimed: BTreeSet<ObjRef>,
    /// Where each annotation goes that was read, by its reference.
    read: BTreeMap<ObjRef, Option<u32>>,
    /// The entry each named destination of the document has, once a link names one.
    named: Option<BTreeMap<Vec<u8>, Object>>,
    /// What the links of the page turned to are live over, but for those an element
    /// has.
    here: Here,
    /// How many bytes of [`MAX_COPIED`] were asked for.
    copied: Cell<usize>,
    /// The pages not all of whose links were read, or mark what they are round.
    past: RefCell<BTreeSet<u32>>,
}

/// The areas that links of a page are live over, in the order of their feet.
#[derive(Default)]
struct Here {
    page: u32,
    areas: Vec<Area>,
    asked: usize,
}

/// An area that a link is live over.
#[derive(Clone, Copy, Debug)]
struct Area {
    /// The link, in [`Links::links`].
    link: usize,
    corners: [(f64, f64); 4],
    /// Its left, its foot, its right and its top.
    bounds: (f64, f64, f64, f64),
    /// The highest top of it and of all before it.
    reach: f64,
}

impl Links {
    /// The links of a document whose structure tree holds the annotations `claimed`
    /// beside text.
    pub(super) fn of(claimed: BTreeSet<ObjRef>) -> Links {
        Links {
            claimed,
            ..Links::default()
        }
    }

    /// Reads the links of `page`, but for those no one can follow there: hidden,
    /// or of a layer that is (12.5.3, 8.11.3.3).
    pub(super) fn turn(&mut self, page: &Page) {
        let number = page.index();
        let doc = &page.doc;
        self.here = Here {
            page: number,
            ..Here::default()
        };
        let mut with: Option<(Resolver, Operation)> = None;
        let mut count = 0usize;
        let mut left = MAX_AREAS;
        each_link(doc, page.inner.reference, &mut |own, annotation, rect| {
            let index = count;
            count += 1;
            if index >= MAX_ANNOTS {
                self.past.get_mut().insert(number);
                return;
            }
            let (resolver, op) =
                with.get_or_insert_with(|| (Resolver::new(doc), Operation::new(None)));
            if !annots::is_live(doc, annotation, op) {
                return;
            }
            let known = own.and_then(|own| self.read.get(&own).copied());
            let Some(target) = known.or_else(|| self.follow(resolver, annotation)) else {
                return;
            };
            self.read.extend(own.map(|own| (own, target)));
            let of_element = own.filter(|own| self.claimed.contains(own));
            let mut areas = Vec::new();
            if of_element.is_none() {
                // Links share them, and an annotation is on a page many times over, so
                // they are counted before there is a copy of them.
                let stated = areas_stated(doc.as_ref(), annotation);
                let Some(rest) = left.checked_sub(stated) else {
                    self.past.get_mut().insert(number);
                    return;
                };
                left = rest;
                areas = link_areas(doc.as_ref(), annotation, rect, MAX_AREAS);
            }
            let link = self.links.len();
            self.links.push(Link {
                page: number,
                index,
                of_element,
                target,
                held: false,
            });
            for corners in areas {
                let bounds = bounds_of(corners);
                self.here.areas.push(Area {
                    link,
                    corners,
                    bounds,
                    reach: bounds.3,
                });
            }
        });
        crate::sort::by(&mut self.here.areas, |a, b| {
            a.bounds.1.total_cmp(&b.bounds.1)
        });
        let mut reach = f64::NEG_INFINITY;
        for area in &mut self.here.areas {
            reach = reach.max(area.reach);
            area.reach = reach;
        }
    }

    /// Where the link `annotation` of the page turned to goes: the number of that, or
    /// nothing where it is nowhere an export can say. `None` where the link is not read,
    /// [`MAX_COPIED`] being spent.
    fn follow(&mut self, resolver: &Resolver, annotation: &Dict) -> Option<Option<u32>> {
        let page = self.here.page;
        if self.copied.get() > MAX_COPIED {
            self.past.get_mut().insert(page);
            return None;
        }
        let Some(mut action) = resolver.link_target(annotation) else {
            return Some(None);
        };
        if let Action::GoToR { file, .. } = &mut action {
            *file = resolver.file_in_unicode(annotation).or(file.take());
        }
        let bytes = length(&action);
        if !self.copies(bytes, page) {
            return None;
        }
        let target = self.target(resolver, &action);
        Some(target.map(|target| self.number(target, bytes)))
    }

    /// Whether there is room for a copy of the `bytes` that state where a link goes, for
    /// `page`, which is said to have links unread where there is not.
    fn copies(&self, bytes: usize, page: u32) -> bool {
        let cost = bytes.saturating_sub(FREE);
        let copied = self.copied.get().saturating_add(cost);
        self.copied.set(copied);
        let within = cost == 0 || copied <= MAX_COPIED;
        if !within {
            self.past.borrow_mut().insert(page);
        }
        within
    }

    /// Where `action` goes, where that is a URI, a page of the document or another
    /// file.
    fn target(&mut self, resolver: &Resolver, action: &Action) -> Option<LinkTarget> {
        let pages = resolver.pages().len();
        let on = |page: u32| (page as usize) < pages;
        match action {
            Action::Uri(uri) | Action::GoTo(Destination::Uri(uri)) => {
                let uri = uri_of(uri);
                (!uri.is_empty()).then_some(LinkTarget::Uri(uri))
            }
            Action::GoTo(Destination::Explicit { page_index, .. }) => Some(LinkTarget::Page {
                page: page_index.filter(|page| on(*page))?,
                named: None,
            }),
            Action::GoTo(Destination::Named(name)) => {
                let named = self.named.get_or_insert_with(|| resolver.named());
                let goes = named.get(name).and_then(|entry| resolver.entry(entry));
                let Some(Destination::Explicit { page_index, .. }) = goes else {
                    return None;
                };
                Some(LinkTarget::Page {
                    page: page_index.filter(|page| on(*page))?,
                    named: Some(decode_text_string(name)),
                })
            }
            Action::GoToR { file, dest } => {
                let file = file.as_deref().filter(|file| !file.is_empty())?;
                let (page, named) = match dest {
                    // 12.6.4.3: a page of another file is a number, not a reference,
                    // which would be to an object of this one.
                    Some(Destination::Explicit {
                        page_index,
                        page_ref: None,
                        ..
                    }) => (*page_index, None),
                    Some(Destination::Named(name)) => (None, Some(decode_text_string(name))),
                    _ => (None, None),
                };
                Some(LinkTarget::Remote {
                    file: decode_text_string(file),
                    page,
                    named,
                })
            }
            _ => None,
        }
    }

    /// The number that `target` is known by, which the document states in `bytes`.
    fn number(&mut self, target: LinkTarget, bytes: usize) -> u32 {
        let (places, page) = (&mut self.places, self.here.page);
        let number = self.numbers.entry(target);
        *number.or_insert_with_key(|target| {
            places.push(Place {
                target: target.clone(),
                bytes,
                page,
            });
            u32::try_from(places.len() - 1).unwrap_or(u32::MAX)
        })
    }

    /// Where the links of the number `link` go, for one part of a text to say, which is on
    /// `page`; `None` where there is no room for that ([`MAX_COPIED`]).
    pub(crate) fn goes(&self, link: u32, page: Option<u32>) -> Option<LinkTarget> {
        let place = self.places.get(usize::try_from(link).ok()?)?;
        let within = self.copies(place.bytes, page.unwrap_or(place.page));
        within.then(|| place.target.clone())
    }

    /// Where the link goes that a character is of which the export has and which the
    /// page turned to draws in the em box `quad`: the number of that ([`Links::goes`]).
    pub(super) fn round(&mut self, quad: &Quad) -> Option<u32> {
        let (x0, y0, x1, y1) = quad.bounds();
        let middle = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        self.at(middle.1, |area| holds(&area.corners, middle))
    }

    /// As [`Links::round`], for an image: the link is live over more than half of
    /// it, for one over a place in a picture is not the picture's.
    pub(super) fn round_image(&mut self, quad: &Quad) -> Option<u32> {
        let (x0, y0, x1, y1) = quad.bounds();
        let half = (x1 - x0) * (y1 - y0) / 2.0;
        self.at((y0 + y1) / 2.0, |area| {
            let (left, foot, right, top) = area.bounds;
            let (wide, high) = (x1.min(right) - x0.max(left), y1.min(top) - y0.max(foot));
            wide > 0.0 && high > 0.0 && wide * high > half
        })
    }

    /// Where the link goes that has an area which reaches over `y` and `holds`: the
    /// last of them, which lies on the others and is the one that is followed.
    fn at(&mut self, y: f64, holds: impl Fn(&Area) -> bool) -> Option<u32> {
        let Here { page, areas, asked } = &mut self.here;
        let below = areas.partition_point(|area| area.bounds.1 <= y);
        let mut found: Option<usize> = None;
        for area in areas.get(..below).unwrap_or_default().iter().rev() {
            if area.reach < y {
                break;
            }
            if *asked >= MAX_ASKED {
                self.past.get_mut().insert(*page);
                break;
            }
            *asked += 1;
            if area.bounds.3 >= y && holds(area) {
                if let Some(link) = self.links.get_mut(area.link) {
                    link.held = true;
                }
                found = found.max(Some(area.link));
            }
        }
        self.links.get(found?)?.target
    }

    /// Where the link that `element` holds goes: the first that goes somewhere, of
    /// the several that one over a line's end may be.
    pub(crate) fn of_element(&self, element: &StructElement) -> Option<u32> {
        objects(element).find_map(|own| self.read.get(&own).copied().flatten())
    }

    /// The pages of the document that any of them goes to.
    pub(crate) fn pages(&self) -> BTreeSet<u32> {
        let pages = self.places.iter().filter_map(|place| match place.target {
            LinkTarget::Page { page, .. } => Some(page),
            _ => None,
        });
        crate::sort::set(pages)
    }

    /// Says that the elements which hold the annotations `own` are round something
    /// the export has.
    pub(crate) fn hold(&mut self, own: &BTreeSet<ObjRef>) {
        for link in &mut self.links {
            link.held |= link.of_element.is_some_and(|link| own.contains(&link));
        }
    }

    /// What is wrong with the links of the pages that `read` says were read for
    /// good.
    pub(crate) fn warnings(&self, read: impl Fn(u32) -> bool) -> Vec<ExportWarning> {
        let past = self.past.borrow();
        let past = past.iter().copied().filter(|page| read(*page));
        let mut out: Vec<ExportWarning> = past
            .map(|page| ExportWarning::LinksUnread { page })
            .collect();
        out.extend(self.links.iter().filter_map(|link| {
            let Link { page, index, .. } = *link;
            match link.target {
                _ if !read(page) => None,
                None => Some(ExportWarning::LinkGoesNowhere { page, index }),
                Some(_) if !link.held => Some(ExportWarning::LinkHoldsNoText { page, index }),
                Some(_) => None,
            }
        }));
        out
    }
}

/// The objects that `element` holds whole by an `/OBJR` (14.7.4.3), an annotation
/// among them where it is a link.
pub(crate) fn objects(element: &StructElement) -> impl Iterator<Item = ObjRef> + '_ {
    element.kids.iter().filter_map(|kid| match kid {
        StructKid::Object(own) => Some(*own),
        _ => None,
    })
}

/// The left, the foot, the right and the top of what `corners` are the corners of.
fn bounds_of(corners: [(f64, f64); 4]) -> (f64, f64, f64, f64) {
    let none = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    corners.into_iter().fold(none, |(x0, y0, x1, y1), (x, y)| {
        (x0.min(x), y0.min(y), x1.max(x), y1.max(y))
    })
}

/// How many bytes of the document `action` has a copy of.
fn length(action: &Action) -> usize {
    let name = |to: &Destination| match to {
        Destination::Named(name) | Destination::Uri(name) => name.len(),
        Destination::Explicit { .. } => 0,
    };
    let of = |file: &Option<Vec<u8>>| file.as_ref().map_or(0, Vec::len);
    match action {
        Action::GoTo(to) => name(to),
        Action::GoToR { file, dest } => of(file) + dest.as_ref().map_or(0, name),
        Action::Launch { file } => of(file),
        Action::Uri(said) | Action::Named(said) | Action::Other { subtype: said } => said.len(),
        // The others go to nothing that an export says.
        _ => 0,
    }
}

/// The URI `bytes` are, which 12.6.4.7 has in UTF-8: a byte that is no part of a
/// character is written as `%` and two hexadecimal digits (RFC 3986 2.1), as any byte
/// of one may be, and spaces around it are no part of it.
fn uri_of(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for part in bytes.utf8_chunks() {
        out.push_str(part.valid());
        for byte in part.invalid() {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out.trim_matches(' ').to_string()
}
