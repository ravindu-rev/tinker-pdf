//! The `Device` seam (ruling 7).
//!
//! Everything that consumes a content stream implements this: the text device
//! here, the rasterizing device in `tinker-pdf-render`, and any future one.
//! The interpreter never knows which it is talking to, which is exactly why
//! text extraction needs no rasterizer and Checkpoint A can exist.

use core::ops::Range;

use crate::interpret::{inline_image_end, split_inline_image, Group, MaskGroup};
use crate::state::{GraphicsState, Matrix};
use crate::text::{self, Quad};
use crate::tokenizer::{Token, Tokenizer};

/// The plain values a `BDC`'s property list carries (14.6.2, 14.9).
///
/// **No COS types, and no bytes that still need a document to read them** —
/// but for two identities, [`MarkedProps::stream`] and
/// [`MarkedProps::associated_files`], each saying *which* rather than *what*.
/// The two forms a property list takes — an inline `<< … >>` the tokenizer
/// flattened, and a name into the page's `/Properties` — are resolved on
/// opposite sides of this crate's boundary, and a struct of plain values is
/// what lets them arrive indistinguishable. A device cannot tell which form
/// wrote the `/MCID` it is handed, and 14.6.2 gives it no reason to.
///
/// Every field is `Option` because every field is optional: 14.7.4.2 makes
/// `/MCID` the only entry that associates content with structure, and 14.9's
/// four are alternate descriptions a producer supplies or does not.
///
/// ```
/// # use tinker_pdf_content::{interpret, FontSource, Matrix, TextDevice, TextPage};
/// # struct Fonts;
/// # impl FontSource for Fonts {
/// #     fn decode(&self, _: &[u8], codes: &[u8]) -> Vec<(u32, String, f64)> {
/// #         codes.iter().map(|&c| (c.into(), char::from(c).to_string(), 500.0)).collect()
/// #     }
/// #     fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
/// #         (0.0, 880.0, -1000.0)
/// #     }
/// # }
/// # let mut device = TextDevice::new();
/// # let content = b"/Span << /MCID 0 /ActualText (fi) >> BDC BT /F1 10 Tf 20 700 Td (?) Tj ET EMC";
/// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
/// # let text: TextPage = device.finish();
/// use tinker_pdf_content::MarkedProps;
///
/// // What `/Span << /MCID 0 /ActualText (fi) >> BDC` says of the glyph it is round.
/// let span: &MarkedProps = &text.mcid_props[&(0, 0)];
/// assert_eq!(span.actual_text.as_deref(), Some("fi"));
/// assert!(!span.is_empty() && MarkedProps::default().is_empty());
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MarkedProps {
    /// `/MCID`, the marked-content identifier (14.7.4.2).
    ///
    /// Non-negative and integral, because that is what 14.7.4.2 says it is;
    /// anything else in the slot is read as absent rather than rounded, since
    /// an invented identifier joins content to the wrong structure element
    /// and reads as a reordering rather than as damage.
    pub mcid: Option<u32>,
    /// `/ActualText`: what this content *is*, replacing what it draws
    /// (14.9.4). Two glyphs of a ligature spelled out, a soft hyphen removed.
    pub actual_text: Option<String>,
    /// `/Alt`: a description of content that is not text (14.9.3).
    pub alt: Option<String>,
    /// `/Lang`: the natural language of the content (14.9.2).
    pub lang: Option<String>,
    /// `/E`: what an abbreviation stands for (14.9.5).
    pub expansion: Option<String>,
    /// Which content stream the `BDC` that opened this sequence was written
    /// in: a form XObject's packed indirect reference, or `0` for the page's
    /// own stream.
    ///
    /// **Not read from the property list.** 14.7.4.2 numbers marked-content
    /// sequences within a content stream, so `/MCID 0` in one form and
    /// `/MCID 0` in another are two sequences and not one; the identifier
    /// alone cannot say which. Only the interpreter knows which stream it is
    /// running, so it stamps this on the way past — which is why it is the
    /// one field here a producer did not write.
    pub stream: u64,
    /// The resource name of a **named** property list that carries `/MCAF`:
    /// the files ISO 32000-2 14.13.5 associates with a sequence tagged `/AF`,
    /// in the approved errata's Table 409a. `None` for an inline list — the
    /// errata connect a sequence to files *"only if the tag is AF and the
    /// named property list is defined"* by that table — and for every list
    /// without the entry.
    ///
    /// A name and not the files, and so the one other field here that is an
    /// identity rather than a value: a file specification is a COS
    /// dictionary this crate does not hold. Filled by whatever resolved the
    /// name ([`crate::FontSource::marked_content_properties`]), which alone
    /// read the list; a device that wants the files resolves the same name in
    /// the scope the `BDC` ran in, which [`Device::begin_form`] lets it track.
    pub associated_files: Option<Vec<u8>>,
}

