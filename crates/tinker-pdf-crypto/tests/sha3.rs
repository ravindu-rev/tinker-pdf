//! SHA-3 and SHAKE256 (SG-04.1) held to NIST's SHA3VS files, and signatures
//! over them to Wycheproof's.
//!
//! The files are under `tests/data/cavp/`, byte-oriented, each saying in its
//! header what it is of and what was left out of it. Every run is counted
//! against the digests its file holds, so that a reader that matched nothing
//! cannot pass.

mod vectors;

use tinker_pdf_crypto::sha3::{sha3_256, sha3_384, sha3_512, shake256, Sha3, Shake256};
use tinker_pdf_crypto::{DigestAlgorithm, PssParameters, RsaPublicKey};
use vectors::{assignments, hex, unhex, Selection, Tally};

/// One record of a message or output file: the message, cut to the bits its
/// `Len` states, since a byte-oriented file prints the empty one as `00`, and
/// what it hashes to.
struct Record {
    message: Vec<u8>,
    output: Vec<u8>,
}

fn records(text: &str) -> Vec<Record> {
    let mut out = Vec::new();
    let mut length = None;
    let mut output_bits = None;
    let mut message = Vec::new();
    for (name, value) in assignments(text) {
        match name {
            "Len" => length = Some(value.parse::<usize>().expect("a length in bits") / 8),
            "Outputlen" => output_bits = Some(value.parse::<usize>().expect("a length in bits")),
            "Msg" => message = unhex(value),
            "MD" | "Output" => {
                if let Some(length) = length.take() {
                    message.truncate(length);
                    assert_eq!(message.len(), length, "Msg spells out Len");
                }
                let output = unhex(value);
                if let Some(bits) = output_bits.take() {
                    assert_eq!(output.len() * 8, bits, "Output spells out Outputlen");
                }
                out.push(Record {
                    message: std::mem::take(&mut message),
                    output,
                });
            }
            _ => {}
        }
    }
    out
}

/// How many digests a file holds, by its lines alone.
fn held(text: &str) -> usize {
    text.lines()
        .filter(|line| line.starts_with("MD = ") || line.starts_with("Output = "))
        .count()
}

/// Every record of `text` hashed whole and in pieces of sizes round a lane, a
/// block of `rate` octets and the message itself.
fn run_records(
    text: &str,
    rate: usize,
    hash: impl Fn(&[&[u8]], &mut [u8]),
    expected: usize,
) -> usize {
    let records = records(text);
    assert_eq!(held(text), expected, "the digests the file holds");
    assert_eq!(records.len(), expected, "the records read from it");
    for record in &records {
        let what = format!("{} octets", record.message.len());
        let mut out = vec![0u8; record.output.len()];
        hash(&[&record.message], &mut out);
        assert_eq!(hex(&out), hex(&record.output), "{what}");
        for size in [1, 7, 8, 9, rate - 1, rate, rate + 1] {
            let pieces: Vec<&[u8]> = record.message.chunks(size).collect();
            out.fill(0);
            hash(&pieces, &mut out);
            assert_eq!(hex(&out), hex(&record.output), "{what} by {size}");
        }
    }
    records.len()
}

/// SHA3VS 6.2.3: a hundred checkpoints, each the last of a thousand digests in
/// a row, the first of the seed and every other of the one before it.
fn run_monte_carlo(text: &str, hash: impl Fn(&[u8]) -> Vec<u8>) -> usize {
    let mut digest = Vec::new();
    let mut checked = 0usize;
    for (name, value) in assignments(text) {
        match name {
            "Seed" => digest = unhex(value),
            "COUNT" => assert_eq!(value, checked.to_string(), "checkpoints in order"),
            "MD" => {
                for _ in 0..1000 {
                    digest = hash(&digest);
                }
                assert_eq!(hex(&digest), value, "checkpoint {checked}");
                checked += 1;
            }
            _ => {}
        }
    }
    checked
}

fn fixed<const N: usize>(pieces: &[&[u8]], out: &mut [u8]) {
    let mut state = Sha3::<N>::new();
    for piece in pieces {
        state.update(piece);
    }
    out.copy_from_slice(&state.finish());
}

/// SG-04.1's exit for SHA3-256: a message of every length to a block's 136
/// octets, eight of several blocks, and the chain of a hundred thousand
/// digests.
#[test]
fn sha3vs_sha3_256_vectors_pass() {
    let short = include_str!("data/cavp/sha3_256_short_msg.rsp");
    let long = include_str!("data/cavp/sha3_256_long_msg.rsp");
    let monte = include_str!("data/cavp/sha3_256_monte.rsp");
    let ran = run_records(short, 136, fixed::<32>, 137) + run_records(long, 136, fixed::<32>, 8);
    let chained = run_monte_carlo(monte, |message| sha3_256(message).to_vec());
    println!("RAN SHA3-256: {ran} messages, {chained} checkpoints");
    assert_eq!(chained, 100);
}

