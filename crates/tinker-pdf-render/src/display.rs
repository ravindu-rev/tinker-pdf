//! A page recorded once and drawn at any scale: the renderer's half of the
//! retained page.
//!
//! # Why the renderer has a half at all
//!
//! [`tinker_pdf_content::record`] keeps every call the interpreter makes and
//! [`tinker_pdf_content::replay`] makes them again, in order, into any
//! device. That is enough for every call but three, and the three are the
//! whole difficulty: `begin_form`, `begin_group` and `begin_soft_mask` are
//! **questions**, and the interpreter acts on the answer. A declined group is
//! drawn straight onto its parent with the alpha and the blend mode it was
//! invoked with; an accepted one has them reset to their initial values
//! inside it (11.6.6). A declined soft mask leaves the previous one in force.
//! So the states a recording carries are only the renderer's states if the
//! recording was made with **the renderer's answers**, and a replay is only
//! byte-equal to a direct render if both saw the same ones.
//!
//! [`Admission`] is those answers, kept apart from the pixels. The renderer
//! asks it — it is the renderer's own bookkeeping, moved rather than copied —
//! and so does [`DisplayRecorder`], the device a page is recorded through.
//! One implementation, asked by both, is what makes the two agree by
//! construction rather than by a test that happens to cover the case.
//!
//! # Why the answers do not depend on the scale
//!
//! Every input [`Admission`] reads is a count or a flag the content stream
//! decides — how many groups are open, how many buffers have been spent,
//! whether an enclosing marked-content scope hides its contents. None of them
//! is a pixel. That is a property this module has to keep: an answer taken
//! from the canvas (a group whose clip misses it, a mask whose box does) would
//! be one answer at the scale the page was recorded at and another at the
//! scale it is replayed at, and the renderer's September 2026 change to accept
//! such a group over a buffer of no pixels, rather than declining it, is what
//! removed the last one.
//!
//! The one input that is not the stream's is cancellation, which the recorder
//! never sees — a caller's token is the replaying renderer's — and a replay
//! into a cancelled renderer is told no, and [`tinker_pdf_content::replay`]
//! says what it does then. The recorder stops the interpreter only for its
//! own reason, below, and a recording it stopped is never replayed.
//!
//! # How much a recording may hold
//!
//! **At most [`MAX_DISPLAY_LIST_BYTES`].** A recording keeps every call with
//! its own copy of the state and the path, so what it holds is the
//! interpreter's *work*, not the file's size — and work multiplies through
//! forms. Past the cap the recorder keeps nothing, tells the interpreter to
//! stop, and says so ([`DisplayRecorder::overflowed`]); the caller then draws
//! the page the direct way, which holds one canvas whatever the page does.

use std::sync::Arc;

use tinker_pdf_content::record::{Answers, Event, RecordingDevice};
use tinker_pdf_content::{
    Device, Glyph, GraphicsState, Group, ImageRef, MarkedProps, MaskGroup, PathSegment,
    StoredParameters,
};

use crate::{MAX_GROUP_BUFFERS, MAX_GROUP_DEPTH};

/// The most one recording may hold, in bytes as [`DisplayRecorder`] counts
/// them: the page's content and its annotations' appearances together.
///
/// A recording keeps every call the interpreter made, each with its own copy
/// of the graphics state and of its path, so what it costs is the
/// interpreter's work rather than the file's length — and work multiplies: a
/// form that invokes a form four times, sixteen forms deep, is 4^16 calls
/// from a file of a few kilobytes. The review of lane 4C measured a 1 940-byte
/// file of ten such forms record 1 310 719 calls at a peak of 635 376 kB,
/// where a direct render of the same page holds one canvas. Past this cap the recorder keeps
/// nothing and stops the interpreter, and the facade's `DisplayList` draws
/// every render by interpreting the page again: the same bitmap at a direct
/// render's cost, so the cap degrades and never refuses.
///
/// | | Bytes recorded |
/// | --- | --- |
/// | The most any fixture in this repository spends | 67 108 864 |
/// | A 200-page comic, whose largest page is one image | 1 000 |
/// | A dense 200-page fixed document, 2 000 elements and 40 000 path segments a page | 3 264 000 |
/// | A 300-page reflowable book, a page of 2 500 glyphs | 1 290 000 |
/// | **This cap** | **64 MiB** |
///
/// The count is [`kept_bytes`]: each event's own size, the state it carries
/// with that state's heap parts, its path at `size_of::<PathSegment>()` a
/// segment, and every name, string, inline image and mask-group stream it
/// copies — what the recording allocates, short of the allocator's own
/// bookkeeping — and the stored parameters a state shares, once per change
/// (`DisplayRecorder::count`). The yardsticks are on a 64-bit target, where an
/// event is 168 bytes, a state 344 and a segment 56: a fixed page's two
/// thousand elements and forty thousand segments are 3 264 000, a book page's
/// glyphs 1.29 MB, and a comic page — `q`, the image's `cm` and `Do`, `Q` —
/// under a kilobyte. The cap clears the densest by 21x, and a page past it
/// still draws. The fixtures' figure is the cap itself and is allowed, for
/// `MAX_PAGE_PIXELS`'s reason: the test that fires it records past it, and the
/// count never passes it — the call that would is dropped with everything
/// before it.
///
/// Reachable: `0 0 1 1 re f` is thirteen bytes of content and one recorded
/// fill of five segments, 792 bytes, so a content stream as long as
/// `MAX_DECODED_STREAM` records 7.6 GiB before any form multiplies it.
pub const MAX_DISPLAY_LIST_BYTES: usize = 64 << 20;

