//! The pages an annotated content text is ([`crate::build_text`]), built.
//!
//! Feature documentation: `docs/features/creation.md`, *Pages from text*.
//!
//! The names a text gives are its own: a font or an image is among the
//! resources of the pages whose operators name it, over whatever the document
//! has under that name, and of no other page. The document holds each font and
//! each image once, however many names and pages it has.

use core::fmt;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use tinker_pdf_font::container::{face_program, MAX_UNPACKED_FACE};
use tinker_pdf_font::{face_facts, type1_to_cff, Type1};

use super::cjk::CjkFont;
use super::{
    name_font, without_instance, ArchivalRefusal, Codes, DocumentBuilder, FontProgram, ObjRef,
};
use crate::build_text::{
    error_in, read, Category, ContentTextError, ContentTextProblem, Directive, Fault, FontSource,
    Section,
};
use crate::font::CharacterCollection;
use crate::limits::MAX_DICT_ENTRIES;
use crate::picture_file::{Picture, PictureError, PictureFile};

/// The caller's files, by the names a text has for them.
type Files<'a> = dyn FnMut(&str) -> Result<Vec<u8>, String> + 'a;

/// A font read and not yet a font of the document.
enum FontRead {
    Standard(&'static str),
    /// Shown by characters of one byte: the name it is embedded under, and its
    /// program.
    Simple(Vec<u8>, Vec<u8>),
    /// Shown by its glyphs' numbers.
    Composite(Vec<u8>, Arc<[u8]>),
    Cjk(CjkFont),
}

impl DocumentBuilder {
    /// Adds the pages an annotated content text is, and answers how many they
    /// are: content-stream operators as they are typed, and in comments that
    /// begin with `%@` the media box and the rotation of a page and the fonts
    /// and images its operators name.
    ///
    /// ```text
    /// %@media 0 0 595 842
    /// %@font /Body (Serif.ttf)
    /// %@page
    /// BT /Body 12 Tf 72 720 Td (The first page.) Tj ET
    /// %@page
    /// %@image /Photo (photo.jpg)
    /// q 300 0 0 200 72 500 cm /Photo Do Q
    /// ```
    ///
    /// `docs/features/creation.md`, *Pages from text*, states each directive.
    /// `files` gives the bytes of a file by the name the text has for it, or
    /// says why it cannot: which files a text may name is the caller's to
    /// decide.
    ///
    /// A page is what the same content gives through
    /// [`DocumentBuilder::begin_page`] and [`super::PageBuilder::raw`] after
    /// the same fonts and images were registered. A name is the text's own: it
    /// stands for what the text says on the text's pages, over a resource of
    /// the document's by that name, and is not known to the pages added after.
    /// The operators may also name whatever the document has.
    ///
    /// A text of two pages that names no file, the second of them turned:
    ///
    /// ```
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder};
    /// let text = b"%@media 0 0 200 100
    /// %@font /Body /Times-Roman
    /// %@page
    /// BT /Body 12 Tf 20 40 Td (The first page.) Tj ET
    /// %@page
    /// %@rotate 90
    /// 20 20 160 60 re S
    /// ";
    /// let mut builder = DocumentBuilder::new();
    /// let added = builder.add_content_text(text, |file| Err(format!("{file} is not at hand")))?;
    /// assert_eq!(added, 2);
    ///
    /// let doc = CosDocument::open(builder.finish())?;
    /// let second = pages::at(&doc, 1).ok_or("no page")?;
    /// assert_eq!((second.rotation, second.size()), (90, (100.0, 200.0)));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`ContentTextError`], with the line, for anything whoever draws the
    /// page would pass over or mend, and for a font or an image the document
    /// cannot be given. Nothing of the text is then in the document.
    pub fn add_content_text<E: fmt::Display>(
        &mut self,
        text: &[u8],
        mut files: impl FnMut(&str) -> Result<Vec<u8>, E>,
    ) -> Result<usize, ContentTextError> {
        let mut files = |file: &str| files(file).map_err(|error| error.to_string());
        self.build_text(text, &mut files)
            .map_err(|fault| error_in(text, fault))
    }

