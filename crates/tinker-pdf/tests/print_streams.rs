//! The raster streams that printers take (`docs/features/rendering.md`, "PWG
//! Raster output").
//!
//! Nothing here asks the writer what it wrote. A stream is read back by a
//! parser of this file, written from the format's own standard (PWG
//! 5102.4-2012): the header field by field at the octets of its Table 1, each
//! held to the values its table has, and the lines by the coding of 4.4. What
//! comes out is compared with what was set, and with the pixels of the page
//! that was rendered, made into the type's samples by the relation the
//! documentation states.

use tinker_pdf::{
    Bitmap, BitmapSpace, Document, IccDestination, Page, PixelFormat, PixelRegion, Plate,
    PlateKind, PwgColorSpace, PwgEdge, PwgError, PwgImageBox, PwgMediaPosition, PwgOrientation,
    PwgPage, PwgQuality, PwgRaster, PwgSheetBack, PwgSides, PwgSink, PwgType, PwgVendor, PwgWhen,
    RenderOptions, Screening, SeparationOptions, Separations,
};

mod icc_support;
mod render_support;

use icc_support::transforms::sampled_curve;
use icc_support::{cmyk_proof_profile, gamma_tag, grey_profile, icc_profile, rgb_profile, xyz_tag};
use render_support::{raw_pdf, raw_stream};

// ---- the standard's reader ------------------------------------------------------

/// A page read out of a stream: its header's fields by the names of Table 1,
/// and its bitmap with the lines unpacked.
#[derive(Clone, Debug, PartialEq)]
struct ReadPage {
    media_color: String,
    media_type: String,
    print_content_optimize: String,
    cut_media: u32,
    duplex: bool,
    resolution: [u32; 2],
    insert_sheet: bool,
    jog: u32,
    leading_edge: u32,
    media_position: u32,
    media_weight: u32,
    copies: u32,
    orientation: u32,
    page_size: [u32; 2],
    tumble: bool,
    width: u32,
    height: u32,
    bits_per_color: u32,
    bits_per_pixel: u32,
    bytes_per_line: u32,
    color_space: u32,
    colors: u32,
    total_pages: u32,
    transforms: [i32; 2],
    image_box: [u32; 4],
    alternate_primary: u32,
    quality: u32,
    vendor: (u32, Vec<u8>),
    rendering_intent: String,
    page_size_name: String,
    bitmap: Vec<u8>,
}

/// Reads a whole stream (4.1): the word it begins with, then pages to its end.
fn read(stream: &[u8]) -> Vec<ReadPage> {
    assert_eq!(&stream[..4], b"RaS2", "the synchronization word");
    let mut at = 4;
    let mut pages = Vec::new();
    while at < stream.len() {
        let (page, end) = read_page(&stream[at..]);
        pages.push(page);
        at += end;
    }
    pages
}

/// The octets of Table 1 that are reserved, which 4.3 has be 0.
const RESERVED: [(usize, usize); 11] = [
    (256, 268),
    (284, 300),
    (312, 324),
    (332, 340),
    (348, 352),
    (360, 368),
    (380, 384),
    (404, 420),
    (424, 452),
    (488, 508),
    (1604, 1668),
];

/// Table 12: for each color space, the colorants and the depths there are.
fn listed(space: u32) -> (u32, &'static [u32]) {
    match space {
        3 | 18 => (1, &[1, 8, 16]),
        1 | 19 | 20 => (3, &[8, 16]),
        6 => (4, &[8, 16]),
        48..=62 => (space - 47, &[8, 16]),
        other => panic!("Table 3 has no color space {other}"),
    }
}

/// One page, and how many octets it takes.
fn read_page(data: &[u8]) -> (ReadPage, usize) {
    let header = &data[..1796];
    let number = |at: usize| u32::from_be_bytes(header[at..at + 4].try_into().expect("four"));
    let boolean = |at: usize| match number(at) {
        0 => false,
        1 => true,
        other => panic!("{other} at {at} is no Boolean"),
    };
    let text = |at: usize| {
        let field = &header[at..at + 64];
        let end = field.iter().position(|b| *b == 0).expect("a CString ends");
        assert!(field[end..].iter().all(|b| *b == 0), "NULs after the text");
        assert!(field.is_ascii());
        String::from_utf8(field[..end].to_vec()).expect("ASCII")
    };
    let up_to = |at: usize, most: u32| {
        assert!(number(at) <= most, "{} at {at} is past {most}", number(at));
        number(at)
    };
    let transform = |at: usize| match number(at) {
        1 => 1,
        u32::MAX => -1,
        other => panic!("{other} at {at} is no transform"),
    };
    assert_eq!(text(0), "PwgRaster");
    for (from, to) in RESERVED {
        assert!(
            header[from..to].iter().all(|b| *b == 0),
            "{from} is reserved"
        );
    }
    assert_eq!(number(396), 0, "chunky is the one color order");
    let vendor_length = up_to(512, 1088) as usize;
    let vendor = header[516..516 + vendor_length].to_vec();
    assert!(header[516 + vendor_length..1604].iter().all(|b| *b == 0));
    let page = ReadPage {
        media_color: text(64),
        media_type: text(128),
        print_content_optimize: text(192),
        cut_media: up_to(268, 4),
        duplex: boolean(272),
        resolution: [number(276), number(280)],
        insert_sheet: boolean(300),
        jog: up_to(304, 4),
        leading_edge: up_to(308, 1),
        media_position: up_to(324, 49),
        media_weight: number(328),
        copies: number(340),
        orientation: up_to(344, 3),
        page_size: [number(352), number(356)],
        tumble: boolean(368),
        width: number(372),
        height: number(376),
        bits_per_color: number(384),
        bits_per_pixel: number(388),
        bytes_per_line: number(392),
        color_space: number(400),
        colors: number(420),
        total_pages: number(452),
        transforms: [transform(456), transform(460)],
        image_box: [464, 468, 472, 476].map(number),
        alternate_primary: number(480),
        quality: number(484),
        vendor: (number(508), vendor),
        rendering_intent: text(1668),
        page_size_name: text(1732),
        bitmap: Vec::new(),
    };
    assert!(page.duplex || !page.tumble, "Table 10 has no such pair");
    assert!(matches!(page.quality, 0 | 3..=5), "Table 7");
    assert_eq!(page.alternate_primary >> 24, 0, "the upper 8 bits are 0");
    let (colors, depths) = listed(page.color_space);
    assert_eq!(page.colors, colors);
    assert!(depths.contains(&page.bits_per_color));
    assert_eq!(page.bits_per_pixel, page.bits_per_color * colors);
    assert_eq!(
        page.bytes_per_line,
        (page.bits_per_pixel * page.width).div_ceil(8)
    );
    let [left, top, right, bottom] = page.image_box;
    if page.image_box != [0; 4] {
        assert!(left < right && right <= page.width && top < bottom && bottom <= page.height);
    }
    let mut lines = Lines { data, at: 1796 };
    let unit = (page.bits_per_pixel / 8).max(1) as usize;
    let mut bitmap = Vec::new();
    while bitmap.len() < page.bytes_per_line as usize * page.height as usize {
        let (row, count) = lines.next(unit, page.bytes_per_line as usize);
        for _ in 0..count {
            bitmap.extend_from_slice(&row);
        }
    }
    assert_eq!(
        bitmap.len(),
        page.bytes_per_line as usize * page.height as usize
    );
    let end = lines.at;
    (ReadPage { bitmap, ..page }, end)
}

