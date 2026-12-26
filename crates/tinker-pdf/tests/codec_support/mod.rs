//! Images in the codecs' own formats, made byte by byte for the tests that
//! read them out of a PDF: a JPEG frame of any number of components at either
//! precision, a lossless one of any samples, and the JP2 boxes that say what a
//! codestream's channels are.

#![allow(dead_code)]

/// An `APP14` segment that is Adobe's, its transform flag `flag`: the name, a
/// version, two flag words and the flag (ISO/IEC 10918-6, 6.5.3).
fn adobe(flag: u8) -> Vec<u8> {
    [&b"Adobe\x00\x64\x00\x00\x00\x00"[..], &[flag]].concat()
}

/// An 8 by 8 frame of `precision` bits, each component flat at its DC in
/// `dcs`, under Adobe's marker with the flag `flag` where it has one: an
/// extended sequential frame in one scan, quantised by sixteens so that a DC
/// moves a component by about twice itself from the middle level.
pub fn flat_jpeg(dcs: &[i32], precision: u8, flag: Option<u8>) -> Vec<u8> {
    let segment = |out: &mut Vec<u8>, code: u8, body: &[u8]| {
        out.extend_from_slice(&[0xFF, code]);
        out.extend_from_slice(&((body.len() + 2) as u16).to_be_bytes());
        out.extend_from_slice(body);
    };
    let mut out = vec![0xFF, 0xD8];
    if let Some(flag) = flag {
        segment(&mut out, 0xEE, &adobe(flag));
    }
    segment(&mut out, 0xDB, &[&[0u8][..], &[16; 64]].concat());
    let mut header = vec![precision, 0, 8, 0, 8, dcs.len() as u8];
    let mut scan = vec![dcs.len() as u8];
    for id in 1..=dcs.len() as u8 {
        header.extend_from_slice(&[id, 0x11, 0]);
        scan.extend_from_slice(&[id, 0x00]);
    }
    segment(&mut out, 0xC1, &header);
    // Every DC category in four bits, and the end of a block in one.
    let mut counts = [0u8; 16];
    counts[3] = 15;
    let categories: Vec<u8> = (0..15).collect();
    segment(
        &mut out,
        0xC4,
        &[&[0x00], &counts[..], &categories].concat(),
    );
    counts = [0; 16];
    counts[0] = 1;
    segment(&mut out, 0xC4, &[&[0x10], &counts[..], &[0]].concat());
    scan.extend_from_slice(&[0, 63, 0]);
    segment(&mut out, 0xDA, &scan);

    let mut bits: String = dcs
        .iter()
        .map(|&dc| {
            // F.1.2.1.1: the category, then its low bits, one less for a
            // negative difference.
            let size = 32 - dc.unsigned_abs().leading_zeros();
            let low = (if dc < 0 { dc - 1 } else { dc }) & ((1 << size) - 1);
            let field = (0..size).rev().map(|bit| ((low >> bit) & 1).to_string());
            format!("{size:04b}{}0", field.collect::<String>())
        })
        .collect();
    while bits.len() % 8 != 0 {
        bits.push('1');
    }
    for byte in bits.as_bytes().chunks(8) {
        let byte = byte.iter().fold(0u8, |v, b| (v << 1) | (b - b'0'));
        out.push(byte);
        if byte == 0xFF {
            out.push(0);
        }
    }
    out.extend_from_slice(&[0xFF, 0xD9]);
    out
}

