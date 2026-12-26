//! The palette segment and T.45's runs, held to the text that has them. The
//! regions that are in the colours are in the page's own tests.

use super::*;

/// **T.45's Appendix I**, the one codestream that is published: ten colours of
/// three components, in four runs, the third of which is written the long way.
#[test]
fn t_45_s_published_codestream_reads_to_its_colours() {
    let published = [
        0x03, 0x01, 0x00, 0x00, 0x00, 0x0A, 0x03, 0xFF, 0xFF, 0xFF, 0x02, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x01, 0xFF, 0xFF, 0xFF, 0x04, 0x80, 0x80, 0x00,
    ];
    let mut runs = RunLengths::read(&published).expect("a header");
    assert_eq!(
        (runs.components, runs.component_bytes, runs.left),
        (3, 1, 10)
    );
    let mut colours = Vec::new();
    while let Some((length, value)) = runs.run() {
        colours.extend(vec![value.to_vec(); length as usize]);
    }
    assert_eq!(runs.left, 0);
    let (white, black, olive) = ([255u8; 3], [0u8; 3], [128u8, 128, 0]);
    let expect = [
        white, white, white, black, black, white, olive, olive, olive, olive,
    ];
    assert_eq!(colours, expect);
}

/// 2.1.2's two examples of a run's length, a run of none, and a value of more
/// than one byte; and runs that do not come to NVALS leave what they lack.
#[test]
fn a_run_is_of_one_octet_or_of_three() {
    let stream = |components: u8, bytes: u8, count: u32, runs: &[u8]| {
        [&[components, bytes][..], &count.to_be_bytes(), runs].concat()
    };
    let read = |stream: &[u8]| {
        let mut runs = RunLengths::read(stream).expect("a header");
        let mut out = Vec::new();
        while let Some((length, value)) = runs.run() {
            out.push((length, value.to_vec()));
        }
        (out, runs.left)
    };
    let long = stream(1, 2, 265, &[5, 1, 2, 0, 1, 4, 3, 4]);
    assert_eq!(read(&long), (vec![(5, vec![1, 2]), (260, vec![3, 4])], 0));
    let none = stream(1, 1, 3, &[0, 0, 0, 9, 3, 7]);
    assert_eq!(read(&none), (vec![(0, vec![9]), (3, vec![7])], 0));
    // Short of the count, past it, and cut in a value or in a length.
    assert_eq!(read(&stream(1, 1, 4, &[3, 7])).1, 1);
    assert_eq!(read(&stream(1, 1, 2, &[3, 7])).1, 2);
    assert_eq!(read(&stream(3, 1, 2, &[2, 7, 7])).1, 2);
    assert_eq!(read(&stream(1, 1, 2, &[0, 0])).1, 2);
    assert!(RunLengths::read(&[1, 1, 0, 0]).is_none());
}

/// **The thirty-two colours are Table AMD3-3's**, whose decimal column is
/// transcribed here and whose hexadecimal one is what the decoder has: the two
/// say the same of every id but 16, where the decimal has `288, 168, 0`.
#[test]
fn the_default_colours_are_table_amd3_3s() {
    let decimal: [[u16; 3]; 32] = [
        [0, 0, 0],
        [128, 128, 128],
        [192, 192, 192],
        [255, 255, 255],
        [255, 0, 0],
        [0, 255, 0],
        [0, 0, 255],
        [255, 255, 0],
        [0, 255, 255],
        [255, 0, 255],
        [128, 0, 0],
        [0, 128, 0],
        [0, 0, 128],
        [128, 128, 0],
        [0, 128, 128],
        [128, 0, 128],
        [288, 168, 0],
        [204, 204, 0],
        [153, 0, 0],
        [0, 204, 0],
        [0, 153, 0],
        [204, 204, 0],
        [153, 153, 0],
        [102, 0, 0],
        [0, 0, 204],
        [0, 0, 153],
        [204, 0, 204],
        [153, 0, 153],
        [0, 204, 204],
        [0, 153, 153],
        [102, 102, 102],
        [153, 153, 153],
    ];
    for (id, own) in decimal.into_iter().enumerate() {
        let has = colour(id, &[]).expect("a default colour");
        assert_eq!((has.space, has.component_bytes), (Jbig2ColourSpace::Rgb, 1));
        if id == 16 {
            assert_eq!(has.components, [0xFF, 0xA5, 0x00], "#ffa500");
        } else {
            let has: Vec<u16> = has.components.into_iter().map(u16::from).collect();
            assert_eq!(has, own, "id {id}");
        }
    }
    assert_eq!(colour(32, &[]), None);
}

/// A palette segment's data (7.4.16.1).
fn palette(flags: &[u8], components: u8, bytes: u8, count: u32, values: &[u8]) -> Vec<u8> {
    let head = [flags, &[components, bytes]].concat();
    [&head[..], &count.to_be_bytes(), values].concat()
}

