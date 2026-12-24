//! The parameters of the graphics state (8.4.1), and which of them content is
//! drawn by without setting them itself: what has to be made again round it
//! where it is drawn in another place.

use std::collections::BTreeSet;
use std::ops::BitOr;
use std::sync::Arc;

use tinker_pdf_content::objects::DrawnState;
use tinker_pdf_content::{
    interpret_from, BlackPointCompensation, BlendMode, Device, FontSource, Glyph, GraphicsState,
    Group, ImageRef, MaskGroup, Matrix, Operation, RenderingIntent, Rgb16, TextState,
};

use crate::resources::PageResources;
use crate::vector::PathSegment;

/// A parameter of the graphics state, as far as one is told from another here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Parameter {
    /// The non-stroking colour, with its space or its pattern.
    Fill,
    /// The stroking colour.
    Stroke,
    /// The width, the cap, the join, the miter limit and the dash.
    Line,
    /// The font and its size.
    Font,
    /// The spacings, the horizontal scale, the rendering mode and the rise.
    Text,
    Leading,
    Intent,
    Flatness,
    // Only a graphics state sets the rest (Table 58), in `STATES`' order.
    FillAlpha,
    StrokeAlpha,
    Blend,
    SoftMask,
    AlphaIsShape,
    TextKnockout,
    StrokeOverprint,
    FillOverprint,
    OverprintMode,
    StrokeAdjustment,
    Smoothness,
    BlackPoint,
    BlackGeneration,
    UndercolorRemoval,
    Transfer,
    Halftone,
    HalftoneOrigin,
}

use Parameter as P;

/// The parameters an operator of their own sets.
const OPERATORS: [Parameter; 8] = [
    P::Fill,
    P::Stroke,
    P::Line,
    P::Font,
    P::Text,
    P::Leading,
    P::Intent,
    P::Flatness,
];

/// The parameters only a graphics state sets.
pub(super) const STATES: [Parameter; 17] = [
    P::FillAlpha,
    P::StrokeAlpha,
    P::Blend,
    P::SoftMask,
    P::AlphaIsShape,
    P::TextKnockout,
    P::StrokeOverprint,
    P::FillOverprint,
    P::OverprintMode,
    P::StrokeAdjustment,
    P::Smoothness,
    P::BlackPoint,
    P::BlackGeneration,
    P::UndercolorRemoval,
    P::Transfer,
    P::Halftone,
    P::HalftoneOrigin,
];

/// A set of parameters, a bit each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Parameters(u32);

impl Parameters {
    const ALL: Parameters = Parameters(u32::MAX);
    /// What 11.6.6 resets inside a transparency group, whose result they shape.
    pub(super) const OF_THE_GROUP: Parameters =
        Parameters::of(&[P::FillAlpha, P::StrokeAlpha, P::Blend, P::SoftMask]);
    /// What anything at all is painted by.
    const PAINTED: Parameters = Parameters::of(&[
        P::Intent,
        P::Flatness,
        P::Blend,
        P::SoftMask,
        P::AlphaIsShape,
        P::OverprintMode,
        P::BlackPoint,
        P::BlackGeneration,
        P::UndercolorRemoval,
        P::Transfer,
        P::Halftone,
        P::HalftoneOrigin,
    ]);
    const FILLED: Parameters = Parameters::of(&[P::Fill, P::FillAlpha, P::FillOverprint]);
    const STROKED: Parameters = Parameters::of(&[
        P::Stroke,
        P::StrokeAlpha,
        P::StrokeOverprint,
        P::StrokeAdjustment,
        P::Line,
    ]);

    pub(super) const fn of(parameters: &[Parameter]) -> Parameters {
        let mut bits = 0;
        let mut at = 0;
        while at < parameters.len() {
            bits |= 1 << parameters[at] as u32;
            at += 1;
        }
        Parameters(bits)
    }

    pub(super) fn has(self, parameter: Parameter) -> bool {
        self.0 & Parameters::of(&[parameter]).0 != 0
    }

    pub(super) fn less(self, others: Parameters) -> Parameters {
        Parameters(self.0 & !others.0)
    }

