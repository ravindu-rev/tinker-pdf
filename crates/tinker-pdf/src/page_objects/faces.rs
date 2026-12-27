//! The faces a text is shown in where the font of its run cannot show it
//! (`docs/design/page-objects.md`, "A character the run's font lacks"): those the
//! caller hands over, those the build carries, and, for what none of them draws, a
//! font of a name and no program, by which it is still there to be read.
//!
//! A font is worked out whole before anything is written: the codes its glyphs have,
//! how far each moves a pen and what a reader reads for it, under the number the
//! editor is going to give it. What is written of it is written last, with the
//! glyphs that were asked for and no other.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use tinker_pdf_cos::build::{Glyph, PlacedGlyph};
use tinker_pdf_cos::{CosDocument, DocumentBuilder, GraftMap, Name, ObjRef, Object, Resolve};
use tinker_pdf_font::encoding::glyph_name_for_char;
use tinker_pdf_font::{face_facts, Sfnt};
use tinker_pdf_shape::bidi::Level;
use tinker_pdf_shape::shape::Run;
use tinker_pdf_shape::unicode::{default_ignorable, Script};
use tinker_pdf_shape::{Orientation, Plans, Shaper};

use super::codes::{marks_nothing, Spelled};
use super::ObjectId;
use crate::embed::licence;
use crate::fallback::{carried, fallback_face_drawing, Asked};
use crate::font_metrics::in_standard_latin;
use crate::fonts::{effective, FontRequest};
use crate::resources::PageResources;
use crate::standard_faces::{base_font_name, standard_width, Face as Standard, Generic};
use crate::{DocumentEditor, FontMetrics, LeftReason};

/// What showing a text took that its caller may want to know of.
///
/// What to tell whoever wrote a word in a page's text, of the letters that look otherwise:
///
/// ```
/// use tinker_pdf::page_objects::{FaceWarning, ObjectId};
///
/// let told = |warning: &FaceWarning| match warning {
///     FaceWarning::Fallback { text, face, .. } => format!("“{text}” is in {face}."),
///     FaceWarning::NotDrawn { text, .. } => format!("“{text}” has no letters here."),
///     _ => format!("Look at {}.", warning.object()),
/// };
/// let object = ObjectId::from(2);
/// let warning = FaceWarning::NotDrawn { object: object.clone(), text: "ك".to_string() };
/// assert_eq!((told(&warning).as_str(), warning.object()), ("“ك” has no letters here.", &object));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FaceWarning {
    /// Some of a text is shown in another face than the rest of its run: the
    /// run's own font has no code or no glyph for it, nor has one of a
    /// paragraph's that would do.
    ///
    /// Remedy: hand in a font that has all of the text, where it is to look
    /// alike.
    Fallback {
        /// The run, as the page was read.
        object: ObjectId,
        /// What is shown so.
        text: String,
        /// The face, by its PostScript name.
        face: String,
    },
    /// Some of a text is there to be read, searched and copied, and no face at
    /// hand draws it: it is shown in a font no program of which is written, for
    /// which a reader draws what it has.
    ///
    /// Remedy: hand in a font that has the characters with
    /// `Document::with_fonts`, and make the edit again.
    NotDrawn {
        /// The run, as the page was read.
        object: ObjectId,
        /// What is shown so.
        text: String,
    },
}

impl FaceWarning {
    /// The run it is of.
    #[must_use]
    pub fn object(&self) -> &ObjectId {
        match self {
            FaceWarning::Fallback { object, .. } | FaceWarning::NotDrawn { object, .. } => object,
        }
    }
}

/// How a run's font looks, which says which of several faces is meant for it.
pub(super) struct Style {
    request: FontRequest,
    /// The character collection of its codes, by its registry and ordering.
    collection: Option<(String, String)>,
    /// The language of what the run shows.
    language: Option<String>,
    /// The program the build carries for a font that looks so.
    stand_in: OnceCell<Option<Arc<Vec<u8>>>>,
}

