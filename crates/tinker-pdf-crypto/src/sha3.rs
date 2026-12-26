//! The SHA-3 family of FIPS 202: SHA3-256, SHA3-384, SHA3-512 and SHAKE256.
//!
//! These are the digests ISO/TS 32001 adds to PDF's signatures beside the
//! SHA-2 family of [`crate::sha2`]: a different construction rather than a
//! longer digest, so that a weakness found in one says nothing of the other.
//! SHA3-224 and SHAKE128 are the same permutation under two more rates, and no
//! signature this engine reads names either, so neither is here.
//!
//! # One permutation, and a sponge round it
//!
//! Keccak-f\[1600\] (3.4) stirs a state of twenty-five 64-bit lanes. A message
//! goes in by being XORed, a block of `rate` octets at a time, into the front
//! of the state, which is stirred after each; the digest comes out of the same
//! place (section 4). What is left of the state, `capacity`, is never written
//! or read directly, and twice the digest's length of it is what makes finding
//! a collision as hard as the digest is long. So the four functions differ in
//! two numbers: how long a block is, and the bits set after the message's end
//! (6.1, 6.2), which keep a SHA-3 digest from ever being a SHAKE output.
//!
//! **The two lists of numbers cannot have a digit wrong.** The round constants
//! are step ι's shift register's (3.2.5) and the rotations step ρ's triangular
//! numbers (3.2.2), and a `const` item runs both procedures when the crate
//! compiles and fails the build where a number is another. NIST's SHA3VS files
//! hold what comes of them (`tests/sha3.rs`).
//!
//! No branch and no index depends on what is hashed: how long it is decides
//! everything.

/// Lanes in the state, five by five (3.1.1).
const LANES: usize = 25;

/// Octets in the state.
const STATE: usize = LANES * 8;

/// Rounds of Keccak-f\[1600\]: `12 + 2l` for lanes of `2^l` bits (3.4).
const ROUNDS: usize = 24;

/// Step ι's constants, one a round, held to the shift register that makes them
/// (3.2.5) by the `const` item below.
const ROUND_CONSTANTS: [u64; ROUNDS] = [
    0x0000_0000_0000_0001,
    0x0000_0000_0000_8082,
    0x8000_0000_0000_808a,
    0x8000_0000_8000_8000,
    0x0000_0000_0000_808b,
    0x0000_0000_8000_0001,
    0x8000_0000_8000_8081,
    0x8000_0000_0000_8009,
    0x0000_0000_0000_008a,
    0x0000_0000_0000_0088,
    0x0000_0000_8000_8009,
    0x0000_0000_8000_000a,
    0x0000_0000_8000_808b,
    0x8000_0000_0000_008b,
    0x8000_0000_0000_8089,
    0x8000_0000_0000_8003,
    0x8000_0000_0000_8002,
    0x8000_0000_0000_0080,
    0x0000_0000_0000_800a,
    0x8000_0000_8000_000a,
    0x8000_0000_8000_8081,
    0x8000_0000_0000_8080,
    0x0000_0000_8000_0001,
    0x8000_0000_8000_8008,
];

/// Steps ρ and π as one walk through every lane but the first: where the lane
/// in hand goes, and how far it is rotated on its way. Held to the two steps'
/// definitions (3.2.2, 3.2.3) by the `const` item below.
///
/// ρ (Algorithm 2) starts at lane (1, 0) and visits (y, 2x + 3y) after (x, y),
/// rotating the `t`th by `(t + 1)(t + 2) / 2`; π (Algorithm 3) moves the lane
/// at (x, y) to (y, 2x + 3y), which is the lane ρ visits next. So one lane is
/// held, and the place it is put in gives up the next.
const WALK: [(usize, u32); LANES - 1] = [
    (10, 1),
    (7, 3),
    (11, 6),
    (17, 10),
    (18, 15),
    (3, 21),
    (5, 28),
    (16, 36),
    (8, 45),
    (21, 55),
    (24, 2),
    (4, 14),
    (15, 27),
    (23, 41),
    (19, 56),
    (13, 8),
    (12, 25),
    (2, 43),
    (20, 62),
    (14, 18),
    (22, 39),
    (9, 61),
    (6, 20),
    (1, 44),
];

