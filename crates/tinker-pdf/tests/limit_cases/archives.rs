//! What each limit of an archive stops: a comic of one that is ZIP, RAR, 7z or tar.

use tinker_pdf::{ArchiveRefusal, ArchiveWarning, OpenError, OpenOptions};
use tinker_pdf_archive::{rar, sevenz, tar};
use tinker_pdf_filters::crc32;
use tinker_pdf_zip::Warning as ZipWarning;

use super::packages::{distinct_pixels, rgb_png, zip, Damage, ZipFile};
use super::{opened, Case, Document};
use crate::written_support::synthesised;

/// A picture of 8 by 8 points.
fn picture() -> Vec<u8> {
    rgb_png(8, 8, &distinct_pixels(8, 8))
}

/// The refusal of a file that does not open, `None` for one that does.
pub fn refused(file: &[u8], options: &OpenOptions) -> Option<ArchiveRefusal> {
    match Document::open_with(file, options) {
        Ok(_) => None,
        Err(OpenError::UnsupportedArchive(refusal)) => Some(refusal),
        Err(other) => panic!("{other}"),
    }
}

/// Whether the file is refused for its size.
pub fn is_too_large(file: &[u8], options: &OpenOptions) -> bool {
    refused(file, options) == Some(ArchiveRefusal::TooLarge)
}

/// Whether the file is refused, whatever for.
fn is_refused(file: &[u8], options: &OpenOptions) -> bool {
    refused(file, options).is_some()
}

/// Whether the report of what the file was made of has a warning that `is_one` says yes to.
pub fn says(file: &[u8], options: &OpenOptions, is_one: fn(&ArchiveWarning) -> bool) -> bool {
    let doc = synthesised("a document under a limit", opened(file, options));
    let report = doc.archive().expect("it was made of something");
    report.warnings().iter().any(is_one)
}

/// Whether the one page of a comic has no picture.
pub fn is_placeholder(file: &[u8], options: &OpenOptions) -> bool {
    says(file, options, |warning| {
        matches!(warning, ArchiveWarning::PlaceholderPage { .. })
    })
}

/// Whether a name was cut, in whichever archive.
fn is_cut(file: &[u8], options: &OpenOptions) -> bool {
    says(file, options, |warning| {
        matches!(
            warning,
            ArchiveWarning::Zip(ZipWarning::NameTruncated)
                | ArchiveWarning::Rar(rar::Warning::NameTruncated { .. })
                | ArchiveWarning::SevenZip(sevenz::Warning::NameTruncated { .. })
                | ArchiveWarning::Tar(tar::Warning::NameTruncated { .. })
        )
    })
}

/// A name of a picture, as long as this.
fn long_name(letters: usize) -> String {
    format!("{}.png", "n".repeat(letters))
}

/// A picture whose name is longer than the readers keep.
fn long() -> Vec<(String, Vec<u8>)> {
    vec![(long_name(2_000), picture())]
}

/// Files that are no pictures, and one that is.
fn files(count: usize) -> Vec<(String, Vec<u8>)> {
    let mut files = vec![("a.png".to_owned(), picture())];
    files.extend((1..count).map(|at| (format!("{at}.txt"), Vec::new())));
    files
}

// ---- ZIP ------------------------------------------------------------------------------

fn zip_of(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let files: Vec<ZipFile> = files
        .iter()
        .map(|(name, data)| ZipFile::stored(name, data))
        .collect();
    zip(&files, Damage::None)
}

fn two_in_a_zip() -> Vec<u8> {
    zip_of(&files(2))
}

/// Two pictures, deflated, so that reading each spends of the archive's total.
fn two_deflated() -> Vec<u8> {
    let picture = picture();
    let files = ["a.png", "b.png"].map(|name| ZipFile::deflated(name, &picture));
    zip(&files, Damage::None)
}

// ---- tar (POSIX.1-2017, pax) ------------------------------------------------------------

/// One header, of a file of `kind`, with its checksum.
fn ustar(name: &str, kind: u8, size: usize) -> [u8; 512] {
    let mut header = [0; 512];
    header[..name.len()].copy_from_slice(name.as_bytes());
    header[124..136].copy_from_slice(format!("{size:011o}\0").as_bytes());
    header[156] = kind;
    header[257..265].copy_from_slice(b"ustar\x0000");
    header[148..156].copy_from_slice(b"        ");
    let sum: u32 = header.iter().map(|&byte| u32::from(byte)).sum();
    header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    header
}