/// What one recorded event holds, in bytes, as [`MAX_DISPLAY_LIST_BYTES`]
/// counts it: its own size, and everything it copied to the heap
/// ([`Event::kept_bytes`], the one count a kept form's recording is bounded
/// by too), its colours' colorants with each state that carries them. The
/// stored parameters its state shares are the recorder's to count, once per
/// change.
#[must_use]
pub fn kept_bytes(event: &Event) -> usize {
    event.kept_bytes()
}

/// The graphics state an event carries, if it carries one.
fn event_state(event: &Event) -> Option<&GraphicsState> {
    match event {
        Event::ShowGlyph { state, .. }
        | Event::FillPath { state, .. }
        | Event::StrokePath { state, .. }
        | Event::ClipPath { state, .. }
        | Event::DrawImage { state, .. }
        | Event::DrawShading { state, .. }
        | Event::BeginGroup { state, .. }
        | Event::BeginSoftMask { state, .. } => state.as_deref(),
        _ => None,
    }
}

/// The renderer's answers to the interpreter's questions, apart from its
/// pixels.
///
/// See the module documentation for why this is its own type. Every field is
/// something the content stream decides; none is a pixel, a scale or a
/// rectangle.
#[derive(Clone, Debug, Default)]
pub struct Admission {
    /// Marked-content scopes currently open, innermost last: whether each one
    /// hides what it encloses (8.11.3.2, 14.6.2).
    ///
    /// A stack rather than a counter, because `EMC` has to know whether the
    /// scope it closes was one of the hiding ones. Bounded by the
    /// interpreter's own nesting cap, which is why there is no second cap
    /// here.
    marked: Vec<bool>,
    /// How many of `marked` hide, so the question every paint asks is a
    /// comparison rather than a scan: those round a soft mask's group are put
    /// aside while it runs.
    hidden_depth: u32,
    /// What `hidden_depth` was where each open soft mask's group began, innermost
    /// last.
    aside: Vec<u32>,
    /// Transparency groups accepted and not yet ended.
    groups: usize,
    /// Soft-mask groups accepted and not yet ended.
    masks: usize,
    /// Group buffers opened so far, at any depth, against
    /// [`MAX_GROUP_BUFFERS`]. Spent and never refunded: unwinding a group
    /// returns its memory but not its budget, because the cost this bounds is
    /// the work already done rather than the memory still held.
    buffers: u32,
    /// Whether the budget above ever declined a group, reported once at the
    /// end rather than per decline: a page that has run out asks repeatedly,
    /// and forty thousand identical warnings is not a report.
    budget_spent: bool,
}

impl Admission {
    /// A page with nothing open.
    #[must_use]
    pub fn new() -> Admission {
        Admission::default()
    }

    /// `BMC` or `BDC`, with the scope's **own** visibility.
    pub fn begin_marked_content(&mut self, visible: bool) {
        self.marked.push(!visible);
        if !visible {
            self.hidden_depth = self.hidden_depth.saturating_add(1);
        }
    }

    /// `EMC`. One with nothing open is dropped, which is what the interpreter
    /// does with the stray ones a damaged stream carries.
    pub fn end_marked_content(&mut self) {
        if self.marked.pop() == Some(true) {
            self.hidden_depth = self.hidden_depth.saturating_sub(1);
        }
    }

    /// Whether any open scope hides what it encloses.
    ///
    /// 8.11.3.2: hidden content is not *skipped* — every operator inside the
    /// scope still runs, the text pen still advances, `q` and `Q` still
    /// balance. Only painting stops, and a group, being a paint, is declined.
    #[must_use]
    pub fn hidden(&self) -> bool {
        self.hidden_depth > 0
    }

