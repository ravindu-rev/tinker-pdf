//! The links of a document's pages: where each goes, and what of a page it is round
//! (`docs/design/markdown-export.md`, "Links").
//!
//! A link annotation is live over areas of its page (12.5.6.5), and a character is
//! the link's where the middle of it lies in one of them. One that a `Link` element
//! of the structure tree holds beside a text, by an `/OBJR` (14.7.4.3), is that
//! element's: what the element claims is the link's and nothing else is.

use std::collections::{BTreeMap, BTreeSet};

use tinker_pdf_content::Quad;
use tinker_pdf_cos::dest::{each_link, link_areas};
use tinker_pdf_cos::{decode_text_string, Action, Destination, ObjRef, Object, Resolver};

use super::{ExportWarning, LinkTarget};
use crate::annotations::MAX_ANNOTS;
use crate::links::holds;
use crate::resources::Operation;
use crate::structure::{StructElement, StructKid};
use crate::{annots, Page};

/// The most areas that the links of a page are read over: one that has more
/// quadrilaterals than are left of them is live over its `/Rect`, as one whose
/// quadrilaterals no reader can use is.
const MAX_AREAS: usize = 1 << 16;

/// How many times it is asked, for all that a page draws, whether an area holds it.
/// Links lie beside one another, so a character asks a few times; only a page whose
/// links are heaped on one another comes near it.
const MAX_ASKED: usize = 1 << 26;

/// A link of a page that was read.
#[derive(Clone, Copy, Debug)]
struct Link {
    page: u32,
    /// Its place among what [`Page::links`] lists.
    index: usize,
    /// The annotation it is, where an element holds that beside a text.
    of_element: Option<ObjRef>,
    /// Where it goes, in [`Links::targets`]; `None` where that is nowhere an export
    /// can say.
    target: Option<u32>,
    /// Whether it is round anything the export has.
    held: bool,
}

/// The links of the pages read.
#[derive(Default)]
pub(super) struct Links {
    /// Where they go, each place once, and the number each is known by.
    targets: Vec<LinkTarget>,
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
    /// The pages not all of whose links were read.
    past: BTreeSet<u32>,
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
        each_link(doc, page.inner.reference, &mut |own, annotation, rect| {
            let index = count;
            count += 1;
            if index >= MAX_ANNOTS {
                self.past.insert(number);
                return;
            }
            let (resolver, op) =
                with.get_or_insert_with(|| (Resolver::new(doc), Operation::new(None)));
            if !annots::is_live(doc, annotation, op) {
                return;
            }
            let known = own.and_then(|own| self.read.get(&own).copied());
            let target = known.unwrap_or_else(|| {
                let action = resolver.link_target(annotation);
                let target = action.and_then(|action| self.target(resolver, &action));
                target.map(|target| self.number(target))
            });
            self.read.extend(own.map(|own| (own, target)));
            let link = self.links.len();
            let of_element = own.filter(|own| self.claimed.contains(own));
            self.links.push(Link {
                page: number,
                index,
                of_element,
                target,
                held: false,
            });
            if of_element.is_some() {
                return;
            }
            let areas = &mut self.here.areas;
            let left = MAX_AREAS.saturating_sub(areas.len());
            for corners in link_areas(doc.as_ref(), annotation, rect, left) {
                let bounds = bounds_of(corners);
                areas.push(Area {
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

    /// The number that `target` is known by.
    fn number(&mut self, target: LinkTarget) -> u32 {
        let targets = &mut self.targets;
        let number = self.numbers.entry(target);
        *number.or_insert_with_key(|target| {
            targets.push(target.clone());
            u32::try_from(targets.len() - 1).unwrap_or(u32::MAX)
        })
    }

    /// Where the links go, by their numbers.
    pub(super) fn targets(&self) -> &[LinkTarget] {
        &self.targets
    }

    /// Where the link goes that a character is of which the export has and which the
    /// page turned to draws in the em box `quad`.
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
                self.past.insert(*page);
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
    pub(super) fn of_element(&self, element: &StructElement) -> Option<u32> {
        objects(element).find_map(|own| self.read.get(&own).copied().flatten())
    }

    /// Says that the elements which hold the annotations `own` are round something
    /// the export has.
    pub(super) fn hold(&mut self, own: &BTreeSet<ObjRef>) {
        for link in &mut self.links {
            link.held |= link.of_element.is_some_and(|link| own.contains(&link));
        }
    }

    /// What is wrong with the links of the pages that `read` says were read for
    /// good.
    pub(super) fn warnings(&self, read: impl Fn(u32) -> bool) -> Vec<ExportWarning> {
        let past = self.past.iter().copied().filter(|page| read(*page));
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
pub(super) fn objects(element: &StructElement) -> impl Iterator<Item = ObjRef> + '_ {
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
