//! What the fonts of a document gain by a list of edits
//! (`docs/design/text-editing.md`, "The font a word is set in"): the glyphs their
//! programs lack, out of the faces those were cut from, and codes for the glyphs that
//! have none.
//!
//! A gain is worked out whole before anything is written. One that cannot be had, of a
//! program that is not built again or a font that says no more, is found out while the
//! list can still be planned without it.

use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use tinker_pdf_cos::font::{self, Font};
use tinker_pdf_cos::{Dict, FontKind, Name, ObjRef, Object, Resolve, StreamData};
use tinker_pdf_font::encoding::{base_char, glyph_name_for_char, glyph_name_to_char, BaseEncoding};
use tinker_pdf_font::glyphs_kept;
use tinker_pdf_shape::unicode::default_ignorable;

use super::codes::Spelled;
use super::faces::Down;
use super::own::{OwnGlyph, Program};
use super::scope::ReadScope;
use super::write::Counted;
use crate::fonts::published_collection;
use crate::subset::Grown;
use crate::{DocumentEditor, FontFormat};

/// A font text is set in, where an edit finds it.
pub(super) struct Place<'p> {
    pub(super) editor: &'p DocumentEditor,
    /// What names it, and its name there.
    pub(super) resources: &'p ReadScope<'p>,
    pub(super) name: &'p [u8],
    pub(super) program: &'p Rc<Program>,
    pub(super) vertical: bool,
    /// Whether it is only asked what the font could gain, and gains nothing.
    pub(super) asks: bool,
}

/// The code that shows a glyph of a font's own program.
#[derive(Clone, Debug)]
pub(super) struct Coded {
    pub(super) code: Spelled,
    /// How far it moves a reader's pen, in thousandths of an em: along a line, or up a
    /// column, and so below nothing.
    pub(super) width: f64,
    /// Whether what comes after the glyph stands where that leaves the pen, and not
    /// where the glyph itself ends.
    pub(super) stated: bool,
    /// Whether it is a code the font as it was read says less of.
    pub(super) gained: bool,
}

/// How far `glyph` moves a pen by itself, as [`Coded::width`] has it; `None` where only
/// the font says, of a glyph down a column.
pub(super) fn natural(glyph: &OwnGlyph, vertical: bool) -> Option<f64> {
    match vertical {
        true => glyph.down.map(|down| down[0] as f64),
        false => Some(glyph.width),
    }
}

/// Whether two widths are one to what rounding either to a thousandth leaves.
fn alike(one: f64, other: f64) -> bool {
    (one - other).abs() <= 1.0
}

/// What of a text a font can say it is: less what draws nothing.
fn says(text: &str) -> String {
    text.chars().filter(|c| !default_ignorable(*c)).collect()
}

/// The code that shows `glyph` in the font `name` of `resources` as it was read, and
/// whether the font says of the code what it shows and how wide that is, or is not known
/// to use it.
pub(super) fn as_read(
    resources: &ReadScope<'_>,
    name: &[u8],
    program: &Program,
    glyph: &OwnGlyph,
    vertical: bool,
) -> Option<(Coded, bool)> {
    let (font, _) = resources.named_font(name)?;
    let code = spelled(resources, name, program, glyph)?;
    let (width, exact) = moves(&font, code.code, vertical);
    let says = font.kind() != FontKind::Type0
        || font.to_unicode_text(code.code).is_some()
        || exact
        || font.width_of(code.code).1;
    let coded = Coded {
        code,
        width,
        stated: exact || natural(glyph, vertical).is_none_or(|own| alike(width, own)),
        gained: false,
    };
    Some((coded, says))
}

/// `code` of the font `name` of `resources`, which glyphs are shown by already.
pub(super) fn as_shown(
    resources: &ReadScope<'_>,
    name: &[u8],
    code: Spelled,
    vertical: bool,
) -> Option<Coded> {
    let (font, _) = resources.named_font(name)?;
    let (width, _) = moves(&font, code.code, vertical);
    Some(Coded {
        code,
        width,
        stated: true,
        gained: false,
    })
}

