//! The fonts a look's text is set in, in the order they are asked for it, and text
//! made ready to be set in them (`docs/design/annotation-looks.md`, Text).

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::rc::Rc;

use crate::fill::{self, Pen, Placed, ShapedLine};
use crate::font::Font;
use crate::object::{Dict, Object};
use crate::resolve::Resolve;
use tinker_pdf_font::Standard14;
use tinker_pdf_shape::bidi::{reorder, BaseDirection, Level, Paragraph};
use tinker_pdf_shape::shape::{itemize, Orientation, Run};
use tinker_pdf_shape::unicode::{bidi_class, default_ignorable, script, BidiClass, Script};

use super::faces::{
    clusters, is_simple, latin, of_document, registered, standard, units, Face, CNS, COLLECTIONS,
    GB, JAPAN, KOREA,
};
use super::own::{stood_in, Own, StandInAsked};
use super::paint::op;
use super::rich::{RichTextAsked, RichTextLines};
use super::text::{paragraphs, wrap, Measure};
use super::Look;

/// The fonts a look's text is set in: the one asked for by name, and after it those
/// asked for what it does not draw.
pub(super) struct Typeface<'d> {
    doc: &'d dyn Resolve,
    asked: Asked,
    /// Every font asked so far, the first of them the one a line of characters it
    /// has a byte for is set in.
    faces: RefCell<Vec<Rc<dyn Face>>>,
    /// The fonts of each tier, once it has been asked.
    tiers: RefCell<BTreeMap<Tier, Vec<usize>>>,
    chosen: RefCell<HashMap<Script, Chosen>>,
    /// The fonts the content has selected.
    used: RefCell<BTreeSet<usize>>,
    /// Whether some of what was set has no font that draws it as it is joined.
    undrawn: Cell<bool>,
    /// The character collection the text's own script points to.
    region: Cell<Option<usize>>,
    /// Whether text is set in columns, in the first font.
    columns: bool,
}

/// The font that draws each cluster or joined word among text of one script, or that
/// none does.
type Chosen = HashMap<Box<str>, Option<usize>>;

/// What a look's text asks for.
struct Asked {
    /// The name the content selects the first font by.
    name: Vec<u8>,
    /// The font the form's `/DR` holds under that name: as it holds it, its
    /// dictionary, and as read.
    found: Option<(Object, Dict, Rc<Font>)>,
    /// The font's name, without a subset's tag.
    base_font: String,
    cut: Cut,
    language: Option<String>,
}

/// Where a font is looked for, in the order each is asked for a cluster.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Tier {
    /// The font the form's `/DR` holds, and one over the program it embeds.
    Document,
    /// The standard font it is, where the form has none under its name, and the
    /// standard text face nearest to it.
    Standard,
    /// That face's characters WinAnsiEncoding has no code for.
    Latin,
    /// The faces the view stands in.
    StandIn,
    /// Symbol, then ZapfDingbats.
    Symbols,
    /// A font of a registered character collection, which no file embeds.
    Registered,
}

const TIERS: [Tier; 6] = [
    Tier::Document,
    Tier::Standard,
    Tier::Latin,
    Tier::StandIn,
    Tier::Symbols,
    Tier::Registered,
];

/// The name a form's resources give each standard font by convention.
const CONVENTIONAL: [(&[u8], &str); 14] = [
    (b"Helv", "Helvetica"),
    (b"HeBo", "Helvetica-Bold"),
    (b"HeOb", "Helvetica-Oblique"),
    (b"HeBO", "Helvetica-BoldOblique"),
    (b"TiRo", "Times-Roman"),
    (b"TiBo", "Times-Bold"),
    (b"TiIt", "Times-Italic"),
    (b"TiBI", "Times-BoldItalic"),
    (b"Cour", "Courier"),
    (b"CoBo", "Courier-Bold"),
    (b"CoOb", "Courier-Oblique"),
    (b"CoBO", "Courier-BoldOblique"),
    (b"Symb", "Symbol"),
    (b"ZaDb", "ZapfDingbats"),
];

/// How a text face is cut.
#[derive(Clone, Copy, Default)]
struct Cut {
    serif: bool,
    fixed_pitch: bool,
    bold: bool,
    italic: bool,
}

impl Cut {
    /// The cut a font's name says it has, and for what a name does not say, its
    /// descriptor's `/Flags` (9.8.2 Table 123).
    fn of(base_font: &str, flags: i64) -> Self {
        let name = base_font.to_ascii_lowercase();
        let says = |words: &[&str]| words.iter().any(|word| name.contains(word));
        let fixed_pitch = says(&["cour", "mono", "consol", "typewriter"]);
        let sans = says(&["sans", "helv", "arial", "verdana", "tahoma", "gothic"]);
        let serif = says(&[
            "times", "serif", "roman", "georgia", "garamond", "book", "palatino", "century",
            "cambria", "mincho", "song", "ming", "batang",
        ]);
        let flag = |bit: u32| flags >> (bit - 1) & 1 == 1;
        Self {
            serif: !sans && (serif || flag(2)),
            fixed_pitch: fixed_pitch || (!sans && !serif && flag(1)),
            bold: says(&["bold", "black", "heavy", "demi"]) || flag(19),
            italic: says(&["italic", "oblique"]) || flag(7),
        }
    }

    /// The standard text face that is cut so (9.6.2.2).
    fn standard(self) -> &'static str {
        let cuts = if self.fixed_pitch {
            [
                "Courier",
                "Courier-Bold",
                "Courier-Oblique",
                "Courier-BoldOblique",
            ]
        } else if self.serif {
            [
                "Times-Roman",
                "Times-Bold",
                "Times-Italic",
                "Times-BoldItalic",
            ]
        } else {
            [
                "Helvetica",
                "Helvetica-Bold",
                "Helvetica-Oblique",
                "Helvetica-BoldOblique",
            ]
        };
        cuts[usize::from(self.bold) + 2 * usize::from(self.italic)]
    }
}

/// The standard text face (9.6.2.2) nearest to a font by its name.
#[must_use]
pub fn nearest_standard(base_font: &str) -> &'static str {
    Cut::of(base_font, 0).standard()
}

/// The entry `name` has in the interactive form's `/DR` `/Font`, as it stands
/// there: a reference, or a dictionary written inline.
pub(super) fn form_font(doc: &dyn Resolve, name: &[u8]) -> Option<Object> {
    let form = crate::form::acro_form_in(doc)?;
    let resources = doc.resolve_key(&form, doc.intern(b"DR"));
    let fonts = doc.resolve_key(resources.as_dict()?, doc.intern(b"Font"));
    let entry = fonts.as_dict()?.get(doc.intern(name))?.clone();
    Some(entry)
}

