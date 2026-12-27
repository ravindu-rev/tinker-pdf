//! Rich text in a look (12.7.3.4): what is asked of whoever sets one, and what they set,
//! drawn as the look's own content (`docs/design/annotation-looks.md`, *Rich text*).
//!
//! This crate reads no markup. An editor is given somebody who does
//! ([`crate::edit::DocumentEditor::set_rich_texts`]), and where it has nobody, or a text
//! is one that they cannot set, the plain text beside it is what the look shows.

use crate::build::number;
use crate::copy::{Copies, CopyInto};
use crate::doc::CosDocument;
use crate::fill::{colour_of, finish_appearance, middle_baseline, operators, TextLayout};
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::page_content::{PageContent, INITIAL};
use crate::pages::{self, Rect};
use crate::resolve::Resolve;
use crate::source::ReadSince;
use crate::warn::WarningKind;
use crate::write::{StreamData, Written};

use super::entries::rgb_of;
use super::field::FieldBox;
use super::own::Objects;
use super::paint::{boxed, op, Point};
use super::text::{has_words, paragraphs, Quadding, Setting, CAPITAL, SIZES};
use super::typeface::Typeface;
use super::{form_of, resources_of, Drawn, Look};

/// The least side of a box that a text is set in, in points.
const LEAST_SIDE: f64 = 1.0;

/// The categories of a form's resources (7.8.3 Table 33) that content names things in.
const CATEGORIES: [&[u8]; 7] = [
    b"ExtGState",
    b"ColorSpace",
    b"Pattern",
    b"Shading",
    b"XObject",
    b"Font",
    b"Properties",
];

/// A rich text that a look is to show (12.7.3.4), and the box that it goes in.
#[derive(Clone, Copy)]
pub struct RichTextAsked<'a> {
    /// The document that the look is of, as its editor has it. The fonts of its form, in
    /// `/DR`, are the first that a family of the text's is looked for among.
    pub doc: &'a dyn Resolve,
    /// The text: an annotation's `/RC`, or a field's `/RV`.
    pub text: &'a str,
    /// The default style beside it, its `/DS`.
    pub default_style: &'a str,
    /// The language of the annotation, or else of its document, a BCP 47 tag (14.9.2).
    pub language: Option<&'a str>,
    /// The name that the form's `/DR` has the font by that the `/DA` beside the text
    /// names. What a `/DA` says is for what neither the text nor its default style does.
    pub font: &'a [u8],
    /// The name of that font, without a subset's tag.
    pub base_font: &'a str,
    /// Whether that font is bold.
    pub bold: bool,
    /// Whether that font is italic.
    pub italic: bool,
    /// The size that the `/DA` sets, in points; or where it leaves one to be chosen, those
    /// that are tried, the largest first: the first at which all of the text is in the box
    /// is taken, or no more of it is past an edge than at the last.
    pub sizes: &'a [f64],
    /// The colour that the `/DA` sets, in sRGB, each part from 0 to 1.
    pub color: [f64; 3],
    /// The edge that lines keep to, a `/Q`: 0 for the left, 1 for the middle and 2 for the
    /// right.
    pub quadding: u8,
    /// How its lines go in the box.
    pub lines: RichTextLines,
    /// How wide the box is, in points.
    pub width: f64,
    /// How high it is.
    pub height: f64,
}

/// How the lines of a rich text go in its box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RichTextLines {
    /// They are broken where it ends.
    Broken,
    /// There is one, as of the text of a field that has no more (12.7.4.3): what is after the
    /// first is left out, and that is broken nowhere.
    One,
    /// They are its own and are broken nowhere, and the box is as large as they are, whatever
    /// is asked for, as a line's caption is (12.5.6.7).
    Own,
}

/// Where a line of a rich text is on the page that it is set on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RichTextLine {
    /// How far above the foot of the page the baseline of the largest letters on it is, in
    /// points.
    pub baseline: f64,
    /// How large those are.
    pub size: f64,
}

/// A rich text that has been set ([`RichTexts::set`]).
#[derive(Clone, Debug)]
pub struct RichTextSet {
    /// A PDF document whose first page is as large as the box and shows the text in it.
    pub page: Vec<u8>,
    /// Where the first line of it that has letters is on that page.
    pub first: RichTextLine,
    /// Where the last one is.
    pub last: RichTextLine,
    /// What of the text is not as it says.
    pub faults: Vec<RichTextFault>,
}

