//! DSA **verification** (FIPS 186-4 §4.7).
//!
//! For the signatures that were made with it: a document signed under DSA is
//! as old as the algorithm, and what a reader owes it is an answer. Nothing in
//! this crate signs with it, and there is no private key to give it.
//!
//! # What is checked, and in which order
//!
//! A DSA key is a number `y` in a group its owner chose: `p`, `q` and `g` come
//! with it, from the certificate. ECDSA has its groups from a standard, and
//! what [`crate::ecdsa`] builds in is here an input. FIPS 186-4 §4.7 asks a
//! verifier for assurance of the parameters and of the key before it uses
//! them, and each check that is left out is a forgery: under a `g` of 1 anybody
//! can write a signature `y` verifies, over any document. So
//! [`DsaPublicKey::new`] checks, once, what can be checked from the numbers:
//!
//! 1. `p` is odd, of 512 to [`MAX_DSA_PRIME_BITS`] bits.
//! 2. `q` is odd, of 160, 224 or 256 bits — the three sizes there have been
//!    (§4.2) — and divides `p - 1`.
//! 3. `g` is above 1 and below `p`, and `g^q` is 1: it generates the subgroup
//!    of order `q` (appendix A.2.2).
//! 4. `y` is above 1 and below `p`, and `y^q` is 1: it is in that subgroup.
//!
//! That `p` and `q` are *prime* is not tested. A composite one makes
//! signatures easier to forge for whoever knows its factors, which is its
//! owner, who can sign as they are; the certificate's issuer vouches for the
//! numbers as it does for the key.
//!
//! Then, for each signature, that `r` and `s` are in `[1, q-1]` comes before
//! any arithmetic (§4.7 step 1).
//!
//! # Not constant-time
//!
//! As [`crate::bignum`] says: everything here is public.

use crate::bignum::{Modulus, Uint};
use crate::rsa::DigestAlgorithm;

/// The widest prime `p` a signature is verified under, in bits.
///
/// A certificate states its key's group, and what a verification takes grows
/// with the square of `p`'s width: four exponentiations by a number of `q`'s
/// 256 bits at most, two that check the key and two that check the signature.
///
/// | | Bits | Limb products |
/// | --- | --- | --- |
/// | FIPS 186-4 §4.2, the largest it lists | 3072 | 9 million |
/// | ISO 32000-1 12.8.3.3, Table 257, "Up to 4096-bits" | 4096 | 17 million |
/// | **This cap** | **4096** | **17 million** |
///
/// A key past it is [`DsaRefusal::PrimeTooWide`], before any arithmetic.
pub const MAX_DSA_PRIME_BITS: usize = 4096;

/// Limbs behind `p`, and what is computed modulo `p`.
const P_LIMBS: usize = MAX_DSA_PRIME_BITS / 64;

/// Limbs behind `q`, and what is computed modulo `q`.
const Q_LIMBS: usize = 4;

/// The narrowest prime `p` a signature is verified under, in bits: the first
/// FIPS 186's own floor, and what a reader of old signatures has to go down
/// to.
const MIN_PRIME_BITS: usize = 512;

/// Why a key or a signature was refused.
///
/// Typed for [`crate::rsa::RsaRefusal`]'s reasons, and as public as those.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DsaRefusal {
    /// `p` has more than [`MAX_DSA_PRIME_BITS`] bits.
    PrimeTooWide,
    /// `p` is even, or has fewer than 512 bits.
    PrimeUnusable,
    /// `q` is even, has a width other than 160, 224 or 256 bits, or does not
    /// divide `p - 1`.
    SubgroupUnusable,
    /// `g` does not generate the subgroup of order `q`.
    GeneratorUnusable,
    /// `y` is not in the subgroup of order `q`, or is its neutral element.
    KeyUnusable,
    /// `r` or `s` is zero, or not below `q`. FIPS 186-4 §4.7 step 1, checked
    /// before any arithmetic.
    ScalarOutOfRange,
    /// The digest was empty, so there is nothing to have signed.
    DigestEmpty,
    /// The arithmetic did not complete — an inversion of zero, which the
    /// checks before it are meant to make unreachable. Reported rather than
    /// asserted, ruling 1 leaving no room for an assertion here.
    ArithmeticFailed,
    /// `v != r`. This is the ordinary "the signature is not valid" answer.
    SignatureMismatch,
}

