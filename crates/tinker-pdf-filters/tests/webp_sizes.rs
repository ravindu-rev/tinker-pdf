//! What the WebP encoder makes of pictures this repository holds, beside what
//! the PNG encoder does.
//!
//! `webp_sizes.tsv` has a row for each: the picture, its sides, and the bytes of
//! its file by `png_encode` and by `webp_encode_lossless` at each effort. Both
//! are given the narrowest samples that hold the picture. The table is the list
//! of pictures too: pages the engine drew, pictures other encoders wrote, and
//! what a lossy coding left of some. Ruling 16 has the figures there and in no
//! doc.
//!
//! A picture that changes, or an encoder that writes something else, is weighed
//! again by
//!
//! ```text
//! cargo test --release -p tinker-pdf-filters --test webp_sizes -- --ignored webp_sizes --exact
//! ```
//!
//! which reads the names from the table and writes it.

use std::path::Path;

use tinker_pdf_filters::{
    bmp_decode, netpbm_decode, png_decode, png_encode, webp_decode, webp_encode_lossless,
    ImagePixels, Limits, NetpbmColour, PngColour, PngSource, WebpEffort, WebpLosslessOptions,
    WebpSamples, WebpSource,
};

const TABLE: &str = include_str!("webp_sizes.tsv");
const HEADER: &str = "picture\twidth\theight\tPNG\tWebP, Fast\tWebP, Ratio\tWebP, Dense";

/// A picture and its narrowest samples.
struct Picture {
    width: u32,
    height: u32,
    colour: PngColour,
    data: Vec<u8>,
}

/// The committed picture `name`, a path from the repository's root.
fn picture(name: &str) -> Picture {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(name);
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{name}: {error}"));
    let limits = Limits::new(1 << 28);
    let of_pixels = |pixels: &ImagePixels, count: usize| -> Vec<[u8; 4]> {
        let of = (0..count).map(|at| pixels.rgba_at(at).expect("a pixel"));
        of.collect()
    };
    let (width, height, pixels) = match name.rsplit('.').next() {
        Some("ppm" | "pgm") => {
            let image = netpbm_decode(&bytes, &limits).expect("a Netpbm picture");
            let pixels = match image.colour {
                NetpbmColour::Grey => image.data.iter().map(|&g| [g, g, g, 255]).collect(),
                NetpbmColour::Rgb => {
                    let rgb = image.data.chunks_exact(3);
                    rgb.map(|rgb| [rgb[0], rgb[1], rgb[2], 255]).collect()
                }
                other => panic!("{name}: {other:?}"),
            };
            (image.width, image.height, pixels)
        }
        Some("png") => {
            let image = png_decode(&bytes, &limits).expect("a PNG");
            assert_eq!(image.bits_per_component, 8, "{name}");
            let samples = image.data.chunks_exact(image.colour.components() as usize);
            let pixels = samples.map(|samples| match *samples {
                [g] => [g, g, g, 255],
                [g, a] => [g, g, g, a],
                [r, g, b] => [r, g, b, 255],
                [r, g, b, a] => [r, g, b, a],
                _ => panic!("{name}: a pixel of {} samples", samples.len()),
            });
            (image.width, image.height, pixels.collect())
        }
        Some("webp") => {
            let image = webp_decode(&bytes, &limits).expect("a WebP");
            let count = image.width as usize * image.height as usize;
            (image.width, image.height, of_pixels(&image.pixels, count))
        }
        Some("bmp") => {
            let image = bmp_decode(&bytes, &limits).expect("a BMP");
            let count = image.width as usize * image.height as usize;
            (image.width, image.height, of_pixels(&image.pixels, count))
        }
        _ => panic!("{name}: no picture this test reads"),
    };
    let opaque = pixels.iter().all(|pixel| pixel[3] == 255);
    let grey = pixels.iter().all(|&[r, g, b, _]| r == g && g == b);
    let (colour, held): (_, &[usize]) = match (grey, opaque) {
        (true, true) => (PngColour::Grey, &[0]),
        (true, false) => (PngColour::GreyAlpha, &[0, 3]),
        (false, true) => (PngColour::Rgb, &[0, 1, 2]),
        (false, false) => (PngColour::Rgba, &[0, 1, 2, 3]),
    };
    let data = pixels
        .iter()
        .flat_map(|pixel| held.iter().map(|&at| pixel[at]));
    Picture {
        width,
        height,
        colour,
        data: data.collect(),
    }
}