    /// Whether one is in both.
    pub(super) fn meets(self, others: Parameters) -> bool {
        self.0 & others.0 != 0
    }
}

impl BitOr for Parameters {
    type Output = Parameters;
    fn bitor(self, others: Parameters) -> Parameters {
        Parameters(self.0 | others.0)
    }
}

/// What of the parameters an edit list changes the stream that `state` is of
/// has set itself, so that what it is run in does not matter there: the colours,
/// and of a line its dash. Of a blend mode it is not said.
pub(super) fn set_here(state: &DrawnState) -> Parameters {
    let by = &state.set_by;
    let sets = [
        (P::Fill, by.fill.space),
        (P::Stroke, by.stroke.space),
        (P::Line, by.dash),
    ];
    let sets = sets.into_iter().filter(|(_, by)| by.is_some());
    sets.fold(Parameters::default(), |all, (parameter, _)| {
        all | Parameters::of(&[parameter])
    })
}

/// Gives `now` what `want` has of `parameter`, one of [`STATES`].
pub(super) fn adopt(parameter: Parameter, now: &mut GraphicsState, want: &GraphicsState) {
    let stored = want.stored_parameters();
    match parameter {
        P::FillAlpha => now.fill_alpha = want.fill_alpha,
        P::StrokeAlpha => now.stroke_alpha = want.stroke_alpha,
        P::Blend => now.blend = want.blend,
        P::SoftMask => now.soft_masked = want.soft_masked,
        _ => now.set_stored(|now| match parameter {
            P::AlphaIsShape => now.alpha_is_shape = stored.alpha_is_shape,
            P::TextKnockout => now.text_knockout = stored.text_knockout,
            P::StrokeOverprint => now.stroke_overprint = stored.stroke_overprint,
            P::FillOverprint => now.fill_overprint = stored.fill_overprint,
            P::OverprintMode => now.overprint_mode = stored.overprint_mode,
            P::StrokeAdjustment => now.stroke_adjustment = stored.stroke_adjustment,
            P::Smoothness => now.smoothness = stored.smoothness,
            P::BlackPoint => now.black_point_compensation = stored.black_point_compensation,
            P::BlackGeneration => now.black_generation.clone_from(&stored.black_generation),
            P::UndercolorRemoval => now
                .undercolor_removal
                .clone_from(&stored.undercolor_removal),
            P::Transfer => now.transfer.clone_from(&stored.transfer),
            P::Halftone => now.halftone.clone_from(&stored.halftone),
            P::HalftoneOrigin => now.halftone_origin = stored.halftone_origin,
            _ => {}
        }),
    }
}

/// Whether the two states have one value of `parameter`, all of it.
pub(super) fn same(parameter: Parameter, one: &GraphicsState, other: &GraphicsState) -> bool {
    let (a, b) = (one.stored_parameters(), other.stored_parameters());
    match parameter {
        P::Fill => Colour::of(one, false) == Colour::of(other, false),
        P::Stroke => Colour::of(one, true) == Colour::of(other, true),
        P::Line => {
            let of = |of: &GraphicsState| (of.line_width, of.line_cap, of.line_join);
            let dash = one.dashes == other.dashes && one.dash_phase == other.dash_phase;
            of(one) == of(other) && one.miter_limit == other.miter_limit && dash
        }
        P::Font => one.text.size == other.text.size && one.text.font == other.text.font,
        P::Text => {
            let of = |of: &TextState| {
                let spacings = (of.char_spacing, of.word_spacing);
                (spacings, of.horizontal_scale, of.render_mode, of.rise)
            };
            of(&one.text) == of(&other.text)
        }
        P::Leading => one.text.leading == other.text.leading,
        P::FillAlpha => one.fill_alpha == other.fill_alpha,
        P::StrokeAlpha => one.stroke_alpha == other.stroke_alpha,
        P::Blend => one.blend == other.blend,
        P::SoftMask => one.soft_masked == other.soft_masked,
        P::Intent => a.rendering_intent == b.rendering_intent,
        P::Flatness => a.flatness == b.flatness,
        P::AlphaIsShape => a.alpha_is_shape == b.alpha_is_shape,
        P::TextKnockout => a.text_knockout == b.text_knockout,
        P::StrokeOverprint => a.stroke_overprint == b.stroke_overprint,
        P::FillOverprint => a.fill_overprint == b.fill_overprint,
        P::OverprintMode => a.overprint_mode == b.overprint_mode,
        P::StrokeAdjustment => a.stroke_adjustment == b.stroke_adjustment,
        P::Smoothness => a.smoothness == b.smoothness,
        P::BlackPoint => a.black_point_compensation == b.black_point_compensation,
        P::BlackGeneration => a.black_generation == b.black_generation,
        P::UndercolorRemoval => a.undercolor_removal == b.undercolor_removal,
        P::Transfer => a.transfer == b.transfer,
        P::Halftone => a.halftone == b.halftone,
        P::HalftoneOrigin => a.halftone_origin == b.halftone_origin,
    }
}

