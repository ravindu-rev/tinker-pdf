//! The packet writer against what T.800 publishes for it.
//!
//! Annex B prints four things it has to write: a tag tree's code (B.10.2's
//! NOTE, on Figure B.12), a code-block's lengths over four layers (B.10.7.1's
//! NOTE 1), a precinct's packet header in each of two layers (Figure B.13 and
//! Table B.5), and, in J.10.3, the headers of J.10's two packets. The bits
//! come from the standard and so does everything put in. Then whatever the
//! writer writes the reader reads, over precincts, bands, code-blocks and
//! layers the standard prints nothing for.

use super::tier2::FIGURE_B12;
use super::writer::Spec;
use crate::jpx::codestream::parse;
use crate::jpx::encode::{sequence, Place};
use crate::jpx::tier2::encoder::{HeaderBits, PacketWriter, Share, TagTreeWriter};
use crate::jpx::tier2::{
    build_tile, decode_tiles, layout_cost_for_test, layout_for_test, partition_size, positions,
    Orientation,
};
use crate::jpx::{jpx_encode, JpxColour, JpxGrid, JpxOptions, JpxSource};

/// The bits `text` prints, its spaces dropped, packed into whole bytes from
/// the high end, the last filled with zeros. None of these examples assembles
/// a 0xFF, so there is no bit of B.10.1's to stuff, which this holds.
fn packed(text: &str) -> Vec<u8> {
    let bits: Vec<u8> = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            '0' => 0,
            '1' => 1,
            other => panic!("{other} is not a bit"),
        })
        .collect();
    let bytes: Vec<u8> = bits
        .chunks(8)
        .map(|byte| {
            let value = byte.iter().fold(0u8, |v, &bit| v << 1 | bit);
            value << (8 - byte.len())
        })
        .collect();
    assert!(!bytes.contains(&0xFF), "{text} would be stuffed");
    bytes
}

/// **J.10's two packet headers**, Tables J.20 and J.21, from what J.10.3 says
/// they carry: one code-block of sixteen passes and three zero bit-planes in
/// six bytes, and one of seven passes and seven zero bit-planes in three.
#[test]
fn j10s_packet_headers_are_tables_j20_and_j21s_bytes() {
    let first = [0x01, 0x8F, 0x0D, 0xC8, 0x75, 0x5D];
    let mut out = Vec::new();
    // Resolution 0: the LL band, one code-block.
    PacketWriter::new(&[(1, 1)], &[3]).write(
        0,
        &[Share {
            passes: 16,
            bytes: &first,
        }],
        &mut out,
    );
    assert_eq!(out[..3], [0xC7, 0xD4, 0x0C], "Table J.20");
    assert_eq!(out[3..], first, "and the body after it");

    // Resolution 1: HL and HH hold nothing, the image being one sample wide,
    // and say nothing.
    let second = [0x0F, 0xB1, 0x76];
    let mut out = Vec::new();
    PacketWriter::new(&[(0, 0), (1, 1), (0, 0)], &[7]).write(
        0,
        &[Share {
            passes: 7,
            bytes: &second,
        }],
        &mut out,
    );
    assert_eq!(out[..4], [0xC0, 0x7C, 0x21, 0x80], "Table J.21");
    assert_eq!(out[4..], second, "and the body after it");
}

/// **B.10.7.1's NOTE 1**: "say that in successive layers a code-block has 6
/// bytes, 31 bytes, 44 bytes and 134 bytes respectively. Further assume that
/// the number of coding passes is 1, 9, 2 and 5. The code for each would be
/// 0 110 ..., 0011111 ..., 11 0 101100 ..., and 1 0 10000110".
#[test]
fn b10_7_1s_four_layers_are_the_printed_bits() {
    let layers = [
        (6, 1, "0 110"),
        (31, 9, "0 011111"),
        (44, 2, "11 0 101100"),
        (134, 5, "1 0 10000110"),
    ];
    // `Lblock` is the code-block's and lasts from layer to layer, so the four
    // are one string.
    let mut bits = HeaderBits::default();
    let mut lblock = 3;
    for (length, passes, _) in layers {
        bits.length(&mut lblock, passes, length);
    }
    let printed: String = layers.iter().map(|layer| layer.2).collect();
    assert_eq!(bits.finish(), packed(&printed));
    assert_eq!(
        lblock, 6,
        "two steps in the third layer and one in the last"
    );
}

