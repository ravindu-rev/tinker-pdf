//! Where a comment goes: what of the text of its page it is on, or by, and where the new
//! version has that.
//!
//! The annotations of a group are one comment and go to one page. Each text markup among
//! them goes with the text it is over itself, and everything else with the nearest text
//! that the comment is on.

use tinker_pdf_content::Quad;

use crate::annotations::{Annotation, AnnotationKind, AnnotationPayload};
use crate::compare::follow::{upright, By, Followed, Motion, Passage, Sides, Spent, Words};

/// How far past a page's side what is on the page still is, in points.
const PAST: f64 = 0.05;

/// How an annotation comes to stand where it goes.
#[derive(Clone, Debug)]
pub(super) enum Goes {
    /// As text of its page went.
    With(Motion),
    /// Over this text: the quadrilaterals of a text markup.
    Over(Vec<[f64; 8]>),
    /// To this rectangle.
    Round(Sides),
}

/// What becomes of a comment.
pub(super) enum Fate {
    To(Anchored),
    /// The text it is on is gone.
    Gone,
    /// Its page has no text, and nothing says which of the new version's it is.
    NoText,
}

/// Where a comment goes.
pub(super) struct Anchored {
    pub(super) page: u32,
    /// How each of its annotations goes, the comment itself first; `None` for one that has
    /// no text on that page any more.
    pub(super) goes: Vec<Option<Goes>>,
    /// How what belongs to it goes: the replies to it, the notes of its states, its window.
    pub(super) along: Motion,
    /// Whether the new version has all of the text it is on.
    pub(super) whole: bool,
}

/// What becomes of the comment that is the annotations `group` of page `page`: itself, and
/// then the subordinates of its group.
pub(super) fn fate(followed: &Followed, page: u32, group: &[&Annotation]) -> Result<Fate, Spent> {
    // The text each markup is over, and that of all of them.
    let mut marked = Vec::with_capacity(group.len());
    let mut text = Words::new();
    for one in group {
        let words = match quads_of(one) {
            quads if quads.is_empty() => Words::new(),
            quads => followed.under(page, &quads)?,
        };
        for (word, [from, to]) in &words {
            let part = text.entry(*word).or_insert([*from, *to]);
            *part = [part[0].min(*from), part[1].max(*to)];
        }
        marked.push(words);
    }
    if text.is_empty() {
        return on_or_by(followed, page, group);
    }

    // The page is the comment's own text's, where there is any of that.
    let own = marked.first().filter(|words| !words.is_empty());
    let own = own.map(|words| followed.passage(words, None)).transpose()?;
    let lead = match own.flatten() {
        Some(own) => Some(own),
        None => followed.passage(&text, None)?,
    };
    let Some(lead) = lead else {
        return Ok(Fate::Gone);
    };
    let there = Some(lead.page);
    let beside = |one: &Annotation| {
        let motion = followed.with(page, place_of(one), &text, there)?;
        Ok(motion.unwrap_or(Motion::onto(lead.page, (0.0, 0.0))))
    };
    let mut whole = true;
    let mut goes = Vec::with_capacity(group.len());
    for (one, words) in group.iter().zip(&marked) {
        if words.is_empty() {
            goes.push(Some(Goes::With(beside(one)?)));
            continue;
        }
        let passage = followed.passage(words, there)?;
        whole &= passage.as_ref().is_some_and(|passage| passage.whole);
        // The comment itself is over the others' text where there is none of its own.
        let others = goes.is_empty().then(|| Goes::Over(corners(&lead.quads)));
        goes.push(passage.map(Goes::over).or(others));
    }
    let along = group.first().map(|comment| beside(comment)).transpose()?;
    Ok(Fate::To(Anchored {
        page: lead.page,
        goes,
        along: along.unwrap_or(Motion::onto(lead.page, (0.0, 0.0))),
        whole,
    }))
}