/// What drawing content takes from what is around it, and what it runs.
#[derive(Clone, Debug, Default)]
pub(super) struct Taken {
    /// What it is drawn by of the state it is begun in, without setting it: all
    /// that has to be in force again for it to draw the same.
    pub(super) by: Parameters,
    /// Every stream it runs, by its [`Operation::stream`]: the forms it draws,
    /// the groups of its soft masks and the procedures of its glyphs, and what
    /// each of those runs.
    pub(super) runs: BTreeSet<u64>,
    /// How deep they go, one inside another.
    pub(super) deepest: u32,
    /// Whether it may draw others than those: the cell of a pattern, which is
    /// not run here, or what there was no budget left to run.
    pub(super) draws_more: bool,
}

/// What `content`, whose names are `names`, takes from `state`, the one it is
/// begun in, and what it runs.
///
/// It is run once more, begun with values nobody writes, and what something is
/// painted by that still has the value it was begun with is what nothing in the
/// content set. A value the content sets by chance to the very one it was begun
/// with is said to be taken, and never the other way about.
pub(super) fn taken(content: &[u8], state: &GraphicsState, names: &Arc<PageResources>) -> Taken {
    let mut taking = Taking {
        begun: marked(state),
        names: Arc::clone(names),
        outer: Vec::new(),
        running: 0,
        taken: Taken::default(),
    };
    let begun = taking.begun.clone();
    let place = (Matrix::IDENTITY, Matrix::IDENTITY);
    let work = names.work().map(|work| &**work);
    interpret_from(content, &begun, place, 0, &mut taking, &**names, work);
    taking.taken
}

/// `state`, whatever of it may be drawn by at a value nothing else has, as far
/// as it has such a value. Neither what is shown nor what runs is another by it:
/// the font, a space and a pattern keep their names.
fn marked(state: &GraphicsState) -> GraphicsState {
    /// Euler's constant.
    const MARK: f64 = 0.577_215_664_901_532_9;
    const COLOUR: Rgb16 = Rgb16 {
        r: 0x5772,
        g: 0x1566,
        b: 0x4901,
    };
    let mut marked = state.clone();
    (marked.text.size, marked.text.leading) = (MARK, MARK);
    (marked.fill_alpha, marked.stroke_alpha) = (MARK, MARK);
    (marked.fill_wide, marked.stroke_wide) = (COLOUR, COLOUR);
    // 11.7.5.3: an intent that changes would have a colour resolved again.
    (marked.fill_source, marked.stroke_source) = (None, None);
    marked.blend = match state.blend {
        BlendMode::Normal => BlendMode::Multiply,
        _ => BlendMode::Normal,
    };
    marked.soft_masked = !state.soft_masked;
    marked.set_stored(|stored| {
        stored.rendering_intent = match stored.rendering_intent {
            RenderingIntent::Unrecognised => RenderingIntent::RelativeColorimetric,
            _ => RenderingIntent::Unrecognised,
        };
        stored.black_point_compensation = match stored.black_point_compensation {
            BlackPointCompensation::On => BlackPointCompensation::Off,
            _ => BlackPointCompensation::On,
        };
        stored.alpha_is_shape = !stored.alpha_is_shape;
        stored.text_knockout = !stored.text_knockout;
        stored.stroke_overprint = !stored.stroke_overprint;
        stored.fill_overprint = !stored.fill_overprint;
        stored.overprint_mode = i64::MIN;
        stored.stroke_adjustment = Some(stored.stroke_adjustment != Some(true));
        stored.flatness = Some(MARK);
        stored.smoothness = Some(MARK);
        stored.halftone_origin = Some([MARK, MARK]);
    });
    marked
}

