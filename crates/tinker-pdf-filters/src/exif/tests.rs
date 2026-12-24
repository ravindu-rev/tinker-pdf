use super::*;

/// A classic TIFF file of one directory with no picture in it, which is what an
/// Exif profile is: `fields` as `(tag, type, values)`, a rational's two halves one
/// after the other.
pub(crate) fn profile_of(little: bool, fields: &[(u16, u16, &[u32])]) -> Vec<u8> {
    let short = |v: u16| {
        if little {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        }
    };
    let long = |v: u32| {
        if little {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        }
    };
    let mut out = if little {
        b"II".to_vec()
    } else {
        b"MM".to_vec()
    };
    out.extend_from_slice(&short(42));
    out.extend_from_slice(&long(8));
    out.extend_from_slice(&short(fields.len() as u16));
    let mut after = 8 + 2 + fields.len() * 12 + 4;
    let mut values = Vec::new();
    for (tag, kind, stated) in fields {
        out.extend_from_slice(&short(*tag));
        out.extend_from_slice(&short(*kind));
        let count = if *kind == 5 {
            stated.len() / 2
        } else {
            stated.len()
        };
        out.extend_from_slice(&long(count as u32));
        let mut coded = Vec::new();
        for value in *stated {
            match kind {
                3 => coded.extend_from_slice(&short(*value as u16)),
                _ => coded.extend_from_slice(&long(*value)),
            }
        }
        if coded.len() <= 4 {
            coded.resize(4, 0);
            out.extend_from_slice(&coded);
        } else {
            out.extend_from_slice(&long(after as u32));
            after += coded.len();
            values.extend_from_slice(&coded);
        }
    }
    out.extend_from_slice(&long(0));
    out.extend_from_slice(&values);
    out
}

/// A segment of a JPEG, its length in front.
fn segment(marker: u8, name: &[u8], data: &[u8]) -> Vec<u8> {
    let mut out = vec![0xFF, marker];
    out.extend_from_slice(&((2 + name.len() + data.len()) as u16).to_be_bytes());
    out.extend_from_slice(name);
    out.extend_from_slice(data);
    out
}

/// A JFIF segment (T.871 10.1), of version 1.02 with no thumbnail.
fn jfif(units: u8, x: u16, y: u16) -> Vec<u8> {
    let ([x1, x2], [y1, y2]) = (x.to_be_bytes(), y.to_be_bytes());
    segment(0xE0, b"JFIF\0", &[1, 2, units, x1, x2, y1, y2, 0, 0])
}

/// What of a JPEG is before its first scan, and that scan's marker.
fn jpeg_of(segments: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![0xFF, 0xD8];
    out.extend(segments.concat());
    out.extend_from_slice(&[0xFF, 0xDA, 0, 2]);
    out
}

/// A PNG's signature and `chunks`, whose checks are not asked.
fn png_of(chunks: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut out = PNG_SIGNATURE.to_vec();
    for (kind, data) in chunks {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(*kind);
        out.extend_from_slice(data);
        out.extend_from_slice(&[0; 4]);
    }
    out
}

/// A `pHYs` chunk's data.
fn physical(x: u32, y: u32, unit: u8) -> Vec<u8> {
    let mut out = [x.to_be_bytes(), y.to_be_bytes()].concat();
    out.push(unit);
    out
}

const fn inch(x: (u32, u32), y: (u32, u32)) -> Option<ImageResolution> {
    Some(ImageResolution {
        x,
        y,
        per: LengthUnit::Inch,
    })
}

/// What the tag's eight values say (TIFF 6.0 p.36), as the sides row 0 and column
/// 0 are of the picture shown: the definitions `sample_at` and `matrix` are held
/// to, and not to each other.
const SIDES: [(u32, &str, &str); 8] = [
    (1, "top", "left"),
    (2, "top", "right"),
    (3, "bottom", "right"),
    (4, "bottom", "left"),
    (5, "left", "top"),
    (6, "right", "top"),
    (7, "right", "bottom"),
    (8, "left", "bottom"),
];

/// Whether the point `(x, y)` of a picture of `size`, from its top left corner, is
/// along `side`.
fn along(side: &str, (x, y): (u32, u32), size: (u32, u32)) -> bool {
    match side {
        "top" => y == 0,
        "bottom" => y == size.1 - 1,
        "left" => x == 0,
        _ => x == size.0 - 1,
    }
}