    /// [`DocumentBuilder::add_content_text`] of a text with the files it names
    /// beside it, each by the name the text has for it: for a caller that has
    /// them at hand, and for one that cannot hand a function over
    /// (`docs/design/bindings-write.md`, *Closures*).
    ///
    /// A page with a picture, and the same text without the file that it names:
    ///
    /// ```
    /// # use tinker_pdf_cos::DocumentBuilder;
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/picture.png");
    /// # let picture = std::fs::read(path)?;
    /// let text = b"%@media 0 0 200 100
    /// %@image /Photo (photo.png)
    /// q 160 0 0 60 20 20 cm /Photo Do Q
    /// ";
    /// let files = [("photo.png".to_string(), picture)];
    /// let mut builder = DocumentBuilder::new();
    /// assert_eq!(builder.add_content_text_with(text, &files)?, 1);
    /// assert!(builder.add_content_text_with(text, &[]).is_err());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// As [`DocumentBuilder::add_content_text`]; a name none of `files` has is
    /// a file the caller cannot give.
    pub fn add_content_text_with(
        &mut self,
        text: &[u8],
        files: &[(String, Vec<u8>)],
    ) -> Result<usize, ContentTextError> {
        self.add_content_text(text, |name| {
            let found = files.iter().find(|(own, _)| own == name);
            found
                .map(|(_, bytes)| bytes.clone())
                .ok_or("no file of that name was given")
        })
    }

    fn build_text(&mut self, text: &[u8], files: &mut Files<'_>) -> Result<usize, Fault> {
        let sections = read(text)?;
        self.hold_to_names(&sections)?;

        // Everything that can fail, before anything is the document's.
        let (mut fonts, mut images) = (BTreeMap::new(), BTreeMap::new());
        for (at, directive) in sections.iter().flat_map(|section| &section.directives) {
            let refused = match directive {
                Directive::Font(resource, source) if !fonts.contains_key(source) => {
                    let font = font_of(source, files).map_err(|problem| (*at, problem))?;
                    let embedded = matches!(font, FontRead::Simple(..) | FontRead::Composite(..));
                    fonts.insert(source, font);
                    (self.profile.is_some() && !embedded).then(|| ArchivalRefusal::UnembeddedFont {
                        resource: resource.clone(),
                    })
                }
                Directive::Image(_, file) if !images.contains_key(file.as_str()) => {
                    let image = image_of(file, files).map_err(|problem| (*at, problem))?;
                    match self.image_object(&image.image()) {
                        Ok(Some(image)) => {
                            images.insert(file.as_str(), image);
                            None
                        }
                        Ok(None) => {
                            return Err((*at, unread_image(file, &PictureError::Damaged)));
                        }
                        Err(refusal) => Some(refusal),
                    }
                }
                _ => None,
            };
            if let Some(refusal) = refused {
                self.refuse(refusal.clone());
                return Err((*at, ContentTextProblem::Refused(refusal)));
            }
        }

        let (mut held_fonts, mut held_images) = (BTreeMap::new(), BTreeMap::new());
        let (mut media, mut rotation) = ([0.0; 4], 0);
        let (mut font_names, mut image_names) = (BTreeMap::new(), BTreeMap::new());
        let mut pages = 0;
        for section in &sections {
            for (_, directive) in &section.directives {
                match directive {
                    Directive::Media(corners) => media = *corners,
                    Directive::Rotate(degrees) => rotation = *degrees,
                    Directive::Font(resource, source) => {
                        font_names.insert(resource, source);
                    }
                    Directive::Image(resource, file) => {
                        image_names.insert(resource, file.as_str());
                    }
                }
            }
            if !section.page {
                continue;
            }
            let [x0, y0, x1, y1] = media;
            let mut page = self.begin_page(x1 - x0, y1 - y0);
            page.set_media_box(x0, y0, x1, y1);
            page.set_rotation(rotation);
            for (category, resource) in section.names.keys() {
                match category {
                    Category::Font => {
                        let Some(source) = font_names.get(resource) else {
                            continue;
                        };
                        if let Some(font) = fonts.remove(source) {
                            let font = self.hold_font(font, resource);
                            held_fonts.insert(*source, font);
                        }
                        if let Some(Some((font, codes))) = held_fonts.get(source) {
                            let named = (&mut page.resources, &mut page.composite);
                            name_font(named, resource, *font, codes.clone());
                        }
                    }
                    Category::XObject => {
                        let Some(file) = image_names.get(resource) else {
                            continue;
                        };
                        if let Some(image) = images.remove(file) {
                            let image = self.hold_image(image);
                            held_images.insert(*file, image);
                        }
                        if let Some(image) = held_images.get(file) {
                            // A form's name wins over an image's.
                            page.resources.forms.retain(|(name, _)| name != resource);
                            page.resources.images.push((resource.clone(), *image));
                        }
                    }
                    _ => {}
                }
            }
            page.raw(&section.content);
            self.push_page(page);
            pages += 1;
        }
        Ok(pages)
    }

