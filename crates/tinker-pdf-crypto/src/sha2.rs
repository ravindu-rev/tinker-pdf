//! The SHA-2 family of FIPS 180-4: SHA-224, SHA-256, SHA-384, SHA-512,
//! SHA-512/224 and SHA-512/256.
//!
//! Revision 6 needs SHA-256, SHA-384 and SHA-512: Algorithm 2.B selects among
//! them by a modulo of the running hash (7.6.4.3.4), so a partial
//! implementation would decrypt some documents and not others. The other three
//! are the same two computations under their own initial hash values (5.3.2,
//! 5.3.6.1, 5.3.6.2), each digest the left-most bytes of the final hash value
//! (6.3, 6.6, 6.7). Every member is held to NIST CAVP's byte-oriented SHAVS
//! files or FIPS 180-4's examples in the tests below.

const K256: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

const K512: [u64; 80] = [
    0x428a_2f98_d728_ae22,
    0x7137_4491_23ef_65cd,
    0xb5c0_fbcf_ec4d_3b2f,
    0xe9b5_dba5_8189_dbbc,
    0x3956_c25b_f348_b538,
    0x59f1_11f1_b605_d019,
    0x923f_82a4_af19_4f9b,
    0xab1c_5ed5_da6d_8118,
    0xd807_aa98_a303_0242,
    0x1283_5b01_4570_6fbe,
    0x2431_85be_4ee4_b28c,
    0x550c_7dc3_d5ff_b4e2,
    0x72be_5d74_f27b_896f,
    0x80de_b1fe_3b16_96b1,
    0x9bdc_06a7_25c7_1235,
    0xc19b_f174_cf69_2694,
    0xe49b_69c1_9ef1_4ad2,
    0xefbe_4786_384f_25e3,
    0x0fc1_9dc6_8b8c_d5b5,
    0x240c_a1cc_77ac_9c65,
    0x2de9_2c6f_592b_0275,
    0x4a74_84aa_6ea6_e483,
    0x5cb0_a9dc_bd41_fbd4,
    0x76f9_88da_8311_53b5,
    0x983e_5152_ee66_dfab,
    0xa831_c66d_2db4_3210,
    0xb003_27c8_98fb_213f,
    0xbf59_7fc7_beef_0ee4,
    0xc6e0_0bf3_3da8_8fc2,
    0xd5a7_9147_930a_a725,
    0x06ca_6351_e003_826f,
    0x1429_2967_0a0e_6e70,
    0x27b7_0a85_46d2_2ffc,
    0x2e1b_2138_5c26_c926,
    0x4d2c_6dfc_5ac4_2aed,
    0x5338_0d13_9d95_b3df,
    0x650a_7354_8baf_63de,
    0x766a_0abb_3c77_b2a8,
    0x81c2_c92e_47ed_aee6,
    0x9272_2c85_1482_353b,
    0xa2bf_e8a1_4cf1_0364,
    0xa81a_664b_bc42_3001,
    0xc24b_8b70_d0f8_9791,
    0xc76c_51a3_0654_be30,
    0xd192_e819_d6ef_5218,
    0xd699_0624_5565_a910,
    0xf40e_3585_5771_202a,
    0x106a_a070_32bb_d1b8,
    0x19a4_c116_b8d2_d0c8,
    0x1e37_6c08_5141_ab53,
    0x2748_774c_df8e_eb99,
    0x34b0_bcb5_e19b_48a8,
    0x391c_0cb3_c5c9_5a63,
    0x4ed8_aa4a_e341_8acb,
    0x5b9c_ca4f_7763_e373,
    0x682e_6ff3_d6b2_b8a3,
    0x748f_82ee_5def_b2fc,
    0x78a5_636f_4317_2f60,
    0x84c8_7814_a1f0_ab72,
    0x8cc7_0208_1a64_39ec,
    0x90be_fffa_2363_1e28,
    0xa450_6ceb_de82_bde9,
    0xbef9_a3f7_b2c6_7915,
    0xc671_78f2_e372_532b,
    0xca27_3ece_ea26_619c,
    0xd186_b8c7_21c0_c207,
    0xeada_7dd6_cde0_eb1e,
    0xf57d_4f7f_ee6e_d178,
    0x06f0_67aa_7217_6fba,
    0x0a63_7dc5_a2c8_98a6,
    0x113f_9804_bef9_0dae,
    0x1b71_0b35_131c_471b,
    0x28db_77f5_2304_7d84,
    0x32ca_ab7b_40c7_2493,
    0x3c9e_be0a_15c9_bebc,
    0x431d_67c4_9c10_0d4c,
    0x4cc5_d4be_cb3e_42b6,
    0x597f_299c_fc65_7e2a,
    0x5fcb_6fab_3ad6_faec,
    0x6c44_198c_4a47_5817,
];