    /// Whether a transparency group is accepted, spending a buffer if it is.
    ///
    /// Declined inside hidden content, past [`MAX_GROUP_DEPTH`] open groups,
    /// and once [`MAX_GROUP_BUFFERS`] have been spent — the last of which is
    /// remembered for [`Admission::budget_spent`].
    pub fn begin_group(&mut self) -> bool {
        if self.hidden() || self.groups >= MAX_GROUP_DEPTH {
            return false;
        }
        if !self.spend() {
            return false;
        }
        self.groups = self.groups.saturating_add(1);
        true
    }

    /// The innermost accepted group ended.
    pub fn end_group(&mut self) {
        self.groups = self.groups.saturating_sub(1);
    }

    /// Whether a soft-mask group is accepted, spending a buffer if it is.
    ///
    /// **Not** declined inside hidden content, and its group is not hidden with it:
    /// the mask is graphics state, which 8.11.3.2 has be the same past the scope
    /// *"whether the optional content is visible or not"*, and a paint after the
    /// scope closes is masked by what the group draws. Depth counts the groups open
    /// as well as the masks, because both hold a buffer.
    pub fn begin_soft_mask(&mut self) -> bool {
        if self.masks.saturating_add(self.groups) >= MAX_GROUP_DEPTH {
            return false;
        }
        if !self.spend() {
            return false;
        }
        self.masks = self.masks.saturating_add(1);
        self.aside.push(std::mem::take(&mut self.hidden_depth));
        true
    }

    /// The innermost accepted soft-mask group ended.
    pub fn end_soft_mask(&mut self) {
        self.masks = self.masks.saturating_sub(1);
        if let Some(outside) = self.aside.pop() {
            self.hidden_depth = outside;
        }
    }

    /// Group buffers opened so far.
    #[must_use]
    pub fn buffers(&self) -> u32 {
        self.buffers
    }

    /// Whether [`MAX_GROUP_BUFFERS`] ever declined one, or the interpreter's
    /// own group budget passed groups over ([`Admission::note_budget_spent`]).
    #[must_use]
    pub fn budget_spent(&self) -> bool {
        self.budget_spent
    }

    /// The interpreter ran out of its group budget
    /// (`tinker_pdf_content::MAX_GROUP_RUNS`) and runs no more groups or
    /// masks, so the page loses them to a budget all the same: reported as
    /// this one's, at the buffers it had opened.
    pub fn note_budget_spent(&mut self) {
        self.budget_spent = true;
    }

    /// Whether this admission, from where it stands, gives every answer
    /// `events` records to the questions in them — each form entered, each
    /// group and mask accepted or declined as recorded, the marked-content
    /// scopes and the brackets between them taken as they come — worked out
    /// on a copy, so nothing here changes: what a renderer and a recorder
    /// that ask this admission answer `Device::answers_alike` with, short of
    /// cancellation, which declines everything and is theirs to ask.
    #[must_use]
    pub fn answers_alike(&self, events: &[Event]) -> bool {
        let mut admission = self.clone();
        for event in events {
            match event {
                Event::BeginMarkedContent(scope) => admission.begin_marked_content(scope.visible),
                Event::EndMarkedContent => admission.end_marked_content(),
                // Every form a renderer is not cancelled out of is entered.
                Event::BeginForm { entered, .. } => {
                    if !*entered {
                        return false;
                    }
                }
                Event::BeginGroup { entered, .. } => {
                    if admission.begin_group() != *entered {
                        return false;
                    }
                }
                Event::EndGroup => admission.end_group(),
                Event::BeginSoftMask { entered, .. } => {
                    if admission.begin_soft_mask() != *entered {
                        return false;
                    }
                }
                Event::EndSoftMask => admission.end_soft_mask(),
                Event::GroupBudgetSpent => admission.note_budget_spent(),
                _ => {}
            }
        }
        true
    }

    /// Spends one buffer from the budget, or records that there was none.
    fn spend(&mut self) -> bool {
        if self.buffers >= MAX_GROUP_BUFFERS {
            self.budget_spent = true;
            return false;
        }
        self.buffers = self.buffers.saturating_add(1);
        true
    }
}

