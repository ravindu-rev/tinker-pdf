//! The committed `tar`, `cfb`, `sevenz`, `bzip2`, `ppmd`, `zstd` and `rar` fuzz
//! seeds, replayed on stable.
//!
//! `fuzz/corpus/tar/` and `fuzz/corpus/sevenz/` are seven inputs each written
//! by this crate's own `write_the_fuzz_seeds` tests — plus, in `sevenz/`, one
//! per coder a real writer made, by `tests/coders/make-coders.py` — and the
//! targets that consume them need nightly and
//! a sanitizer runtime. So the seeds were only ever exercised when somebody
//! ran `cargo fuzz`, which is not on every commit — and a seed corpus nothing
//! reads is a corpus that stops describing the parser without anybody
//! noticing. The same argument
//! `crates/tinker-pdf-pki/tests/fuzz_seeds.rs` and
//! `crates/tinker-pdf-filters/tests/jbig2_seeds.rs` make, and the same
//! arrangement.
//!
//! This replays each seed through the same control byte, the same bounds and
//! the same assertions `fuzz/fuzz_targets/tar.rs` makes, minus the mutation.
//! It is not fuzzing and does not pretend to be: it is a regression test over
//! inputs that were once interesting, which is what a seed corpus is. It
//! prints `RAN` or `SKIPPED` for the reason every check that can be absent does
//! ([verification](../../../docs/verification.md)).
//!
//! # Why the assertions are restated here rather than shared
//!
//! `fuzz/` is a separate workspace that this crate cannot depend on, so a
//! shared helper would have to live here and be called from there — which
//! inverts the dependency and makes the target's meaning a thing you read in
//! two files. They are restated instead, so a seed means here exactly what it
//! means there, and [`the_target_and_this_file_pick_the_same_bounds`] is what
//! stops the two drifting: it decodes the control byte with this file's table
//! and asserts the answer against the four values the target's `match` arms
//! spell out.

use std::path::{Path, PathBuf};

use tinker_pdf_archive::tar::{Archive, EntryError, Kind, Limits};
use tinker_pdf_archive::{bzip2, cfb, ppmd, rar, sevenz, zstd};
use tinker_pdf_filters::crc32;

/// Every seed, by name, sorted so a failure names the same file on every
/// machine (ruling 4).
///
/// `None` when the directory is absent, which is what a source distribution
/// without `fuzz/` looks like — the difference between "the corpus is empty"
/// and "there is no corpus" is the one this returns.
fn seeds() -> Option<Vec<(String, Vec<u8>)>> {
    corpus("tar")
}

fn corpus(target: &str) -> Option<Vec<(String, Vec<u8>)>> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fuzz/corpus")
        .join(target);
    let mut out: Vec<(String, Vec<u8>)> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|entry| entry.path().is_file())
        .filter_map(|entry| {
            let path: PathBuf = entry.path();
            let name = path.file_name()?.to_string_lossy().into_owned();
            Some((name, std::fs::read(&path).ok()?))
        })
        .collect();
    out.sort();
    (!out.is_empty()).then_some(out)
}

/// The target's own control-byte table, restated. See this file's header.
fn bounds(knobs: u8) -> Limits {
    Limits {
        max_entries: match knobs & 3 {
            0 => 1,
            1 => 4,
            2 => 64,
            _ => 4096,
        },
        max_name_len: match (knobs >> 2) & 3 {
            0 => 1,
            1 => 16,
            2 => 256,
            _ => 1024,
        },
    }
}

/// Whether `slice` is a subslice of `data`, **by address**.
///
/// The property the whole crate is organised around — `tar::Archive::read`
/// borrows and never copies — is not visible in a type once the lifetime is
/// erased, so it is checked the only way it can be checked from outside.
fn inside(data: &[u8], slice: &[u8]) -> bool {
    let base = data.as_ptr().addr();
    let at = slice.as_ptr().addr();
    at >= base && at.saturating_add(slice.len()) <= base.saturating_add(data.len())
}