/// The coding of a page's lines (4.4).
struct Lines<'a> {
    data: &'a [u8],
    at: usize,
}

impl Lines<'_> {
    fn octets(&mut self, count: usize) -> &[u8] {
        self.at += count;
        &self.data[self.at - count..self.at]
    }

    /// The next line, its color values `unit` octets each, and how many rows
    /// it stands for.
    fn next(&mut self, unit: usize, length: usize) -> (Vec<u8>, usize) {
        let count = usize::from(self.octets(1)[0]) + 1;
        let mut row = Vec::with_capacity(length);
        while row.len() < length {
            match usize::from(self.octets(1)[0]) {
                repeated @ 0..=127 => {
                    let value = self.octets(unit).to_vec();
                    for _ in 0..=repeated {
                        row.extend_from_slice(&value);
                    }
                }
                128 => panic!("129 colors that don't repeat are none of the coding's"),
                several => row.extend_from_slice(self.octets((257 - several) * unit)),
            }
        }
        assert_eq!(row.len(), length, "a run ends with its line");
        (row, count)
    }
}

// ---- the page -------------------------------------------------------------------

/// The page's size in points, and what it is drawn at: 110 pixels to an inch,
/// so that no edge of it lies on a pixel's.
const SIZE: [u32; 2] = [180, 240];
const RESOLUTION: u32 = 110;

/// A page of what a stream meets: an image of light whose every pixel differs
/// from the next, a figure of inks with round edges, a rule, letters of a spot
/// colour at a tint, something that is half open to the paper, and a long
/// stretch of nothing.
fn document() -> Document {
    let content = "q 20 140 60 60 re W n /Light sh Q\n\
        0.9 0.1 0.3 0.05 k 130 190 m 160 190 160 150 130 150 c 100 150 100 190 130 190 c f\n\
        0 G 0.7 w 20 210 m 160 214 l S\n\
        /Orange cs 0.6 scn 24 90 30 34 re f 60 90 8 34 re f\n\
        /Open gs 0 0 1 rg 90 100 40 34 re f 0.25 g 120 90 40 34 re f\n";
    let spot = "[/Separation /Orange /DeviceCMYK << /FunctionType 2 /Domain [0 1] \
        /C0 [0 0 0 0] /C1 [0 0.5 1 0] /N 1 >>]";
    let light = "<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [20 140 80 200] \
        /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0.2 0] /C1 [0 0.6 1] /N 1 >> \
        /Extend [true true] >>";
    let [width, height] = SIZE;
    Document::open(raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] /Contents 4 0 R \
             /Resources << /ColorSpace << /Orange {spot} >> /Shading << /Light {light} >> \
             /ExtGState << /Open << /ca 0.5 >> >> >> >>"
        )
        .into_bytes(),
        raw_stream("", content.as_bytes()),
    ]))
    .expect("the page opens")
}

fn options(format: PixelFormat) -> RenderOptions {
    let mut options = RenderOptions::at_dpi(f64::from(RESOLUTION));
    options.format = format;
    options.allow_cmyk = true;
    options
}

fn drawn(page: &Page, samples: PwgType) -> Bitmap {
    page.render(&options(
        samples.pixel_format().expect("a format to render in"),
    ))
}

fn named(keyword: &str) -> PwgType {
    PwgType::from_keyword(keyword).expect("a type of the standard")
}

/// A stream of one page.
fn one(bitmap: &Bitmap, page: &PwgPage) -> Vec<u8> {
    let mut stream = PwgRaster::new(1);
    stream.add(bitmap, page).expect("the page is written");
    stream.finish().expect("one page")
}

/// A stream of one page, read.
fn read_one(bitmap: &Bitmap, page: &PwgPage) -> ReadPage {
    let mut pages = read(&one(bitmap, page));
    assert_eq!(pages.len(), 1);
    pages.remove(0)
}

/// The samples of a bitmap with no padding.
fn packed(bitmap: &Bitmap) -> Vec<u8> {
    let row = bitmap.width as usize * bitmap.components();
    let rows = bitmap
        .data
        .chunks(bitmap.stride)
        .take(bitmap.height as usize);
    rows.flat_map(|line| line[..row].iter().copied()).collect()
}

/// The pixels of a bitmap of ink without the alpha that stands after each.
fn inks(bitmap: &Bitmap, sample: usize) -> Vec<u8> {
    let pixels = packed(bitmap);
    let pixels = pixels.chunks_exact(5 * sample);
    pixels
        .flat_map(|pixel| pixel[..4 * sample].iter().copied())
        .collect()
}

// ---- what is set and what is drawn ----------------------------------------------