/// The code of the font as it was read that selects `glyph`, held or not.
fn spelled(
    resources: &ReadScope<'_>,
    name: &[u8],
    program: &Program,
    glyph: &OwnGlyph,
) -> Option<Spelled> {
    // A Type 1 program has no number for a glyph that it does not hold.
    let numbered = (program.format() != FontFormat::Type1).then_some(glyph.of);
    let id = glyph.id.or(numbered)?;
    let text = says(&glyph.text);
    let code = resources.codes(name, |codes| {
        codes.showing(id, &text, program, name, resources)
    });
    code.flatten()
}

/// How far `code` of `font` moves a pen, as [`Coded::width`] has it, and whether the
/// document says so of that code.
fn moves(font: &Font, code: u32, vertical: bool) -> (f64, bool) {
    if !vertical {
        return font.width_of(code);
    }
    let cid = font.cid_of(code);
    (font.vertical_metrics(cid).2, font.has_vertical_metrics(cid))
}

/// What the fonts of a document gain by one list of edits.
#[derive(Default)]
pub(super) struct Gains {
    /// The fonts and the programs that were found to gain nothing.
    barred: BTreeSet<ObjRef>,
    /// The fonts asked for something, by their dictionaries.
    fonts: RefCell<HashMap<ObjRef, Option<Gaining>>>,
    /// The programs that lack something.
    programs: RefCell<BTreeMap<ObjRef, Growing>>,
}

/// A program that lacks something, and which glyphs of the face it was cut from that is.
struct Growing {
    program: Rc<Program>,
    glyphs: BTreeSet<u16>,
}

impl Gains {
    /// Nothing yet, the fonts and programs `barred` never to gain anything.
    pub(super) fn barring(barred: BTreeSet<ObjRef>) -> Gains {
        Gains {
            barred,
            ..Gains::default()
        }
    }

    /// The code that shows each of `glyphs` in the font at `place`, once that has
    /// gained what it lacks for them. `None`, the font gaining nothing, where it cannot
    /// gain it for all of them: its own dictionary is none of the document's objects, it
    /// has no code left, or no face its program was cut from is at hand, or none that may
    /// be cut again.
    pub(super) fn lend(&self, place: &Place<'_>, glyphs: &[OwnGlyph]) -> Option<Vec<Coded>> {
        let (_, object) = place.resources.named_font(place.name)?;
        let object = object.filter(|object| !self.barred.contains(object))?;
        let mut fonts = self.fonts.borrow_mut();
        let gaining = fonts
            .entry(object)
            .or_insert_with(|| Gaining::open(place, object));
        let gaining = gaining.as_mut()?;
        let lacks: Vec<u16> = {
            let lacks = glyphs.iter().filter(|glyph| glyph.id.is_none());
            lacks.map(|glyph| glyph.of).collect()
        };
        let program = gaining.program;
        let grows = gaining.grows && !self.barred.contains(&program);
        if !lacks.is_empty() && !grows {
            return None;
        }
        let mut trial = Trial::default();
        let coded = glyphs
            .iter()
            .map(|glyph| gaining.lend(place, glyph, &mut trial));
        let coded: Vec<Coded> = coded.collect::<Option<_>>()?;
        if place.asks {
            return Some(coded);
        }
        gaining.take(trial);
        if !lacks.is_empty() {
            let mut programs = self.programs.borrow_mut();
            let growing = programs.entry(program).or_insert_with(|| Growing {
                program: Rc::clone(place.program),
                glyphs: BTreeSet::new(),
            });
            growing.glyphs.extend(lacks);
        }
        Some(coded)
    }