/// Everything `fuzz_targets/tar.rs` asserts, over one input. Returns how many
/// entries the walk listed, so the caller can say the corpus reached something.
fn replay(name: &str, data: &[u8]) -> usize {
    let (control, body) = data.split_at(data.len().min(1));
    let limits = bounds(control.first().copied().unwrap_or(0));

    let Ok(archive) = Archive::open(body, &limits) else {
        return 0;
    };

    let listed: Vec<(String, u64, Kind)> = archive
        .entries()
        .iter()
        .map(|e| (e.name.clone(), e.size, e.kind))
        .collect();

    assert!(
        listed.len() <= limits.max_entries,
        "{name}: the entry cap was exceeded rather than refused"
    );
    for (entry, _, _) in &listed {
        assert!(
            entry.len() <= limits.max_name_len,
            "{name}: a name past the cap was kept at full length"
        );
    }

    // Reverse order on purpose: a caller reads pages in whatever order the
    // viewer scrolls.
    for index in (0..listed.len()).rev() {
        match archive.read(index) {
            Ok(bytes) => {
                assert_eq!(
                    bytes.len() as u64,
                    listed[index].1,
                    "{name}: a successful read returned a length other than the \
                     one the entry declared"
                );
                assert_eq!(
                    listed[index].2,
                    Kind::File,
                    "{name}: an entry that is not a file was read rather than refused"
                );
                assert!(
                    bytes.is_empty() || inside(body, &bytes),
                    "{name}: a read returned bytes that are not inside the archive"
                );
            }
            Err(EntryError::NoSuchEntry) => {
                panic!("{name}: an index taken from the entry list was not an entry")
            }
            Err(_) => {}
        }
    }

    let after: Vec<(String, u64, Kind)> = archive
        .entries()
        .iter()
        .map(|e| (e.name.clone(), e.size, e.kind))
        .collect();
    assert_eq!(
        listed, after,
        "{name}: the entry list changed under reading"
    );

    // The same bytes under the shipped bounds, which is the configuration that
    // ships and the one no widened cap may turn into a panic.
    if let Ok(shipped) = Archive::open(body, &Limits::DEFAULT) {
        for index in 0..shipped.entries().len().min(64) {
            let _ = shipped.read(index);
        }
    }
    listed.len()
}

/// Every committed seed replays without a panic and with the target's
/// invariants intact.
#[test]
fn the_committed_tar_seeds_replay() {
    let Some(seeds) = seeds() else {
        println!("SKIPPED: fuzz/corpus/tar is not in this tree");
        return;
    };
    let mut entries = 0usize;
    for (name, data) in &seeds {
        entries += replay(name, data);
    }
    println!(
        "RAN: {} tar seeds, {entries} entries walked in total",
        seeds.len()
    );
    assert_eq!(
        seeds.len(),
        8,
        "the seed count changed; `write_the_fuzz_seeds` is what should have \
         changed it, and the new file needs a reason in that test's comment"
    );
    assert!(
        entries > 0,
        "every seed opened to nothing, so the corpus exercises the signature \
         check and no further"
    );
}

/// **The corpus reaches both sides of both bounds.**
///
/// A seed corpus in which every input is roomy explores the happy path and
/// never a refusal, which is gap 18a milestone 8's failure arriving through the
/// corpus rather than through the constant. `plain-gnu-tight` is the seed that
/// exists to stop that, and this is the assertion that notices if its control
/// byte is ever edited to a roomier one.
#[test]
fn the_corpus_reaches_a_refusal_and_not_only_the_happy_path() {
    let Some(seeds) = seeds() else {
        println!("SKIPPED: fuzz/corpus/tar is not in this tree");
        return;
    };
    let mut refused = 0usize;
    let mut opened = 0usize;
    for (_, data) in &seeds {
        let (control, body) = data.split_at(data.len().min(1));
        let limits = bounds(control.first().copied().unwrap_or(0));
        match Archive::open(body, &limits) {
            Ok(_) => opened += 1,
            Err(_) => refused += 1,
        }
    }
    println!("RAN: {opened} seeds open, {refused} are refused outright");
    assert!(
        refused > 0,
        "no seed reaches a refusal, so the corpus never exercises the bounds"
    );
    assert!(
        opened > 0,
        "no seed opens, so the corpus never exercises the walk"
    );
}