impl Style {
    /// Whether it is bold, and whether it is slanted.
    pub(super) fn looks(&self) -> (bool, bool) {
        (self.request.bold, self.request.italic)
    }

    /// That of the font `name` of `resources`, for a text in `language`.
    pub(super) fn of(resources: &PageResources, name: &[u8], language: Option<String>) -> Style {
        let mut request = resources.font_request(name).unwrap_or_default();
        let collection = request.character_collection.take();
        // What is asked for is a face for letters, whatever its own codes are.
        request.symbolic = false;
        Style {
            request,
            collection: collection.map(|of| (of.registry, of.ordering)),
            language,
            stand_in: OnceCell::new(),
        }
    }

    fn stand_in(&self) -> Option<&Arc<Vec<u8>>> {
        let stand_in = self.stand_in.get_or_init(|| {
            let provider = effective(None)?;
            provider.substitute(&self.request).or_else(|| {
                // One no text face stands in for by its name is asked for by its
                // look.
                let mut unnamed = self.request.clone();
                unnamed.base_font.clear();
                provider.substitute(&unnamed)
            })
        });
        stand_in.as_ref()
    }
}

/// A face glyphs are taken from, made ready.
pub(super) struct Face {
    pub(super) program: Arc<Vec<u8>>,
    pub(super) plans: Plans,
    /// Its PostScript name.
    pub(super) name: String,
    /// The font it is written as, where nothing is shown in it yet.
    unused: Cell<Option<Box<DocumentBuilder>>>,
    /// Whether its licence has it embedded, but only whole (9.9.1).
    whole: bool,
    /// Whether it has another glyph for a character down a column than along a line, once
    /// asked.
    down: RefCell<HashMap<char, bool>>,
}

/// The name a font is registered under in the document it is made in.
const FONT: &[u8] = b"F";

impl Face {
    /// Whether it has a glyph for `character`.
    pub(super) fn has(&self, character: char) -> bool {
        let sfnt = Sfnt::parse(&self.program);
        let glyph = sfnt.and_then(|sfnt| sfnt.glyph_for_char(character));
        glyph.is_some_and(|glyph| glyph != 0)
    }

    /// Whether it draws `character` by another glyph down a column than along a line.
    fn goes_down(&self, character: char) -> bool {
        if let Some(goes_down) = self.down.borrow().get(&character) {
            return *goes_down;
        }
        let shaped = || {
            let sfnt = Sfnt::parse(&self.program)?;
            let shaper = Shaper::new(&sfnt).with_plans(&self.plans);
            let text = character.to_string();
            let drawn = |script, orientation| -> Vec<u16> {
                let run = Run {
                    text: 0..text.len(),
                    script,
                    level: Level::LTR,
                    orientation,
                };
                let shaped = shaper.shape(&text, &run);
                shaped.glyphs().iter().map(|glyph| glyph.glyph).collect()
            };
            // It is of the script of what stands beside it.
            let mut scripts = [Script::Common, Script::Han, Script::Hiragana].into_iter();
            Some(scripts.any(|script| {
                drawn(script, Orientation::Upright) != drawn(script, Orientation::Horizontal)
            }))
        };
        let goes_down = shaped().unwrap_or_default();
        self.down.borrow_mut().insert(character, goes_down);
        goes_down
    }

    /// `None` for a program no text is shaped by, for one a composite font is not
    /// made over, and for one its licence keeps out of a document.
    fn of(program: Arc<Vec<u8>>) -> Option<Face> {
        let facts = face_facts(&program).unwrap_or_default();
        let whole = match licence(facts.fs_type) {
            Ok(()) => false,
            Err(LeftReason::SubsettingForbidden) => true,
            Err(_) => return None,
        };
        let name = {
            let sfnt = Sfnt::parse(&program)?;
            let named = [6, 4, 1].into_iter().find_map(|id| sfnt.name(id));
            base_font_name(&named.unwrap_or_default())
        };
        let mut face = Face {
            program,
            plans: Plans::new(),
            name: String::from_utf8_lossy(&name).into_owned(),
            unused: Cell::new(None),
            whole,
            down: RefCell::default(),
        };
        face.unused = Cell::new(Some(face.font()?));
        Some(face)
    }