    /// What was asked for, worked out over what `editor` has now, `counted` what is known
    /// of it already.
    ///
    /// # Errors
    ///
    /// The programs that are not built again and the fonts that say no more, by their
    /// objects.
    pub(super) fn worked_out(
        &self,
        editor: &DocumentEditor,
        counted: &mut Counted,
    ) -> Result<Gained, BTreeSet<ObjRef>> {
        let mut gained = Gained::default();
        let mut barred = BTreeSet::new();
        let programs = self.programs.borrow();
        let asked = self.fonts.borrow();
        let named = asked.keys().copied();
        let sites = (!programs.is_empty()).then(|| counted.sites(editor, named));
        for (stream, Growing { program, glyphs }) in programs.iter() {
            let face = program.grows_from().and_then(|face| face.program());
            let grown = face.zip(sites).map(|(face, sites)| {
                // An edit made since the page was read may have added them already.
                let held = editor.has_changed(*stream).then(|| {
                    let bytes = editor.stream_bytes(*stream).unwrap_or_default();
                    glyphs_kept(&bytes, &face).unwrap_or_default()
                });
                let held = held.unwrap_or_default();
                let new: BTreeSet<u16> = glyphs.difference(&held).copied().collect();
                match new.is_empty() {
                    true => Ok(None),
                    false => sites.grown(editor, *stream, &face, &new).map(Some),
                }
            });
            match grown {
                Some(Ok(grown)) => gained.programs.extend(grown),
                Some(Err(_)) | None => {
                    barred.insert(*stream);
                }
            }
        }
        let mut fonts: Vec<(ObjRef, FontGain)> = Vec::new();
        for (object, gaining) in asked.iter() {
            let Some(gaining) = gaining.as_ref().filter(|font| !font.given.is_empty()) else {
                continue;
            };
            match gaining.gain(editor, *object) {
                Some(gain) => fonts.push((*object, gain)),
                None => {
                    barred.insert(*object);
                }
            }
        }
        crate::sort::by_key(&mut fonts, |(object, _)| *object);
        gained.fonts = fonts;
        match barred.is_empty() {
            true => Ok(gained),
            false => Err(barred),
        }
    }
}

/// What a font is to say of one code that it does not yet.
#[derive(Clone, Debug, Default)]
struct Given {
    /// The name of its glyph.
    name: Option<String>,
    /// How far that moves a pen along a line, in thousandths of an em, and how it goes
    /// down a column.
    width: Option<i64>,
    down: Option<Down>,
    /// What it stands for; nothing where that is said already, or is nothing.
    text: String,
}

impl Given {
    /// What the name reads as.
    fn named(&self) -> Option<String> {
        glyph_name_to_char(self.name.as_deref()?).map(String::from)
    }

    fn is_nothing(&self) -> bool {
        self.name.is_none() && self.width.is_none() && self.down.is_none() && self.text.is_empty()
    }
}

/// Codes some glyphs are given, where every one of them can be.
#[derive(Default)]
struct Trial {
    given: BTreeMap<u32, Given>,
    codes: HashMap<u16, Spelled>,
    /// How many codes that showed nothing are among them.
    taken: usize,
}

/// How the codes of a font come to select a glyph.
enum Way {
    /// By its CID (9.7.4.2), and whether the font can say what a code stands for: what
    /// one of a published collection does is known, and a `/ToUnicode` of a few codes
    /// would have a reader ask for no other's.
    Cids { says: bool },
    /// By its name in the font's encoding (9.6.6), or by the character that stands for
    /// (9.6.6.4); and the codes that show nothing.
    Names { by_character: bool, free: Vec<u8> },
    /// As the program itself has them, and no others.
    Own,
}

/// A font that gains something, as the editor has it.
struct Gaining {
    font: Font,
    /// The stream its program is in, and whether that can be written again with more
    /// glyphs.
    program: ObjRef,
    grows: bool,
    way: Way,
    given: BTreeMap<u32, Given>,
    /// The code of each glyph that was given one.
    codes: HashMap<u16, Spelled>,
    taken: usize,
    /// Which codes of one byte select each glyph once the program holds it.
    selecting: OnceCell<HashMap<u16, Vec<u8>>>,
    /// The first character of each glyph.
    characters: OnceCell<HashMap<u16, char>>,
}