impl Asked {
    fn of(doc: &dyn Resolve, name: Option<&[u8]>, annotation: &Dict) -> Self {
        let found = name.and_then(|name| {
            let entry = form_font(doc, name)?;
            let dict = doc.resolve(&entry).as_dict()?.clone();
            let font = crate::font::read_in(doc, &dict);
            Some((entry, dict, Rc::new(font)))
        });
        let name = name.unwrap_or(b"Helv");
        let base_font = match &found {
            Some((_, _, font)) => {
                let whole = font.base_font();
                match whole.split_once('+') {
                    Some((tag, rest)) if tag.len() == 6 => rest.to_owned(),
                    _ => whole.to_owned(),
                }
            }
            None => CONVENTIONAL
                .iter()
                .find(|(short, _)| *short == name)
                .map_or_else(
                    || String::from_utf8_lossy(name).into_owned(),
                    |(_, base_font)| (*base_font).to_owned(),
                ),
        };
        let flags = found
            .as_ref()
            .map_or(0, |(_, dict, _)| flags_of(doc, dict).unwrap_or(0));
        let text = |dict: &Dict| {
            doc.resolve_key(dict, doc.intern(b"Lang"))
                .as_string()
                .map(|tag| crate::decode_text_string(&tag.bytes))
                .filter(|tag| !tag.is_empty())
        };
        Self {
            name: name.to_vec(),
            found,
            cut: Cut::of(&base_font, flags),
            base_font,
            language: text(annotation).or_else(|| text(&*doc.catalog()?)),
        }
    }

    /// Symbol or ZapfDingbats, where it is one of them that is asked for and the form has
    /// no font under its name.
    fn symbols(&self) -> Option<&'static str> {
        Standard14::built_in_encoding_of(&self.base_font).filter(|_| self.found.is_none())?;
        match Standard14::from_base_font(&self.base_font) {
            Some(Standard14::Symbol) => Some("Symbol"),
            _ => Some("ZapfDingbats"),
        }
    }

    /// The registered collection the font asked for is of, or its language is written
    /// in.
    fn region(&self) -> Option<usize> {
        let of_font = self
            .found
            .as_ref()
            .and_then(|(_, _, font)| font.character_collection())
            .and_then(|collection| {
                COLLECTIONS
                    .iter()
                    .position(|known| known.ordering == collection.ordering)
            });
        let of_language = || {
            let tag = self.language.as_ref()?.to_ascii_lowercase();
            let mut subtags = tag.split('-');
            match subtags.next()? {
                "ja" => Some(JAPAN),
                "ko" => Some(KOREA),
                "zh" if subtags.any(|tag| matches!(tag, "hant" | "tw" | "hk" | "mo")) => Some(CNS),
                "zh" => Some(GB),
                _ => None,
            }
        };
        of_font.or_else(of_language)
    }
}

/// The `/Flags` of the descriptor of a font, or of its descendant's.
fn flags_of(doc: &dyn Resolve, dict: &Dict) -> Option<i64> {
    let of = |dict: &Dict| {
        let descriptor = doc.resolve_key(dict, doc.intern(b"FontDescriptor"));
        doc.resolve_key(descriptor.as_dict()?, doc.intern(b"Flags"))
            .as_int()
    };
    of(dict).or_else(|| {
        let descendants = doc.resolve_key(dict, doc.intern(b"DescendantFonts"));
        of(doc.resolve(descendants.as_array()?.first()?).as_dict()?)
    })
}

/// Text made ready to be set: which font draws each cluster of it.
pub(super) struct Text {
    paragraphs: Vec<Readied>,
}

/// A paragraph, ready to be set.
struct Readied {
    /// It, a tab a space and no other control character left.
    text: String,
    /// The way it reads as a whole.
    level: Level,
    /// Its runs in the order it is read, or `None` where all of it is characters the
    /// first font has a byte for, each beside the last.
    pieces: Option<Vec<Piece>>,
}

/// A run of one script and one direction in one font.
struct Piece {
    run: Run,
    face: usize,
}

/// A line as it is set at some size.
pub(super) struct Line<'t> {
    pub(super) text: &'t str,
    /// It as it is drawn, which is with a hyphen where it is broken at a soft one.
    drawn: Cow<'t, str>,
    /// How long it is.
    pub(super) length: f64,
    /// What it is drawn as, or `None` for the first font's bytes.
    sets: Option<Vec<Set>>,
}

/// The glyphs of one run of a line, placed from the line's start.
struct Set {
    face: usize,
    /// The part of the line it is, and whether it is drawn in the order it is read.
    text: Range<usize>,
    forward: bool,
    glyphs: Vec<Placed>,
}

/// Where a word can be broken, drawn as a hyphen where it is.
const SOFT_HYPHEN: char = '\u{AD}';
/// How much text is shaped at once to be measured.
const MEASURED: usize = 2048;
/// How much text on either side of a cluster a stand-in is chosen by.
const BESIDE: usize = 64;

impl<'d> Typeface<'d> {
    /// The fonts for a look of `annotation`'s whose text asks for the font the form's
    /// `/DR` holds as `name`: that one; where there is none, the standard font the name
    /// is; and for no name, Helvetica.
    pub(super) fn of(doc: &'d dyn Resolve, name: Option<&[u8]>, annotation: &Dict) -> Self {
        let asked = Asked::of(doc, name, annotation);
        Self {
            doc,
            region: Cell::new(asked.region()),
            asked,
            faces: RefCell::default(),
            tiers: RefCell::default(),
            chosen: RefCell::default(),
            used: RefCell::default(),
            undrawn: Cell::new(false),
            columns: false,
        }
    }

    /// The same, for `said` set in columns where the font asked for writes them and
    /// draws all of it. That font has no other use: whatever else is set in goes along
    /// lines.
    pub(super) fn in_columns(mut self, said: &str) -> Self {
        let Some((entry, dict, font)) = &self.asked.found else {
            return self;
        };
        if !font.is_vertical() {
            return self;
        }
        let whole = |face: &Rc<dyn Face>| {
            paragraphs(said).all(|paragraph| {
                let text = readable(paragraph);
                face.set(&text, &column_of(&text), 12.0).is_some()
            })
        };
        let found = of_document(self.doc, &self.asked.name, entry, dict, font)
            .into_iter()
            .find(whole);
        if let Some(face) = found {
            self.faces = RefCell::new(vec![face]);
            self.columns = true;
        }
        self
    }