/// **B.10.2's NOTE**, on Figure B.12: "the coding for the number at q3(0, 0)
/// would be 01111 ... Thus, the bits coded are 001 ... the code bits for
/// q3(2, 0) will be 101. ... This process continues for the entire array".
#[test]
fn b10_2s_worked_tag_tree_is_the_printed_bit_string() {
    let mut tree = TagTreeWriter::new(6, 3);
    for (y, row) in (0u32..).zip(FIGURE_B12) {
        for (x, value) in (0u32..).zip(row) {
            tree.set(x, y, value);
        }
    }
    let mut bits = HeaderBits::default();
    for (x, value) in (0u32..).zip(&FIGURE_B12[0][..3]) {
        tree.code(&mut bits, x, 0, value + 1);
    }
    assert_eq!(bits.finish(), packed("01111 001 101"));
}

/// **Table B.5**, "Example packet header bit stream", from Figure B.13's
/// "information known to the encoder": one sub-band of three code-blocks by
/// two, over its first two layers. Every row of the table is here in order.
///
/// One row is the standard's own choice and not the least: it raises
/// code-block (1, 0)'s `Lblock` by one to say four bytes in five bits, and
/// notes "while this is a legitimate entry, it is not minimal in code
/// length". This writer takes the fewest steps, as J.10's encoder did, so
/// those two rows, `10` and `00100`, are `0` and `0100` here.
#[test]
fn table_b_5s_two_layers_are_the_printed_bits() {
    /// `passes` of a layer in a body of `length` bytes.
    fn share(passes: u32, length: usize) -> Share<'static> {
        Share {
            passes,
            bytes: &[0xA5; 16][..length],
        }
    }
    let out_of_it = Share::default();
    // Figure B.13's zero bit-planes.
    let mut precinct = PacketWriter::new(&[(3, 2)], &[3, 4, 7, 3, 3, 6]);

    let mut layer = Vec::new();
    let shares = [
        share(3, 4),
        share(2, 4),
        out_of_it,
        out_of_it,
        out_of_it,
        out_of_it,
    ];
    precinct.write(0, &shares, &mut layer);
    let printed = packed(
        "1 \
         111 000111 1100 0 0100 \
         1 01 10 0 0100 \
         0 \
         0 \
         0",
    );
    assert_eq!(layer[..printed.len()], printed, "layer 0");
    assert_eq!(layer.len(), printed.len() + 4 + 4, "and its body");

    let mut layer = Vec::new();
    let shares = [
        share(3, 10),
        out_of_it,
        out_of_it,
        out_of_it,
        share(1, 1),
        share(1, 2),
    ];
    precinct.write(1, &shares, &mut layer);
    let printed = packed(
        "1 \
         1 1100 0 1010 \
         0 \
         10 \
         0 \
         1 1 0 0 001 \
         1 00011 0 0 010",
    );
    assert_eq!(layer[..printed.len()], printed, "layer 1");
    assert_eq!(layer.len(), printed.len() + 10 + 1 + 2, "and its body");
}

/// Table B.4's codewords, a row at a time, at the ends of each.
#[test]
fn table_b_4s_codewords_entry_by_entry() {
    for (passes, codeword) in [
        (1, "0"),
        (2, "10"),
        (3, "1100"),
        (4, "1101"),
        (5, "1110"),
        (6, "1111 0000 0"),
        (36, "1111 1111 0"),
        (37, "1111 1111 1000 0000"),
        (164, "1111 1111 1111 1111"),
    ] {
        let mut bits = HeaderBits::default();
        // A zero before it, so that no codeword is a byte of ones and none is
        // stuffed: what is asked is the codeword.
        bits.bit(false);
        bits.pass_count(passes);
        let got = bits.finish();
        let want: Vec<u8> = format!("0{codeword}")
            .chars()
            .filter(|c| !c.is_whitespace())
            .map(|c| c as u8 - b'0')
            .collect();
        // The last of the table's codewords assembles a 0xFF and is stuffed,
        // so it is read back bit by bit through the reader's own rule.
        let mut reader = crate::jpx::tier2::PacketBits::new(&got);
        for (k, bit) in want.iter().enumerate() {
            assert_eq!(
                reader.bit().expect("the codeword"),
                *bit,
                "{passes} passes: bit {k}"
            );
        }
    }
}

