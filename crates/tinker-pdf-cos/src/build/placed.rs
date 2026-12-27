//! A page of an opened document placed on pages of the one being built, as
//! vector content: a letterhead, a logo, a figure drawn by something else.
//!
//! Feature documentation: `docs/features/creation.md`, *Placed pages*.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use super::{
    ArchivalPart, ArchivalProfile, ArchivalRefusal, BlendMode, DeviceSpace, DocumentBuilder,
};
use crate::copy::{Copies, CopyInto};
use crate::doc::CosDocument;
use crate::lexer::{Lexer, TokenKind};
use crate::limits;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::on_page;
use crate::operators::{Next, Operators};
use crate::page_content::{upright, PageContent};
use crate::pages::{self, Page};
use crate::replies::{Listed, Replies};
use crate::warn::WarningSink;
use crate::write::{StreamData, Written};

/// A document pages are placed from, and what of it is here already.
pub(super) struct Placed {
    source: Arc<CosDocument>,
    copies: Copies,
    /// The form each page became, and how large the page is shown.
    pages: BTreeMap<u32, (ObjRef, (f64, f64))>,
}

impl CopyInto for DocumentBuilder {
    fn next_number(&mut self) -> ObjRef {
        self.allocate()
    }

    fn symbol(&self, bytes: &[u8]) -> Name {
        self.names.intern(bytes)
    }

    fn write(&mut self, at: ObjRef, object: Object) {
        self.objects.insert_copied(at.num, Written::Object(object));
    }

    fn write_stream(&mut self, at: ObjRef, stream: StreamData) {
        self.objects.insert_copied(at.num, Written::Stream(stream));
    }

    fn written(&self, at: ObjRef) -> Option<&Dict> {
        match self.objects.get(at.num) {
            Some(Written::Object(Object::Dict(dict))) => Some(dict),
            _ => None,
        }
    }

    fn looks_up(&self) -> bool {
        self.stream.is_none()
    }
}

impl DocumentBuilder {
    /// Registers page `page` of `source`, counted from zero, under a resource
    /// name, as it is shown: its content within its crop box, turned as the
    /// page is, with what it shows of its annotations over it. Returns how
    /// wide and how high it is shown, in points.
    ///
    /// It is a form XObject (8.10) with the fonts, images and everything else
    /// the page is drawn with, copied into this document and shared by the
    /// pages of one `source`: placing the same page under another name writes
    /// nothing twice. [`super::PageBuilder::image`] draws it at any place and
    /// size, as it draws an image, on the pages begun after this. In operators
    /// a caller writes itself ([`super::PageBuilder::raw`]) `Do` draws it at
    /// the size returned here, from the origin.
    ///
    /// What it is drawn on has no part in how it looks: it starts in the state
    /// a page starts in, whatever colour and text parameters are in force
    /// there, except that it is as faint, and cut as short, as an image would
    /// be. It is no piece of a structure: what ties the page to its own
    /// document's structure is left behind, and the page it is drawn on says
    /// what it is, as [`super::PageBuilder::tagged`] says it of an image. A
    /// layer (8.11) it draws in is one of this document's, shown or hidden as
    /// its own document has it. Links and other annotations do nothing here:
    /// what is seen of them is a picture.
    ///
    /// # Under an [`ArchivalProfile`]
    ///
    /// The page is read before anything of it is copied, and refused, each
    /// reason in [`DocumentBuilder::refusals`], for what this builder refuses
    /// to write itself: a font with no embedded program, a device colour space
    /// the destination profile does not admit, and under part 1 transparency
    /// and optional content. What else ISO 19005 asks of it, of its embedded
    /// fonts' metrics for one, is its own document's to meet: a page of a
    /// document that conforms to the part does.
    ///
    /// Returns `None`, registering nothing, for a page `source` does not have,
    /// one whose crop box has no area, one refused, and one of which something has
    /// not arrived (`docs/design/streaming-open.md`, *An edit*).
    ///
    /// Two pages of a report side by side on one sheet:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder};
    /// # let mut report = DocumentBuilder::new();
    /// # report.add_page(200.0, 300.0, |page| page.raw(b"0 0 100 50 re f"));
    /// # report.add_page(200.0, 300.0, |page| page.raw(b"0 0 50 100 re f"));
    /// # let report = Arc::new(CosDocument::open(report.finish())?);
    /// let mut builder = DocumentBuilder::new();
    /// let mut sheet = Vec::new();
    /// for (name, page) in [(&b"Left"[..], 0), (b"Right", 1)] {
    ///     let (width, height) =
    ///         builder.add_placed_page(name, &report, page).ok_or("no such page")?;
    ///     sheet.push((name, width, height));
    /// }
    /// builder.add_page(420.0, 300.0, |page| {
    ///     let mut x = 0.0;
    ///     for (name, width, height) in &sheet {
    ///         page.image(name, x, 0.0, *width, *height);
    ///         x += width + 20.0;
    ///     }
    /// });
    /// # let doc = CosDocument::open(builder.finish())?;
    /// # let page = pages::at(&doc, 0).ok_or("no page")?;
    /// # let content = String::from_utf8(pages::content_bytes(&doc, &page))?;
    /// # assert!(
    /// #     content.contains("/Left Do") && content.contains("1 0 0 1 220 0 cm"),
    /// #     "{content}"
    /// # );
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn add_placed_page(
        &mut self,
        resource: &[u8],
        source: &Arc<CosDocument>,
        page: u32,
    ) -> Option<(f64, f64)> {
        let known = self
            .placed
            .iter()
            .position(|placed| Arc::ptr_eq(&placed.source, source));
        let made = known.and_then(|at| self.placed.get(at)?.pages.get(&page).copied());
        let (form, size) = match made {
            Some(made) => made,
            None => {
                let read = source.misses().from_now();
                let from = pages::at(source, page).filter(|_| read.is_whole())?;
                let size = from.size();
                if !super::is_box(&[0.0, 0.0, size.0, size.1]) {
                    return None;
                }
                if let Some(profile) = &self.profile {
                    let refusals = Judge::refusals(source, &from, profile, resource);
                    // What has not arrived is no reason to refuse a page.
                    if !read.is_whole() {
                        return None;
                    }
                    if !refusals.is_empty() {
                        self.refusals.extend(refusals);
                        return None;
                    }
                }
                let mut placed = match known {
                    Some(at) => self.placed.remove(at),
                    None => Placed {
                        source: Arc::clone(source),
                        copies: Copies::default(),
                        pages: BTreeMap::new(),
                    },
                };
                let (first, layers) = (self.next, self.layers.len());
                let knew = placed.copies.knows_layers();
                let form = self.place(&mut placed.copies, source, &from);
                if !read.is_whole() {
                    // All that was written for it is from `first` on, and goes again.
                    self.objects.drop_from(first);
                    self.next = first;
                    self.layers.truncate(layers);
                    placed.copies.forget_from(first, knew);
                    if known.is_some() {
                        self.placed.push(placed);
                    }
                    return None;
                }
                if let Some(form) = form {
                    placed.pages.insert(page, (form, size));
                }
                self.placed.push(placed);
                (form?, size)
            }
        };
        self.resources.forms.push((resource.to_vec(), form));
        self.resources.placed.insert(resource.to_vec(), size);
        self.groups.remove(resource);
        Some(size)
    }