/// **A palette is its flags, how its colours are written, and the colours**
/// (7.4.16.1): the space in bits 1 to 4, another byte of flags wherever bit 0
/// says so, components of 1, 2 or 4 bytes, and what is past the last colour
/// passed over.
#[test]
fn a_colour_palette_reads_as_7_4_16_lays_it_out() {
    use Jbig2ColourSpace::{AdobeRgb, Reserved, Rgb, Srgb};
    let values: Vec<u8> = (1..=24).collect();
    for (flags, space) in [
        (&[0u8][..], Rgb),
        (&[1 << 1], Srgb),
        (&[2 << 1], AdobeRgb),
        (&[3 << 1], Reserved(3)),
        (&[15 << 1], Reserved(15)),
        // Two more bytes of flags, the space still the first's.
        (&[2 << 1 | 1, 1, 0], AdobeRgb),
    ] {
        for (components, bytes, count) in [
            (3u8, 1u8, 8u32),
            (3, 2, 4),
            (3, 4, 2),
            (4, 1, 5),
            (1, 1, 24),
        ] {
            let read = Palette::read(&palette(flags, components, bytes, count, &values));
            let read = read.expect("a palette");
            assert_eq!(read.len(), count as usize);
            let size = usize::from(components * bytes);
            for index in 0..count as usize {
                let expect = Jbig2Colour {
                    space,
                    component_bytes: bytes,
                    components: values[index * size..][..size].to_vec(),
                };
                assert_eq!(read.colour(index), Some(expect));
            }
            assert_eq!(read.colour(count as usize), None);
        }
    }
    assert_eq!(
        Palette::read(&palette(&[0], 3, 1, 0, &[])).map(|p| p.len()),
        Some(0)
    );

    for (what, data) in [
        ("no components", palette(&[0], 0, 1, 1, &values)),
        ("three bytes a component", palette(&[0], 3, 3, 1, &values)),
        ("no bytes a component", palette(&[0], 3, 0, 1, &values)),
        (
            "a colour more than there is",
            palette(&[0], 3, 1, 9, &values),
        ),
        (
            "as many as can be said",
            palette(&[0], 255, 4, u32::MAX, &values),
        ),
        ("flags that go on past the end", vec![1; 9]),
        (
            "a header cut short",
            palette(&[0], 3, 1, 1, &[])[..5].to_vec(),
        ),
        ("nothing", Vec::new()),
    ] {
        assert_eq!(Palette::read(&data), None, "{what}");
    }
}

/// "Concatenation of the default colour set and the additional colours from the
/// colour palette segments referred to by this segment": in that order, each
/// palette's after the one before it, an empty one's none.
#[test]
fn an_id_past_the_default_colours_is_a_palettes() {
    let read = |bytes: &[u8]| Palette::read(bytes).expect("a palette");
    let first = read(&palette(&[1 << 1], 3, 1, 2, &[1, 2, 3, 4, 5, 6]));
    let empty = read(&palette(&[0], 3, 1, 0, &[]));
    let last = read(&palette(&[2 << 1], 3, 2, 1, &[0, 7, 0, 8, 0, 9]));
    let all = [&first, &empty, &last];
    assert_eq!(colour_count(&all), 35);
    let components = |id| colour(id, &all).map(|colour| colour.components);
    assert_eq!(components(31), Some(vec![0x99; 3]));
    assert_eq!(components(32), Some(vec![1, 2, 3]));
    assert_eq!(components(33), Some(vec![4, 5, 6]));
    assert_eq!(components(34), Some(vec![0, 7, 0, 8, 0, 9]));
    assert_eq!(components(35), None);
    assert_eq!(search_cost(2, &all), 2 * (6 + 3), "a value of six bytes");
    assert_eq!(search_cost(2, &[]), 0);
    let turned = colour(32, &[&last, &first]).expect("the last one's");
    assert_eq!(turned.space, Jbig2ColourSpace::AdobeRgb);
    assert_eq!(turned.component_bytes, 2);
}

/// A list takes one place for a colour however often it comes, and 65 535 of
/// them, which is what two bytes count to when nought is no colour.
#[test]
fn a_colour_has_one_place_in_a_list_of_65_535() {
    let values: Vec<u8> = (0..70_000u32).flat_map(u32::to_be_bytes).collect();
    let many = Palette::read(&palette(&[0], 1, 4, 70_000, &values)).expect("a palette");
    let mut tints = Tints::default();
    assert_eq!(tints.place(4, &[]), Some(1));
    assert_eq!(tints.place(32, &[&many]), Some(2));
    assert_eq!(tints.place(4, &[&many]), Some(1));
    for id in 33..32 + 65_534 {
        assert!(tints.place(id, &[&many]).is_some(), "{id}");
    }
    assert_eq!(tints.colours.len(), 65_535);
    assert_eq!(tints.place(32 + 65_534, &[&many]), None);
    assert_eq!(tints.place(32 + 65_533, &[&many]), Some(65_535));
}
