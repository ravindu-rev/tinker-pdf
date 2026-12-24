//! What an edit list asks, gathered by the stream each thing it names is
//! written in: the page's own content, and that of each form something is
//! edited in.

use std::collections::BTreeMap;

use tinker_pdf_content::objects;
use tinker_pdf_content::Matrix;

use super::parameters::{set_here, Parameters};
use super::sequence::Stated;
use super::state::Change;
use super::text::Words;
use super::{Edit, EditError, Inserted, ObjectId, ObjectKind, PageObject, PageObjects};

/// What an edit list asks of each stream it asks something of, by the place of
/// the form that draws it, and of the page's own content by no place at all: a
/// stream stands before what it draws.
pub(super) type Plans<'e> = BTreeMap<Vec<usize>, Plan<'e>>;

/// What an edit list asks of one stream, by the places in it.
#[derive(Default)]
pub(super) struct Plan<'e> {
    pub(super) objects: BTreeMap<usize, Wanted>,
    /// What is drawn in the gap before each object, and in the one past the
    /// last, in the order asked.
    pub(super) gaps: BTreeMap<usize, Vec<Placed<'e>>>,
    /// The marked-content sequences that are to say something else of what is in
    /// them, by their places among its scopes.
    pub(super) stated: BTreeMap<usize, Stated>,
    /// Those that are to be none any more, each with the last object in it.
    pub(super) dissolved: BTreeMap<usize, usize>,
}

impl Plan<'_> {
    fn is_empty(&self) -> bool {
        let says_same = self.stated.is_empty() && self.dissolved.is_empty();
        self.objects.is_empty() && self.gaps.is_empty() && says_same
    }
}

/// What an edit list asks of one object.
#[derive(Clone, Debug, Default)]
pub(super) struct Wanted {
    pub(super) removed: bool,
    /// Which edit of the list moves it, the last that does.
    pub(super) moved: Option<usize>,
    pub(super) change: Change,
    pub(super) words: Words,
}

impl Wanted {
    /// Whether its own operators do not stay as they are, where they are.
    pub(super) fn is_drawn_anew(&self) -> bool {
        self.removed || self.moved.is_some() || !self.change.is_empty() || !self.words.is_empty()
    }
}

/// Something drawn in a gap.
pub(super) enum Placed<'e> {
    /// An object from elsewhere in the stream, by the edit that moves it.
    Moved {
        object: usize,
        by: usize,
    },
    Inserted(&'e Inserted),
}

/// What `edits` ask, less what each object already is. Of two edits that set
/// one thing the later wins, and what is asked inside a form the list goes on to
/// remove is asked of nothing. `is_set` says whether text is set with the faces at hand,
/// or shown in the codes its font has and no other.
pub(super) fn plan<'e>(
    page: &PageObjects,
    edits: &'e [Edit],
    is_set: bool,
) -> Result<Plans<'e>, EditError> {
    let mut plans = Plans::new();
    for (by, edit) in edits.iter().enumerate() {
        let (stream, index) = place_of(page, &plans, edit.object(), edit)?;
        let plan = plans.entry(stream.to_vec()).or_default();
        if let Edit::Insert { content, .. } = edit {
            let placed = Placed::Inserted(content);
            plan.gaps.entry(index).or_default().push(placed);
            continue;
        }
        let asked: &mut Wanted = plan.objects.entry(index).or_default();
        if asked.removed {
            let object = edit.object().clone();
            return Err(EditError::Removed { object });
        }
        asked.words.is_set = is_set;
        let change = &mut asked.change;
        match edit {
            Edit::Remove { .. } => asked.removed = true,
            Edit::Matrix { matrix, .. } => {
                let [a, b, c, d, e, f] = *matrix;
                change.matrix = Some(Matrix { a, b, c, d, e, f });
            }
            Edit::Fill { color, .. } => change.fill = Some(color.clone()),
            Edit::Stroke { color, .. } => change.stroke = Some(color.clone()),
            Edit::Blend { mode, .. } => change.blend = Some(*mode),
            Edit::Dash { dashes, phase, .. } => change.dash = Some((dashes.clone(), *phase)),
            Edit::Layer { layer, .. } => change.layer = Some(*layer),
            Edit::Text { text, .. } => asked.words.text = Some(text.clone()),
            Edit::Font { font, size, .. } => asked.words.font = Some((font.clone(), *size)),
            Edit::Move { object, before } => {
                asked.moved = Some(by);
                let gap = gap(page, before)?;
                if gap.0 != stream {
                    return Err(EditError::AnotherStream {
                        object: object.clone(),
                        before: before.clone(),
                    });
                }
                let placed = Placed::Moved { object: index, by };
                plan.gaps.entry(gap.1).or_default().push(placed);
            }
            Edit::Insert { .. } => {}
        }
    }
    // What a form is drawn in is known before what is drawn in it.
    let streams: Vec<Vec<usize>> = plans.keys().cloned().collect();
    for stream in streams {
        if is_removed(&plans, &stream) {
            plans.remove(&stream);
            continue;
        }
        let above = above(page, &plans, &stream);
        let objects = drawn_by(page, &stream).unwrap_or_default();
        if let Some(plan) = plans.get_mut(&stream) {
            plan.settle(page, &stream, objects, above)?;
        }
    }
    plans.retain(|_, plan| !plan.is_empty());
    Ok(plans)
}

