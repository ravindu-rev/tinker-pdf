//! The path that a reference names, below the root of what holds the document that made it: a
//! container's files (OCF 3.3 §4.2.3), or the folder of a host's
//! ([`crate::host_resources`]).

use std::borrow::Cow;

/// The most bytes one container path may be.
///
/// OCF 3.3 §4.2.3's own number, taken rather than invented: *"content paths
/// MUST NOT exceed 65535 bytes"*. It is a bound in ruling 1's sense as well as
/// a validity rule, because a path is a `String` this engine builds out of an
/// attacker-chosen XML attribute value — and an attribute value may be as long
/// as the part that holds it.
///
/// | | Bytes |
/// | --- | --- |
/// | The most any fixture in this repository spends | 65 535 (the container built *past* this cap names a path of 65 536; the longest path in any real book here is 39) |
/// | A 200-page comic | 0 |
/// | A 200-page fixed document | 0 |
/// | **This cap** | **65 535** |
///
/// Charged against the reference **before** it is merged with a base and before
/// its dot segments are removed, which is `tinker-pdf-zip`'s own posture: a
/// permit is what has been promised, not what happened to arrive. Charging
/// afterwards would mean allocating the 128 MiB path first and refusing it
/// second.
///
/// **Not** a cap on a container path's *depth*, and that absence is argued
/// rather than overlooked: nothing here touches a filesystem, so depth bounds
/// no allocation and no recursion — `remove_dot_segments` is a loop over a
/// `Vec` — and length is what costs. It is `tinker-pdf-zip`'s stated reason for
/// having no such cap either.
///
/// **Not** a cap on one *segment*, and that is a different absence with a
/// different argument. §4.2.3 also says a file name must not exceed 255 bytes,
/// and that clause is enforced by nothing here: it is an interoperability rule
/// about somebody else's file system, this engine never writes a file, and
/// refusing a path that names an entry the container actually holds would lose
/// a book over it. See `epub::ocf::resolve_reference`.
///
/// Reachable: `a_content_path_past_the_length_cap_is_refused_by_name` builds
/// the real 65 536-byte reference rather than lowering the constant, because a
/// cap proved only against a lowered copy of itself has not been proved to
/// fire.
pub const MAX_OCF_PATH_LEN: usize = 65_535;

/// The base a reference resolves against when it is stated relative to the
/// container itself rather than to a document inside it.
///
/// The empty string, because a container path has no leading separator — see
/// [`resolve_reference`], where this is the argument rather than the constant.
pub const OCF_ROOT: &str = "";

/// Why a reference is not a container path.
///
/// Seven names rather than one, because a caller acts differently on two of
/// them — [`PathDefect::TooLong`] is a bound this build enforces and the rest
/// are the container being wrong — and because a test asserting only "it
/// failed" cannot tell a working check from a deleted one.
///
/// Remedy: have the book name its files by paths inside itself, without what
/// OCF 4.2.3 leaves out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PathDefect {
    /// Nothing, or nothing left after resolution.
    Empty,
    /// Past [`MAX_OCF_PATH_LEN`].
    TooLong,
    /// A leading `/`. §4.2.3's paths are relative to the container root and a
    /// container has no absolute one.
    Absolute,
    /// The first segment carries a `:`, which is how a scheme is spelled — an
    /// `http:` or a `data:` reference names something outside the container,
    /// and this engine performs no I/O of any kind.
    Scheme,
    /// A `..` that climbs above the container root.
    ///
    /// **Refused rather than clamped**, and the difference from
    /// the XPS reader's resolver is deliberate. RFC 3986 §5.2.4 discards an
    /// over-climbing segment, so `../../a` from the root becomes `a` — which
    /// inside a container silently renames a reference to a *different*
    /// resource that may well exist. gap 30's milestone 8 recorded the clamp as
    /// the standard's behaviour; §4.2.3 forbids `..` in a container path at
    /// all, so here there is nothing to clamp to.
    ClimbsOut,
    /// An empty segment: `a//b`, or a trailing `/` naming a directory.
    EmptySegment,
    /// One of §4.2.3's forbidden characters: `" * : < > ? \ |`, a C0 or C1
    /// control, `DEL`, a `.` as a name's last character, or a `/` that arrived
    /// by percent-escape and would otherwise become a separator after the fact.
    RestrictedCharacter,
}