#[test]
fn an_orientation_puts_the_first_row_and_column_where_the_tag_says() {
    let stored = (3u32, 2u32);
    for (tag, row, column) in SIDES {
        let orientation = ImageOrientation::from_tag(tag).expect("one of the eight");
        assert_eq!(u32::from(orientation.tag()), tag);
        let size = orientation.shown(stored);
        assert_eq!(size, if tag < 5 { (3, 2) } else { (2, 3) }, "{tag}");
        assert_eq!(orientation.swaps_sides(), tag >= 5);
        let mut seen = Vec::new();
        for y in 0..size.1 {
            for x in 0..size.0 {
                let (across, down) = orientation.sample_at((x, y), size);
                assert!(across < stored.0 && down < stored.1, "{tag}");
                assert_eq!(down == 0, along(row, (x, y), size), "row 0 of {tag}");
                assert_eq!(
                    across == 0,
                    along(column, (x, y), size),
                    "column 0 of {tag}"
                );
                seen.push((across, down));

                // The same sample, by the matrix: its centre in the unit square it
                // is stored in goes to the centre of the place it is shown in.
                let centre = |at: u32, of: u32| (f64::from(at) + 0.5) / f64::from(of);
                let (u, v) = (centre(across, stored.0), 1.0 - centre(down, stored.1));
                let [a, b, c, d, e, f] = orientation.matrix();
                let at = (a * u + c * v + e, b * u + d * v + f);
                let to = (centre(x, size.0), 1.0 - centre(y, size.1));
                let near = |a: f64, b: f64| (a - b).abs() < 1e-12;
                assert!(
                    near(at.0, to.0) && near(at.1, to.1),
                    "{tag}: {at:?}, {to:?}"
                );
            }
        }
        // Each sample once.
        crate::sort::ascending(&mut seen);
        seen.dedup();
        assert_eq!(seen.len(), 6, "{tag}");
    }
    for none in [0, 9, 0x0001_0001, u32::MAX] {
        assert_eq!(ImageOrientation::from_tag(none), None);
    }
}

/// T.832's Table 21: the "Fill" of each value, which is what the tag's values are
/// defined by, and the turn clockwise by a quarter and the two flips it comes to,
/// done to the picture in that order.
#[test]
fn a_spatial_transform_is_the_orientation_its_table_gives() {
    let fill = [
        ("top", "left"),
        ("bottom", "left"),
        ("top", "right"),
        ("bottom", "right"),
        ("right", "top"),
        ("right", "bottom"),
        ("left", "top"),
        ("left", "bottom"),
    ];
    let stored = (3u32, 2u32);
    for (value, sides) in (0u8..).zip(fill) {
        let orientation = ImageOrientation::from_spatial_transform(value);
        let tag = u32::from(orientation.tag());
        assert!(SIDES.contains(&(tag, sides.0, sides.1)), "{value}: {tag}");
        let size = orientation.shown(stored);
        for down in 0..stored.1 {
            for across in 0..stored.0 {
                let (mut x, mut y) = (across, down);
                if value & 4 != 0 {
                    (x, y) = (stored.1 - 1 - down, across);
                }
                if value & 2 != 0 {
                    x = size.0 - 1 - x;
                }
                if value & 1 != 0 {
                    y = size.1 - 1 - y;
                }
                let sample = orientation.sample_at((x, y), size);
                assert_eq!(sample, (across, down), "{value}");
            }
        }
    }
}

