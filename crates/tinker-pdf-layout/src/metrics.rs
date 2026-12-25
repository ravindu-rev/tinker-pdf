//! Measurement, as a trait, so nothing here depends on `tinker-pdf-font`.
//!
//! Row 7 of gap 31's milestone table asks for *"the `Metrics` trait, so nothing
//! here depends on `font`"*, and the reason is ruling 8 rather than tidiness: a
//! leaf takes bytes and plain parameters and returns values, and a crate that
//! parsed an sfnt to find an advance width would have acquired a font reader,
//! a subsetter and a `FontProvider` along with it.
//!
//! It is also what makes the fuzz target possible. A structured generator can
//! hand this crate a tree and a [`FixedPitch`] and get a full pagination out,
//! with no font file anywhere — which is the difference between fuzzing layout
//! and fuzzing a font parser through layout.
//!
//! # What the trait deliberately does not have
//!
//! **No kerning and no shaping.** An advance width here is per character and
//! the sum over a run is the run's width, which is what `tinker-pdf-content`
//! already assumes when it writes a `Tj`. A face whose real advance depends on
//! the pair would be measured wrong by this crate and drawn right by the
//! renderer, and the two disagreeing is worse than both being simple. Gap 31's
//! non-goals refuse shaping by name.
//!
//! **No fallback.** [`Metrics::advance`] is asked for one character in one
//! request and answers; *which* face that is came from `css-fonts-4` §5's
//! matching, which is milestone 9's and lives above this crate.

use core::ops::Range;

use tinker_pdf_css::property::{
    FeatureSetting, FontFamily, FontKerning, FontOpticalSizing, FontStyle, VariationSetting,
};

/// Which face a run wants, and at what size.
///
/// A borrowed view rather than an owned struct because it is built once per
/// run and passed per character; cloning a `Vec<FontFamily>` per glyph would
/// be the whole cost of measuring a paragraph.
#[derive(Clone, Copy, Debug)]
pub struct FontRequest<'a> {
    /// The `font-family` list, in the author's order.
    pub families: &'a [FontFamily],
    /// The computed `font-weight`, 1 to 1000.
    pub weight: u16,
    /// The computed `font-style`.
    pub style: FontStyle,
    /// The computed `font-size`, in CSS pixels, the unit the layout measures
    /// in: what `css-fonts-4`'s optical sizing takes as it stands.
    pub size: f64,
    /// The computed `font-kerning`, which a shaper turns into its `kern`
    /// feature and a provider that does not shape has no use for.
    pub kerning: FontKerning,
    /// The computed `font-feature-settings`, in the order written: the
    /// features a shaper switches on or off over its own plan.
    pub features: &'a [FeatureSetting],
    /// The computed `font-variation-settings`, each axis once: what a
    /// variable face is asked for last (`css-fonts-4` §7.2). Empty for
    /// `normal`.
    pub variations: &'a [VariationSetting],
    /// The computed `font-optical-sizing`: whether a variable face's `opsz`
    /// follows [`FontRequest::size`].
    pub optical_sizing: FontOpticalSizing,
    /// The element's content language, as a BCP 47 tag the document wrote
    /// (`selectors-4` §6.5.1): the one [`crate::style::Consumed::language`]
    /// carries, read rather than carried a second time. A provider whose
    /// fallback chooses a face by language — Han drawn in Japanese, Chinese
    /// or Korean forms — measures with the face it draws with. `None` where
    /// the element has no language.
    pub language: Option<&'a str>,
}

/// How tall a line of one face is.
///
/// Both are positive and in points: `descent` is a **depth below the
/// baseline**, not a negative number, because a provider that returned the
/// sfnt's own sign convention and one that returned the absolute value would
/// both look plausible and one of them would put every line on top of the next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertical {
    /// Above the baseline.
    pub ascent: f64,
    /// Below the baseline.
    pub descent: f64,
}