impl MarkedProps {
    /// Whether the property list said nothing this engine reads.
    ///
    /// A `BDC` whose list is a `/Type` and a `/BBox` and nothing else is not
    /// the same as a `BDC` with no list at all to a producer, but it is to
    /// every consumer here — so the two are collapsed at the seam rather
    /// than at each device.
    ///
    /// [`MarkedProps::stream`] is deliberately not one of the fields checked:
    /// it is stamped by the interpreter *after* this decides whether the list
    /// was worth keeping, and counting it would make every `BDC` in a form
    /// non-empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.mcid.is_none()
            && self.actual_text.is_none()
            && self.alt.is_none()
            && self.lang.is_none()
            && self.expansion.is_none()
            && self.associated_files.is_none()
    }
}

/// One glyph, as the interpreter resolved it.
#[derive(Clone, Debug, PartialEq)]
pub struct Glyph {
    /// The character code from the string.
    pub code: u32,
    /// The text this code stands for; empty when nothing maps it.
    pub text: String,
    /// The transform from glyph space to device space, including the font
    /// size, horizontal scaling and rise.
    pub transform: Matrix,
    /// Where the glyph would sit with 9.4.3's `Ts` taken out — the same
    /// transform's translation with its rise set to zero — and `None`
    /// whenever the rise is zero, which is every glyph on the hot path.
    ///
    /// # Why a rise is not a new line
    ///
    /// `Ts` displaces a glyph and **leaves the pen where it was**: a
    /// superscript footnote marker, a chemical subscript and a `GPOS` mark
    /// raised onto its base are all on the line they interrupt, not on one of
    /// their own. A consumer that decided line membership from
    /// [`Glyph::transform`]'s own origin would split such a line in two — and
    /// then again where the rise returns to zero, so one raised glyph between
    /// two ordinary ones makes three lines.
    ///
    /// The rule this enables is **monotone**: it can only join lines a `Ts`
    /// currently splits, and can never split a line that is joined today,
    /// because it changes nothing at all when the rise is zero.
    ///
    /// It is the *origin* rather than a whole matrix because that is what the
    /// question needs, and reported geometry does not move: a consumer's quads
    /// and per-character origins keep [`Glyph::transform`]'s risen position,
    /// which is where the ink is.
    pub baseline: Option<(f64, f64)>,
    /// The displacement to the next glyph, in text space, before the
    /// transform.
    ///
    /// **Signed, and along the writing direction.** Horizontally it is 9.4.4's
    /// `w0` and runs positive to the right; vertically it is 9.7.4.3's `w1`
    /// and is normally *negative*, because a column runs down and text space
    /// has y upward. A consumer wanting a length rather than a displacement
    /// takes the absolute value; one that assumes a positive number gets a
    /// column running the wrong way, which looks plausible enough to ship.
    pub advance: f64,
    /// Whether the word spacing in effect moves the pen on after it as well: its
    /// code is a single byte 32 (9.3.3, [`crate::FontSource::code_lengths`]).
    /// `false` where there is no word spacing. A command stream does not say how
    /// long a code is, so of a glyph read back from one the code alone decides.
    pub word_spaced: bool,
    /// The font size in effect.
    pub size: f64,
    /// Whether the font's writing mode is vertical.
    pub vertical: bool,
    /// An identifier for the font, stable within one interpretation.
    pub font_id: u64,
    /// The font's name as its dictionary writes it — `/BaseFont`, subset tag
    /// and all — or `None` where [`crate::FontSource::font_name`] gave none.
    ///
    /// **Carried here rather than looked up from [`Glyph::font_id`] later**,
    /// because the id is the interned *resource name*, which is scope-relative:
    /// a form XObject with its own `/Resources` may bind `/F1` to a different
    /// font from the page that invoked it, and only the interpreter knows which
    /// scope a glyph was shown in. Shared, so a page of glyphs in one font holds
    /// one copy of the name.
    pub font_name: Option<std::sync::Arc<str>>,
    /// The index of the glyph the font program selects for [`Glyph::code`]
    /// (9.6.6.4, 9.7.4.2), where the device asked for it
    /// ([`GlyphQueries::unmapped_glyph_ids`]) and the code maps to no text;
    /// `None` everywhere else, and wherever the font has no program whose
    /// glyphs the source selects (a Type 3 font, a font with nothing
    /// embedded).
    ///
    /// Asked of [`crate::FontSource::glyph_id`] only where it is wanted,
    /// because answering reads the font program, which nothing else the text
    /// device does needs.
    pub glyph_id: Option<u16>,
    /// What looking the glyph's outline up among those of known faces came
    /// to, where the device asked ([`GlyphQueries::outline_matches`]) and the
    /// document states no text for [`Glyph::code`]
    /// ([`crate::FontSource::outline_match`]): under
    /// [`OutlineMatch::Matched`], [`Glyph::text`] is what the known glyph
    /// stands for. `None` everywhere else, and where no known face draws it.
    pub outline_match: Option<OutlineMatch>,
    /// The font's ascent and descent and the glyph's outline bounds, where
    /// the device asked for them ([`GlyphQueries::extents`],
    /// [`GlyphQueries::unmapped_extents`]); `None` everywhere else, and for a
    /// Type 3 glyph, whose shape is a procedure.
    ///
    /// Boxed, so that a glyph no device asks this of — every glyph a
    /// recording of a drawing keeps — carries a word for it and no more.
    pub extent: Option<Box<GlyphExtent>>,
    /// The text-showing operator that showed it, where the device asked
    /// ([`GlyphQueries::shows`]): the operator's place among the `Tj`, `TJ`,
    /// `'` and `"` the interpreter ran in its interpretation, a form's and a
    /// Type 3 glyph procedure's among them, counted from 0 in the order it
    /// ran them (`docs/design/extraction-options.md`, option 11). A Type 3
    /// glyph reported after its procedure carries the operator that showed
    /// it. `None` everywhere else: for a device that did not ask, and for a
    /// glyph no interpretation showed — one a command stream reads back, or
    /// one a caller builds.
    pub show: Option<u32>,
    /// Whether the font that showed it states a bold weight
    /// ([`crate::FontSource::font_bold`]; `docs/design/structured-text.md`,
    /// "Real bold from the font"): asked once a text-showing operator, in
    /// the scope the operator runs in, as [`Glyph::font_name`] is, since a
    /// form may bind the font's name to another font. `false` where the
    /// source says nothing, and for a glyph no interpretation showed — one a
    /// command stream reads back, or one a caller builds.
    pub bold: bool,
}