    /// A document with nothing in it but a composite font over the program.
    fn font(&self) -> Option<Box<DocumentBuilder>> {
        let mut builder = Box::new(DocumentBuilder::new());
        builder.set_subset_fonts(!self.whole);
        let made = builder.add_cid_font(FONT, self.name.as_bytes(), &self.program);
        made.then_some(builder)
    }
}

/// Which face one is, whatever asks for it.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Which {
    /// One the caller handed over, by its place among them.
    Host(usize),
    /// One the build carries, by where its program is.
    Carried(*const Vec<u8>),
}

/// A face the caller handed over.
struct Host {
    face: FontMetrics,
    /// Whether it is bold and whether it slants, once asked.
    look: OnceCell<(bool, bool)>,
}

/// A face that was asked for: made ready where it can be, beside the program of
/// one the build carries, which is held so that no other's stands where it does.
type Ready = (Option<Arc<Vec<u8>>>, Option<Rc<Face>>);

/// The faces at hand for one list of edits, and the fonts made of them.
#[derive(Default)]
pub(super) struct Faces {
    host: Vec<Host>,
    ready: RefCell<HashMap<Which, Ready>>,
    /// Whether a program the build carries has a glyph for a character.
    has: RefCell<HashMap<(*const Vec<u8>, char), bool>>,
    fonts: RefCell<Vec<NewFont>>,
    warnings: RefCell<Vec<FaceWarning>>,
}

/// A font to be written.
struct NewFont {
    /// The object it is to be.
    object: ObjRef,
    vertical: bool,
    holds: Holds,
}

/// How a glyph goes down a column (9.7.4.3), in thousandths of an em: its
/// displacement, and its position vector.
pub(super) type Down = [i64; 3];

enum Holds {
    /// Glyphs of a face, by the codes a composite font over it has for them.
    Glyphs {
        face: Rc<Face>,
        builder: Box<DocumentBuilder>,
        /// The code of each glyph shown, and how far it moves a pen along a line.
        shown: BTreeMap<u16, (u16, f64)>,
        /// The codes of those that do not go down a column as every CID does
        /// unasked, and how they do.
        columns: BTreeMap<u16, Down>,
    },
    /// Characters by their names, from code 33 on, and a space at 32, which is
    /// the one word spacing moves (9.3.3).
    Names { like: Standard, of: Vec<char> },
}

/// How many characters a font of names has besides the space.
const NAMES: usize = 0xFF - 32;

/// A glyph asked for of a font to be written.
pub(super) struct Wanted {
    pub(super) id: u16,
    /// What it is to read as, where nothing has been said of it yet; `None` for
    /// one that stands for nothing.
    pub(super) says: Option<String>,
    /// How it goes down, in a font that writes down a column.
    pub(super) down: Option<Down>,
}

/// A glyph of a font to be written.
pub(super) struct Lent {
    pub(super) code: Spelled,
    /// How far it moves a reader's pen, in thousandths of an em: along a line, or
    /// up a column, and so below nothing.
    pub(super) width: f64,
}

impl Faces {
    /// `host`, before any the build carries.
    pub(super) fn of(host: &[FontMetrics]) -> Faces {
        let host = host.iter().map(|face| Host {
            face: face.clone(),
            look: OnceCell::new(),
        });
        Faces {
            host: host.collect(),
            ..Faces::default()
        }
    }

    /// The faces the caller handed over.
    pub(super) fn host(&self) -> impl Iterator<Item = &FontMetrics> {
        self.host.iter().map(|host| &host.face)
    }