/// SHA-256 streaming state. SHA-224 is the same computation with different
/// initial values and a truncated digest (FIPS 180-4 section 6.3).
#[derive(Clone, Debug)]
pub struct Sha256 {
    state: [u32; 8],
    buffer: [u8; 64],
    buffered: usize,
    length_bits: u64,
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    #[must_use]
    pub fn new() -> Self {
        Self::with_state([
            0x6a09_e667,
            0xbb67_ae85,
            0x3c6e_f372,
            0xa54f_f53a,
            0x510e_527f,
            0x9b05_688c,
            0x1f83_d9ab,
            0x5be0_cd19,
        ])
    }

    /// SHA-224, from its initial hash value (5.3.2); its digest is the first
    /// 28 bytes [`Sha256::finish`] returns.
    #[must_use]
    pub fn new_224() -> Self {
        Self::with_state([
            0xc105_9ed8,
            0x367c_d507,
            0x3070_dd17,
            0xf70e_5939,
            0xffc0_0b31,
            0x6858_1511,
            0x64f9_8fa7,
            0xbefa_4fa4,
        ])
    }

    fn with_state(state: [u32; 8]) -> Self {
        Self {
            state,
            buffer: [0u8; 64],
            buffered: 0,
            length_bits: 0,
        }
    }

    /// Hashes `data` onward from what came before.
    ///
    /// **A whole block is compressed where it lies**: each 64 bytes of `data`
    /// that begin a block are handed to [`compress`] as a slice of `data`
    /// itself, and only a block that straddles two calls is gathered into
    /// the state's buffer — the bytes that start it in one call and the
    /// bytes that finish it in the next, and a tail shorter than a block.
    pub fn update(&mut self, mut data: &[u8]) {
        self.length_bits = self.length_bits.wrapping_add((data.len() as u64) << 3);

        if self.buffered > 0 {
            let take = (64 - self.buffered).min(data.len());
            if let (Some(dst), Some(src)) = (
                self.buffer.get_mut(self.buffered..self.buffered + take),
                data.get(..take),
            ) {
                dst.copy_from_slice(src);
                count::copied(take);
            }
            self.buffered += take;
            data = data.get(take..).unwrap_or(&[]);
            if self.buffered == 64 {
                compress(&mut self.state, &self.buffer);
                self.buffered = 0;
            } else {
                // `data` is exhausted; see the note in `md5::Md5::update`.
                return;
            }
        }

        let mut chunks = data.chunks_exact(64);
        for chunk in &mut chunks {
            if let Ok(block) = <&[u8; 64]>::try_from(chunk) {
                compress(&mut self.state, block);
            }
        }

        let rest = chunks.remainder();
        if let Some(dst) = self.buffer.get_mut(..rest.len()) {
            dst.copy_from_slice(rest);
            count::copied(rest.len());
        }
        self.buffered = rest.len();
    }

    /// The full 32-byte final hash value; SHA-224 takes the first 28.
    #[must_use]
    pub fn finish(mut self) -> [u8; 32] {
        let bits = self.length_bits;
        self.pad(&[0x80]);
        while self.buffered != 56 {
            self.pad(&[0x00]);
        }
        self.pad(&bits.to_be_bytes());

        let mut out = [0u8; 32];
        for (chunk, word) in out.chunks_exact_mut(4).zip(self.state.iter()) {
            chunk.copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    fn pad(&mut self, data: &[u8]) {
        let saved = self.length_bits;
        self.update(data);
        self.length_bits = saved;
    }
}

/// SHA-256's compression of one block into `state` (FIPS 180-4 6.2.2).
///
/// **The message schedule is a ring of sixteen words.** Round `t` reads
/// `W[t mod 16]`; from round 16 that slot is first replaced by
/// `σ1(W[t−2]) + W[t−7] + σ0(W[t−15]) + W[t−16]` (6.2.2 step 1), each of
/// which the ring still holds — `W[t−16]` in the slot itself and the others
/// at most fifteen rounds old — so no 64-word schedule is built ahead of the
/// rounds. Every index is a constant or the round counter masked to the ring,
/// and the round constants are walked rather than looked up, so neither loop
/// holds a bounds check. The block is read where it lies.
fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0u32; 16];
    for (word, bytes) in w.iter_mut().zip(block.chunks_exact(4)) {
        let mut be = [0u8; 4];
        be.copy_from_slice(bytes);
        *word = u32::from_be_bytes(be);
    }