impl Glyph {
    /// Its em box, as extraction measures it: the advance wide, from 0.2 of an em
    /// below the baseline to 0.8 above, and in a font that writes vertically an em
    /// wide and the advance high.
    #[must_use]
    pub fn em_box(&self) -> Quad {
        let extent = text::em_extent(self.advance, self.size, self.vertical);
        text::em_box(&self.transform, extent)
    }
}

/// What [`crate::FontSource`] says of a glyph's extent, in the glyph's own
/// space — where an em is one unit along each axis, before
/// [`Glyph::transform`] takes it to the page — for a device building a box
/// other than the em box (`docs/design/extraction-options.md`, options 6 and
/// 7).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GlyphExtent {
    /// The font's ascent and its descent, the second below the baseline and
    /// so normally negative ([`crate::FontSource::font_extent`]); `None`
    /// where the font states neither, and where the device asked for the
    /// glyph's bounds alone ([`GlyphQueries::unmapped_extents`]).
    pub ascent_descent: Option<(f64, f64)>,
    /// The bounds of the glyph's outline, `(x0, y0, x1, y1)`
    /// ([`crate::FontSource::glyph_ink`]); `None` for a glyph that draws
    /// nothing — a space — and where no outline is read.
    pub ink: Option<(f64, f64, f64, f64)>,
}

/// What looking a glyph's outline up among those of known faces came to
/// (`docs/design/glyph-matching.md`), for a glyph whose code the document
/// states no text for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OutlineMatch {
    /// A known face draws the glyph, and it is read as what that face's glyph
    /// stands for; or it draws nothing and moves the pen, and is read as a
    /// space.
    Matched,
    /// Known glyphs that stand for different text each draw it, so it is read
    /// as none of them.
    Ambiguous,
    /// The search met a bound before it had an answer.
    Capped,
}