#[test]
fn a_jpegs_exif_is_believed_before_its_jfif_segment() {
    let exif = |little| {
        let profile = profile_of(
            little,
            &[
                (274, 3, &[6]),
                (282, 5, &[3000, 10]),
                (283, 5, &[1500, 10]),
                (296, 3, &[2]),
            ],
        );
        segment(0xE1, b"Exif\0\0", &profile)
    };
    let both = PictureShown {
        orientation: Some(ImageOrientation::RightTop),
        resolution: inch((3000, 10), (1500, 10)),
    };
    for little in [true, false] {
        for file in [
            jpeg_of(&[jfif(1, 72, 72), exif(little)]),
            jpeg_of(&[exif(little), jfif(1, 72, 72)]),
            jpeg_of(&[exif(little)]),
        ] {
            assert_eq!(picture_shown(&file), both, "{little}");
        }
    }
    assert_eq!(both.resolution.and_then(|r| r.dpi()), Some((300.0, 150.0)));

    // Each says what the other does not, and what is no statement says nothing.
    let turned = segment(0xE1, b"Exif\0\0", &profile_of(true, &[(274, 3, &[3])]));
    let shown = picture_shown(&jpeg_of(&[jfif(2, 100, 50), turned]));
    assert_eq!(shown.orientation, Some(ImageOrientation::BottomRight));
    let per_centimetre = shown.resolution.expect("the JFIF segment's");
    assert_eq!(per_centimetre.per, LengthUnit::Centimetre);
    assert_eq!(per_centimetre.dpi(), Some((254.0, 127.0)));
    let nothing = segment(
        0xE1,
        b"Exif\0\0",
        &profile_of(
            true,
            &[(274, 3, &[9]), (282, 5, &[0, 1]), (283, 5, &[0, 1])],
        ),
    );
    let shown = picture_shown(&jpeg_of(&[nothing, jfif(1, 300, 300)]));
    assert_eq!(
        shown,
        PictureShown {
            orientation: None,
            resolution: inch((300, 1), (300, 1)),
        }
    );
    // The shape of a sample is no resolution, and nor is none of them to an inch.
    for file in [jfif(0, 1, 2), jfif(1, 0, 300), jfif(1, 300, 0)] {
        assert_eq!(picture_shown(&jpeg_of(&[file])), PictureShown::default());
    }
}

/// The segments are walked as a decoder walks them, and no further than they are
/// there.
#[test]
fn a_jpegs_exif_is_found_among_its_segments() {
    let exif = segment(0xE1, b"Exif\0\0", &profile_of(false, &[(274, 3, &[8])]));
    let turned = Some(ImageOrientation::LeftBottom);
    let xmp = segment(0xE1, b"http://ns.adobe.com/xap/1.0/\0", b"<x/>");
    let found = [
        jpeg_of(&[xmp.clone(), exif.clone()]),
        // Fill before a marker (T.81 B.1.1.2), a marker with no segment, and the
        // padding of a writer that left something in it.
        jpeg_of(&[vec![0xFF, 0xFF, 0xFF], exif.clone()]),
        jpeg_of(&[vec![0xFF, 0x01], exif.clone()]),
        jpeg_of(&[segment(
            0xE1,
            b"Exif\0\x01",
            &profile_of(false, &[(274, 3, &[8])]),
        )]),
    ];
    for file in found {
        assert_eq!(picture_shown(&file).orientation, turned);
    }
    // After the scan is the picture and not its segments.
    let mut late = jpeg_of(&[]);
    late.extend_from_slice(&exif);
    assert_eq!(picture_shown(&late), PictureShown::default());
    let whole = jpeg_of(&[xmp, exif]);
    for end in 0..whole.len() {
        let shown = picture_shown(&whole[..end]);
        assert!(shown.orientation.is_none() || shown.orientation == turned);
    }
}

#[test]
fn a_pngs_own_chunk_is_believed_before_its_exif() {
    let exif = |tag| {
        profile_of(
            false,
            &[(274, 3, &[tag]), (282, 5, &[72, 1]), (283, 5, &[72, 1])],
        )
    };
    let metres = Some(ImageResolution {
        x: (11811, 1),
        y: (5906, 1),
        per: LengthUnit::Metre,
    });
    let head = || (b"IHDR", vec![0; 13]);
    let samples = || (b"IDAT", vec![1, 2, 3]);
    // The chunk may be after the image data (11.3.3.4 orders it no other way).
    for file in [
        png_of(&[
            head(),
            (b"pHYs", physical(11811, 5906, 1)),
            (b"eXIf", exif(5)),
            samples(),
        ]),
        png_of(&[
            head(),
            (b"pHYs", physical(11811, 5906, 1)),
            samples(),
            (b"eXIf", exif(5)),
            (b"IEND", vec![]),
        ]),
    ] {
        assert_eq!(
            picture_shown(&file),
            PictureShown {
                orientation: Some(ImageOrientation::LeftTop),
                resolution: metres,
            }
        );
    }
    let (across, down) = metres.and_then(|r| r.dpi()).expect("a resolution");
    assert!((across - 299.9994).abs() < 1e-9 && (down - 150.0124).abs() < 1e-9);
    // A shape of a sample is not what the profile's resolution yields to, and nor is
    // a chunk after the data, where there is none.
    for physical in [
        [(b"pHYs", physical(2, 1, 0)), samples()],
        [samples(), (b"pHYs", physical(11811, 5906, 1))],
    ] {
        let [first, second] = physical;
        let file = png_of(&[head(), first, second, (b"eXIf", exif(1))]);
        assert_eq!(picture_shown(&file).resolution, inch((72, 1), (72, 1)));
    }
    // Nothing is read past the end, and nothing of a chunk that is not all there.
    let ended = png_of(&[head(), (b"IEND", vec![]), (b"eXIf", exif(5))]);
    assert_eq!(picture_shown(&ended), PictureShown::default());
    let whole = png_of(&[(b"eXIf", exif(5))]);
    for end in 0..whole.len() - 4 {
        assert_eq!(picture_shown(&whole[..end]), PictureShown::default());
    }
}