/// The stream `id` names something of, by the place of the form that draws it,
/// and the place there: of an object of it, or for an insertion of a gap.
fn place_of<'i>(
    page: &PageObjects,
    plans: &Plans<'_>,
    id: &'i ObjectId,
    edit: &Edit,
) -> Result<(&'i [usize], usize), EditError> {
    let (stream, index) = match edit {
        Edit::Insert { .. } => gap(page, id)?,
        _ => match (page.object(id), id.path().split_last()) {
            (Some(_), Some((index, stream))) => (stream, *index),
            _ => return Err(EditError::NoSuchObject { object: id.clone() }),
        },
    };
    match is_removed(plans, stream) {
        true => Err(EditError::Removed { object: id.clone() }),
        false => Ok((stream, index)),
    }
}

/// The gap `before` names, by the object after it or by the place past the last
/// of its stream: by its stream and its place there.
fn gap<'i>(page: &PageObjects, before: &'i ObjectId) -> Result<(&'i [usize], usize), EditError> {
    let place = before.path().split_last().filter(|(index, stream)| {
        drawn_by(page, stream).is_some_and(|objects| **index <= objects.len())
    });
    let (index, stream) = place.ok_or_else(|| EditError::NoSuchObject {
        object: before.clone(),
    })?;
    Ok((stream, *index))
}

/// The objects of the stream of the form at `stream`; `None` where there is no
/// form there, or one that was passed over.
pub(super) fn drawn_by<'p>(page: &'p PageObjects, stream: &[usize]) -> Option<&'p [PageObject]> {
    let mut objects = page.objects();
    for place in stream {
        match &objects.get(*place)?.kind {
            ObjectKind::Form {
                children,
                passed_over: false,
                ..
            } => objects = children,
            _ => return None,
        }
    }
    Some(objects)
}

/// Every drawing of a stream on `page` by its place, one before those inside it: the
/// page's own content, and that of each form.
pub(super) fn drawings(page: &PageObjects) -> Vec<(Vec<usize>, &[PageObject])> {
    let mut out = vec![(Vec::new(), page.objects())];
    let mut at = 0;
    while let Some((path, objects)) = out.get(at) {
        let inside = objects.iter().enumerate();
        let inside = inside.filter_map(|(index, object)| match &object.kind {
            ObjectKind::Form { children, .. } => {
                Some(([&path[..], &[index]].concat(), &children[..]))
            }
            _ => None,
        });
        let mut inside: Vec<(Vec<usize>, &[PageObject])> = inside.collect();
        out.append(&mut inside);
        at += 1;
    }
    out
}