/// [`fate`] of a comment that marks no text: it is on that which the first of its
/// annotations is on that is on any, and else by what is beside the comment itself.
fn on_or_by(followed: &Followed, page: u32, group: &[&Annotation]) -> Result<Fate, Spent> {
    let Some(comment) = group.first() else {
        return Ok(Fate::Gone);
    };
    let mut on = None;
    for one in group {
        let words = followed.inside(page, place_of(one))?;
        if !words.is_empty() {
            on = Some((*one, words));
            break;
        }
    }
    let Some((lead, text)) = on else {
        let (motion, whole) = match followed.by(page, place_of(comment))? {
            By::With(motion) => (motion, true),
            By::Instead(motion) => (motion, false),
            By::Gone => return Ok(Fate::Gone),
            By::NoText => return Ok(Fate::NoText),
        };
        return Ok(Fate::To(Anchored {
            page: motion.page,
            goes: vec![Some(Goes::With(motion)); group.len()],
            along: motion,
            whole,
        }));
    };

    let mut round = None;
    if is_drawn_round(lead) {
        let Some(is) = followed.around(page, &text)? else {
            return Ok(Fate::Gone);
        };
        round = Some(is);
    }
    let there = round.as_ref().map(|is| is.page);
    let Some(motion) = followed.with(page, place_of(lead), &text, there)? else {
        return Ok(Fate::Gone);
    };
    let there = Some(motion.page);
    let whole = followed.has_all(&text) && round.as_ref().is_none_or(|is| is.whole);
    let drawn = round.map(|is| match is.together {
        Some(motion) => Goes::With(motion),
        None => is.round(lead.rect).map_or(Goes::With(motion), Goes::Round),
    });
    let mut drawn = Some(drawn.unwrap_or(Goes::With(motion)));
    let mut goes = Vec::with_capacity(group.len());
    let mut along = None;
    for one in group {
        let with = followed.with(page, place_of(one), &text, there)?;
        let with = with.unwrap_or(motion);
        along.get_or_insert(with);
        let own = drawn.take_if(|_| std::ptr::eq(*one, lead));
        goes.push(Some(own.unwrap_or(Goes::With(with))));
    }
    Ok(Fate::To(Anchored {
        page: motion.page,
        goes,
        along: along.unwrap_or(motion),
        whole,
    }))
}

impl Goes {
    fn over(passage: Passage) -> Goes {
        match passage.together {
            Some(motion) => Goes::With(motion),
            None => Goes::Over(corners(&passage.quads)),
        }
    }

    /// Has `annotation`, which stood on a page with the sides `pages[0]`, stand where it
    /// goes, on one with the sides `pages[1]`. Answers whether that is elsewhere.
    pub(super) fn apply(&self, annotation: &mut Annotation, pages: [Sides; 2]) -> bool {
        match self {
            Goes::With(motion) => return moved(annotation, motion, pages),
            Goes::Over(quads) => {
                if let Some(own) = annotation.quads_mut() {
                    own.clone_from(quads);
                }
                // Worked out from them as it is written.
                annotation.rect = (0.0, 0.0, 0.0, 0.0);
            }
            Goes::Round(rect) => annotation.rect = *rect,
        }
        true
    }
}

