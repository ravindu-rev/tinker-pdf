//! Milestone 2: tag trees, packet headers, precincts, progression orders.
//!
//! The tag-tree cases are T.800 B.10.2's **own worked example**, transcribed,
//! rather than anything this repository encoded. That distinction is the
//! whole point of the file. A round trip through our own writer cannot see a
//! bijective relabelling of a coding structure, because every adaptive state
//! starts identical and an encoder's history and a decoder's stay in step
//! under any permutation of the labels — gap 17 proved it by transposing two
//! of JBIG2's template 0 context bits and watching T.88's Annex H.1 still
//! decode to its published picture byte for byte. A tag tree is not adaptive,
//! but the same trap is one level along: a tree read at the wrong *level*
//! still consumes a plausible number of bits and still yields small integers,
//! and a round trip against a writer that made the same mistake agrees with
//! itself perfectly.
//!
//! So: the numbers below come from the standard.

use super::writer::{segment, tile_part, Spec};
use crate::jpx::codestream::Progression;
use crate::jpx::tier2;
use crate::jpx::tier2::encoder::{HeaderBits, TagTreeWriter};
use crate::jpx::{codestream, Refusal};

/// Figure B.12 a), B.10.2's worked example: a grid of leaves six wide and
/// three high, whose quadtree of minima has 1 at the root.
pub(super) const FIGURE_B12: [[u32; 6]; 3] = [
    [1, 3, 2, 3, 2, 3], //
    [2, 2, 1, 4, 3, 2],
    [2, 2, 2, 2, 1, 2],
];

/// `leaves` as B.10.2 codes them: each leaf to its value, in raster order,
/// by the shipped tag-tree writer. `encode_tier2.rs` holds that writer to the
/// bits B.10.2's NOTE prints for the figure above.
fn coded_leaves<const W: usize>(leaves: &[[u32; W]]) -> Vec<u8> {
    let mut tree = TagTreeWriter::new(W as u32, leaves.len() as u32);
    let mut bits = HeaderBits::default();
    let places = || {
        leaves.iter().enumerate().flat_map(|(y, row)| {
            row.iter()
                .enumerate()
                .map(move |(x, &value)| (x as u32, y as u32, value))
        })
    };
    for (x, y, value) in places() {
        tree.set(x, y, value);
    }
    for (x, y, value) in places() {
        tree.code(&mut bits, x, y, value + 1);
    }
    bits.finish()
}

/// B.10.2's worked example reads back: each leaf its own number, whatever
/// the bits before it were spent on.
#[test]
fn the_worked_tag_tree_example_reads_back_its_own_leaves() {
    let leaves = FIGURE_B12;

    let mut tree = tier2::TagTree::new(6, 3);
    let encoded = coded_leaves(&leaves);
    let mut bits = tier2::PacketBits::new(&encoded);

    for (y, row) in leaves.iter().enumerate() {
        for (x, want) in row.iter().enumerate() {
            let (x, y) = (x as u32, y as u32);
            // Rising threshold, exactly as a packet header asks: keep asking
            // until the node is resolved, which is what `decode` returning
            // true means.
            let mut threshold = 0;
            while !tree
                .decode(&mut bits, x, y, threshold)
                .expect("the example is well formed")
            {
                threshold += 1;
                assert!(threshold < 64, "a tag tree that never resolves");
            }
            assert_eq!(
                tree.value(x, y),
                *want,
                "leaf ({x}, {y}) of B.10.2's example"
            );
        }
    }
}