#[test]
fn a_webps_exif_is_read_from_its_chunk() {
    let profile = profile_of(true, &[(274, 3, &[7])]);
    let chunk = |kind: &[u8; 4], data: &[u8]| {
        let mut out = kind.to_vec();
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(data);
        out.resize(out.len().next_multiple_of(2), 0);
        out
    };
    let file = |chunks: &[Vec<u8>]| {
        let body = [b"WEBP".to_vec(), chunks.concat()].concat();
        [
            b"RIFF".to_vec(),
            (body.len() as u32).to_le_bytes().to_vec(),
            body,
        ]
        .concat()
    };
    let named = [b"Exif\0\0".to_vec(), profile.clone()].concat();
    // Bare, as RFC 9649 has it, and with the name an `APP1` segment gives it, as
    // some writers do; after a chunk of an odd length.
    for exif in [&profile, &named] {
        let picture = chunk(b"VP8L", &[0x2F, 1, 2]);
        let file = file(&[chunk(b"VP8X", &[0; 10]), picture, chunk(b"EXIF", exif)]);
        assert_eq!(
            picture_shown(&file).orientation,
            Some(ImageOrientation::RightBottom)
        );
        assert_eq!(
            picture_shown(&file[..file.len() - 2]),
            PictureShown::default()
        );
    }
}

#[test]
fn a_tiffs_tags_are_its_own() {
    for little in [true, false] {
        for (unit, per) in [(2, LengthUnit::Inch), (3, LengthUnit::Centimetre)] {
            let file = profile_of(
                little,
                &[
                    (274, 3, &[4]),
                    (282, 5, &[600, 2]),
                    (283, 5, &[400, 2]),
                    (296, 3, &[unit]),
                ],
            );
            assert_eq!(
                picture_shown(&file),
                PictureShown {
                    orientation: Some(ImageOrientation::BottomLeft),
                    resolution: Some(ImageResolution {
                        x: (600, 2),
                        y: (400, 2),
                        per,
                    }),
                }
            );
        }
        // An inch where no unit is named, and no length where the unit is none; the
        // one for both where only one is stated.
        let tags = |unit: &'static [u32]| {
            let mut fields: Vec<(u16, u16, &[u32])> = vec![(282, 5, &[300, 1])];
            if !unit.is_empty() {
                fields.push((296, 3, unit));
            }
            picture_shown(&profile_of(little, &fields)).resolution
        };
        assert_eq!(tags(&[]), inch((300, 1), (300, 1)));
        assert_eq!(tags(&[1]), None);
        assert_eq!(tags(&[4]), None);
        // Divided by nothing.
        let nothing = profile_of(little, &[(282, 5, &[300, 0]), (283, 5, &[300, 1])]);
        assert_eq!(picture_shown(&nothing).resolution, None);
    }
    for other in [
        &b""[..],
        b"II",
        b"GIF89a",
        b"BM",
        b"%PDF-1.7",
        &[0xFF, 0x4F],
    ] {
        assert_eq!(picture_shown(other), PictureShown::default());
    }
}

/// What a file says of its resolution, where it says nothing of its orientation.
fn resolution_of(file: &[u8]) -> Option<ImageResolution> {
    let shown = picture_shown(file);
    assert_eq!(shown.orientation, None);
    shown.resolution
}

const fn metre(x: (u32, u32), y: (u32, u32)) -> Option<ImageResolution> {
    Some(ImageResolution {
        x,
        y,
        per: LengthUnit::Metre,
    })
}