impl core::fmt::Display for DsaRefusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            DsaRefusal::PrimeTooWide => {
                write!(f, "the key's prime is wider than {MAX_DSA_PRIME_BITS} bits")
            }
            DsaRefusal::PrimeUnusable => write!(
                f,
                "the key's prime is even or has fewer than {MIN_PRIME_BITS} bits"
            ),
            DsaRefusal::SubgroupUnusable => {
                f.write_str("the order of the key's group is not one that a key has")
            }
            DsaRefusal::GeneratorUnusable => {
                f.write_str("the generator does not generate the key's group")
            }
            DsaRefusal::KeyUnusable => f.write_str("the key is not in its group"),
            DsaRefusal::ScalarOutOfRange => {
                f.write_str("a number of the signature is zero or not below the group's order")
            }
            DsaRefusal::DigestEmpty => f.write_str("the digest is empty"),
            DsaRefusal::ArithmeticFailed => f.write_str("the arithmetic did not complete"),
            DsaRefusal::SignatureMismatch => f.write_str("the signature does not verify"),
        }
    }
}

impl std::error::Error for DsaRefusal {}

/// A DSA public key: `y`, and the group `(p, q, g)` it is in.
///
/// Constructing one runs the checks this module's documentation lists, so a
/// value of this type is a key in a group of the order it claims.
#[derive(Clone, Debug)]
pub struct DsaPublicKey {
    p: Modulus<P_LIMBS>,
    q: Modulus<Q_LIMBS>,
    g: Uint<P_LIMBS>,
    y: Uint<P_LIMBS>,
}

impl DsaPublicKey {
    /// Reads a key from its four numbers, big-endian and unsigned, as RFC 3279
    /// §2.3.2's `Dss-Parms` and `DSAPublicKey` store them once the sign octet
    /// of their INTEGERs is gone. Leading zeros are ignored.
    ///
    /// # Errors
    ///
    /// Refuses a group and a key by what is wrong with them, `p` first.
    pub fn new(p: &[u8], q: &[u8], g: &[u8], y: &[u8]) -> Result<Self, DsaRefusal> {
        let p = Uint::<P_LIMBS>::from_be_bytes(p).ok_or(DsaRefusal::PrimeTooWide)?;
        if p.bits() < MIN_PRIME_BITS {
            return Err(DsaRefusal::PrimeUnusable);
        }
        let p = Modulus::new(p).ok_or(DsaRefusal::PrimeUnusable)?;

        let q = Uint::<Q_LIMBS>::from_be_bytes(q).ok_or(DsaRefusal::SubgroupUnusable)?;
        if ![160, 224, 256].contains(&q.bits()) {
            return Err(DsaRefusal::SubgroupUnusable);
        }
        let q = Modulus::new(q).ok_or(DsaRefusal::SubgroupUnusable)?;
        let one = Uint::from_u64(1);
        if residue(&q, p.value()) != one {
            return Err(DsaRefusal::SubgroupUnusable);
        }

        let order = widened(q.value());
        let in_subgroup = |value: &Uint<P_LIMBS>| {
            *value > Uint::from_u64(1)
                && value < p.value()
                && p.pow(value, &order) == Uint::from_u64(1)
        };
        let g = Uint::from_be_bytes(g)
            .filter(in_subgroup)
            .ok_or(DsaRefusal::GeneratorUnusable)?;
        let y = Uint::from_be_bytes(y)
            .filter(in_subgroup)
            .ok_or(DsaRefusal::KeyUnusable)?;
        Ok(Self { p, q, g, y })
    }

    /// How many bits `p` has, which is what a DSA key's length is said to be.
    #[must_use]
    pub fn prime_bits(&self) -> usize {
        self.p.bits()
    }

    /// How many bits `q` has: 160, 224 or 256. What the key is worth hangs on
    /// it as much as on `p`, since either gives the private number away where
    /// it is small enough.
    #[must_use]
    pub fn order_bits(&self) -> usize {
        self.q.bits()
    }

