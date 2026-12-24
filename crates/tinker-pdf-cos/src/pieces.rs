//! A list that grows without moving what is in it.

/// How many elements a piece has room for.
const PIECE: usize = 1 << 12;

/// A list in pieces of one size, one more of which it takes where a vector would move all
/// that it has to a larger place, and leave a hole as large as it was before: for what is
/// kept of every object and every page of a document that is written as it is built, which
/// is little of each and may be of millions.
pub(crate) struct Pieces<T>(Vec<Vec<T>>);

impl<T> Default for Pieces<T> {
    fn default() -> Pieces<T> {
        Pieces(Vec::new())
    }
}

impl<T: Copy> Pieces<T> {
    /// How many elements there are.
    pub(crate) fn len(&self) -> usize {
        let Some((last, full)) = self.0.split_last() else {
            return 0;
        };
        full.len() * PIECE + last.len()
    }

    /// Adds `element` after the last.
    pub(crate) fn push(&mut self, element: T) {
        match self.0.last_mut() {
            Some(last) if last.len() < PIECE => last.push(element),
            _ => {
                let mut piece = Vec::with_capacity(PIECE);
                piece.push(element);
                self.0.push(piece);
            }
        }
    }

    /// The element at `index`.
    pub(crate) fn get(&self, index: usize) -> Option<T> {
        self.0.get(index / PIECE)?.get(index % PIECE).copied()
    }

    /// The elements from the one at `index` on.
    pub(crate) fn from(&self, index: usize) -> impl Iterator<Item = T> + '_ {
        let pieces = self.0.get(index / PIECE..).unwrap_or_default();
        let (first, others) = pieces
            .split_first()
            .map_or((&[][..], pieces), |(first, others)| {
                (first.get(index % PIECE..).unwrap_or_default(), others)
            });
        first.iter().chain(others.iter().flatten()).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The elements are the ones added, in their order, over any number of pieces, and none
    /// of them is anywhere but where it was put.
    #[test]
    fn what_is_added_stays_where_it_is() {
        let mut pieces = Pieces::default();
        assert_eq!((pieces.len(), pieces.get(0)), (0, None));
        assert_eq!(pieces.from(0).count(), 0);
        let count = 3 * PIECE + 5;
        let mut first = None;
        for at in 0..count {
            assert_eq!(pieces.len(), at);
            pieces.push(at);
            let place: *const usize = &pieces.0[0][0];
            assert_eq!(*first.get_or_insert(place), place);
        }
        for index in [0, 1, PIECE - 1, PIECE, 2 * PIECE + 7, count - 1] {
            assert_eq!(pieces.get(index), Some(index));
            assert!(pieces.from(index).eq(index..count), "{index}");
        }
        for past in [count, 4 * PIECE, usize::MAX] {
            assert_eq!(pieces.get(past), None);
            assert_eq!(pieces.from(past).count(), 0, "{past}");
        }
    }
}