impl Gaining {
    /// The font at `place`, whose dictionary is `object`; `None` where it takes no
    /// code, or is another by now than was read.
    fn open(place: &Place<'_>, object: ObjRef) -> Option<Gaining> {
        let (read, _) = place.resources.named_font(place.name)?;
        let (at, _) = place.resources.embedded(place.name)?;
        let editor = place.editor;
        let dict = editor.get(object)?.as_dict()?.clone();
        let font = font::read_in(editor, &dict);
        let same = font.program().is_some_and(|now| now.stream == at.stream);
        if !same || font.kind() != read.kind() {
            return None;
        }
        let way = match font.kind() {
            FontKind::Type0 => {
                descendant(editor, &dict)?;
                let collection = font.character_collection();
                let published = collection.is_some_and(|of| {
                    published_collection(of.registry.as_bytes(), of.ordering.as_bytes())
                });
                let says = font.has_to_unicode() || !published;
                let reads = font.has_encoding_cmap() && !font.encoding_is_approximate();
                reads.then_some(Way::Cids { says })?
            }
            FontKind::Type1 | FontKind::TrueType => {
                let first = editor.resolve_key(&dict, Name::FIRST_CHAR).as_int();
                let measured = match editor.resolve_key(&dict, Name::WIDTHS).as_array() {
                    Some(_) => (0..=0xFF).contains(&first.unwrap_or(0)),
                    // Those of a standard font, or none that a reader is told of.
                    None => font.width_of(32).1,
                };
                let encoding = editor.resolve_key(&dict, Name::ENCODING);
                let encoded = encoding.as_name().is_some() || encoding.as_dict().is_some();
                let names = |by_character| Way::Names {
                    by_character,
                    free: free(place, &font),
                };
                measured.then(|| match place.program.format() {
                    FontFormat::Cff | FontFormat::OpenTypeCff | FontFormat::Type1 => names(false),
                    // 9.6.6.4: a symbolic one, and one without an encoding, has the codes
                    // of its program.
                    FontFormat::TrueType if encoded && !font.is_symbolic() => names(true),
                    _ => Way::Own,
                })?
            }
            _ => return None,
        };
        Some(Gaining {
            font,
            program: at.stream,
            grows: place.program.grows_from().is_some(),
            way,
            given: BTreeMap::new(),
            codes: HashMap::new(),
            taken: 0,
            selecting: OnceCell::new(),
            characters: OnceCell::new(),
        })
    }

    /// The code that shows `glyph` and what the font is to say of it, `trial` told of
    /// what of that it does not say yet; `None` where there is none.
    fn lend(&self, place: &Place<'_>, glyph: &OwnGlyph, trial: &mut Trial) -> Option<Coded> {
        let text = says(&glyph.text);
        let given = trial.codes.get(&glyph.of).or(self.codes.get(&glyph.of));
        if let Some(code) = given {
            let given = trial.given.get(&code.code).or(self.given.get(&code.code));
            return Some(self.coded(place, code.clone(), given, glyph));
        }
        let (mut code, given) = match self.has(place, glyph, &text) {
            Some(code) => {
                let given = self.lacks(place, code.code, glyph, &text);
                (code, given)
            }
            None => {
                let Way::Names { by_character, free } = &self.way else {
                    return None;
                };
                let given = self.anew(place.program, *by_character, glyph, text)?;
                let code = *free.get(self.taken + trial.taken)?;
                trial.taken += 1;
                let code = Spelled {
                    code: u32::from(code),
                    bytes: vec![code],
                    reads: given.named().unwrap_or_default(),
                };
                (code, given)
            }
        };
        if !given.text.is_empty() {
            code.reads.clone_from(&given.text);
        }
        let coded = self.coded(place, code.clone(), Some(&given), glyph);
        if !given.is_nothing() {
            trial.given.insert(code.code, given);
        }
        trial.codes.insert(glyph.of, code);
        Some(coded)
    }

    /// The code that selects `glyph` already, whether the program holds it yet or not:
    /// of several the one that stands for `text`, or the lowest.
    fn has(&self, place: &Place<'_>, glyph: &OwnGlyph, text: &str) -> Option<Spelled> {
        let font = &self.font;
        if let Way::Cids { .. } = self.way {
            let code = spelled(place.resources, place.name, place.program, glyph)?;
            let reads = font.text_of(code.code);
            return Some(Spelled { reads, ..code });
        }
        let codes = self.selecting.get_or_init(|| self.selecting(place));
        let codes = codes.get(&glyph.of)?;
        let stands = |code: &&u8| font.text_of(u32::from(**code)) == text;
        let code = *codes.iter().find(stands).or_else(|| codes.first())?;
        Some(Spelled {
            code: u32::from(code),
            bytes: vec![code],
            reads: font.text_of(u32::from(code)),
        })
    }