/// Who sets the rich text of an editor's looks.
pub trait RichTexts: Send + Sync {
    /// Sets `asked` in its box.
    ///
    /// # Errors
    /// Why it cannot be: the plain text beside it is drawn in its place.
    fn set(&self, asked: &RichTextAsked<'_>) -> Result<RichTextSet, RichTextFault>;
}

/// How what a look shows is not the rich text (12.7.3.4) that it was drawn from.
///
/// What a user is told of a field whose text is not shown as it was written:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::appearance::{RichTextAsked, RichTextFault, RichTextSet, RichTexts};
/// # use tinker_pdf_cos::form::flags;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, DocumentEditor, NewField, NewFieldKind, Rect, WarningKind,
/// # };
/// # /// Sets nothing: what stands in it is no text.
/// # struct Setter;
/// # impl RichTexts for Setter {
/// #     fn set(&self, _: &RichTextAsked<'_>) -> Result<RichTextSet, RichTextFault> {
/// #         Err(RichTextFault::Empty)
/// #     }
/// # }
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # editor.set_rich_texts(Arc::new(Setter));
/// # let rect = Rect { x0: 20.0, y0: 20.0, x1: 180.0, y1: 80.0 };
/// # let text = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// # editor.add_field(&NewField { flags: flags::RICH_TEXT, ..NewField::new("notes", text) })?;
/// editor.fill_rich_text("notes", "By post", "<body><hr/></body>")?;
/// let faults = editor.document().warnings().into_iter().filter_map(|warning| match warning.kind {
///     WarningKind::RichText(fault) => Some(fault),
///     _ => None,
/// });
/// let told = faults.map(|fault| match fault {
///     RichTextFault::Pictures(count) => format!("{count} pictures are not shown"),
///     RichTextFault::Styles(count) => format!("{count} styles are not"),
///     _ => "its plain text is shown".to_string(),
/// });
/// assert!(told.eq(["its plain text is shown"]));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RichTextFault {
    /// The text is not well-formed XML, and is read as HTML.
    ///
    /// Remedy: write the text as XHTML that is well formed (12.7.3.4), or as
    /// HTML knowing that it is read so.
    NotXml,
    /// So many declarations of its styles, its default style's among them, are not
    /// honoured or cannot be read.
    ///
    /// Remedy: keep to the properties that 12.7.3.4 has, each with a value of
    /// its own kind.
    Styles(u32),
    /// So many of the pictures in it are not shown.
    ///
    /// Remedy: place the pictures as stamps of their own, with
    /// `DocumentEditor::add_image_stamp`.
    Pictures(u32),
    /// There is no text in it; the plain text beside it is shown.
    ///
    /// Remedy: give the text something to say, or leave it out and keep the
    /// plain text alone.
    Empty,
    /// It cannot be read, or not to its end; the plain text beside it is shown.
    ///
    /// Remedy: write the text again, whole and as XHTML (12.7.3.4).
    Unread,
    /// It is one that cannot be set, as in a font that writes columns, or has more in it
    /// than is set of one; the plain text beside it is shown.
    ///
    /// Remedy: name a font that writes along lines, or make the text shorter.
    Unset,
    /// No font at hand has this character of it; the plain text beside it is shown.
    ///
    /// Remedy: hand the document a font that has the character with
    /// `Document::with_fonts`, or leave the character out.
    Undrawn(char),
}

/// `text` as a rich text string of a document of `version` (12.7.3.4): a paragraph a line, in
/// the style that is beside it by default. A character that XML does not have is left out of
/// it.
///
/// Markup has any white space be the one space between two words, so where there is more of
/// it, or no word on a side of it, it is no-break spaces, in the span that XFA has for a run of
/// spaces.
#[must_use]
pub fn rich_text_of(text: &str, version: (u8, u8)) -> String {
    // Table 224: the XFA specification that each version of PDF has its rich text by.
    let of_xfa = match version {
        (0 | 1, 0..=5) => "2.0",
        (1, 6) => "2.2",
        _ => "2.4",
    };
    let mut rich = format!(
        "<?xml version=\"1.0\"?><body xmlns=\"http://www.w3.org/1999/xhtml\" \
         xmlns:xfa=\"http://www.xfa.org/schema/xfa-data/1.0/\" xfa:contentType=\"text/html\" \
         xfa:APIVersion=\"tinker-pdf:1.0\" xfa:spec=\"{of_xfa}\">"
    );
    let is_said = |c: &char| {
        let is_none = matches!(c, '\0'..='\u{8}' | '\u{B}'..='\u{1F}' | '\u{FFFE}' | '\u{FFFF}');
        !is_none
    };
    let is_space = |c: char| matches!(c, ' ' | '\t');
    for line in super::paragraphs(text) {
        let line: String = line.chars().filter(is_said).collect();
        rich.push_str("<p>");
        let mut rest = line.as_str();
        while !rest.is_empty() {
            let words = rest.trim_start_matches(is_space);
            let spaces = rest.strip_suffix(words).unwrap_or_default();
            let is_between = rest.len() < line.len() && !words.is_empty();
            match spaces.len() {
                0 => {}
                1 if is_between => rich.push_str(spaces),
                many => {
                    // The line is broken after the last of them, as it is after one.
                    let held = many - usize::from(is_between);
                    rich.push_str("<span style=\"xfa-spacerun:yes\">");
                    rich.extend(std::iter::repeat_n('\u{A0}', held));
                    rich.push_str(if is_between { " </span>" } else { "</span>" });
                }
            }
            let end = words.find(is_space).unwrap_or(words.len());
            let (word, after) = words.split_at(end);
            for c in word.chars() {
                match c {
                    '&' => rich.push_str("&amp;"),
                    '<' => rich.push_str("&lt;"),
                    '>' => rich.push_str("&gt;"),
                    _ => rich.push(c),
                }
            }
            rest = after;
        }
        rich.push_str("</p>");
    }
    rich + "</body>"
}

/// A rich text of an annotation's or of a field's.
pub(crate) struct RichText {
    text: String,
    default_style: String,
    /// What was read for its look, the text first.
    read: ReadSince,
}