impl Vertical {
    /// `css-inline-3`'s content area: the sum of the two.
    #[must_use]
    pub fn height(&self) -> f64 {
        self.ascent + self.descent
    }
}

/// What UAX #9's rule P2 found first in some text: [`Metrics::first_strong`]'s
/// answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirstStrong {
    /// A strong left-to-right character (`Bidi_Class` `L`).
    Left,
    /// A strong right-to-left character (`R` or `AL`).
    Right,
    /// A paragraph separator (`B`) before any strong character: the
    /// paragraph ended with none, and P3 makes it left to right.
    Separator,
    /// None of the three before the text ran out.
    Neither,
}

/// One glyph, positioned, in points.
///
/// The projection of `tinker_pdf_shape::ShapedGlyph` into this crate's units
/// and this crate's vocabulary. It is a **copy** rather than a re-export
/// because ruling 8 keeps `tinker-pdf-layout` a leaf: nothing here may depend
/// on the shaping crate, so a provider that has one converts at the seam, and
/// a provider that has no shaper at all never sees this type.
///
/// The conversion the provider does is `units * size / units_per_em` — one
/// multiply and one divide, both correctly rounded by IEEE 754 and therefore
/// identical on every target, which is the side of ruling 4's line the rule
/// allows. The integers stay integers until exactly there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedGlyph {
    /// The glyph index in the face the run was shaped against.
    pub glyph: u16,
    /// The byte offset, in the run's own text, of the character this glyph
    /// stands for. One glyph may stand for several characters, in which case
    /// it carries the first — which is what lets a consumer rebuild the text
    /// behind a ligature.
    pub cluster: u32,
    /// How far the pen moves after drawing this glyph.
    pub x_advance: f64,
    /// The same vertically, which is zero in horizontal text.
    pub y_advance: f64,
    /// Where this glyph is drawn relative to the pen.
    pub x_offset: f64,
    /// The same vertically.
    pub y_offset: f64,
}

/// One run of text, shaped.
#[derive(Clone, Debug, PartialEq)]
pub struct ShapedText {
    /// The glyphs, in **logical** order — the order the text was typed in,
    /// whichever way it reads. Turning that into the order they are drawn in
    /// is the consumer's, per line, after breaking.
    pub glyphs: Vec<PlacedGlyph>,
    /// The sum of the glyphs' horizontal advances.
    ///
    /// Carried rather than recomputed because it is what layout asks for
    /// nine times out of ten, and because a caller that summed the glyphs
    /// itself would be a second measurement of one run — the failure this
    /// module's own documentation warns about.
    pub advance: f64,
    /// Whether the run reads right to left.
    pub rtl: bool,
}

/// How much of a neighbour's text a shaper is handed ([`Neighbour::text`]):
/// its near 64 bytes, cut back to a character boundary — sixteen characters
/// of any script at the least, four bytes being UTF-8's longest.
///
/// **Not a cap: nothing is refused at it.** It is the reach of a shaping
/// context, and more than the shaping above this crate looks at — joining
/// reaches past a few transparent marks to the nearest letter, and a pair or
/// a mark one glyph away; the EPUB provider shapes eight characters of a
/// neighbour. It is fixed **here** because of what a neighbour is: before a
/// slice it is everything on the line so far, and a slice is measured at
/// every break opportunity, so a neighbour handed over whole made the cost
/// of filling a line depend on every provider reading only its near end — a
/// provider that counted it to find its last few characters made the line
/// quadratic in its length, and a paragraph on one line is any book's for a
/// tiny `font-size` (review of lane 8C). Cut here, no provider can.
pub const CONTEXT_BYTES: usize = 64;