#[test]
fn a_bitmaps_header_counts_samples_to_a_metre() {
    let bitmap = |header: u32, x: i32, y: i32| {
        let mut out = b"BM".to_vec();
        out.extend_from_slice(&[0; 12]);
        out.extend_from_slice(&header.to_le_bytes());
        out.resize(38, 0);
        out.extend_from_slice(&x.to_le_bytes());
        out.extend_from_slice(&y.to_le_bytes());
        out.extend_from_slice(&[0; 8]);
        out
    };
    for header in [40, 64, 108, 124] {
        let file = bitmap(header, 3780, 7559);
        assert_eq!(resolution_of(&file), metre((3780, 1), (7559, 1)));
        assert_eq!(resolution_of(&file[..45]), None);
    }
    // Of nothing, of less, and a header that ends before it.
    for (header, x, y) in [
        (40, 0, 3780),
        (40, 3780, 0),
        (40, -3780, 3780),
        (12, 3780, 3780),
        (16, 3780, 3780),
    ] {
        assert_eq!(resolution_of(&bitmap(header, x, y)), None);
    }
}

/// A box of a JPEG 2000 file (T.800 I.4).
fn boxed(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let length = (body.len() + 8) as u32;
    [&length.to_be_bytes()[..], name, body].concat()
}

#[test]
fn a_jpeg_2000_files_own_box_says_how_large_it_is() {
    let file = |resolution: &[u8]| {
        let size = [0, 0, 0, 2, 0, 0, 0, 3, 0, 1, 7, 7, 0, 0];
        let header = [
            boxed(b"ihdr", &size),
            boxed(b"colr", &[1, 0, 0, 0, 0, 0, 17]),
            boxed(b"res ", resolution),
        ];
        [
            boxed(b"jP  ", b"\r\n\x87\n"),
            boxed(b"ftyp", b"jp2 \0\0\0\0jp2 "),
            boxed(b"jp2h", &header.concat()),
            boxed(b"jp2c", &[0xFF, 0x4F, 0xFF, 0x51]),
        ]
        .concat()
    };
    // Down and then across, each a numerator and a denominator, and then the power
    // of ten that each is times (Tables I.20 and I.21).
    let grid = |name: &[u8; 4], down: (u16, u16, i8), across: (u16, u16, i8)| {
        let numbers = [down.0, down.1, across.0, across.1];
        let mut body: Vec<u8> = numbers.into_iter().flat_map(u16::to_be_bytes).collect();
        body.extend([down.2 as u8, across.2 as u8]);
        boxed(name, &body)
    };
    let taken = grid(b"resc", (1, 1, 2), (3, 1, 2));
    let shown = grid(b"resd", (25, 10, 3), (60_000, 3, -1));
    let (as_taken, as_shown) = (metre((300, 1), (100, 1)), metre((2000, 1), (2500, 1)));
    assert_eq!(resolution_of(&file(&taken)), as_taken);
    assert_eq!(resolution_of(&file(&shown)), as_shown);
    let both = [taken.clone(), shown.clone()].concat();
    let other_way = [shown.clone(), taken.clone()].concat();
    assert_eq!(resolution_of(&file(&both)), as_shown);
    assert_eq!(resolution_of(&file(&other_way)), as_shown);
    // One that says nothing is no reason not to believe the other.
    let nothing = grid(b"resd", (0, 1, 0), (1, 1, 0));
    let either = [nothing, taken.clone()].concat();
    assert_eq!(resolution_of(&file(&either)), as_taken);

    // Not to be had in two numbers of 32 bits, but near it.
    let fine = grid(b"resd", (10_001, 9999, 6), (1, 7, -3));
    let read = resolution_of(&file(&fine)).expect("a resolution");
    let (across, down) = read.dpi().expect("one that is something");
    let near = |one: f64, other: f64| (one / other - 1.0).abs() < 1e-3;
    assert!(near(across, 0.0254 / 7000.0) && near(down, 10_001e6 / 9999.0 * 0.0254));

    // More than such a number, divided by nothing, a power past any number, and a
    // box that is not all there.
    for broken in [
        grid(b"resd", (10_001, 1, 6), (1, 1, 0)),
        grid(b"resd", (300, 0, 0), (300, 1, 0)),
        grid(b"resd", (1, 1, 127), (1, 1, 0)),
        grid(b"resd", (1, 1, -128), (1, 1, 0)),
        shown[..shown.len() - 1].to_vec(),
        boxed(b"resd", &[0, 1, 0, 1]),
        Vec::new(),
    ] {
        let read = file(&broken);
        assert_eq!(resolution_of(&read), None, "{broken:?}");
    }
    // A codestream in no file says nothing.
    assert_eq!(resolution_of(&[0xFF, 0x4F, 0xFF, 0x51]), None);
}