impl RichText {
    /// The rich text that `dict` has as `key`, its `/RC` or its `/RV`, over its `/DS`, in a
    /// view that has somebody to set it.
    pub(crate) fn of(doc: &dyn Resolve, dict: &Dict, key: &[u8]) -> Option<RichText> {
        doc.rich_texts()?;
        let read = doc.document().misses().from_now();
        // One that is there and is no text is one that cannot be read.
        let text = match dict.get(doc.intern(key))? {
            value if doc.resolve(value).is_null() => return None,
            value => match text_in(doc, value) {
                Some(text) if text.is_empty() => return None,
                text => text.unwrap_or_default(),
            },
        };
        let style = dict.get(doc.intern(b"DS"));
        let default_style = style.and_then(|style| text_in(doc, style));
        Some(RichText {
            text,
            default_style: default_style.unwrap_or_default(),
            read,
        })
    }

    /// Whether it says no more than what is beside it does: it is `plain`, the plain text, as
    /// [`rich_text_of`] writes it, and nothing is said of its looks but what `style` has, the
    /// default style that says what the `/DA` does.
    pub(crate) fn is_plain(&self, plain: &str, style: &str) -> bool {
        // What each version of PDF has of its own is in the start tag.
        let mut versions = [(1, 5), (1, 6), (1, 7)].into_iter();
        let is_it = |version| rich_text_of(plain, version) == self.text;
        ["", style].contains(&&*self.default_style) && versions.any(is_it)
    }

    /// It set in `frame` as the text of a look is, over what `setting` says, and cut at the
    /// edges. A size of nought there is the largest of [`SIZES`] at which all of it is in the
    /// box. What it is drawn with is added to `objects`.
    ///
    /// `None` where it cannot be, and `plain`, the text beside it, is what is to be shown: the
    /// document says why.
    pub(super) fn in_a_box(
        &self,
        plain: &str,
        setting: &Setting<'_, '_>,
        frame: Rect,
        objects: &mut Objects,
    ) -> Option<SetText> {
        let asked = RichTextAsked {
            width: frame.x1 - frame.x0,
            height: frame.y1 - frame.y0,
            ..self.over(setting)
        };
        let set = laid(setting.face, &asked).and_then(|laid| {
            let foot = (frame.x0, frame.y0);
            laid.drawn(asked.doc, Some(frame), moved_to(foot), None, objects)
        });
        set.map_err(|fault| self.tell(asked.doc, None, fault, plain))
            .ok()
    }

    /// It set in lines of its own that are broken nowhere, over what `setting` says. `None`
    /// where it cannot be, as [`RichText::in_a_box`] has it.
    pub(super) fn in_its_own_lines(&self, plain: &str, setting: &Setting<'_, '_>) -> Option<Laid> {
        let asked = RichTextAsked {
            lines: RichTextLines::Own,
            ..self.over(setting)
        };
        laid(setting.face, &asked)
            .map_err(|fault| self.tell(asked.doc, None, fault, plain))
            .ok()
    }

    /// What it is asked to be set as, over what `setting` says, in no box yet.
    fn over<'a>(&'a self, setting: &'a Setting<'_, '_>) -> RichTextAsked<'a> {
        RichTextAsked {
            text: &self.text,
            default_style: &self.default_style,
            sizes: match setting.size {
                0.0 => &SIZES,
                _ => std::slice::from_ref(&setting.size),
            },
            color: setting.color,
            quadding: match setting.quadding {
                Quadding::Left => 0,
                Quadding::Centred => 1,
                Quadding::Right => 2,
            },
            ..setting.face.rich()
        }
    }

    /// The look of `widget`, one of those of a field that this is the `/RV` of, in its box:
    /// this where a plain text is set there, over what `layout` says. A field that is not of
    /// several lines shows the first, in the middle of its box.
    ///
    /// There is none where the look is that of `value`, the field's own: where this says no
    /// more than that does, and where it cannot be set, which is told of the field.
    pub(crate) fn in_field(
        &self,
        doc: &dyn Resolve,
        widget: &Dict,
        place: &FieldBox,
        value: &str,
        layout: &TextLayout<'_>,
    ) -> Option<Drawn> {
        let (font, size, _) = operators(layout.da);
        let colour = colour_of(layout.da).unwrap_or_else(|| vec![0.0]);
        let face = Typeface::of(doc, Some(&font), widget).in_columns(value);
        let over = face.rich();
        if self.is_plain(value, &default_style(over.base_font, size, &colour)) {
            return None;
        }
        let room = place.room();
        let (width, height) = (room.x1 - room.x0, room.y1 - room.y0);
        let one_line = !layout.multiline;
        let lines = if one_line {
            RichTextLines::One
        } else {
            RichTextLines::Broken
        };
        let sizes = match size {
            0.0 if one_line => halves_from(height * CAPITAL),
            0.0 => halves_from(SIZES[0]),
            _ => vec![size],
        };
        let asked = RichTextAsked {
            text: &self.text,
            default_style: &self.default_style,
            sizes: &sizes,
            color: rgb_of(&colour).unwrap_or_default(),
            quadding: match layout.quadding {
                1 => 1,
                2 => 2,
                _ => 0,
            },
            lines,
            width,
            height,
            ..over
        };
        let mut objects = Objects::default();
        let is_comb = layout.comb.is_some_and(|cells| cells > 0);
        let set = if is_comb {
            Err(RichTextFault::Unset)
        } else {
            laid(&face, &asked).and_then(|laid| {
                let foot = match lines {
                    RichTextLines::One => {
                        middle_baseline(room, laid.first.size) - laid.first.baseline
                    }
                    RichTextLines::Broken | RichTextLines::Own => room.y0,
                };
                let matrix = moved_to((room.x0, foot));
                laid.drawn(doc, Some(room), matrix, layout.field, &mut objects)
            })
        };
        let set = match set {
            Ok(set) => set,
            Err(fault) => {
                let first = paragraphs(value).next().filter(|_| one_line);
                self.tell(doc, layout.field, fault, first.unwrap_or(value));
                return None;
            }
        };
        let mut content = Vec::new();
        place.draw(&mut content, false);
        // What a viewer knows the look of a field's value by (12.7.3.3).
        content.extend_from_slice(b"/Tx BMC\n");
        content.extend_from_slice(&set.content);
        content.extend_from_slice(b"EMC\n");
        let mut form = finish_appearance(doc, place, content, None);
        let resources = resources_of(doc, set.resources);
        form.dict.insert(Name::RESOURCES, Object::Dict(resources));
        Some(Drawn {
            form,
            objects: objects.made,
        })
    }