/// The control-byte table here and the one in `fuzz/fuzz_targets/tar.rs` agree.
///
/// The two cannot share code — `fuzz/` is its own workspace and depends on this
/// crate rather than the reverse — so what stops them drifting is this: the
/// eight values below are transcribed from the target's two `match` arms, and a
/// seed's meaning is the pair they produce. A target edited to a different
/// ladder without editing this test replays its corpus under the old bounds and
/// says nothing.
#[test]
fn the_target_and_this_file_pick_the_same_bounds() {
    for (knobs, max_entries, max_name_len) in [
        (0x00u8, 1usize, 1usize),
        (0x01, 4, 1),
        (0x02, 64, 1),
        (0x03, 4096, 1),
        (0x04, 1, 16),
        (0x08, 1, 256),
        (0x0C, 1, 1024),
        (0xFF, 4096, 1024),
    ] {
        assert_eq!(
            bounds(knobs),
            Limits {
                max_entries,
                max_name_len
            },
            "control byte {knobs:#04x}"
        );
    }
    // The widest pair is the shipped one only by coincidence of the numbers,
    // and saying so is what stops a reader assuming `0xFF` means "defaults".
    assert_ne!(
        bounds(0xFF),
        Limits::DEFAULT,
        "if these ever coincide, the target stops exercising anything but the \
         shipped build under its own widest control byte"
    );
}

// ---- 7z ---------------------------------------------------------------------

/// `fuzz_targets/sevenz.rs`'s own control-byte table, restated. See this
/// file's header for why it is restated rather than shared.
fn sevenz_bounds(knobs: u8) -> sevenz::Limits {
    sevenz::Limits {
        max_entries: match knobs & 3 {
            0 => 1,
            1 => 4,
            2 => 64,
            _ => 4096,
        },
        max_folders: match (knobs >> 2) & 3 {
            0 => 1,
            1 => 2,
            2 => 16,
            _ => 256,
        },
        max_coders: match (knobs >> 4) & 3 {
            0 => 1,
            1 => 2,
            2 => 4,
            _ => 32,
        },
        max_unpacked: match (knobs >> 6) & 3 {
            0 => 1 << 8,
            1 => 1 << 12,
            2 => 1 << 16,
            _ => 1 << 22,
        },
        max_name_len: 1024,
    }
}

/// Every committed 7z seed replays without a panic and with the target's
/// invariants intact — including the one the whole container rests on, that a
/// read which succeeds has the CRC-32 the archive recorded.
#[test]
fn the_committed_sevenz_seeds_replay() {
    let Some(seeds) = corpus("sevenz") else {
        println!("SKIPPED: fuzz/corpus/sevenz is not in this tree");
        return;
    };
    let mut read_ok = 0usize;
    let mut refused = 0usize;
    let mut crc_checked = 0usize;
    for (name, data) in &seeds {
        let (control, body) = data.split_at(data.len().min(1));
        let limits = sevenz_bounds(control.first().copied().unwrap_or(0));
        let Ok(mut archive) = sevenz::Archive::open(body, &limits) else {
            refused += 1;
            continue;
        };
        let listed: Vec<(String, u64, sevenz::Kind, Option<u32>)> = archive
            .entries()
            .iter()
            .map(|e| (e.name.clone(), e.size, e.kind, e.crc))
            .collect();
        assert!(
            listed.len() <= limits.max_entries,
            "{name}: the entry cap was exceeded rather than refused"
        );
        let mut first: Vec<Option<Vec<u8>>> = vec![None; listed.len()];
        for index in (0..listed.len()).rev() {
            match archive.read(index) {
                Ok(bytes) => {
                    assert_eq!(
                        bytes.len() as u64,
                        listed[index].1,
                        "{name}: a read returned a length other than the declared one"
                    );
                    if let Some(want) = listed[index].3 {
                        assert_eq!(
                            crc32(&bytes),
                            want,
                            "{name}: a read returned bytes whose CRC-32 is not the                              one the archive recorded"
                        );
                        crc_checked += 1;
                    }
                    first[index] = Some(bytes);
                    read_ok += 1;
                }
                Err(sevenz::EntryError::NoSuchEntry) => {
                    panic!("{name}: an index taken from the entry list was not an entry")
                }
                Err(_) => {}
            }
        }
        // Forwards, so the folder cache is refilled in the other order. A
        // cache that returned a stale block shows up here and nowhere else.
        for (index, want) in first.iter().enumerate() {
            assert_eq!(
                &archive.read(index).ok(),
                want,
                "{name}: reading entry {index} twice gave two different answers"
            );
        }
    }
    println!("RAN: {} sevenz seeds, {read_ok} entries read, {crc_checked} CRC-checked, {refused} refused outright", seeds.len());
    // Seven hand-built by `write_the_fuzz_seeds`, and one per coder a real
    // writer made, by `tests/coders/make-coders.py` (`bcj-lzma2`, `bzip2`,
    // `ppmd`) and `make-bcj2.sh` (`bcj2`).
    assert_eq!(
        seeds.len(),
        11,
        "the seed count changed; `write_the_fuzz_seeds` or `make-coders.py` is \
         what should have changed it, and the new file needs a reason there"
    );
    assert!(
        crc_checked > 0,
        "no seed reached a CRC check, so the corpus never exercises the one          assertion this container's verification argument rests on"
    );
    assert!(
        refused > 0,
        "no seed reaches a refusal, so the corpus never exercises the bounds"
    );
}