/// **FO-09c.1**: the headers and the pixels that the parser reads equal what was
/// set and what was rendered. Every type a bitmap has the samples of is drawn in
/// the format the type names, and every field of the header is set to something
/// that isn't its default.
#[test]
fn headers_and_pixels_read_back_as_they_were_set() {
    let document = document();
    let page = document.page(0).expect("a page");
    let mut stream = PwgRaster::new(12);
    let mut expected = Vec::new();
    let keywords = [
        "sgray_8", "black_8", "srgb_8", "rgb_8", "cmyk_8", "sgray_16", "black_16", "srgb_16",
        "rgb_16", "cmyk_16",
    ];
    for (i, keyword) in keywords.into_iter().enumerate() {
        let samples = named(keyword);
        let bitmap = drawn(&page, samples);
        let mut settings = PwgPage::new(samples, RESOLUTION);
        settings.copies = i as u32 + 1;
        stream.add(&bitmap, &settings).expect("the page is written");
        let mut pixels = match samples.color_space {
            PwgColorSpace::Cmyk => inks(&bitmap, usize::from(samples.bits_per_color / 8)),
            _ => packed(&bitmap),
        };
        if samples.color_space == PwgColorSpace::Black {
            pixels.iter_mut().for_each(|octet| *octet = !*octet);
        }
        expected.push((bitmap.width, bitmap.height, pixels));
    }
    // A page that is halftoned already, both ways round.
    let bits = page.render_bilevel(&options(PixelFormat::Gray8), Screening::ErrorDiffusion);
    for keyword in ["black_1", "sgray_1"] {
        let settings = PwgPage::new(named(keyword), RESOLUTION);
        stream
            .add_bilevel(&bits, &settings)
            .expect("the page is written");
        let mut pixels = bits.data.clone();
        if keyword == "sgray_1" {
            pixels.iter_mut().for_each(|octet| *octet = !*octet);
        }
        expected.push((bits.width, bits.height, pixels));
    }
    let pages = read(&stream.finish().expect("twelve pages"));
    assert_eq!(pages.len(), 12);
    for (i, (read, (width, height, pixels))) in pages.iter().zip(&expected).enumerate() {
        assert_eq!((read.width, read.height), (*width, *height));
        assert!(read.bitmap == *pixels, "the pixels of page {i}");
        assert_eq!(read.total_pages, 12);
        assert_eq!(read.resolution, [RESOLUTION; 2]);
        assert_eq!(read.page_size, SIZE);
        assert_eq!(read.leading_edge, 0, "it is taller than it is wide");
        assert_eq!(read.transforms, [1, 1]);
    }
    let spaces: Vec<u32> = pages.iter().map(|page| page.color_space).collect();
    assert_eq!(spaces, [18, 3, 19, 1, 6, 18, 3, 19, 1, 6, 3, 18]);
    let depths: Vec<u32> = pages.iter().map(|page| page.bits_per_color).collect();
    assert_eq!(depths, [8, 8, 8, 8, 8, 16, 16, 16, 16, 16, 1, 1]);
    let copies: Vec<u32> = pages.iter().map(|page| page.copies).collect();
    assert_eq!(copies, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 0, 0]);

    // Every field at once, on the back of a sheet.
    let samples = named("black_8");
    let bitmap = drawn(&page, samples);
    let mut settings = PwgPage::new(samples, RESOLUTION);
    settings.sides = PwgSides::TwoSidedShortEdge;
    settings.back = Some(PwgSheetBack::ManualTumble);
    settings.page_size = Some([179, 241]);
    settings.page_size_name = "custom_card_2.5x3.33in".to_owned();
    settings.leading_edge = Some(PwgEdge::ShortEdgeFirst);
    settings.orientation = PwgOrientation::ReverseLandscape;
    settings.media_color = "ivory".to_owned();
    settings.media_type = "stationery-letterhead".to_owned();
    settings.media_position = PwgMediaPosition::Tray(3);
    settings.media_weight = 120;
    settings.copies = 7;
    settings.cut_media = PwgWhen::AfterPage;
    settings.jog = PwgWhen::AfterSet;
    settings.insert_sheet = true;
    settings.quality = PwgQuality::High;
    settings.print_content_optimize = "text-and-graphic".to_owned();
    settings.rendering_intent = "relative-bpc".to_owned();
    let region = PixelRegion {
        x: 3,
        y: 5,
        width: 60,
        height: 100,
    };
    settings.image_box = PwgImageBox::Stated(region);
    settings.alternate_primary = [0x12, 0x34, 0xAB];
    let vendor = PwgVendor {
        identifier: 0x03F0,
        data: (0..=255).cycle().take(1088).collect(),
    };
    settings.vendor = Some(vendor.clone());
    let read = read_one(&bitmap, &settings);
    let (width, height) = (bitmap.width, bitmap.height);
    let turned: Vec<u8> = packed(&bitmap).iter().rev().map(|octet| !*octet).collect();
    let set = ReadPage {
        media_color: "ivory".to_owned(),
        media_type: "stationery-letterhead".to_owned(),
        print_content_optimize: "text-and-graphic".to_owned(),
        cut_media: 4,
        duplex: true,
        resolution: [RESOLUTION; 2],
        insert_sheet: true,
        jog: 3,
        leading_edge: 0,
        media_position: 22,
        media_weight: 120,
        copies: 7,
        orientation: 3,
        page_size: [179, 241],
        tumble: true,
        width,
        height,
        bits_per_color: 8,
        bits_per_pixel: 8,
        bytes_per_line: width,
        color_space: 3,
        colors: 1,
        total_pages: 1,
        transforms: [-1, -1],
        image_box: [width - 63, height - 105, width - 3, height - 5],
        alternate_primary: 0x0012_34AB,
        quality: 5,
        vendor: (0x03F0, vendor.data),
        rendering_intent: "relative-bpc".to_owned(),
        page_size_name: "custom_card_2.5x3.33in".to_owned(),
        bitmap: turned,
    };
    assert!(
        read == set,
        "{:?}",
        ReadPage {
            bitmap: Vec::new(),
            ..read
        }
    );
}

/// The bitmap of the standard's three samples: white, yellow, blue, green and red
/// by the letters.
const SAMPLE: [&str; 8] = [
    "wyyywwww", "ybywwwgw", "yywwwggg", "yyywwwgw", "wyyywwww", "wwwwwwww", "rrrrrrrr", "rrrrrrrr",
];

fn sample(format: PixelFormat, color: impl Fn(char) -> Vec<u8>) -> Bitmap {
    let mut bitmap = Bitmap {
        width: 8,
        height: 8,
        format,
        stride: 0,
        data: SAMPLE
            .iter()
            .flat_map(|row| row.chars())
            .flat_map(color)
            .collect(),
        warnings: Vec::new(),
        premultiplied: false,
        stats: None,
        space: BitmapSpace::Srgb,
    };
    bitmap.stride = 8 * bitmap.components();
    bitmap
}

/// The octets a stream has after the header of its one page.
fn lines(stream: &[u8]) -> &[u8] {
    &stream[4 + 1796..]
}