    /// Which codes of one byte select each glyph, held yet or not.
    fn selecting(&self, place: &Place<'_>) -> HashMap<u16, Vec<u8>> {
        let (font, program) = (&self.font, place.program);
        // A Type 1 program has no number for a glyph that it does not hold.
        let numbered = program.format() != FontFormat::Type1;
        let own: HashMap<u32, u16> = match numbered {
            true => place.resources.stated_glyphs(place.name, 0..=0xFF),
            false => program.encoded(),
        }
        .into_iter()
        .collect();
        let of = |character: char| program.glyph_for(character);
        let read = |code: u32| font.text_asked_by(code).chars().next().and_then(of);
        let mut selecting: HashMap<u16, Vec<u8>> = HashMap::new();
        for byte in 0..=u8::MAX {
            let code = u32::from(byte);
            let glyph = match (&self.way, font.glyph_name(code)) {
                (Way::Names { by_character, .. }, Some(name)) if !by_character => {
                    program.named(name)
                }
                // A reader that goes by what the code reads as has the same glyph.
                (Way::Names { by_character, .. }, name) if *by_character => {
                    let standard = || base_char(BaseEncoding::Standard, byte);
                    let named = name.map_or_else(standard, glyph_name_to_char);
                    let named = named.and_then(of);
                    named.filter(|_| named == read(code))
                }
                _ => {
                    let own = own.get(&code).copied();
                    own.filter(|own| numbered || read(code).is_none_or(|read| read == *own))
                }
            };
            if let Some(glyph) = glyph {
                selecting.entry(glyph).or_default().push(byte);
            }
        }
        selecting
    }

    /// What the font does not say of `code`, which selects `glyph` for `text`.
    fn lacks(&self, place: &Place<'_>, code: u32, glyph: &OwnGlyph, text: &str) -> Given {
        let font = &self.font;
        // What text there is elsewhere may stand as a width nothing states has it: that
        // of a code which is not known to be used is said, and no other.
        let mapped = font.has_to_unicode() && font.to_unicode_text(code).is_none();
        let unused = glyph.id.is_none() || mapped;
        let (stated, exact) = font.width_of(code);
        let width = match &self.way {
            Way::Cids { .. } => unused && !exact,
            // A code whose glyph was taken out is often said to have no width at all.
            _ => glyph.id.is_none() && (!exact || stated == 0.0),
        };
        let width = width.then(|| glyph.width.round() as i64);
        let width = width.filter(|width| *width as f64 != stated);
        let says = match &self.way {
            Way::Cids { says } => *says && font.to_unicode_text(code).is_none(),
            _ => font.stated_text(code).is_none(),
        };
        let down = glyph.down.filter(|down| {
            let cid = font.cid_of(code);
            // 9.7.4.3: the position vector of a glyph nothing is stated of is half its
            // width across.
            let across = width.map_or(stated, |width| width as f64) / 2.0;
            let (_, up, displacement) = font.vertical_metrics(cid);
            let mut both = [displacement, across, up].into_iter().zip(down);
            let same = both.all(|(stated, own)| alike(stated, *own as f64));
            place.vertical && unused && !font.has_vertical_metrics(cid) && !same
        });
        Given {
            name: None,
            width,
            down,
            text: match says {
                true => text.to_owned(),
                false => String::new(),
            },
        }
    }