/// Moves `annotation` by `motion`, and turns it where its text is turned. What only stands
/// near its text stays on the page where it was on its own.
fn moved(annotation: &mut Annotation, motion: &Motion, [was, now]: [Sides; 2]) -> bool {
    let stood = annotation.rect;
    let middle = ((stood.0 + stood.2) / 2.0, (stood.1 + stood.3) / 2.0);
    let is_icon = matches!(
        annotation.kind,
        AnnotationKind::Text | AnnotationKind::FileAttachment | AnnotationKind::Sound
    );
    // An icon is upright whichever way its text runs, and so is a window.
    let is_upright = is_icon || annotation.kind == AnnotationKind::Popup;
    let degrees = 90.0 * f64::from(motion.quarters);
    let is_turned =
        motion.quarters != 0 && !is_upright && annotation.turn_about(degrees, motion.from);
    let (across, up) = if is_turned {
        (motion.to.0 - motion.from.0, motion.to.1 - motion.from.1)
    } else {
        motion.shift(middle)
    };
    annotation.move_by(across, up);

    let is_loose = is_upright
        || match &annotation.payload {
            AnnotationPayload::FreeText { callout, .. } => callout.is_empty(),
            AnnotationPayload::Stamp { .. } => true,
            _ => false,
        };
    let mut back = (0.0, 0.0);
    if is_loose && is_in(stood, was) && !is_in(annotation.rect, now) {
        back = onto(annotation.rect, now);
        annotation.move_by(back.0, back.1);
    }
    is_turned || (across + back.0, up + back.1) != (0.0, 0.0)
}

/// Whether `rect` is within `sides`.
fn is_in(rect: Sides, sides: Sides) -> bool {
    rect.0 >= sides.0 - PAST
        && rect.1 >= sides.1 - PAST
        && rect.2 <= sides.2 + PAST
        && rect.3 <= sides.3 + PAST
}

/// How far `rect` is to be moved to be within `sides`; one that is larger comes to be at
/// their upper left corner.
fn onto(rect: Sides, sides: Sides) -> (f64, f64) {
    let across = (sides.2 - rect.2).min(0.0).max(sides.0 - rect.0);
    let up = (sides.1 - rect.1).max(0.0).min(sides.3 - rect.3);
    (across, up)
}

/// The quadrilaterals of a text markup, which is over its rectangle where it has none, and
/// those of a redaction. Empty for any other annotation.
fn quads_of(annotation: &Annotation) -> Vec<Quad> {
    let quads = match &annotation.payload {
        AnnotationPayload::TextMarkup { quads } if quads.is_empty() => {
            return vec![upright(annotation.rect)];
        }
        AnnotationPayload::TextMarkup { quads } | AnnotationPayload::Redact { quads, .. } => quads,
        _ => return Vec::new(),
    };
    let quad = |[ax, ay, bx, by, cx, cy, dx, dy]: &[f64; 8]| Quad {
        ul: (*ax, *ay),
        ur: (*bx, *by),
        ll: (*cx, *cy),
        lr: (*dx, *dy),
    };
    quads.iter().map(quad).collect()
}

/// `quads` as `/QuadPoints` has them: the two upper corners of each before the lower ones.
fn corners(quads: &[Quad]) -> Vec<[f64; 8]> {
    let corners = |quad: &Quad| {
        let (ul, ur, ll, lr) = (quad.ul, quad.ur, quad.ll, quad.lr);
        [ul.0, ul.1, ur.0, ur.1, ll.0, ll.1, lr.0, lr.1]
    };
    quads.iter().map(corners).collect()
}

/// Whether an annotation is a shape that its rectangle places, which is as large as what
/// it is drawn round.
fn is_drawn_round(annotation: &Annotation) -> bool {
    let is_shape = match &annotation.payload {
        AnnotationPayload::Shape { .. } => true,
        AnnotationPayload::Redact { quads, .. } => quads.is_empty(),
        _ => false,
    };
    is_shape && annotation.turned.is_none()
}

/// Where on its page an annotation is: where it points, for a text box with a callout and
/// a line with an ending at one of its ends, and else its rectangle.
fn place_of(annotation: &Annotation) -> Sides {
    let point = match &annotation.payload {
        AnnotationPayload::FreeText { callout, .. } => callout.first().copied(),
        AnnotationPayload::Line {
            line: Some((from, to)),
            endings,
            ..
        } => match (endings.0 == "None", endings.1 == "None") {
            (false, true) => Some(*from),
            (true, false) => Some(*to),
            _ => None,
        },
        _ => None,
    };
    point.map_or(annotation.rect, |(x, y)| (x, y, x, y))
}