/// One neighbour of a run on its line: its text and the face it asks for.
///
/// The font travels with the text because whether a neighbour is a context
/// at all is the **provider's** question, not this crate's: a glyph means
/// something only in the face it came from, so a shaper joins across a span
/// boundary or kerns a pair across it only where both sides resolve to one
/// face — and resolving a face is `css-fonts-4` §5.3's matching, which lives
/// above this crate.
#[derive(Clone, Copy, Debug)]
pub struct Neighbour<'a> {
    /// The near end of the neighbour's text on this line: at most
    /// [`CONTEXT_BYTES`] of it, cut back to a character boundary — the last
    /// bytes of what comes before, the first of what comes after. The
    /// provider takes as much of it as its shaping can see.
    pub text: &'a str,
    /// The neighbour's own face request.
    pub font: FontRequest<'a>,
}

/// What touches a run on its line, either side: the text a shaper may join
/// across or position against.
///
/// `None` on a side is a line's edge, an atomic box, generated content, text
/// that is not painted, or no neighbour at all — the places a painter shapes
/// a run with nothing beside it, so that a run measured with a context is
/// drawn with the same one.
#[derive(Clone, Copy, Debug, Default)]
pub struct ShapingContext<'a> {
    /// The text before the run, in logical order.
    pub before: Option<Neighbour<'a>>,
    /// The text after it.
    pub after: Option<Neighbour<'a>>,
}

impl ShapingContext<'_> {
    /// No neighbours: a run shaped alone.
    pub const NONE: ShapingContext<'static> = ShapingContext {
        before: None,
        after: None,
    };
}

/// One run of a justified line, as its shaper is asked about it beside the
/// line's others: what it was measured with.
#[derive(Clone, Copy, Debug)]
pub struct LineRun<'a> {
    /// The run's text, its soft hyphens dropped and the hyphen it ends in, if
    /// it does, set.
    pub text: &'a str,
    /// Its face request.
    pub font: FontRequest<'a>,
    /// What touches it on its line.
    pub context: ShapingContext<'a>,
}

/// A run's part of a justified line's width, for its glyphs that state how
/// much of it each can take ([`Shaper::elastic`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Share {
    /// How much, in points.
    pub width: f64,
    /// Which of the levels its face states the line is justified at, by the
    /// order they are tried in, 0 the first.
    pub level: u8,
}

/// What a justified line offers one of its runs, for its shaper to take by
/// changing the run's glyphs ([`Shaper::justify`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Offer {
    /// The slack the line has left, in points: what the run's text is
    /// lengthened by where it joins, or by its face's `JSTF`, may be all of
    /// it.
    pub slack: f64,
    /// How much of what that leaves the run's elastic glyphs are due.
    pub share: Share,
}