    /// What rich text (12.7.3.4) is set over where it has no say itself: the font asked
    /// for, in the language of the text. There is no text yet, nor a box.
    pub(super) fn rich(&self) -> RichTextAsked<'_> {
        let Asked {
            name,
            base_font,
            cut,
            language,
            ..
        } = &self.asked;
        RichTextAsked {
            doc: self.doc,
            text: "",
            default_style: "",
            language: language.as_deref(),
            font: name,
            base_font,
            bold: cut.bold,
            italic: cut.italic,
            sizes: &[],
            color: [0.0; 3],
            quadding: 0,
            lines: RichTextLines::Broken,
            width: 0.0,
            height: 0.0,
        }
    }

    /// Whether text is set in columns, from the right.
    pub(super) fn columns(&self) -> bool {
        self.columns
    }

    /// `said`, ready to be set, or `None` where there is a cluster of it that nothing
    /// draws.
    pub(super) fn text(&self, said: &str) -> Option<Text> {
        if self.region.get().is_none() {
            let of = |c: char| match script(c) {
                Script::Hiragana | Script::Katakana => Some(JAPAN),
                Script::Hangul => Some(KOREA),
                Script::Bopomofo => Some(CNS),
                _ => None,
            };
            self.region.set(said.chars().find_map(of));
        }
        let paragraphs = paragraphs(said)
            .map(|paragraph| self.ready(paragraph))
            .collect::<Option<_>>()?;
        Some(Text { paragraphs })
    }

    fn ready(&self, paragraph: &str) -> Option<Readied> {
        let text = readable(paragraph);
        let level = Level::LTR;
        if self.columns {
            let run = column_of(&text);
            return Some(Readied {
                text,
                level,
                pieces: Some(vec![Piece { run, face: 0 }]),
            });
        }
        let first = self.first();
        let plain = first
            .as_ref()
            .and_then(|face| face.bytes())
            .is_some_and(|bytes| text.chars().all(|c| bytes.contains_key(&c)));
        if plain && is_simple(&text) {
            return Some(Readied {
                text,
                level,
                pieces: None,
            });
        }

        let paragraph = Paragraph::new(&text, BaseDirection::Auto);
        let mut pieces: Vec<Piece> = Vec::new();
        for run in itemize(&text, &paragraph) {
            let first = pieces.len();
            let mut take = |at: usize, face: usize| match pieces.get_mut(first..) {
                Some([.., last]) if last.face == face => {}
                Some([.., last]) => {
                    last.run.text.end = at;
                    let text = at..run.text.end;
                    let run = Run {
                        text,
                        ..run.clone()
                    };
                    pieces.push(Piece { run, face });
                }
                _ => pieces.push(Piece {
                    run: run.clone(),
                    face,
                }),
            };
            for (at, unit) in units(text.get(run.text.clone())?) {
                // What draws nothing goes with what it is beside.
                if unit.chars().all(default_ignorable) {
                    continue;
                }
                let at = run.text.start + at;
                if let Some(face) = self.choose(&text, at, unit, run.script) {
                    take(at, face);
                    continue;
                }
                // No font draws the word as it is joined: each cluster of it is drawn
                // in one that draws it.
                for (within, cluster) in clusters(unit) {
                    let at = at + within;
                    if !cluster.chars().all(default_ignorable) {
                        take(at, self.choose(&text, at, cluster, run.script)?);
                    }
                }
            }
        }
        Some(Readied {
            level: paragraph.base_level(),
            text,
            pieces: Some(pieces),
        })
    }

    /// The font a line of characters it has a byte for is set in.
    fn first(&self) -> Option<Rc<dyn Face>> {
        if self.faces.borrow().is_empty() {
            for tier in [Tier::Document, Tier::Standard] {
                if !self.tier(tier).is_empty() {
                    break;
                }
            }
        }
        self.face(0)
    }

    fn face(&self, index: usize) -> Option<Rc<dyn Face>> {
        self.faces.borrow().get(index).cloned()
    }

    fn add(&self, face: Rc<dyn Face>) -> usize {
        let mut faces = self.faces.borrow_mut();
        faces.push(face);
        faces.len() - 1
    }

    /// A name for a font the form's `/DR` has none for: `T1` and up.
    fn name(&self, after: usize) -> Vec<u8> {
        let number = self.faces.borrow().len() + after + 1;
        let name = format!("T{number}").into_bytes();
        if name == self.asked.name {
            return [&name, b"a".as_slice()].concat();
        }
        name
    }

    /// The fonts of `tier`, which is any but [`Tier::StandIn`], made the first time it
    /// is asked.
    fn tier(&self, tier: Tier) -> Vec<usize> {
        if let Some(found) = self.tiers.borrow().get(&tier) {
            return found.clone();
        }
        let doc = self.doc;
        let faces: Vec<Rc<dyn Face>> = match tier {
            Tier::Document => match &self.asked.found {
                Some((entry, dict, font)) => {
                    let mut faces = if font.is_vertical() {
                        Vec::new()
                    } else {
                        of_document(doc, &self.asked.name, entry, dict, font)
                    };
                    if let Some(own) = Own::over(doc, &self.name(faces.len()), font) {
                        faces.push(Rc::new(own));
                    }
                    faces
                }
                None => Vec::new(),
            },
            Tier::Standard => {
                let text = self.asked.cut.standard();
                let of = |name: &[u8], base_font| standard(doc, name, base_font, None, false);
                match (&self.asked.found, self.asked.symbols()) {
                    (Some(_), _) => vec![of(&self.name(0), text)],
                    (None, None) => vec![of(&self.asked.name, text)],
                    (None, Some(symbols)) => vec![
                        standard(doc, &self.asked.name, symbols, None, true),
                        of(&self.name(1), text),
                    ],
                }
            }
            Tier::Latin => {
                let encoding = Some(latin(doc));
                let base_font = self.asked.cut.standard();
                vec![standard(doc, &self.name(0), base_font, encoding, false)]
            }
            Tier::StandIn => Vec::new(),
            Tier::Symbols => ["Symbol", "ZapfDingbats"]
                .iter()
                .enumerate()
                .map(|(at, base_font)| standard(doc, &self.name(at), base_font, None, false))
                .collect(),
            Tier::Registered => {
                let first = self.region.get();
                let rest = [GB, CNS, JAPAN, KOREA]
                    .into_iter()
                    .filter(|region| Some(*region) != first);
                first
                    .into_iter()
                    .chain(rest)
                    .enumerate()
                    .filter_map(|(at, region)| registered(&self.name(at), region))
                    .collect()
            }
        };
        let found: Vec<usize> = faces.into_iter().map(|face| self.add(face)).collect();
        self.tiers.borrow_mut().insert(tier, found.clone());
        found
    }

    /// The face the view stands in for `drawn`, which is in `text` at `at`.
    fn stand_in(&self, text: &str, at: usize, drawn: &str) -> Option<usize> {
        let near = |index: usize| {
            let mut index = index.min(text.len());
            while !text.is_char_boundary(index) {
                index -= 1;
            }
            index
        };
        let start = near(at.saturating_sub(BESIDE));
        let end = near(at + drawn.len() + BESIDE);
        let found = self.doc.stand_ins()?.stand_in(&StandInAsked {
            drawn,
            text: text.get(start..end)?,
            at: at - start,
            language: self.asked.language.as_deref(),
            collection: self.region.get().and_then(|region| {
                let collection = COLLECTIONS.get(region)?;
                Some(("Adobe", collection.ordering))
            }),
            base_font: &self.asked.base_font,
            serif: self.asked.cut.serif,
            fixed_pitch: self.asked.cut.fixed_pitch,
            bold: self.asked.cut.bold,
            italic: self.asked.cut.italic,
        })?;
        let known = self
            .faces
            .borrow()
            .iter()
            .position(|face| face.stands_in() == Some(found.base_font.as_str()));
        match known {
            Some(index) => Some(index),
            None => Some(self.add(stood_in(&self.name(0), &found)?)),
        }
    }

    /// The font that draws `drawn`, a cluster or a joined word that is in `text` at `at`
    /// among text of `script`.
    fn choose(&self, text: &str, at: usize, drawn: &str, script: Script) -> Option<usize> {
        let known = |chosen: &HashMap<Script, HashMap<Box<str>, Option<usize>>>| {
            chosen.get(&script)?.get(drawn).copied()
        };
        if let Some(found) = known(&self.chosen.borrow()) {
            return found;
        }
        let found = self.find(text, at, drawn, |index, _| Some(index));
        self.chosen
            .borrow_mut()
            .entry(script)
            .or_default()
            .insert(drawn.into(), found);
        found
    }

    /// What `accept` makes of the first font it takes of those that draw `drawn`, which
    /// is in `text` at `at`.
    fn find<T>(
        &self,
        text: &str,
        at: usize,
        drawn: &str,
        mut accept: impl FnMut(usize, &dyn Face) -> Option<T>,
    ) -> Option<T> {
        for tier in TIERS {
            let faces = if tier == Tier::StandIn {
                self.stand_in(text, at, drawn).into_iter().collect()
            } else {
                self.tier(tier)
            };
            for index in faces {
                let face = self.face(index)?;
                if face.draws(drawn) {
                    if let Some(found) = accept(index, &*face) {
                        return Some(found);
                    }
                }
            }
        }
        None
    }

    /// `run` of `text` in the font `face`, or in the first of all that has a code for
    /// every glyph the run takes, its clusters joined as they are.
    fn set(&self, text: &str, run: &Run, face: usize, size: f64) -> (usize, ShapedLine) {
        if let Some(line) = self.face(face).and_then(|face| face.set(text, run, size)) {
            return (face, line);
        }
        let slice = text.get(run.text.clone()).unwrap_or("");
        let visible = |cluster: &str| !cluster.chars().all(default_ignorable);
        let joined = clusters(slice)
            // A column has no other font to go to.
            .find(|(_, cluster)| visible(cluster) && !self.columns)
            .and_then(|(at, cluster)| {
                self.find(text, run.text.start + at, cluster, |index, face| {
                    Some((index, face.set(text, run, size)?))
                })
            });
        joined.unwrap_or_else(|| {
            self.undrawn.set(true);
            (face, ShapedLine::default())
        })
    }

    /// How wide the first font's byte for `c` is at `size`.
    fn byte_advance(&self, c: char, size: f64) -> f64 {
        let faces = self.faces.borrow();
        let width = || {
            let face = faces.first()?;
            Some(face.width(u32::from(*face.bytes()?.get(&c)?)))
        };
        width().map_or(0.0, |width| width * size / 1000.0)
    }

    /// `range` of `readied` as one line at `size`.
    fn line_of<'t>(&self, readied: &'t Readied, range: Range<usize>, size: f64) -> Line<'t> {
        let text = readied.text.get(range.clone()).unwrap_or("");
        let Some(pieces) = &readied.pieces else {
            return Line {
                text,
                drawn: Cow::Borrowed(text),
                length: text.chars().map(|c| self.byte_advance(c, size)).sum(),
                sets: None,
            };
        };

        // A line broken at a soft hyphen shows it (UAX #14, §5.4).
        let rest = readied.text.get(range.end..).unwrap_or("");
        let broken = text.ends_with(SOFT_HYPHEN) && !rest.is_empty() && !rest.starts_with(' ');
        // UAX #9's L1: the white space a line ends in is at its paragraph's level.
        let hangs = if broken {
            range.end
        } else {
            range.start + text.trim_end_matches(is_at_an_end).len()
        };
        let mut runs: Vec<(Run, usize)> = Vec::new();
        for (part, level) in [
            (range.start..hangs, None),
            (hangs..range.end, Some(readied.level)),
        ] {
            let first = pieces.partition_point(|piece| piece.run.text.end <= part.start);
            let within = pieces
                .iter()
                .skip(first)
                .take_while(|piece| piece.run.text.start < part.end);
            runs.extend(within.map(|piece| {
                let start = piece.run.text.start.max(part.start) - range.start;
                let run = Run {
                    text: start..piece.run.text.end.min(part.end) - range.start,
                    level: level.unwrap_or(piece.run.level),
                    ..piece.run.clone()
                };
                (run, piece.face)
            }));
        }
        let mut drawn = Cow::Borrowed(text);
        if let Some((last, _)) = runs.last().filter(|_| broken) {
            let hyphen = Run {
                text: text.len()..text.len() + 1,
                ..last.clone()
            };
            let with = format!("{text}-");
            let face = if self.columns {
                self.face(0).filter(|face| face.draws("-")).map(|_| 0)
            } else {
                self.choose(&with, text.len(), "-", hyphen.script)
            };
            if let Some(face) = face {
                drawn = Cow::Owned(with);
                runs.push((hyphen, face));
            }
        }

        let levels: Vec<Level> = runs.iter().map(|(run, _)| run.level).collect();
        let mut sets = Vec::with_capacity(runs.len());
        let mut pen = 0.0;
        for (run, face) in reorder(&levels).into_iter().filter_map(|at| runs.get(at)) {
            let (face, mut line) = self.set(&drawn, run, *face, size);
            for glyph in &mut line.glyphs {
                glyph.x += pen;
            }
            pen += line.advance;
            sets.push(Set {
                face,
                text: run.text.clone(),
                forward: run.direction().is_forward(),
                glyphs: line.glyphs,
            });
        }
        Line {
            text,
            drawn,
            length: pen * size / 1000.0,
            sets: Some(sets),
        }
    }

    /// The first paragraph of `text` on one line at `size`.
    pub(super) fn line<'t>(&self, text: &'t Text, size: f64) -> Option<Line<'t>> {
        let readied = text.paragraphs.first()?;
        Some(self.line_of(readied, 0..readied.text.len(), size))
    }

    /// Breaks `text` into the lines a box `width` wide holds at `size` (12.7.3.3's
    /// multiline layout), handing each to `each` in order until it returns `false`: one
    /// for each of its paragraphs at least, broken as [`wrap`] says. Only what `each`
    /// is handed, and little more, is shaped.
    pub(super) fn wrap(
        &self,
        text: &Text,
        size: f64,
        width: f64,
        each: &mut dyn FnMut(&Line<'_>) -> bool,
    ) {
        for readied in &text.paragraphs {
            let mut measured = Measured {
                face: self,
                readied,
                size,
                widths: Vec::new(),
            };
            let more = wrap(&readied.text, &mut measured, width, &mut |line| {
                each(&self.line_of(readied, line, size))
            });
            if !more {
                return;
            }
        }
    }

    /// Selects the font a line begins in, or the first where it is drawn as bytes.
    pub(super) fn begin(
        &self,
        out: &mut Vec<u8>,
        line: Option<&Line<'_>>,
        size: f64,
        selected: &mut Vec<u8>,
    ) {
        let face = line
            .and_then(|line| line.sets.as_ref()?.first())
            .map_or(0, |set| set.face);
        // The first font is one there is, whatever was asked of it.
        self.first();
        self.select(out, face, size, selected);
    }

    fn select(&self, out: &mut Vec<u8>, index: usize, size: f64, selected: &mut Vec<u8>) {
        let Some(face) = self.face(index) else {
            return;
        };
        self.used.borrow_mut().insert(index);
        if selected.as_slice() != face.name() {
            selected.clear();
            selected.extend_from_slice(face.name());
            // Escaped as the resource key is (7.3.5), so the two still name one font
            // when the name holds a delimiter.
            crate::write::write_name(out, face.name());
            out.push(b' ');
            op(out, &[size], b"Tf");
        }
    }

    /// Shows `line` from where the text matrix is, or, in columns, from `top`.
    ///
    /// Where what a reader takes its codes for, in the order they are drawn, is not the
    /// line, the line is a span that says what it is (14.9.4).
    pub(super) fn show(
        &self,
        out: &mut Vec<u8>,
        line: &Line<'_>,
        size: f64,
        top: (f64, f64),
        selected: &mut Vec<u8>,
    ) {
        let mut read = String::new();
        match &line.sets {
            None => {
                let faces = self.faces.borrow();
                if let Some((face, bytes)) =
                    faces.first().and_then(|face| Some((face, face.bytes()?)))
                {
                    let codes = line.text.chars().filter_map(|c| bytes.get(&c));
                    read.extend(codes.map(|code| face.reads(u32::from(*code))));
                }
            }
            Some(sets) => {
                for set in sets {
                    let Some(face) = self.face(set.face) else {
                        continue;
                    };
                    for (glyph, says) in set.glyphs.iter().zip(set.says(&line.drawn)) {
                        face.keep(glyph, says);
                        read.push_str(&face.reads(glyph.code));
                    }
                }
            }
        }
        let span = read != line.text;
        if span {
            let text = crate::text_string::encode_text_string(line.text, (1, 7));
            out.extend_from_slice(b"/Span <</ActualText ");
            crate::write::write_string(out, &text);
            out.extend_from_slice(b">> BDC\n");
        }
        match &line.sets {
            None => {
                self.select(out, 0, size, selected);
                let faces = self.faces.borrow();
                if let Some(bytes) = faces.first().and_then(|face| face.bytes()) {
                    shown_string(out, line.text, bytes);
                }
            }
            Some(sets) => {
                let mut pen = Pen::default();
                for set in sets {
                    let Some(face) = self.face(set.face) else {
                        continue;
                    };
                    self.select(out, set.face, size, selected);
                    if let Some(font) = face.column().filter(|_| self.columns) {
                        fill::write_column(out, font, &set.glyphs, top.0, top.1, size);
                    } else {
                        fill::write_glyphs(
                            out,
                            |code| face.width(code),
                            &set.glyphs,
                            size,
                            &mut pen,
                        );
                    }
                }
                pen.settle(out);
            }
        }
        if span {
            out.extend_from_slice(b"EMC\n");
        }
    }

    /// Hands `look` the fonts its content selects, once all of its text is written.
    ///
    /// `None` where some of the text has no font that draws it as it is joined, and so
    /// the look is not to be drawn.
    pub(super) fn finish(&self, look: &mut Look) -> Option<()> {
        if self.undrawn.get() {
            return None;
        }
        let mut named: BTreeSet<Vec<u8>> = BTreeSet::new();
        for index in self.used.borrow().iter() {
            let face = self.face(*index)?;
            if named.insert(face.name().to_vec()) {
                let resource = face.resource(self.doc, &mut look.objects);
                look.resource(b"Font", face.name(), resource);
            }
        }
        Some(())
    }
}