    /// Has the document say why this, the rich text of `of`, is not what a look shows, where
    /// `plain`, which it shows in its place, has any words: one that has none is no more than
    /// there is in that. Of a text whose bytes have not arrived there is nothing to say.
    fn tell(&self, doc: &dyn Resolve, of: Option<ObjRef>, fault: RichTextFault, plain: &str) {
        let is_more = fault != RichTextFault::Empty || has_words(plain);
        if is_more && self.read.is_whole() {
            let fault = WarningKind::RichText(fault);
            doc.document().warn_once(of, fault);
        }
    }
}

/// The default style (12.7.3.4 Table 225) that says of a text what a `/DA` does: the family of
/// its font, its size where it has one, and its colour.
pub(crate) fn default_style(family: &str, size: f64, colour: &[f64]) -> String {
    let mut style = format!("font-family:{family}");
    if size > 0.0 {
        style.push_str(&format!(";font-size:{}pt", number(size)));
    }
    if let Some(colour) = rgb_of(colour) {
        let [r, g, b] = colour.map(|part| (part * 255.0 + 0.5) as u8);
        style.push_str(&format!(";color:#{r:02X}{g:02X}{b:02X}"));
    }
    style
}

/// The sizes that a field's text is tried at that has none: from `most` down by halves, all
/// from twelve to one.
fn halves_from(most: f64) -> Vec<f64> {
    let mut size = most.clamp(1.0, 12.0);
    let mut sizes = vec![size];
    while size > 1.0 {
        size = (size - 0.5).max(1.0);
        sizes.push(size);
    }
    sizes
}

/// The text of `value`, a string or a stream of one (7.9.3).
fn text_in(doc: &dyn Resolve, value: &Object) -> Option<String> {
    match doc.stream_named(value) {
        Some(stream) => {
            let bytes = doc.stream_decoded(stream).ok()?;
            Some(crate::decode_text_string(&bytes))
        }
        None => {
            let value = doc.resolve(value);
            Some(crate::decode_text_string(&value.as_string()?.bytes))
        }
    }
}

/// A rich text as it is drawn among other content.
pub(crate) struct SetText {
    pub(crate) content: Vec<u8>,
    /// What the content names, each under its category.
    pub(crate) resources: Vec<(&'static [u8], Vec<u8>, Object)>,
}

impl SetText {
    /// Adds it to `look`.
    pub(super) fn write(self, look: &mut Look) {
        look.out.extend_from_slice(&self.content);
        self.name_in(look);
    }

    /// Has `look` draw it over all else that it does.
    pub(super) fn write_over(self, look: &mut Look) {
        look.over.extend_from_slice(&self.content);
        self.name_in(look);
    }

    fn name_in(self, look: &mut Look) {
        for (category, name, object) in self.resources {
            look.resource(category, &name, object);
        }
    }

    /// Adds it to `look`, in `frame`, as a form XObject of its own (8.10): for one that has
    /// fonts of another text's too, whose names may be the same.
    pub(super) fn write_apart(self, doc: &dyn Resolve, frame: Rect, look: &mut Look) {
        let form = form_of(doc, frame, self.content, self.resources);
        let form = look.objects.add(doc, Written::Stream(form));
        look.resource(b"XObject", b"Rich", Object::Ref(form));
        look.out.extend_from_slice(b"/Rich Do\n");
    }
}

/// A rich text that has been set, and is drawn nowhere yet.
pub(super) struct Laid {
    source: CosDocument,
    page: pages::Page,
    /// Where the first line of it that has letters is on its page, and the last.
    pub(super) first: RichTextLine,
    pub(super) last: RichTextLine,
    faults: Vec<RichTextFault>,
}

/// The matrix that moves what is where the axes meet to `(x, y)`.
fn moved_to((x, y): Point) -> [f64; 6] {
    [1.0, 0.0, 0.0, 1.0, x, y]
}

/// `asked`, over what is said in `face`, as whoever sets rich text for its document sets it.
///
/// # Errors
/// Why it cannot be set.
fn laid(face: &Typeface<'_>, asked: &RichTextAsked<'_>) -> Result<Laid, RichTextFault> {
    let is_a_box = asked.width >= LEAST_SIDE && asked.height >= LEAST_SIDE;
    if face.columns() || !(is_a_box || asked.lines == RichTextLines::Own) {
        return Err(RichTextFault::Unset);
    }
    let setter = asked.doc.rich_texts().ok_or(RichTextFault::Unset)?;
    let RichTextSet {
        page,
        first,
        last,
        faults,
    } = setter.set(asked)?;
    let source = CosDocument::open(page).map_err(|_| RichTextFault::Unset)?;
    let page = pages::at(&source, 0).ok_or(RichTextFault::Unset)?;
    Ok(Laid {
        source,
        page,
        first,
        last,
        faults,
    })
}

impl Laid {
    /// How wide its page is, and how high.
    pub(super) fn size(&self) -> (f64, f64) {
        let Rect { x0, y0, x1, y1 } = self.page.media_box;
        (x1 - x0, y1 - y0)
    }