/// What a device asks the interpreter to find out about each glyph beyond
/// what every device is told: [`Device::glyph_queries`]'s answer, asked once
/// as an interpretation starts. The default asks nothing, and is what every
/// drawing device answers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GlyphQueries {
    /// The glyph index the font program selects for each glyph whose code
    /// maps to no text ([`Glyph::glyph_id`]).
    pub unmapped_glyph_ids: bool,
    /// The font's ascent and descent and each glyph's outline bounds
    /// ([`Glyph::extent`]).
    pub extents: bool,
    /// The outline bounds of each glyph whose code maps to no text, and of no
    /// other ([`Glyph::extent`], whose [`GlyphExtent::ascent_descent`] is then
    /// `None`), where [`GlyphQueries::extents`] does not ask for them all.
    pub unmapped_extents: bool,
    /// Which text-showing operator showed each glyph ([`Glyph::show`]).
    pub shows: bool,
    /// The text of each glyph whose code the document states none for, read
    /// from its outline ([`Glyph::outline_match`]).
    pub outline_matches: bool,
}

/// One operation of a content stream — an operator and the operands before it
/// (7.8.2) — as the interpreter reads it, handed to [`Device::operation`]
/// before it runs.
///
/// It says where an operation was **written**, which none of the drawing
/// calls does: the seam an editor of a stream works from
/// (`docs/design/page-objects.md`), so that nothing outside the interpreter
/// has to read the stream a second time to find it (ruling 7).
#[derive(Clone, Debug, PartialEq)]
pub struct Operation<'a> {
    /// The stream it was written in: 0 for the one the interpretation was
    /// started on, or the identity [`crate::interpret_appearance`] was given for
    /// it, and for a nested one its own packed reference — a form's or a soft
    /// mask's group's [`crate::Form::stream`], a Type 3 glyph procedure's
    /// [`crate::Type3Glyph::stream`].
    pub stream: u64,
    /// How many streams are running around it: 0 in the stream the
    /// interpretation was started on. What tells a nested stream reached
    /// without a reference, whose identity is 0 too, from that one.
    pub depth: u32,
    /// The bytes of its stream it was written in: from the end of the
    /// operation before it, so the white space, comments and stray delimiters
    /// that lead it are its own, to the end of its operator — of `EI`, for the
    /// `BI` of an inline image (8.9.7).
    ///
    /// The spans of a stream partition it: joined, they are the stream.
    pub span: Range<usize>,
    /// Those bytes, as the stream spells them.
    pub written: &'a [u8],
    /// The operator. **Empty for the stream's end**: what stands after the
    /// last operator, which runs nothing, is reported once with whatever
    /// operands were left over, so the partition closes and a device hears
    /// where each stream it was reported operations of stops.
    pub operator: &'a [u8],
    /// The operands before it, as tokens: what the operator reads.
    pub operands: &'a [Token],
    /// Whether the operation is read as it was written, whole. False past the
    /// [`MAX_OPERANDS`](crate::MAX_OPERANDS) the interpreter keeps, whose
    /// earliest it lets go: such an operator did here what the ones kept say,
    /// and another reader may read them all. And false for an inline image the
    /// stream ends inside, with no `EI` to say its samples stop.
    pub complete: bool,
    /// The text matrix before it (9.4.2).
    pub text_matrix: Matrix,
    /// The text line matrix before it.
    pub line_matrix: Matrix,
}

impl<'a> Operation<'a> {
    /// What is written after the `BI` of an inline image (8.9.7): its
    /// dictionary, its `ID`, its samples and its `EI`, as far as the stream has
    /// them. `None` for every other operator.
    #[must_use]
    pub fn inline_image(&self) -> Option<&'a [u8]> {
        if self.operator != b"BI" {
            return None;
        }
        let mut tokens = Tokenizer::new(self.written);
        while !matches!(tokens.next_token(), None | Some(Token::Operator(_))) {}
        Some(tokens.rest())
    }

    /// The entries of an inline image's dictionary, as they are written between `BI` and
    /// `ID`, and its samples, still encoded: what a device is handed of it
    /// ([`ImageRef`]). `None` for every other operator.
    #[must_use]
    pub fn inline_image_parts(&self) -> Option<(&'a [u8], &'a [u8])> {
        let image = self.inline_image()?;
        Some(split_inline_image(image, inline_image_end(image).is_some()))
    }
}

/// What a content stream asks to be drawn.
///
/// Every method has a default that does nothing, so a device implements only
/// what it cares about — the text device ignores paths, the rasterizer does
/// not.
pub trait Device {
    /// A glyph was shown.
    fn show_glyph(&mut self, glyph: &Glyph, state: &GraphicsState) {
        let _ = (glyph, state);
    }