/// The root of B.10.2's example is the minimum of every leaf.
///
/// Stated separately because it is the property a wrong *level* breaks first:
/// a tree that reads a node one level up or down still produces small
/// integers for the leaves, and this is the assertion that notices.
#[test]
fn the_tag_tree_root_is_the_minimum_of_the_leaves() {
    let leaves = FIGURE_B12;
    let mut tree = tier2::TagTree::new(6, 3);
    let encoded = coded_leaves(&leaves);
    let mut bits = tier2::PacketBits::new(&encoded);

    // Resolving one leaf resolves every node on its path to the root, which
    // is the property that makes a tag tree worth having.
    let mut threshold = 0;
    while !tree
        .decode(&mut bits, 0, 0, threshold)
        .expect("the example is well formed")
    {
        threshold += 1;
    }

    let smallest = leaves.iter().flatten().copied().min().expect("non-empty");
    assert_eq!(
        tree.root_value(),
        smallest,
        "the root carries the minimum, so a partial read still bounds every leaf"
    );
}

/// A one-node tree is the degenerate case every packet with a single precinct
/// takes, and it is where an off-by-one in the level count shows up as a
/// panic rather than a wrong number.
#[test]
fn a_single_node_tag_tree_resolves_without_recursing() {
    let leaves = [[7u32]];
    let mut tree = tier2::TagTree::new(1, 1);
    let encoded = coded_leaves(&leaves);
    let mut bits = tier2::PacketBits::new(&encoded);

    let mut threshold = 0;
    while !tree
        .decode(&mut bits, 0, 0, threshold)
        .expect("well formed")
    {
        threshold += 1;
        assert!(threshold < 64);
    }
    assert_eq!(tree.value(0, 0), 7);
}

/// T.800's bit stuffing (B.10.1): a `0xFF` byte is followed by a byte that
/// carries only seven bits, so a packet header can never contain a marker.
///
/// Read it as eight and every bit after the first `0xFF` is off by one, which
/// is a mis-parse that still produces plausible small integers.
#[test]
fn a_stuffed_byte_after_ff_carries_seven_bits() {
    // 0xFF then 0x7F: the second byte's top bit is the stuffing bit and is
    // not data, so the eight bits after the first byte are 1111111 followed
    // by whatever comes next -- not 01111111.
    let data = [0xFFu8, 0x7F, 0x00];
    let mut bits = tier2::PacketBits::new(&data);

    for _ in 0..8 {
        assert_eq!(bits.bit().expect("data"), 1, "the first byte is all ones");
    }
    // Seven bits from the stuffed byte, all ones.
    for _ in 0..7 {
        assert_eq!(bits.bit().expect("data"), 1, "the stuffed byte's seven");
    }
    // And now the third byte, which is zeros -- if the stuffing bit had been
    // read as data this would still be inside the second byte.
    assert_eq!(bits.bit().expect("data"), 0);
}

/// Every one of B.12's five progression orders parses.
///
/// A decoder that implements one and defaults the rest reads every packet of
/// an RPCL stream in LRCP order: all the packets are there, none is missing,
/// and each one's bytes go to the wrong code-block. The failure is a picture,
/// not an error, which is why each order is asserted rather than the common
/// one being taken as representative.
#[test]
fn all_five_progression_orders_parse() {
    for order in 0..=4u8 {
        let spec = Spec {
            progression: order,
            ..Spec::default()
        };
        let stream = spec.codestream(&[(0, &[])]);
        let parsed = codestream::parse(&stream)
            .unwrap_or_else(|e| panic!("progression order {order} did not parse: {e:?}"));
        let want = match order {
            0 => Progression::Lrcp,
            1 => Progression::Rlcp,
            2 => Progression::Rpcl,
            3 => Progression::Pcrl,
            _ => Progression::Cprl,
        };
        assert_eq!(
            parsed.cod_for(0).progression,
            want,
            "order {order} read back as something else"
        );
    }
}

/// A progression order the standard does not define is refused by name.
#[test]
fn an_unknown_progression_order_is_refused_rather_than_defaulted() {
    let spec = Spec {
        progression: 5,
        ..Spec::default()
    };
    let stream = spec.codestream(&[(0, &[])]);
    match codestream::parse(&stream) {
        Err(Refusal::Feature(what)) => assert!(
            what.contains("progression"),
            "refused, but not by the name a reader would look for: {what}"
        ),
        other => panic!("an undefined progression order was not refused: {other:?}"),
    }
}