/// **The three bitmaps the standard codes as examples** (4.4.1 to 4.4.3) are
/// coded as it codes them, octet for octet.
#[test]
fn the_samples_of_the_standard_are_coded_as_it_codes_them() {
    // Figure 2: 23 by 8 pixels of a bit, 1 white, the 24th of each row 1 too.
    let white: Vec<u8> = [[0x8F, 0x78, 0xF7], [0x76, 0x77, 0x67]]
        .into_iter()
        .chain([[0x77; 3]; 4])
        .chain([[0x8E, 0x38, 0xE3], [0xFF; 3]])
        .flatten()
        .collect();
    let mut bilevel = document()
        .page(0)
        .expect("a page")
        .render_bilevel(&RenderOptions::default(), Screening::OrderedDither);
    (bilevel.width, bilevel.height, bilevel.stride) = (23, 8, 3);
    bilevel.data = white.iter().map(|octet| !octet).collect();
    let mut stream = PwgRaster::new(1);
    let settings = PwgPage::new(named("sgray_1"), 72);
    stream
        .add_bilevel(&bilevel, &settings)
        .expect("it is written");
    assert_eq!(
        lines(&stream.finish().expect("one page")),
        [
            0x00, 0xFE, 0x8F, 0x78, 0xF7, //
            0x00, 0xFE, 0x76, 0x77, 0x67, //
            0x03, 0x02, 0x77, //
            0x00, 0xFE, 0x8E, 0x38, 0xE3, //
            0x00, 0x02, 0xFF,
        ]
    );

    // Figure 3 in sRGB, 87 octets, and in inks, 108.
    let rgb = sample(PixelFormat::Rgb8, |letter| match letter {
        'w' => vec![0xFF, 0xFF, 0xFF],
        'y' => vec![0xFF, 0xFF, 0x00],
        'b' => vec![0x00, 0x00, 0xFF],
        'g' => vec![0x00, 0xFF, 0x00],
        _ => vec![0xFF, 0x00, 0x00],
    });
    let coded = one(&rgb, &PwgPage::new(named("srgb_8"), 72));
    let hex = "00 00FFFFFF 02FFFF00 03FFFFFF \
        00 FEFFFF000000FFFFFF00 02FFFFFF FF00FF00FFFFFF \
        00 01FFFF00 02FFFFFF 0200FF00 \
        00 02FFFF00 02FFFFFF FF00FF00FFFFFF \
        00 00FFFFFF 02FFFF00 03FFFFFF \
        00 07FFFFFF \
        01 07FF0000";
    assert_eq!(lines(&coded), octets(hex));
    assert_eq!(lines(&coded).len(), 87);

    let ink = sample(PixelFormat::CmykA8, |letter| match letter {
        'w' => vec![0x00, 0x00, 0x00, 0x00, 0xFF],
        'y' => vec![0x00, 0x00, 0xFF, 0x00, 0xFF],
        'b' => vec![0xFF, 0xFF, 0x00, 0x00, 0xFF],
        'g' => vec![0xFF, 0x00, 0xFF, 0x00, 0xFF],
        _ => vec![0x00, 0xFF, 0xFF, 0x00, 0xFF],
    });
    let coded = one(&ink, &PwgPage::new(named("cmyk_8"), 72));
    let hex = "00 0000000000 020000FF00 0300000000 \
        00 FE0000FF00FFFF00000000FF00 0200000000 FFFF00FF0000000000 \
        00 010000FF00 0200000000 02FF00FF00 \
        00 020000FF00 0200000000 FFFF00FF0000000000 \
        00 0000000000 020000FF00 0300000000 \
        00 0700000000 \
        01 0700FFFF00";
    assert_eq!(lines(&coded), octets(hex));
    assert_eq!(lines(&coded).len(), 108);
}

/// Octets written in hexadecimal, spaces between any two of them.
fn octets(hex: &str) -> Vec<u8> {
    let digits: Vec<u32> = hex.chars().filter_map(|c| c.to_digit(16)).collect();
    digits
        .chunks(2)
        .map(|pair| (pair[0] * 16 + pair[1]) as u8)
        .collect()
}

/// **A sheet's back** is written as its printer takes it: Table 9's transforms
/// for every pair of a way to turn a sheet over and a way to take its back, and
/// the bitmap, turned back by them, the front's; with a pixel of a bit, of an
/// octet and of four.
#[test]
fn the_back_of_a_sheet_is_turned_as_its_printer_takes_it() {
    use PwgSheetBack::{Flipped, ManualTumble, Normal, Rotated};
    use PwgSides::{OneSided, TwoSidedLongEdge, TwoSidedShortEdge};
    let table = [
        (OneSided, Flipped, [1, 1]),
        (TwoSidedLongEdge, Flipped, [1, -1]),
        (TwoSidedLongEdge, ManualTumble, [1, 1]),
        (TwoSidedLongEdge, Normal, [1, 1]),
        (TwoSidedLongEdge, Rotated, [-1, -1]),
        (TwoSidedShortEdge, Flipped, [-1, 1]),
        (TwoSidedShortEdge, ManualTumble, [-1, -1]),
        (TwoSidedShortEdge, Normal, [1, 1]),
        (TwoSidedShortEdge, Rotated, [1, 1]),
    ];
    let document = document();
    let page = document.page(0).expect("a page");
    for keyword in ["black_1", "sgray_8", "cmyk_8"] {
        let samples = named(keyword);
        let bitmap = drawn(&page, samples);
        assert_ne!(bitmap.width % 8, 0, "a row ends inside an octet");
        let mut settings = PwgPage::new(samples, RESOLUTION);
        settings.image_box = PwgImageBox::Measured;
        let front = read_one(&bitmap, &settings);
        for (sides, back, transforms) in table {
            settings.sides = sides;
            settings.back = Some(back);
            let read = read_one(&bitmap, &settings);
            assert_eq!(read.transforms, transforms, "{sides:?} {back:?}");
            assert_eq!(read.duplex, sides != OneSided);
            assert_eq!(read.tumble, sides == TwoSidedShortEdge);
            assert!(
                turned(&read) == front.bitmap,
                "{keyword} {sides:?} {back:?}"
            );
            let [left, top, right, bottom] = front.image_box;
            let (width, height) = (front.width, front.height);
            let [across, down] = transforms;
            let (left, right) = if across == 1 {
                (left, right)
            } else {
                (width - right, width - left)
            };
            let (top, bottom) = if down == 1 {
                (top, bottom)
            } else {
                (height - bottom, height - top)
            };
            assert_eq!(read.image_box, [left, top, right, bottom]);
        }
        // A front is never turned.
        settings.sides = TwoSidedLongEdge;
        settings.back = None;
        assert_eq!(read_one(&bitmap, &settings).transforms, [1, 1]);
    }
}

/// A page's bitmap with its transforms undone.
fn turned(page: &ReadPage) -> Vec<u8> {
    let (width, height) = (page.width as usize, page.height as usize);
    let line = page.bytes_per_line as usize;
    let bits = page.bits_per_pixel as usize;
    let mut out = vec![0u8; line * height];
    for y in 0..height {
        for x in 0..width {
            let from_x = if page.transforms[0] == 1 {
                x
            } else {
                width - 1 - x
            };
            let from_y = if page.transforms[1] == 1 {
                y
            } else {
                height - 1 - y
            };
            for bit in 0..bits {
                let from = from_y * line * 8 + from_x * bits + bit;
                let to = y * line * 8 + x * bits + bit;
                let set = page.bitmap[from / 8] >> (7 - from % 8) & 1;
                out[to / 8] |= set << (7 - to % 8);
            }
        }
    }
    out
}