/// What hears how content is drawn, for [`taken`].
struct Taking {
    begun: GraphicsState,
    /// What the names of the stream running stand for, for telling a stencil.
    names: Arc<PageResources>,
    /// The scopes round it, `None` where the stream runs in the one before it.
    outer: Vec<Option<Arc<PageResources>>>,
    /// The nested stream heard of last.
    running: u64,
    taken: Taken,
}

impl Taking {
    /// Something is done by `of` in `state`.
    fn take(&mut self, of: Parameters, state: &GraphicsState) {
        let begun = &self.begun;
        let taken = OPERATORS.into_iter().chain(STATES).filter(|parameter| {
            of.less(self.taken.by).has(*parameter)
                && match parameter {
                    // Of these a part may be set and another not.
                    P::Line | P::Text => true,
                    _ => same(*parameter, state, begun),
                }
        });
        let by = taken.fold(self.taken.by, |all, one| all | Parameters::of(&[one]));
        self.taken.by = by;
    }

    /// Something is filled, or stroked, or painted in colours of its own.
    fn painted(&mut self, fill: bool, stroke: bool, state: &GraphicsState) {
        let mut by = Parameters::PAINTED;
        let mut patterns = Vec::new();
        if fill {
            by = by | Parameters::FILLED;
            patterns.extend(&state.fill_pattern);
        }
        if stroke {
            by = by | Parameters::STROKED;
            patterns.extend(&state.stroke_pattern);
        }
        // It may be a shading's.
        if !patterns.is_empty() {
            by = by | Parameters::of(&[P::Smoothness]);
        }
        let tiling = |name: &&Vec<u8>| self.names.tiling_cell(name).is_some();
        self.taken.draws_more |= patterns.iter().any(tiling);
        self.take(by, state);
    }

    fn enter(&mut self, own: Option<Arc<PageResources>>) {
        let outer = own.map(|own| std::mem::replace(&mut self.names, own));
        self.outer.push(outer);
    }

    fn leave(&mut self) {
        if let Some(Some(outer)) = self.outer.pop() {
            self.names = outer;
        }
    }
}

impl Device for Taking {
    fn reads_operations(&self) -> bool {
        true
    }

    fn operation(&mut self, operation: &Operation<'_>, state: &GraphicsState) {
        // Every stream that runs is heard to end, whatever is in it.
        if operation.depth > 0 {
            self.taken.deepest = self.taken.deepest.max(operation.depth);
            if operation.stream != self.running {
                self.running = operation.stream;
                self.taken.runs.insert(operation.stream);
            }
        }
        let begun = &self.begun;
        let of: &[Parameter] = match operation.operator {
            // Even one that shows nothing moves the pen by them.
            b"Tj" | b"TJ" => &[P::Font, P::Text],
            b"'" | b"\"" => &[P::Font, P::Text, P::Leading],
            b"T*" => &[P::Leading],
            // 8.6.8: the components are of the space in force.
            b"sc" | b"scn" if state.fill_space == begun.fill_space => &[P::Fill],
            b"SC" | b"SCN" if state.stroke_space == begun.stroke_space => &[P::Stroke],
            _ => return,
        };
        match of {
            [P::Fill | P::Stroke] => self.taken.by = self.taken.by | Parameters::of(of),
            _ => self.take(Parameters::of(of), state),
        }
    }

    fn show_glyph(&mut self, _glyph: &Glyph, state: &GraphicsState) {
        let mode = state.text.render_mode;
        self.painted(mode.fills(), mode.strokes(), state);
        self.take(Parameters::of(&[P::TextKnockout]), state);
    }

    fn fill_path(&mut self, _path: &[PathSegment], state: &GraphicsState, _even_odd: bool) {
        self.painted(true, false, state);
    }

    fn stroke_path(&mut self, _path: &[PathSegment], state: &GraphicsState) {
        self.painted(false, true, state);
    }