    /// Stops later pages from inheriting the placed pages registered so far, as
    /// [`DocumentBuilder::clear_image_resources`] does it for images: every page
    /// begun after one is registered names it in its resources, and a caller that
    /// places other pages on each has no use for that. A page placed again after
    /// this is written no second time.
    ///
    /// Each page of a book on a sheet of its own, which has that one among its resources and no
    /// other:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{pages, CosDocument, Dict, DocumentBuilder, Name};
    /// # let mut book = DocumentBuilder::new();
    /// # for _ in 0..3 {
    /// #     book.add_page(200.0, 300.0, |_| {});
    /// # }
    /// # let book = Arc::new(CosDocument::open(book.finish())?);
    /// let mut builder = DocumentBuilder::new();
    /// for page in 0..pages::count(&book) {
    ///     builder.clear_placed_pages();
    ///     let (width, height) = builder.add_placed_page(b"Page", &book, page).ok_or("no page")?;
    ///     builder.add_page(width + 40.0, height + 40.0, |sheet| {
    ///         sheet.image(b"Page", 20.0, 20.0, width, height);
    ///     });
    /// }
    /// let doc = CosDocument::open(builder.finish())?;
    /// let last = pages::at(&doc, 2).ok_or("no page")?;
    /// let resources = last.resources.as_deref().ok_or("no resources")?;
    /// assert_eq!(resources.get_dict(Name::XOBJECT).map(Dict::len), Some(1));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn clear_placed_pages(&mut self) {
        let placed = std::mem::take(&mut self.resources.placed);
        let forms = &mut self.resources.forms;
        forms.retain(|(resource, _)| !placed.contains_key(resource));
    }

    /// Whether a page of an encrypted document is placed in this one
    /// ([`DocumentBuilder::add_placed_page`]). What it draws was read with that
    /// document's key, and [`DocumentBuilder::finish`] writes it in the clear:
    /// the question [`crate::DocumentEditor::check_save`] answers of a document
    /// that is edited, for one that is built.
    ///
    /// A page of a document that wants a password, and what whoever has it is asked before
    /// everybody has the page:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder};
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/encrypted-aes256.pdf");
    /// # let secret = Arc::new(CosDocument::open(std::fs::read(path)?)?);
    /// secret.authenticate("open-sesame")?;
    /// let mut builder = DocumentBuilder::new();
    /// assert!(!builder.holds_encrypted());
    /// builder.add_placed_page(b"Page", &secret, 0).ok_or("no such page")?;
    /// assert!(builder.holds_encrypted(), "and what is written of it is not");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn holds_encrypted(&self) -> bool {
        let mut sources = self.placed.iter().map(|placed| &placed.source);
        sources.any(|source| source.is_encrypted())
    }

    /// Writes the form `page` of `source` becomes: its corner shown at the
    /// lower left at the origin.
    fn place(&mut self, copies: &mut Copies, source: &CosDocument, page: &Page) -> Option<ObjRef> {
        let content = PageContent::shown(self, copies, source, page)?;
        let real =
            |values: &[f64]| Object::Array(values.iter().map(|v| Object::Real(*v)).collect());
        let crop = page.crop_box;
        let matrix = upright(page);
        let mut dict = Dict::new();
        dict.insert(Name::TYPE, Object::Name(self.names.intern(b"XObject")));
        dict.insert(
            self.names.intern(b"Subtype"),
            Object::Name(self.names.intern(b"Form")),
        );
        dict.insert(
            self.names.intern(b"BBox"),
            real(&[crop.x0, crop.y0, crop.x1, crop.y1]),
        );
        if matrix != [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] {
            dict.insert(self.names.intern(b"Matrix"), real(&matrix));
        }
        if let Some(group) = content.group {
            dict.insert(self.names.intern(b"Group"), group);
        }
        dict.insert(Name::RESOURCES, Object::Dict(content.resources));
        // Its matrix is made of the crop box's numbers and the page's unit, so
        // all of them are the source's.
        let form = self.allocate();
        let data = content.data;
        self.write_stream(form, StreamData { dict, data });
        self.layers.extend(copies.layers());
        Some(form)
    }
}