/// And for SHA3-384, whose block is 104 octets.
#[test]
fn sha3vs_sha3_384_vectors_pass() {
    let short = include_str!("data/cavp/sha3_384_short_msg.rsp");
    let long = include_str!("data/cavp/sha3_384_long_msg.rsp");
    let monte = include_str!("data/cavp/sha3_384_monte.rsp");
    let ran = run_records(short, 104, fixed::<48>, 105) + run_records(long, 104, fixed::<48>, 8);
    let chained = run_monte_carlo(monte, |message| sha3_384(message).to_vec());
    println!("RAN SHA3-384: {ran} messages, {chained} checkpoints");
    assert_eq!(chained, 100);
}

/// And for SHA3-512, whose block is 72 octets, barely longer than its digest.
#[test]
fn sha3vs_sha3_512_vectors_pass() {
    let short = include_str!("data/cavp/sha3_512_short_msg.rsp");
    let long = include_str!("data/cavp/sha3_512_long_msg.rsp");
    let monte = include_str!("data/cavp/sha3_512_monte.rsp");
    let ran = run_records(short, 72, fixed::<64>, 73) + run_records(long, 72, fixed::<64>, 8);
    let chained = run_monte_carlo(monte, |message| sha3_512(message).to_vec());
    println!("RAN SHA3-512: {ran} messages, {chained} checkpoints");
    assert_eq!(chained, 100);
}

/// And for SHAKE256: messages of every length to two blocks, and outputs of
/// every fifth length to 250 octets, which are cut short in every place of a
/// lane and run on past a block of output.
#[test]
fn sha3vs_shake256_vectors_pass() {
    fn extended(pieces: &[&[u8]], out: &mut [u8]) {
        let mut state = Shake256::new();
        for piece in pieces {
            state.update(piece);
        }
        state.finish(out);
    }
    let short = include_str!("data/cavp/shake256_short_msg.rsp");
    let long = include_str!("data/cavp/shake256_long_msg.rsp");
    let variable = include_str!("data/cavp/shake256_variable_out.rsp");
    let ran = run_records(short, 136, extended, 273) + run_records(long, 136, extended, 8);
    let outputs = run_records(variable, 136, extended, 50);
    let mut lengths: Vec<usize> = records(variable)
        .iter()
        .map(|record| record.output.len())
        .collect();
    lengths.dedup();
    assert_eq!(lengths, (2..250).step_by(5).collect::<Vec<_>>());

    // SHA3VS 6.3.3: each message is the 128 leftmost bits of the output
    // before it, zeros after them where it was shorter, and the last sixteen
    // bits of each output say how long the next is.
    let monte = include_str!("data/cavp/shake256_monte.rsp");
    let (shortest, longest) = (2usize, 250usize);
    let mut output = Vec::new();
    let mut length = longest;
    let mut stated = 0usize;
    let mut checked = 0usize;
    for (name, value) in assignments(monte) {
        match name {
            "Msg" => output = unhex(value),
            "COUNT" => assert_eq!(value, checked.to_string(), "checkpoints in order"),
            "Outputlen" => stated = value.parse::<usize>().expect("a length in bits") / 8,
            "Output" => {
                let mut made = 0;
                for _ in 0..1000 {
                    let mut message = [0u8; 16];
                    for (slot, octet) in message.iter_mut().zip(&output) {
                        *slot = *octet;
                    }
                    made = length;
                    output = vec![0u8; length];
                    shake256(&message, &mut output);
                    let last = &output[output.len() - 2..];
                    let last = usize::from(last[0]) << 8 | usize::from(last[1]);
                    length = shortest + last % (longest - shortest + 1);
                }
                assert_eq!(made, stated, "checkpoint {checked}'s length");
                assert_eq!(hex(&output), value, "checkpoint {checked}");
                checked += 1;
            }
            _ => {}
        }
    }
    println!("RAN SHAKE256: {ran} messages, {outputs} lengths of output, {checked} checkpoints");
    assert_eq!(checked, 100);
}

/// A shorter output is the front of a longer one, whichever block it ends in.
#[test]
fn an_output_is_the_front_of_every_longer_one() {
    let mut longest = [0u8; 400];
    shake256(b"tinker-pdf", &mut longest);
    for length in [0, 1, 135, 136, 137, 271, 272, 273, 399] {
        let mut out = vec![0u8; length];
        shake256(b"tinker-pdf", &mut out);
        assert_eq!(out, longest[..length], "{length} octets");
    }
}