/// B.10.1's end of a header: "The last byte in the packet header shall not be
/// an 0xFF value (thus the single zero bit stuffed after a byte with 0xFF must
/// be included even if the 0xFF would otherwise have been the last byte)."
#[test]
fn a_header_never_ends_on_ff_and_stuffs_the_byte_after_one() {
    let of = |ones: u32| {
        let mut bits = HeaderBits::default();
        for _ in 0..ones {
            bits.bit(true);
        }
        bits.finish()
    };
    assert_eq!(of(7), [0xFE]);
    assert_eq!(
        of(8),
        [0xFF, 0x00],
        "the stuffed byte is there all the same"
    );
    assert_eq!(
        of(9),
        [0xFF, 0x40],
        "seven bits, the first of them the ninth"
    );
    assert_eq!(of(15), [0xFF, 0x7F]);
    assert_eq!(of(16), [0xFF, 0x7F, 0x80], "and eight again after it");
}

/// **Every packet written reads back**, through `tier2`'s own reader, as what
/// was put into it: each code-block's zero bit-planes, passes and bytes, over
/// two components, three resolutions, several precincts of several
/// code-blocks, and seven layers that some code-blocks join late, skip, or
/// never join, and that leave whole packets empty.
///
/// The reader refuses a tile whose packets do not end where its data does, so
/// a header a bit too long or too short does not reach the comparison.
#[test]
fn every_written_packet_reads_back_through_the_packet_reader() {
    fn next(seed: &mut u64) -> u32 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        (*seed >> 32) as u32
    }
    const LAYERS: u16 = 7;
    let mut seed = 0x5041_434B_4554_5321;
    let mut stuffed = false;
    for round in 0..40 {
        let spec = Spec {
            xsiz: 83,
            ysiz: 61,
            xosiz: round % 5,
            yosiz: round % 3,
            xtsiz: 83,
            ytsiz: 61,
            components: vec![(8, false, 1, 1), (8, false, 2, 1)],
            // Precincts named, so that a precinct holds several code-blocks
            // and a resolution several precincts.
            scod: 1,
            precincts: vec![0x33, 0x44, 0x45],
            progression: (round % 5) as u8,
            layers: LAYERS,
            levels: 2,
            xcb: 0,
            ycb: 1,
            ..Spec::default()
        };
        let headers = spec.codestream(&[]);
        let stream = parse(&headers).expect("the headers parse");
        let (mut tile, order) = layout_for_test(&stream, 0).expect("the tile lays out");

        // What each code-block is to carry: its zero bit-planes, and a share
        // of each layer.
        struct Planned {
            packets: PacketWriter,
            shares: Vec<[(u32, Vec<u8>); LAYERS as usize]>,
        }
        let mut planned: Vec<Vec<Vec<Planned>>> = Vec::new();
        for component in &mut tile.components {
            let mut by_resolution = Vec::new();
            for resolution in &mut component.resolutions {
                let mut by_precinct = Vec::new();
                for p in 0..(resolution.pw * resolution.ph) as usize {
                    let (mut grids, mut zero_planes, mut shares) = (vec![], vec![], vec![]);
                    // A precinct in four puts nothing into any layer.
                    let silent = next(&mut seed) % 4 == 0;
                    for band in &mut resolution.bands {
                        let precinct = &mut band.precincts[p];
                        grids.push((precinct.w, precinct.h));
                        for block in &mut precinct.blocks {
                            let zero = next(&mut seed) % 12;
                            zero_planes.push(zero);
                            let joins = next(&mut seed) % u32::from(LAYERS + 3);
                            let share = std::array::from_fn(|layer| {
                                if silent || (layer as u32) < joins || next(&mut seed) % 3 == 0 {
                                    return (0, Vec::new());
                                }
                                let passes = 1 + next(&mut seed) % 12;
                                // Mostly short, some past every width the
                                // passes and `Lblock` start with, some none.
                                let length = match next(&mut seed) % 8 {
                                    0 => 0,
                                    1 => next(&mut seed) % 5000,
                                    _ => next(&mut seed) % 40,
                                };
                                let bytes = (0..length).map(|_| next(&mut seed) as u8).collect();
                                (passes, bytes)
                            });
                            // The tile read back is compared with this one.
                            block.passes = share.iter().map(|s| s.0).sum();
                            block.zero_planes = if block.passes > 0 { zero as u8 } else { 0 };
                            shares.push(share);
                        }
                    }
                    by_precinct.push(Planned {
                        packets: PacketWriter::new(&grids, &zero_planes),
                        shares,
                    });
                }
                by_resolution.push(by_precinct);
            }
            planned.push(by_resolution);
        }

        let mut data = Vec::new();
        for (layer, r, c, p) in order {
            let at = &mut planned[usize::from(c)][usize::from(r)][p as usize];
            let shares: Vec<Share<'_>> = at
                .shares
                .iter()
                .map(|layers| {
                    let (passes, bytes) = &layers[usize::from(layer)];
                    Share {
                        passes: *passes,
                        bytes,
                    }
                })
                .collect();
            let from = data.len();
            at.packets.write(layer, &shares, &mut data);
            let body: usize = shares.iter().map(|share| share.bytes.len()).sum();
            stuffed |= data[from..data.len() - body].contains(&0xFF);
        }

        let whole = spec.codestream(&[(0, &data)]);
        let read = decode_tiles(&parse(&whole).expect("it parses"))
            .unwrap_or_else(|e| panic!("round {round}: the packets do not read: {e:?}"));
        for (c, component) in read[0].components.iter().enumerate() {
            for (r, resolution) in component.resolutions.iter().enumerate() {
                for (p, at) in planned[c][r].iter().enumerate() {
                    let blocks = resolution.bands.iter().flat_map(|b| &b.precincts[p].blocks);
                    let wanted = tile.components[c].resolutions[r]
                        .bands
                        .iter()
                        .flat_map(|b| &b.precincts[p].blocks);
                    for ((got, want), layers) in blocks.zip(wanted).zip(&at.shares) {
                        assert_eq!(
                            (got.passes, got.zero_planes),
                            (want.passes, want.zero_planes),
                            "round {round}: component {c}, resolution {r}, precinct {p}"
                        );
                        let sent: Vec<u8> = layers.iter().flat_map(|s| s.1.clone()).collect();
                        let read: Vec<u8> =
                            got.segments.iter().flat_map(|s| s.bytes.clone()).collect();
                        assert!(read == sent, "round {round}: the bytes");
                    }
                }
            }
        }
    }
    assert!(stuffed, "no header was long enough to need stuffing");
}