    /// The first face at hand that draws all of the `length` characters at `at` in
    /// `run`: of the ones handed over one as heavy and as upright as `style`, or
    /// any; then the ones the build carries for a font like it and for the script.
    /// Where it is to go `down` a column, one that has a glyph of its own for that.
    pub(super) fn drawing(
        &self,
        run: &[char],
        at: usize,
        length: usize,
        style: &Style,
        down: bool,
    ) -> Option<Rc<Face>> {
        let cluster = run.get(at..at.checked_add(length)?)?;
        // What draws nothing asks nothing of a face.
        let seen = |c: &char| !default_ignorable(*c);
        let first = at + cluster.iter().position(seen)?;
        let seen: Vec<char> = cluster.iter().copied().filter(seen).collect();
        let wanted = (style.request.bold, style.request.italic);
        let goes = |face: &Rc<Face>| !down || seen.iter().any(|c| face.goes_down(*c));
        let host = |alike: bool| {
            let mut host = self.host.iter().enumerate();
            host.find_map(|(place, host)| {
                let is = || *host.look.get_or_init(|| host.face.bold_and_italic()) == wanted;
                let draws = seen.iter().all(|c| draws(&host.face, *c));
                let program = || Some(Arc::new(host.face.sfnt()?.into_owned()));
                let is = draws && (!alike || is());
                is.then(|| self.ready(Which::Host(place), program))
                    .flatten()
                    .filter(goes)
            })
        };
        let host = host(true).or_else(|| host(false));
        host.or_else(|| {
            let program = style.stand_in()?;
            let has = self.has(program, &seen);
            has.then(|| self.of_build(program)).flatten().filter(goes)
        })
        .or_else(|| {
            let marks = seen.get(1..).unwrap_or_default();
            let collection = style.collection.as_ref();
            let asked = Asked {
                language: style.language.as_deref(),
                collection: collection.map(|(registry, ordering)| (&**registry, &**ordering)),
            };
            let family = fallback_face_drawing(run, first, marks, asked, carried())?;
            let face = self.of_build(carried().face(carried().slot(family)?)?.program());
            face.filter(goes)
        })
    }

    /// Whether `program`, one the build carries, has a glyph for each of
    /// `characters`.
    fn has(&self, program: &Arc<Vec<u8>>, characters: &[char]) -> bool {
        let mut has = self.has.borrow_mut();
        let key = |c: &char| (Arc::as_ptr(program), *c);
        if !characters.iter().all(|c| has.contains_key(&key(c))) {
            let sfnt = Sfnt::parse(program);
            for c in characters {
                let glyph = sfnt.as_ref().and_then(|sfnt| sfnt.glyph_for_char(*c));
                has.insert(key(c), glyph.is_some_and(|glyph| glyph != 0));
            }
        }
        characters.iter().all(|c| has.get(&key(c)) == Some(&true))
    }

    fn of_build(&self, program: &Arc<Vec<u8>>) -> Option<Rc<Face>> {
        let which = Which::Carried(Arc::as_ptr(program));
        self.ready(which, || Some(Arc::clone(program)))
    }

    fn ready(
        &self,
        which: Which,
        program: impl FnOnce() -> Option<Arc<Vec<u8>>>,
    ) -> Option<Rc<Face>> {
        let mut ready = self.ready.borrow_mut();
        let (_, face) = ready.entry(which).or_insert_with(|| {
            let program = program();
            let face = program.clone().and_then(Face::of).map(Rc::new);
            (program, face)
        });
        face.clone()
    }