/// The `crc-mismatch` seed **is** a mismatch.
///
/// A seed named for a defect that no longer carries it is worse than no seed:
/// the corpus keeps its size and quietly stops covering the branch. This is
/// the assertion that notices.
#[test]
fn the_crc_mismatch_seed_still_mismatches() {
    let Some(seeds) = corpus("sevenz") else {
        println!("SKIPPED: fuzz/corpus/sevenz is not in this tree");
        return;
    };
    let Some((_, data)) = seeds.iter().find(|(name, _)| name == "crc-mismatch") else {
        panic!("the crc-mismatch seed is missing");
    };
    let (_, body) = data.split_at(data.len().min(1));
    let mut archive =
        sevenz::Archive::open(body, &sevenz::Limits::DEFAULT).expect("the seed opens");
    assert_eq!(
        archive.read(0),
        Err(sevenz::EntryError::CrcMismatch),
        "the seed that exists to carry a flipped bit no longer carries one"
    );
    println!("RAN: the crc-mismatch seed refuses entry 0 by name");
}

/// The seeds a real writer made for one coder **reach** that coder: each opens
/// and every entry reads, CRC-checked, under the bounds its control byte
/// picks. A seed refused at open would keep the fuzzer on the header grammar
/// and never hand it a stream for the coder it is named after.
#[test]
fn the_coder_seeds_reach_their_coders() {
    let Some(seeds) = corpus("sevenz") else {
        println!("SKIPPED: fuzz/corpus/sevenz is not in this tree");
        return;
    };
    let named = ["bcj-lzma2", "bcj2", "bzip2", "ppmd"];
    for want in named {
        let Some((_, data)) = seeds.iter().find(|(name, _)| name == want) else {
            panic!("the {want} seed is missing");
        };
        let (control, body) = data.split_at(data.len().min(1));
        let limits = sevenz_bounds(control.first().copied().unwrap_or(0));
        let mut archive = sevenz::Archive::open(body, &limits)
            .unwrap_or_else(|e| panic!("{want}: the seed opens: {e}"));
        for index in 0..archive.entries().len() {
            let crc = archive.entries()[index].crc;
            let bytes = archive
                .read(index)
                .unwrap_or_else(|e| panic!("{want}: entry {index}: {e}"));
            assert_eq!(Some(crc32(&bytes)), crc, "{want}: entry {index}");
        }
    }
    println!(
        "RAN: {} coder seeds decode to their recorded CRC-32s",
        named.len()
    );
}

// ---- compound files ---------------------------------------------------------

