//! How large the streams are that the pages draw, for what is rounded in them by a
//! distance on the page (`docs/design/optimisation.md`, *Content*).

use std::collections::{HashMap, HashSet};

use tinker_pdf_content::minify::Drawn;
use tinker_pdf_content::{Device, GraphicsState, MaskGroup, Operation, PathSegment};
use tinker_pdf_cos::ObjRef;

use crate::content_filter::Pass;
use crate::drawers::Way;
use crate::nested::Nested;

/// How large each stream is drawn that the content of the pages draws, at the most: a
/// form, the group of a soft mask or the procedure of a glyph, at any remove.
///
/// One is not among them that the cell of a tiling pattern or the appearance of an
/// annotation may draw too, or that is one: nothing here says how large that is. Nor is
/// one whose lines are as wide as what draws it says by the names it has (8.10.1).
#[derive(Debug, Default)]
pub(super) struct Sizes(HashMap<u32, Drawn>);

impl Sizes {
    /// Those of the document that `pass` has, by a run of the content of every page.
    /// `None` where that does not read back.
    pub(super) fn of(pass: &mut Pass<'_>) -> Option<Sizes> {
        let view = pass.view().ok()?;
        let mut measuring = Measuring::default();
        let mut elsewhere = HashSet::new();
        let (mut nested, mut others) = (Nested::default(), Nested::default());
        let mut read = HashSet::new();
        for index in 0..pass.editor().page_count() {
            let page = pass.editor().page_ref(index);
            let Some(page) = page.filter(|page| read.insert(page.num)) else {
                continue;
            };
            measuring.unit = super::unit_of(&view, page);
            // What is not run is not known to draw nothing.
            measuring.is_cut |= pass.run(index, &mut measuring).is_err();
            for reached in nested.reached(pass.editor(), page) {
                let is_cell = reached.way == Way::Cell;
                if !is_cell && reached.way != Way::Appearance {
                    continue;
                }
                // Table 74 has one bring its resources, and it may draw by the names of
                // anything that paints with it where it does not.
                measuring.is_cut |= is_cell && pass.brings(reached.stream).is_none();
                let through = others.reached_from(pass.editor(), reached).into_iter();
                elsewhere.extend(through.map(|reached| reached.stream.num));
            }
        }
        if measuring.is_cut {
            return Some(Sizes::default());
        }
        let Measuring { drawn, setting, .. } = measuring;
        let mut sizes = drawn;
        sizes.retain(|num, _| {
            let sets_by_name = || setting.contains(num);
            let brings = || pass.brings(ObjRef::new(*num, 0)).is_some();
            !elsewhere.contains(num) && (!sets_by_name() || brings())
        });
        Some(Sizes(sizes))
    }

    pub(super) fn get(&self, stream: ObjRef) -> Option<Drawn> {
        self.0.get(&stream.num).copied()
    }
}

/// What hears how large each stream is drawn, a page at a time.
#[derive(Default)]
struct Measuring {
    /// How long a unit of the page at hand is.
    unit: f64,
    /// By the number of each stream.
    drawn: HashMap<u32, Drawn>,
    /// The streams that set a graphics state by a name.
    setting: HashSet<u32>,
    /// Whether something was not run, which may be drawn larger there.
    is_cut: bool,
}

impl Device for Measuring {
    fn reads_operations(&self) -> bool {
        true
    }

    fn operation(&mut self, operation: &Operation<'_>, state: &GraphicsState) {
        if operation.depth == 0 {
            return;
        }
        // As the interpreter packs a reference.
        let stream = (operation.stream >> 16) as u32;
        if operation.span.start == 0 {
            let drawn = Drawn::begun_in(state, self.unit);
            let known = self.drawn.entry(stream).or_insert(drawn);
            *known = known.or(drawn);
        }
        if operation.operator == b"gs" {
            self.setting.insert(stream);
        }
    }

    fn begin_soft_mask(&mut self, _: &MaskGroup, _: &[PathSegment], _: &GraphicsState) -> bool {
        true
    }

    fn group_budget_spent(&mut self) {
        self.is_cut = true;
    }

    fn recursion_refused(&mut self) {
        self.is_cut = true;
    }

    fn nested_budget_spent(&mut self) {
        self.is_cut = true;
    }

    fn depth_refused(&mut self) {
        self.is_cut = true;
    }
}