/// A `width` by `height` frame of the lossless process (T.81 Annex H, SOF3) of
/// `precision` bits, its samples `samples`, interleaved and as many a pixel as it
/// has components, under Adobe's marker with the flag `flag` where it has one: one
/// scan, each sample predicted from the one to its left and the first of a line
/// from the one above it.
pub fn lossless_jpeg(
    (width, height): (usize, usize),
    precision: u8,
    samples: &[u16],
    flag: Option<u8>,
) -> Vec<u8> {
    let components = samples.len() / (width * height);
    let segment = |out: &mut Vec<u8>, code: u8, body: &[u8]| {
        out.extend_from_slice(&[0xFF, code]);
        out.extend_from_slice(&((body.len() + 2) as u16).to_be_bytes());
        out.extend_from_slice(body);
    };
    let mut out = vec![0xFF, 0xD8];
    if let Some(flag) = flag {
        segment(&mut out, 0xEE, &adobe(flag));
    }
    let [[tall, high], [wide, low]] = [height, width].map(|size| (size as u16).to_be_bytes());
    let mut header = vec![precision, tall, high, wide, low, components as u8];
    let mut scan = vec![components as u8];
    for id in 1..=components as u8 {
        header.extend_from_slice(&[id, 0x11, 0]);
        scan.extend_from_slice(&[id, 0x00]);
    }
    segment(&mut out, 0xC3, &header);
    // Every category of Table H.2 in five bits.
    let mut counts = [0u8; 16];
    counts[4] = 17;
    let categories: Vec<u8> = (0..17).collect();
    segment(
        &mut out,
        0xC4,
        &[&[0x00], &counts[..], &categories].concat(),
    );
    scan.extend_from_slice(&[1, 0, 0]);
    segment(&mut out, 0xDA, &scan);

    let mut bits = String::new();
    for (at, &sample) in samples.iter().enumerate() {
        let line = width * components;
        let predicted = match (at / line, at % line < components) {
            (0, true) => 1 << (precision - 1),
            (_, true) => i64::from(samples[at - line]),
            _ => i64::from(samples[at - components]),
        };
        // Modulo 2^16, in -32 767..=32 768.
        let difference = match (i64::from(sample) - predicted).rem_euclid(1 << 16) {
            past @ 32_769.. => past - (1 << 16),
            difference => difference,
        };
        let size = 64 - difference.unsigned_abs().leading_zeros();
        bits += &format!("{size:05b}");
        if (1..16).contains(&size) {
            let low = difference - i64::from(difference < 0);
            bits.extend(
                (0..size)
                    .rev()
                    .map(|bit| if low >> bit & 1 == 1 { '1' } else { '0' }),
            );
        }
    }
    while bits.len() % 8 != 0 {
        bits.push('1');
    }
    for byte in bits.as_bytes().chunks(8) {
        let byte = byte.iter().fold(0u8, |v, b| (v << 1) | (b - b'0'));
        out.push(byte);
        if byte == 0xFF {
            out.push(0);
        }
    }
    out.extend_from_slice(&[0xFF, 0xD9]);
    out
}

/// What the last channel of a [`jp2`]'s codestream is, by `cdef`'s types
/// (T.800 I.5.3.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Last {
    /// A colour, as the others are.
    Colour,
    /// Opacity.
    Opacity,
    /// Opacity the colours are already multiplied by.
    Premultiplied,
}

/// `codestream` in the boxes of a JP2 file (T.800 Annex I): `width` by
/// `height`, `channels` channels of `precision` bits in the enumerated colour
/// space `space`, the last of them what `last` says.
pub fn jp2(
    codestream: &[u8],
    (width, height): (u32, u32),
    (channels, precision): (u16, u8),
    space: u32,
    last: Last,
) -> Vec<u8> {
    let jp2_box = |name: &[u8; 4], body: &[u8]| {
        let mut out = (body.len() as u32 + 8).to_be_bytes().to_vec();
        out.extend_from_slice(name);
        out.extend_from_slice(body);
        out
    };
    let mut ihdr = [height.to_be_bytes(), width.to_be_bytes()].concat();
    ihdr.extend_from_slice(&channels.to_be_bytes());
    ihdr.extend_from_slice(&[precision - 1, 7, 0, 0]);
    let mut header = jp2_box(b"ihdr", &ihdr);
    let mut colr = vec![1, 0, 0];
    colr.extend_from_slice(&space.to_be_bytes());
    header.extend(jp2_box(b"colr", &colr));
    if last != Last::Colour {
        let kind = if last == Last::Opacity { 1 } else { 2 };
        let mut cdef = channels.to_be_bytes().to_vec();
        for channel in 0..channels {
            let colour = channel + 1 < channels;
            let (kind, association) = if colour { (0, channel + 1) } else { (kind, 0) };
            for field in [channel, kind, association] {
                cdef.extend_from_slice(&field.to_be_bytes());
            }
        }
        header.extend(jp2_box(b"cdef", &cdef));
    }
    let mut file = vec![0, 0, 0, 12, b'j', b'P', b' ', b' ', 0x0D, 0x0A, 0x87, 0x0A];
    file.extend(jp2_box(b"ftyp", b"jp2 \0\0\0\0jp2 "));
    file.extend(jp2_box(b"jp2h", &header));
    file.extend(jp2_box(b"jp2c", codestream));
    file
}