/// Text in, positioned glyphs out: the seam a shaping engine plugs into.
///
/// # One path owns a run
///
/// [`Metrics`]'s own documentation warns that a face whose real advance
/// depends on the pair *"would be measured wrong by this crate and drawn right
/// by the renderer, and the two disagreeing is worse than both being simple"*.
/// A shaper makes that warning sharp, because now there really are two ways to
/// measure a run and they really do disagree — a ligature is narrower than its
/// components and a joined Arabic word is narrower still.
///
/// So the rule is absolute: **an item measured through a `Shaper` is never
/// also measured through [`Metrics::measure`] or [`Metrics::advance`]**, and
/// which of the two owns a run is decided once, by whether
/// [`Metrics::shaper`] answers. `flow.rs` asks it in exactly one place, and
/// `tests/shaper.rs` asserts that a provider whose `advance` panics still
/// paginates.
///
/// # Why the trait is here and not in the shaping crate
///
/// Ruling 8. `tinker-pdf-layout` is a leaf and gains no dependency edge for
/// this: the trait is plain structs and `f64`, and the provider that
/// implements it is above both crates. `docs/design/shaping.md` puts it
/// *"next to `Metrics` in `metrics.rs`"* for that reason.
pub trait Shaper {
    /// Shapes one run of one style.
    ///
    /// `rtl` is the direction the caller resolved, so that a provider does not
    /// re-run UAX #9 per run — the paragraph's levels were resolved once,
    /// above.
    fn shape(&self, text: &str, font: &FontRequest<'_>, rtl: bool) -> ShapedText;

    /// Shapes one run **in its context**: the glyphs and advances of `text`
    /// alone, as they come out when its neighbours on the line are shaped
    /// beside it.
    ///
    /// # Why a run is not measured alone
    ///
    /// A styled span is a run of its own, and a shaper's decisions reach
    /// across it: an Arabic letter takes its joined form from the letter in
    /// the next span, and `GPOS` kerns a pair whose second glyph is coloured.
    /// A painter that shapes each run against its neighbours draws those
    /// forms and that kerning; a layout that measured each run alone placed
    /// the next run where the isolated form, or the unkerned pair, would have
    /// left it, and the difference was a gap or an overlap between the two.
    /// So a run is measured here with the context it will be drawn with, and
    /// the line breaker sees a joined form's advance and a kerned pair's.
    ///
    /// Only the run's **own** glyphs come back, their clusters indexing
    /// `text`; a neighbour's glyphs are shaped and dropped, because the
    /// neighbour's own run is measured — with this run as its context — on
    /// its own turn.
    ///
    /// The default is [`Shaper::shape`], context unread: a provider that has
    /// no shaping across runs measures every run alone, as every provider did
    /// before this method existed.
    fn shape_in(
        &self,
        text: &str,
        font: &FontRequest<'_>,
        rtl: bool,
        context: &ShapingContext<'_>,
    ) -> ShapedText {
        let _ = context;
        self.shape(text, font, rtl)
    }

    /// Justifies one run of a justified line: how many points of the line's
    /// slack the shaper takes by changing the run's glyphs
    /// (`docs/design/shaping.md`, *Justification*) rather than leaving them to
    /// the line's spaces — its face's `JSTF` suggestions, then kashida, of the
    /// whole slack, and of what they leave what its elastic glyphs
    /// ([`Shaper::elastic`]) take of their share.
    ///
    /// Asked only of a run whose `text-justify` is `inter-character` — and,
    /// with the `auto-elongation` feature, `auto` — with the text, face,
    /// direction and context it was measured in. The line's runs are asked
    /// from its logical end, each offered the slack the ones after it left,
    /// and those with elastic glyphs are then asked again with their share
    /// beside it; what none of them takes goes to the spaces. The answer is
    /// held to `0.0..=offer.slack` by the caller. The painter asks again with
    /// the same arguments, so a provider answers alike each time it is asked
    /// the same question and draws the glyphs that answer gives.
    ///
    /// The default declines: zero, so a provider that does not justify by
    /// glyphs leaves every line justified over its spaces, as before.
    fn justify(
        &self,
        text: &str,
        font: &FontRequest<'_>,
        rtl: bool,
        context: &ShapingContext<'_>,
        offer: Offer,
    ) -> f64 {
        let _ = (text, font, rtl, context, offer);
        0.0
    }

    /// The parts of `run`'s text whose glyphs are elastic: they state how
    /// much of a justified line each can take, a space and a letter alike, as
    /// the justification levels of a Graphite face do
    /// (`docs/design/shaping.md`, *Graphite's levels*). Such glyphs take the
    /// place of the spaces among them: together they are given what the
    /// spaces of these parts would have been.
    ///
    /// The default is a provider with no such face.
    fn elastic(&self, run: &LineRun<'_>) -> Vec<Range<usize>> {
        let _ = run;
        Vec::new()
    }

    /// What each of `runs`, all of them runs with elastic glyphs, is due of
    /// `width` points of a justified line: what its glyphs would be given
    /// were the runs one, so that a line set in several styles is as even as
    /// a line set in one. One answer a run, together no more than `width`,
    /// which the run is then offered ([`Offer::share`]).
    ///
    /// The default is nothing for any.
    fn share(&self, runs: &[LineRun<'_>], width: f64) -> Vec<Share> {
        let _ = width;
        vec![Share::default(); runs.len()]
    }
}

/// Where advance widths and line heights come from.
pub trait Metrics {
    /// One character's advance, in points, at the request's size.
    fn advance(&self, ch: char, font: &FontRequest<'_>) -> f64;

    /// The face's ascent and descent, in points, at the request's size.
    fn vertical(&self, font: &FontRequest<'_>) -> Vertical;

    /// A whole string's advance.
    ///
    /// Provided in terms of [`Metrics::advance`] so the two can never
    /// disagree, and overridable by a provider that can measure a run more
    /// cheaply than a character at a time.
    fn measure(&self, text: &str, font: &FontRequest<'_>) -> f64 {
        text.chars().map(|ch| self.advance(ch, font)).sum()
    }

    /// What UAX #9's rule P2 finds first in `text`, skipping what the text's
    /// own isolate initiators enclose.
    ///
    /// Asked for a block container whose `unicode-bidi` is `plaintext`
    /// (`css-writing-modes-3` §2.2), whose paragraphs take their direction
    /// from their text — and with it the side `start` aligns to
    /// (`css-text-3` §7.1). It is asked a box's text at a time, so an inline
    /// box's own isolate is skipped by the caller rather than found here.
    /// This crate has no `Bidi_Class` table and is not the place for one, so
    /// a provider that has UAX #9 answers; `None` — the default — is a
    /// provider that cannot, and the paragraph is then aligned by
    /// `direction` and resolved by whoever orders its lines.
    fn first_strong(&self, text: &str) -> Option<FirstStrong> {
        let _ = text;
        None
    }

    /// Whether `letter-spacing` is added for `ch`: whether it starts a
    /// typographic character unit rather than belonging to the one before.
    ///
    /// `css-text-3` §10.2 adds the spacing between typographic character
    /// units, and a letter with the nonspacing marks written after it is one
    /// (§10.2's own example is a base and its combining diacritics). Spaced
    /// a character at a time, a letter carrying three marks was followed by
    /// four spacings, and a painter that draws each mark on its letter left a
    /// gap of all four after it. Which characters are such marks is a
    /// `Bidi_Class` question, and this crate has no `Bidi_Class` table and is
    /// not the place for one (as for [`Metrics::first_strong`]), so a
    /// provider that has one answers; `true` — the default — spaces every
    /// character, as every provider did before this method existed.
    fn letter_spaced(&self, ch: char) -> bool {
        let _ = ch;
        true
    }

    /// The [`Shaper`] this provider is, if it is one.
    ///
    /// `None` — the default — is a provider that measures a character at a
    /// time, which is every provider that existed before shaping did and is
    /// still the right answer for [`FixedPitch`] and for the fuzz target.
    ///
    /// This is a method on `Metrics` rather than a second parameter threaded
    /// through the layout entry point because **the choice has to be made in
    /// one place or it is not a rule**. A run is measured by the shaper or by
    /// `measure`, never both, and one accessor is what makes that checkable
    /// rather than a convention.
    fn shaper(&self) -> Option<&dyn Shaper> {
        None
    }

    /// The [`MathMetrics`] this provider is, if it is one: what a formula
    /// asks of its face beyond an advance and a line's height.
    ///
    /// `None` — the default — is a provider with no mathematics face, whose
    /// formulas are laid out by the measures it does have.
    fn math(&self) -> Option<&dyn MathMetrics> {
        None
    }
}

/// Every character the same width — a monospaced face, in effect.
///
/// **This is a real answer and not a stub**, and the distinction matters
/// because gap 31 is a plan about builds that produce something plausible
/// rather than something true. A book laid out through this is laid out
/// correctly *for a monospaced face*: the line breaks are where UAX #14 puts
/// them, the justification is right, the pagination is right, and the only
/// thing that is not the reader's is which face it was. That is what makes it
/// usable by the fuzz target and by every test in this crate that is about the
/// algorithm rather than about a font.
///
/// What it must not be is a **default**. `tinker-pdf-layout` has no
/// `impl Default for` anything that reaches for it, and a caller that wants a
/// real book supplies real metrics; milestone 9 is where the standard-14
/// widths arrive so that a book's pagination does not depend on whether a
/// provider was attached.
#[derive(Clone, Copy, Debug)]
pub struct FixedPitch {
    /// The advance of every character, as a fraction of the font size.
    pub advance: f64,
    /// The ascent, as a fraction of the font size.
    pub ascent: f64,
    /// The descent, as a fraction of the font size.
    pub descent: f64,
}

impl FixedPitch {
    /// Courier's proportions: a 600/1000 advance, and the ascender and
    /// descender the standard 14 publish.
    pub const COURIER: Self = Self {
        advance: 0.6,
        ascent: 0.629,
        descent: 0.157,
    };
}

impl Metrics for FixedPitch {
    fn advance(&self, _ch: char, font: &FontRequest<'_>) -> f64 {
        self.advance * font.size
    }

    fn vertical(&self, font: &FontRequest<'_>) -> Vertical {
        Vertical {
            ascent: self.ascent * font.size,
            descent: self.descent * font.size,
        }
    }
}

// ---- mathematics ------------------------------------------------------------

/// The direction an operator stretches in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StretchAxis {
    /// The line's own: an arrow over a word, a brace over a sum.
    Inline,
    /// Across it: a fence round a fraction, a radical.
    Block,
}

/// The measures MathML Core places a formula's parts by (5.1), in CSS pixels
/// at the size a request asks for; the two last are fractions.
///
/// Each is a constant of the face's OpenType `MATH` table under its own name,
/// or, for a face that has none, what 5.1 derives in its place
/// ([`MathConstants::fallback`]).
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(
    missing_docs,
    reason = "each is the MATH table's own name for the constant"
)]
pub struct MathConstants {
    pub display_operator_min_height: f64,
    pub axis_height: f64,
    pub accent_base_height: f64,
    pub subscript_shift_down: f64,
    pub subscript_top_max: f64,
    pub subscript_baseline_drop_min: f64,
    pub superscript_shift_up: f64,
    pub superscript_shift_up_cramped: f64,
    pub superscript_bottom_min: f64,
    pub superscript_baseline_drop_max: f64,
    pub sub_superscript_gap_min: f64,
    pub superscript_bottom_max_with_subscript: f64,
    pub space_after_script: f64,
    pub upper_limit_gap_min: f64,
    pub upper_limit_baseline_rise_min: f64,
    pub lower_limit_gap_min: f64,
    pub lower_limit_baseline_drop_min: f64,
    pub stack_top_shift_up: f64,
    pub stack_top_display_style_shift_up: f64,
    pub stack_bottom_shift_down: f64,
    pub stack_bottom_display_style_shift_down: f64,
    pub stack_gap_min: f64,
    pub stack_display_style_gap_min: f64,
    pub stretch_stack_top_shift_up: f64,
    pub stretch_stack_bottom_shift_down: f64,
    pub stretch_stack_gap_above_min: f64,
    pub stretch_stack_gap_below_min: f64,
    pub fraction_numerator_shift_up: f64,
    pub fraction_numerator_display_style_shift_up: f64,
    pub fraction_denominator_shift_down: f64,
    pub fraction_denominator_display_style_shift_down: f64,
    pub fraction_numerator_gap_min: f64,
    pub fraction_num_display_style_gap_min: f64,
    pub fraction_rule_thickness: f64,
    pub fraction_denominator_gap_min: f64,
    pub fraction_denom_display_style_gap_min: f64,
    pub overbar_vertical_gap: f64,
    pub overbar_extra_ascender: f64,
    pub underbar_vertical_gap: f64,
    pub underbar_extra_descender: f64,
    pub radical_vertical_gap: f64,
    pub radical_display_style_vertical_gap: f64,
    pub radical_rule_thickness: f64,
    pub radical_extra_ascender: f64,
    pub radical_kern_before_degree: f64,
    pub radical_kern_after_degree: f64,
    pub radical_degree_bottom_raise_percent: f64,
}

/// What a face without a `MATH` table still says of itself, from which 5.1
/// derives the constants, in CSS pixels at the size asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaceMeasures {
    /// The font size itself.
    pub em: f64,
    /// `OS/2`'s `sxHeight`.
    pub x_height: f64,
    /// `post`'s `underlineThickness`, 5.1's default rule thickness.
    pub rule: f64,
    /// `OS/2`'s `ySubscriptYOffset`.
    pub subscript_offset: f64,
    /// `OS/2`'s `ySuperscriptYOffset`.
    pub superscript_offset: f64,
}

impl MathConstants {
    /// 5.1's fallback for every constant, in its order: nought where it names
    /// the default fallback constant, and otherwise its own formula.
    #[must_use]
    pub fn fallback(face: &FaceMeasures) -> MathConstants {
        let FaceMeasures {
            em,
            x_height,
            rule,
            subscript_offset,
            superscript_offset,
        } = *face;
        MathConstants {
            display_operator_min_height: 0.0,
            axis_height: x_height / 2.0,
            accent_base_height: x_height,
            subscript_shift_down: subscript_offset,
            subscript_top_max: x_height * 4.0 / 5.0,
            subscript_baseline_drop_min: 0.0,
            superscript_shift_up: superscript_offset,
            superscript_shift_up_cramped: 0.0,
            superscript_bottom_min: x_height / 4.0,
            superscript_baseline_drop_max: 0.0,
            sub_superscript_gap_min: rule * 4.0,
            superscript_bottom_max_with_subscript: x_height * 4.0 / 5.0,
            space_after_script: em / 24.0,
            upper_limit_gap_min: 0.0,
            upper_limit_baseline_rise_min: 0.0,
            lower_limit_gap_min: 0.0,
            lower_limit_baseline_drop_min: 0.0,
            stack_top_shift_up: 0.0,
            stack_top_display_style_shift_up: 0.0,
            stack_bottom_shift_down: 0.0,
            stack_bottom_display_style_shift_down: 0.0,
            stack_gap_min: rule * 3.0,
            stack_display_style_gap_min: rule * 7.0,
            stretch_stack_top_shift_up: 0.0,
            stretch_stack_bottom_shift_down: 0.0,
            stretch_stack_gap_above_min: 0.0,
            stretch_stack_gap_below_min: 0.0,
            fraction_numerator_shift_up: 0.0,
            fraction_numerator_display_style_shift_up: 0.0,
            fraction_denominator_shift_down: 0.0,
            fraction_denominator_display_style_shift_down: 0.0,
            fraction_numerator_gap_min: rule,
            fraction_num_display_style_gap_min: rule * 3.0,
            fraction_rule_thickness: rule,
            fraction_denominator_gap_min: rule,
            fraction_denom_display_style_gap_min: rule * 3.0,
            overbar_vertical_gap: rule * 3.0,
            overbar_extra_ascender: rule,
            underbar_vertical_gap: rule * 3.0,
            underbar_extra_descender: rule,
            radical_vertical_gap: rule * 5.0 / 4.0,
            radical_display_style_vertical_gap: rule + x_height / 4.0,
            radical_rule_thickness: rule,
            radical_extra_ascender: rule,
            radical_kern_before_degree: em * 5.0 / 18.0,
            radical_kern_after_degree: -(em * 10.0 / 18.0),
            radical_degree_bottom_raise_percent: 0.6,
        }
    }
}

/// A token's glyphs as mathematics measures them, in CSS pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MathInk {
    /// How far the ink reaches above the baseline; negative for ink wholly
    /// below it.
    pub ascent: f64,
    /// How far it reaches below; negative for ink wholly above.
    pub descent: f64,
    /// The italics correction, where the text is one glyph that has one.
    pub italic: f64,
    /// The top accent attachment, likewise.
    pub accent: Option<f64>,
}