    /// A Type 3 glyph was shown (9.6.4): the glyph itself, with its code, its
    /// text, its placement and its advance, reported after its procedure ran.
    ///
    /// A Type 3 glyph is a procedure, so what it draws arrives as the
    /// procedure's own fills, strokes and images inside the text object that
    /// shows it, and nothing of the glyph reaches [`Device::show_glyph`].
    /// This is the one call that carries what the glyph stands for — its
    /// `/ToUnicode` text, or the character its encoding names — so a device
    /// that reads text reads it here as it reads a shown glyph. Every drawing
    /// device leaves it a no-op: the procedure's paints are the drawing, and
    /// a recording of them ([`crate::RecordingDevice`]) keeps none of it.
    ///
    /// [`Glyph::transform`] places the glyph as [`Device::show_glyph`]'s does,
    /// before the font's `/FontMatrix`, and [`Glyph::advance`] is the width
    /// that matrix gives in text space; a code that maps to no text has an
    /// empty [`Glyph::text`]. The interpreter makes the report only where the
    /// procedure showed no text of its own: a procedure that draws its glyph
    /// with text has handed that text to [`Device::show_glyph`] already, and
    /// reporting the glyph's as well would read it twice.
    fn show_type3_glyph(&mut self, glyph: &Glyph, state: &GraphicsState) {
        let _ = (glyph, state);
    }

    /// A text object began (`BT`).
    fn begin_text(&mut self) {}

    /// A text object ended (`ET`).
    fn end_text(&mut self) {}

    /// A path was filled. `even_odd` selects the rule (8.5.3.3).
    fn fill_path(&mut self, path: &[PathSegment], state: &GraphicsState, even_odd: bool) {
        let _ = (path, state, even_odd);
    }

    /// A path was stroked.
    fn stroke_path(&mut self, path: &[PathSegment], state: &GraphicsState) {
        let _ = (path, state);
    }

    /// A path was added to the clipping path by `W` or `W*` (8.5.4).
    ///
    /// Arrives after the painting operator that ended the path, because that
    /// is when the clip takes effect.
    fn clip_path(&mut self, path: &[PathSegment], state: &GraphicsState, even_odd: bool) {
        let _ = (path, state, even_odd);
    }

    /// `q`: the graphics state was saved.
    ///
    /// A device holding state the interpreter does not model — a clip mask,
    /// say — saves it here.
    fn save_state(&mut self) {}

    /// `Q`: the graphics state was restored.
    fn restore_state(&mut self) {}

    /// An image XObject was drawn into the unit square of the current
    /// transform.
    fn draw_image(&mut self, image: &ImageRef, state: &GraphicsState) {
        let _ = (image, state);
    }

    /// `sh`: a named shading was painted over the current clip (8.7.4.2).
    fn draw_shading(&mut self, name: &[u8], state: &GraphicsState) {
        let _ = (name, state);
    }

    /// A marked-content scope began: `BMC`, or `BDC` with its property list
    /// already resolved (14.6.2).
    ///
    /// `visible` is false when the tag was `/OC` and the document's default
    /// configuration turns that layer off (8.11.3.2). A device that draws
    /// stops painting until the matching [`Device::end_marked_content`]; the
    /// text device ignores this entirely, and that asymmetry is the whole
    /// reason suppression lives here rather than in the interpreter — both
    /// devices are handed the same operators, and only drawing differs.
    ///
    /// Scopes nest, and the visibility reported is each scope's **own**, not
    /// the enclosing answer. A device that acts on it therefore needs a
    /// stack rather than a counter: `EMC` has to know whether the scope it
    /// closes was one of the ones hiding things.
    ///
    /// `hidden_layer` names the layer, and is `Some` exactly when `visible`
    /// is false — ruling 10, so a warning can say which layer it hid rather
    /// than only that something was hidden.
    ///
    /// `tag` is the scope's own tag: `/OC` for optional content, `/Artifact`
    /// for 14.8.2.2's *"graphics objects that are not part of the author's
    /// original content"*, and a structure element's name for anything else.
    /// It is carried because **the two devices act on different tags** — the
    /// renderer on `/OC` and the text device on `/Artifact` — and a build that
    /// passed only the visibility could express the first and not the second.
    /// A `BMC` has a tag and no property list, so it is here too; a `BDC`
    /// whose operand stack is damaged reports an empty tag rather than
    /// guessing at one.
    ///
    /// `props` is the `BDC`'s property list reduced to the plain values 14.6.2
    /// and 14.9 define, or `None` for a `BMC`, for a `BDC` whose list this
    /// build could not read, and for a list that said nothing either clause
    /// covers. It is what carries `/MCID` — the only thing that ties drawn
    /// content to the structure tree (14.7.4.2) — so a device that wants a
    /// structured view keeps it, and every other device ignores it exactly as
    /// this default does.
    fn begin_marked_content(
        &mut self,
        tag: &[u8],
        visible: bool,
        hidden_layer: Option<&str>,
        props: Option<&MarkedProps>,
    ) {
        let _ = (tag, visible, hidden_layer, props);
    }