/// One axis of a sub-band's partition worked by hand: for each precinct along
/// it, where that precinct's code-blocks begin and end. A precinct the band has
/// nothing in has none.
type Axis = &'static [&'static [(u32, u32)]];

/// One sub-band: the axis across and the axis down.
type Partition = (Orientation, Axis, Axis);

/// A tile-component and its partition, worked from the equations by hand.
struct Worked {
    /// `(tcx0, tcy0)` and `(tcx1, tcy1)`.
    from: (u32, u32),
    to: (u32, u32),
    /// `PPx` and `PPy` a resolution, the lowest first.
    precincts: &'static [(u8, u8)],
    /// `xcb` and `ycb`.
    code_block: (u8, u8),
    resolutions: &'static [&'static [Partition]],
}

use Orientation::{Hh, Hl, Lh, Ll};

const WORKED: [Worked; 3] = [
    // One level from the origin. Resolution 0 is ceil(13/2) by ceil(9/2), 7 by
    // 5, in precincts of 4 by 2, whose height (B-18) cuts a code-block of 4 to.
    // Resolution 1 is 13 by 9 in precincts of 8 by 4, which are 4 by 2 of each
    // sub-band (B.7); (B-15) makes HL 6 by 5, LH 7 by 4 and HH 6 by 4, so the
    // third row of precincts holds HL's fifth row and nothing of the others.
    Worked {
        from: (0, 0),
        to: (13, 9),
        precincts: &[(2, 1), (3, 2)],
        code_block: (2, 2),
        resolutions: &[
            &[(
                Ll,
                &[&[(0, 4)], &[(4, 7)]],
                &[&[(0, 2)], &[(2, 4)], &[(4, 5)]],
            )],
            &[
                (
                    Hl,
                    &[&[(0, 4)], &[(4, 6)]],
                    &[&[(0, 2)], &[(2, 4)], &[(4, 5)]],
                ),
                (Lh, &[&[(0, 4)], &[(4, 7)]], &[&[(0, 2)], &[(2, 4)], &[]]),
                (Hh, &[&[(0, 4)], &[(4, 6)]], &[&[(0, 2)], &[(2, 4)], &[]]),
            ],
        ],
    },
    // Two levels from (5, 3), odd both ways. (B-14): resolution 0 is 2 to 5 by
    // 1 to 4, resolution 1 is 3 to 9 by 2 to 7. The precinct grids start at the
    // origin and not at the tile (B.6), so each first precinct is what is left
    // of one. (B-15) puts HL2 on 1 to 4 by 1 to 4, LH2 on 2 to 5 by 1 to 3, HH2
    // on 1 to 4 by 1 to 3; resolution 1's three precincts across are 0 to 2, 2
    // to 4 and 4 to 6 of each, so HL2 and HH2 have nothing in the last and LH2
    // nothing in the first.
    Worked {
        from: (5, 3),
        to: (18, 14),
        precincts: &[(1, 1), (2, 2), (3, 3)],
        code_block: (2, 2),
        resolutions: &[
            &[(Ll, &[&[(2, 4)], &[(4, 5)]], &[&[(1, 2)], &[(2, 4)]])],
            &[
                (Hl, &[&[(1, 2)], &[(2, 4)], &[]], &[&[(1, 2)], &[(2, 4)]]),
                (Lh, &[&[], &[(2, 4)], &[(4, 5)]], &[&[(1, 2)], &[(2, 3)]]),
                (Hh, &[&[(1, 2)], &[(2, 4)], &[]], &[&[(1, 2)], &[(2, 3)]]),
            ],
            &[
                (
                    Hl,
                    &[&[(2, 4)], &[(4, 8)], &[(8, 9)]],
                    &[&[(2, 4)], &[(4, 7)]],
                ),
                (
                    Lh,
                    &[&[(3, 4)], &[(4, 8)], &[(8, 9)]],
                    &[&[(1, 4)], &[(4, 7)]],
                ),
                (
                    Hh,
                    &[&[(2, 4)], &[(4, 8)], &[(8, 9)]],
                    &[&[(1, 4)], &[(4, 7)]],
                ),
            ],
        ],
    },
    // One level from (7, 10), in precincts of several code-blocks 4 wide and 8
    // high. Resolution 0 is 4 to 20 by 5 to 15 in precincts of 8 by 16, so
    // three across and one down, the code-blocks' own grid cutting the first
    // from 4 and the rows at 8. Resolution 1 is 7 to 40 by 10 to 29 in
    // precincts of 32 by 16, two by two, each 16 by 8 of a sub-band: HL is 3 to
    // 20 by 5 to 15, LH 4 to 20 by 5 to 14, HH 3 to 20 by 5 to 14.
    Worked {
        from: (7, 10),
        to: (40, 29),
        precincts: &[(3, 4), (5, 4)],
        code_block: (2, 3),
        resolutions: &[
            &[(
                Ll,
                &[&[(4, 8)], &[(8, 12), (12, 16)], &[(16, 20)]],
                &[&[(5, 8), (8, 15)]],
            )],
            &[
                (
                    Hl,
                    &[&[(3, 4), (4, 8), (8, 12), (12, 16)], &[(16, 20)]],
                    &[&[(5, 8)], &[(8, 15)]],
                ),
                (
                    Lh,
                    &[&[(4, 8), (8, 12), (12, 16)], &[(16, 20)]],
                    &[&[(5, 8)], &[(8, 14)]],
                ),
                (
                    Hh,
                    &[&[(3, 4), (4, 8), (8, 12), (12, 16)], &[(16, 20)]],
                    &[&[(5, 8)], &[(8, 14)]],
                ),
            ],
        ],
    },
];