/// A glyph a formula is drawn with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MathGlyph {
    /// The glyph of a character, which is set as any character is.
    Char(char),
    /// One of a face's, most often one no character has.
    Glyph {
        /// A character of the face: the one the glyph is drawn for.
        of: char,
        /// Its index.
        id: u16,
    },
}

/// How a glyph grows along one axis, by the face it is of.
#[derive(Clone, Debug, PartialEq)]
pub enum Growth {
    /// As the face states: its `MathGlyphConstruction` for the glyph.
    Stated(Construction),
    /// Not at all: the face says how others grow, and nothing of this one.
    Fixed,
    /// The face says nothing of how any glyph grows, so the glyph is drawn
    /// larger, or built from the characters MathML Core's B.4 lists for it.
    Unstated,
}

/// How a face builds a glyph at larger sizes (5.3), its measures in CSS pixels
/// at the size asked for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Construction {
    /// The ready-made sizes, smallest first: each one's glyph, and its measure
    /// along the axis (`advanceMeasurement`). The glyph itself, where the face
    /// lists it among them, is the one that was asked about.
    pub sizes: Vec<(MathGlyph, f64)>,
    /// The parts it is built from past those, where it is.
    pub assembly: Option<Assembly>,
}

/// The parts a glyph is built from at any size (5.3.1).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Assembly {
    /// The parts, from left to right or from the bottom to the top.
    pub parts: Vec<AssemblyPart>,
    /// The least that two of them overlap.
    pub min_overlap: f64,
    /// The italics correction of what they build.
    pub italic: f64,
}