impl Picture {
    fn stride(&self) -> usize {
        self.width as usize * self.colour.components() as usize
    }

    /// The length of the picture as a PNG.
    fn png(&self) -> usize {
        let source = PngSource {
            width: self.width,
            height: self.height,
            colour: self.colour,
            stride: self.stride(),
            data: &self.data,
        };
        png_encode(&source).expect("a PNG").len()
    }

    /// The length of the picture as a WebP, which reads back as the picture.
    fn webp(&self, effort: WebpEffort) -> usize {
        let samples = match self.colour {
            PngColour::Grey => WebpSamples::Grey,
            PngColour::GreyAlpha => WebpSamples::GreyAlpha,
            PngColour::Rgb => WebpSamples::Rgb,
            PngColour::Rgba => WebpSamples::Rgba,
        };
        let source = WebpSource {
            width: self.width,
            height: self.height,
            samples,
            stride: self.stride(),
            data: &self.data,
        };
        let options = WebpLosslessOptions {
            effort,
            ..WebpLosslessOptions::default()
        };
        let file = webp_encode_lossless(&source, &options).expect("a WebP");
        let image = webp_decode(&file, &Limits::new(1 << 28)).expect("it decodes");
        assert!(image.complete && image.warnings.is_empty());
        let per_pixel = samples.per_pixel();
        for (at, pixel) in self.data.chunks_exact(per_pixel).enumerate() {
            let read = image.pixels.rgba_at(at).expect("a pixel");
            let same = match *pixel {
                [g] => read == [g, g, g, 255],
                [g, a] => read == [g, g, g, a],
                [r, g, b] => read == [r, g, b, 255],
                _ => read == *pixel,
            };
            assert!(same, "pixel {at}: {read:?} of {pixel:?}");
        }
        file.len()
    }

    /// A row's figures: the sides, and the lengths of the files.
    fn row(&self) -> Vec<usize> {
        let mut row = vec![self.width as usize, self.height as usize, self.png()];
        row.extend(WebpEffort::ALL.map(|effort| self.webp(effort)));
        row
    }
}

/// The table's rows: each picture and its figures.
fn table() -> Vec<(&'static str, Vec<usize>)> {
    let mut lines = TABLE.lines();
    assert_eq!(lines.next(), Some(HEADER));
    let rows = lines.map(|line| {
        let (name, figures) = line.split_once('\t').expect("a picture and its figures");
        let figures = figures.split('\t').map(|n| n.parse().expect("a number"));
        (name, figures.collect())
    });
    rows.collect()
}

#[test]
#[ignore = "the census: writes webp_sizes.tsv, which is committed"]
fn webp_sizes() {
    let mut written = format!("{HEADER}\n");
    for (name, _) in table() {
        let row: Vec<String> = picture(name).row().iter().map(usize::to_string).collect();
        println!("webp-sizes {name}: {}", row.join(", "));
        written.push_str(&format!("{name}\t{}\n", row.join("\t")));
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/webp_sizes.tsv");
    std::fs::write(&path, written).expect("the table is written beside this file");
}

/// **The committed table is what the encoders write**: every row's PNG and
/// fastest WebP weighed again, and a small picture's at every effort. No WebP
/// is larger than the PNG, nor than one of a faster effort.
#[test]
fn the_table_is_what_the_encoders_write() {
    /// The most pixels that every effort is run over again.
    const SMALL: usize = 2_500;
    const AGAIN: &str = "if the encoder or the picture changed on purpose, write the table \
                         again: the head of this file has the command";
    let rows = table();
    assert!(rows.len() > 20);
    for (name, row) in rows {
        let [width, height, png, webp @ ..] = &row[..] else {
            panic!("{name}: a short row");
        };
        assert_eq!(webp.len(), WebpEffort::ALL.len(), "{name}");
        assert!(webp[0] <= *png, "{name}: a WebP larger than the PNG");
        assert!(webp.windows(2).all(|pair| pair[1] <= pair[0]), "{name}");
        let picture = picture(name);
        let sides = (picture.width as usize, picture.height as usize);
        assert_eq!(sides, (*width, *height), "{name}: {AGAIN}");
        assert_eq!(picture.png(), *png, "{name}: {AGAIN}");
        let small = width * height <= SMALL;
        let efforts = WebpEffort::ALL.into_iter().zip(webp);
        for (effort, &bytes) in efforts.take(if small { 3 } else { 1 }) {
            assert_eq!(picture.webp(effort), bytes, "{name}, {effort:?}: {AGAIN}");
        }
    }
}