    /// `EMC`: the innermost marked-content scope ended.
    ///
    /// The interpreter guarantees one of these per accepted
    /// [`Device::begin_marked_content`], including for a stream that ends
    /// with scopes still open — so a device may pop without checking, and a
    /// form XObject cannot leave its caller inside a layer.
    fn end_marked_content(&mut self) {}

    /// A form XObject is about to be interpreted; returning false skips it.
    fn begin_form(&mut self, id: u64, name: &[u8]) -> bool {
        let _ = name;
        let _ = id;
        true
    }

    /// A form XObject finished.
    fn end_form(&mut self, id: u64) {
        let _ = id;
    }

    /// A Type 3 glyph's procedure is about to run in its font's own
    /// `/Resources` (9.6.5, Table 121): `font` is the font's identity in the
    /// scope that shows the glyph, [`crate::Type3Glyph::font`], which
    /// [`crate::FontSource::type3_scope`] answered with a scope.
    ///
    /// Table 121 makes the font's `/Resources` the dictionary the
    /// procedure's names resolve in, and the scope that shows the glyph only
    /// where the font has none, so a device that resolves names of its own —
    /// a renderer's images, patterns, shadings and fonts — changes scope
    /// here, as at a form, and changes back at [`Device::end_type3_glyph`].
    /// Said only for a procedure that runs in its font's resources: one
    /// whose font brings none runs in the showing scope, and nothing is said.
    /// The procedure's paints arrive between the two calls, and every call
    /// here has its end.
    fn begin_type3_glyph(&mut self, font: u64) {
        let _ = font;
    }

    /// The procedure [`Device::begin_type3_glyph`] began has run.
    fn end_type3_glyph(&mut self) {}

    /// A transparency group is about to be interpreted (11.6.6).
    ///
    /// `state` is the one in force at the `Do`, because that is where the
    /// group's own `ca`, `CA` and `/BM` come from: they apply to the group's
    /// *result*, not to the objects inside it. A device that accepts the
    /// group says so by returning true, and the interpreter then resets the
    /// alphas to 1 and the blend mode to Normal for the duration of the
    /// content, per 11.6.6.
    ///
    /// **Declining is the default, and it has to be.** A device that keeps no
    /// buffer — the text device, a recorder — must not have the alphas reset
    /// underneath it, or content that was painting at `ca 0.5` starts
    /// painting at full strength with nothing to fade it afterwards. So the
    /// reset is conditional on the answer rather than on the operator.
    fn begin_group(&mut self, group: Group, state: &GraphicsState) -> bool {
        let _ = (group, state);
        false
    }

    /// The group's content stream finished; composite it (11.4.7).
    ///
    /// Called exactly once for every [`Device::begin_group`] that answered
    /// true, including when interpretation was cancelled part-way, so a
    /// device may restore its buffer here without checking.
    fn end_group(&mut self) {}

    /// A `gs` set an `/SMask`, and its group is about to be interpreted
    /// (11.6.5.2).
    ///
    /// **This happens at the `gs`, not at the paint the mask will apply to.**
    /// 11.6.5.2 renders the mask group with the transform in force when the
    /// external graphics state is set, and `state.ctm` here is that one.
    /// Taking the CTM at paint time instead produces a mask that is *nearly*
    /// right — a shadow a few points from where it belongs, which reads as a
    /// slightly misplaced shadow rather than as a bug.
    ///
    /// `bbox` is `/G`'s bounding box as a device-space quad, in the same
    /// convention [`Device::clip_path`] uses, or empty when the form has
    /// none. It is what bounds the mask's buffer; the interpreter has it
    /// already and computing it twice invites the two answers to differ.
    ///
    /// Returning false declines, and is the default: nothing that does not
    /// keep pixels can make a mask out of one.
    fn begin_soft_mask(
        &mut self,
        mask: &MaskGroup,
        bbox: &[PathSegment],
        state: &GraphicsState,
    ) -> bool {
        let _ = (mask, bbox, state);
        false
    }

    /// The mask group finished; read it back and install it (11.6.5.2).
    fn end_soft_mask(&mut self) {}

    /// `/SMask /None`: whatever mask was in force stops applying.
    fn clear_soft_mask(&mut self) {}

