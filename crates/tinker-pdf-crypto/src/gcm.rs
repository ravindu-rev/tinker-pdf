//! AES in Galois/Counter Mode (NIST SP 800-38D): encryption whose every
//! ciphertext carries a tag, so that a change to it is found.
//!
//! PDF's older ciphers have no such thing. ISO/TS 32003 gives an encrypted
//! document this one, AES with a 256-bit key, for each of its strings and
//! streams.
//!
//! # A nonce is used once
//!
//! Under one key, two messages sealed with one nonce give away the XOR of
//! their plaintexts, and with it the key every tag is made with: whoever has
//! both can then write messages of their own. This crate has no randomness
//! and keeps no count, so that no nonce is used twice is the caller's to see
//! to.
//!
//! # Constant time
//!
//! **This is a claim of constant-time execution, in the source.** The cipher
//! is [`crate::aes`]'s sliced core. GHASH, which makes the tag, multiplies in
//! GF(2¹²⁸) by a number that comes from the key, and the usual way to do that
//! quickly is a table of its multiples, read at places the data choose: through
//! a cache, that gives the number away. Here there is no table. A carry-less
//! product is made of integer products of numbers whose bits stand four apart,
//! with room between them for the carries, which a mask then takes out
//! ([`carryless_low`]); the reduction is shifts and XORs. Nothing branches on
//! the key or on the data, and nothing is indexed by either: what work is done
//! is decided by lengths, which are public. In test builds the core counts
//! what it does, and `ghash_counts_alike_over_every_key_and_message` holds the
//! counts equal over random keys and messages and over the extreme ones.
//!
//! The tag is compared whole and in constant time, and before anything is
//! decrypted: a message whose tag is wrong gives no plaintext at all.

use crate::aes::{Aes, SIDE_BY_SIDE};
use crate::handler::constant_time_eq;

/// Adds one to a count of what GHASH does. Outside the crate's own tests it is
/// nothing at all.
macro_rules! count {
    ($field:ident) => {
        #[cfg(test)]
        counts::add(|counts| counts.$field += 1);
    };
}

/// How many bytes a tag has. SP 800-38D 5.2.1.2 lets a system agree on fewer,
/// and what each byte left out costs is a factor of 256 in what a forgery
/// takes.
pub const TAG_BYTES: usize = 16;

/// The longest message, in bytes: SP 800-38D 5.2.1.1's 2³⁹ − 256 bits, past
/// which the 32-bit counter would come round.
const MAX_MESSAGE_BYTES: u64 = (1 << 36) - 32;

/// Why a message was not sealed or not opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GcmRefusal {
    /// The nonce is empty. Under an empty nonce the first block of the
    /// counter is zero for every key alike, and what it encrypts to is the
    /// number the tags are made with.
    NoNonce,
    /// The message is longer than one nonce can seal, 64 GiB less 32 bytes.
    TooLong,
    /// The tag is not the one these bytes have under this key and nonce: some
    /// of them were changed, or the key is another. Nothing was decrypted.
    TagMismatch,
}

impl core::fmt::Display for GcmRefusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::NoNonce => "the nonce is empty",
            Self::TooLong => "the message is longer than a nonce can seal",
            Self::TagMismatch => "the tag does not match the message",
        })
    }
}

impl std::error::Error for GcmRefusal {}

/// An AES key ready for GCM: its round keys, and the number its tags are made
/// with.
///
/// Both are written to zero when it is dropped, and its `Debug` prints
/// neither.
#[derive(Clone)]
pub struct AesGcm {
    aes: Aes,
    hash: HashKey,
}

impl core::fmt::Debug for AesGcm {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("AesGcm([redacted])")
    }
}

impl AesGcm {
    /// Expands a 16- or 32-byte key, as [`Aes::new`] does. `None` for any
    /// other length.
    #[must_use]
    pub fn new(key: &[u8]) -> Option<Self> {
        let aes = Aes::new(key)?;
        // 7.1 step 1: the hash subkey is the encryption of the zero block.
        let mut subkey = aes.encrypt_abreast(&[[0; 16]; SIDE_BY_SIDE], 1)[0];
        let hash = HashKey::new(&subkey);
        subkey = [0; 16];
        let _ = core::hint::black_box(&mut subkey);
        Some(Self { aes, hash })
    }