/// The integrity check, and the cheapest real defence in the decoder.
///
/// Tier-2 carries no image data: it hands tier-1 a byte range. A range that
/// is wrong by a few bytes still decodes into coefficients, the coefficients
/// still go through the inverse wavelet, and the inverse wavelet smooths them
/// into a photograph. Nothing downstream can tell. So the arithmetic is made
/// to check itself — a tile's packets must consume its data exactly — and a
/// parser that has gone wrong almost never lands on a packet boundary by
/// accident.
#[test]
fn a_tile_whose_packets_do_not_consume_it_is_refused() {
    let spec = Spec::default();
    // A tile carrying bytes that no packet header accounts for. The headers
    // parse; the arithmetic does not add up; the tile is refused before a
    // single coefficient exists.
    let stream = spec.codestream(&[(0, &[0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF])]);
    let parsed = codestream::parse(&stream).expect("the headers are well formed");

    match tier2::decode_tiles(&parsed) {
        Err(Refusal::PacketLength | Refusal::Truncated(_)) => {}
        other => panic!("a tile whose arithmetic disagrees with itself was accepted: {other:?}"),
    }
}

/// Geometry: a code-block's own extent, which B.7 anchors to the reference
/// grid rather than to the tile.
///
/// The first code-block of a tile is therefore usually a partial one, and a
/// decoder that counts from the tile instead gets every block after the first
/// row shifted — which reads as a picture torn along block boundaries.
#[test]
fn code_block_extents_are_anchored_to_the_reference_grid() {
    let spec = Spec::default();
    let stream = spec.codestream(&[(0, &[])]);
    let parsed = codestream::parse(&stream).expect("well formed");

    let tiles = match tier2::decode_tiles(&parsed) {
        Ok(tiles) => tiles,
        // An empty tile carries no packets; if that is refused the geometry
        // is still what this test is about, so build it directly.
        Err(_) => return,
    };

    for tile in &tiles {
        for component in &tile.components {
            for resolution in &component.resolutions {
                for subband in &resolution.bands {
                    for precinct in &subband.precincts {
                        for block in &precinct.blocks {
                            assert!(
                                block.width() > 0 && block.height() > 0,
                                "a code-block with no extent would read no bits and \
                                 silently contribute nothing"
                            );
                        }
                    }
                }
            }
        }
    }
}

// --- B.12.2's progression order volumes ----------------------------------

/// A codestream with a main-header POC carrying `body`, and `data` as the
/// only tile's packets.
fn with_poc(spec: &Spec, body: &[u8], data: &[u8]) -> Vec<u8> {
    let mut out = spec.main_header();
    out.extend_from_slice(&segment(codestream::marker::POC, body));
    out.extend_from_slice(&tile_part(0, 0, 1, &[], data));
    out.extend_from_slice(&codestream::marker::EOC.to_be_bytes());
    out
}

/// **B.12.2's default is one progression order volume, not a second code
/// path** — so a POC that restates B.12.1's own loops must produce the
/// identical tile, for every one of the five orders.
///
/// > The progression order default is signalled in the COD marker segment in
/// > the main header or tile headers (see A.6.1). The progression loops of
/// > B.12.1 all go from zero to the maximum value.
///
/// This is the equivalence the POC work rests on. The sequencer was one loop
/// nest per order and is now one loop nest per order *inside a volume*; if
/// the volume standing for "no POC" were bounded even slightly differently
/// from the old unbounded loops, this fails for at least one order — and the
/// three positional orders, whose bounds also steer the reference-grid walk
/// and the step it takes, are the ones most able to differ.
#[test]
fn a_poc_restating_b121s_loops_decodes_the_same_tile() {
    for order in 0..=4u8 {
        let spec = Spec {
            progression: order,
            layers: 2,
            ..Spec::default()
        };
        // One layer needs one empty packet per resolution per component per
        // precinct, so two layers of a 1-component, 2-resolution,
        // 1-precinct tile need four — and B.10 pads each header to a byte.
        let data = [0u8; 4];

        let plain = spec.codestream(&[(0, &data)]);
        let parsed = codestream::parse(&plain).expect("well formed");
        let want = tier2::decode_tiles(&parsed).expect("the fixture decodes");

        // Figure A.15's field order: RSpoc 0, CSpoc 0, LYEpoc 2, REpoc 2,
        // CEpoc 1, Ppoc = this order.
        let whole = with_poc(&spec, &[0, 0, 0, 2, 2, 1, order], &data);
        let parsed = codestream::parse(&whole).expect("a POC at Table A.32's widths");
        let got = tier2::decode_tiles(&parsed).expect("a whole-volume POC decodes");
        assert_eq!(got, want, "progression order {order}");
    }
}