/// All of `text` as a run down a column.
fn column_of(text: &str) -> Run {
    Run {
        text: 0..text.len(),
        script: Script::Common,
        level: Level::LTR,
        orientation: Orientation::Upright,
    }
}

/// Whether UAX #9's L1 puts `c` at its paragraph's level where a line ends in it.
fn is_at_an_end(c: char) -> bool {
    matches!(
        bidi_class(c),
        BidiClass::WS
            | BidiClass::FSI
            | BidiClass::LRI
            | BidiClass::RLI
            | BidiClass::PDI
            | BidiClass::LRE
            | BidiClass::RLE
            | BidiClass::LRO
            | BidiClass::RLO
            | BidiClass::PDF
            | BidiClass::BN
    )
}

/// `paragraph` as it is drawn: a tab is a space, and no other control character is
/// anything.
fn readable(paragraph: &str) -> String {
    paragraph
        .chars()
        .filter(|c| *c == '\t' || !c.is_control())
        .map(|c| if c == '\t' { ' ' } else { c })
        .collect()
}

impl Set {
    /// What each of its glyphs stands for: the first of a cluster's, as it is read, for
    /// all of the cluster, and any other for nothing.
    fn says<'t>(&self, line: &'t str) -> Vec<&'t str> {
        let starts: BTreeSet<usize> = self.glyphs.iter().map(|glyph| glyph.cluster).collect();
        let mut says = vec![""; self.glyphs.len()];
        let mut said = BTreeSet::new();
        let mut say = |at: usize| {
            let start = self.glyphs.get(at).map_or(0, |glyph| glyph.cluster);
            if said.insert(start) {
                let end = starts
                    .range(start + 1..)
                    .next()
                    .map_or(self.text.end, |next| *next);
                if let (Some(slot), Some(text)) = (says.get_mut(at), line.get(start..end)) {
                    *slot = text;
                }
            }
        };
        if self.forward {
            (0..self.glyphs.len()).for_each(&mut say);
        } else {
            (0..self.glyphs.len()).rev().for_each(&mut say);
        }
        says
    }
}