    /// Seals `plain`: the ciphertext, as long as it is, and the tag over it
    /// and over `data`, which stays in clear and is held by the tag all the
    /// same (Algorithm 4).
    ///
    /// A nonce of 12 bytes is used as it is, and one of another length is
    /// hashed to one.
    ///
    /// # Errors
    ///
    /// [`GcmRefusal::NoNonce`] and [`GcmRefusal::TooLong`].
    pub fn seal(
        &self,
        nonce: &[u8],
        data: &[u8],
        plain: &[u8],
    ) -> Result<(Vec<u8>, [u8; TAG_BYTES]), GcmRefusal> {
        let first = self.first_counter(nonce, plain.len())?;
        let sealed = self.counter_mode(&first, plain);
        let tag = self.tag(&first, data, &sealed);
        Ok((sealed, tag))
    }

    /// Opens what [`AesGcm::seal`] sealed, under the same nonce and data
    /// (Algorithm 5).
    ///
    /// # Errors
    ///
    /// [`GcmRefusal::TagMismatch`] where any of it was changed, before
    /// anything is decrypted; otherwise as [`AesGcm::seal`].
    pub fn open(
        &self,
        nonce: &[u8],
        data: &[u8],
        sealed: &[u8],
        tag: &[u8; TAG_BYTES],
    ) -> Result<Vec<u8>, GcmRefusal> {
        let first = self.first_counter(nonce, sealed.len())?;
        if !constant_time_eq(&self.tag(&first, data, sealed), tag) {
            return Err(GcmRefusal::TagMismatch);
        }
        Ok(self.counter_mode(&first, sealed))
    }

    /// 7.1 step 2's J₀, the counter block the tag is masked under and after
    /// which the message's counters come.
    fn first_counter(&self, nonce: &[u8], message: usize) -> Result<[u8; 16], GcmRefusal> {
        if nonce.is_empty() {
            return Err(GcmRefusal::NoNonce);
        }
        if message as u64 > MAX_MESSAGE_BYTES {
            return Err(GcmRefusal::TooLong);
        }
        if let Ok(nonce) = <[u8; 12]>::try_from(nonce) {
            let mut block = [0; 16];
            block[..12].copy_from_slice(&nonce);
            block[15] = 1;
            return Ok(block);
        }
        let mut hash = Ghash::new(&self.hash);
        hash.padded(nonce);
        Ok(hash.finish(0, nonce.len()))
    }

    /// GCTR (6.5) from the counter after `first`: the same for both
    /// directions, eight blocks a pass. A counter is `first` with its last 32
    /// bits counted up, round past 2³² to zero.
    fn counter_mode(&self, first: &[u8; 16], text: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(text.len());
        let mut counter = u32::from_be_bytes([first[12], first[13], first[14], first[15]]);
        for pass in text.chunks(16 * SIDE_BY_SIDE) {
            let filled = pass.len().div_ceil(16);
            let mut blocks = [*first; SIDE_BY_SIDE];
            for block in blocks.iter_mut().take(filled) {
                counter = counter.wrapping_add(1);
                block[12..].copy_from_slice(&counter.to_be_bytes());
            }
            let mask = self.aes.encrypt_abreast(&blocks, filled);
            out.extend(
                pass.iter()
                    .zip(mask.iter().flatten())
                    .map(|(byte, mask)| byte ^ mask),
            );
        }
        out
    }

    /// The tag of a ciphertext and its data (7.1 steps 4 to 6).
    fn tag(&self, first: &[u8; 16], data: &[u8], sealed: &[u8]) -> [u8; TAG_BYTES] {
        let mut hash = Ghash::new(&self.hash);
        hash.padded(data);
        hash.padded(sealed);
        let mut tag = hash.finish(data.len(), sealed.len());
        let mut blocks = [[0; 16]; SIDE_BY_SIDE];
        blocks[0] = *first;
        let mask = self.aes.encrypt_abreast(&blocks, 1)[0];
        for (byte, mask) in tag.iter_mut().zip(mask) {
            *byte ^= mask;
        }
        tag
    }
}

// ---- GHASH -----------------------------------------------------------------
//
// SP 800-38D 6.3 numbers a block's bits from its first byte's highest, and
// makes bit i the coefficient of x^i: so a block read as two big-endian words
// is its polynomial written backwards. The product of two written backwards is
// their product written backwards, one bit short of 256, and everything below
// works on that form.

/// The hash subkey H as two words, `high` the block's first eight bytes, and
/// what each multiplication by it takes besides: the two XORed, which stands
/// for the two cross products (Karatsuba), and each of the three with its bits
/// reversed, for the upper halves of the products.
#[derive(Clone)]
struct HashKey {
    parts: [u64; 3],
    reversed: [u64; 3],
}