/// The device a page is recorded through for a retained page.
///
/// A [`RecordingDevice`] capturing everything, answering the interpreter's
/// questions as a [`crate::Renderer`] would — through the same
/// [`Admission`] — so that what it keeps is what the renderer would have been
/// handed. Recording draws nothing, decodes nothing and resolves no resource;
/// the resources are the replaying renderer's business.
///
/// One recorder may record several streams in turn — a page's content and
/// then each of its annotations' appearances — and [`DisplayRecorder::take`]
/// splits the events between them while the answers carry on, because a
/// renderer drawing them carries one budget across all of them. The byte
/// budget ([`MAX_DISPLAY_LIST_BYTES`]) is carried across them for the same
/// reason: it bounds what one retained page holds, content and annotations
/// together.
#[derive(Debug)]
pub struct DisplayRecorder {
    events: RecordingDevice,
    admission: Admission,
    /// What everything recorded so far holds, by [`kept_bytes`], across every
    /// [`DisplayRecorder::take`].
    kept: usize,
    /// How many of `events` are already in `kept`.
    counted: usize,
    /// The most `kept` may reach: [`MAX_DISPLAY_LIST_BYTES`] unless a caller
    /// asked for less, or set another for the document.
    budget: usize,
    /// Whether the budget was passed, after which nothing is kept.
    overflowed: bool,
    /// The stored parameters last counted (`GraphicsState::stored`): a value
    /// every event after a `gs` shares is counted once, when the recording
    /// first holds it, and again when an event holds another.
    stored: Option<Arc<StoredParameters>>,
    /// Whether the states recorded carry what each colour paints by colorant
    /// ([`DisplayRecorder::recording_colorants`]).
    colorants: bool,
}

impl Default for DisplayRecorder {
    fn default() -> Self {
        DisplayRecorder::new()
    }
}

impl DisplayRecorder {
    /// A recorder with nothing recorded and nothing open.
    #[must_use]
    pub fn new() -> DisplayRecorder {
        DisplayRecorder {
            events: RecordingDevice::new().answering(Answers {
                forms: true,
                groups: true,
                soft_masks: true,
                cancelled: false,
            }),
            admission: Admission::new(),
            kept: 0,
            counted: 0,
            budget: MAX_DISPLAY_LIST_BYTES,
            overflowed: false,
            stored: None,
            colorants: false,
        }
    }

    /// The same recorder, telling the interpreter it composites colorants
    /// when `colorants` is true (`Device::composites_colorants`): every state
    /// it records then carries what each colour paints by colorant, for a
    /// replay onto plates — a render simulating overprint — and counts it in
    /// [`kept_bytes`], so [`MAX_DISPLAY_LIST_BYTES`] still bounds the
    /// recording. False, the default, records the light a page draws and
    /// asks the resources nothing of the kind.
    #[must_use]
    pub fn recording_colorants(mut self, colorants: bool) -> DisplayRecorder {
        self.colorants = colorants;
        self.events = std::mem::take(&mut self.events).recording_colorants(colorants);
        self
    }

    /// The same recorder under a smaller budget than
    /// [`MAX_DISPLAY_LIST_BYTES`]; a larger one is read as the cap, so this
    /// lowers the ceiling and cannot raise it.
    #[must_use]
    pub fn with_budget(self, bytes: usize) -> DisplayRecorder {
        self.within(bytes.min(MAX_DISPLAY_LIST_BYTES))
    }

    /// The same recorder under `bytes`, which a document's opener set in place of
    /// [`MAX_DISPLAY_LIST_BYTES`].
    #[must_use]
    pub fn within(mut self, bytes: usize) -> DisplayRecorder {
        self.budget = bytes;
        self
    }

    /// The events recorded since the last call, leaving the answers' state
    /// where it is. Empty once the recorder has [`overflowed`], whatever was
    /// recorded before.
    ///
    /// [`overflowed`]: DisplayRecorder::overflowed
    pub fn take(&mut self) -> Vec<Event> {
        let answers = self.events.answers();
        self.counted = 0;
        let next = RecordingDevice::new()
            .answering(answers)
            .recording_colorants(self.colorants);
        std::mem::replace(&mut self.events, next).into_events()
    }

    /// The answers' state, for a caller that wants to know what was spent.
    #[must_use]
    pub fn admission(&self) -> &Admission {
        &self.admission
    }

    /// Whether the recording passed its budget. From that call on the
    /// recorder holds nothing — what it had kept is dropped, and the events
    /// [`DisplayRecorder::take`] returned before are the caller's to drop —
    /// declines every question, and answers `is_cancelled` with yes, so the
    /// interpreter stops at its next operator. A caller seeing this draws the
    /// page the direct way.
    #[must_use]
    pub fn overflowed(&self) -> bool {
        self.overflowed
    }

    /// What everything recorded so far holds, by [`kept_bytes`]; never more
    /// than the budget.
    #[must_use]
    pub fn kept(&self) -> usize {
        self.kept
    }