/// Whether the list takes the form at `stream`, or one it is drawn in, off the
/// page.
pub(super) fn is_removed(plans: &Plans<'_>, stream: &[usize]) -> bool {
    (0..stream.len()).any(|at| {
        let around = plans.get(&stream[..at]);
        let form = around.and_then(|plan| plan.objects.get(&stream[at]));
        form.is_some_and(|form| form.removed)
    })
}

/// What the list changes of the state the form at `stream` is drawn in, by what
/// it asks of that form and of those around it: what the form takes from there
/// is not what it was read with.
pub(super) fn above(page: &PageObjects, plans: &Plans<'_>, stream: &[usize]) -> Parameters {
    let mut above = Parameters::default();
    let mut read = &page.source.read.page;
    for (at, place) in stream.iter().enumerate() {
        let Some(object) = read.objects.get(*place) else {
            break;
        };
        let around = plans.get(&stream[..at]);
        let asked = around.and_then(|plan| plan.objects.get(place));
        above = above.less(set_here(&object.state));
        above = above | asked.map_or_else(Parameters::default, |form| form.change.sets());
        let objects::ObjectKind::Form(form) = &object.kind else {
            break;
        };
        let Some(content) = &form.content else {
            break;
        };
        // 11.6.6: a group's contents begin with their own.
        if content.group.is_some() {
            above = above.less(Parameters::OF_THE_GROUP);
        }
        read = content;
    }
    above
}

impl Plan<'_> {
    /// Leaves out what `objects`, the stream's, already are, and what goes
    /// nowhere; `above` is what the list changes of the state it is run in.
    fn settle(
        &mut self,
        page: &PageObjects,
        stream: &[usize],
        objects: &[PageObject],
        above: Parameters,
    ) -> Result<(), EditError> {
        let Plan {
            objects: wanted,
            gaps,
            ..
        } = self;
        let named = |index: usize| ObjectId::within(stream, index);
        let read = page.source.drawn_by(stream);
        for (index, wanted) in wanted.iter_mut() {
            let Some(object) = objects.get(*index).filter(|_| !wanted.removed) else {
                continue;
            };
            let refused = || named(*index);
            if !wanted.change.is_writable() || !wanted.words.is_writable() {
                return Err(EditError::BadNumber { object: refused() });
            }
            // What the stream set itself is what it was.
            let own = read.and_then(|read| read.objects.get(*index));
            let own = own.map_or_else(Parameters::default, |own| set_here(&own.state));
            wanted.change.settle(object, above.less(own));
            match &object.kind {
                ObjectKind::Text(run) => wanted.words.settle(run),
                _ if wanted.words.is_empty() => {}
                _ => return Err(EditError::NotText { object: refused() }),
            }
            // A run of no text is none.
            wanted.removed = wanted.words.text.as_deref() == Some("");
        }
        for (gap, placed) in gaps.iter_mut() {
            placed.retain(|placed| match placed {
                Placed::Moved { object, by } => {
                    let wanted = &wanted[object];
                    !wanted.removed && wanted.moved == Some(*by)
                }
                Placed::Inserted(_) => true,
            });
            // Drawn first after what is before it, or last before what is after
            // it, an object is where it was.
            let is = |placed: Option<&Placed<'_>>, index: usize| matches!(placed, Some(Placed::Moved { object, .. }) if *object == index);
            let mut stays = Vec::new();
            let before = gap.checked_sub(1);
            if before.is_some_and(|before| is(placed.first(), before)) {
                stays.push(placed.remove(0));
            }
            if is(placed.last(), *gap) {
                stays.extend(placed.pop());
            }
            for placed in stays {
                if let Placed::Moved { object, .. } = placed {
                    wanted.entry(object).or_default().moved = None;
                }
            }
        }
        gaps.retain(|_, placed| !placed.is_empty());
        wanted.retain(|_, wanted| wanted.is_drawn_anew());
        Ok(())
    }
}