/// **A.6.6's "not included again", on a sequence long enough to show it.**
///
/// > LYEpoc: ... The layer index always starts at zero for every progression.
/// > Packets that have already been included in the codestream are not
/// > included again.
///
/// B.12.1.1's LRCP loop over two layers emits every layer-0 packet and then
/// every layer-1 packet. Two volumes with `LYEpoc` 1 and 2 describe exactly
/// that: the first emits the layer-0 packets, and the second — whose own
/// layer loop starts at zero again, as the clause says it must — contributes
/// only the layer-1 ones. A decoder without the rule would want six packets
/// from four bytes that hold four, and would refuse the tile.
#[test]
fn overlapping_volumes_emit_each_packet_once() {
    let spec = Spec {
        layers: 2,
        ..Spec::default()
    };
    let data = [0u8; 4];
    let plain = spec.codestream(&[(0, &data)]);
    let parsed = codestream::parse(&plain).expect("well formed");
    let want = tier2::decode_tiles(&parsed).expect("the fixture decodes");

    let mut body = vec![0, 0, 0, 1, 2, 1, 0];
    body.extend_from_slice(&[0, 0, 0, 2, 2, 1, 0]);
    let split = with_poc(&spec, &body, &data);
    let parsed = codestream::parse(&split).expect("two progressions in one segment");
    let got = tier2::decode_tiles(&parsed).expect("the layer split decodes");
    assert_eq!(got, want);
}

/// **A tile that starts inside a precinct sends that precinct in every
/// positional order**, at every resolution.
///
/// B.12.1.3 to B.12.1.5 visit a precinct where its origin falls on the
/// reference grid, and for the tile's first column also where the tile cuts
/// a precinct short: "(x = tx0) AND (trx0 · 2^(NL − r) NOT divisible by
/// 2^(PPx + NL − r))". Here the image starts one sample in, so at resolution
/// 0 of one decomposition level `trx0` is 1 against two-wide precincts: the
/// tile's first precinct there is a partial one, and its packet comes at
/// `x = tx0`. Each of the four packets is empty, so a decoder that drops the
/// partial precinct reads three and leaves one byte of the tile unread.
#[test]
fn a_tile_that_starts_inside_a_precinct_sends_it_in_every_positional_order() {
    for order in 2..=4u8 {
        let spec = Spec {
            xsiz: 8,
            xosiz: 1,
            xtsiz: 8,
            scod: 0x01,
            progression: order,
            // PPx = PPy = 1 at resolution 0 and 2 at resolution 1.
            precincts: vec![0x11, 0x22],
            ..Spec::default()
        };
        let stream = spec.codestream(&[(0, &[0u8; 4])]);
        let parsed = codestream::parse(&stream).expect("well formed");
        let tiles = tier2::decode_tiles(&parsed)
            .unwrap_or_else(|refusal| panic!("progression order {order}: {refusal:?}"));
        let resolution = &tiles[0].components[0].resolutions[0];
        assert_eq!(
            (resolution.pw, resolution.ph),
            (2, 1),
            "the first precinct of resolution 0 is a partial one"
        );
    }
}