/// A paragraph measured as far as its lines have been broken.
struct Measured<'m, 'd> {
    face: &'m Typeface<'d>,
    readied: &'m Readied,
    size: f64,
    /// How far each character takes the line, by its byte: a cluster's first all of it.
    widths: Vec<f64>,
}

impl Measured<'_, '_> {
    /// Measures what comes next, or says that nothing does.
    fn reach(&mut self, pieces: &[Piece]) -> bool {
        let from = self.widths.len();
        let next = pieces.partition_point(|piece| piece.run.text.end <= from);
        let Some(piece) = pieces.get(next) else {
            return false;
        };
        let text = &self.readied.text;
        let start = from.max(piece.run.text.start);
        let end = start + window(text.get(start..piece.run.text.end).unwrap_or(""));
        let run = Run {
            text: start..end,
            ..piece.run.clone()
        };
        let (_, line) = self.face.set(text, &run, piece.face, self.size);
        self.widths.resize(end.max(from + 1), 0.0);
        for glyph in &line.glyphs {
            if let Some(width) = self.widths.get_mut(glyph.cluster) {
                *width += glyph.advance * self.size / 1000.0;
            }
        }
        true
    }
}

/// How much of `run` is measured at once: to the last space in [`MEASURED`] bytes of it,
/// or to the last cluster where there is no space.
fn window(run: &str) -> usize {
    if run.len() <= MEASURED {
        return run.len();
    }
    let mut last = 0;
    let mut space = 0;
    for (at, cluster) in clusters(run) {
        let end = at + cluster.len();
        if end > MEASURED && last > 0 {
            break;
        }
        last = end;
        if cluster == " " {
            space = end;
        }
    }
    if space > 0 {
        space
    } else {
        last
    }
}

impl Measure for Measured<'_, '_> {
    fn advance(&mut self, at: usize, c: char) -> f64 {
        let Some(pieces) = &self.readied.pieces else {
            return self.face.byte_advance(c, self.size);
        };
        while self.widths.len() <= at && self.reach(pieces) {}
        self.widths.get(at).copied().unwrap_or(0.0)
    }

    fn length(&mut self, line: Range<usize>) -> Option<f64> {
        self.readied.pieces.as_ref()?;
        Some(self.face.line_of(self.readied, line, self.size).length)
    }
}