/// The two lists are what the standard's procedures make, or the crate does
/// not compile.
const _: () = {
    // `RC[2^j - 1]` is `rc(j + 7·i)` for `j` to 6, where `rc(t)` is what a
    // shift register over `x^8 + x^6 + x^5 + x^4 + 1` gives after `t` steps
    // (Algorithms 5 and 6).
    let mut register = 1u32;
    let mut round = 0;
    while round < ROUNDS {
        let mut constant = 0u64;
        let mut j = 0;
        while j < 7 {
            constant |= ((register & 1) as u64) << ((1u32 << j) - 1);
            register <<= 1;
            if register & 0x100 != 0 {
                register ^= 0x171;
            }
            j += 1;
        }
        assert!(ROUND_CONSTANTS[round] == constant, "FIPS 202 3.2.5");
        round += 1;
    }

    let (mut x, mut y) = (1, 0);
    let mut t = 0;
    while t < LANES - 1 {
        (x, y) = (y, (2 * x + 3 * y) % 5);
        let (lane, rotation) = WALK[t];
        assert!(lane == x + 5 * y, "FIPS 202 3.2.3");
        assert!(
            rotation as usize == (t + 1) * (t + 2) / 2 % 64,
            "FIPS 202 3.2.2"
        );
        t += 1;
    }
};

/// Keccak-f\[1600\], lane (x, y) at `x + 5y` (3.1.2).
fn permute(a: &mut [u64; LANES]) {
    for constant in ROUND_CONSTANTS {
        // θ: every lane takes the parity of the column to its left, and of the
        // one to its right a bit on.
        let mut parity = [0u64; 5];
        for row in a.chunks_exact(5) {
            for (column, lane) in parity.iter_mut().zip(row) {
                *column ^= lane;
            }
        }
        let [p0, p1, p2, p3, p4] = parity;
        let taken = [
            p4 ^ p1.rotate_left(1),
            p0 ^ p2.rotate_left(1),
            p1 ^ p3.rotate_left(1),
            p2 ^ p4.rotate_left(1),
            p3 ^ p0.rotate_left(1),
        ];
        for row in a.chunks_exact_mut(5) {
            for (lane, column) in row.iter_mut().zip(taken) {
                *lane ^= column;
            }
        }

        // ρ and π.
        let mut held = a[1];
        for (to, by) in WALK {
            let next = a[to];
            a[to] = held.rotate_left(by);
            held = next;
        }

        // χ: each lane of a row takes the one two on where the next is clear.
        for row in a.chunks_exact_mut(5) {
            if let [b0, b1, b2, b3, b4] = row {
                let (r0, r1) = (*b0, *b1);
                *b0 ^= !*b1 & *b2;
                *b1 ^= !*b2 & *b3;
                *b2 ^= !*b3 & *b4;
                *b3 ^= !*b4 & r0;
                *b4 ^= !r0 & r1;
            }
        }

        // ι.
        a[0] ^= constant;
    }
}

/// The sponge over Keccak-f\[1600\] (section 4), for messages and outputs of
/// whole octets.
#[derive(Clone, Debug)]
struct Sponge {
    lanes: [u64; LANES],
    /// Octets a block has.
    rate: usize,
    /// Octets of the block being filled that are in already: they go straight
    /// into the state, so there is no buffer beside it. Below `rate`.
    filled: usize,
    /// The bits that follow the message, and the first of the padding's, in
    /// the order an octet's bits are taken: least significant first (B.1).
    suffix: u8,
}

impl Sponge {
    fn new(rate: usize, suffix: u8) -> Self {
        Self {
            lanes: [0; LANES],
            rate,
            filled: 0,
            suffix,
        }
    }

    /// XORs `octet` into the state at `at` octets from its front.
    fn mix(&mut self, at: usize, octet: u8) {
        if let Some(lane) = self.lanes.get_mut(at / 8) {
            *lane ^= u64::from(octet) << (8 * (at % 8));
        }
    }

    /// `count` more octets are in the block; a whole one is stirred in.
    fn advance(&mut self, count: usize) {
        self.filled += count;
        if self.filled == self.rate {
            permute(&mut self.lanes);
            self.filled = 0;
        }
    }