/// **The image box that is found** is the least that has all that isn't paper,
/// and of an empty page there is none to be stated.
#[test]
fn the_image_box_has_what_is_on_the_page_and_no_more() {
    let document = document();
    let page = document.page(0).expect("a page");
    for keyword in [
        "black_1",
        "sgray_1",
        "sgray_8",
        "cmyk_8",
        "srgb_16",
        "adobe-rgb_8",
    ] {
        let samples = named(keyword);
        let bitmap = drawn(&page, samples);
        let mut settings = PwgPage::new(samples, RESOLUTION);
        assert_eq!(read_one(&bitmap, &settings).image_box, [0; 4], "not asked");
        settings.image_box = PwgImageBox::Measured;
        let read = read_one(&bitmap, &settings);
        let paper = if matches!(read.color_space, 3 | 6) {
            0
        } else {
            1
        };
        let mut found = [u32::MAX, u32::MAX, 0, 0];
        let (line, bits) = (read.bytes_per_line as usize, read.bits_per_pixel as usize);
        for y in 0..read.height as usize {
            for x in 0..read.width as usize {
                let marked = (0..bits).any(|bit| {
                    let at = y * line * 8 + x * bits + bit;
                    read.bitmap[at / 8] >> (7 - at % 8) & 1 != paper
                });
                if marked {
                    let (x, y) = (x as u32, y as u32);
                    found = [
                        found[0].min(x),
                        found[1].min(y),
                        found[2].max(x + 1),
                        found[3].max(y + 1),
                    ];
                }
            }
        }
        assert_eq!(read.image_box, found, "{keyword}");
        let mut empty = bitmap;
        let white = if samples.color_space == PwgColorSpace::Cmyk {
            0
        } else {
            0xFF
        };
        empty.data.iter_mut().for_each(|octet| *octet = white);
        assert_eq!(read_one(&empty, &settings).image_box, [0; 4]);
    }
}

/// **What a bitmap has other samples of** is re-expressed as
/// `Bitmap::converted` does, a wide one by its top bytes; and what its alpha
/// leaves open is paper.
#[test]
fn other_samples_are_re_expressed_on_paper() {
    let document = document();
    let page = document.page(0).expect("a page");
    let pixels = |bitmap: &Bitmap, keyword: &str| {
        read_one(bitmap, &PwgPage::new(named(keyword), RESOLUTION)).bitmap
    };
    let rgb = page.render(&options(PixelFormat::Rgb8));
    let bgr = page.render(&options(PixelFormat::Bgr8));
    let grey = packed(&rgb.converted(PixelFormat::Gray8, false).expect("a picture"));
    let ink = rgb
        .converted(PixelFormat::CmykA8, false)
        .expect("a picture");
    assert!(pixels(&bgr, "srgb_8") == packed(&rgb));
    assert!(pixels(&rgb, "sgray_8") == grey);
    assert!(pixels(&bgr, "sgray_8") == grey);
    assert!(pixels(&rgb, "cmyk_8") == inks(&ink, 1));
    let light = packed(&ink.converted(PixelFormat::Rgb8, false).expect("a picture"));
    assert!(pixels(&ink, "srgb_8") == light);
    let wide = page.render(&options(PixelFormat::Rgb16));
    let tops: Vec<u8> = packed(&wide).iter().step_by(2).copied().collect();
    assert!(pixels(&wide, "srgb_8") == tops);
    assert!(pixels(&page.render(&options(PixelFormat::Bgr16)), "srgb_16") == packed(&wide));
    // A grey of sixteen bits has the weights the eight-bit one has.
    let luma: Vec<u8> = packed(&wide)
        .chunks_exact(6)
        .map(|p| [0, 2, 4].map(|i| u32::from(u16::from_be_bytes([p[i], p[i + 1]]))))
        .map(|[r, g, b]| (299 * r + 587 * g + 114 * b + 500) / 1000)
        .flat_map(|v| (v as u16).to_be_bytes())
        .collect();
    let written = pixels(&wide, "sgray_16");
    let apart = written
        .chunks_exact(2)
        .zip(luma.chunks_exact(2))
        .all(|(a, b)| {
            let value = |v: &[u8]| i32::from(u16::from_be_bytes([v[0], v[1]]));
            (value(a) - value(b)).abs() <= 256
        });
    assert!(apart, "and are held to its bytes");

    // Half open to the paper: straight, premultiplied, and in ink.
    for (format, keyword) in [
        (PixelFormat::GrayA8, "sgray_8"),
        (PixelFormat::Rgba8, "srgb_8"),
        (PixelFormat::Bgra8, "srgb_8"),
        (PixelFormat::CmykA8, "cmyk_8"),
        (PixelFormat::Rgba16, "srgb_16"),
    ] {
        for premultiplied in [false, true] {
            let mut options = options(format);
            options.transparent = true;
            options.premultiplied = premultiplied;
            let bitmap = page.render(&options);
            assert_eq!(bitmap.premultiplied, premultiplied);
            let written = pixels(&bitmap, keyword);
            assert!(written == on_paper(&bitmap), "{format:?} {premultiplied}");
        }
    }
}

/// A bitmap with an alpha as it lies on white paper, by the arithmetic of the
/// documentation: the light or the ink that covers it, and the paper's between.
fn on_paper(bitmap: &Bitmap) -> Vec<u8> {
    let wide = matches!(bitmap.format, PixelFormat::Rgba16);
    let (octets, most) = if wide { (2, 65_535u64) } else { (1, 255) };
    let colors = bitmap.components() / octets - 1;
    let ink = bitmap.format == PixelFormat::CmykA8;
    let red_last = bitmap.format == PixelFormat::Bgra8;
    let mut out = Vec::new();
    for pixel in packed(bitmap).chunks_exact(bitmap.components()) {
        let sample = |i: usize| {
            let octets = &pixel[i * octets..(i + 1) * octets];
            octets
                .iter()
                .fold(0u64, |value, octet| value << 8 | u64::from(*octet))
        };
        let alpha = sample(colors);
        for i in 0..colors {
            let value = sample(if red_last { 2 - i } else { i });
            let laid = match (ink, bitmap.premultiplied) {
                (false, false) => most - ((most - value) * alpha + most / 2) / most,
                (false, true) => value + most - alpha,
                (true, false) => (value * alpha + most / 2) / most,
                (true, true) => value,
            };
            out.extend_from_slice(&laid.to_be_bytes()[8 - octets..]);
        }
    }
    out
}

