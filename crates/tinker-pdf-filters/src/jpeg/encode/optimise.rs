//! T.81 K.2, "a procedure for generating the lists which specify a Huffman
//! code table": BITS and HUFFVAL from how often a scan codes each symbol.
//!
//! The figures are followed as they stand, over their own three vectors.
//! Figure K.1 joins the two rarest branches of the code tree until one is
//! left, and every symbol of a joined branch takes a bit; between branches of
//! one frequency it takes the one of the largest value. Figure K.2 counts the
//! codes of each size, K.3 brings every size to sixteen bits or under, and K.4
//! sorts the values by the sizes K.1 gave them. A 257th entry of frequency one
//! reserves a code point, so that no code word is all ones, and leaves with
//! the last step of K.3.
//!
//! One bound of the figures is lifted. K.3 starts at 32 bits, since the
//! procedure "assumes that the probabilities are large enough that code
//! lengths greater than 32 bits never occur", and a frame of the size B.2.2
//! allows can be drawn so that they do. This starts at the longest size there
//! is, which is the same procedure wherever that is 32 or less.

use super::HuffSpec;

/// The entries of K.2's vectors: every value a table may hold, and the
/// reserved code point.
const ENTRIES: usize = 257;

/// The longest code BITS can say (B.2.4.2).
const LONGEST: usize = 16;

/// A table K.2 built: what B.2.4.2 puts after `Tc` and `Th`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Built {
    bits: [u8; LONGEST],
    values: Vec<u8>,
}

impl Built {
    /// The table as the encoder writes and codes with any other.
    pub(super) fn spec(&self) -> HuffSpec<'_> {
        HuffSpec {
            bits: self.bits,
            values: &self.values,
        }
    }
}

/// The table K.2 builds for `counts`, the times each symbol is coded.
///
/// A symbol never coded has no code, and a scan that codes nothing has a table
/// of no codes.
pub(super) fn table(counts: &[u64; 256]) -> Built {
    // Figure K.1. `others` chains the symbols of a branch, and the branch goes
    // by the entry its frequency is kept in; `live` lists the entries that
    // still have one.
    let mut frequency = [0u64; ENTRIES];
    frequency[..256].copy_from_slice(counts);
    frequency[256] = 1;
    let mut live: Vec<usize> = (0..ENTRIES).filter(|&at| frequency[at] != 0).collect();
    let mut size = [0usize; ENTRIES];
    let mut others = [None::<usize>; ENTRIES];
    while let Some((v1, v2)) = rarest(&frequency, &live) {
        frequency[v1] = frequency[v1].saturating_add(frequency[v2]);
        live.retain(|&at| at != v2);
        let mut last = v1;
        size[last] += 1;
        while let Some(v) = others[last] {
            last = v;
            size[last] += 1;
        }
        others[last] = Some(v2);
        let mut last = v2;
        size[last] += 1;
        while let Some(v) = others[last] {
            last = v;
            size[last] += 1;
        }
    }

    // Figure K.2.
    let mut bits = [0usize; ENTRIES];
    for &size in size.iter().filter(|&&size| size != 0) {
        bits[size] += 1;
    }

    // Figure K.3. The longest codes come in pairs: one of a pair takes the
    // prefix the two share, and the other goes under a code shorter still,
    // which the two then share.
    let mut longest = size.iter().copied().max().unwrap_or(0);
    while longest > LONGEST {
        while bits[longest] > 0 {
            // A shorter code there always is: 257 codes of at least 15 bits
            // would not fill the tree K.1 built.
            let Some(shorter) = (1..longest - 1).rev().find(|&at| bits[at] > 0) else {
                break;
            };
            bits[longest] -= 2;
            bits[longest - 1] += 1;
            bits[shorter + 1] += 2;
            bits[shorter] -= 1;
        }
        longest -= 1;
    }
    // The reserved code point is among the longest, and leaves here.
    if let Some(at) = (1..=longest).rev().find(|&at| bits[at] > 0) {
        bits[at] -= 1;
    }

    // Figure K.4, by the sizes as K.1 gave them.
    let mut values: Vec<u8> = (0..=255u8)
        .filter(|&value| size[usize::from(value)] != 0)
        .collect();
    values.sort_by_key(|&value| size[usize::from(value)]);

    let mut counted = [0u8; LONGEST];
    for (slot, &count) in counted.iter_mut().zip(&bits[1..]) {
        // Under 256: 257 codes of one length are more than eight bits hold,
        // and at nine the reserved one is among them.
        *slot = count as u8;
    }
    Built {
        bits: counted,
        values,
    }
}

/// Figure K.1's search over the `live` entries: the one of the least
/// frequency, and of the next least, each the largest entry of those that
/// share it. `None` once one branch is left.
fn rarest(frequency: &[u64; ENTRIES], live: &[usize]) -> Option<(usize, usize)> {
    let least = |but: Option<usize>| {
        live.iter()
            .copied()
            .filter(|&at| Some(at) != but)
            .min_by_key(|&at| (frequency[at], core::cmp::Reverse(at)))
    };
    let first = least(None)?;
    Some((first, least(Some(first))?))
}