/// **The precincts and code-blocks the encoder codes are the ones (B-14) to
/// (B-18) give**, worked by hand for three tile-components.
///
/// The encoder lays a tile out with the reader's own geometry, so nothing a
/// round trip does can see it wrong, and the committed reference decodes are
/// all of the default precinct. The samples are sixteen bits of noise, which
/// leaves no code-block of even one coefficient without something to code, so
/// one the encoder coded comes back with passes in it: what is compared is what
/// the codestream carries.
#[test]
fn the_written_precincts_are_b_6_and_b_7s_equations() {
    let mut seed = 0x4259_5F48_414E_4421u64;
    for worked in &WORKED {
        let (width, height) = (worked.to.0 - worked.from.0, worked.to.1 - worked.from.1);
        let data: Vec<u8> = (0..2 * width * height)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                (seed >> 32) as u8
            })
            .collect();
        let codestream = jpx_encode(
            &JpxSource {
                width,
                height,
                components: 1,
                precision: 16,
                signed: false,
                colour: JpxColour::Unstated,
                stride: 2 * width as usize,
                data: &data,
            },
            &JpxOptions {
                levels: worked.resolutions.len() as u8 - 1,
                code_block: worked.code_block,
                precincts: worked.precincts.to_vec(),
                grid: JpxGrid {
                    image_offset: worked.from,
                    ..JpxGrid::default()
                },
                ..JpxOptions::default()
            },
        )
        .expect("it encodes");
        let stream = parse(&codestream).expect("it parses");
        assert_eq!(stream.cod.style.precincts, worked.precincts);
        let tiles = decode_tiles(&stream).expect("its packets read");
        let resolutions = &tiles[0].components[0].resolutions;
        assert_eq!(resolutions.len(), worked.resolutions.len());

        for (r, (resolution, bands)) in resolutions.iter().zip(worked.resolutions).enumerate() {
            assert_eq!(resolution.bands.len(), bands.len());
            for (band, (orientation, across, down)) in resolution.bands.iter().zip(*bands) {
                let what = format!("{:?}, resolution {r}, {orientation:?}", worked.from);
                assert_eq!(band.orientation, *orientation, "{what}");
                assert_eq!(
                    (resolution.pw as usize, resolution.ph as usize),
                    (across.len(), down.len()),
                    "{what}: precincts across and down"
                );
                assert_eq!(band.precincts.len(), across.len() * down.len());
                for (p, precinct) in band.precincts.iter().enumerate() {
                    let (columns, rows) = (across[p % across.len()], down[p / across.len()]);
                    let got: Vec<_> = precinct
                        .blocks
                        .iter()
                        .map(|b| (b.x0, b.y0, b.x1, b.y1))
                        .collect();
                    let want: Vec<_> = rows
                        .iter()
                        .flat_map(|&(y0, y1)| columns.iter().map(move |&(x0, x1)| (x0, y0, x1, y1)))
                        .collect();
                    assert_eq!(got, want, "{what}, precinct {p}");
                    assert!(
                        precinct.blocks.iter().all(|b| b.passes > 0),
                        "{what}, precinct {p}: a code-block of noise with no passes"
                    );
                }
            }
        }
    }
}