    /// The font glyphs of `face` are shown in, `vertical`ly or not, by its place;
    /// a new one is to be the object `object` hands out.
    pub(super) fn font(
        &self,
        face: &Rc<Face>,
        vertical: bool,
        object: impl FnOnce() -> ObjRef,
    ) -> Option<usize> {
        let mut fonts = self.fonts.borrow_mut();
        let is = |font: &NewFont| match &font.holds {
            Holds::Glyphs { face: of, .. } => Rc::ptr_eq(of, face) && font.vertical == vertical,
            Holds::Names { .. } => false,
        };
        if let Some(place) = fonts.iter().position(is) {
            return Some(place);
        }
        let builder = face.unused.take().or_else(|| face.font())?;
        fonts.push(NewFont {
            object: object(),
            vertical,
            holds: Holds::Glyphs {
                face: Rc::clone(face),
                builder,
                shown: BTreeMap::new(),
                columns: BTreeMap::new(),
            },
        });
        Some(fonts.len() - 1)
    }

    /// The codes `wanted` have in the font at `font`, one after another; `None`
    /// where it is none of a face's glyphs.
    pub(super) fn lend(&self, font: usize, wanted: &[Wanted]) -> Option<Vec<Lent>> {
        let mut fonts = self.fonts.borrow_mut();
        let Holds::Glyphs {
            builder,
            shown,
            columns,
            ..
        } = &mut fonts.get_mut(font)?.holds
        else {
            return None;
        };
        let new = wanted.iter().map(|glyph| glyph.id);
        let new: BTreeSet<u16> = new.filter(|id| !shown.contains_key(id)).collect();
        if !new.is_empty() {
            let new = new.into_iter().map(|id| Glyph { id, text: "" });
            let new: Vec<Glyph<'_>> = new.collect();
            for (glyph, read) in new.iter().zip(builder.glyph_readings(FONT, &new)?) {
                let code = <[u8; 2]>::try_from(read.code).ok()?;
                shown.insert(glyph.id, (u16::from_be_bytes(code), read.width));
            }
        }
        let lent = wanted.iter().map(|glyph| {
            let (code, width) = *shown.get(&glyph.id)?;
            let reads = match &glyph.says {
                Some(says) => builder.decide_glyph_text(FONT, glyph.id, says)?,
                None => String::new(),
            };
            let width = glyph.down.map_or(width, |down| {
                // What `/DW2` says where a font has none.
                let [displacement, across, up] = down;
                if (displacement, up) != (-1000, 880) || across as f64 * 2.0 != width {
                    columns.insert(code, down);
                }
                displacement as f64
            });
            Some(Lent {
                code: Spelled {
                    code: u32::from(code),
                    bytes: code.to_be_bytes().to_vec(),
                    reads,
                },
                width,
            })
        });
        lent.collect()
    }

    /// The font and the code that show `character` by its name alone, in one a
    /// reader is to draw as it would `style`; a new one is to be the object
    /// `object` hands out.
    pub(super) fn name(
        &self,
        character: char,
        style: &Style,
        object: impl FnOnce() -> ObjRef,
    ) -> (usize, Lent) {
        let request = &style.request;
        let like = Standard {
            generic: match (request.fixed_pitch, request.serif) {
                (true, _) => Generic::Monospace,
                (false, true) => Generic::Serif,
                (false, false) => Generic::SansSerif,
            },
            bold: request.bold,
            italic: request.italic,
        };
        let mut fonts = self.fonts.borrow_mut();
        let is_space = character == ' ';
        let holds = |font: &NewFont, takes: &dyn Fn(&[char]) -> bool| match &font.holds {
            Holds::Names { like: is, of } => *is == like && takes(of),
            Holds::Glyphs { .. } => false,
        };
        // Where it has a code already, or the first with a code left.
        let has = |of: &[char]| is_space || of.contains(&character);
        let place = fonts.iter().position(|font| holds(font, &has));
        let place = place.or_else(|| {
            let room = |of: &[char]| of.len() < NAMES;
            fonts.iter().position(|font| holds(font, &room))
        });
        let place = place.unwrap_or_else(|| {
            fonts.push(NewFont {
                object: object(),
                vertical: false,
                holds: Holds::Names {
                    like,
                    of: Vec::new(),
                },
            });
            fonts.len() - 1
        });
        let mut code = 32u8;
        let font = fonts.get_mut(place).filter(|_| !is_space);
        if let Some(Holds::Names { of, .. }) = font.map(|font| &mut font.holds) {
            let at = of.iter().position(|c| *c == character);
            let at = at.unwrap_or_else(|| {
                of.push(character);
                of.len() - 1
            });
            code = u8::try_from(at + 33).unwrap_or(u8::MAX);
        }
        let lent = Lent {
            code: Spelled {
                code: u32::from(code),
                bytes: vec![code],
                reads: character.to_string(),
            },
            width: f64::from(width(like, character)),
        };
        (place, lent)
    }