    let mut v = *state;
    let Some((first, later)) = K256.split_first_chunk::<16>() else {
        return;
    };
    for (k, wt) in first.iter().zip(w) {
        round(&mut v, *k, wt);
    }
    for (t, k) in (16usize..).zip(later) {
        let w15 = w[(t + 1) & 15];
        let w2 = w[(t + 14) & 15];
        let s0 = w15.rotate_right(7) ^ w15.rotate_right(18) ^ (w15 >> 3);
        let s1 = w2.rotate_right(17) ^ w2.rotate_right(19) ^ (w2 >> 10);
        let slot = t & 15;
        let wt = w[slot]
            .wrapping_add(s0)
            .wrapping_add(w[(t + 9) & 15])
            .wrapping_add(s1);
        w[slot] = wt;
        round(&mut v, *k, wt);
    }

    for (slot, value) in state.iter_mut().zip(v) {
        *slot = slot.wrapping_add(value);
    }
}

/// One of SHA-256's 64 rounds (FIPS 180-4 6.2.2 step 3) over the working
/// variables `a` to `h`, with its constant and its schedule word.
#[inline(always)]
fn round(v: &mut [u32; 8], k: u32, wt: u32) {
    let [a, b, c, d, e, f, g, h] = *v;
    let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
    let ch = (e & f) ^ (!e & g);
    let t1 = h
        .wrapping_add(s1)
        .wrapping_add(ch)
        .wrapping_add(k)
        .wrapping_add(wt);
    let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
    let maj = (a & b) ^ (a & c) ^ (b & c);
    let t2 = s0.wrapping_add(maj);
    *v = [t1.wrapping_add(t2), a, b, c, d.wrapping_add(t1), e, f, g];
}

/// Bytes SHA-256 copies into its block buffer, counted for
/// `a_whole_block_is_compressed_where_it_lies`: compiled only under
/// `cfg(test)` and kept per thread, so tests running side by side cannot add
/// into each other's.
#[cfg(test)]
mod count {
    use std::cell::Cell;

    std::thread_local! {
        static COPIED: Cell<usize> = const { Cell::new(0) };
    }

    /// `bytes` copied into the buffer.
    pub(super) fn copied(bytes: usize) {
        COPIED.with(|count| count.set(count.get() + bytes));
    }

    /// The bytes counted on this thread since the last call, which starts the
    /// count again from zero.
    pub(super) fn take() -> usize {
        COPIED.with(|count| count.replace(0))
    }
}

/// The counter outside tests: nothing.
#[cfg(not(test))]
mod count {
    pub(super) fn copied(_bytes: usize) {}
}

/// SHA-512 streaming state. SHA-384, SHA-512/224 and SHA-512/256 are the same
/// computation with different initial values and a truncated digest (FIPS
/// 180-4 sections 6.5 to 6.7).
#[derive(Clone, Debug)]
pub struct Sha512 {
    state: [u64; 8],
    buffer: [u8; 128],
    buffered: usize,
    length_bits: u128,
}

impl Default for Sha512 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha512 {
    #[must_use]
    pub fn new() -> Self {
        Self::with_state([
            0x6a09_e667_f3bc_c908,
            0xbb67_ae85_84ca_a73b,
            0x3c6e_f372_fe94_f82b,
            0xa54f_f53a_5f1d_36f1,
            0x510e_527f_ade6_82d1,
            0x9b05_688c_2b3e_6c1f,
            0x1f83_d9ab_fb41_bd6b,
            0x5be0_cd19_137e_2179,
        ])
    }

    #[must_use]
    pub fn new_384() -> Self {
        Self::with_state([
            0xcbbb_9d5d_c105_9ed8,
            0x629a_292a_367c_d507,
            0x9159_015a_3070_dd17,
            0x152f_ecd8_f70e_5939,
            0x6733_2667_ffc0_0b31,
            0x8eb4_4a87_6858_1511,
            0xdb0c_2e0d_64f9_8fa7,
            0x47b5_481d_befa_4fa4,
        ])
    }