    /// The interpreter has run [`MAX_GROUP_RUNS`] groups and soft masks'
    /// groups, and from here on runs no more of either, whatever this device
    /// would answer: said once per interpretation, before the first one it
    /// passes over.
    ///
    /// A device that reports what it could not draw reports this; the
    /// default ignores it, as a device that keeps no buffer ignores groups.
    ///
    /// [`MAX_GROUP_RUNS`]: crate::MAX_GROUP_RUNS
    fn group_budget_spent(&mut self) {}

    /// A form, a soft mask's group or a Type 3 glyph procedure named itself
    /// while it was running, directly or through others, and the interpreter
    /// did not run it again there (8.10): said once per interpretation,
    /// before the first repeat it passes over.
    ///
    /// The stream ran once, which is what a cycle can be drawn as; the
    /// default ignores the notice.
    fn recursion_refused(&mut self) {}

    /// The interpreter has spent its budget for nested content — forms, soft
    /// masks' groups and Type 3 glyph procedures, [`NESTED_WORK_FLOOR`] and
    /// [`NESTED_WORK_RATE`] — and from here on runs again none it has
    /// already run: said once per interpretation, before the first run it
    /// passes over.
    ///
    /// A device that reports what it could not draw reports this; the default
    /// ignores it.
    ///
    /// [`NESTED_WORK_FLOOR`]: crate::NESTED_WORK_FLOOR
    /// [`NESTED_WORK_RATE`]: crate::NESTED_WORK_RATE
    fn nested_budget_spent(&mut self) {}

    /// A form, a soft mask's group or a Type 3 glyph procedure was asked for
    /// by content running [`MAX_FORM_DEPTH`] streams below the page, and the
    /// interpreter did not run it (8.10): said once per interpretation,
    /// before the first stream it passes over.
    ///
    /// What the stream would have drawn is missing from the page. A device
    /// that reports what it could not draw reports this; the default ignores
    /// it.
    ///
    /// [`MAX_FORM_DEPTH`]: crate::MAX_FORM_DEPTH
    fn depth_refused(&mut self) {}

    /// Whether interpretation should stop — a cancellation hook checked
    /// between operators.
    fn is_cancelled(&self) -> bool {
        false
    }

    /// Whether this device, asked now, would give every answer `events`
    /// records — each [`Event::BeginForm`], [`Event::BeginGroup`] and
    /// [`Event::BeginSoftMask`]'s `entered`, in order, with the
    /// marked-content scopes and the brackets between them as they stand —
    /// worked out without asking it anything.
    ///
    /// The question the interpreter puts before it replays a recording of a
    /// form's drawing kept from another invocation
    /// ([`crate::FontSource::kept_form`]): a recording is what interpreting
    /// the form gives only where the device answers as it answered then, since
    /// the interpreter acts on each answer. `false`, the default, is never
    /// wrong — the form is then interpreted, as it always is — and a device
    /// answers `true` only where its answers are a function of what it can
    /// work out here.
    ///
    /// [`Event::BeginForm`]: crate::record::Event::BeginForm
    /// [`Event::BeginGroup`]: crate::record::Event::BeginGroup
    /// [`Event::BeginSoftMask`]: crate::record::Event::BeginSoftMask
    fn answers_alike(&self, events: &[crate::record::Event]) -> bool {
        let _ = events;
        false
    }

    /// Whether this device composites colorants on plates — separations, and
    /// overprint simulated over them — so that each colour it is handed should
    /// carry what it paints by colorant
    /// ([`GraphicsState::fill_colorants`]). Asked once, when an
    /// interpretation starts.
    ///
    /// The default, `false`, has the interpreter ask the resources nothing of
    /// the kind: a light or ink render pays nothing for colorants.
    ///
    /// [`GraphicsState::fill_colorants`]: crate::GraphicsState::fill_colorants
    fn composites_colorants(&self) -> bool {
        false
    }

    /// Whether this device reads the operators of the content it is drawn
    /// ([`Device::operation`]). Asked once, when an interpretation starts.
    ///
    /// The default, `false`, has none reported: a device that draws, records
    /// or reads text pays nothing for a report it would drop. A device that
    /// answers `true` is never handed a recorded drawing in place of
    /// interpreting a form, since a recording is of what was drawn and holds
    /// no operator.
    fn reads_operations(&self) -> bool {
        false
    }