    /// It drawn with the foot of its page at the left where `matrix` takes the point where the
    /// axes meet, and turned as that turns them, and cut at the edges of `frame` where there is
    /// one. What it is drawn with is added to `objects`, and what of it is not as it says is
    /// told of `of`, the object that has it.
    ///
    /// # Errors
    /// [`RichTextFault::Unset`] where it cannot be. Nothing is added then.
    pub(super) fn drawn(
        &self,
        doc: &dyn Resolve,
        frame: Option<Rect>,
        matrix: [f64; 6],
        of: Option<ObjRef>,
        objects: &mut Objects,
    ) -> Result<SetText, RichTextFault> {
        let before = objects.made.len();
        let mut taking = Taking { doc, objects };
        let mut copies = Copies::default();
        // A mark of a list is drawn and is no text of it.
        let drawn = PageContent::drawn(&mut taking, &mut copies, &self.source, &self.page, true);
        let Some(drawn) = drawn else {
            taking.objects.made.truncate(before);
            return Err(RichTextFault::Unset);
        };
        let mut content = b"q\n".to_vec();
        if let Some(frame) = frame {
            boxed(&mut content, frame);
            content.extend_from_slice(b"W n\n");
        }
        op(&mut content, &matrix, b"cm");
        // The look has colours and a pen of its own, and the page begins without.
        content.extend_from_slice(INITIAL);
        content.extend_from_slice(&drawn.data);
        content.extend_from_slice(b"\nQ\n");
        if content.len() > crate::limits::MAX_DECODED_STREAM {
            taking.objects.made.truncate(before);
            return Err(RichTextFault::Unset);
        }
        let mut resources = Vec::new();
        for category in CATEGORIES {
            let named = drawn.resources.get(doc.intern(category));
            let named = named.and_then(|named| taking.dict(named));
            for (name, object) in named.iter().flat_map(Dict::iter) {
                let Some(name) = doc.name_bytes(*name) else {
                    continue;
                };
                // What a look is as a whole is said of each graphics state of it, which it is
                // to be at hand for.
                let object = match taking.dict(object) {
                    Some(state) if category == b"ExtGState" => Object::Dict(state),
                    _ => object.clone(),
                };
                resources.push((category, name.to_vec(), object));
            }
        }
        for fault in &self.faults {
            doc.document().warn_once(of, WarningKind::RichText(*fault));
        }
        Ok(SetText { content, resources })
    }
}

/// What a page is drawn with, as it is taken into a look: each object of it as one of the
/// look's own.
struct Taking<'o, 'd> {
    doc: &'d dyn Resolve,
    objects: &'o mut Objects,
}

impl Taking<'_, '_> {
    /// The dictionary that `value` is, or that it refers to.
    fn dict(&self, value: &Object) -> Option<Dict> {
        match value {
            Object::Dict(dict) => Some(dict.clone()),
            Object::Ref(at) => self.written(*at).cloned(),
            _ => None,
        }
    }

    fn put(&mut self, at: ObjRef, object: Written) {
        let mut made = self.objects.made.iter_mut().rev();
        if let Some((_, place)) = made.find(|(own, _)| *own == at) {
            *place = object;
        }
    }
}

impl CopyInto for Taking<'_, '_> {
    fn next_number(&mut self) -> ObjRef {
        self.objects.add(self.doc, Written::Object(Object::Null))
    }

    fn symbol(&self, bytes: &[u8]) -> Name {
        self.doc.intern(bytes)
    }

    fn write(&mut self, at: ObjRef, object: Object) {
        self.put(at, Written::Object(object));
    }

    fn write_stream(&mut self, at: ObjRef, stream: StreamData) {
        self.put(at, Written::Stream(stream));
    }