/// **The plates of a page** are the colorants of a device: as many as there are,
/// each a tint; and the four of the process are `cmyk_8`.
#[test]
fn plates_are_the_colorants_of_a_device() {
    let document = document();
    let page = document.page(0).expect("a page");
    let mut asked = SeparationOptions {
        render: options(PixelFormat::Rgb8),
        ..SeparationOptions::default()
    };
    let write = |plates: &Separations, keyword: &str| {
        let mut stream = PwgRaster::new(0);
        stream
            .add_separations(plates, &PwgPage::new(named(keyword), RESOLUTION))
            .map(|()| read(&stream.finish().expect("no number is stated")).remove(0))
    };
    let interleaved = |plates: &Separations| -> Vec<u8> {
        let pixels = 0..(plates.width * plates.height) as usize;
        let alpha = |i: usize| {
            plates
                .alpha
                .as_ref()
                .map_or(255, |alpha| u32::from(alpha[i]))
        };
        pixels
            .flat_map(|i| {
                plates
                    .plates
                    .iter()
                    .map(move |plate| ((u32::from(plate.tints[i]) * alpha(i) + 127) / 255) as u8)
            })
            .collect()
    };
    let plates = page.separations(&asked);
    assert_eq!(plates.plates.len(), 5, "four inks and the orange");
    let five = write(&plates, "device5_8").expect("five colorants");
    assert_eq!((five.color_space, five.colors), (52, 5));
    assert_eq!(five.total_pages, 0, "their number is not stated");
    assert!(five.bitmap == interleaved(&plates));
    for wrong in ["device4_8", "device5_16", "cmyk_8", "black_8", "srgb_8"] {
        let refused = write(&plates, wrong).expect_err(wrong);
        assert_eq!(refused, PwgError::Samples(named(wrong)));
    }
    let mut four = plates.clone();
    four.plates.truncate(4);
    let inked = write(&four, "cmyk_8").expect("the inks of the process");
    assert!(inked.bitmap == interleaved(&four));
    four.plates.drain(..3);
    let black = write(&four, "black_8").expect("the one black plate");
    assert!(black.bitmap == four.plates[0].tints);

    asked.render.transparent = true;
    let open = page.separations(&asked);
    assert!(open.alpha.is_some());
    let written = write(&open, "device5_8").expect("five colorants");
    assert!(written.bitmap == interleaved(&open));

    // Plates of a caller's own are written as a page's are, and one that has fewer
    // tints than there are pixels is refused.
    let own = |tints: &[u8]| {
        let plate = Plate::new(b"Black".to_vec(), PlateKind::Process, tints.to_vec());
        Separations::new(3, 2, vec![plate])
    };
    let tints = [0, 255, 128, 7, 7, 9];
    let written = write(&own(&tints), "black_8").expect("a black plate");
    assert!(written.bitmap == tints);
    let refused = write(&own(&tints[..5]), "black_8").expect_err("a pixel has no tint");
    assert_eq!(refused, PwgError::Picture);
}

/// Adobe RGB (1998)'s primaries as its specification has them in a profile
/// (4.3.7.3), under its gamma.
fn adobe_profile() -> Vec<u8> {
    icc_profile(
        b"mntr",
        b"RGB ",
        &[
            (*b"rXYZ", xyz_tag(0.609_74, 0.311_11, 0.019_47)),
            (*b"gXYZ", xyz_tag(0.205_28, 0.625_67, 0.060_87)),
            (*b"bXYZ", xyz_tag(0.149_19, 0.063_22, 0.744_57)),
            (*b"rTRC", gamma_tag(2.199_218_75)),
            (*b"gTRC", gamma_tag(2.199_218_75)),
            (*b"bTRC", gamma_tag(2.199_218_75)),
            (*b"wtpt", xyz_tag(0.9642, 1.0, 0.8249)),
        ],
    )
}

/// A grey profile whose curve is sRGB's, by its table.
fn screen_grey() -> Vec<u8> {
    let points: Vec<u16> = (0..=1023u32)
        .map(|i| (screen_light(f64::from(i) / 1023.0) * 65_535.0).round() as u16)
        .collect();
    icc_profile(
        b"mntr",
        b"GRAY",
        &[
            (*b"kTRC", sampled_curve(&points)),
            (*b"wtpt", xyz_tag(0.9642, 1.0, 0.8249)),
        ],
    )
}