    /// Holds each page of a text to having a media box, and its operators to
    /// naming nothing but what its directives and the document give, and no
    /// more of that than a dictionary is read to.
    fn hold_to_names(&self, sections: &[Section]) -> Result<(), Fault> {
        let held = self.names();
        let mut media = false;
        let mut given = BTreeSet::new();
        for section in sections {
            for (_, directive) in &section.directives {
                match directive {
                    Directive::Media(_) => media = true,
                    Directive::Rotate(_) => {}
                    Directive::Font(resource, _) => {
                        given.insert((Category::Font, resource.as_slice()));
                    }
                    Directive::Image(resource, _) => {
                        given.insert((Category::XObject, resource.as_slice()));
                    }
                }
            }
            if !section.page {
                continue;
            }
            if !media {
                return Err((section.at, ContentTextProblem::NoMediaBox));
            }
            // The names it adds to those of the document, and where each is
            // first.
            let mut added = Vec::new();
            for ((category, resource), at) in &section.names {
                let name = (*category, resource.as_slice());
                if !held.contains(&name) {
                    added.push((*at, name, given.contains(&name)));
                }
            }
            crate::sort::by_key(&mut added, |(at, ..)| *at);
            let mut dictionaries = BTreeMap::new();
            for (at, (category, resource), given) in added {
                if !given {
                    let problem = ContentTextProblem::UnknownResource {
                        category: category.key(),
                        name: String::from_utf8_lossy(resource).into_owned(),
                    };
                    return Err((at, problem));
                }
                let names = dictionaries.entry(category).or_insert_with(|| {
                    let of_document = held.iter().filter(|(held, _)| *held == category);
                    of_document.count()
                });
                *names += 1;
                if *names > MAX_DICT_ENTRIES {
                    let category = category.key();
                    return Err((at, ContentTextProblem::TooManyResources { category }));
                }
            }
        }
        Ok(())
    }

    /// The resources a page begun now has, by their names.
    fn names(&self) -> BTreeSet<(Category, &[u8])> {
        let resources = &self.resources;
        let named = [
            (Category::Font, &resources.fonts),
            (Category::XObject, &resources.images),
            (Category::XObject, &resources.forms),
            (Category::ExtGState, &resources.ext_gstates),
            (Category::Shading, &resources.shadings),
            (Category::ColorSpace, &resources.color_spaces),
            (Category::Pattern, &resources.patterns),
            (Category::Properties, &resources.properties),
        ];
        crate::sort::set(named.into_iter().flat_map(|(category, resources)| {
            let names = resources.iter();
            names.map(move |(name, _)| (category, name.as_slice()))
        }))
    }