    /// What the font is to say of a new code for `glyph`, which stands for `text`, its
    /// codes selecting glyphs `by_character` or by name; `None` where no name selects
    /// the glyph.
    fn anew(
        &self,
        program: &Program,
        by_character: bool,
        glyph: &OwnGlyph,
        mut text: String,
    ) -> Option<Given> {
        let selects = |c: &char| program.glyph_for(*c) == Some(glyph.of);
        let name = if by_character {
            let mut only = text.chars();
            let only = only.next().filter(|_| only.next().is_none());
            let character = only.filter(selects).or_else(|| {
                let characters = self.characters.get_or_init(|| {
                    let mut first = HashMap::new();
                    for (c, glyph) in program.characters() {
                        first.entry(glyph).or_insert(c);
                    }
                    first
                });
                characters.get(&glyph.of).copied()
            })?;
            // A reader that goes by what a code is said to stand for would draw that.
            if text.chars().next().is_some_and(|first| !selects(&first)) {
                text.clear();
            }
            let named = glyph_name_for_char(character);
            let named = named.unwrap_or_else(|| format!("u{:04X}", u32::from(character)));
            (glyph_name_to_char(&named) == Some(character)).then_some(named)?
        } else {
            let named = program.name_of(glyph.of)?;
            let is_name = !named.is_empty() && named != ".notdef" && !named.contains('\0');
            (is_name && program.named(named) == Some(glyph.of)).then(|| named.to_owned())?
        };
        Some(Given {
            name: Some(name),
            width: Some(glyph.width.round() as i64),
            down: None,
            text,
        })
    }

    /// `glyph` by `code`, of which the font is to say what `given` has.
    fn coded(
        &self,
        place: &Place<'_>,
        code: Spelled,
        given: Option<&Given>,
        glyph: &OwnGlyph,
    ) -> Coded {
        let (width, exact) = moves(&self.font, code.code, place.vertical);
        let told = given.and_then(|given| match place.vertical {
            true => given.down.map(|down| down[0]),
            false => given.width,
        });
        let width = told.map_or(width, |told| told as f64);
        let own = natural(glyph, place.vertical);
        let follows = glyph.id.is_some() && exact;
        Coded {
            code,
            width,
            stated: follows || own.is_none_or(|own| alike(width, own)),
            gained: true,
        }
    }

    /// Keeps what `trial` was told of.
    fn take(&mut self, trial: Trial) {
        self.taken += trial.taken;
        self.given.extend(trial.given);
        self.codes.extend(trial.codes);
    }

    /// What of `object`, its dictionary, is to say all that the font was given; `None`
    /// where its `/ToUnicode` takes no more.
    fn gain(&self, editor: &DocumentEditor, object: ObjRef) -> Option<FontGain> {
        let unsaid = |given: &Given| {
            !given.text.is_empty() && given.named().as_deref() != Some(&*given.text)
        };
        let texts = self
            .given
            .iter()
            .filter(|(_, given)| !given.text.is_empty());
        let texts: BTreeMap<u32, String> = texts
            .map(|(code, given)| (*code, given.text.clone()))
            .collect();
        let maps =
            !texts.is_empty() && (self.font.has_to_unicode() || self.given.values().any(unsaid));
        let to_unicode = match maps {
            true => {
                let (added, stream) = editor.to_unicode_with(object, &texts).ok()?;
                (added.added.len() == texts.len()).then_some(stream)?
            }
            false => None,
        };
        let is_composite = matches!(self.way, Way::Cids { .. });
        let given = self.given.iter().map(|(code, given)| {
            let of = match is_composite {
                true => self.font.cid_of(*code),
                false => *code,
            };
            (of, given.clone())
        });
        let wide = |code: u32| {
            let width = self.font.width_of(code).0;
            match width == width.trunc() && width.abs() < 1e9 {
                true => Object::Int(width as i64),
                false => Object::Real(width),
            }
        };
        Some(FontGain {
            is_composite,
            given: given.collect(),
            usual: (0..=0xFF).map(wide).collect(),
            to_unicode,
        })
    }
}

/// The codes of `font`, the one at `place` as the editor has it, that show nothing,
/// lowest first. The one word spacing moves (9.3.3) is none, and neither are those a
/// text has between its lines and its columns: a string may hold what was typed.
fn free(place: &Place<'_>, font: &Font) -> Vec<u8> {
    let stated = place.resources.stated_glyphs(place.name, 0..=0xFF);
    let shows: BTreeSet<u32> = {
        let shows = stated
            .into_iter()
            .filter(|(_, glyph)| !place.program.is_notdef(*glyph));
        crate::sort::set(shows.map(|(code, _)| code))
    };
    let free = (1..=u8::MAX).filter(|code| {
        let typed = matches!(code, b'\t' | b'\n' | b'\r' | b' ');
        let code = u32::from(*code);
        let says = font.glyph_name(code).is_some() || font.to_unicode_text(code).is_some();
        // Annex D names nothing by the code of a control character.
        let reads = font.text_of(code).chars().any(|c| !c.is_control());
        !typed && !says && !reads && !shows.contains(&code)
    });
    free.collect()
}