    /// Sets the answer the next question of one kind gets.
    fn answer(&mut self, set: impl FnOnce(&mut Answers)) {
        let mut answers = self.events.answers();
        set(&mut answers);
        self.events.set_answers(answers);
    }

    /// Counts what the last call recorded, and overflows if it passes the
    /// budget: the call that would is dropped with everything before it, so
    /// `kept` never passes the budget.
    fn count(&mut self) {
        let events = self.events.events();
        let mut added = 0usize;
        for event in events.get(self.counted..).unwrap_or_default() {
            added = added.saturating_add(kept_bytes(event));
            if let Some(stored) = event_state(event).and_then(|state| state.stored.as_ref()) {
                if !self
                    .stored
                    .as_ref()
                    .is_some_and(|last| Arc::ptr_eq(last, stored))
                {
                    added = added.saturating_add(core::mem::size_of::<StoredParameters>());
                    self.stored = Some(Arc::clone(stored));
                }
            }
        }
        self.counted = events.len();
        if self.kept.saturating_add(added) > self.budget {
            self.overflowed = true;
            self.events = RecordingDevice::new()
                .answering(Answers {
                    forms: false,
                    groups: false,
                    soft_masks: false,
                    cancelled: true,
                })
                .recording_colorants(self.colorants);
            self.counted = 0;
        } else {
            self.kept = self.kept.saturating_add(added);
        }
    }
}

impl Device for DisplayRecorder {
    fn show_glyph(&mut self, glyph: &Glyph, state: &GraphicsState) {
        if !self.overflowed {
            self.events.show_glyph(glyph, state);
            self.count();
        }
    }

    fn begin_text(&mut self) {
        if !self.overflowed {
            self.events.begin_text();
            self.count();
        }
    }

    fn end_text(&mut self) {
        if !self.overflowed {
            self.events.end_text();
            self.count();
        }
    }

    fn fill_path(&mut self, path: &[PathSegment], state: &GraphicsState, even_odd: bool) {
        if !self.overflowed {
            self.events.fill_path(path, state, even_odd);
            self.count();
        }
    }

    fn stroke_path(&mut self, path: &[PathSegment], state: &GraphicsState) {
        if !self.overflowed {
            self.events.stroke_path(path, state);
            self.count();
        }
    }

    fn clip_path(&mut self, path: &[PathSegment], state: &GraphicsState, even_odd: bool) {
        if !self.overflowed {
            self.events.clip_path(path, state, even_odd);
            self.count();
        }
    }

    fn save_state(&mut self) {
        if !self.overflowed {
            self.events.save_state();
            self.count();
        }
    }

    fn restore_state(&mut self) {
        if !self.overflowed {
            self.events.restore_state();
            self.count();
        }
    }

    fn draw_image(&mut self, image: &ImageRef, state: &GraphicsState) {
        if !self.overflowed {
            self.events.draw_image(image, state);
            self.count();
        }
    }

    fn draw_shading(&mut self, name: &[u8], state: &GraphicsState) {
        if !self.overflowed {
            self.events.draw_shading(name, state);
            self.count();
        }
    }

    fn begin_marked_content(
        &mut self,
        tag: &[u8],
        visible: bool,
        hidden_layer: Option<&str>,
        props: Option<&MarkedProps>,
    ) {
        if !self.overflowed {
            self.admission.begin_marked_content(visible);
            self.events
                .begin_marked_content(tag, visible, hidden_layer, props);
            self.count();
        }
    }

    fn end_marked_content(&mut self) {
        if !self.overflowed {
            self.admission.end_marked_content();
            self.events.end_marked_content();
            self.count();
        }
    }

    fn begin_form(&mut self, id: u64, name: &[u8]) -> bool {
        if self.overflowed {
            return false;
        }
        // The renderer enters every form it is not cancelled out of.
        self.answer(|answers| answers.forms = true);
        let entered = self.events.begin_form(id, name);
        self.count();
        // Declined if this very call passed the budget: an entered form whose
        // `BeginForm` was dropped would be closed by an `end_form` with
        // nothing to close.
        entered && !self.overflowed
    }

    fn end_form(&mut self, id: u64) {
        if !self.overflowed {
            self.events.end_form(id);
            self.count();
        }
    }

    fn begin_type3_glyph(&mut self, font: u64) {
        if !self.overflowed {
            self.events.begin_type3_glyph(font);
            self.count();
        }
    }

    fn end_type3_glyph(&mut self) {
        if !self.overflowed {
            self.events.end_type3_glyph();
            self.count();
        }
    }

    fn begin_group(&mut self, group: Group, state: &GraphicsState) -> bool {
        if self.overflowed {
            return false;
        }
        let accepted = self.admission.begin_group();
        self.answer(|answers| answers.groups = accepted);
        let entered = self.events.begin_group(group, state);
        self.count();
        entered && !self.overflowed
    }