/// **The order the encoder writes packets in is the one the reader reads them
/// in**, for each of Table A.16's five over tiles of several components,
/// resolutions, precincts and layers, at an origin and off it.
///
/// The encoder sorts precincts by where they stand and the reader walks the
/// reference grid for them (`tier2::packet_order`), so the two were written
/// apart. The second set of separations is not of powers of two and so not in
/// the two orders that need them to be (B.12.1.3, B.12.1.4).
#[test]
fn the_written_packet_sequence_is_the_one_packet_order_reads() {
    let mut compared = 0;
    let mut orders = std::collections::BTreeSet::new();
    let binary = vec![(8, false, 1, 1), (8, false, 2, 1), (8, false, 4, 2)];
    let other = vec![(8, false, 1, 1), (8, false, 3, 1), (8, false, 5, 6)];
    let offsets = [(0, 0, 0, 0), (5, 3, 1, 2), (30, 17, 9, 17)];
    let partitions = [
        [0x15, 0x22, 0x43, 0x44],
        [0x33, 0x33, 0x33, 0x33],
        [0xFF, 0x4F, 0xF2, 0x55],
    ];
    for (components, progressions) in [(&binary, &[0u8, 1, 2, 3, 4][..]), (&other, &[0, 1, 4])] {
        for (&progression, (xosiz, yosiz, xtosiz, ytosiz)) in progressions
            .iter()
            .flat_map(|p| offsets.map(|offset| (p, offset)))
        {
            for precincts in partitions {
                let spec = Spec {
                    xsiz: 150,
                    ysiz: 121,
                    xosiz,
                    yosiz,
                    xtsiz: 71,
                    ytsiz: 52,
                    xtosiz,
                    ytosiz,
                    components: components.clone(),
                    scod: 1,
                    precincts: precincts.to_vec(),
                    progression,
                    layers: 3,
                    levels: 3,
                    ..Spec::default()
                };
                let headers = spec.codestream(&[]);
                let stream = parse(&headers).expect("the headers parse");
                for t in 0..stream.siz.tiles_x * stream.siz.tiles_y {
                    let (tile, read) = layout_for_test(&stream, t).expect("it lays out");
                    let mut places = Vec::new();
                    for (c, component) in tile.components.iter().enumerate() {
                        for (r, resolution) in component.resolutions.iter().enumerate() {
                            places.extend(
                                (0..resolution.pw * resolution.ph)
                                    .map(|p| Place::new(&stream.siz, t, (c, r), 3, resolution, p)),
                            );
                        }
                    }
                    let written: Vec<_> = sequence(stream.cod.progression, 3, &places)
                        .into_iter()
                        .map(|(layer, p)| {
                            let at = &places[p];
                            (layer, at.resolution, at.component, at.index)
                        })
                        .collect();
                    assert_eq!(written, read, "tile {t} of {spec:?}");
                    compared += written.len();
                    if (t, xosiz) == (0, 0) && components == &binary {
                        orders.insert(written);
                    }
                }
            }
        }
    }
    assert!(compared > 20_000, "only {compared} packets compared");
    assert_eq!(
        orders.len(),
        5 * 3,
        "each order its own over each partition"
    );
}