impl ArchivalProfile {
    /// What a document under this profile may not have of what page `page` of
    /// `source` shows, each reason once: what
    /// [`DocumentBuilder::add_placed_page`] refuses, for a page that is brought
    /// into a document that is there already. Nothing for a page `source` does
    /// not have.
    #[doc(hidden)]
    #[must_use]
    pub fn refusals_of_page(&self, source: &CosDocument, page: u32) -> Vec<ArchivalRefusal> {
        let Some(from) = pages::at(source, page) else {
            return Vec::new();
        };
        let named = format!("of page {}", u64::from(page) + 1);
        Judge::refusals(source, &from, self, named.as_bytes())
    }
}

/// Reads what a page draws, as it draws it, for what a document under an
/// [`ArchivalProfile`] may not have.
struct Judge<'a> {
    source: &'a CosDocument,
    profile: &'a ArchivalProfile,
    resource: &'a [u8],
    /// The objects read, so that one drawn twice is read once and one that
    /// draws itself ends.
    seen: HashSet<u32>,
    found: Vec<ArchivalRefusal>,
}

impl Judge<'_> {
    /// What `profile` refuses of what `page` shows, each reason once.
    fn refusals(
        source: &CosDocument,
        page: &Page,
        profile: &ArchivalProfile,
        resource: &[u8],
    ) -> Vec<ArchivalRefusal> {
        let mut judge = Judge {
            source,
            profile,
            resource,
            seen: HashSet::new(),
            found: Vec::new(),
        };
        let resources = page.resources.clone().unwrap_or_default();
        judge.content(&pages::content_bytes(source, page), &resources, 0);
        let own = source.get(page.reference).ok();
        if let Some(own) = own.as_deref().and_then(Object::as_dict) {
            judge.group(own, &resources, 0);
            let annotations = judge.entry(own, b"Annots");
            let annotations = annotations.as_array().unwrap_or_default();
            let replies = Replies::among(annotations);
            for (place, entry) in annotations.iter().enumerate() {
                let annotation = source.resolve(entry);
                let Some(dict) = annotation.as_dict() else {
                    continue;
                };
                let listed = Listed {
                    dict,
                    place,
                    replies: &replies,
                };
                if let Some(shown) = on_page::appearance(source, &listed, 0) {
                    judge.layered(dict);
                    if shown.mode != BlendMode::Normal {
                        judge.transparency("BM");
                    }
                    judge.drawn(&Object::Ref(shown.form), &resources, 0);
                }
            }
        }
        judge.found
    }

    fn entry(&self, dict: &Dict, key: &[u8]) -> Arc<Object> {
        self.source.resolve_key(dict, self.source.intern(key))
    }

    /// The bytes of a name.
    fn name(&self, value: &Object) -> Option<Arc<[u8]>> {
        self.source.name_bytes(value.as_name()?)
    }

    /// A resource by its category and its name.
    fn resource(&self, resources: &Dict, category: &[u8], name: &[u8]) -> Option<Object> {
        let category = self.entry(resources, category);
        let value = category.as_dict()?.get(self.source.intern(name))?;
        Some(value.clone())
    }

    /// Whether `value` is to be read: not where it has been already.
    fn is_new(&mut self, value: &Object) -> bool {
        value.as_objref().is_none_or(|r| self.seen.insert(r.num))
    }

    fn refuse(&mut self, refusal: ArchivalRefusal) {
        if !self.found.contains(&refusal) {
            self.found.push(refusal);
        }
    }

    /// ISO 19005-1 6.4: part 1 has no transparency.
    fn transparency(&mut self, feature: &'static str) {
        if self.profile.part == ArchivalPart::One {
            self.refuse(ArchivalRefusal::Transparency { feature });
        }
    }

    /// ISO 19005-1 6.1.13: and no optional content, which `holder`, something
    /// drawn, is in where it has an `/OC`.
    fn layered(&mut self, holder: &Dict) {
        let layered = holder.get(self.source.intern(b"OC")).is_some();
        if layered && self.profile.part == ArchivalPart::One {
            self.refuse(ArchivalRefusal::OptionalContent);
        }
    }

    /// ISO 19005-1 6.2.4: nor an image of more than eight bits a sample.
    fn sampled(&mut self, bits: Option<i64>) {
        let deep = bits.filter(|bits| *bits > 8);
        if let Some(bits) = deep.filter(|_| self.profile.part == ArchivalPart::One) {
            let bits = u8::try_from(bits).unwrap_or(u8::MAX);
            self.refuse(ArchivalRefusal::SampleDepth { bits });
        }
    }

    /// A transparency group's own dictionary entry, `holder`'s `/Group`.
    fn group(&mut self, holder: &Dict, resources: &Dict, depth: u32) {
        let group = self.entry(holder, b"Group");
        if let Some(group) = group.as_dict() {
            self.transparency("Group");
            if let Some(space) = group.get(self.source.intern(b"CS")) {
                self.space(&space.clone(), resources, depth + 1);
            }
        }
    }

    /// Everything `content` draws, its names those of `resources`.
    fn content(&mut self, content: &[u8], resources: &Dict, depth: u32) {
        if depth > limits::MAX_NEST_DEPTH {
            return;
        }
        let mut operators = Operators::new(content);
        while let Next::Operator(operator) = operators.next() {
            let mut names = operators.operands().iter().filter_map(|token| {
                let TokenKind::Name(name) = &token.kind else {
                    return None;
                };
                Some(name.clone())
            });
            let first = names.next();
            let last = names.next_back().or_else(|| first.clone());
            let looked_up = |judge: &Self, category: &[u8]| {
                last.as_deref()
                    .and_then(|name| judge.resource(resources, category, name))
            };
            match operator.name {
                b"rg" | b"RG" => self.device(DeviceSpace::Rgb, resources, depth),
                b"k" | b"K" => self.device(DeviceSpace::Cmyk, resources, depth),
                b"cs" | b"CS" => {
                    if let Some(name) = &last {
                        let name = Object::Name(self.source.intern(name));
                        self.space(&name, resources, depth + 1);
                    }
                }
                b"scn" | b"SCN" => {
                    if let Some(pattern) = looked_up(self, b"Pattern") {
                        self.pattern(&pattern, resources, depth + 1);
                    }
                }
                b"sh" => {
                    if let Some(shading) = looked_up(self, b"Shading") {
                        self.shading(&shading, resources, depth + 1);
                    }
                }
                b"Do" => {
                    if let Some(drawn) = looked_up(self, b"XObject") {
                        self.drawn(&drawn, resources, depth + 1);
                    }
                }
                b"gs" => {
                    if let Some(state) = looked_up(self, b"ExtGState") {
                        self.state(&state, resources, depth + 1);
                    }
                }
                b"Tf" => {
                    if let Some(font) = looked_up(self, b"Font") {
                        self.font(&font, resources, depth + 1);
                    }
                }
                b"BMC" | b"BDC" if first.as_deref() == Some(b"OC") => {
                    if self.profile.part == ArchivalPart::One {
                        self.refuse(ArchivalRefusal::OptionalContent);
                    }
                }
                b"BI" => {
                    let image = content.get(operator.span).unwrap_or_default();
                    self.inline_image(image, resources, depth + 1);
                }
                _ => {}
            }
        }
    }

    /// An operator or an image in a device colour space, or in the space
    /// `resources` puts in its place (8.6.5.6).
    fn device(&mut self, space: DeviceSpace, resources: &Dict, depth: u32) {
        let default: &[u8] = match space {
            DeviceSpace::Gray => b"DefaultGray",
            DeviceSpace::Rgb => b"DefaultRGB",
            DeviceSpace::Cmyk => b"DefaultCMYK",
        };
        match self.resource(resources, b"ColorSpace", default) {
            Some(Object::Name(_)) | None => {
                if !DocumentBuilder::admits_device_space(Some(self.profile), space) {
                    self.refuse(ArchivalRefusal::DeviceColour { space });
                }
            }
            Some(space) if depth <= limits::MAX_NEST_DEPTH => {
                self.space(&space, &Dict::new(), depth + 1);
            }
            Some(_) => {}
        }
    }

    /// A colour space: one of the device's, one `resources` names, or an array
    /// whose underlying, base or alternate space is one.
    fn space(&mut self, value: &Object, resources: &Dict, depth: u32) {
        if depth > limits::MAX_NEST_DEPTH {
            return;
        }
        let space = self.source.resolve(value);
        if let Some(name) = self.name(&space) {
            match &*name {
                b"DeviceRGB" | b"RGB" => self.device(DeviceSpace::Rgb, resources, depth),
                b"DeviceCMYK" | b"CMYK" => self.device(DeviceSpace::Cmyk, resources, depth),
                b"DeviceGray" | b"G" | b"Pattern" => {}
                name => {
                    if let Some(space) = self.resource(resources, b"ColorSpace", name) {
                        self.space(&space, resources, depth + 1);
                    }
                }
            }
            return;
        }
        let Some(items) = space.as_array() else {
            return;
        };
        let family = items.first().and_then(|family| self.name(family));
        let under = match family.as_deref() {
            Some(b"Indexed" | b"I" | b"Pattern") => items.get(1),
            Some(b"Separation" | b"DeviceN") => items.get(2),
            _ => None,
        };
        if let Some(under) = under {
            self.space(&under.clone(), resources, depth + 1);
        }
    }

    /// An image or a form.
    fn drawn(&mut self, value: &Object, resources: &Dict, depth: u32) {
        if depth > limits::MAX_NEST_DEPTH || !self.is_new(value) {
            return;
        }
        let object = self.source.resolve(value);
        let Some(dict) = object.as_dict() else {
            return;
        };
        self.layered(dict);
        if self.name(&self.entry(dict, b"Subtype")).as_deref() == Some(b"Form") {
            let own = self.entry(dict, b"Resources");
            let resources = own.as_dict().unwrap_or(resources);
            self.group(dict, resources, depth);
            let content = value.as_objref();
            let content = content.and_then(|form| self.source.stream_decoded(form).ok());
            self.content(&content.unwrap_or_default(), resources, depth + 1);
            return;
        }
        if self.entry(dict, b"SMask").as_stream().is_some() {
            self.transparency("SMask");
        }
        self.sampled(self.entry(dict, b"BitsPerComponent").as_int());
        if let Some(space) = dict.get(self.source.intern(b"ColorSpace")) {
            self.space(space, resources, depth + 1);
        }
    }

    /// The colour space an inline image's dictionary gives it (8.9.7), and how
    /// deep it says that its samples are.
    fn inline_image(&mut self, image: &[u8], resources: &Dict, depth: u32) {
        let mut lexer = Lexer::new(image);
        let mut sink = WarningSink::new();
        // Whether what comes next is the space, or in the array it is; and
        // whether it is the depth.
        let mut space = false;
        let mut depth_next = false;
        for _ in 0..image.len() {
            let token = lexer.next_token(&mut sink);
            let is_depth = std::mem::take(&mut depth_next);
            match token.kind {
                TokenKind::Eof => return,
                TokenKind::Int(bits) if is_depth => self.sampled(Some(bits)),
                TokenKind::Name(name) if name == b"BPC" || name == b"BitsPerComponent" => {
                    depth_next = true;
                    space = false;
                }
                TokenKind::Unknown => {
                    let from = usize::try_from(token.start).unwrap_or(usize::MAX);
                    if image
                        .get(from..)
                        .is_some_and(|rest| rest.starts_with(b"ID"))
                    {
                        return;
                    }
                }
                TokenKind::Name(name) if name == b"CS" || name == b"ColorSpace" => space = true,
                TokenKind::Name(name) if space => {
                    let name = Object::Name(self.source.intern(&name));
                    self.space(&name, resources, depth + 1);
                }
                TokenKind::ArrayOpen => {}
                _ => space = false,
            }
        }
    }

    /// A graphics state parameter dictionary (8.4.5 Table 58).
    fn state(&mut self, value: &Object, resources: &Dict, depth: u32) {
        if depth > limits::MAX_NEST_DEPTH || !self.is_new(value) {
            return;
        }
        let object = self.source.resolve(value);
        let Some(state) = object.as_dict() else {
            return;
        };
        for (key, feature) in [(&b"ca"[..], "ca"), (b"CA", "CA")] {
            let alpha = self.entry(state, key);
            if alpha.as_number().is_some_and(|alpha| alpha < 1.0) {
                self.transparency(feature);
            }
        }
        let modes = self.entry(state, b"BM");
        let modes = modes.as_array().unwrap_or(std::slice::from_ref(&*modes));
        let ordinary = |mode: &Object| {
            let mode = self.name(mode);
            matches!(mode.as_deref(), None | Some(b"Normal" | b"Compatible"))
        };
        if !modes.iter().all(ordinary) {
            self.transparency("BM");
        }
        let mask = self.entry(state, b"SMask");
        if let Some(mask) = mask.as_dict() {
            self.transparency("SMask");
            if let Some(group) = mask.get(self.source.intern(b"G")) {
                self.drawn(group, resources, depth + 1);
            }
        }
        let font = self.entry(state, b"Font");
        if let Some(font) = font.as_array().and_then(<[Object]>::first) {
            self.font(font, resources, depth + 1);
        }
    }

    /// A font: one with a program embedded, or a Type 3 font, whose glyphs
    /// are content (9.6.5).
    fn font(&mut self, value: &Object, resources: &Dict, depth: u32) {
        if depth > limits::MAX_NEST_DEPTH || !self.is_new(value) {
            return;
        }
        let object = self.source.resolve(value);
        let Some(font) = object.as_dict() else {
            return;
        };
        let subtype = self.name(&self.entry(font, b"Subtype"));
        if subtype.as_deref() == Some(b"Type3") {
            let own = self.entry(font, b"Resources");
            let resources = own.as_dict().unwrap_or(resources);
            let glyphs = self.entry(font, b"CharProcs");
            for (_, glyph) in glyphs.as_dict().iter().flat_map(|glyphs| glyphs.iter()) {
                if !self.is_new(glyph) {
                    continue;
                }
                let content = glyph.as_objref();
                let content = content.and_then(|glyph| self.source.stream_decoded(glyph).ok());
                self.content(&content.unwrap_or_default(), resources, depth + 1);
            }
            return;
        }
        let descendants = self.entry(font, b"DescendantFonts");
        let descendant = descendants
            .as_array()
            .and_then(<[Object]>::first)
            .map(|descendant| self.source.resolve(descendant));
        let font = descendant
            .as_deref()
            .and_then(Object::as_dict)
            .unwrap_or(font);
        let descriptor = self.entry(font, b"FontDescriptor");
        let embedded = descriptor.as_dict().is_some_and(|descriptor| {
            [&b"FontFile"[..], b"FontFile2", b"FontFile3"]
                .iter()
                .any(|key| self.entry(descriptor, key).as_stream().is_some())
        });
        if !embedded {
            self.refuse(ArchivalRefusal::UnembeddedFont {
                resource: self.resource.to_vec(),
            });
        }
    }

    /// A shading (8.7.4.5): what it paints is in one colour space.
    fn shading(&mut self, value: &Object, resources: &Dict, depth: u32) {
        if !self.is_new(value) {
            return;
        }
        let object = self.source.resolve(value);
        let space = object
            .as_dict()
            .and_then(|shading| shading.get(self.source.intern(b"ColorSpace")));
        if let Some(space) = space {
            self.space(space, resources, depth + 1);
        }
    }

    /// A pattern: a tile's content, or a shading (8.7.2).
    fn pattern(&mut self, value: &Object, resources: &Dict, depth: u32) {
        if depth > limits::MAX_NEST_DEPTH || !self.is_new(value) {
            return;
        }
        let object = self.source.resolve(value);
        let Some(pattern) = object.as_dict() else {
            return;
        };
        if let Some(shading) = pattern.get(self.source.intern(b"Shading")) {
            self.shading(shading, resources, depth + 1);
            if let Some(state) = pattern.get(self.source.intern(b"ExtGState")) {
                self.state(state, resources, depth + 1);
            }
            return;
        }
        let own = self.entry(pattern, b"Resources");
        let resources = own.as_dict().unwrap_or(resources);
        let content = value.as_objref();
        let content = content.and_then(|tile| self.source.stream_decoded(tile).ok());
        self.content(&content.unwrap_or_default(), resources, depth + 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::ArchivalLevel;

    /// A page drawing `content` with `resources`, `objects` numbered from 5.
    fn page(content: &str, resources: &str, objects: &[&str]) -> Arc<CosDocument> {
        page_with(&format!("/Resources << {resources} >>"), content, objects)
    }

    /// A page with `entries` of its own, drawing `content`, `objects` numbered
    /// from 5.
    fn page_with(entries: &str, content: &str, objects: &[&str]) -> Arc<CosDocument> {
        let mut all = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] /Contents 4 0 R \
                 {entries} >>"
            ),
            format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            ),
        ];
        all.extend(objects.iter().map(|object| (*object).to_owned()));
        let mut bytes = b"%PDF-1.7\n".to_vec();
        for (number, object) in (1..).zip(&all) {
            bytes.extend_from_slice(format!("{number} 0 obj\n{object}\nendobj\n").as_bytes());
        }
        let size = all.len() + 1;
        let trailer = format!("trailer\n<< /Size {size} /Root 1 0 R >>\n%%EOF\n");
        bytes.extend_from_slice(trailer.as_bytes());
        Arc::new(CosDocument::open(bytes).expect("it opens"))
    }

    fn profile(part: ArchivalPart) -> ArchivalProfile {
        ArchivalProfile {
            part,
            level: Some(ArchivalLevel::B),
            destination_profile: vec![0; 128],
            destination_space: DeviceSpace::Gray,
            output_condition: "a condition".to_owned(),
            language: None,
        }
    }

    /// What a builder under `part`, its output intent a grey one, refuses of
    /// a page.
    fn refused(part: ArchivalPart, source: &Arc<CosDocument>) -> Vec<ArchivalRefusal> {
        let mut builder = DocumentBuilder::archival(profile(part));
        let placed = builder.add_placed_page(b"P", source, 0);
        assert_eq!(placed.is_some(), builder.refusals().is_empty());
        builder.refusals().to_vec()
    }

    /// A form or a glyph whose content is `content`.
    fn stream(entries: &str, content: &str) -> String {
        let length = content.len();
        format!("<< {entries} /Length {length} >>\nstream\n{content}\nendstream")
    }

    /// Whatever draws in a colour the output intent gives no meaning, it is
    /// found: an operator, a colour space by its name or under another, an
    /// image, and any of these in a form, a tile or a glyph.
    #[test]
    fn a_device_colour_is_found_wherever_it_is_drawn() {
        let rgb = [ArchivalRefusal::DeviceColour {
            space: DeviceSpace::Rgb,
        }];
        let cmyk = [ArchivalRefusal::DeviceColour {
            space: DeviceSpace::Cmyk,
        }];
        let found = |content: &str, resources: &str, objects: &[&str]| {
            refused(ArchivalPart::Two, &page(content, resources, objects))
        };
        for content in ["0.5 g 0 0 5 5 re f", "/DeviceGray cs 0 0 5 5 re f", "n"] {
            assert_eq!(found(content, "", &[]), [], "{content}");
        }
        for content in [
            "1 0 0 rg",
            "1 0 0 RG",
            "/DeviceRGB cs",
            "/DeviceRGB CS",
            "/Named cs",
            "/Indexed cs",
            "/Spot cs",
            "BI /W 1 /H 1 /BPC 8 /CS /RGB ID abc EI",
            "BI /W 1 /H 1 /BPC 8 /CS [/I /RGB 0 (abc)] ID a EI",
            "BI /W 1 /H 1 /BPC 8 /CS /Named ID abc EI",
            "/Fm Do",
            "/Im Do",
            "/Pattern cs /Tile scn",
            "/Pattern cs /Fade scn",
            "/Sh sh",
        ] {
            let resources = "/ColorSpace << /Named /DeviceRGB \
                 /Indexed [/Indexed /DeviceRGB 0 <000000>] \
                 /Spot [/Separation /Ink /DeviceRGB 9 0 R] >> \
                 /XObject << /Fm 5 0 R /Im 6 0 R >> \
                 /Pattern << /Tile 7 0 R /Fade 8 0 R >> /Shading << /Sh 10 0 R >>";
            let objects = [
                stream("/Subtype /Form /BBox [0 0 1 1]", "1 0 0 rg"),
                stream(
                    "/Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceRGB",
                    "abc",
                ),
                stream("/PatternType 1 /Resources << >>", "1 0 0 rg"),
                "<< /PatternType 2 /Shading 10 0 R >>".to_owned(),
                "<< /FunctionType 2 /Domain [0 1] /N 1 >>".to_owned(),
                "<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 1 1] /Function 9 0 R >>"
                    .to_owned(),
            ];
            let objects: Vec<&str> = objects.iter().map(String::as_str).collect();
            assert_eq!(found(content, resources, &objects), rgb, "{content}");
        }
        // 8.6.5.6: a default space stands for the device's.
        let instead = "/ColorSpace << /DefaultCMYK [/ICCBased 5 0 R] >>";
        let profile = stream("/N 4", "x");
        assert_eq!(found("0 0 0 1 k", "", &[]), cmyk);
        assert_eq!(found("0 0 0 1 k", instead, &[&profile]), []);
        // A Type 3 font's glyphs are content.
        let font = "<< /Type /Font /Subtype /Type3 /CharProcs << /a 6 0 R >> /Resources << >> >>";
        let glyph = stream("", "100 0 d0 1 0 0 rg 0 0 5 5 re f");
        let fonts = "/Font << /F 5 0 R >>";
        assert_eq!(found("BT /F 9 Tf (a) Tj ET", fonts, &[font, &glyph]), rgb);
        assert_eq!(found("n", fonts, &[font, &glyph]), [], "a font not used");
    }

    #[test]
    fn part_one_has_no_transparency_and_no_layers() {
        let transparent = |feature| vec![ArchivalRefusal::Transparency { feature }];
        let resources = "/ExtGState << /Alpha << /ca 0.5 >> /Stroke << /CA 0.5 >> \
             /Mode << /BM [/Multiply /Normal] >> /Mask << /SMask << /S /Alpha /G 5 0 R >> >> \
             /Plain << /ca 1 /BM /Normal /SMask /None >> >> \
             /XObject << /Im 6 0 R /Gr 7 0 R >> /Properties << /L 8 0 R >>";
        let objects = [
            stream("/Subtype /Form /BBox [0 0 1 1]", "f"),
            stream(
                "/Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceGray \
                 /SMask 9 0 R",
                "a",
            ),
            stream(
                "/Subtype /Form /BBox [0 0 1 1] /Group << /S /Transparency >>",
                "f",
            ),
            "<< /Type /OCG /Name (Layer) >>".to_owned(),
            stream(
                "/Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceGray",
                "a",
            ),
        ];
        let objects: Vec<&str> = objects.iter().map(String::as_str).collect();
        for (content, expected) in [
            ("/Plain gs f", vec![]),
            ("/Alpha gs f", transparent("ca")),
            ("/Stroke gs f", transparent("CA")),
            ("/Mode gs f", transparent("BM")),
            ("/Mask gs f", transparent("SMask")),
            ("/Im Do", transparent("SMask")),
            ("/Gr Do", transparent("Group")),
            ("/OC /L BDC f EMC", vec![ArchivalRefusal::OptionalContent]),
        ] {
            let source = page(content, resources, &objects);
            assert_eq!(refused(ArchivalPart::One, &source), expected, "{content}");
            assert_eq!(refused(ArchivalPart::Two, &source), [], "{content}");
        }
    }

    /// An image of sixteen bits a sample, which PDF 1.5 brought, is none of part
    /// 1's: as an object, in a form, and in the content.
    #[test]
    fn part_one_has_no_image_of_sixteen_bits() {
        let image = |bits: u32| {
            let space = "/Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray";
            stream(&format!("{space} /BitsPerComponent {bits}"), "ab")
        };
        let form = stream(
            "/Subtype /Form /BBox [0 0 1 1] /Resources << /XObject << /Im 5 0 R >> >>",
            "/Im Do",
        );
        let resources = "/XObject << /Im 5 0 R /Fm 6 0 R >>";
        for (content, bits) in [
            ("/Im Do", 16),
            ("/Fm Do", 16),
            ("/Im Do", 8),
            ("BI /W 1 /H 1 /CS /G /BPC 16 ID ab EI", 16),
            ("BI /BitsPerComponent 16 /W 1 /H 1 /CS /G ID ab EI", 16),
            ("BI /W 16 /H 1 /CS /G /BPC 8 ID abcdefghijklmnop EI", 8),
        ] {
            let source = page(content, resources, &[&image(bits), &form]);
            let deep = vec![ArchivalRefusal::SampleDepth { bits: 16 }];
            let expected = if bits > 8 { deep } else { Vec::new() };
            assert_eq!(refused(ArchivalPart::One, &source), expected, "{content}");
            assert_eq!(refused(ArchivalPart::Two, &source), [], "{content}");
        }
    }

    /// One page of one document is one form, by whatever names it is drawn,
    /// and what refuses it leaves nothing behind.
    #[test]
    fn a_page_is_written_once() {
        let source = page("1 0 0 rg 0 0 5 5 re f", "", &[]);
        let mut builder = DocumentBuilder::new();
        assert_eq!(
            builder.add_placed_page(b"A", &source, 0),
            Some((10.0, 10.0))
        );
        let written = builder.objects.len();
        assert_eq!(
            builder.add_placed_page(b"B", &source, 0),
            Some((10.0, 10.0))
        );
        assert_eq!(builder.objects.len(), written);
        assert_eq!(builder.add_placed_page(b"C", &source, 1), None);
        let mut builder = DocumentBuilder::archival(profile(ArchivalPart::Two));
        let before = builder.objects.len();
        assert_eq!(builder.add_placed_page(b"A", &source, 0), None);
        assert_eq!(builder.objects.len(), before);
    }

    /// What is copied keeps the numbers its document states, where they are
    /// stated more closely than the six decimals the builder states its own
    /// to: the page's box and the matrix that brings it to the origin, a table
    /// of its resources, an object they name, and a stream's dictionary.
    #[test]
    fn a_placed_page_keeps_its_numbers() {
        let source = page_with(
            "/CropBox [0.123456789012345 0.5 9.98765432109876 9] \
             /Resources << /ExtGState << /F << /FL 0.00048828125 >> >> \
             /ColorSpace << /C [/CalGray 5 0 R] >> /XObject << /Fm 6 0 R >> >>",
            "/F gs /Fm Do",
            &[
                "<< /WhitePoint [0.950455927051672 1 1.08905775075988] >>",
                &stream(
                    "/Subtype /Form /BBox [0 0 1 1] /Matrix [0.00048828125 0 0 0.00000000725 0 0]",
                    "f",
                ),
            ],
        );
        let mut builder = DocumentBuilder::new();
        let third = crate::ExtGState {
            stroke_alpha: Some(1.0 / 3.0),
            ..crate::ExtGState::default()
        };
        assert!(builder.add_ext_gstate(b"Third", &third));
        assert!(builder.add_placed_page(b"P", &source, 0).is_some());
        builder.add_page(10.0, 10.0, |page| {
            page.image(b"P", 0.0, 0.0, 10.0, 10.0);
        });
        let written = builder.finish();
        crate::written_support::authored("a placed page's numbers", written.clone());
        let written = String::from_utf8_lossy(&written);
        for kept in [
            "[0.123456789012345 0.5 9.98765432109876 9]",
            "[1 0 0 1 -0.123456789012345 -0.5]",
            "/FL 0.00048828125",
            "[0.950455927051672 1 1.08905775075988]",
            "[0.00048828125 0 0 0.00000000725 0 0]",
            // The builder's own.
            "/CA 0.333333>>",
        ] {
            assert!(written.contains(kept), "{kept} of {written}");
        }
    }
}