impl HashKey {
    fn new(subkey: &[u8; 16]) -> Self {
        let [high, low] = words(subkey);
        let parts = [high, low, high ^ low];
        Self {
            parts,
            reversed: parts.map(u64::reverse_bits),
        }
    }

    /// Writes zeros over the key, as [`Aes`] does over its round keys.
    fn wipe(&mut self) {
        self.parts = [0; 3];
        self.reversed = [0; 3];
        let _ = core::hint::black_box(&mut *self);
        core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
    }
}

impl Drop for HashKey {
    fn drop(&mut self) {
        self.wipe();
    }
}

/// GHASH under way: the blocks hashed so far, wiped when it is dropped, since
/// what it holds after a block that is known gives H.
struct Ghash<'k> {
    key: &'k HashKey,
    state: [u64; 2],
}

impl Drop for Ghash<'_> {
    fn drop(&mut self) {
        self.state = [0; 2];
        let _ = core::hint::black_box(&mut self.state);
        core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
    }
}

impl<'k> Ghash<'k> {
    fn new(key: &'k HashKey) -> Self {
        Self { key, state: [0; 2] }
    }

    /// Hashes `bytes`, the last block filled out with zeros. How many blocks
    /// is their length's to say.
    fn padded(&mut self, bytes: &[u8]) {
        for piece in bytes.chunks(16) {
            let mut block = [0; 16];
            if let Some(front) = block.get_mut(..piece.len()) {
                front.copy_from_slice(piece);
            }
            self.block(words(&block));
        }
    }