impl core::fmt::Display for PathDefect {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            PathDefect::Empty => "the reference names nothing",
            PathDefect::TooLong => "the path is longer than one in a container is read to",
            PathDefect::Absolute => "the path begins at a root, which a container has none of",
            PathDefect::Scheme => "the reference names something outside the container",
            PathDefect::ClimbsOut => "the path climbs out of the container",
            PathDefect::EmptySegment => "the path has an empty name in it",
            PathDefect::RestrictedCharacter => {
                "the path has a character no name in a container may have"
            }
        })
    }
}

impl std::error::Error for PathDefect {}

/// RFC 3986 §5.2 for the path-only references a container holds, with §4.2.3's
/// restrictions applied to the result.
///
/// `referring` is the **path of the document the reference was written in**,
/// not its directory: the merge cuts at that path's last `/`, which is RFC 3986
/// §5.2.3's own rule and is what makes an `href` in `EPUB/text/ch1.xhtml`
/// resolve `../images/a.png` to `EPUB/images/a.png`.
///
/// # The one reference in this format whose base is not its referring document
///
/// `container.xml`'s `full-path` is defined by §4.2.6.3.1 as a path **from the
/// container root**, so it is resolved against [`OCF_ROOT`] and not against
/// `META-INF/container.xml`. Every real book makes the difference visible:
/// milestone 1 measured one producer putting its package document at
/// `EPUB/package.opf` and the other at `content.opf`, and resolving either
/// against the referring document yields `META-INF/EPUB/package.opf` or
/// `META-INF/content.opf` — a name no book holds.
///
/// This is the same off-by-one-segment gap 30's milestone 3 had to get right
/// for `.rels`, where a relationships part's targets resolve against its
/// *owner* rather than against the `_rels` directory it sits in. It is worth a
/// paragraph rather than a line because the wrong answer fails in the direction
/// that looks like a missing file.
///
/// # Order of operations, which is not interchangeable
///
/// 1. The fragment is dropped. It is never part of a path, and milestone 4's
///    cross-references carry one on nearly every `href`.
/// 2. **The length is charged before any work**, against the reference as
///    written — `tinker-pdf-zip`'s posture, where a permit is what has been
///    promised. Charging after the merge would mean allocating the 128 MiB path
///    first and refusing it second.
/// 3. Scheme and leading `/` are refused, on the reference as written.
/// 4. The merge, then RFC 3986 §5.2.4's dot-segment removal — **before**
///    percent-decoding, because `%2E` is not a dot segment and treating it as
///    one would let a reference climb by escape.
/// 5. Percent-decoding, per segment, so a decoded `/` stays inside the segment
///    it was written in rather than becoming a separator; such a segment is
///    then refused, since §4.2.3 makes `/` the separator and nothing else. The
///    base's segments are names and not escapes, and stand as they are: a
///    folder called `100%25` is not looked for as `100%`.
/// 6. §4.2.3's character restrictions, on the decoded segments.
///
/// # Errors
/// [`PathDefect`], one variant per rule: `most` is how many bytes a path may be.
pub(crate) fn resolve(referring: &str, reference: &str, most: usize) -> Result<String, PathDefect> {
    // 1.
    let reference = reference.split('#').next().unwrap_or("");
    if reference.is_empty() {
        return Err(PathDefect::Empty);
    }
    // 2.
    if reference.len() > most {
        return Err(PathDefect::TooLong);
    }
    // 3. A `//` opens an authority, which is a host this engine will not visit;
    // a single `/` is the absolute form §4.2.3 says a container has none of.
    if reference.starts_with('/') {
        return Err(PathDefect::Absolute);
    }
    if reference.split('/').next().unwrap_or("").contains(':') {
        return Err(PathDefect::Scheme);
    }

    // 4. §5.2.3's merge: everything up to and including the base's last `/`.
    // The base is a path already, so its names stand as they are; only what
    // the reference wrote is in RFC 3986's escapes.
    let cut = referring.rfind('/').map_or(0, |at| at + 1);
    let base = referring.get(..cut).unwrap_or(OCF_ROOT);
    let named = base.split_terminator('/').map(Cow::Borrowed);

    let mut segments: Vec<Cow<'_, str>> = named.collect();
    for segment in reference.split('/') {
        match segment {
            "." => {}
            ".." => {
                if segments.pop().is_none() {
                    return Err(PathDefect::ClimbsOut);
                }
            }
            // 5, where the segment is still the reference's own.
            other => segments.push(percent_decode(other)),
        }
    }
    if segments.is_empty() {
        return Err(PathDefect::Empty);
    }

    // 6.
    let mut out = String::with_capacity(base.len() + reference.len());
    for (at, decoded) in segments.iter().enumerate() {
        if let Some(defect) = segment_defect(decoded) {
            return Err(defect);
        }
        if at > 0 {
            out.push('/');
        }
        out.push_str(decoded);
    }
    if out.len() > most {
        return Err(PathDefect::TooLong);
    }
    Ok(out)
}