    /// SHA-512/224, from the initial hash value 5.3.6's IV generation
    /// function gives for t = 224 (5.3.6.1); its digest is the first 28 bytes
    /// [`Sha512::finish`] returns.
    #[must_use]
    pub fn new_512_224() -> Self {
        Self::with_state([
            0x8c3d_37c8_1954_4da2,
            0x73e1_9966_89dc_d4d6,
            0x1dfa_b7ae_32ff_9c82,
            0x679d_d514_582f_9fcf,
            0x0f6d_2b69_7bd4_4da8,
            0x77e3_6f73_04c4_8942,
            0x3f9d_85a8_6a1d_36c8,
            0x1112_e6ad_91d6_92a1,
        ])
    }

    /// SHA-512/256, from the initial hash value for t = 256 (5.3.6.2); its
    /// digest is the first 32 bytes [`Sha512::finish`] returns.
    #[must_use]
    pub fn new_512_256() -> Self {
        Self::with_state([
            0x2231_2194_fc2b_f72c,
            0x9f55_5fa3_c84c_64c2,
            0x2393_b86b_6f53_b151,
            0x9638_7719_5940_eabd,
            0x9628_3ee2_a88e_ffe3,
            0xbe5e_1e25_5386_3992,
            0x2b01_99fc_2c85_b8aa,
            0x0eb7_2ddc_81c5_2ca2,
        ])
    }

