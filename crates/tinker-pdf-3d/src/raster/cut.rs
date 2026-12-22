//! What is left of a face before and behind planes.

use std::cmp::Ordering;
use std::mem::swap;

/// A plane, by the number it gives a place. The side where that is nought or
/// more is kept.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Plane {
    pub(super) normal: [f64; 3],
    pub(super) offset: f64,
}

impl Plane {
    /// The number of a place: how far on the side that is kept it is, in lengths
    /// of the normal.
    pub(super) fn of(&self, at: &[f64; 3]) -> f64 {
        let [x, y, z] = self.normal;
        x * at[0] + y * at[1] + z * at[2] + self.offset
    }
}

/// A corner of what is left of a face.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Corner {
    /// Where it is, before the camera.
    pub(super) at: [f64; 3],
    /// How much of each corner of the whole face there is in it.
    pub(super) share: [f64; 3],
}

/// Cuts away what of a face lies beyond a plane. `room` is used on the way.
pub(super) fn cut(face: &mut Vec<Corner>, plane: &Plane, room: &mut Vec<Corner>) {
    room.clear();
    let Some(last) = face.last() else { return };
    let mut before = (*last, plane.of(&last.at));
    for corner in face.iter() {
        let after = (*corner, plane.of(&corner.at));
        if (before.1 >= 0.0) != (after.1 >= 0.0) {
            room.push(crossing(before, after));
        }
        if after.1 >= 0.0 {
            room.push(after.0);
        }
        before = after;
    }
    swap(face, room);
}

/// Where an edge meets a plane it has an end on either side of, each end with
/// the plane's number.
///
/// It is worked out from the ends in one order, whichever face asks and
/// whichever way round it goes, so that faces with an edge in common have the
/// new corner in common too.
fn crossing(one: (Corner, f64), other: (Corner, f64)) -> Corner {
    let ((low, at_low), (high, at_high)) = if one.0.at <= other.0.at {
        (one, other)
    } else {
        (other, one)
    };
    let along = at_low / (at_low - at_high);
    let between = |low: [f64; 3], high: [f64; 3]| {
        let [x, y, z] = low;
        let part = |low: f64, high: f64| low + (high - low) * along;
        [part(x, high[0]), part(y, high[1]), part(z, high[2])]
    };
    Corner {
        at: between(low.at, high.at),
        share: between(low.share, high.share),
    }
}

/// Where a plane meets a point, a line or a face, by its corners: from one place
/// to another, which are one where it meets it in one.
///
/// The plane is `slack` out of its place to the side that is not kept, and what
/// is no farther from that place lies in it. A face that lies in it meets it
/// nowhere, since those round it do where it ends, and so does one that comes no
/// nearer than to touch it with a corner.
pub(super) fn met(corners: &[[f64; 3]], plane: &Plane, slack: f64) -> Option<[[f64; 3]; 2]> {
    let side = |at: &[f64; 3]| {
        let side = plane.of(at) - slack;
        if side.abs() <= slack {
            0.0
        } else {
            side
        }
    };
    let next = corners.iter().cycle().skip(1);
    let mut places = corners.iter().zip(next).flat_map(|(one, other)| {
        let (here, there) = (side(one), side(other));
        let bare = |at: &[f64; 3]| Corner {
            at: *at,
            share: [0.0; 3],
        };
        let within = (here == 0.0).then_some(*one);
        let between = here * there < 0.0;
        let between = between.then(|| crossing((bare(one), here), (bare(other), there)).at);
        [within, between].into_iter().flatten()
    });
    match (places.next(), places.next(), places.next()) {
        (Some(from), Some(to), None) => Some([from, to]),
        (Some(at), None, None) if corners.len() < 3 => Some([at; 2]),
        _ => None,
    }
}

/// Has what is left of a face begin at the corner that comes first by where it
/// is, wherever the face began. Two faces that lie on one another are then
/// divided into the same triangles.
pub(super) fn settle(face: &mut [Corner]) {
    let corners = face.iter().enumerate();
    let first = corners.min_by(|(_, one), (_, other)| {
        let mut axes = one.at.iter().zip(&other.at).map(|(a, b)| a.total_cmp(b));
        axes.find(|order| order.is_ne()).unwrap_or(Ordering::Equal)
    });
    if let Some((first, _)) = first {
        face.rotate_left(first);
    }
}