/// A partition is counted as it is laid out: `partition_size` is what the
/// geometry charges its budget for every precinct and code-block it builds,
/// over tiles, subsampled components, precincts named and not, and
/// code-blocks of every shape, some larger than their precinct. And with a
/// packet for each layer of each precinct and `positions` for the walk, it is
/// what the reader's whole layout costs in each progression order.
#[test]
fn a_partition_is_counted_as_it_is_laid_out() {
    let mut blocks = 0;
    for (k, precincts) in [
        None,
        Some(vec![0x00, 0x11, 0x32, 0x57]),
        Some(vec![0x53, 0x26, 0x66, 0x44]),
    ]
    .into_iter()
    .enumerate()
    {
        for (xcb, ycb) in [(0, 0), (1, 3), (4, 4), (8, 0)] {
            for (xosiz, yosiz) in [(0, 0), (5, 3), (17, 40)] {
                let spec = Spec {
                    xsiz: 150,
                    ysiz: 121,
                    xosiz,
                    yosiz,
                    xtsiz: 64,
                    ytsiz: 47,
                    components: vec![(8, false, 1, 1), (8, false, 2, 1), (8, false, 3, 2)],
                    scod: u8::from(precincts.is_some()),
                    precincts: precincts.clone().unwrap_or_default(),
                    levels: 3,
                    xcb,
                    ycb,
                    ..Spec::default()
                };
                let headers = spec.codestream(&[]);
                let stream = parse(&headers).expect("the headers parse");
                for t in 0..stream.siz.tiles_x * stream.siz.tiles_y {
                    let (precincts, code_blocks) = partition_size(&stream, t);
                    for progression in 0..=4 {
                        let headers = Spec {
                            progression,
                            layers: 3,
                            ..spec.clone()
                        }
                        .codestream(&[]);
                        let stream = parse(&headers).expect("the headers parse");
                        assert_eq!(
                            layout_cost_for_test(&stream, t),
                            4 * precincts + code_blocks + positions(&stream, t),
                            "precincts {k}, order {progression}, ({xosiz}, {yosiz}), tile {t}"
                        );
                    }
                    const BUDGET: u64 = 1 << 20;
                    let mut budget = BUDGET;
                    build_tile(&stream, t, t as u16, &mut budget).expect("the tile lays out");
                    assert_eq!(
                        precincts + code_blocks,
                        BUDGET - budget,
                        "precincts {k}, code-blocks {xcb}x{ycb}, ({xosiz}, {yosiz}), tile {t}"
                    );
                    blocks += BUDGET - budget;
                }
            }
        }
    }
    assert!(blocks > 10_000, "only {blocks} counted");
}