    fn absorb(&mut self, data: &[u8]) {
        // Octet by octet to the edge of a lane, then a lane at a time: every
        // rate is whole lanes, so a block never ends inside one.
        let to_edge = self.filled.next_multiple_of(8) - self.filled;
        let (head, data) = data.split_at(to_edge.min(data.len()));
        for &octet in head {
            self.mix(self.filled, octet);
            self.advance(1);
        }
        let mut lanes = data.chunks_exact(8);
        for octets in &mut lanes {
            let mut lane = [0u8; 8];
            lane.copy_from_slice(octets);
            if let Some(slot) = self.lanes.get_mut(self.filled / 8) {
                *slot ^= u64::from_le_bytes(lane);
            }
            self.advance(8);
        }
        for &octet in lanes.remainder() {
            self.mix(self.filled, octet);
            self.advance(1);
        }
    }

    /// Pads what is in (5.1: the suffix's bits, a one, zeros, and a one at the
    /// block's end) and fills `out` from the state, stirred between blocks.
    fn squeeze(mut self, out: &mut [u8]) {
        self.mix(self.filled, self.suffix);
        self.mix(self.rate - 1, 0x80);
        for block in out.chunks_mut(self.rate) {
            permute(&mut self.lanes);
            for (octets, lane) in block.chunks_mut(8).zip(&self.lanes) {
                for (slot, octet) in octets.iter_mut().zip(lane.to_le_bytes()) {
                    *slot = octet;
                }
            }
        }
    }
}

/// A SHA-3 hash function with a digest of `N` octets, while its message comes
/// in: `Sha3<32>` is SHA3-256, `Sha3<48>` SHA3-384 and `Sha3<64>` SHA3-512
/// (6.1). Any other length is no function of the standard's and does not
/// compile.
#[derive(Clone, Debug)]
pub struct Sha3<const N: usize> {
    sponge: Sponge,
}

impl<const N: usize> Default for Sha3<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> Sha3<N> {
    #[must_use]
    pub fn new() -> Self {
        const {
            assert!(
                matches!(N, 32 | 48 | 64),
                "FIPS 202 has no such SHA-3 digest"
            )
        };
        Self {
            // The capacity is twice the digest's length, and the message is
            // followed by the bits 01.
            sponge: Sponge::new(STATE - 2 * N, 0x06),
        }
    }

    /// Hashes `data` onward from what came before.
    pub fn update(&mut self, data: &[u8]) {
        self.sponge.absorb(data);
    }

    /// The digest.
    #[must_use]
    pub fn finish(self) -> [u8; N] {
        let mut out = [0u8; N];
        self.sponge.squeeze(&mut out);
        out
    }
}

/// SHAKE256 (6.2) while its message comes in: an extendable-output function,
/// whose caller says how long the output is.
#[derive(Clone, Debug)]
pub struct Shake256 {
    sponge: Sponge,
}

impl Default for Shake256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Shake256 {
    #[must_use]
    pub fn new() -> Self {
        Self {
            // A capacity of 512 bits, and the message followed by the bits
            // 1111.
            sponge: Sponge::new(STATE - 64, 0x1f),
        }
    }

    /// Takes `data` onward from what came before.
    pub fn update(&mut self, data: &[u8]) {
        self.sponge.absorb(data);
    }

    /// Fills `out`, however long it is. A shorter output is the front of a
    /// longer one.
    pub fn finish(self, out: &mut [u8]) {
        self.sponge.squeeze(out);
    }
}

/// One-shot SHA3-256.
#[must_use]
pub fn sha3_256(data: &[u8]) -> [u8; 32] {
    let mut h = Sha3::new();
    h.update(data);
    h.finish()
}

/// One-shot SHA3-384.
#[must_use]
pub fn sha3_384(data: &[u8]) -> [u8; 48] {
    let mut h = Sha3::new();
    h.update(data);
    h.finish()
}

/// One-shot SHA3-512.
#[must_use]
pub fn sha3_512(data: &[u8]) -> [u8; 64] {
    let mut h = Sha3::new();
    h.update(data);
    h.finish()
}

/// One-shot SHAKE256, filling `out`.
pub fn shake256(data: &[u8], out: &mut [u8]) {
    let mut h = Shake256::new();
    h.update(data);
    h.finish(out);
}