    fn draw_image(&mut self, image: &ImageRef, state: &GraphicsState) {
        // 8.9.6.2: a stencil is filled, and any inline image may be one.
        let stencil = image.inline || self.names.names_stencil(&image.name);
        self.painted(stencil, false, state);
        self.take(Parameters::of(&[P::FillAlpha, P::FillOverprint]), state);
    }

    fn draw_shading(&mut self, _name: &[u8], state: &GraphicsState) {
        self.painted(false, false, state);
        let own = [P::FillAlpha, P::FillOverprint, P::Smoothness];
        self.take(Parameters::of(&own), state);
    }

    // 11.6.6: they shape the group's result, whose objects they do not.
    fn begin_group(&mut self, _group: Group, state: &GraphicsState) -> bool {
        self.painted(false, false, state);
        self.take(Parameters::of(&[P::FillAlpha]), state);
        true
    }

    fn begin_form(&mut self, _id: u64, name: &[u8]) -> bool {
        self.enter(self.names.form_resources(name));
        true
    }

    fn end_form(&mut self, _id: u64) {
        self.leave();
    }

    fn begin_soft_mask(
        &mut self,
        mask: &MaskGroup,
        _bbox: &[PathSegment],
        _state: &GraphicsState,
    ) -> bool {
        self.enter(FontSource::mask_scope(&*self.names, mask.form.stream));
        true
    }

    fn end_soft_mask(&mut self) {
        self.leave();
    }

    fn begin_type3_glyph(&mut self, font: u64) {
        self.enter(FontSource::type3_scope(&*self.names, font));
    }

    fn end_type3_glyph(&mut self) {
        self.leave();
    }

    // What of it does not run is not heard of.
    fn group_budget_spent(&mut self) {
        self.taken.by = Parameters::ALL;
        self.taken.draws_more = true;
    }

    fn nested_budget_spent(&mut self) {
        self.taken.by = Parameters::ALL;
        self.taken.draws_more = true;
    }

    // Nor was it drawn where it was read, no less deep; another reader goes on.
    fn depth_refused(&mut self) {
        self.taken.draws_more = true;
    }
}

/// A colour as a state holds it, compared part by part.
#[derive(PartialEq)]
pub(super) struct Colour<'g> {
    light: tinker_pdf_content::Rgb,
    pub(super) wide: Rgb16,
    ink: Option<[u8; 4]>,
    family: tinker_pdf_content::ColorFamily,
    colorants: Option<&'g tinker_pdf_content::ColorantTints>,
    space: Option<&'g [u8]>,
    pub(super) pattern: Option<&'g [u8]>,
    source: Option<&'g tinker_pdf_content::ColorSource>,
}