    /// An operator is about to run, where [`Device::reads_operations`] asked:
    /// where it was written, its operands, and `state`, the graphics state in
    /// force **before** it.
    ///
    /// Every operator the interpreter runs is reported, once each and in
    /// order, in the page's stream and in every form's, soft mask's group's
    /// and Type 3 glyph procedure's it runs; and each stream's end, by an
    /// [`Operation`] with no operator. So whatever this device is told between
    /// two reports of one [`Operation::depth`] is what the first of them did —
    /// the whole drawing of a form, for a `Do` — and the state after an
    /// operator is the one the next report of its depth hands over. An
    /// interpretation that is cancelled reports nothing more, ends included.
    fn operation(&mut self, operation: &Operation<'_>, state: &GraphicsState) {
        let _ = (operation, state);
    }

    /// The next glyph is about to be shown, where [`Device::reads_operations`]
    /// asked: `to_user` takes it from its own space to that of the stream that
    /// shows it, before the current transformation matrix (9.4.4). Its own space
    /// is the em square, and a Type 3 glyph's that of its procedure, whose
    /// `/FontMatrix` (9.6.5) comes first.
    ///
    /// It is what the stream could write in an operator of its own to draw the
    /// glyph there, and [`Glyph::transform`] is not: that has the transformation
    /// matrix in it. Said before [`Device::show_glyph`], and before the first
    /// report of what a Type 3 glyph's procedure does; a procedure that is passed
    /// over is placed too.
    fn place_glyph(&mut self, to_user: &Matrix) {
        let _ = to_user;
    }

    /// What this device wants to be told about each glyph beyond its code,
    /// text, placement and advance ([`GlyphQueries`]). Asked once, when an
    /// interpretation starts.
    ///
    /// The default asks nothing, so the interpreter asks the source nothing
    /// of the kind: a render and every recording pay nothing for it. A device
    /// that asks is never handed a recorded drawing in place of interpreting
    /// a form, since a recording carries what was asked when it was made.
    fn glyph_queries(&self) -> GlyphQueries {
        GlyphQueries::default()
    }
}

/// One piece of a path, in device space.
///
/// ```
/// # use tinker_pdf_content::FontSource;
/// # struct Fonts;
/// # impl FontSource for Fonts {
/// #     fn decode(&self, _: &[u8], codes: &[u8]) -> Vec<(u32, String, f64)> {
/// #         codes.iter().map(|&c| (c.into(), char::from(c).to_string(), 500.0)).collect()
/// #     }
/// #     fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
/// #         (0.0, 880.0, -1000.0)
/// #     }
/// # }
/// # use tinker_pdf_content::{interpret, Event, Matrix, RecordingDevice};
/// # let mut drawn = RecordingDevice::new();
/// # interpret(b"10 10 m 60 10 l 60 40 l h f", Matrix::IDENTITY, &mut drawn, &Fonts);
/// # let [Event::FillPath { path, .. }] = drawn.events() else { panic!("one path") };
/// use tinker_pdf_content::PathSegment;
///
/// // What `10 10 m 60 10 l 60 40 l h f` fills, a triangle.
/// let triangle: &[PathSegment] = path;
/// assert_eq!(triangle[0], PathSegment::MoveTo { x: 10.0, y: 10.0 });
/// assert_eq!(triangle[2], PathSegment::LineTo { x: 60.0, y: 40.0 });
/// assert_eq!(triangle[3], PathSegment::Close);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathSegment {
    /// Start a new subpath.
    MoveTo {
        /// Destination.
        x: f64,
        /// Destination.
        y: f64,
    },
    /// A straight line.
    LineTo {
        /// Destination.
        x: f64,
        /// Destination.
        y: f64,
    },
    /// A cubic Bézier.
    CurveTo {
        /// First control point.
        x1: f64,
        /// First control point.
        y1: f64,
        /// Second control point.
        x2: f64,
        /// Second control point.
        y2: f64,
        /// Destination.
        x3: f64,
        /// Destination.
        y3: f64,
    },
    /// Close the current subpath.
    Close,
}

/// An image the interpreter reached, identified rather than decoded — decoding
/// is the rasterizing device's business.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageRef {
    /// The resource name, or empty for an inline image.
    pub name: Vec<u8>,
    /// Whether the image was inline (8.9.7).
    pub inline: bool,
    /// An inline image's dictionary, as the bytes between `BI` and `ID`.
    ///
    /// Handed over rather than parsed here: this crate has no object parser,
    /// and the device that draws the image is the one that already knows how
    /// to read a dictionary and run a filter chain.
    pub inline_dict: Vec<u8>,
    /// An inline image's sample data, as the bytes between `ID` and `EI`.
    pub inline_data: Vec<u8>,
}