    fn end_group(&mut self) {
        if !self.overflowed {
            self.admission.end_group();
            self.events.end_group();
            self.count();
        }
    }

    fn begin_soft_mask(
        &mut self,
        mask: &MaskGroup,
        bbox: &[PathSegment],
        state: &GraphicsState,
    ) -> bool {
        if self.overflowed {
            return false;
        }
        let accepted = self.admission.begin_soft_mask();
        self.answer(|answers| answers.soft_masks = accepted);
        let entered = self.events.begin_soft_mask(mask, bbox, state);
        self.count();
        entered && !self.overflowed
    }

    fn end_soft_mask(&mut self) {
        if !self.overflowed {
            self.admission.end_soft_mask();
            self.events.end_soft_mask();
            self.count();
        }
    }

    fn clear_soft_mask(&mut self) {
        if !self.overflowed {
            self.events.clear_soft_mask();
            self.count();
        }
    }

    /// Recorded, so that the replay tells the renderer what the
    /// interpretation passed over, as a direct render is told.
    fn group_budget_spent(&mut self) {
        if !self.overflowed {
            self.admission.note_budget_spent();
            self.events.group_budget_spent();
            self.count();
        }
    }

    /// Recorded for the same reason as the group budget's notice.
    fn recursion_refused(&mut self) {
        if !self.overflowed {
            self.events.recursion_refused();
            self.count();
        }
    }

    /// Recorded for the same reason as the group budget's notice.
    fn nested_budget_spent(&mut self) {
        if !self.overflowed {
            self.events.nested_budget_spent();
            self.count();
        }
    }

    /// Recorded for the same reason as the group budget's notice.
    fn depth_refused(&mut self) {
        if !self.overflowed {
            self.events.depth_refused();
            self.count();
        }
    }

    /// Yes once the budget is passed: nothing more would be kept, so nothing
    /// more is worth interpreting. Never otherwise — cancellation is the
    /// replaying renderer's, not the recording's (see the module
    /// documentation).
    fn is_cancelled(&self) -> bool {
        self.overflowed
    }

    /// The renderer's admission's answer, as the recorder answers by it; and
    /// never once the budget is passed, when it declines everything.
    fn answers_alike(&self, events: &[Event]) -> bool {
        !self.overflowed && self.admission.answers_alike(events)
    }