/// One part of an [`Assembly`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AssemblyPart {
    /// The glyph.
    pub glyph: MathGlyph,
    /// Its measure along the axis (`fullAdvance`).
    pub measure: f64,
    /// How much of its start, the left or the lower end, may lie under the
    /// part before it.
    pub start: f64,
    /// The same of its other end.
    pub end: f64,
    /// Whether the part may be repeated, and left out.
    pub extender: bool,
}

/// What a formula asks of a face that the text around it does not: MathML
/// Core's chapter 5, answered in numbers so that nothing here reads a font
/// (`docs/design/mathml.md`).
///
/// A provider hands one out from [`Metrics::math`]. One that does not lays
/// formulas out all the same, by its advances and its ascent and descent and
/// 5.1's fallbacks: the choice of a size, the count of an assembly's parts and
/// every position are this crate's, whoever answers.
pub trait MathMetrics {
    /// The constants of the first available face of `font`.
    fn constants(&self, font: &FontRequest<'_>) -> MathConstants;

    /// The advance of `text` set by itself as `font` asks, in the faces a
    /// formula's characters are drawn in: a provider with no mathematics face
    /// may draw them in others than it draws text in.
    fn width(&self, text: &str, font: &FontRequest<'_>) -> f64;

    /// The ink of `text` set as `font` asks, and, where it is one glyph, its
    /// italics correction and its top accent attachment.
    fn ink(&self, text: &str, font: &FontRequest<'_>) -> MathInk;

    /// The advance and the ink of a glyph.
    fn glyph(&self, glyph: MathGlyph, font: &FontRequest<'_>) -> (f64, MathInk);

    /// How a glyph grows along `axis`, by the face it is of.
    fn growth(&self, glyph: MathGlyph, axis: StretchAxis, font: &FontRequest<'_>) -> Growth;

    /// Whether one of the faces a formula's characters are drawn in has `ch`.
    fn covers(&self, ch: char, font: &FontRequest<'_>) -> bool;

    /// The glyph drawn for `ch` where a formula reads from right to left (UAX
    /// #9's rule L4): that of its mirror image, or the one its face has for the
    /// purpose, or its own.
    fn mirrored(&self, ch: char, font: &FontRequest<'_>) -> MathGlyph;
}