/// Every committed compound file replays with what `fuzz_targets/cfb.rs` asserts,
/// under the cap its control byte picks; each of them opens but the one that is held
/// to one entry, and each fault that a seed is named for is still in it.
#[test]
fn the_committed_cfb_seeds_replay() {
    let Some(seeds) = corpus("cfb") else {
        println!("SKIPPED: fuzz/corpus/cfb is not in this tree");
        return;
    };
    let (mut streams, mut refused) = (0usize, 0usize);
    for (name, data) in &seeds {
        let (control, body) = data.split_at(data.len().min(1));
        let limits = cfb::Limits {
            max_entries: match control.first().copied().unwrap_or(0) & 3 {
                0 => 1,
                1 => 4,
                2 => 64,
                _ => 4096,
            },
        };
        let archive = match cfb::Archive::open(body, &limits) {
            Ok(archive) => archive,
            Err(why) => {
                assert_eq!(why, cfb::Error::TooManyEntries, "{name}");
                refused += 1;
                continue;
            }
        };
        assert!(archive.entries().len() <= limits.max_entries, "{name}");
        let mut read = 0;
        let mut faults = Vec::new();
        for entry in archive.entries() {
            let is_in_its_storage = entry
                .parent
                .is_none_or(|parent| archive.children(parent).contains(entry));
            assert!(is_in_its_storage, "{name}: {}", entry.name);
            match archive.read(entry.index) {
                Ok(bytes) => {
                    assert_eq!(bytes.len() as u64, entry.size, "{name}: {}", entry.name);
                    read += bytes.len();
                    streams += 1;
                }
                Err(cfb::EntryError::NotAStream) => {}
                Err(why) => faults.push(why),
            }
        }
        assert!(read <= body.len(), "{name}: {read} bytes of {}", body.len());
        use cfb::EntryError::{Crosses, Loops};
        use cfb::Warning::{BadEntry, DirectoryCut};
        let (expected, warned): (&[_], &[_]) = match name.as_str() {
            "chain-loops" => (&[Loops], &[]),
            "chains-cross" | "mini-chains-cross" => (&[Crosses, Crosses], &[]),
            "tree-loops" => (&[], &[BadEntry { id: 1 }]),
            "directory-loops" => (&[], &[DirectoryCut]),
            _ => (&[], &[]),
        };
        assert_eq!(faults, expected, "{name}");
        assert!(archive.warnings().starts_with(warned), "{name}");
        assert_eq!(archive.warnings().is_empty(), warned.is_empty(), "{name}");
    }
    println!(
        "RAN: {} compound files, {streams} streams read",
        seeds.len()
    );
    assert_eq!(
        (seeds.len(), refused),
        (9, 1),
        "`write_the_fuzz_seeds` writes nine"
    );
}

// ---- bzip2 ------------------------------------------------------------------

/// `fuzz_targets/bzip2.rs`'s control-byte table, restated.
fn bzip2_bounds(knobs: u8) -> bzip2::Limits {
    bzip2::Limits {
        max_unpacked: match knobs & 3 {
            0 => 1,
            1 => 1 << 10,
            2 => 1 << 16,
            _ => 1 << 22,
        },
    }
}

/// Every committed bzip2 seed replays with the target's two invariants — a
/// decode is within its ceiling, and a roomier ceiling gives the same answer —
/// and every one of them **decodes**: they are libbzip2's own streams
/// (`tests/coders/make-coders.py`), so a seed that stopped decoding would be a
/// corpus quietly reduced to exercising the refusals.
#[test]
fn the_committed_bzip2_seeds_replay() {
    let Some(seeds) = corpus("bzip2") else {
        println!("SKIPPED: fuzz/corpus/bzip2 is not in this tree");
        return;
    };
    let mut bytes = 0usize;
    for (name, data) in &seeds {
        let (control, body) = data.split_at(data.len().min(1));
        let limits = bzip2_bounds(control.first().copied().unwrap_or(0));
        let out = bzip2::decode(body, &limits).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(
            out.len() <= limits.max_unpacked,
            "{name}: within the ceiling"
        );
        let roomier = bzip2::Limits {
            max_unpacked: 1 << 24,
        };
        assert_eq!(
            bzip2::decode(body, &roomier).as_ref(),
            Ok(&out),
            "{name}: a roomier ceiling"
        );
        bytes += out.len();
    }
    println!("RAN: {} bzip2 seeds, {bytes} bytes decoded", seeds.len());
    assert_eq!(seeds.len(), 5, "`make-coders.py` writes five bzip2 seeds");
}

// ---- PPMd -------------------------------------------------------------------