/// A name past a header's own hundred bytes is GNU's, in a file before the one it is of.
fn tar_of(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut put = |name: &str, kind, data: &[u8]| {
        out.extend_from_slice(&ustar(name, kind, data.len()));
        out.extend_from_slice(data);
        out.resize(out.len().next_multiple_of(512), 0);
    };
    for (name, data) in files {
        let mut short = name.as_str();
        if name.len() > 99 {
            put("././@LongLink", b'L', format!("{name}\0").as_bytes());
            short = "short";
        }
        put(short, b'0', data);
    }
    out.resize(out.len() + 1_024, 0);
    out
}

// ---- RAR 5 ------------------------------------------------------------------------------

/// A number, seven bits to a byte and the lowest first.
fn vint(mut value: usize) -> Vec<u8> {
    let mut out = Vec::new();
    while value > 0x7f {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
    out
}

/// One header of `kind`, with so many bytes of an extra area that say nothing, for `data`.
fn rar_header(kind: usize, body: &[u8], extra: usize, data: &[u8]) -> Vec<u8> {
    let (has_extra, has_data) = (extra > 0, !data.is_empty());
    let mut inner = vint(kind);
    inner.extend(vint(usize::from(has_extra) | usize::from(has_data) << 1));
    if has_extra {
        inner.extend(vint(extra));
    }
    if has_data {
        inner.extend(vint(data.len()));
    }
    inner.extend_from_slice(body);
    inner.resize(inner.len() + extra, 0);
    let covered = [vint(inner.len()), inner].concat();
    [&crc32(&covered).to_le_bytes(), covered.as_slice(), data].concat()
}

/// Files that are stored, the header of each with so many bytes that say nothing.
fn rar_with(files: &[(String, Vec<u8>)], extra: usize) -> Vec<u8> {
    let mut out = b"Rar!\x1a\x07\x01\x00".to_vec();
    out.extend(rar_header(1, &vint(0), 0, &[]));
    for (name, data) in files {
        // With a checksum, the size, no attributes, stored and of no particular host.
        let body = [
            vint(0x0004),
            vint(data.len()),
            vint(0),
            crc32(data).to_le_bytes().to_vec(),
            vint(0),
            vint(0),
            vint(name.len()),
            name.as_bytes().to_vec(),
        ];
        out.extend(rar_header(2, &body.concat(), extra, data));
    }
    out.extend(rar_header(5, &vint(0), 0, &[]));
    out
}

fn rar_of(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    rar_with(files, 0)
}

// ---- 7z ---------------------------------------------------------------------------------

/// A number of 7z's: how many bytes follow the first is how many of its high bits are set.
fn number(value: usize) -> Vec<u8> {
    let extra = (0..7).find(|extra| value < 1 << (7 * (extra + 1)));
    let extra = extra.expect("the number is a small one");
    let first = 0xff_u16 << (8 - extra) & 0xff | (value >> (8 * extra)) as u16;
    let mut out = vec![first as u8];
    out.extend((0..extra).map(|at| (value >> (8 * at)) as u8));
    out
}

/// An archive of `files`, each stored in a folder of its own through `coders` coders that
/// each hand on what they are given.
fn sevenz_with(files: &[(String, Vec<u8>)], coders: usize) -> Vec<u8> {
    let kept: Vec<&(String, Vec<u8>)> = files.iter().filter(|(_, data)| !data.is_empty()).collect();
    let sizes = |of: usize| {
        let each = kept.iter();
        each.flat_map(move |(_, data)| number(data.len()).repeat(of))
    };
    // Where the packed streams are and how long each is.
    let mut header = vec![0x01, 0x04, 0x06];
    header.extend(number(0));
    header.extend(number(kept.len()));
    header.push(0x09);
    header.extend(sizes(1));
    header.push(0x00);
    // The folders: so many coders, the method of each `Copy`, one bound to the next.
    header.extend([0x07, 0x0b]);
    header.extend(number(kept.len()));
    header.push(0);
    for _ in &kept {
        header.extend(number(coders));
        header.extend([0x01, 0x00].repeat(coders));
        for at in 1..coders {
            header.extend([number(at - 1), number(at)].concat());
        }
    }
    header.push(0x0c);
    header.extend(sizes(coders));
    // A checksum of each folder's.
    header.extend([0x0a, 1]);
    for (_, data) in &kept {
        header.extend_from_slice(&crc32(data).to_le_bytes());
    }
    header.extend([0x00, 0x00]);
    // The files: which are empty, and the names.
    header.push(0x05);
    header.extend(number(files.len()));
    let mut empty = vec![0_u8; files.len().div_ceil(8)];
    for (at, _) in files
        .iter()
        .enumerate()
        .filter(|(_, file)| file.1.is_empty())
    {
        empty[at / 8] |= 0x80 >> (at % 8);
    }
    let mut names = vec![0];
    for (name, _) in files {
        names.extend(name.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    }
    // Which of the empty ones are files and no folders.
    let hollow = files.len() - kept.len();
    let mut plain = vec![0_u8; hollow.div_ceil(8)];
    (0..hollow).for_each(|at| plain[at / 8] |= 0x80 >> (at % 8));
    for (property, data) in [(0x0e, empty), (0x0f, plain), (0x11, names)] {
        header.push(property);
        header.extend(number(data.len()));
        header.extend(data);
    }
    header.extend([0x00, 0x00]);

    let packed: Vec<u8> = kept.iter().flat_map(|(_, data)| data.clone()).collect();
    let mut start = (packed.len() as u64).to_le_bytes().to_vec();
    start.extend_from_slice(&(header.len() as u64).to_le_bytes());
    start.extend_from_slice(&crc32(&header).to_le_bytes());
    [
        &[0x37, 0x7a, 0xbc, 0xaf, 0x27, 0x1c, 0, 4],
        crc32(&start).to_le_bytes().as_slice(),
        &start,
        &packed,
        &header,
    ]
    .concat()
}

fn sevenz_of(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    sevenz_with(files, 1)
}

/// So many folders, the first of them a picture's.
fn folders(count: usize) -> Vec<u8> {
    let mut files = files(count);
    files[1..].iter_mut().for_each(|(_, data)| data.push(0));
    sevenz_of(&files)
}

pub fn cases() -> Vec<Case> {
    vec![
        Case::lower("zip.max_entries", 1, two_in_a_zip, is_too_large),
        Case::higher(
            "zip.max_entries",
            17_000,
            || zip_of(&files(16_385)),
            is_too_large,
        ),
        Case::lower("zip.max_entry_bytes", 100, two_deflated, is_placeholder),
        Case::lower("zip.max_inflated_total", 300, two_deflated, is_placeholder),
        Case::lower("zip.max_name_len", 4, two_in_a_zip, is_cut),
        Case::higher("zip.max_name_len", 4_096, || zip_of(&long()), is_cut),
        Case::lower(
            "archives.max_rar_entries",
            1,
            || rar_of(&files(2)),
            is_too_large,
        ),
        Case::higher(
            "archives.max_rar_entries",
            17_000,
            || rar_of(&files(16_385)),
            is_too_large,
        ),
        Case::lower(
            "archives.max_rar_header_bytes",
            4,
            || rar_of(&files(1)),
            is_refused,
        ),
        Case::higher(
            "archives.max_rar_header_bytes",
            100_000,
            || rar_with(&files(1), 70_000),
            is_refused,
        ),
        Case::lower("archives.max_rar_name_len", 4, || rar_of(&files(1)), is_cut),
        Case::higher(
            "archives.max_rar_name_len",
            4_096,
            || rar_of(&long()),
            is_cut,
        ),
        Case::lower(
            "archives.max_7z_entries",
            1,
            || sevenz_of(&files(2)),
            is_too_large,
        ),
        Case::higher(
            "archives.max_7z_entries",
            17_000,
            || sevenz_of(&files(16_385)),
            is_too_large,
        ),
        Case::lower("archives.max_7z_folders", 1, || folders(2), is_too_large),
        Case::higher(
            "archives.max_7z_folders",
            5_000,
            || folders(4_097),
            is_too_large,
        ),
        Case::lower(
            "archives.max_7z_coders",
            1,
            || sevenz_with(&files(1), 2),
            is_too_large,
        ),
        Case::lower(
            "archives.max_7z_unpacked",
            100,
            || sevenz_of(&files(1)),
            is_placeholder,
        ),
        Case::lower(
            "archives.max_7z_name_len",
            4,
            || sevenz_of(&files(1)),
            is_cut,
        ),
        Case::higher(
            "archives.max_7z_name_len",
            4_096,
            || sevenz_of(&long()),
            is_cut,
        ),
        Case::lower(
            "archives.max_tar_entries",
            1,
            || tar_of(&files(2)),
            is_too_large,
        ),
        Case::higher(
            "archives.max_tar_entries",
            17_000,
            || tar_of(&files(16_385)),
            is_too_large,
        ),
        Case::lower("archives.max_tar_name_len", 4, || tar_of(&files(1)), is_cut),
        Case::higher(
            "archives.max_tar_name_len",
            4_096,
            || tar_of(&long()),
            is_cut,
        ),
    ]
}