#[test]
fn a_jpeg_xrs_container_says_how_it_is_shown() {
    let float = |value: f32| value.to_le_bytes();
    let file = |more: &[(u16, u16, [u8; 4])]| {
        // Table A.6's 24bppRGB, and a picture of three by two whose codestream is
        // of no bytes.
        let mut out = b"II\xBC\x01\x18\0\0\0".to_vec();
        out.extend_from_slice(&[0x24, 0xC3, 0xDD, 0x6F, 0x03, 0x4E, 0xFE, 0x4B]);
        out.extend_from_slice(&[0xB1, 0x85, 0x3D, 0x77, 0x76, 0x8D, 0xC9, 0x0D]);
        let mut fields = vec![
            (0xBC01, 1, 16u32, 8u32.to_le_bytes()),
            (0xBC80, 4, 1, 3u32.to_le_bytes()),
            (0xBC81, 4, 1, 2u32.to_le_bytes()),
            (0xBCC0, 4, 1, 8u32.to_le_bytes()),
            (0xBCC1, 4, 1, 0u32.to_le_bytes()),
        ];
        fields.extend(more.iter().map(|&(tag, kind, value)| (tag, kind, 1, value)));
        crate::sort::by_key(&mut fields, |&(tag, ..)| tag);
        out.extend_from_slice(&(fields.len() as u16).to_le_bytes());
        for (tag, kind, count, value) in fields {
            out.extend_from_slice(&u16::to_le_bytes(tag));
            out.extend_from_slice(&u16::to_le_bytes(kind));
            out.extend_from_slice(&count.to_le_bytes());
            out.extend_from_slice(&value);
        }
        out.extend_from_slice(&[0; 4]);
        out
    };
    let (wide, high) = ((0xBC82, 11, float(300.0)), (0xBC83, 11, float(96.5)));
    let turned = |value: u32| (0xBC02, 4, value.to_le_bytes());
    let shown = picture_shown(&file(&[wide, high, turned(4)]));
    assert_eq!(
        shown,
        PictureShown {
            // Table 21's 4 is a quarter turn clockwise.
            orientation: Some(ImageOrientation::RightTop),
            resolution: inch((300, 1), (193, 2)),
        }
    );
    // What it says of one side is of no picture, and nor is a turn there is not.
    assert_eq!(resolution_of(&file(&[wide])), None);
    for none in [0, 8] {
        assert_eq!(resolution_of(&file(&[turned(none)])), None);
    }
    assert_eq!(
        picture_shown(b"II\xBC\x01\x08\0\0\0"),
        PictureShown::default()
    );
}

/// Every number of 32 bits that has a quotient has its own, to the last bit.
#[test]
fn a_resolution_to_an_inch_is_the_number_it_was() {
    for value in [
        1.0,
        72.0,
        96.0,
        300.0,
        71.99,
        0.1,
        1200.5,
        16_777_216.0,
        4_278_190_080.0,
        0.000_976_562_5,
    ] {
        let resolution = ImageResolution::per_inch(value, 72.0).expect("a resolution");
        let (numerator, denominator) = resolution.x;
        let stated = f64::from(numerator) / f64::from(denominator);
        assert_eq!(stated, f64::from(value));
        assert_eq!(resolution.dpi(), Some((f64::from(value), 72.0)));
        let (down, per) = (resolution.y, resolution.per);
        assert_eq!((down, per), ((72, 1), LengthUnit::Inch));
    }
    let none = [
        0.0,
        -72.0,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::MIN_POSITIVE,
        f32::MAX,
        1e-12,
        1e12,
    ];
    for value in none {
        assert_eq!(ImageResolution::per_inch(value, 72.0), None, "{value}");
        assert_eq!(ImageResolution::per_inch(72.0, value), None, "{value}");
    }
}