/// §4.2.3's restrictions on one file or directory name.
///
/// **What is deliberately not here is the 255-byte limit** the same clause puts
/// on a file name. It is an interoperability rule about file systems this
/// engine never writes to, and enforcing it would refuse a path that names an
/// entry the container actually holds — which loses a book over somebody else's
/// `PATH_MAX`. [`MAX_OCF_PATH_LEN`] is the bound; this is the grammar.
pub(crate) fn segment_defect(segment: &str) -> Option<PathDefect> {
    if segment.is_empty() {
        return Some(PathDefect::EmptySegment);
    }
    for c in segment.chars() {
        let code = u32::from(c);
        if matches!(c, '/' | '"' | '*' | ':' | '<' | '>' | '?' | '\\' | '|')
            || code < 0x20
            || (0x7F..=0x9F).contains(&code)
        {
            return Some(PathDefect::RestrictedCharacter);
        }
    }
    // "FULL STOP as the last character" — `.` and `..` are gone by now, so what
    // this catches is `chapter.` and nothing else.
    if segment.ends_with('.') {
        return Some(PathDefect::RestrictedCharacter);
    }
    None
}

/// Percent-decoding for one segment, UTF-8 or not at all.
///
/// A ZIP name under general-purpose bit 11 is UTF-8, so the decoded octets are
/// compared as UTF-8 or the escapes are left standing. An escape sequence that
/// spells no valid UTF-8 is **kept as written** rather than replaced, which is
/// `opc.rs`'s answer to the same question and for the same reason: a name that
/// has been lossily rewritten resolves to a part nobody wrote.
pub(crate) fn percent_decode(segment: &str) -> Cow<'_, str> {
    if !segment.contains('%') {
        return Cow::Borrowed(segment);
    }
    let bytes = segment.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut at = 0usize;
    while at < bytes.len() {
        match escape_at(bytes, at) {
            Some(octet) => {
                out.push(octet);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    match String::from_utf8(out) {
        Ok(text) => Cow::Owned(text),
        Err(_) => Cow::Borrowed(segment),
    }
}

/// The octet a `%XX` at `at` stands for, or `None` when there is not one there.
fn escape_at(bytes: &[u8], at: usize) -> Option<u8> {
    if bytes.get(at).copied()? != b'%' {
        return None;
    }
    let hi = hex_value(bytes.get(at + 1).copied()?)?;
    let lo = hex_value(bytes.get(at + 2).copied()?)?;
    Some(hi * 16 + lo)
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