/// Every committed PPMd seed decodes, under the parameters its first three
/// bytes pick exactly as `fuzz_targets/ppmd.rs` reads them, to the length it
/// asks for — they are 7-Zip's encoder's streams (`tests/coders/make-coders.py`),
/// so a seed that stopped decoding would leave the fuzzer exercising refusals.
/// `x86-o2-2k` is in the smallest arena 7-Zip accepts, where the model
/// restarts every few dozen symbols.
#[test]
fn the_committed_ppmd_seeds_replay() {
    let Some(seeds) = corpus("ppmd") else {
        println!("SKIPPED: fuzz/corpus/ppmd is not in this tree");
        return;
    };
    let mut bytes = 0usize;
    for (name, data) in &seeds {
        let (control, body) = data.split_at(data.len().min(3));
        let byte = |i: usize| control.get(i).copied().unwrap_or(0);
        let order = 2 + byte(0) % 63;
        let arena = 2048u32 << (byte(1) % 12);
        let unpacked = usize::from(byte(2)) * 16;
        let mut props = vec![order];
        props.extend_from_slice(&arena.to_le_bytes());
        let limits = ppmd::Limits {
            max_unpacked: 4096,
            max_memory: 1 << 22,
        };
        let out =
            ppmd::decode(body, &props, unpacked, &limits).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(out.len(), unpacked, "{name}");
        bytes += out.len();
    }
    println!("RAN: {} ppmd seeds, {bytes} bytes decoded", seeds.len());
    assert_eq!(seeds.len(), 4, "`make-coders.py` writes four ppmd seeds");
}

// ---- Zstandard --------------------------------------------------------------

/// `fuzz_targets/zstd.rs`'s control-byte table, restated.
fn zstd_bounds(knobs: u8) -> zstd::Limits {
    zstd::Limits {
        max_unpacked: match knobs & 3 {
            0 => 1,
            1 => 1 << 10,
            2 => 1 << 16,
            _ => 1 << 22,
        },
    }
}

/// Every committed Zstandard seed replays with the target's two invariants —
/// a decode is within its ceiling, and a roomier ceiling gives the same
/// answer — and every one of them **decodes**: they are libzstd's own frames
/// (`tests/coders/make-zstd.py`), so a seed that stopped decoding would leave
/// the fuzzer exercising refusals. `frames` is two frames, a skippable one
/// between them and an empty one after, and `window-1k` six blocks of at
/// most a kilobyte each.
#[test]
fn the_committed_zstd_seeds_replay() {
    let Some(seeds) = corpus("zstd") else {
        println!("SKIPPED: fuzz/corpus/zstd is not in this tree");
        return;
    };
    let mut bytes = 0usize;
    for (name, data) in &seeds {
        let (control, body) = data.split_at(data.len().min(1));
        let limits = zstd_bounds(control.first().copied().unwrap_or(0));
        let out = zstd::decode(body, &limits).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(
            out.len() <= limits.max_unpacked,
            "{name}: within the ceiling"
        );
        let roomier = zstd::Limits {
            max_unpacked: 1 << 24,
        };
        assert_eq!(
            zstd::decode(body, &roomier).as_ref(),
            Ok(&out),
            "{name}: a roomier ceiling"
        );
        bytes += out.len();
    }
    println!("RAN: {} zstd seeds, {bytes} bytes decoded", seeds.len());
    assert_eq!(seeds.len(), 6, "`make-zstd.py` writes six zstd seeds");
}

// ---- RAR --------------------------------------------------------------------

/// `fuzz_targets/rar.rs`'s own control-byte table, restated. See this file's
/// header for why it is restated rather than shared.
fn rar_bounds(knobs: u8) -> rar::Limits {
    rar::Limits {
        max_entries: match knobs & 3 {
            0 => 1,
            1 => 4,
            2 => 64,
            _ => 4096,
        },
        max_header_bytes: match (knobs >> 2) & 3 {
            0 => 8,
            1 => 64,
            2 => 4096,
            _ => 65_536,
        },
        max_name_len: match (knobs >> 4) & 3 {
            0 => 1,
            1 => 16,
            2 => 256,
            _ => 1024,
        },
    }
}