/// Writes `line` as a literal string (7.3.4.2) of the bytes `codes` gives
/// its characters, and shows it.
fn shown_string(out: &mut Vec<u8>, line: &str, codes: &HashMap<char, u8>) {
    out.push(b'(');
    for code in line.chars().filter_map(|c| codes.get(&c)) {
        match code {
            b'(' | b')' | b'\\' => {
                out.push(b'\\');
                out.push(*code);
            }
            // A bare carriage return in a literal string is read back as a
            // line feed.
            b'\r' => out.extend_from_slice(b"\\r"),
            _ => out.push(*code),
        }
    }
    out.extend_from_slice(b") Tj\n");
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::super::own::{StandIn, StandIns};
    use super::super::tests::{
        form_doc, form_doc_saying, helvetica_form, lines_in, name_in, parsed,
    };
    use super::super::{synthesize, Drawn};
    use super::*;
    use crate::doc::CosDocument;
    use crate::edit::DocumentEditor;
    use crate::object::ObjRef;
    use crate::write::Written;
    use crate::written_support::authored;

    /// A TrueType program with a glyph for each of `glyphs`, from 1 up, in a 1000-unit em:
    /// a box, and as far to the next as it says.
    fn truetype(glyphs: &[(char, u16)]) -> Vec<u8> {
        let words = |values: &[i32]| -> Vec<u8> {
            let each = values.iter().map(|value| (*value as u16).to_be_bytes());
            each.flatten().collect()
        };
        let count = glyphs.len() as i32 + 1;
        // One contour of four points on the curve, each delta a word.
        let mut outline = words(&[1, 0, 0, 400, 700, 3, 0, 0x0101, 0x0101]);
        outline.extend(words(&[0, 400, 0, -400, 0, 0, 700, 0, 0]));
        let mut loca = vec![0u32, 0];
        loca.extend((1..=glyphs.len()).map(|glyph| (glyph * outline.len()) as u32));

        let mut head = vec![0u8; 54];
        head[..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
        head[18..20].copy_from_slice(&words(&[1000]));
        head[36..44].copy_from_slice(&words(&[0, 0, 400, 700]));
        // `loca` holds four bytes a glyph.
        head[50..52].copy_from_slice(&words(&[1]));
        let mut hhea = vec![0u8; 36];
        hhea[..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        hhea[4..8].copy_from_slice(&words(&[800, -200]));
        hhea[34..].copy_from_slice(&words(&[count]));
        let mut maxp = vec![0u8; 32];
        maxp[..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        maxp[4..6].copy_from_slice(&words(&[count]));
        let mut hmtx = words(&[500, 0]);
        for (_, advance) in glyphs {
            hmtx.extend(words(&[i32::from(*advance), 0]));
        }

        let mut mapped: Vec<(u32, u32)> = glyphs
            .iter()
            .zip(1..)
            .map(|((c, _), glyph)| (u32::from(*c), glyph))
            .collect();
        mapped.sort_unstable();
        // One format 12 subtable, for (3,10).
        let mut cmap = words(&[0, 1, 3, 10, 0, 12, 12, 0]);
        let groups = mapped.len() as u32;
        cmap.extend(
            [16 + 12 * groups, 0, groups]
                .into_iter()
                .flat_map(u32::to_be_bytes),
        );
        for (c, glyph) in mapped {
            cmap.extend([c, c, glyph].into_iter().flat_map(u32::to_be_bytes));
        }

        let tables = [
            (b"cmap", cmap),
            (b"glyf", outline.repeat(glyphs.len())),
            (b"head", head),
            (b"hhea", hhea),
            (b"hmtx", hmtx),
            (
                b"loca",
                loca.into_iter().flat_map(u32::to_be_bytes).collect(),
            ),
            (b"maxp", maxp),
        ];
        let mut out = 0x0001_0000u32.to_be_bytes().to_vec();
        out.extend(words(&[tables.len() as i32, 0, 0, 0]));
        let mut at = 12 + 16 * tables.len();
        let mut body = Vec::new();
        for (tag, mut table) in tables {
            let entry = [0, at as u32, table.len() as u32];
            out.extend_from_slice(tag);
            out.extend(entry.into_iter().flat_map(u32::to_be_bytes));
            table.resize(table.len().next_multiple_of(4), 0);
            at += table.len();
            body.extend(table);
        }
        out.extend(body);
        out
    }

    /// The text of a stream object of `data`.
    fn stream(data: &[u8]) -> String {
        let hex: String = data.iter().map(|byte| format!("{byte:02X}")).collect();
        format!(
            "<< /Length {} /Filter /ASCIIHexDecode >>\nstream\n{hex}>\nendstream",
            hex.len() + 1
        )
    }

    /// A free text annotation in `/font` at ten points, with `entries` besides.
    fn free_text(doc: &CosDocument, font: &str, contents: &str, entries: &str) -> Dict {
        let hex: String = contents
            .encode_utf16()
            .map(|unit| format!("{unit:04X}"))
            .collect();
        parsed(
            doc,
            &format!(
                "<< /Subtype /FreeText /Rect [10 10 190 100] /DA (/{font} 10 Tf 0 g) \
                 /Contents <FEFF{hex}> {entries} >>"
            ),
        )
    }

    fn drawn(doc: &CosDocument, font: &str, contents: &str, entries: &str) -> Option<Drawn> {
        synthesize(doc, &free_text(doc, font, contents, entries))
    }

    /// Codes in a font, as [`lines_in`] reads them.
    fn codes(font: &str, codes: &[u8]) -> (String, Vec<u8>) {
        (font.to_owned(), codes.to_vec())
    }

    /// The dictionary `value` of a look's names: written there, or an object it brings.
    fn own(drawn: &Drawn, value: Option<&Object>) -> Dict {
        match value.expect("an entry") {
            Object::Dict(dict) => dict.clone(),
            Object::Ref(r) => {
                let made = drawn.objects.iter().find(|(number, _)| number == r);
                match made.map(|(_, object)| object) {
                    Some(Written::Object(Object::Dict(dict))) => dict.clone(),
                    Some(Written::Stream(stream)) => stream.dict.clone(),
                    _ => panic!("{r:?} is no dictionary the look brings"),
                }
            }
            other => panic!("{other:?} is no dictionary"),
        }
    }

    /// The font a look names `name`: one it brings, or the document's.
    fn font_of(doc: &CosDocument, drawn: &Drawn, name: &str) -> Dict {
        let fonts = drawn
            .form
            .dict
            .get_dict(crate::name::Name::RESOURCES)
            .and_then(|resources| resources.get_dict(doc.intern(b"Font")))
            .expect("its fonts");
        let font = fonts.get(doc.intern(name.as_bytes())).expect("the font");
        let brought = |r: &ObjRef| drawn.objects.iter().any(|(number, _)| number == r);
        if font.as_objref().is_some_and(|r| !brought(&r)) {
            return doc.resolve(font).as_dict().cloned().expect("a font");
        }
        own(drawn, Some(font))
    }

    /// Each character is in the font asked for where that has it, and otherwise in the
    /// first that does: the standard Latin set's names WinAnsiEncoding has no code for,
    /// Symbol, ZapfDingbats, and a font of a registered collection, whose objects the look
    /// brings with it under numbers its document does not use.
    #[cfg(feature = "cmap-predefined")]
    #[test]
    fn what_a_font_lacks_is_in_the_next_that_has_it() {
        let doc = helvetica_form();
        let look = drawn(&doc, "Helv", "a\u{141}\u{3A9}\u{2708}\u{4E2D}b", "").expect("drawn");
        assert_eq!(
            lines_in(&look.form.data),
            [[
                codes("Helv", b"a"),
                codes("T3", &[1]),
                codes("T4", b"W"),
                codes("T5", b"("),
                codes("T6", &[0x4E, 0x2D]),
                codes("Helv", b"b"),
            ]]
        );
        let base_font = |name: &str| name_in(&doc, &font_of(&doc, &look, name), b"BaseFont");
        for (name, want) in [
            ("Helv", "Helvetica"),
            ("T3", "Helvetica"),
            ("T4", "Symbol"),
            ("T5", "ZapfDingbats"),
            ("T6", "STSong-Light"),
        ] {
            assert_eq!(base_font(name).as_deref(), Some(want), "{name}");
        }

        let region = font_of(&doc, &look, "T6");
        assert_eq!(
            name_in(&doc, &region, b"Encoding").as_deref(),
            Some("UniGB-UTF16-H")
        );
        let descendants = region.get(doc.intern(b"DescendantFonts")).cloned();
        let descendants = descendants.expect("its descendant");
        let descendant = own(&look, descendants.as_array().and_then(|each| each.first()));
        let system = own(&look, descendant.get(doc.intern(b"CIDSystemInfo")));
        let ordering = system.get(doc.intern(b"Ordering")).cloned();
        assert_eq!(
            ordering.and_then(|value| value.as_string().map(|s| s.bytes.clone())),
            Some(b"GB1".to_vec())
        );
        let says = region.get_ref(doc.intern(b"ToUnicode")).expect("its text");
        let says = look.objects.iter().find(|(made, _)| *made == says);
        let Some((_, Written::Stream(says))) = says else {
            panic!("its /ToUnicode is a stream");
        };
        let says = String::from_utf8_lossy(&says.data);
        assert!(says.contains("1 beginbfchar\n<4E2D> <4E2D>\n"), "{says}");
        let first = doc.max_object_number() + 1;
        let numbers: Vec<u32> = look.objects.iter().map(|(r, _)| r.num).collect();
        assert_eq!(numbers, [first, first + 1, first + 2, first + 3]);
    }

    /// An ideograph is in the font of the collection the text's language says it is
    /// written in, the annotation's or else the document's, or that its other characters
    /// do.
    #[cfg(feature = "cmap-predefined")]
    #[test]
    fn a_texts_language_says_which_region_an_ideograph_is_of() {
        let plain = helvetica_form();
        let base_font = |doc: &CosDocument, contents: &str, entries: &str| {
            let look = drawn(doc, "Helv", contents, entries).expect("drawn");
            let (font, _) = lines_in(&look.form.data)[0][0].clone();
            name_in(doc, &font_of(doc, &look, &font), b"BaseFont").expect("a name")
        };
        for (contents, language, want) in [
            ("\u{4E2D}", "", "STSong-Light"),
            ("\u{4E2D}", "/Lang (zh-Hans-CN)", "STSong-Light"),
            ("\u{4E2D}", "/Lang (zh-TW)", "MSung-Light"),
            ("\u{4E2D}", "/Lang (ja)", "HeiseiMin-W3"),
            ("\u{4E2D}", "/Lang (ko-KR)", "HYSMyeongJo-Medium"),
            ("\u{4E2D}\u{306E}", "", "HeiseiMin-W3"),
            ("\u{4E2D}\u{AC00}", "", "HYSMyeongJo-Medium"),
            ("\u{4E2D}\u{3105}", "", "MSung-Light"),
            ("\u{4E2D}\u{306E}", "/Lang (ko)", "HYSMyeongJo-Medium"),
        ] {
            assert_eq!(
                base_font(&plain, contents, language),
                want,
                "{contents} {language}"
            );
        }
    }

    /// The cut a font's name says, or its descriptor's flags where the name does not: the
    /// standard text face what it lacks is in.
    #[test]
    fn a_fonts_name_says_which_standard_face_is_nearest() {
        for (name, flags, want) in [
            ("Helvetica", 0, "Helvetica"),
            ("Arial-BoldItalicMT", 0, "Helvetica-BoldOblique"),
            ("TimesNewRomanPSMT", 0, "Times-Roman"),
            ("Georgia,Italic", 0, "Times-Italic"),
            ("CourierNew", 0, "Courier"),
            ("DejaVuSansMono-Bold", 0, "Courier-Bold"),
            ("OpenSans-Semibold", 0, "Helvetica-Bold"),
            // FixedPitch, Serif, Italic and ForceBold are bits 1, 2, 7 and 19.
            ("Unknown", 1, "Courier"),
            ("Unknown", 2, "Times-Roman"),
            ("Unknown", 1 << 6, "Helvetica-Oblique"),
            ("Unknown", 1 << 18 | 2, "Times-Bold"),
            // What the name says is not the flags' to change.
            ("SomeSans", 2, "Helvetica"),
        ] {
            assert_eq!(Cut::of(name, flags).standard(), want, "{name} {flags}");
        }
    }

    /// Text that reads from the right is drawn from the left, the numbers in it as they
    /// are read, and is said to be what it is (14.9.4); text whose codes read back in the
    /// order they are drawn needs no saying.
    #[test]
    fn text_from_the_right_is_drawn_from_the_left_and_says_what_it_is() {
        let doc = form_doc(
            "/He 4 0 R",
            &[
                "<< /Type /Font /Subtype /Type1 /BaseFont /Hebrew /FirstChar 65 /LastChar 66 \
               /Widths [500 600] /Encoding << /Type /Encoding /BaseEncoding /WinAnsiEncoding \
               /Differences [65 /uni05D0 /uni05D1] >> >>",
            ],
        );
        let look = drawn(&doc, "He", "\u{5D0}\u{5D1} 12", "").expect("drawn");
        assert_eq!(
            lines_in(&look.form.data),
            [[codes("T2", b"12 "), codes("He", b"BA")]]
        );
        let content = String::from_utf8(look.form.data).expect("operators");
        assert!(
            content.contains("/Span <</ActualText <FEFF05D005D1002000310032>>> BDC\n"),
            "{content}"
        );
        assert!(content.contains("EMC\n"), "{content}");
        let plain = drawn(&doc, "He", "\u{5D0}", "").expect("drawn");
        let content = String::from_utf8(plain.form.data).expect("operators");
        assert!(!content.contains("ActualText"), "{content}");
    }

    /// A soft hyphen is where a word can be broken: a hyphen where it is, and nothing
    /// where it is not (UAX #14, §5.4).
    #[test]
    fn a_word_is_broken_at_its_soft_hyphen() {
        let doc = helvetica_form();
        let lines = |width: f64| {
            let entries = format!("/BS << /W 0 >> /RD [0 0 {} 0]", 180.0 - width);
            let look = drawn(&doc, "Helv", "inter\u{AD}national", &entries).expect("drawn");
            lines_in(&look.form.data)
        };
        assert_eq!(lines(180.0), [[codes("Helv", b"international")]]);
        assert_eq!(
            lines(50.0),
            [[codes("Helv", b"inter-")], [codes("Helv", b"national")]]
        );
    }

    /// Letters that join, make conjuncts or are drawn before the letter they follow are
    /// not drawn where nothing at hand has a program to shape them through.
    #[test]
    fn letters_nothing_can_shape_are_not_drawn() {
        let doc = helvetica_form();
        for text in ["\u{628}\u{62A}", "\u{915}\u{93F}", "\u{915}\u{94D}\u{937}"] {
            assert!(drawn(&doc, "Helv", text, "").is_none(), "{text}");
        }
    }

    /// A glyph a simple TrueType font has no byte for is reached through a composite font
    /// over the program the file has already, which is not written again.
    #[test]
    fn a_glyph_without_a_byte_is_drawn_from_the_program_the_file_has() {
        let program = truetype(&[('a', 500), ('\u{416}', 900)]);
        let doc = form_doc(
            "/F1 4 0 R",
            &[
                "<< /Type /Font /Subtype /TrueType /BaseFont /ABCDEF+Boxes /FirstChar 97 \
                 /LastChar 97 /Widths [500] /Encoding /WinAnsiEncoding /FontDescriptor 5 0 R >>",
                "<< /Type /FontDescriptor /FontName /ABCDEF+Boxes /Flags 32 \
                 /FontBBox [0 0 400 700] /ItalicAngle 0 /Ascent 800 /Descent -200 \
                 /CapHeight 700 /StemV 80 /FontFile2 6 0 R >>",
                &stream(&program),
            ],
        );
        let look = drawn(&doc, "F1", "a\u{416}a", "").expect("drawn");
        assert_eq!(
            lines_in(&look.form.data),
            [[codes("F1", b"a"), codes("T2", &[0, 2]), codes("F1", b"a")]]
        );
        let font = font_of(&doc, &look, "T2");
        assert_eq!(
            name_in(&doc, &font, b"BaseFont").as_deref(),
            Some("ABCDEF+Boxes")
        );
        let descendants = font.get(doc.intern(b"DescendantFonts")).cloned();
        let descendants = descendants.expect("its descendant");
        let descendant = own(&look, descendants.as_array().and_then(|each| each.first()));
        let widths = descendant.get(doc.intern(b"W")).cloned();
        assert_eq!(
            widths,
            Some(Object::Array(vec![
                Object::Int(2),
                Object::Array(vec![Object::Real(900.0)]),
            ]))
        );
        let descriptor = own(&look, descendant.get(doc.intern(b"FontDescriptor")));
        assert_eq!(
            descriptor.get_ref(doc.intern(b"FontFile2")),
            Some(ObjRef::new(6, 0))
        );
    }

    /// One face for every character it has, and what it was asked for.
    struct Lending {
        program: Arc<Vec<u8>>,
        asked: std::sync::Mutex<Vec<String>>,
    }

    impl StandIns for Lending {
        fn stand_in(&self, asked: &StandInAsked<'_>) -> Option<StandIn> {
            let mut seen = self.asked.lock().expect("one thread");
            seen.push(format!(
                "{} in {} at {}, {} {}{}{}{}, {:?} {:?}",
                asked.drawn,
                asked.text,
                asked.at,
                asked.base_font,
                if asked.serif { "s" } else { "" },
                if asked.fixed_pitch { "f" } else { "" },
                if asked.bold { "b" } else { "" },
                if asked.italic { "i" } else { "" },
                asked.language,
                asked.collection,
            ));
            Some(StandIn {
                base_font: "Lent".to_owned(),
                program: Arc::clone(&self.program),
            })
        }
    }

    /// What nothing of the document's draws is in a face the editor was given, where that
    /// has it: embedded, cut down to what is drawn, once an appearance, and its objects no
    /// other appearance's.
    #[test]
    fn what_nothing_draws_is_in_a_face_the_editor_was_given() {
        let doc = Arc::new(form_doc_saying(
            "",
            "/Helv 4 0 R",
            &[
                "<< /Type /Font /Subtype /Type1 /BaseFont /Times-BoldItalic \
               /Encoding /WinAnsiEncoding >>",
            ],
        ));
        let mut program = vec![('\u{416}', 900)];
        program.extend(('\u{430}'..='\u{44F}').map(|c| (c, 600)));
        let lending = Arc::new(Lending {
            program: Arc::new(truetype(&program)),
            asked: std::sync::Mutex::default(),
        });
        let mut editor = DocumentEditor::new(Arc::clone(&doc));
        editor.set_stand_ins(lending.clone());
        let mut fonts = Vec::new();
        for contents in ["a\u{416}\u{436}\u{436}", "\u{416}\u{E000}", "\u{416}a"] {
            let annotation = free_text(&doc, "Helv", contents, "/Lang (ru)");
            let added = editor.add_annotation(0, annotation).expect("added");
            let added = editor.get(added).and_then(|o| o.as_dict().cloned());
            let looks = added
                .as_ref()
                .and_then(|dict| dict.get_dict(editor.intern(b"AP")));
            fonts.push(looks.and_then(|looks| {
                let form = looks.get_ref(editor.intern(b"N"))?;
                let form = editor.get(form)?.as_dict()?.clone();
                let fonts = form
                    .get_dict(crate::name::Name::RESOURCES)?
                    .get_dict(editor.intern(b"Font"))?;
                fonts.get_ref(editor.intern(b"T4"))
            }));
        }
        let [Some(first), None, Some(last)] = fonts[..] else {
            panic!("{fonts:?}: the second has a character nothing draws");
        };
        assert_ne!(first, last, "an appearance's fonts are its own");
        assert_eq!(
            *lending.asked.lock().expect("one thread"),
            [
                "\u{416} in a\u{416}\u{436}\u{436} at 1, Times-BoldItalic sbi, Some(\"ru\") None",
                "\u{436} in a\u{416}\u{436}\u{436} at 3, Times-BoldItalic sbi, Some(\"ru\") None",
                "\u{416} in \u{416}\u{E000} at 0, Times-BoldItalic sbi, Some(\"ru\") None",
                "\u{E000} in \u{416}\u{E000} at 2, Times-BoldItalic sbi, Some(\"ru\") None",
                "\u{416} in \u{416}a at 0, Times-BoldItalic sbi, Some(\"ru\") None",
            ]
        );

        let saved = editor.save(&crate::WriteOptions::default());
        let saved = authored("annotations in a face the editor was given", saved);
        let read = |r: ObjRef| {
            let font = saved.get(r).expect("the font");
            let dict = font.as_dict().expect("a dictionary").clone();
            crate::font::read(&saved, &dict)
        };
        let font = read(first);
        assert!(font.base_font().ends_with("+Lent"), "{}", font.base_font());
        assert_eq!(font.to_unicode_text(1).as_deref(), Some("\u{416}"));
        assert_eq!(font.to_unicode_text(8).as_deref(), Some("\u{436}"));
        assert_eq!(font.width_of(1), (900.0, true));
        assert_eq!(font.width_of(8), (600.0, true));
        let embedded = font.program().expect("it is embedded").stream;
        let embedded = saved.stream_decoded(embedded).expect("its program");
        assert!(embedded.len() < lending.program.len());
        assert_eq!(read(last).to_unicode_codes(9), [1]);
    }

    /// **A function lends as a type does**: what an editor given one writes is, byte for byte,
    /// what one given a type of the same answers does.
    #[test]
    fn a_function_lends_as_a_type_does() {
        let doc = Arc::new(form_doc_saying(
            "",
            "/Helv 4 0 R",
            &["<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Encoding /WinAnsiEncoding >>"],
        ));
        let program = Arc::new(truetype(&[('\u{416}', 900)]));
        let lending = Lending {
            program: Arc::clone(&program),
            asked: std::sync::Mutex::default(),
        };
        let lent = move |asked: &StandInAsked<'_>| {
            let own = StandIn {
                base_font: "Lent".to_owned(),
                program: Arc::clone(&program),
            };
            (asked.drawn == "\u{416}").then_some(own)
        };
        let written = |faces: Option<Arc<dyn StandIns>>| {
            let mut editor = DocumentEditor::new(Arc::clone(&doc));
            if let Some(faces) = faces {
                editor.set_stand_ins(faces);
            }
            let annotation = free_text(&doc, "Helv", "a\u{416}", "");
            editor.add_annotation(0, annotation).expect("added");
            editor.save(&crate::WriteOptions::default())
        };
        let by_type = written(Some(Arc::new(lending)));
        assert!(by_type == written(Some(Arc::new(lent))), "another file");
        assert!(by_type != written(None), "neither was asked");
    }
}