    /// The block of the two lengths, in bits, and the hash.
    fn finish(mut self, data: usize, text: usize) -> [u8; 16] {
        self.block([(data as u64) << 3, (text as u64) << 3]);
        let mut out = [0; 16];
        for (bytes, word) in out.chunks_exact_mut(8).zip(self.state) {
            bytes.copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    /// `state = (state ⊕ block) · H`.
    fn block(&mut self, block: [u64; 2]) {
        count!(blocks);
        let [high, low] = [self.state[0] ^ block[0], self.state[1] ^ block[1]];
        let [a, b, ab] = [high, low, high ^ low];
        let product = |i: usize, x: u64| -> [u64; 2] {
            let (h, reversed) = (self.key.parts[i], self.key.reversed[i]);
            // The upper half of a 127-bit product is the lower half of the
            // same product written backwards, less the bit both have.
            [
                carryless_low(x.reverse_bits(), reversed).reverse_bits() >> 1,
                carryless_low(x, h),
            ]
        };
        let (upper, lower, cross) = (product(0, a), product(1, b), product(2, ab));
        let mut wide = [
            upper[0],
            upper[1] ^ cross[0] ^ upper[0] ^ lower[0],
            lower[0] ^ cross[1] ^ upper[1] ^ lower[1],
            lower[1],
        ];

        // One bit up, to stand as 256 bits written backwards: the first two
        // words are the coefficients of x^0 to x^127, the last two of x^128
        // to x^255.
        for i in 0..3 {
            wide[i] = wide[i] << 1 | wide[i + 1] >> 63;
        }
        wide[3] <<= 1;

        // x^128 = x^7 + x^2 + x + 1 (6.3), the last word first, since folding
        // it reaches the one before it.
        for i in [3, 2] {
            let folded = wide[i];
            wide[i - 2] ^= folded ^ folded >> 1 ^ folded >> 2 ^ folded >> 7;
            wide[i - 1] ^= folded << 63 ^ folded << 62 ^ folded << 57;
        }
        self.state = [wide[0], wide[1]];
    }
}

/// The two big-endian words of a block.
fn words(block: &[u8; 16]) -> [u64; 2] {
    let value = u128::from_be_bytes(*block);
    [(value >> 64) as u64, value as u64]
}

/// The lower 64 bits of the product of `x` and `y` as polynomials over GF(2).
///
/// Of each number, the bits at every fourth place are taken alone, in four
/// lots. In the integer product of two lots, place `p` gets a one for each pair
/// of bits whose places add up to `p`, and nothing but at every fourth place.
/// At most sixteen such pairs there are, and fewer than sixteen below the last
/// four places: so a sum stays in the four bits that are its own — of the last
/// one the carry falls out at the top — and its lowest bit says whether the
/// pairs were odd in number, which is the carry-less product's bit. The mask
/// keeps that bit.
fn carryless_low(x: u64, y: u64) -> u64 {
    const EVERY_FOURTH: u64 = 0x1111_1111_1111_1111;
    let mut out = 0;
    for places in 0..4 {
        let mut sums = 0;
        for lot in 0..4 {
            count!(multiplications);
            let x = x & EVERY_FOURTH << lot;
            let y = y & EVERY_FOURTH << ((places + 4 - lot) % 4);
            sums ^= x.wrapping_mul(y);
        }
        out |= sums & EVERY_FOURTH << places;
    }
    out
}

/// What GHASH did, counted per thread under `cfg(test)` only, as
/// [`crate::bignum`]'s counts are: work the source performs, not a formula for
/// it.
#[cfg(test)]
mod counts {
    use std::cell::Cell;

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(super) struct Counts {
        /// Blocks multiplied by H.
        pub(super) blocks: u64,
        /// 64-bit integer products inside those.
        pub(super) multiplications: u64,
    }

    std::thread_local! {
        static COUNTS: Cell<Counts> = const { Cell::new(Counts { blocks: 0, multiplications: 0 }) };
    }

    pub(super) fn add(update: impl FnOnce(&mut Counts)) {
        COUNTS.with(|cell| {
            let mut counts = cell.get();
            update(&mut counts);
            cell.set(counts);
        });
    }

    /// The counts since the last call, which start again at zero.
    pub(super) fn take() -> Counts {
        COUNTS.with(Cell::take)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// xorshift64*, for keys and messages nobody chose.
    struct Draws(u64);

    impl Draws {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
        }

        fn bytes(&mut self, length: usize) -> Vec<u8> {
            (0..length).map(|_| (self.next() >> 56) as u8).collect()
        }

        fn block(&mut self) -> [u8; 16] {
            (u128::from(self.next()) << 64 | u128::from(self.next())).to_be_bytes()
        }
    }

    /// SP 800-38D 6.3's Algorithm 1 as it is written: a bit at a time, on
    /// blocks whose first bit is the highest.
    fn algorithm_1(x: [u8; 16], y: [u8; 16]) -> [u8; 16] {
        const R: u128 = 0xe1 << 120;
        let x = u128::from_be_bytes(x);
        let (mut z, mut v) = (0u128, u128::from_be_bytes(y));
        for i in 0..128 {
            if x >> (127 - i) & 1 == 1 {
                z ^= v;
            }
            v = if v & 1 == 0 { v >> 1 } else { v >> 1 ^ R };
        }
        z.to_be_bytes()
    }

    /// 6.4's GHASH over whole blocks.
    fn algorithm_2(h: [u8; 16], blocks: &[u8]) -> [u8; 16] {
        assert_eq!(blocks.len() % 16, 0);
        blocks.chunks_exact(16).fold([0; 16], |y, block| {
            let mut x = [0; 16];
            for ((x, y), b) in x.iter_mut().zip(y).zip(block) {
                *x = y ^ b;
            }
            algorithm_1(x, h)
        })
    }

    /// The hash as [`Ghash`] makes it, of `blocks` and a block of lengths.
    fn hashed(h: [u8; 16], bytes: &[u8], lengths: (usize, usize)) -> [u8; 16] {
        let key = HashKey::new(&h);
        let mut hash = Ghash::new(&key);
        hash.padded(bytes);
        hash.finish(lengths.0, lengths.1)
    }

    const EXTREMES: [[u8; 16]; 6] = [
        [0; 16],
        [0xff; 16],
        [0xaa; 16],
        [0x11; 16],
        [0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1],
    ];

    /// The carry-less product against the bit-by-bit one: numbers of one bit,
    /// numbers of all, where the sums between the masks are at their largest,
    /// and random ones.
    #[test]
    fn a_carryless_product_is_the_product_bit_by_bit() {
        let plainly = |x: u64, y: u64| {
            (0..64).fold(
                0u64,
                |out, i| if y >> i & 1 == 1 { out ^ x << i } else { out },
            )
        };
        let mut draws = Draws(0x6361_7272_796c_6573);
        let mut numbers = vec![0, u64::MAX, 0x1111_1111_1111_1111, 0x8888_8888_8888_8888];
        numbers.extend((0..64).map(|i| 1u64 << i));
        numbers.extend((0..64).map(|_| draws.next()));
        for &x in &numbers {
            for &y in &numbers {
                assert_eq!(carryless_low(x, y), plainly(x, y), "{x:016x} by {y:016x}");
            }
        }
    }

    /// A block's product is Algorithm 1's, and a message's hash Algorithm 2's.
    #[test]
    fn ghash_is_the_standards_own_algorithm() {
        let mut draws = Draws(0x6768_6173_6821_2121);
        let mut blocks = EXTREMES.to_vec();
        blocks.extend((0..40).map(|_| draws.block()));
        for &h in &blocks {
            for &x in &blocks {
                let expected = algorithm_1(algorithm_1(x, h), h);
                assert_eq!(hashed(h, &x, (0, 0)), expected, "{x:02x?} by {h:02x?}");
            }
        }
        for length in 0..=70 {
            let (h, bytes) = (draws.block(), draws.bytes(length));
            let mut padded = bytes.clone();
            padded.resize(length.next_multiple_of(16), 0);
            padded.extend((5u64 * 8).to_be_bytes());
            padded.extend((length as u64 * 8).to_be_bytes());
            assert_eq!(
                hashed(h, &bytes, (5, length)),
                algorithm_2(h, &padded),
                "{length} bytes"
            );
        }
    }

    /// **GHASH's counts do not depend on the key or on the data** (SE-02.1).
    ///
    /// Every multiplication the source performs is counted, so one that a zero
    /// bit, a zero word or a zero block let it leave out would move the count:
    /// over random keys and messages, over the extreme ones, and over a key
    /// and a message that are the same, each length has one count, 96 products
    /// a block, and a length of another number of blocks another.
    #[test]
    fn ghash_counts_alike_over_every_key_and_message() {
        let mut draws = Draws(0x636f_756e_7473_2121);
        for length in [0usize, 1, 16, 17, 64, 200] {
            let blocks = length.div_ceil(16) as u64 + 1;
            let mut trials: Vec<([u8; 16], Vec<u8>)> = Vec::new();
            for h in EXTREMES {
                for filled in EXTREMES {
                    trials.push((h, filled.iter().copied().cycle().take(length).collect()));
                }
            }
            for _ in 0..100 {
                trials.push((draws.block(), draws.bytes(length)));
            }
            for (h, message) in trials {
                let _ = counts::take();
                let _ = hashed(h, &message, (0, length));
                assert_eq!(
                    counts::take(),
                    counts::Counts {
                        blocks,
                        multiplications: blocks * 96,
                    },
                    "{length} bytes under {h:02x?}"
                );
            }
        }
    }

    /// A pass carries eight counters, and what a message is sealed to does not
    /// show where one ends: every length to two passes and past them, and a
    /// counter that comes round in the middle of a pass, against counter mode
    /// a block at a time.
    #[test]
    fn a_message_is_sealed_as_it_is_a_block_at_a_time() {
        let mut draws = Draws(0x7061_7373_6573_2121);
        for length in (0..=280).chain([1000, 4096]) {
            let key = draws.bytes(if length % 2 == 0 { 32 } else { 16 });
            let gcm = AesGcm::new(&key).expect("a key");
            let aes = Aes::new(&key).expect("a key");
            let alone = |block: [u8; 16]| -> [u8; 16] {
                aes.cbc_encrypt_no_padding(&[0; 16], &block)
                    .try_into()
                    .expect("one block")
            };
            let plain = draws.bytes(length);
            for mut first in [draws.block(), [0xff; 16]] {
                if length % 3 == 0 {
                    first[12..].copy_from_slice(&(u32::MAX - 3).to_be_bytes());
                }
                let mut counter = first;
                let mut expected = Vec::new();
                for block in plain.chunks(16) {
                    let next = u32::from_be_bytes(counter[12..].try_into().expect("four"));
                    counter[12..].copy_from_slice(&next.wrapping_add(1).to_be_bytes());
                    expected.extend(block.iter().zip(alone(counter)).map(|(a, b)| a ^ b));
                }
                assert_eq!(gcm.counter_mode(&first, &plain), expected, "{length} bytes");
            }

            let (nonce, data) = (draws.bytes(12), draws.bytes(length % 40));
            let (sealed, tag) = gcm.seal(&nonce, &data, &plain).expect("sealed");
            assert_eq!(sealed.len(), length);
            assert_eq!(gcm.open(&nonce, &data, &sealed, &tag), Ok(plain));
        }
    }

    /// What a key's `Drop` does to it, which safe code cannot look at once it
    /// is dropped.
    #[test]
    fn a_wiped_hash_key_is_zero() {
        let mut key = HashKey::new(&[0xc3; 16]);
        assert_ne!(key.parts[0], 0);
        assert_ne!(key.reversed[1], 0);
        key.wipe();
        assert_eq!((key.parts, key.reversed), ([0; 3], [0; 3]));
    }

    #[test]
    fn a_key_is_not_printed() {
        let gcm = AesGcm::new(&[7; 32]).expect("a key");
        assert_eq!(format!("{gcm:?}"), "AesGcm([redacted])");
    }
}