    fn written(&self, at: ObjRef) -> Option<&Dict> {
        let mut made = self.objects.made.iter().rev();
        match made.find(|(own, _)| *own == at)? {
            (_, Written::Object(Object::Dict(dict))) => Some(dict),
            (_, Written::Stream(stream)) => Some(&stream.dict),
            _ => None,
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::sync::Arc;

    use super::super::synthesize_in;
    use super::super::tests::{form_doc, parsed, HELVETICA};
    use super::*;
    use crate::build::{DocumentBuilder, ExtGState};
    use crate::edit::DocumentEditor;

    /// Who sets, whatever a text says of its looks, a line of Helvetica that is seen
    /// through and has all that is asked: but for a text with nothing in it, for `none`,
    /// which has no words, and for `broken`, whose page is none.
    pub(crate) struct OneLine;

    impl RichTexts for OneLine {
        fn set(&self, asked: &RichTextAsked<'_>) -> Result<RichTextSet, RichTextFault> {
            match asked.text {
                "" => return Err(RichTextFault::Unread),
                "none" => return Err(RichTextFault::Empty),
                _ => {}
            }
            let RichTextAsked {
                text,
                default_style,
                language,
                font,
                base_font,
                bold,
                italic,
                sizes,
                color,
                quadding,
                lines,
                width,
                height,
                ..
            } = *asked;
            let font = String::from_utf8_lossy(font);
            let line = format!(
                "{text}|{default_style}|{language:?}|{font} {base_font} {bold} {italic}|{sizes:?} \
                 {color:?} {quadding} {lines:?}|{width} {height}"
            );
            // What has lines of its own is as large as they are.
            let (width, height, [first, last]) = match lines {
                RichTextLines::Own => (40.0, 12.0, [(7.0, 4.0), (2.0, 2.0)]),
                _ => (width, height, [(1.0, 2.0); 2]),
            };
            let line_at = |(baseline, size)| RichTextLine { baseline, size };
            let mut builder = DocumentBuilder::new();
            assert!(builder.add_base_font(b"F0", b"Helvetica"));
            let seen_through = ExtGState {
                fill_alpha: Some(0.5),
                ..ExtGState::default()
            };
            assert!(builder.add_ext_gstate(b"Half", &seen_through));
            builder.add_page(width, height, |page| {
                assert!(page.set_ext_gstate(b"Half"));
                page.text(b"F0", 1.0, 1.0, 2.0, &line);
            });
            let page = builder.finish();
            crate::written_support::authored("a line of rich text", &page);
            Ok(RichTextSet {
                page: if text == "broken" { Vec::new() } else { page },
                first: line_at(first),
                last: line_at(last),
                faults: vec![RichTextFault::Styles(1)],
            })
        }
    }

    /// An editor of a document whose form has Helvetica bold and italic as `/F1`, with
    /// somebody to set its rich text where `is_set`.
    fn editor(is_set: bool) -> DocumentEditor {
        let font = HELVETICA.replace("/Helvetica", "/ABCDEF+Helvetica-BoldOblique");
        let mut editor = DocumentEditor::new(Arc::new(form_doc("/F1 4 0 R", &[&font])));
        if is_set {
            editor.set_rich_texts(Arc::new(OneLine));
        }
        editor
    }

    fn free_text(editor: &DocumentEditor, entries: &str) -> Option<super::super::Drawn> {
        let text = format!(
            "<< /Subtype /FreeText /Rect [10 20 110 70] /BS << /W 0 >> /Contents (Plain) \
             {entries} >>"
        );
        synthesize_in(editor, &parsed(editor.document(), &text))
    }

    fn content(drawn: &super::super::Drawn) -> String {
        String::from_utf8_lossy(&drawn.form.data).into_owned()
    }

    fn faults(editor: &DocumentEditor) -> Vec<RichTextFault> {
        let warnings = editor.document().warnings().into_iter();
        let faults = warnings.filter_map(|warning| match warning.kind {
            WarningKind::RichText(fault) => Some(fault),
            _ => None,
        });
        faults.collect()
    }

    /// The page that a rich text is set as is the look's own content, in the box of the
    /// text and cut at it, with its fonts as objects of the look's; and what is not as the
    /// text says is told once, however many times it is drawn.
    #[test]
    fn a_rich_text_is_drawn_as_it_is_set() {
        let editor = editor(true);
        let da = "/DA (/F1 9 Tf 1 0 0 rg) /Q 2 /Lang (en-GB)";
        let entries = format!("{da} /RC (Rich) /DS (color:red)");
        let drawn = free_text(&editor, &entries).expect("a look");
        let text = content(&drawn);
        let line = "(Rich|color:red|Some\\(\"en-GB\"\\)|F1 Helvetica-BoldOblique true true|[9.0] \
                    [1.0, 0.0, 0.0] 2 Broken|96 46) Tj";
        assert!(text.contains(line), "{text}");
        assert!(!text.contains("Plain"));
        let start = "q\n12 22 96 46 re\nW n\n1 0 0 1 12 22 cm\n0 g 0 G 1 w";
        assert!(text.contains(start), "{text}");
        assert!(text.contains("/Half gs"), "{text}");

        let resources = |drawn: &super::super::Drawn, category: &[u8]| {
            let resources = drawn.form.dict.get_dict(Name::RESOURCES).cloned();
            let resources = resources.expect("resources");
            let named = resources.get_dict(editor.intern(category)).cloned();
            named.expect("a category of them")
        };
        let font = resources(&drawn, b"Font").get_ref(editor.intern(b"F0"));
        let own: Vec<ObjRef> = drawn.objects.iter().map(|(own, _)| *own).collect();
        assert!(font.is_some_and(|font| own.contains(&font)), "{own:?}");
        let state = |drawn: &super::super::Drawn, name: &[u8], key: &[u8]| {
            let states = resources(drawn, b"ExtGState");
            let state = states.get_dict(editor.intern(name)).cloned();
            state.expect("a state").get_number(editor.intern(key))
        };
        assert_eq!(state(&drawn, b"Half", b"ca"), Some(0.5));

        // As opaque as the annotation, what is seen through as much less so.
        let faint = free_text(&editor, &format!("{entries} /CA 0.5 /ca 0.25")).expect("a look");
        assert!(content(&faint).starts_with("/GS0 gs\n"));
        assert_eq!(state(&faint, b"GS0", b"ca"), Some(0.25));
        assert_eq!(state(&faint, b"GS0", b"CA"), Some(0.5));
        assert_eq!(state(&faint, b"Half", b"ca"), Some(0.125));
        assert_eq!(state(&faint, b"Half", b"CA"), None);
        assert_eq!(faults(&editor), [RichTextFault::Styles(1)]);
    }

    /// The plain text is what is drawn where there is nobody to set the rich one, where
    /// there is none or it is no more than that, and where it cannot be set, which is told:
    /// the look is then the one that it is without.
    #[test]
    fn a_rich_text_that_is_not_set_leaves_the_plain_one() {
        let da = "/DA (/F1 9 Tf 0 g)";
        let entries = |rich: &str| format!("{da} /RC {rich}");
        let plainly = format!("({})", rich_text_of("Plain", (1, 5)));
        let nobody = editor(false);
        let plain = content(&free_text(&nobody, da).expect("a look"));
        assert!(plain.contains("(Plain) Tj"));
        for (rich, is_set, fault) in [
            ("(Rich)", false, None),
            // One that says what is beside it and nothing of its looks.
            (&plainly, true, None),
            ("()", true, None),
            ("null", true, None),
            ("9 0 R", true, None),
            // One that is no text.
            ("7", true, Some(RichTextFault::Unread)),
            ("(none)", true, Some(RichTextFault::Empty)),
            ("(broken)", true, Some(RichTextFault::Unset)),
        ] {
            let editor = editor(is_set);
            let drawn = free_text(&editor, &entries(rich)).expect("a look");
            assert_eq!(content(&drawn), plain, "{rich}");
            assert!(drawn.objects.is_empty(), "{rich}");
            assert_eq!(faults(&editor), Vec::from_iter(fault), "{rich}");
        }
        // With no plain text beside it, one with nothing in it is no less than there is.
        let nothing = format!("{} /Contents ( )", entries("(none)"));
        let said = editor(true);
        assert!(free_text(&said, &nothing).is_some());
        assert_eq!(faults(&said), []);
        // What is beside it is not how it looks where it has a style by default.
        let styled = format!("{} /DS (color:red)", entries(&plainly));
        let drawn = free_text(&editor(true), &styled).expect("a look");
        assert!(content(&drawn).contains("|color:red|"));
    }

    /// A rich text needs no `/DA`, which is for what nothing else says; a plain one does.
    #[test]
    fn a_rich_text_needs_no_default_appearance() {
        let editor = editor(true);
        let drawn = free_text(&editor, "/RC (Rich)").expect("a look");
        let asked = "|Helv Helvetica false false|[12.0] [0.0, 0.0, 0.0] 0 Broken|";
        assert!(content(&drawn).contains(asked), "{}", content(&drawn));
        let drawn = free_text(&editor, "/RC (Rich) /DA (/F1 0 Tf)").expect("a look");
        assert!(content(&drawn).contains("|[12.0, 11.0, 10.0, 9.0, 8.0, 7.0, 6.0, 5.0, 4.0] "));
        assert!(free_text(&editor, "/RC (none)").is_none());
        assert!(free_text(&editor, "").is_none());
        assert!(free_text(&editor, "/RC (Rich) /DA (9 Tf)").is_none());
    }

    /// The caption of a line is its rich text in lines of its own: where a plain one's lines
    /// would be by its first and its last, turned with the line, which stops at its sides.
    #[test]
    fn a_caption_stands_by_the_lines_of_its_rich_text() {
        let editor = editor(true);
        let line = |entries: &str| {
            format!(
                "<< /Subtype /Line /Rect [0 0 120 60] /C [1 0 0] /Cap true /Contents (ONE) \
                 {entries} >>"
            )
        };
        let shown = |entries: &str| {
            let line = parsed(editor.document(), &line(entries));
            content(&synthesize_in(&editor, &line).expect("a look"))
        };
        let rich = "/DA (/F1 9 Tf 0 0 1 rg) /RC (Rich)";
        let level = shown(&format!("/L [10 30 110 30] {rich}"));
        // Its first baseline is seven units over its foot and five over its last, and capitals
        // of four are 2.88 high: 1.06 is as far over the line as under it. A quarter of four is
        // clear to each side of forty.
        let expected = "1 0 0 RG\n1 w\n10 30 m\n39 30 l\n81 30 m\n110 30 l\nS\n\
                        q\n1 0 0 1 40 24.06 cm\n0 g 0 G 1 w";
        assert!(level.starts_with(expected), "{level}");
        let asked =
            "(Rich||None|F1 Helvetica-BoldOblique true true|[9.0] [0.0, 0.0, 1.0] 1 Own|0 0)";
        assert!(level.contains(asked), "{level}");
        assert!(!level.contains("ONE"));
        // A quarter of two is under the last baseline where it is on top of the line.
        let over = shown(&format!("/L [110 30 10 30] /CP /Top {rich}"));
        assert!(
            over.contains("110 30 m\n10 30 l\nS\nq\n1 0 0 1 40 29 cm\n"),
            "{over}"
        );
        let upright = shown(&format!("/L [60 5 60 55] {rich}"));
        assert!(upright.contains("q\n0 1 -1 0 65.94 10 cm\n"), "{upright}");
        // What is measured is the line and the box of the words.
        let extent = |entries: &str| {
            let line = parsed(editor.document(), &line(entries));
            let around = super::super::extent(&editor, &line).expect("it has one");
            [around.x0, around.y0, around.x1, around.y1]
        };
        let bare = extent("/L [50 30 70 30]");
        let named = extent(&format!("/L [50 30 70 30] {rich}"));
        assert_eq!((named[0], named[2]), (bare[0].min(40.0), bare[2].max(80.0)));
        assert_eq!(named[3], 41.0);

        // One that is not set, or says no more, is what its `/Contents` are.
        let plain = shown("/L [10 30 110 30] /DA (/F1 9 Tf 0 0 1 rg)");
        assert!(plain.contains("(ONE) Tj"));
        let same = format!("({})", rich_text_of("ONE", (1, 5)));
        for rich in ["(broken)", "(none)", "7", same.as_str()] {
            let shown = shown(&format!(
                "/L [10 30 110 30] /DA (/F1 9 Tf 0 0 1 rg) /RC {rich}"
            ));
            assert_eq!(shown, plain, "{rich}");
        }
        // It is asked for all the same, needs a colour, and nothing beside it.
        let without = shown("/L [10 30 110 30]").replace("(ONE) Tj", "");
        assert!(!without.contains("Rich"));
        let alone = |entries: &str| {
            let line =
                format!("<< /Subtype /Line /L [10 30 110 30] /Rect [0 0 120 60] {entries} >>");
            synthesize_in(&editor, &parsed(editor.document(), &line)).map(|look| content(&look))
        };
        let words = |entries: &str| alone(entries).is_some_and(|look| look.contains("(Rich|"));
        assert!(words("/Cap true /RC (Rich)"));
        assert!(!words("/RC (Rich)"));
        assert_eq!(alone("/Cap true /RC (Rich) /C []"), None);
    }

    /// The window of a pop-up has its note's in a form of its own, whose fonts are not its
    /// title's; one that is not set, or says no more, is what the note's `/Contents` are.
    #[test]
    fn a_window_has_its_notes_rich_text() {
        let editor = editor(true);
        let window = |note: &str| {
            let popup = format!(
                "<< /Subtype /Popup /Rect [0 0 200 90] /DA (/F1 9 Tf) /T (Ada) \
                 /Contents (Plain) {note} >>"
            );
            synthesize_in(&editor, &parsed(editor.document(), &popup)).expect("a window")
        };
        let rich = window("/RC (Rich) /DS (color:red)");
        let text = content(&rich);
        assert!(
            text.contains("(Ada) Tj") && text.ends_with("/Rich Do\n"),
            "{text}"
        );
        let form = rich.objects.iter().find_map(|(_, object)| match object {
            Written::Stream(form) if form.dict.contains_key(editor.intern(b"BBox")) => Some(form),
            _ => None,
        });
        let form = form.expect("a form of its own");
        let said = String::from_utf8_lossy(&form.data).into_owned();
        // The room is four units in from the sides and from the bar, and one from the foot.
        assert!(
            said.starts_with("q\n4 1 192 69 re\nW n\n1 0 0 1 4 1 cm\n"),
            "{said}"
        );
        let asked = "(Rich|color:red|None|F1 Helvetica-BoldOblique true true|[9.0] \
                     [0.0, 0.0, 0.0] 0 Broken|192 69)";
        assert!(said.contains(asked), "{said}");
        let plain = content(&window(""));
        assert!(plain.contains("(Plain) Tj"));
        let same = format!("({})", rich_text_of("Plain", (1, 7)));
        for rich in ["(broken)", "(none)", "7", same.as_str()] {
            assert_eq!(content(&window(&format!("/RC {rich}"))), plain, "{rich}");
        }
        // What has a character that the title's font has not is shown where it is rich.
        let popup = "<< /Subtype /Popup /Rect [0 0 200 90] /Contents <FEFF0100> /RC (Rich) >>";
        assert!(synthesize_in(&editor, &parsed(editor.document(), popup)).is_some());
    }

    /// Plain text is a paragraph a line, and white space that markup has none of is what
    /// markup has instead.
    #[test]
    fn plain_text_is_written_as_rich_text() {
        let body = |text: &str| {
            let rich = rich_text_of(text, (1, 7));
            let (head, body) = rich.split_once('>').expect("a declaration");
            assert_eq!(head, "<?xml version=\"1.0\"?");
            let (head, body) = body.split_once('>').expect("a body");
            assert!(head.ends_with("xfa:spec=\"2.4\""), "{head}");
            body.strip_suffix("</body>").expect("its end").to_owned()
        };
        let run = |held: usize, last: &str| {
            let held = "\u{A0}".repeat(held);
            format!("<span style=\"xfa-spacerun:yes\">{held}{last}</span>")
        };
        for (text, rich) in [
            ("", "<p></p>".to_owned()),
            (
                "a & <b>\r\n\r\nc",
                "<p>a &amp; &lt;b&gt;</p><p></p><p>c</p>".to_owned(),
            ),
            ("a b\tc", "<p>a b\tc</p>".to_owned()),
            ("a  b", format!("<p>a{}b</p>", run(1, " "))),
            ("a \t b", format!("<p>a{}b</p>", run(2, " "))),
            (" a ", format!("<p>{}a{}</p>", run(1, ""), run(1, ""))),
            ("\t", format!("<p>{}</p>", run(1, ""))),
            // What XML has no character for leaves no gap.
            ("a\u{0} \u{1B}b\u{FFFE}", "<p>a b</p>".to_owned()),
        ] {
            assert_eq!(body(text), rich, "{text:?}");
        }
        for (version, of_xfa) in [((1, 5), "2.0"), ((1, 6), "2.2"), ((2, 0), "2.4")] {
            let rich = rich_text_of("a", version);
            assert!(rich.contains(&format!("xfa:spec=\"{of_xfa}\"")), "{rich}");
        }
    }
}