    fn with_state(state: [u64; 8]) -> Self {
        Self {
            state,
            buffer: [0u8; 128],
            buffered: 0,
            length_bits: 0,
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.length_bits = self.length_bits.wrapping_add((data.len() as u128) << 3);

        if self.buffered > 0 {
            let take = (128 - self.buffered).min(data.len());
            if let (Some(dst), Some(src)) = (
                self.buffer.get_mut(self.buffered..self.buffered + take),
                data.get(..take),
            ) {
                dst.copy_from_slice(src);
            }
            self.buffered += take;
            data = data.get(take..).unwrap_or(&[]);
            if self.buffered == 128 {
                let block = self.buffer;
                self.compress(&block);
                self.buffered = 0;
            } else {
                // `data` is exhausted; see the note in `md5::Md5::update`.
                return;
            }
        }

        let mut chunks = data.chunks_exact(128);
        for chunk in &mut chunks {
            let mut block = [0u8; 128];
            block.copy_from_slice(chunk);
            self.compress(&block);
        }

        let rest = chunks.remainder();
        if let Some(dst) = self.buffer.get_mut(..rest.len()) {
            dst.copy_from_slice(rest);
        }
        self.buffered = rest.len();
    }

    /// The full 64-byte final hash value; SHA-384 takes the first 48 bytes,
    /// SHA-512/256 the first 32 and SHA-512/224 the first 28.
    #[must_use]
    pub fn finish(mut self) -> [u8; 64] {
        let bits = self.length_bits;
        self.pad(&[0x80]);
        while self.buffered != 112 {
            self.pad(&[0x00]);
        }
        self.pad(&bits.to_be_bytes());

        let mut out = [0u8; 64];
        for (chunk, word) in out.chunks_exact_mut(8).zip(self.state.iter()) {
            chunk.copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    fn pad(&mut self, data: &[u8]) {
        let saved = self.length_bits;
        self.update(data);
        self.length_bits = saved;
    }

    fn compress(&mut self, block: &[u8; 128]) {
        let mut w = [0u64; 80];
        for (word, chunk) in w.iter_mut().zip(block.chunks_exact(8)) {
            let mut b = [0u8; 8];
            b.copy_from_slice(chunk);
            *word = u64::from_be_bytes(b);
        }
        for i in 16..80usize {
            let (a, b, c, d) = match (w.get(i - 15), w.get(i - 2), w.get(i - 16), w.get(i - 7)) {
                (Some(a), Some(b), Some(c), Some(d)) => (*a, *b, *c, *d),
                _ => continue,
            };
            let s0 = a.rotate_right(1) ^ a.rotate_right(8) ^ (a >> 7);
            let s1 = b.rotate_right(19) ^ b.rotate_right(61) ^ (b >> 6);
            if let Some(slot) = w.get_mut(i) {
                *slot = c.wrapping_add(s0).wrapping_add(d).wrapping_add(s1);
            }
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;

        for i in 0..80usize {
            let (k, wi) = match (K512.get(i), w.get(i)) {
                (Some(k), Some(wi)) => (*k, *wi),
                _ => continue,
            };
            let s1 = e.rotate_right(14) ^ e.rotate_right(18) ^ e.rotate_right(41);
            let ch = (e & f) ^ (!e & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(k)
                .wrapping_add(wi);
            let s0 = a.rotate_right(28) ^ a.rotate_right(34) ^ a.rotate_right(39);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }

        for (slot, value) in self.state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *slot = slot.wrapping_add(value);
        }
    }
}

/// The left-most `N` bytes of a final hash value: how FIPS 180-4 truncates a
/// digest (6.3, 6.5 to 6.7), the hash value's words being big-endian.
fn leftmost<const N: usize>(full: &[u8]) -> [u8; N] {
    let mut out = [0u8; N];
    if let Some(src) = full.get(..N) {
        out.copy_from_slice(src);
    }
    out
}

/// One-shot SHA-224.
#[must_use]
pub fn sha224(data: &[u8]) -> [u8; 28] {
    let mut h = Sha256::new_224();
    h.update(data);
    leftmost(&h.finish())
}

/// One-shot SHA-256.
#[must_use]
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(data);
    h.finish()
}

/// One-shot SHA-384.
#[must_use]
pub fn sha384(data: &[u8]) -> [u8; 48] {
    let mut h = Sha512::new_384();
    h.update(data);
    leftmost(&h.finish())
}

/// One-shot SHA-512.
#[must_use]
pub fn sha512(data: &[u8]) -> [u8; 64] {
    let mut h = Sha512::new();
    h.update(data);
    h.finish()
}

/// One-shot SHA-512/224.
#[must_use]
pub fn sha512_224(data: &[u8]) -> [u8; 28] {
    let mut h = Sha512::new_512_224();
    h.update(data);
    leftmost(&h.finish())
}

/// One-shot SHA-512/256.
#[must_use]
pub fn sha512_256(data: &[u8]) -> [u8; 32] {
    let mut h = Sha512::new_512_256();
    h.update(data);
    leftmost(&h.finish())
}

/// HMAC with SHA-256 (FIPS 198-1, RFC 2104): a digest of `parts`, one after the other,
/// that is made and checked only with `key`.
#[must_use]
pub fn hmac_sha256(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut block = [0u8; BLOCK];
    // A key longer than a block is its digest.
    let digest;
    let key = if key.len() > BLOCK {
        digest = sha256(key);
        &digest[..]
    } else {
        key
    };
    for (at, byte) in block.iter_mut().zip(key) {
        *at = *byte;
    }
    let mut inner = Sha256::new();
    inner.update(&block.map(|byte| byte ^ 0x36));
    for part in parts {
        inner.update(part);
    }
    let mut outer = Sha256::new();
    outer.update(&block.map(|byte| byte ^ 0x5c));
    outer.update(&inner.finish());
    outer.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// RFC 4231's test cases 1 to 4, 6 and 7, which have keys shorter than the digest,
    /// shorter than a block and longer than one; the text may come in any parts.
    #[test]
    fn hmac_sha256_known_answers() {
        let long: &[u8] = b"This is a test using a larger than block-size key and a larger than \
            block-size data. The key needs to be hashed before being used by the HMAC algorithm.";
        let counted: Vec<u8> = (1..=25).collect();
        let cases: [(&[u8], &[u8], &str); 6] = [
            (
                &[0x0b; 20],
                b"Hi There",
                "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7",
            ),
            (
                b"Jefe",
                b"what do ya want for nothing?",
                "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843",
            ),
            (
                &[0xaa; 20],
                &[0xdd; 50],
                "773ea91e36800e46854db8ebd09181a72959098b3ef8c122d9635514ced565fe",
            ),
            (
                &counted,
                &[0xcd; 50],
                "82558a389a443c0ea4cc819899f2083a85f0faa3e578f8077a2e3ff46729665b",
            ),
            (
                &[0xaa; 131],
                b"Test Using Larger Than Block-Size Key - Hash Key First",
                "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54",
            ),
            (
                &[0xaa; 131],
                long,
                "9b09ffa71b942fcb27635fbcd5b0e944bfdc63644f0713938a7f51535c3a35e2",
            ),
        ];
        for (key, text, digest) in cases {
            assert_eq!(hex(&hmac_sha256(key, &[text])), digest);
            let (one, two) = text.split_at(5);
            assert_eq!(hex(&hmac_sha256(key, &[one, &[], two])), digest);
        }
    }

    /// FIPS 180-4 published examples.
    #[test]
    fn sha256_known_answers() {
        assert_eq!(
            hex(&sha256(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hex(&sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex(&sha256(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn sha384_known_answers() {
        assert_eq!(
            hex(&sha384(b"")),
            "38b060a751ac96384cd9327eb1b1e36a21fdb71114be07434c0cc7bf63f6e1da274edebfe76f65fbd51ad2f14898b95b"
        );
        assert_eq!(
            hex(&sha384(b"abc")),
            "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7"
        );
    }

    #[test]
    fn sha512_known_answers() {
        assert_eq!(
            hex(&sha512(b"")),
            "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e"
        );
        assert_eq!(
            hex(&sha512(b"abc")),
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
        );
    }

    fn unhex(text: &str) -> Vec<u8> {
        text.trim()
            .as_bytes()
            .chunks_exact(2)
            .map(|pair| {
                let digits = std::str::from_utf8(pair).expect("ASCII hex");
                u8::from_str_radix(digits, 16).expect("a hex byte")
            })
            .collect()
    }

    /// A SHAVS message file's vectors: each `Len`, `Msg` and `MD`, the
    /// message cut to `Len` bits, because a byte-oriented file prints the
    /// empty message as `Msg = 00`.
    fn messages(source: &str) -> Vec<(Vec<u8>, String)> {
        let mut out = Vec::new();
        let mut bits = None;
        let mut message = Vec::new();
        for line in source.lines() {
            let Some((name, value)) = line.split_once(" = ") else {
                continue;
            };
            match name.trim() {
                "Len" => bits = Some(value.trim().parse::<usize>().expect("a bit length")),
                "Msg" => message = unhex(value),
                "MD" => {
                    let bits = bits.take().expect("every MD follows its Len");
                    assert_eq!(bits % 8, 0, "a byte-oriented file");
                    message.truncate(bits / 8);
                    assert_eq!(message.len(), bits / 8, "Msg spells Len bits out");
                    out.push((core::mem::take(&mut message), value.trim().to_string()));
                }
                _ => {}
            }
        }
        out
    }

    /// Hashes every vector of a short- or long-message file and returns how
    /// many there were, so that a parser matching nothing cannot pass.
    fn run_messages(source: &str, hash: fn(&[u8]) -> Vec<u8>) -> usize {
        let vectors = messages(source);
        for (index, (message, digest)) in vectors.iter().enumerate() {
            assert_eq!(
                hex(&hash(message)),
                *digest,
                "vector {index}, {} bytes",
                message.len()
            );
        }
        vectors.len()
    }

    /// SHAVS 6.4's Monte Carlo test. From the file's seed, each of a hundred
    /// checkpoints is the last of a thousand digests, every message the three
    /// digests before it, and seeds the next; returns how many it checked.
    fn run_monte_carlo(source: &str, hash: fn(&[u8]) -> Vec<u8>) -> usize {
        let mut seed = Vec::new();
        let mut checked = 0usize;
        for line in source.lines() {
            let Some((name, value)) = line.split_once(" = ") else {
                continue;
            };
            match name.trim() {
                "Seed" => seed = unhex(value),
                "COUNT" => assert_eq!(value.trim(), checked.to_string(), "checkpoints in order"),
                "MD" => {
                    let [mut a, mut b, mut c] = [seed.clone(), seed.clone(), seed.clone()];
                    for _ in 3..1003 {
                        let next = hash(&[a.as_slice(), &b, &c].concat());
                        a = b;
                        b = c;
                        c = next;
                    }
                    assert_eq!(hex(&c), value.trim(), "checkpoint {checked}");
                    seed = c;
                    checked += 1;
                }
                _ => {}
            }
        }
        checked
    }

    /// NIST CAVP's byte-oriented SHA-224 files: every message length from 0
    /// to 64 bytes, 64 long messages of many blocks each, and the Monte Carlo
    /// chain of a hundred thousand digests.
    #[test]
    fn cavp_sha224() {
        let hash = |data: &[u8]| sha224(data).to_vec();
        let short = include_str!("../tests/data/cavp/sha224_short_msg.rsp");
        let long = include_str!("../tests/data/cavp/sha224_long_msg.rsp");
        let monte = include_str!("../tests/data/cavp/sha224_monte.rsp");
        assert_eq!(run_messages(short, hash), 65, "short messages");
        assert_eq!(run_messages(long, hash), 64, "long messages");
        assert_eq!(run_monte_carlo(monte, hash), 100, "Monte Carlo checkpoints");
    }

    /// The `MD` lines a SHAVS file holds, counted from its lines alone, so
    /// that a parser that matched nothing cannot agree with it.
    fn digests_held(source: &str) -> usize {
        source
            .lines()
            .filter(|line| line.trim_start().starts_with("MD = "))
            .count()
    }

    /// **NIST CAVP's byte-oriented SHA-256 files pass** (P-13.2): every
    /// message length from 0 to 64 bytes, 64 long messages of many blocks,
    /// and the Monte Carlo chain of a hundred thousand digests, each run
    /// counted against the digests its file holds and the published
    /// inventory. Each message also goes through [`Sha256::update`] in pieces
    /// of every size around a block — one byte, a block less one, a block, a
    /// block and one, two blocks and seven, its whole — so that the buffered
    /// path meets a published answer and not only the one-shot one.
    #[test]
    fn shavs_sha256_vectors_pass() {
        let hash = |data: &[u8]| sha256(data).to_vec();
        let short = include_str!("../tests/data/cavp/sha256_short_msg.rsp");
        let long = include_str!("../tests/data/cavp/sha256_long_msg.rsp");
        let monte = include_str!("../tests/data/cavp/sha256_monte.rsp");
        assert_eq!(run_messages(short, hash), 65, "short messages");
        assert_eq!(digests_held(short), 65, "the short file's digests");
        assert_eq!(run_messages(long, hash), 64, "long messages");
        assert_eq!(digests_held(long), 64, "the long file's digests");
        assert_eq!(run_monte_carlo(monte, hash), 100, "Monte Carlo checkpoints");
        assert_eq!(
            digests_held(monte),
            100,
            "the Monte Carlo file's checkpoints"
        );

        let mut pieces = 0usize;
        for (message, digest) in messages(short).into_iter().chain(messages(long)) {
            for size in [1usize, 63, 64, 65, 135, message.len().max(1)] {
                let mut state = Sha256::new();
                for piece in message.chunks(size) {
                    state.update(piece);
                }
                assert_eq!(
                    hex(&state.finish()),
                    digest,
                    "{} bytes in pieces of {size}",
                    message.len()
                );
                pieces += 1;
            }
        }
        assert_eq!(
            pieces,
            (65 + 64) * 6,
            "every message in every size of piece"
        );
    }

    /// The same three files for SHA-512/224: messages of 0 to 128 bytes, 128
    /// long ones, and the chain.
    #[test]
    fn cavp_sha512_224() {
        let hash = |data: &[u8]| sha512_224(data).to_vec();
        let short = include_str!("../tests/data/cavp/sha512_224_short_msg.rsp");
        let long = include_str!("../tests/data/cavp/sha512_224_long_msg.rsp");
        let monte = include_str!("../tests/data/cavp/sha512_224_monte.rsp");
        assert_eq!(run_messages(short, hash), 129, "short messages");
        assert_eq!(run_messages(long, hash), 128, "long messages");
        assert_eq!(run_monte_carlo(monte, hash), 100, "Monte Carlo checkpoints");
    }

    /// And for SHA-512/256, the member ISO/TS 32001 adds to PDF's hashes.
    #[test]
    fn cavp_sha512_256() {
        let hash = |data: &[u8]| sha512_256(data).to_vec();
        let short = include_str!("../tests/data/cavp/sha512_256_short_msg.rsp");
        let long = include_str!("../tests/data/cavp/sha512_256_long_msg.rsp");
        let monte = include_str!("../tests/data/cavp/sha512_256_monte.rsp");
        assert_eq!(run_messages(short, hash), 129, "short messages");
        assert_eq!(run_messages(long, hash), 128, "long messages");
        assert_eq!(run_monte_carlo(monte, hash), 100, "Monte Carlo checkpoints");
    }

    /// 5.3.6's SHA-512/t IV generation function, run for t = 224 and 256:
    /// SHA-512 over the ASCII name, from SHA-512's initial hash value with
    /// every word XORed with `a5a5a5a5a5a5a5a5`. It gives the words 5.3.6.1
    /// and 5.3.6.2 print, which are where `new_512_224` and `new_512_256`
    /// start.
    #[test]
    fn the_sha512_t_initial_values_are_the_iv_generation_function_s() {
        for (name, start) in [
            ("SHA-512/224", Sha512::new_512_224()),
            ("SHA-512/256", Sha512::new_512_256()),
        ] {
            let mut iv = Sha512::new().state;
            for word in &mut iv {
                *word ^= 0xa5a5_a5a5_a5a5_a5a5;
            }
            let mut generator = Sha512::with_state(iv);
            generator.update(name.as_bytes());
            let generated = generator.finish();
            let words: Vec<u8> = start.state.iter().flat_map(|w| w.to_be_bytes()).collect();
            assert_eq!(generated.to_vec(), words, "{name}");
        }
    }

    #[test]
    fn streaming_matches_one_shot() {
        let data: Vec<u8> = (0u8..=255).cycle().take(1000).collect();

        let mut a = Sha256::new();
        for chunk in data.chunks(13) {
            a.update(chunk);
        }
        assert_eq!(a.finish(), sha256(&data));

        let mut b = Sha512::new();
        for chunk in data.chunks(37) {
            b.update(chunk);
        }
        assert_eq!(b.finish(), sha512(&data));

        let mut c = Sha256::new_224();
        for chunk in data.chunks(29) {
            c.update(chunk);
        }
        assert_eq!(c.finish().get(..28), Some(&sha224(&data)[..]));

        let mut d = Sha512::new_512_256();
        for chunk in data.chunks(53) {
            d.update(chunk);
        }
        assert_eq!(d.finish().get(..32), Some(&sha512_256(&data)[..]));
    }

    /// **A whole block is compressed where it lies** (P-13.3).
    ///
    /// Bytes copied into the block buffer are counted. Whole blocks handed
    /// over in one call, or in calls each of whole blocks, copy none; a block
    /// that straddles two calls is gathered, exactly its bytes, and every
    /// block after it in the second call is read where it lies again; a tail
    /// shorter than a block is held, its bytes and no more. The digest is the
    /// same every way the bytes arrive, and the one-shot hash's.
    #[test]
    fn a_whole_block_is_compressed_where_it_lies() {
        let data: Vec<u8> = (0..64 * 40u32).map(|i| (i * 7 + 3) as u8).collect();
        let want = sha256(&data);

        count::take();
        let mut whole = Sha256::new();
        whole.update(&data);
        assert_eq!(count::take(), 0, "forty whole blocks in one call");
        assert_eq!(whole.finish(), want);

        count::take();
        let mut pieces = Sha256::new();
        for piece in data.chunks(64 * 3) {
            pieces.update(piece);
        }
        assert_eq!(count::take(), 0, "calls of whole blocks each");
        assert_eq!(pieces.finish(), want);

        count::take();
        let mut straddled = Sha256::new();
        let (head, rest) = data.split_at(10);
        straddled.update(head);
        straddled.update(rest);
        assert_eq!(
            count::take(),
            64,
            "the straddling block gathered, ten bytes and fifty-four"
        );
        assert_eq!(straddled.finish(), want);

        count::take();
        let mut tailed = Sha256::new();
        let (most, tail) = data.split_at(64 * 39 + 23);
        tailed.update(most);
        assert_eq!(count::take(), 23, "a tail of twenty-three bytes held");
        tailed.update(tail);
        assert_eq!(count::take(), 41, "and finished by the next call's first");
        assert_eq!(tailed.finish(), want);
    }

    #[test]
    fn block_boundary_lengths_are_exact() {
        for len in [55usize, 56, 63, 64, 65, 111, 112, 127, 128, 129] {
            let data = vec![0x61u8; len];
            let mut a = Sha256::new();
            a.update(&data);
            assert_eq!(a.finish(), sha256(&data), "sha256 length {len}");

            let mut b = Sha512::new();
            b.update(&data);
            assert_eq!(b.finish(), sha512(&data), "sha512 length {len}");
        }
    }
}