/// The descendant of the composite font `dict`, where it is an object of its own.
fn descendant(editor: &DocumentEditor, dict: &Dict) -> Option<ObjRef> {
    let descendants = editor.resolve_key(dict, Name::DESCENDANT_FONTS);
    descendants.as_array()?.first()?.as_objref()
}

/// What programs and fonts gain, worked out and not written.
#[derive(Default)]
pub(super) struct Gained {
    programs: Vec<Grown>,
    fonts: Vec<(ObjRef, FontGain)>,
}

/// What the dictionary of one font is to say besides what it does.
struct FontGain {
    is_composite: bool,
    /// By the code, or by the CID in a composite font.
    given: BTreeMap<u32, Given>,
    /// How wide the font has each code of one byte.
    usual: Vec<Object>,
    to_unicode: Option<StreamData>,
}

impl Gained {
    /// Writes it, telling `written` of each object that is: the programs, and then what
    /// says which of their glyphs the codes of the fonts show. `maps` has the
    /// `/ToUnicode` each font was given by the edits before, which no other names.
    pub(super) fn write(
        self,
        editor: &mut DocumentEditor,
        maps: &mut HashMap<ObjRef, ObjRef>,
        written: &mut Vec<ObjRef>,
    ) {
        for program in self.programs {
            program.write(editor, written);
        }
        for (font, gain) in self.fonts {
            for object in gain.write(editor, font, maps) {
                if !written.contains(&object) {
                    written.push(object);
                }
            }
        }
    }
}

impl FontGain {
    /// Writes it as the font `font` says it, and answers what was written.
    fn write(
        self,
        editor: &mut DocumentEditor,
        font: ObjRef,
        maps: &mut HashMap<ObjRef, ObjRef>,
    ) -> Vec<ObjRef> {
        let mut written = Vec::new();
        let Some(Object::Dict(mut dict)) = editor.get(font) else {
            return written;
        };
        let mut says_more = false;
        if self.is_composite {
            written.extend(self.descendant_says(editor, &dict));
        } else {
            says_more |= self.names(editor, &mut dict);
            says_more |= self.widths(editor, &mut dict);
        }
        if let Some(stream) = self.to_unicode {
            let had = dict.get_ref(Name::TO_UNICODE);
            let own = maps.get(&font).copied().filter(|own| had == Some(*own));
            let map = own.unwrap_or_else(|| editor.allocate());
            editor.put_stream(map, stream);
            written.push(map);
            if own.is_none() {
                maps.insert(font, map);
                dict.insert(Name::TO_UNICODE, Object::Ref(map));
                says_more = true;
            }
        }
        if says_more {
            editor.put_stated(font, Object::Dict(dict));
            written.push(font);
        }
        written
    }

    /// Has the simple font `dict` name the glyphs of its new codes (9.6.6.1), and says
    /// whether it has any.
    fn names(&self, editor: &DocumentEditor, dict: &mut Dict) -> bool {
        let names = self.given.iter();
        let mut names = names
            .filter_map(|(code, given)| Some((*code, given.name.as_deref()?)))
            .peekable();
        if names.peek().is_none() {
            return false;
        }
        let encoding = editor.resolve_key(dict, Name::ENCODING);
        let mut encoding = match &*encoding {
            Object::Dict(encoding) => encoding.clone(),
            named => {
                let mut encoding = Dict::new();
                let kind = Object::Name(editor.intern(b"Encoding"));
                encoding.insert(editor.intern(b"Type"), kind);
                if let Object::Name(base) = named {
                    encoding.insert(Name::BASE_ENCODING, Object::Name(*base));
                }
                encoding
            }
        };
        let differences = editor.resolve_key(&encoding, Name::DIFFERENCES);
        let mut differences = differences.as_array().unwrap_or_default().to_vec();
        let mut next = None;
        for (code, name) in names {
            if next != Some(code) {
                differences.push(Object::Int(i64::from(code)));
            }
            differences.push(Object::Name(editor.intern(name.as_bytes())));
            next = Some(code + 1);
        }
        encoding.insert(Name::DIFFERENCES, Object::Array(differences));
        dict.insert(Name::ENCODING, Object::Dict(encoding));
        true
    }

