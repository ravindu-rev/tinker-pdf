//! What the encoder writes, read back by the decoder: whole streams, and each
//! part of a meta-block's header and commands by the decoder's reader of it.

use super::parse::{word_lengths, Words};
use super::plan::{
    cluster, length_symbols, write_count, Alphabet, Blocks, ContextMap, Contexts, Histogram,
    Prefix, Split, LITERAL_CONTEXTS,
};
use super::*;
use crate::brotli::{
    apply_transform, brotli_decode, distance_from_symbol, read_prefix_code, read_type_count,
    Bits as Reader, Decoder, DICTIONARY, DOFFSET, MAX_DICT_WORD, MIN_DICT_WORD, NDBITS, TRANSFORMS,
};
use crate::Limits;

/// Numbers drawn from `seed`.
struct Draw(u64);

impl Draw {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// One below `limit`.
    fn below(&mut self, limit: usize) -> usize {
        (self.next() >> 16) as usize % limit
    }
}

fn noise(len: usize, seed: u64) -> Vec<u8> {
    let mut draw = Draw(seed);
    (0..len).map(|_| (draw.next() >> 24) as u8).collect()
}

/// Prose: words of the static dictionary, some with capitals, in sentences.
fn prose(len: usize, seed: u64) -> Vec<u8> {
    let mut draw = Draw(seed);
    let mut out = Vec::with_capacity(len + MAX_DICT_WORD);
    while out.len() < len {
        let length = 4 + draw.below(8);
        let word = word(length, draw.below(200));
        out.extend(apply_transform(
            word,
            [0, 1, 4, 5, 9, 15, 16][draw.below(7)],
        ));
        out.extend_from_slice([&b" "[..], b", ", b" and ", b".\n"][draw.below(4)]);
    }
    out.truncate(len);
    out
}

/// A page's operators: numbers that drift and a few of them.
fn operators(len: usize, seed: u64) -> Vec<u8> {
    let mut draw = Draw(seed);
    let (mut x, mut y) = (72.0f64, 720.0f64);
    let mut out = Vec::with_capacity(len + 64);
    while out.len() < len {
        x += draw.below(900) as f64 / 100.0;
        if x > 540.0 {
            (x, y) = (72.0, y - 13.5);
        }
        let line = match draw.below(4) {
            0 => format!("{x:.2} {y:.2} m\n"),
            1 => format!(
                "{x:.2} {y:.2} {:.2} {y:.2} {:.2} {y:.2} c\n",
                x + 1.5,
                x + 3.0
            ),
            2 => format!("1 0 0 1 {x:.2} {y:.2} Tm ({}) Tj\n", draw.below(1000)),
            _ => format!("{x:.2} {y:.2} l S\n"),
        };
        out.extend_from_slice(line.as_bytes());
    }
    out.truncate(len);
    out
}

/// Records of a few bytes, each column its own kind of number.
fn records(len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len + 8);
    let mut at = 0u32;
    while out.len() < len {
        out.extend_from_slice(&at.to_be_bytes());
        out.extend_from_slice(&((at * 7 % 1000) as u16).to_be_bytes());
        out.push((at % 3) as u8);
        at += 1;
    }
    out.truncate(len);
    out
}

fn word(length: usize, number: usize) -> &'static [u8] {
    let from = DOFFSET[length] as usize + number * length;
    &DICTIONARY[from..from + length]
}

/// `stream` through the strict decoder.
fn decoded(stream: &[u8], len: usize) -> Vec<u8> {
    match brotli_decode(stream, &Limits::new(len + 1)) {
        Ok(out) => out,
        Err(error) => panic!("the encoder's own stream does not decode: {error}"),
    }
}