    /// The object the font at `font` is to be.
    pub(super) fn object(&self, font: usize) -> Option<ObjRef> {
        self.fonts.borrow().get(font).map(|font| font.object)
    }

    pub(super) fn warn(&self, warning: FaceWarning) {
        self.warnings.borrow_mut().push(warning);
    }

    /// Everything told of so far, in the order the page draws what it is of.
    pub(super) fn warnings(&self) -> Vec<FaceWarning> {
        let mut warnings = self.warnings.take();
        crate::sort::by_key(&mut warnings, |warning| warning.object().clone());
        warnings
    }

    /// The fonts something is shown in, made.
    pub(super) fn made(&self) -> Vec<MadeFont> {
        let fonts = self.fonts.take().into_iter();
        let made = fonts.filter_map(|font| {
            let made = font.made();
            debug_assert!(made.is_some(), "what a builder writes is read back");
            made
        });
        made.collect()
    }
}

/// How wide a reader has `character` in a standard face it has no program of.
fn width(like: Standard, character: char) -> u16 {
    standard_width(like, character).round().clamp(0.0, 65535.0) as u16
}

/// How many ems of any other font one of a font is whose characters move the pen as
/// far as `advances` says, in ems of its own: one, but for one that draws its letters
/// at some other size than it is selected at, as the procedures of a Type 3 font may
/// (9.6.5). A face the build has no program of stands for all others.
pub(super) fn em_of(advances: impl Iterator<Item = (char, f64)>) -> f64 {
    let like = Standard {
        generic: Generic::SansSerif,
        bold: false,
        italic: false,
    };
    let letters = advances.filter(|(c, advance)| in_standard_latin(*c) && *advance != 0.0);
    let (has, usual) = letters.fold((0.0, 0.0), |(has, usual), (c, advance)| {
        let of = f64::from(width(like, c)) / 1000.0;
        (has + advance.abs(), usual + of)
    });
    // Letters are wide and narrow, but no em is twice another.
    match has / usual {
        times if times.is_finite() && !(0.5..=2.0).contains(&times) => times,
        _ => 1.0,
    }
}

/// A font made, and not yet in the document it is for.
pub(super) struct MadeFont {
    /// The object it is to be there.
    pub(super) object: ObjRef,
    /// The document it was made in, and its object there.
    source: Arc<CosDocument>,
    font: ObjRef,
    /// How its glyphs go down a column, where they do.
    columns: Option<BTreeMap<u16, Down>>,
    /// The texts of its codes, where its encoding is all that says them.
    texts: BTreeMap<u32, String>,
}