    /// Verifies `(r, s)` over an already-computed digest.
    ///
    /// `r` and `s` are big-endian integers of any length that fits `q`. A
    /// digest longer than `q` is cut to its leftmost bits, and a shorter one is
    /// taken whole (§4.7 step 2).
    ///
    /// # Errors
    ///
    /// [`DsaRefusal::SignatureMismatch`] when the signature is simply not
    /// valid; the other variants name a malformed input.
    pub fn verify(&self, digest: &[u8], r: &[u8], s: &[u8]) -> Result<(), DsaRefusal> {
        let (p, q) = (&self.p, &self.q);
        let scalar = |bytes: &[u8]| {
            Uint::<Q_LIMBS>::from_be_bytes(bytes)
                .filter(|value| !value.is_zero() && value < q.value())
                .ok_or(DsaRefusal::ScalarOutOfRange)
        };
        let (r, s) = (scalar(r)?, scalar(s)?);
        if digest.is_empty() {
            return Err(DsaRefusal::DigestEmpty);
        }

        // Every width `new` admits is a whole number of octets, so the
        // leftmost bits are the first octets.
        let leading = digest.get(..q.byte_len()).unwrap_or(digest);
        let z = Uint::from_be_bytes(leading).ok_or(DsaRefusal::ArithmeticFailed)?;
        let w = q.inverse_prime(&s).ok_or(DsaRefusal::ArithmeticFailed)?;
        let u1 = q.mul_mod(&q.reduce(&z), &w);
        let u2 = q.mul_mod(&r, &w);
        let v = p.mul_mod(
            &p.pow(&self.g, &widened(&u1)),
            &p.pow(&self.y, &widened(&u2)),
        );
        if residue(q, &v) == r {
            Ok(())
        } else {
            Err(DsaRefusal::SignatureMismatch)
        }
    }

    /// Digests `message` and verifies the signature over it.
    ///
    /// # Errors
    ///
    /// As [`DsaPublicKey::verify`].
    pub fn verify_message(
        &self,
        algorithm: DigestAlgorithm,
        message: &[u8],
        r: &[u8],
        s: &[u8],
    ) -> Result<(), DsaRefusal> {
        self.verify(algorithm.digest(message).as_bytes(), r, s)
    }
}

/// `value mod q`, a limb at a time from the top.
///
/// `q` has 160 bits at the least, so a limb and `2^64` are both below it.
fn residue(q: &Modulus<Q_LIMBS>, value: &Uint<P_LIMBS>) -> Uint<Q_LIMBS> {
    let two_to_the_32 = Uint::from_u64(1 << 32);
    let radix = q.mul_mod(&two_to_the_32, &two_to_the_32);
    let mut out = Uint::zero();
    for limb in (0..P_LIMBS).rev() {
        out = q.add(&q.mul_mod(&out, &radix), &Uint::from_u64(value.limb(limb)));
    }
    out
}

/// A number below `q` as an exponent for `p`'s arithmetic.
fn widened(value: &Uint<Q_LIMBS>) -> Uint<P_LIMBS> {
    let mut bytes = [0u8; Q_LIMBS * 8];
    value.to_be_bytes(&mut bytes);
    Uint::from_be_bytes(&bytes).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The residue of a number that is wider than `q` by any amount is what a
    /// reduction a bit at a time makes of it.
    #[test]
    fn a_residue_is_the_remainder() {
        let q = Modulus::<Q_LIMBS>::new(
            Uint::from_be_bytes(&{
                // 2^159 + 1331: any odd number of 160 bits will do here.
                let mut bytes = [0u8; 20];
                bytes[0] = 0x80;
                bytes[18] = 0x05;
                bytes[19] = 0x33;
                bytes
            })
            .expect("fits"),
        )
        .expect("odd");
        let wide = Modulus::<P_LIMBS>::new(widened(q.value())).expect("odd");
        for length in [1usize, 19, 20, 21, 64, 128, 511, 512] {
            let bytes: Vec<u8> = (0..length).map(|i| (i * 37 + length) as u8 | 1).collect();
            let value = Uint::<P_LIMBS>::from_be_bytes(&bytes).expect("fits");
            assert_eq!(
                widened(&residue(&q, &value)),
                wide.reduce(&value),
                "{length} octets"
            );
        }
        assert!(residue(&q, wide.value()).is_zero());
    }
}