/// Every committed RAR seed replays without a panic and with the target's
/// invariants intact — the declared length, the recorded CRC-32, and the
/// borrow.
#[test]
fn the_committed_rar_seeds_replay() {
    let Some(seeds) = corpus("rar") else {
        println!("SKIPPED: fuzz/corpus/rar is not in this tree");
        return;
    };
    let mut read_ok = 0usize;
    let mut refused = 0usize;
    let mut crc_checked = 0usize;
    for (name, data) in &seeds {
        let (control, body) = data.split_at(data.len().min(1));
        let limits = rar_bounds(control.first().copied().unwrap_or(0));
        let Ok(archive) = rar::Archive::open(body, &limits) else {
            refused += 1;
            continue;
        };
        let listed: Vec<(String, u64, rar::Kind, Option<u32>)> = archive
            .entries()
            .iter()
            .map(|e| (e.name.clone(), e.size, e.kind, e.crc))
            .collect();
        assert!(
            listed.len() <= limits.max_entries,
            "{name}: the entry cap was exceeded rather than refused"
        );
        for (entry, _, _, _) in &listed {
            assert!(
                entry.len() <= limits.max_name_len,
                "{name}: a name past the cap was kept at full length"
            );
        }
        for index in (0..listed.len()).rev() {
            match archive.read(index) {
                Ok(bytes) => {
                    assert_eq!(
                        bytes.len() as u64,
                        listed[index].1,
                        "{name}: a read returned a length other than the declared one"
                    );
                    if let Some(want) = listed[index].3 {
                        assert_eq!(
                            crc32(&bytes),
                            want,
                            "{name}: a read returned bytes whose CRC-32 is not the \
                             one the archive recorded"
                        );
                        crc_checked += 1;
                    }
                    // Every entry this build reads is stored, so a successful
                    // read is a range of the input and never a copy.
                    assert!(
                        bytes.is_empty() || inside(body, &bytes),
                        "{name}: a read returned bytes that are not inside the archive"
                    );
                    read_ok += 1;
                }
                Err(rar::EntryError::NoSuchEntry) => {
                    panic!("{name}: an index taken from the entry list was not an entry")
                }
                Err(_) => {}
            }
        }
    }
    println!(
        "RAN: {} rar seeds, {read_ok} entries read, {crc_checked} CRC-checked, {refused} refused outright",
        seeds.len()
    );
    assert_eq!(
        seeds.len(),
        7,
        "the seed count changed; `write_the_fuzz_seeds` is what should have \
         changed it, and the new file needs a reason in that test's comment"
    );
    assert!(
        crc_checked > 0,
        "no seed reached a CRC check, so the corpus never exercises the \
         assertion this container's extraction rests on"
    );
    assert!(
        refused > 0,
        "no seed reaches a refusal, so the corpus never exercises the bounds"
    );
}

/// The `rar4-signature` and `crc-mismatch` seeds still carry what they are
/// named for.
///
/// A seed named for a defect that no longer carries it is worse than no seed:
/// the corpus keeps its size and quietly stops covering the branch.
#[test]
fn the_named_rar_seeds_still_carry_what_they_are_named_for() {
    let Some(seeds) = corpus("rar") else {
        println!("SKIPPED: fuzz/corpus/rar is not in this tree");
        return;
    };
    let find = |want: &str| -> Vec<u8> {
        seeds
            .iter()
            .find(|(name, _)| name == want)
            .map(|(_, data)| data[1..].to_vec())
            .unwrap_or_else(|| panic!("the {want} seed is missing"))
    };

    assert_eq!(
        rar::Archive::open(find("rar4-signature"), &rar::Limits::DEFAULT).err(),
        Some(rar::Error::Rar4),
        "the seed that exists to be a RAR 4 is no longer one"
    );

    let bad = find("crc-mismatch");
    let archive = rar::Archive::open(&bad, &rar::Limits::DEFAULT).expect("the seed opens");
    assert_eq!(
        archive.read(0),
        Err(rar::EntryError::CrcMismatch),
        "the seed that exists to carry a wrong CRC no longer carries one"
    );

    // And the one that exists to carry every method this build refuses.
    let methods = find("methods");
    let archive = rar::Archive::open(&methods, &rar::Limits::DEFAULT).expect("the seed opens");
    let refusals: Vec<rar::EntryError> = (0..archive.entries().len())
        .filter_map(|i| archive.read(i).err())
        .collect();
    assert!(
        refusals.contains(&rar::EntryError::Compressed { method: 3 })
            && refusals.contains(&rar::EntryError::Solid)
            && refusals.contains(&rar::EntryError::Encrypted),
        "the methods seed no longer reaches all three entry refusals: {refusals:?}"
    );
    println!("RAN: the rar4, crc-mismatch and methods seeds all still carry their defects");
}