impl<'g> Colour<'g> {
    pub(super) fn of(state: &'g GraphicsState, stroke: bool) -> Colour<'g> {
        if stroke {
            Colour {
                light: state.stroke_color,
                wide: state.stroke_wide,
                ink: state.stroke_ink,
                family: state.stroke_family,
                colorants: state.stroke_colorants.as_deref(),
                space: state.stroke_space.as_deref(),
                pattern: state.stroke_pattern.as_deref(),
                source: state.stroke_source.as_deref(),
            }
        } else {
            Colour {
                light: state.fill_color,
                wide: state.fill_wide,
                ink: state.fill_ink,
                family: state.fill_family,
                colorants: state.fill_colorants.as_deref(),
                space: state.fill_space.as_deref(),
                pattern: state.fill_pattern.as_deref(),
                source: state.fill_source.as_deref(),
            }
        }
    }

    /// Whether it was read through a name, which is one scope's.
    pub(super) fn is_named(&self) -> bool {
        self.space.is_some() || self.pattern.is_some() || self.source.is_some()
    }

    /// Gives `now` the colour `want` has.
    pub(super) fn adopt(now: &mut GraphicsState, want: &GraphicsState, stroke: bool) {
        if stroke {
            now.stroke_color = want.stroke_color;
            now.stroke_wide = want.stroke_wide;
            now.stroke_ink = want.stroke_ink;
            now.stroke_family = want.stroke_family;
            now.stroke_colorants.clone_from(&want.stroke_colorants);
            now.stroke_space.clone_from(&want.stroke_space);
            now.stroke_pattern.clone_from(&want.stroke_pattern);
            now.stroke_source.clone_from(&want.stroke_source);
        } else {
            now.fill_color = want.fill_color;
            now.fill_wide = want.fill_wide;
            now.fill_ink = want.fill_ink;
            now.fill_family = want.fill_family;
            now.fill_colorants.clone_from(&want.fill_colorants);
            now.fill_space.clone_from(&want.fill_space);
            now.fill_pattern.clone_from(&want.fill_pattern);
            now.fill_source.clone_from(&want.fill_source);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::read::scope_of;
    use super::super::Reader;
    use super::*;
    use crate::DocumentEditor;
    use tinker_pdf_cos::CosDocument;

    /// Names for what every case here draws by: `/F0`, a font; `/Im0`, an image;
    /// `/St0`, a stencil; `/Sh0`, a shading; `/Fm0`, a form that sets its own
    /// colour and strokes; `/Gp0`, a group that fills; `/Half`, a state of an
    /// alpha and a blend mode; `/Shade`, one that masks by `/Gp0`; and `/Spot`, a
    /// space.
    fn names() -> Arc<PageResources> {
        const BLEND: &str = "<< /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >>";
        let one_pixel = |of: &str| ("/Subtype /Image /Width 1 /Height 1 ", of.to_string(), "\0");
        let form = |of: &str, content| ("/Subtype /Form /BBox [0 0 9 9] ", of.to_string(), content);
        let mut pdf = format!(
            "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] /MediaBox [0 0 99 99] >>\nendobj\n\
             3 0 obj\n<< /Type /Page /Parent 2 0 R /Resources << \
             /Font << /F0 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> \
             /XObject << /Im0 4 0 R /St0 5 0 R /Fm0 6 0 R /Gp0 7 0 R >> \
             /Shading << /Sh0 << /ShadingType 2 /ColorSpace /DeviceGray \
             /Coords [0 0 9 0] /Function {BLEND} >> >> \
             /ExtGState << /Half << /ca 0.5 /BM /Screen >> \
             /Shade << /SMask << /S /Alpha /G 7 0 R >> >> >> \
             /ColorSpace << /Spot [/Separation /Ink /DeviceGray {BLEND}] >> \
             >> >>\nendobj\n"
        );
        for (at, (kind, entries, content)) in [
            one_pixel("/ColorSpace /DeviceGray /BitsPerComponent 8"),
            one_pixel("/ImageMask true"),
            form("", "1 g 0 0 5 5 re B"),
            form("/Group << /S /Transparency /I true >>", "0 0 5 5 re f"),
        ]
        .into_iter()
        .enumerate()
        {
            pdf += &format!(
                "{} 0 obj\n<< /Type /XObject {kind}{entries} /Length {} >>\nstream\n{content}\n\
                 endstream\nendobj\n",
                4 + at,
                content.len()
            );
        }
        pdf += "trailer\n<< /Size 9 /Root 1 0 R >>\n%%EOF\n";
        let document = CosDocument::open(pdf.into_bytes()).expect("it opens");
        let page = Reader::new(&DocumentEditor::new(Arc::new(document)))
            .and_then(|reader| reader.page(0))
            .expect("the page reads");
        scope_of(&page.source.shared, &page.source.page, None)
    }

    /// **What content is drawn by is what nothing in it sets first**: each case
    /// beside what it takes over from where it is begun, past what whatever
    /// paints is painted by.
    #[test]
    fn content_takes_what_it_does_not_set() {
        let names = names();
        let mut state = GraphicsState::default();
        state.text.font = Some(b"F0".to_vec());
        state.text.size = 9.0;
        state.fill_space = Some(b"DeviceGray".to_vec());
        let shown = [P::Font, P::Text, P::TextKnockout];
        let filled = [P::Fill, P::FillAlpha, P::FillOverprint];
        let stroked = [
            P::Stroke,
            P::StrokeAlpha,
            P::StrokeOverprint,
            P::StrokeAdjustment,
            P::Line,
        ];
        // What an image and a group's result are painted by.
        let result = [P::FillAlpha, P::FillOverprint];
        let of = |lists: &[&[Parameter]]| lists.concat();
        for (content, takes) in [
            ("0 0 5 5 re f", of(&[&filled])),
            ("0 0 5 5 re S", of(&[&stroked])),
            ("0 0 5 5 re B", of(&[&filled, &stroked])),
            ("1 g 0 0 5 5 re f", of(&[&result])),
            ("q 1 g Q 0 0 5 5 re f", of(&[&filled])),
            ("/Half gs 0 0 5 5 re f", vec![P::Fill, P::FillOverprint]),
            // The components are of the space in force, unless one is chosen.
            ("0.5 scn 0 0 5 5 re f", of(&[&filled])),
            ("/Spot cs 0.5 scn 0 0 5 5 re f", of(&[&result])),
            ("BT (a) Tj ET", of(&[&filled, &shown])),
            (
                "BT /F0 9 Tf (a) Tj ET",
                of(&[&filled, &[P::Text, P::TextKnockout]]),
            ),
            ("/Im0 Do", of(&[&result])),
            ("/St0 Do", of(&[&filled])),
            ("BI /W 1 /H 1 /IM true ID \0 EI", of(&[&filled])),
            ("/Sh0 sh", of(&[&result, &[P::Smoothness]])),
            // It fills in a colour of its own, and strokes in the one in force.
            ("/Fm0 Do", of(&[&result, &stroked])),
            // 11.6.6: the alpha in force is the group's result's.
            ("/Gp0 Do", of(&[&filled])),
            // 11.6.5.1: the group of a mask begins with the colours in force. The
            // mask is the one it is begun with, as far as a state tells two.
            ("/Shade gs 1 g 0 0 5 5 re f", of(&[&filled])),
        ] {
            let taken = taken(content.as_bytes(), &state, &names).by;
            let own = taken.less(Parameters::PAINTED);
            assert_eq!(own, Parameters::of(&takes), "{content}");
            let mut painted = Parameters::PAINTED;
            if content.contains("/Half") {
                painted = painted.less(Parameters::of(&[P::Blend]));
            }
            let every = OPERATORS.into_iter().chain(STATES);
            let of_all = every.filter(|p| Parameters::PAINTED.has(*p));
            for parameter in of_all {
                let (is, wants) = (taken.has(parameter), painted.has(parameter));
                assert_eq!(is, wants, "{content}: {parameter:?}");
            }
        }
        // What paints nothing may still move by the state it is in.
        for (content, takes) in [
            ("", vec![]),
            ("0 0 5 5 re W n", vec![]),
            ("1 0 0 rg 5 w /P BMC EMC q Q", vec![]),
            ("BT T* ET", vec![P::Leading]),
            ("BT 1 0 Td 9 TL T* ET", vec![]),
            ("BT () ' ET", vec![P::Font, P::Text, P::Leading]),
        ] {
            let taken = taken(content.as_bytes(), &state, &names).by;
            assert_eq!(taken, Parameters::of(&takes), "{content}");
        }
    }

    /// Every parameter is in one of the two lists, by the bit it has; and what a
    /// graphics state sets is told from the rest, and given alone.
    #[test]
    fn every_parameter_is_told_from_the_others() {
        for (at, parameter) in OPERATORS.into_iter().chain(STATES).enumerate() {
            assert_eq!(parameter as usize, at, "{parameter:?}");
        }
        let plain = GraphicsState::default();
        let other = marked(&plain);
        // Only a function could stand in for one of these, and they are counted
        // as taken whatever they are.
        let kept = [
            P::BlackGeneration,
            P::UndercolorRemoval,
            P::Transfer,
            P::Halftone,
        ];
        for parameter in STATES {
            let alike = kept.contains(&parameter);
            assert_eq!(same(parameter, &plain, &other), alike, "{parameter:?}");
            let mut now = plain.clone();
            adopt(parameter, &mut now, &other);
            assert!(same(parameter, &now, &other), "{parameter:?}");
            for rest in STATES.into_iter().filter(|rest| *rest != parameter) {
                assert!(same(rest, &now, &plain), "{parameter:?} is not {rest:?}");
            }
        }
    }
}