    /// Whether the states recorded carry each colour's colorants
    /// ([`DisplayRecorder::recording_colorants`]).
    fn composites_colorants(&self) -> bool {
        self.colorants
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tinker_pdf_content::{ColorantKind, ColorantTint, ColorantTints, Matrix};

    /// A fill of `segments` segments, and what one recording of it holds.
    fn fill(segments: usize) -> (Vec<PathSegment>, usize) {
        let path: Vec<PathSegment> = (0..segments)
            .map(|i| PathSegment::LineTo {
                x: i as f64,
                y: 1.0,
            })
            .collect();
        let state = GraphicsState::new(Matrix::IDENTITY);
        let event = Event::FillPath {
            path: path.clone(),
            even_odd: false,
            state: Some(Box::new(state)),
        };
        (path, kept_bytes(&event))
    }

    /// **The budget fires, by the recorder's own report and not by a clock.**
    /// Fills of a thousand segments under a budget of ten of them: nine are
    /// kept and counted exactly, the tenth fits, the eleventh passes the
    /// budget — and from that call the recorder holds nothing, declines
    /// every question and tells the interpreter to stop.
    #[test]
    fn a_recording_past_its_budget_keeps_nothing_and_stops_the_interpreter() {
        let (path, each) = fill(1_000);
        assert!(
            each >= 1_000 * core::mem::size_of::<PathSegment>(),
            "a fill holds its path: {each}"
        );
        let state = GraphicsState::new(Matrix::IDENTITY);
        let mut recorder = DisplayRecorder::new().with_budget(each * 10);
        for count in 1..=10 {
            recorder.fill_path(&path, &state, false);
            assert!(!recorder.overflowed(), "fill {count} fits");
            assert_eq!(recorder.kept(), each * count, "counted exactly");
        }
        assert!(!recorder.is_cancelled());
        recorder.fill_path(&path, &state, false);
        assert!(recorder.overflowed(), "the eleventh passes the budget");
        assert!(
            recorder.is_cancelled(),
            "and the interpreter is told to stop"
        );
        assert!(recorder.kept() <= each * 10, "the count never passes it");
        assert!(!recorder.begin_form(1, b"F"), "every question declined");
        assert!(!recorder.begin_group(Group::default(), &state));
        recorder.fill_path(&path, &state, false);
        assert!(recorder.take().is_empty(), "and nothing is kept");
    }

    /// The default budget is the cap, a larger one is read as the cap, and
    /// the budget is carried across [`DisplayRecorder::take`] — a page's
    /// content and its annotations are one retained page.
    #[test]
    fn the_budget_is_the_cap_and_spans_every_take() {
        let (path, each) = fill(100);
        let state = GraphicsState::new(Matrix::IDENTITY);
        assert_eq!(DisplayRecorder::new().budget, MAX_DISPLAY_LIST_BYTES);
        assert_eq!(DisplayRecorder::default().budget, MAX_DISPLAY_LIST_BYTES);
        assert_eq!(
            DisplayRecorder::new().with_budget(usize::MAX).budget,
            MAX_DISPLAY_LIST_BYTES
        );
        let mut recorder = DisplayRecorder::new().with_budget(each * 3);
        recorder.fill_path(&path, &state, false);
        recorder.fill_path(&path, &state, false);
        assert_eq!(recorder.take().len(), 2);
        recorder.fill_path(&path, &state, false);
        assert!(!recorder.overflowed());
        recorder.fill_path(&path, &state, false);
        assert!(recorder.overflowed(), "the fourth, across the take");
        assert!(recorder.take().is_empty());
    }

    /// **The stored parameters are counted once per change**: three fills
    /// sharing one value count it once, a fourth and fifth holding another
    /// count it once more, and a state with none counts nothing more.
    #[test]
    fn stored_parameters_are_counted_once_per_change() {
        let (path, each) = fill(10);
        let stored = core::mem::size_of::<StoredParameters>();
        let mut state = GraphicsState::new(Matrix::IDENTITY);
        state.set_stored(|s| s.smoothness = Some(0.5));
        let mut recorder = DisplayRecorder::new();
        for _ in 0..3 {
            recorder.fill_path(&path, &state, false);
        }
        assert_eq!(recorder.kept(), 3 * each + stored);

        state.set_stored(|s| s.smoothness = Some(0.25));
        recorder.fill_path(&path, &state, false);
        recorder.fill_path(&path, &state, false);
        assert_eq!(recorder.kept(), 5 * each + 2 * stored);

        recorder.fill_path(&path, &GraphicsState::new(Matrix::IDENTITY), false);
        assert_eq!(recorder.kept(), 6 * each + 2 * stored);
    }

    /// **A recorded state counts its colorants** (RC-04.7), with each event
    /// that carries them, as a colour's source is: each fill carrying one
    /// colour's colorants counts their record, their list of tints and every
    /// colorant's name; a stroke colour's are counted beside the fill's, the
    /// same colorants shared by both counted with each; a spot's name by its
    /// own length; a state with none counts nothing; and colorants that pass
    /// the budget overflow the recording as any other bytes do, so
    /// `MAX_DISPLAY_LIST_BYTES` bounds what a recording holds with them.
    #[test]
    fn a_recorded_state_counts_its_colorants() {
        use core::mem::size_of;
        let (path, each) = fill(10);
        let process = Arc::new(ColorantTints::device_cmyk([1, 2, 3, 4]));
        let process_bytes = size_of::<ColorantTints>()
            + process.tints.capacity() * size_of::<ColorantTint>()
            + b"CyanMagentaYellowBlack".len();
        let mut state = GraphicsState::new(Matrix::IDENTITY);
        state.fill_colorants = Some(Arc::clone(&process));
        let mut recorder = DisplayRecorder::new();
        for _ in 0..3 {
            recorder.fill_path(&path, &state, false);
        }
        assert_eq!(
            recorder.kept(),
            3 * (each + process_bytes),
            "each fill counts the colorants it carries"
        );

        state.stroke_colorants = Some(Arc::clone(&process));
        recorder.stroke_path(&path, &state);
        assert_eq!(
            recorder.kept(),
            4 * each + 5 * process_bytes,
            "the stroke colour's beside the fill's"
        );

        let spot = Arc::new(ColorantTints {
            kind: ColorantKind::Colorants,
            tints: vec![ColorantTint {
                name: Arc::from(&b"PANTONE 131"[..]),
                tint: 200,
                alone: None,
                zero: false,
            }],
            alternate: Some([0, 100, 200, 0]),
            process: None,
        });
        let spot_bytes = size_of::<ColorantTints>()
            + spot.tints.capacity() * size_of::<ColorantTint>()
            + b"PANTONE 131".len();
        state.fill_colorants = Some(spot);
        state.stroke_colorants = None;
        recorder.fill_path(&path, &state, false);
        recorder.fill_path(&path, &state, false);
        assert_eq!(
            recorder.kept(),
            6 * each + 5 * process_bytes + 2 * spot_bytes,
            "a spot's name counted by its length"
        );

        recorder.fill_path(&path, &GraphicsState::new(Matrix::IDENTITY), false);
        assert_eq!(
            recorder.kept(),
            7 * each + 5 * process_bytes + 2 * spot_bytes,
            "a state with none counts nothing"
        );

        // A budget the fill's bytes fit and its colorants do not.
        let mut tight = DisplayRecorder::new().with_budget(each + process_bytes - 1);
        let mut coloured = GraphicsState::new(Matrix::IDENTITY);
        coloured.fill_colorants = Some(Arc::new(ColorantTints::device_cmyk([9, 9, 9, 9])));
        tight.fill_path(&path, &coloured, false);
        assert!(tight.overflowed(), "the colorants pass the budget");
        assert!(tight.take().is_empty(), "and nothing is kept");
    }

    /// **A recorder records colorants only when asked** (RC-03.3): by
    /// default it tells the interpreter it composites none and a DeviceCMYK
    /// fill's state carries none; asked, the same fill's carries the
    /// colour's own components on the process colorants, and so does every
    /// stream recorded after a take, until the recorder is asked otherwise.
    #[test]
    fn a_recorder_records_colorants_only_when_asked() {
        struct NoFonts;
        impl tinker_pdf_content::FontSource for NoFonts {
            fn decode(&self, _font: &[u8], _bytes: &[u8]) -> Vec<(u32, String, f64)> {
                Vec::new()
            }
            fn vertical_metrics(&self, _font: &[u8], _code: u32) -> (f64, f64, f64) {
                (0.0, 0.0, 0.0)
            }
        }
        let fill_colorants = |events: &[Event]| -> Vec<Option<ColorantTints>> {
            events
                .iter()
                .filter_map(|event| match event {
                    Event::FillPath { state, .. } => Some(
                        state
                            .as_ref()
                            .and_then(|state| state.fill_colorants.as_deref().cloned()),
                    ),
                    _ => None,
                })
                .collect()
        };
        let content = b"1 0 0 0 k 0 0 1 1 re f";

        let mut light = DisplayRecorder::new();
        assert!(!light.composites_colorants());
        tinker_pdf_content::interpret(content, Matrix::IDENTITY, &mut light, &NoFonts);
        assert_eq!(fill_colorants(&light.take()), vec![None]);

        let mut inked = DisplayRecorder::new().recording_colorants(true);
        assert!(inked.composites_colorants());
        let cyan = Some(ColorantTints::device_cmyk([255, 0, 0, 0]));
        tinker_pdf_content::interpret(content, Matrix::IDENTITY, &mut inked, &NoFonts);
        assert_eq!(fill_colorants(&inked.take()), vec![cyan.clone()]);
        assert!(inked.composites_colorants(), "a take keeps the answer");
        tinker_pdf_content::interpret(content, Matrix::IDENTITY, &mut inked, &NoFonts);
        assert_eq!(fill_colorants(&inked.take()), vec![cyan]);

        let mut again = DisplayRecorder::new()
            .recording_colorants(true)
            .recording_colorants(false);
        assert!(!again.composites_colorants());
        tinker_pdf_content::interpret(content, Matrix::IDENTITY, &mut again, &NoFonts);
        assert_eq!(fill_colorants(&again.take()), vec![None]);
    }

    /// What an event holds counts what it copied: an inline image's data, a
    /// marked-content scope's `/ActualText`, a mask group's content stream —
    /// the three ways a short operator copies a long string into a recording.
    #[test]
    fn kept_bytes_counts_what_an_event_copied() {
        let base = kept_bytes(&Event::SaveState);
        assert_eq!(base, core::mem::size_of::<Event>());
        let image = ImageRef {
            name: Vec::new(),
            inline: true,
            inline_dict: Vec::new(),
            inline_data: vec![0; 10_000],
        };
        let drawn = kept_bytes(&Event::DrawImage { image, state: None });
        assert!(drawn >= base + 10_000, "{drawn}");
        let scope = tinker_pdf_content::MarkedScope {
            tag: b"Span".to_vec(),
            visible: true,
            hidden_layer: None,
            props: Some(MarkedProps {
                actual_text: Some("x".repeat(10_000)),
                ..MarkedProps::default()
            }),
        };
        let marked = kept_bytes(&Event::BeginMarkedContent(scope));
        assert!(marked >= base + 10_000, "{marked}");
    }
}