    /// Has the simple font `dict` state the widths of its new codes (9.6.2), and says
    /// whether it has any.
    fn widths(&self, editor: &DocumentEditor, dict: &mut Dict) -> bool {
        let given = self.given.iter();
        let given = given.filter_map(|(code, given)| Some((*code as usize, given.width?)));
        let given: BTreeMap<usize, i64> = crate::sort::map(given);
        let (Some((least, _)), Some((most, _))) = (given.first_key_value(), given.last_key_value())
        else {
            return false;
        };
        let first = editor.resolve_key(dict, Name::FIRST_CHAR).as_int();
        let first = first.and_then(|first| usize::try_from(first).ok());
        let first = first.unwrap_or(0);
        let widths = editor.resolve_key(dict, Name::WIDTHS);
        let every = self.usual.len();
        let (from, to) = match widths.as_array() {
            Some(widths) => {
                let end = first.saturating_add(widths.len());
                (first.min(*least), end.max(most + 1).min(every))
            }
            // A standard font's are its own where it states none, and not where it does.
            None => (0, every),
        };
        let widths = widths.as_array().unwrap_or_default();
        let each = (from..to).map(|code| {
            let own = given.get(&code).map(|width| Object::Int(*width));
            let had = || widths.get(code.checked_sub(first)?).cloned();
            own.or_else(had).or_else(|| self.usual.get(code).cloned())
        });
        let each: Vec<Object> = each.flatten().collect();
        let ends = |code: usize| Object::Int(i64::try_from(code).unwrap_or(i64::MAX));
        dict.insert(Name::FIRST_CHAR, ends(from));
        dict.insert(editor.intern(b"LastChar"), ends(to.saturating_sub(1)));
        dict.insert(Name::WIDTHS, Object::Array(each));
        true
    }

    /// Has the descendant of the composite font `dict` state how its new CIDs move a pen
    /// (9.7.4.3), and answers that, where it has any.
    fn descendant_says(&self, editor: &mut DocumentEditor, dict: &Dict) -> Option<ObjRef> {
        let at = descendant(editor, dict)?;
        let Some(Object::Dict(mut descendant)) = editor.get(at) else {
            return None;
        };
        let width = |given: &Given| Some(vec![given.width?]);
        let down = |given: &Given| {
            // The displacement first, and then the position vector.
            Some(given.down?.to_vec())
        };
        let wide = self.each(width);
        let tall = self.each(down);
        if wide.is_empty() && tall.is_empty() {
            return None;
        }
        for (key, new) in [(Name::W, wide), (editor.intern(b"W2"), tall)] {
            if new.is_empty() {
                continue;
            }
            // Before those there are: what says nothing of them does not say either
            // where a reader stops in an array that is not as it should be.
            let had = editor.resolve_key(&descendant, key);
            let had = had.as_array().unwrap_or_default();
            descendant.insert(key, Object::Array([&new[..], had].concat()));
        }
        editor.put_stated(at, Object::Dict(descendant));
        Some(at)
    }

    /// The numbers `of` has for the CIDs, as `/W` and `/W2` have them: those of CIDs
    /// that follow one another in one array.
    fn each(&self, of: impl Fn(&Given) -> Option<Vec<i64>>) -> Vec<Object> {
        let mut out: Vec<Object> = Vec::new();
        let mut next = None;
        for (cid, given) in &self.given {
            let Some(numbers) = of(given) else {
                continue;
            };
            let numbers = numbers.into_iter().map(Object::Int);
            match out.last_mut() {
                Some(Object::Array(array)) if next == Some(*cid) => array.extend(numbers),
                _ => {
                    out.push(Object::Int(i64::from(*cid)));
                    out.push(Object::Array(numbers.collect()));
                }
            }
            next = Some(cid + 1);
        }
        out
    }
}