fn joined(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

/// Inputs of every kind a stream's shape turns on.
fn inputs() -> Vec<(&'static str, Vec<u8>)> {
    let every: Vec<u8> = (0..=255).collect();
    vec![
        ("nothing", Vec::new()),
        ("one byte", vec![0]),
        ("two bytes", b"ab".to_vec()),
        ("three bytes", b"abc".to_vec()),
        ("four bytes", b"abcd".to_vec()),
        ("five bytes", b"abcde".to_vec()),
        ("a run", vec![b'x'; 40_000]),
        ("a pair repeated", b"xy".repeat(9)),
        ("every byte value", every.repeat(3)),
        ("prose", prose(20_000, 11)),
        ("operators", operators(20_000, 12)),
        ("records", records(20_000)),
        ("noise", noise(3_000, 13)),
        (
            "kinds of byte in turn",
            joined(&[
                &prose(6_000, 14),
                &records(6_000),
                &noise(6_000, 15),
                &operators(6_000, 16),
                &prose(6_000, 17),
            ]),
        ),
        (
            "the widest input of the narrowest window",
            prose(65_520, 18),
        ),
        ("one byte more", prose(65_521, 18)),
    ]
}

/// **Every level's stream decodes to its input**, whatever kind of input it
/// is.
#[test]
fn every_level_reads_back() {
    for (name, input) in inputs() {
        for level in BrotliLevel::ALL {
            let stream = brotli_compress(&input, level);
            assert!(
                decoded(&stream, input.len()) == input,
                "{name} at {level:?} came back different"
            );
        }
    }
}

/// **So does one of many shapes**: repeats at near and far distances among
/// literals from alphabets of every size, which is what the short codes, the
/// ring behind them and the simple prefix codes turn on.
#[test]
fn every_level_reads_back_repeats_of_every_shape() {
    let mut draw = Draw(0x51ed_2701);
    for case in 0..140 {
        let alphabet = 1 + draw.below([1, 2, 3, 4, 5, 26, 256][case % 7]);
        let mut input: Vec<u8> = Vec::new();
        for _ in 0..1 + draw.below(60) {
            if input.is_empty() || draw.below(3) == 0 {
                for _ in 0..1 + draw.below(12) {
                    input.push(draw.below(alphabet) as u8);
                }
            } else {
                let farthest = [4, 40, 4_000][draw.below(3)];
                let distance = 1 + draw.below(input.len().min(farthest));
                for _ in 0..2 + draw.below(40) {
                    input.push(input[input.len() - distance]);
                }
            }
        }
        for level in BrotliLevel::ALL {
            let stream = brotli_compress(&input, level);
            assert!(
                decoded(&stream, input.len()) == input,
                "case {case} at {level:?} came back different"
            );
        }
    }
}

/// **A slower level writes less** of what a document holds.
#[test]
fn a_slower_level_writes_less() {
    for (name, input) in [
        ("prose", prose(20_000, 21)),
        ("operators", operators(20_000, 22)),
    ] {
        let sizes = BrotliLevel::ALL.map(|level| brotli_compress(&input, level).len());
        assert!(
            sizes[0] > sizes[1] && sizes[1] > sizes[2],
            "{name}: {sizes:?} from the fastest level to the slowest"
        );
        assert!(sizes[0] * 2 < input.len(), "{name}: {sizes:?}");
    }
}

/// **Input nothing repeats in is stored**: a stream is longer than it by four
/// bytes a meta-block at most, and the byte that ends it.
#[test]
fn noise_is_stored() {
    let input = noise(META_BLOCK + 1_000, 31);
    let stream = brotli_compress(&input, BrotliLevel::Fast);
    assert!(stream.len() <= input.len() + 2 * 4 + 1);
    assert!(decoded(&stream, input.len()) == input);
}

/// **A stored meta-block leaves the last distances as they were**, so what
/// follows it repeats them rightly.
#[test]
fn a_meta_block_after_a_stored_one_reads_back() {
    let mut input = b"0123456789abcdefghijklm".repeat(META_BLOCK / 23 + 1);
    input.truncate(META_BLOCK);
    input.extend(noise(META_BLOCK, 32));
    input.extend(b"0123456789abcdefghijklm".repeat(40));
    let stream = brotli_compress(&input, BrotliLevel::Ratio);
    assert!(stream.len() < META_BLOCK + 1_000);
    assert!(decoded(&stream, input.len()) == input);
}

/// **A copy reaches the whole window back and no farther**: 4 MiB less 16
/// bytes, §9.1's widest here, which one byte more leaves out.
#[test]
fn a_copy_reaches_the_window_and_no_farther() {
    let far = noise(4_096, 41);
    for (distance, reaches) in [((4 << 20) - 16, true), ((4 << 20) - 15, false)] {
        let input = joined(&[&far, &vec![0; distance - far.len()], &far]);
        let stream = brotli_compress(&input, BrotliLevel::Fast);
        assert_eq!(
            stream.len() < 2 * far.len(),
            reaches,
            "{} bytes for a copy from {distance} back",
            stream.len()
        );
        assert!(decoded(&stream, input.len()) == input);
    }
}

/// **The chains may start over between meta-blocks**: a span's copies are its
/// own, and the last distances carry across.
#[test]
fn a_span_starts_over() {
    let input = operators(META_BLOCK + 9_000, 42);
    let stream = compress(&input, BrotliLevel::Fast.params(), META_BLOCK);
    assert!(decoded(&stream, input.len()) == input);
}

// ---- the parts --------------------------------------------------------------

/// **Every prefix code reads back**, simple and complex: histograms of none to
/// four symbols and of many, over each alphabet the format has a code for.
#[test]
fn prefix_codes_read_back() {
    let mut draw = Draw(0x9e37);
    for case in 0..700 {
        let alphabet = [26, 256, 704, 64, 259, 18, 3][case % 7];
        let used = match case % 5 {
            0 => case / 5 % 5,
            1 => alphabet,
            _ => draw.below(alphabet),
        };
        let mut counts = vec![0u32; alphabet];
        for _ in 0..used {
            counts[draw.below(alphabet)] = match case % 3 {
                0 => 1,
                1 => 1 + draw.below(50) as u32,
                _ => 1 << draw.below(18),
            };
        }
        if case % 5 == 1 {
            counts.fill(7);
        }
        let mut sink = Sink::default();
        let code = Prefix::write(&counts, &mut sink);
        let symbols: Vec<usize> = (0..alphabet).filter(|&at| counts[at] > 0).collect();
        for &symbol in &symbols {
            code.put(symbol, &mut sink);
        }
        sink.align();
        let mut reader = Reader::new(&sink.out);
        let read = read_prefix_code(&mut reader, alphabet);
        let read = read.unwrap_or_else(|error| panic!("case {case}: {error}"));
        for symbol in symbols {
            assert_eq!(
                read.decode(&mut reader).map(usize::from),
                Ok(symbol),
                "case {case}, {alphabet} symbols"
            );
        }
    }
}

/// **Runs of code lengths expand to what they stand for**, of every length up
/// to an alphabet's, by §3.5's rule for a repeat after a repeat.
#[test]
fn code_lengths_are_sent_in_runs() {
    let expand = |sent: &[(u8, u8)]| -> Vec<u8> {
        let mut out = Vec::new();
        let (mut before, mut kind, mut run) = (8, 0, 0usize);
        for &(symbol, extra) in sent {
            if symbol < 16 {
                assert_eq!(extra, 0);
                out.push(symbol);
                before = if symbol > 0 { symbol } else { before };
                (kind, run) = (symbol, 0);
                continue;
            }
            let (digit, length) = if symbol == 16 { (4, before) } else { (8, 0) };
            assert!(usize::from(extra) < digit);
            let so_far = if kind == symbol { run } else { 0 };
            let start = if so_far == 0 { 0 } else { digit * (so_far - 2) };
            run = start + 3 + usize::from(extra);
            kind = symbol;
            out.extend(std::iter::repeat_n(length, run - so_far));
        }
        out
    };
    for run in 1..704 {
        for lengths in [
            [vec![5; run], vec![3]].concat(),
            [vec![3], vec![0; run], vec![3; 4]].concat(),
            [vec![8; run], vec![0; 2], vec![8; run]].concat(),
        ] {
            assert_eq!(expand(&length_symbols(&lengths)), lengths, "a run of {run}");
        }
    }
    assert_eq!(
        length_symbols(&[2, 0, 0]),
        [(2, 0)],
        "the zeros after the last length are not sent"
    );
}

/// **§9.2's count of block types or codes reads back**, all 256.
#[test]
fn type_counts_read_back() {
    for count in 1..=256 {
        let mut sink = Sink::default();
        write_count(count, &mut sink);
        sink.align();
        assert_eq!(read_type_count(&mut Reader::new(&sink.out)), Ok(count));
    }
}

/// **Every form of a context map reads back** (§7.3): moved to front or not,
/// with runs of zeros of every limit.
#[test]
fn context_maps_read_back() {
    let mut draw = Draw(0xc0de);
    for case in 0..200 {
        let trees = [2, 3, 5, 17, 256][case % 5];
        let types = 1 + draw.below(8);
        let mut map: Vec<usize> = Vec::new();
        while map.len() < types * LITERAL_CONTEXTS {
            let tree = if draw.below(2) == 0 {
                0
            } else {
                draw.below(trees)
            };
            map.extend(std::iter::repeat_n(tree, 1 + draw.below(1 + case % 90)));
        }
        map.truncate(types * LITERAL_CONTEXTS);
        let Some(form) = ContextMap::cheapest(Log::table(), &map, trees) else {
            panic!("a map of {trees} codes was not sent");
        };
        let mut sink = Sink::default();
        form.write(&mut sink);
        sink.align();
        let limits = Limits::new(0);
        let read = Decoder::new(&sink.out, &limits, false).read_context_map(map.len(), trees);
        let read: Vec<usize> = match read {
            Ok(read) => read.into_iter().map(usize::from).collect(),
            Err(error) => panic!("case {case}: {error}"),
        };
        assert_eq!(read, map, "case {case}, {trees} codes");
    }
}

/// **Every distance reads back under all of the alphabet's parameters** (§4),
/// up to the farthest a dictionary word is numbered at.
#[test]
fn distances_read_back() {
    let farthest = (4 << 20) + (121 << 11);
    let powers = (4..23).flat_map(|bit| (1u32 << bit) - 3..(1 << bit) + 3);
    let all: Vec<u32> = (1..600).chain(powers).chain([farthest]).collect();
    for postfix in 0..4 {
        for direct in (0..16).map(|direct| direct << postfix) {
            let distances = Distances { postfix, direct };
            for &distance in &all {
                let (symbol, (value, count)) = distances.long(distance);
                assert!((16..distances.alphabet()).contains(&symbol));
                let mut sink = Sink::default();
                sink.put(value, count);
                sink.align();
                let read = distance_from_symbol(
                    &mut Reader::new(&sink.out),
                    &[4, 11, 15, 16],
                    symbol,
                    postfix,
                    direct,
                    24,
                );
                assert_eq!(read, Ok(i64::from(distance)), "{distances:?}");
            }
        }
    }
}

/// **The ring stands for what the format says it does** after a copy, after a
/// repeat of the last distance and after a dictionary word (§4).
#[test]
fn the_ring_takes_new_distances_alone() {
    let ring = Ring::START;
    assert_eq!(
        (0..16).map(|code| ring.distance(code)).collect::<Vec<_>>(),
        [4, 11, 15, 16, 3, 5, 2, 6, 1, 7, 10, 12, 9, 13, 8, 14].map(Some)
    );
    assert_eq!(Ring([1, 2, 3, 4]).distance(4), None, "one less than one");
    let copied = |distance, code| Copied::back(5, distance, code);
    assert_eq!(ring.after(&copied(99, None)).0, [99, 4, 11, 15]);
    assert_eq!(ring.after(&copied(11, Some(1))).0, [11, 4, 11, 15]);
    assert_eq!(ring.after(&copied(4, Some(0))).0, ring.0);
    let word = Copied {
        dictionary: true,
        ..copied(99, None)
    };
    assert_eq!(ring.after(&word).0, ring.0);
}

/// **Every pair of length codes has the symbol that stands for it** (§5), and
/// every length the code whose extra bits reach it.
#[test]
fn commands_have_their_symbols() {
    for insert in 0..24 {
        for copy in 0..24 {
            for repeats in [false, true] {
                if repeats && !implied(insert, copy) {
                    continue;
                }
                let symbol = command_symbol(insert, copy, repeats);
                let (insert_from, copy_from, implicit) = INSERT_AND_COPY[symbol / 64];
                assert_eq!(implicit, repeats);
                assert_eq!(usize::from(insert_from) + symbol / 8 % 8, insert);
                assert_eq!(usize::from(copy_from) + symbol % 8, copy);
            }
        }
    }
    for (table, least) in [(&INSERT_LENGTHS, 0), (&COPY_LENGTHS, 2)] {
        for length in least..30_000 {
            let (code, (value, count)) = length_code(table, length);
            let (extra, first) = table[code];
            assert_eq!(count, extra);
            assert!(value < 1 << count);
            assert_eq!(first + value, length);
        }
    }
}

/// **The dictionary's words are found under every transform that leaves a
/// word its beginning**, and everything found is what stands there.
#[test]
fn dictionary_words_are_found_transformed() {
    let reach = 1_000;
    let mut found = Vec::new();
    for (length, bits) in word_lengths() {
        let words = 1usize << bits;
        for number in (0..words).step_by(words / 16) {
            let word = word(length, number);
            for (transform, &(prefix, elementary, suffix)) in TRANSFORMS.iter().enumerate() {
                let text = apply_transform(word, transform);
                let mut ahead = text.clone();
                ahead.extend_from_slice(b"\x00\x01\x02\x03");
                Words::table().find(&ahead, reach, &mut found);
                for copied in &found {
                    let id = (copied.distance - reach - 1) as usize;
                    let length = copied.length as usize;
                    let number = id % (1 << NDBITS[length]);
                    let written = apply_transform(self::word(length, number), id >> NDBITS[length]);
                    assert_eq!(written.len(), copied.bytes as usize);
                    assert!(ahead.starts_with(&written));
                }
                // What is not looked for: a word less its first bytes, one cut
                // to less than a bucket's four, and a word made capitals that
                // has one already or has letters past ASCII.
                let kept = text.len() - prefix.len() - suffix.len();
                let (begins, letters) = match elementary {
                    1 => (&word[..1], &word[..1]),
                    2 => (&word[..MIN_DICT_WORD], word),
                    _ => (&word[..0], &word[..0]),
                };
                let looked_for = !(3..=11).contains(&elementary)
                    && kept >= MIN_DICT_WORD
                    && !begins.iter().any(u8::is_ascii_uppercase)
                    && letters.iter().all(|&byte| byte < 192);
                if looked_for {
                    assert!(
                        found
                            .last()
                            .is_some_and(|last| last.bytes as usize >= text.len()),
                        "{word:?} under transform {transform}"
                    );
                }
            }
        }
    }
}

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

/// The alphabet of all 256 bytes.
fn bytes() -> Alphabet {
    let every: Vec<u16> = (0..256).collect();
    Alphabet::new(Log::table(), &every, 256).0
}

/// **An alphabet's symbols that are never written cost what they cost**: a
/// histogram of those that are is priced as one of them all.
#[test]
fn symbols_never_written_are_priced() {
    let mut draw = Draw(5);
    for size in [26usize, 256, 704] {
        let written: Vec<u16> = (0..60).map(|_| draw.below(size) as u16).collect();
        let (alphabet, numbered) = Alphabet::new(Log::table(), &written, size);
        let mut whole = vec![0u32; size];
        let mut counts = vec![0u32; numbered.iter().max().map_or(0, |&n| usize::from(n) + 1)];
        for (&symbol, &number) in written.iter().zip(&numbered) {
            whole[usize::from(symbol)] += 1;
            counts[usize::from(number)] += 1;
        }
        let of = alphabet.histogram(counts);
        assert_eq!(alphabet.counts(&of), whole);
        assert_eq!(of.price, Log::table().alone(&whole));
    }
}

/// **Histograms merge where one code serves them all as well**, and past the
/// most codes there may be whatever it costs; one that counts nothing goes
/// with the one before it.
#[test]
fn like_histograms_share_a_code() {
    let alphabet = bytes();
    let of = |low: usize| {
        let mut counts = vec![0u32; 256];
        for (at, count) in counts[low..low + 40].iter_mut().enumerate() {
            *count = 100 + at as u32;
        }
        alphabet.histogram(counts)
    };
    let nothing = || alphabet.histogram(vec![0; 256]);
    let histograms = || vec![nothing(), of(0), of(90), nothing(), of(0), of(200), of(90)];
    let (places, clusters) = cluster(&alphabet, histograms(), 256);
    assert_eq!(places, [0, 0, 1, 1, 0, 2, 1]);
    assert_eq!(clusters.len(), 3);
    assert_eq!(clusters[0].counts[0], 200);
    let (places, clusters) = cluster(&alphabet, histograms(), 2);
    assert_eq!(clusters.len(), 2);
    assert!(places.iter().all(|&place| place < 2));
}

/// **Symbols that change are cut into blocks where they change**, and a kind
/// that comes back is the type it was.
#[test]
fn symbols_split_where_they_change() {
    let mut draw = Draw(77);
    let mut run = |low: usize, len: usize| -> Vec<u16> {
        (0..len).map(|_| (low + draw.below(30)) as u16).collect()
    };
    let symbols = [run(0, 4_096), run(100, 3_072), run(0, 5_120)].concat();
    let (alphabet, symbols) = Alphabet::new(Log::table(), &symbols, 256);
    let split = Split::new(&alphabet, &symbols);
    assert_eq!(split.types, 2);
    assert_eq!(split.blocks, [(0, 4_096), (1, 3_072), (0, 5_120)]);
    let mut blocks = Blocks::new(&split);
    let kinds: Vec<usize> = symbols
        .iter()
        .map(|_| {
            blocks.step();
            blocks.kind
        })
        .collect();
    assert_eq!(kinds[4_095..4_097], [0, 1]);
    assert_eq!(kinds.iter().sum::<usize>(), 3_072);
}

/// **Contexts have codes of their own where that saves**, and one code where
/// it does not.
#[test]
fn contexts_part_where_they_differ() {
    let alphabet = bytes();
    let mut slots = vec![vec![0u32; 256]; LITERAL_CONTEXTS];
    for (context, counts) in slots.iter_mut().enumerate() {
        let low = if context < 20 { 0 } else { 128 };
        counts[low..low + 16].fill(200);
    }
    let histograms = |slots: &[Vec<u32>]| -> Vec<Histogram> {
        slots
            .iter()
            .map(|counts| alphabet.histogram(counts.clone()))
            .collect()
    };
    let apart = Contexts::cheapest(&alphabet, &histograms(&slots), LITERAL_CONTEXTS);
    assert_eq!(apart.trees.len(), 2);
    assert!(apart.map[..20].iter().all(|&tree| tree == 0));
    assert!(apart.map[20..].iter().all(|&tree| tree == 1));
    slots.fill(vec![3; 256]);
    let whole = Contexts::cheapest(&alphabet, &histograms(&slots), LITERAL_CONTEXTS);
    assert_eq!(whole.trees.len(), 1);
}
