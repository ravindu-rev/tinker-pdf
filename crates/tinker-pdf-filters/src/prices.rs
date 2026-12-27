//! What a symbol costs, for the encoders that weigh one way of writing their
//! input against another.
//!
//! A cost is a logarithm of a count, in a fixed point: the logarithms come from
//! a table worked out by squaring integers, so that what an encoder chooses by
//! them is a function of its input on every target (ruling 4).

use std::sync::LazyLock;

/// One bit, in the fixed point prices are counted in.
pub(crate) const BIT: u64 = 1 << 16;
/// The bits of a count, below its first, that a logarithm reads.
const LOG_BITS: u32 = 10;

/// `log2(1 + i / 2^LOG_BITS)` for each `i`, a binary digit at a time: a
/// number in [1, 2) squared is in [1, 4), and the next digit of its logarithm
/// is whether it reached 2.
static LOG2: LazyLock<[u32; 1 << LOG_BITS]> = LazyLock::new(|| {
    core::array::from_fn(|i| {
        let mut x = ((1u64 << LOG_BITS) + i as u64) << (30 - LOG_BITS);
        let mut digits = 0;
        for _ in 0..BIT.trailing_zeros() {
            x = (x * x) >> 30;
            digits <<= 1;
            if x >= 1 << 31 {
                x >>= 1;
                digits |= 1;
            }
        }
        digits
    })
});

/// Base-two logarithms in [`BIT`]ths.
#[derive(Clone, Copy)]
pub(crate) struct Log(&'static [u32; 1 << LOG_BITS]);

impl Log {
    pub(crate) fn table() -> Log {
        Log(&LOG2)
    }

    /// `log2(count)`, a count of none taken for one.
    pub(crate) fn of(self, count: u32) -> u64 {
        let top = count.max(1).ilog2();
        let mantissa = (u64::from(count) << LOG_BITS) >> top;
        let fraction = self.0[mantissa as usize & ((1 << LOG_BITS) - 1)];
        u64::from(top) * BIT + u64::from(fraction)
    }

    /// What `counts` symbols cost at their entropy.
    pub(crate) fn entropy(self, counts: &[u32]) -> u64 {
        let whole = self.of(counts.iter().sum());
        counts
            .iter()
            .filter(|&&count| count > 0)
            .map(|&count| u64::from(count) * (whole - self.of(count)))
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **Logarithms are exact at the powers of two** and near everywhere else.
    #[test]
    fn logarithms_are_near() {
        let log = Log::table();
        for bit in 0..32 {
            assert_eq!(log.of(1 << bit), u64::from(bit as u32) * BIT);
        }
        for count in (1..60_000u32).chain((60_000..1 << 22).step_by(997)) {
            let exact = f64::from(count).log2() * BIT as f64;
            let error = exact - log.of(count) as f64;
            // A thousandth part of the count is not read past its eleventh bit.
            assert!(
                (-1.0..100.0).contains(&error),
                "log2 of {count} is {error} off"
            );
        }
    }
}