    /// `font` as a font of the document: the one there is where there is one
    /// already, and otherwise a new one, which a report calls `resource`.
    fn hold_font(&mut self, font: FontRead, resource: &[u8]) -> Option<(ObjRef, Option<Codes>)> {
        match font {
            FontRead::Standard(name) => Some((self.base_font(name.as_bytes()), None)),
            FontRead::Cjk(font) => Some((self.held_cjk(&font, resource), None)),
            FontRead::Simple(name, program) => {
                let held = self
                    .embedded
                    .iter()
                    .find(|held| held.program == program && held.base_font == name)
                    .map(|held| held.font_ref);
                let font = held.or_else(|| self.embed_font(resource, &name, program))?;
                Some((font, None))
            }
            FontRead::Composite(name, program) => {
                let held = self
                    .cid_fonts
                    .iter()
                    .find(|held| held.program == program)
                    .map(|held| (held.font_ref, held.codes.clone()));
                let (font, codes) =
                    held.or_else(|| self.embed_cid_font(resource, &name, program, true))?;
                Some((font, Some(codes)))
            }
        }
    }
}

/// Reads the font `source` names.
fn font_of(source: &FontSource, files: &mut Files<'_>) -> Result<FontRead, ContentTextProblem> {
    match source {
        FontSource::Standard(name) => Ok(FontRead::Standard(name)),
        FontSource::File { file, face, glyphs } => {
            let bytes = file_of(file, files)?;
            program_of(bytes, *face, *glyphs).map_err(|reason| ContentTextProblem::Font {
                font: file.clone(),
                reason,
            })
        }
        FontSource::Cjk {
            name,
            ordering,
            supplement,
            serifs,
        } => {
            let collection = CharacterCollection {
                registry: "Adobe".to_owned(),
                ordering: ordering.clone(),
                supplement: Some(*supplement),
            };
            match CjkFont::new(name, &collection) {
                Ok(font) if *serifs => Ok(FontRead::Cjk(font.with_serifs())),
                Ok(font) => Ok(FontRead::Cjk(font)),
                Err(error) => Err(ContentTextProblem::Font {
                    font: name.clone(),
                    reason: error.to_string(),
                }),
            }
        }
    }
}

/// Face `face` of a font file as a font to be embedded, or why it is none.
fn program_of(bytes: Vec<u8>, face: u32, glyphs: bool) -> Result<FontRead, String> {
    let mut program =
        face_program(bytes, face, MAX_UNPACKED_FACE).map_err(|refusal| refusal.to_string())?;
    if FontProgram::parse(&program).is_none() && Type1::parse(&program).is_some() {
        let converted = type1_to_cff(&program).map_err(|refusal| refusal.to_string())?;
        program = converted.program;
    }
    let program = without_instance(&program)
        .ok_or_else(|| "its outlines vary, and do not read as they are by default".to_owned())?;
    let codes = FontProgram::parse(&program).map(|kind| kind.codes());
    let name = face_facts(&program).unwrap_or_default().base_font(&program);
    match codes {
        None => Err("no reader takes the bytes as a font program".to_owned()),
        Some(_) if !glyphs => Ok(FontRead::Simple(name, program)),
        Some(Some(_)) => Ok(FontRead::Composite(name, program.into())),
        Some(None) => Err("two of its glyphs have one number".to_owned()),
    }
}

/// Reads the image in `file`, which is the first picture of one that has more.
fn image_of(file: &str, files: &mut Files<'_>) -> Result<Picture, ContentTextProblem> {
    let bytes = file_of(file, files)?;
    let picture = PictureFile::read(&bytes).and_then(|held| held.picture(0));
    picture.map_err(|error| unread_image(file, &error))
}

fn unread_image(file: &str, error: &PictureError) -> ContentTextProblem {
    ContentTextProblem::Image {
        file: file.to_owned(),
        reason: error.to_string(),
    }
}

fn file_of(file: &str, files: &mut Files<'_>) -> Result<Vec<u8>, ContentTextProblem> {
    files(file).map_err(|reason| ContentTextProblem::File {
        file: file.to_owned(),
        reason,
    })
}