/// The light of a channel of sRGB (IEC 61966-2-1).
fn screen_light(v: f64) -> f64 {
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// **The values of a destination** are written as they are for the space they
/// are values of, and for no other; and a page of sRGB is taken into Adobe RGB.
#[test]
fn a_destination_s_values_are_written_for_their_own_space() {
    let document = document();
    let page = document.page(0).expect("a page");
    let through = |profile: &[u8], format: PixelFormat| {
        let mut options = options(format);
        options.destination = Some(IccDestination::new(profile).expect("a destination"));
        page.render(&options)
    };
    let write = |bitmap: &Bitmap, keyword: &str| {
        let mut stream = PwgRaster::new(1);
        stream
            .add(bitmap, &PwgPage::new(named(keyword), RESOLUTION))
            .map(|()| read(&stream.finish().expect("one page")).remove(0).bitmap)
    };
    let every = [
        "black_8",
        "sgray_8",
        "srgb_8",
        "adobe-rgb_8",
        "rgb_8",
        "cmyk_8",
        "device3_8",
    ];
    let cases = [
        (
            through(&adobe_profile(), PixelFormat::Rgb8),
            vec!["adobe-rgb_8", "rgb_8"],
        ),
        (
            through(tinker_pdf::SRGB_PROFILE, PixelFormat::Bgr8),
            vec!["srgb_8", "rgb_8"],
        ),
        (through(&rgb_profile(), PixelFormat::Rgb8), vec!["rgb_8"]),
        (
            through(&screen_grey(), PixelFormat::Gray8),
            vec!["black_8", "sgray_8"],
        ),
        (
            through(&grey_profile(), PixelFormat::Gray8),
            vec!["black_8"],
        ),
        (
            through(&cmyk_proof_profile(), PixelFormat::CmykA8),
            vec!["cmyk_8"],
        ),
    ];
    for (bitmap, held) in &cases {
        assert!(matches!(bitmap.space, BitmapSpace::Device { .. }));
        for keyword in every {
            let written = write(bitmap, keyword);
            if !held.contains(&keyword) {
                assert_eq!(written, Err(PwgError::Samples(named(keyword))));
                continue;
            }
            let mut pixels = match bitmap.format {
                PixelFormat::CmykA8 => inks(bitmap, 1),
                _ => packed(bitmap),
            };
            if keyword == "black_8" {
                pixels.iter_mut().for_each(|octet| *octet = !*octet);
            }
            if bitmap.format == PixelFormat::Bgr8 {
                pixels.chunks_exact_mut(3).for_each(<[u8]>::reverse);
            }
            assert!(written.expect(keyword) == pixels, "{keyword}");
        }
    }

    // Out of sRGB, by the two encodings' own definitions: each byte is the
    // nearest one to its channel's light, to within what the digits the
    // standards print of their matrices leave off.
    const PRINTED: f64 = 0.000_5;
    let rgb = page.render(&options(PixelFormat::Rgb8));
    let written = write(&rgb, "adobe-rgb_8").expect("light");
    let light = |byte: f64| (byte / 255.0).clamp(0.0, 1.0).powf(2.199_218_75);
    for (from, to) in packed(&rgb).chunks_exact(3).zip(written.chunks_exact(3)) {
        for (channel, asked) in adobe([from[0], from[1], from[2]]).into_iter().enumerate() {
            let byte = f64::from(to[channel]);
            let held = light(byte - 0.5) - PRINTED..light(byte + 0.5) + PRINTED;
            assert!(
                held.contains(&asked),
                "{from:?} is {to:?}, not {asked} in {channel}"
            );
        }
    }
    // And the same light at sixteen bits.
    let wide = page.render(&options(PixelFormat::Rgb16));
    let deep = write(&wide, "adobe-rgb_16").expect("light");
    for (shallow, deep) in written.iter().zip(deep.chunks_exact(2)) {
        let off = f64::from(*shallow) * 257.0 - f64::from(u16::from_be_bytes([deep[0], deep[1]]));
        assert!(off.abs() <= 3.0 * 257.0, "{shallow} and {deep:?}");
    }
}

/// The light of an sRGB colour in Adobe RGB (1998)'s primaries, each channel 0 to
/// 1: by IEC 61966-2-1 as XYZ of D65, and from there by 4.3.4.1 of the other.
fn adobe(srgb: [u8; 3]) -> [f64; 3] {
    let light = srgb.map(|v| screen_light(f64::from(v) / 255.0));
    let times = |matrix: [[f64; 3]; 3], v: [f64; 3]| {
        matrix.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
    };
    let xyz = times(
        [
            [0.4124, 0.3576, 0.1805],
            [0.2126, 0.7152, 0.0722],
            [0.0193, 0.1192, 0.9505],
        ],
        light,
    );
    times(
        [
            [2.041_59, -0.565_01, -0.344_73],
            [-0.969_24, 1.875_97, 0.041_56],
            [0.013_44, -0.118_36, 1.015_17],
        ],
        xyz,
    )
    .map(|v| v.clamp(0.0, 1.0))
}

// ---- a page in bands ------------------------------------------------------------

/// **A page rendered in bands** makes the stream the page drawn whole makes,
/// one page after another, whatever the header has to know first.
#[test]
fn a_page_in_bands_makes_the_stream_of_the_page_drawn_whole() {
    let document = document();
    let page = document.page(0).expect("a page");
    let keywords = [
        "sgray_8",
        "black_1",
        "srgb_16",
        "cmyk_8",
        "adobe-rgb_8",
        "sgray_1",
    ];
    let mut pages = Vec::new();
    for (i, keyword) in keywords.into_iter().enumerate() {
        let mut settings = PwgPage::new(named(keyword), RESOLUTION);
        settings.media_weight = 70 + i as u32;
        settings.screening = Screening::ErrorDiffusion;
        pages.push(settings.clone());
        settings.image_box = PwgImageBox::Measured;
        pages.push(settings.clone());
        settings.sides = PwgSides::TwoSidedLongEdge;
        settings.back = Some(PwgSheetBack::Flipped);
        settings.image_box = PwgImageBox::Unknown;
        pages.push(settings);
    }
    let mut stream = PwgRaster::new(pages.len() as u32);
    let mut sink = PwgSink::new(pages.len() as u32, pages[0].clone(), Vec::new());
    let mut taken = Vec::new();
    for settings in &pages {
        let format = settings.samples.pixel_format().expect("a format");
        stream
            .add(&page.render(&options(format)), settings)
            .expect("it is written");
        taken.extend(stream.take());
        sink.describe(settings.clone());
        page.render_into(&options(format), 37, &mut sink)
            .expect("it is written");
    }
    taken.extend(stream.finish().expect("as many pages"));
    let banded = sink.finish().expect("as many pages");
    assert!(banded == taken, "the two streams differ");
    assert_eq!(read(&banded).len(), pages.len());
}

/// A sink refuses what the stream does, with the same error in it and nothing
/// written, and a page of another number than was said.
#[test]
fn a_sink_refuses_what_the_stream_does() {
    let document = document();
    let page = document.page(0).expect("a page");
    let mut settings = PwgPage::new(named("sgray_8"), RESOLUTION);
    settings.copies = 2;
    let mut wrong = settings.clone();
    wrong.page_size = Some([595, 842]);
    let mut sink = PwgSink::new(2, wrong, Vec::new());
    let grey = options(PixelFormat::Gray8);
    let refused = page
        .render_into(&grey, 0, &mut sink)
        .expect_err("another size");
    assert_eq!(refused.kind(), std::io::ErrorKind::InvalidInput);
    let error = refused.into_inner().expect("an error in it");
    let held = error
        .downcast_ref::<PwgError>()
        .expect("the stream's error");
    assert_eq!(*held, PwgError::PageSize { bitmap: SIZE });
    sink.describe(settings);
    page.render_into(&grey, 0, &mut sink)
        .expect("it is written");
    let short = sink.finish().expect_err("one page of two");
    let error = short.into_inner().expect("an error in it");
    assert_eq!(
        error.downcast_ref::<PwgError>(),
        Some(&PwgError::Pages {
            stated: 2,
            written: 1
        })
    );
    // A stream of no page is the word it begins with.
    let empty = PwgSink::new(0, PwgPage::new(named("sgray_8"), 72), Vec::new());
    assert_eq!(empty.finish().expect("no page"), b"RaS2");
    assert_eq!(PwgRaster::new(0).finish(), Ok(b"RaS2".to_vec()));
}

// ---- what isn't so --------------------------------------------------------------

/// **A header that says what isn't so of its bitmap is refused**, each case by
/// an error that names it, and the stream is as it was.
#[test]
fn a_header_that_says_what_is_not_so_is_refused() {
    let document = document();
    let page = document.page(0).expect("a page");
    let bitmap = page.render(&options(PixelFormat::Gray8));
    let right = PwgPage::new(named("sgray_8"), RESOLUTION);
    let mut stream = PwgRaster::new(1);
    let mut refuse = |change: &dyn Fn(&mut PwgPage), error: PwgError| {
        let mut wrong = right.clone();
        change(&mut wrong);
        assert_eq!(stream.add(&bitmap, &wrong), Err(error.clone()));
        assert!(!error.to_string().is_empty());
    };
    let size = || PwgError::PageSize { bitmap: SIZE };
    refuse(&|page| page.cross_feed_resolution = 0, PwgError::Resolution);
    refuse(&|page| page.feed_resolution = 0, PwgError::Resolution);
    // Half the resolution would be twice the page.
    refuse(&|page| page.page_size = Some([90, 120]), size());
    refuse(&|page| page.page_size = Some([240, 180]), size());
    refuse(&|page| page.page_size = Some([180, 0]), size());
    refuse(
        &|page| page.page_size_name = "iso_a4_210x297mm".to_owned(),
        size(),
    );
    refuse(
        &|page| page.leading_edge = Some(PwgEdge::LongEdgeFirst),
        PwgError::LeadingEdge(PwgEdge::LongEdgeFirst),
    );
    let whole = PixelRegion {
        x: 0,
        y: 0,
        width: bitmap.width,
        height: bitmap.height,
    };
    for region in [
        PixelRegion { x: 1, ..whole },
        PixelRegion { y: 1, ..whole },
        PixelRegion { width: 0, ..whole },
        PixelRegion { height: 0, ..whole },
        PixelRegion {
            x: u32::MAX,
            ..whole
        },
    ] {
        refuse(
            &|page| page.image_box = PwgImageBox::Stated(region),
            PwgError::ImageBox(region),
        );
    }
    let long = "n".repeat(64);
    refuse(
        &|page| page.media_color = long.clone(),
        PwgError::Text("MediaColor"),
    );
    refuse(
        &|page| page.media_type = "\u{e9}tiquette".to_owned(),
        PwgError::Text("MediaType"),
    );
    refuse(
        &|page| page.print_content_optimize = "a\0b".to_owned(),
        PwgError::Text("PrintContentOptimize"),
    );
    refuse(
        &|page| page.rendering_intent = long.clone(),
        PwgError::Text("RenderingIntent"),
    );
    refuse(
        &|page| page.page_size_name = long.clone(),
        PwgError::Text("PageSizeName"),
    );
    for position in [
        PwgMediaPosition::Tray(0),
        PwgMediaPosition::Tray(21),
        PwgMediaPosition::Roll(0),
        PwgMediaPosition::Roll(11),
    ] {
        refuse(
            &|page| page.media_position = position,
            PwgError::MediaPosition(position),
        );
    }
    let vendor = PwgVendor {
        identifier: 1,
        data: vec![0; 1089],
    };
    refuse(
        &|page| page.vendor = Some(vendor.clone()),
        PwgError::VendorData(1089),
    );
    let no_such = [
        (PwgColorSpace::Srgb, 1),
        (PwgColorSpace::Sgray, 4),
        (PwgColorSpace::Device(0), 8),
        (PwgColorSpace::Device(16), 8),
    ];
    for (color_space, bits_per_color) in no_such {
        let samples = PwgType {
            color_space,
            bits_per_color,
        };
        assert_eq!(samples.keyword(), None);
        refuse(&|page| page.samples = samples, PwgError::Type(samples));
    }
    // Sixteen bits of eight, and colorants of a bitmap.
    for keyword in ["sgray_16", "device1_8"] {
        let samples = named(keyword);
        refuse(&|page| page.samples = samples, PwgError::Samples(samples));
    }
    // A colour in place of black for a page of several.
    let red = [200, 0, 0];
    refuse(
        &|page| {
            page.samples = named("srgb_8");
            page.alternate_primary = red;
        },
        PwgError::AlternatePrimary(red),
    );
    let mut cut = bitmap.clone();
    cut.data.pop();
    let mut flat = bitmap.clone();
    flat.height = 0;
    for wrong in [&cut, &flat] {
        assert_eq!(stream.add(wrong, &right), Err(PwgError::Picture));
    }
    let deep = page.render_bilevel(&options(PixelFormat::Gray8), Screening::OrderedDither);
    let samples = PwgError::Samples(right.samples);
    assert_eq!(stream.add_bilevel(&deep, &right), Err(samples));
    // What is so: every edge of the rules above, and a stream that has nothing
    // of all that was refused.
    let mut edge = right.clone();
    edge.page_size = Some([0, 0]);
    edge.page_size_name = "custom_poster-card_63.5x84.7mm".to_owned();
    edge.image_box = PwgImageBox::Stated(whole);
    edge.media_color = "n".repeat(63);
    edge.media_position = PwgMediaPosition::Roll(10);
    stream.add(&bitmap, &edge).expect("it is written");
    let read = read(&stream.finish().expect("one page")).remove(0);
    assert_eq!(read.page_size, [0, 0]);
    assert_eq!(read.image_box, [0, 0, bitmap.width, bitmap.height]);
    assert_eq!(read.media_color.len(), 63);
    assert_eq!(read.media_position, 49);
    assert!(read.bitmap == packed(&bitmap));
}

/// A page that is wider than it is tall goes in by its long edge, a name's two
/// sides may be the other way about, and the two resolutions are each their own.
#[test]
fn a_page_on_its_side_goes_in_by_its_long_edge() {
    let document = document();
    let page = document.page(0).expect("a page");
    let mut across = page.render(&options(PixelFormat::Gray8));
    // The same pixels read as rows of another length: 275 by 367 as 367 by 275.
    (across.width, across.height) = (across.height, across.width);
    across.stride = across.width as usize;
    let mut settings = PwgPage::new(named("sgray_8"), RESOLUTION);
    settings.page_size_name = "custom_poster-card_63.5x84.7mm".to_owned();
    let read = read_one(&across, &settings);
    assert_eq!((read.leading_edge, read.page_size), (1, [240, 180]));
    settings.feed_resolution = RESOLUTION / 2;
    settings.page_size_name.clear();
    let read = read_one(&across, &settings);
    assert_eq!(read.resolution, [110, 55]);
    assert_eq!((read.leading_edge, read.page_size), (0, [240, 360]));
}

// ---- on every target --------------------------------------------------------------

/// The SHA-256 of a stream of a page in every kind of samples, which
/// [`a_page_of_pwg_raster_is_the_same_on_every_target`] holds.
const STREAM: &str = "5b64744e1c409b138f2130c822228f8dcc25ef3c41b0483b917b89622720e359";

/// **A stream of PWG Raster is the same bytes on every target**: a page as grey,
/// light, ink, bits, plates and Adobe RGB, at eight bits and sixteen.
#[test]
fn a_page_of_pwg_raster_is_the_same_on_every_target() {
    let document = document();
    let page = document.page(0).expect("a page");
    let mut stream = PwgRaster::new(0);
    for keyword in [
        "sgray_1",
        "black_8",
        "srgb_8",
        "cmyk_8",
        "adobe-rgb_8",
        "adobe-rgb_16",
        "sgray_16",
    ] {
        let mut settings = PwgPage::new(named(keyword), RESOLUTION);
        settings.image_box = PwgImageBox::Measured;
        settings.sides = PwgSides::TwoSidedLongEdge;
        settings.back = Some(PwgSheetBack::Rotated);
        stream
            .add(&drawn(&page, settings.samples), &settings)
            .expect("it is written");
    }
    let plates = page.separations(&SeparationOptions {
        render: options(PixelFormat::Rgb8),
        ..SeparationOptions::default()
    });
    let settings = PwgPage::new(named("device5_8"), RESOLUTION);
    stream
        .add_separations(&plates, &settings)
        .expect("it is written");
    let stream = stream.finish().expect("no number is stated");
    assert_eq!(read(&stream).len(), 8);
    let digest = tinker_pdf_crypto::sha2::sha256(&stream);
    let hash: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    assert_eq!(hash, STREAM);
}