impl NewFont {
    fn made(self) -> Option<MadeFont> {
        let mut texts = BTreeMap::new();
        let (mut builder, content, columns) = match self.holds {
            Holds::Glyphs {
                mut builder,
                shown,
                columns,
                ..
            } => {
                // A glyph is kept, and its width said, where a run shows it.
                let glyphs = shown.keys().map(|id| PlacedGlyph {
                    glyph: Glyph { id: *id, text: "" },
                    x: 0.0,
                    rise: 0.0,
                });
                let glyphs: Vec<PlacedGlyph<'_>> = glyphs.collect();
                let mut content = Vec::new();
                let place = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
                if !builder.glyph_run(&mut content, FONT, 1.0, place, &glyphs) {
                    return None;
                }
                (builder, content, self.vertical.then_some(columns))
            }
            Holds::Names { like, of } => {
                let of = || std::iter::once(' ').chain(of.iter().copied());
                let named = |c: char| {
                    // The Adobe Glyph List's own spelling of any character at all.
                    let named = glyph_name_for_char(c);
                    named.unwrap_or_else(|| format!("u{:04X}", u32::from(c)))
                };
                let names: Vec<String> = of().map(named).collect();
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                let widths: Vec<u16> = of().map(|c| width(like, c)).collect();
                texts.extend((32..).zip(of().map(String::from)));
                let mut builder = Box::new(DocumentBuilder::new());
                if !builder.add_named_font(FONT, like.base_font(), 32, &names, &widths) {
                    return None;
                }
                (builder, Vec::new(), None)
            }
        };
        builder.add_page(1.0, 1.0, |page| page.raw(&content));
        let source = Arc::new(CosDocument::open(builder.finish()).ok()?);
        let made = DocumentEditor::new(Arc::clone(&source));
        let resources = made.page_resources(made.page_ref(0)?)?;
        let fonts = made.resolve_key(&resources, Name::FONT);
        let font = fonts.as_dict()?.get(made.intern(FONT))?.as_objref()?;
        Some(MadeFont {
            object: self.object,
            source,
            font,
            columns,
            texts,
        })
    }
}

impl MadeFont {
    /// Writes it as the object it is to be, which `editor` has given out.
    pub(super) fn write(&self, editor: &mut DocumentEditor) {
        let mut map = GraftMap::new(Arc::clone(&self.source));
        let written = editor.graft_as(&mut map, self.font, self.object);
        debug_assert!(written, "a new map has nothing for a font");
        if !self.texts.is_empty() {
            // 9.10.2 has a reader know the names of the standard sets, and not
            // every character's.
            let added = editor.add_to_unicode(self.object, &self.texts);
            debug_assert!(added.is_ok(), "a font of names takes a text for each code");
        }
        if let Some(columns) = &self.columns {
            self.goes_down(editor, columns);
        }
    }

    /// Has it write down a column, `columns` how the glyphs of these codes go down
    /// one (9.7.4.3).
    fn goes_down(&self, editor: &mut DocumentEditor, columns: &BTreeMap<u16, Down>) {
        let Some(Object::Dict(mut font)) = editor.get(self.object) else {
            return;
        };
        let vertical = Object::Name(editor.intern(b"Identity-V"));
        font.insert(editor.intern(b"Encoding"), vertical);
        let descendants = font.get(Name::DESCENDANT_FONTS).cloned();
        editor.put_stated(self.object, Object::Dict(font));
        let descendant = descendants.as_ref().and_then(Object::as_array);
        let descendant = descendant.and_then(|of| of.first()?.as_objref());
        let Some(descendant) = descendant.filter(|_| !columns.is_empty()) else {
            return;
        };
        let Some(Object::Dict(mut dict)) = editor.get(descendant) else {
            return;
        };
        let metrics = columns.iter().flat_map(|(code, metrics)| {
            let each = metrics.iter().map(|number| Object::Int(*number)).collect();
            [Object::Int(i64::from(*code)), Object::Array(each)]
        });
        dict.insert(editor.intern(b"W2"), Object::Array(metrics.collect()));
        editor.put_stated(descendant, Object::Dict(dict));
    }
}

/// Whether `face` has a glyph for `character`, and one that marks something where
/// there is something to see.
fn draws(face: &FontMetrics, character: char) -> bool {
    let glyph = face.glyph_for_char(character);
    glyph.is_some_and(|glyph| {
        let marks = || {
            let marked = face.glyph_box(glyph);
            marked.is_some_and(|marked| marked.x0 != marked.x1 || marked.y0 != marked.y1)
        };
        marks_nothing(character) || marks()
    })
}