// ---- signatures over them --------------------------------------------------

/// Wycheproof's RSASSA-PKCS1-v1_5 vectors over the three SHA-3 digests: the
/// `DigestInfo` each is wrapped in is its own, and every way the file has of
/// altering one is refused.
#[test]
fn wycheproof_pkcs1_v15_signatures_over_sha3() {
    let mut tally = Tally::default();
    for (bytes, sha, digest, bits) in [
        (
            &include_bytes!("data/wycheproof/rsa_signature_2048_sha3_256.selection.json")[..],
            "SHA3-256",
            DigestAlgorithm::Sha3_256,
            2048,
        ),
        (
            &include_bytes!("data/wycheproof/rsa_signature_3072_sha3_384.selection.json")[..],
            "SHA3-384",
            DigestAlgorithm::Sha3_384,
            3072,
        ),
        (
            &include_bytes!("data/wycheproof/rsa_signature_3072_sha3_512.selection.json")[..],
            "SHA3-512",
            DigestAlgorithm::Sha3_512,
            3072,
        ),
    ] {
        let selection = Selection::read(bytes);
        for group in selection.groups() {
            assert_eq!(group.field("sha").text(), sha);
            let numbers = group.field("publicKey");
            let key = RsaPublicKey::new(
                &unhex(numbers.field("modulus").text()),
                &unhex(numbers.field("publicExponent").text()),
            )
            .expect("a key to verify with");
            assert_eq!(key.modulus_bits(), bits);
            for case in Selection::cases(group) {
                let verdict =
                    key.verify_pkcs1_v15_message(digest, &case.octets("msg"), &case.octets("sig"));
                // `acceptable` is a `DigestInfo` without its `NULL`.
                assert_eq!(
                    verdict.is_ok(),
                    case.result == "valid",
                    "{sha} #{} {:?} {}: {verdict:?}",
                    case.id,
                    case.flags,
                    case.comment
                );
                tally.count(&case);
            }
        }
    }
    println!("RAN Wycheproof, RSASSA-PKCS1-v1_5 over SHA-3: {tally:?}");
    assert_eq!(tally.results.get("valid"), Some(&6), "two a digest");
    assert_eq!(tally.results.get("acceptable"), Some(&3), "one a digest");
    assert_eq!(tally.results.get("invalid"), Some(&57));
    assert_eq!(tally.flags.len(), 11, "every flag the files have");
}

/// Wycheproof's RSASSA-PSS vectors under SHAKE256, which is the message's
/// digest and the mask generation function both (RFC 8702 §3.2.1). The same
/// signatures are refused under MGF1 over SHA-256, so the mask is not one a
/// digest happened to agree on.
#[test]
fn wycheproof_pss_signatures_under_shake256() {
    let selection = Selection::read(include_bytes!(
        "data/wycheproof/rsa_pss_2048_shake256.selection.json"
    ));
    let mut tally = Tally::default();
    for group in selection.groups() {
        assert_eq!(group.field("sha").text(), "SHAKE256");
        assert_eq!(group.field("mgf").text(), "SHAKE256");
        let numbers = group.field("publicKey");
        let key = RsaPublicKey::new(
            &unhex(numbers.field("modulus").text()),
            &unhex(numbers.field("publicExponent").text()),
        )
        .expect("a key to verify with");
        let parameters = PssParameters {
            hash: DigestAlgorithm::Shake256,
            mask_hash: DigestAlgorithm::Shake256,
            salt_length: group.field("sLen").number() as usize,
        };
        assert_eq!(parameters.salt_length, 64);
        for case in Selection::cases(group) {
            let (message, signature) = (case.octets("msg"), case.octets("sig"));
            let verdict = key.verify_pss_message(parameters, &message, &signature);
            assert_eq!(
                verdict.is_ok(),
                case.result == "valid",
                "#{} {:?} {}: {verdict:?}",
                case.id,
                case.flags,
                case.comment
            );
            let other = PssParameters {
                mask_hash: DigestAlgorithm::Sha256,
                ..parameters
            };
            assert!(key.verify_pss_message(other, &message, &signature).is_err());
            tally.count(&case);
        }
    }
    println!("RAN Wycheproof, RSASSA-PSS under SHAKE256: {tally:?}");
    assert_eq!(tally.results.get("valid"), Some(&8));
    assert_eq!(tally.results.get("invalid"), Some(&4));
    assert_eq!(tally.flags.len(), 4, "every flag the file has");
}
