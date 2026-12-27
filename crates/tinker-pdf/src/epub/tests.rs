//! The OCF layer's own arithmetic, out of an archive (gap 31, milestone 3).
//!
//! Everything here is a pure function over a path or a few bytes of markup.
//! What needs a real ZIP — the routing, §4.3.2's five clauses, the refusals a
//! caller sees and the inflation budget — is in `tests/epub_ocf.rs`, because
//! those are claims about `Document::open` and are worth making through the
//! door a host uses.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

use tinker_pdf_xml::Limits as XmlLimits;
use tinker_pdf_zip::{Entry, Method};

#[cfg(feature = "epub")]
use super::ocf::{
    classify, parse_container, parse_encryption, EncryptedResource, Item, Obfuscation, Reserved,
    RootfileRef, ADOBE_OBFUSCATION, CONTAINER_ITEM, IDPF_OBFUSCATION,
};
use super::ocf::{resolve_reference, PathDefect, OCF_ROOT};
#[cfg(feature = "epub")]
use super::package::{
    parse as parse_package, CoreMediaType, FallbackDefect, Package, PackageDefect, PackageVersion,
    Property,
};
use super::{
    BookLayout, BookOptionDefect, Limits, DEFAULT_FONT_SIZE, DEFAULT_PAGE, MAX_EPUB_FALLBACK_DEPTH,
    MAX_OCF_PATH_LEN, MAX_PAGE_SIDE,
};
use crate::cbz::ArchiveRefusal;

fn limits() -> Limits {
    Limits::DEFAULT
}

// ---- Section 4.2.5, and the base that is not the referring document ---------

/// **The off-by-one-segment, both directions.**
///
/// §4.2.6.3.1 defines `full-path` as a path from the container root, so it is
/// the one reference in the format whose base is not the file it is written in.
/// Resolving it against `META-INF/container.xml` — which is what every other
/// reference in an EPUB does, and what a first implementation therefore writes
/// — puts a `META-INF/` in front of it.
///
/// Both producers in milestone 1's committed corpus are here, and they are the
/// reason this cannot be waved through: one writes its package document under a
/// directory and the other at the archive root, so a build that got the base
/// wrong is wrong about both rather than about an exotic one.
#[cfg(feature = "epub")]
#[test]
fn a_rootfile_resolves_against_the_container_root_and_not_against_meta_inf() {
    let l = limits();
    for full_path in ["EPUB/package.opf", "content.opf", "OEBPS/content.opf"] {
        let right = resolve_reference(OCF_ROOT, full_path, &l).expect("a container path");
        assert_eq!(
            right, full_path,
            "the root-relative answer is the path itself"
        );

        // And the tempting wrong answer, asserted rather than described: it
        // resolves, it is a legal container path, and it names a file no book
        // holds. That is why the refusal for it has its own name.
        let wrong = resolve_reference(CONTAINER_ITEM, full_path, &l).expect("also resolves");
        assert_eq!(wrong, format!("META-INF/{full_path}"));
        assert_ne!(right, wrong);
    }
}

/// And the general rule the exception is an exception to: §4.2.5 resolves
/// against the **referring document**, cutting at its last separator.
///
/// This is what milestone 4's manifest `href`s and milestone 8's
/// cross-references need, and it is proved here rather than there because the
/// function is written here — a contract exercised only by its first caller is
/// a contract that means whatever that caller happened to want.
#[test]
fn a_reference_resolves_against_the_document_that_wrote_it() {
    let l = limits();
    let base = "EPUB/text/chapter1.xhtml";
    for (reference, want) in [
        ("chapter2.xhtml", "EPUB/text/chapter2.xhtml"),
        ("./chapter2.xhtml", "EPUB/text/chapter2.xhtml"),
        ("../images/cover.png", "EPUB/images/cover.png"),
        ("../../toc.ncx", "toc.ncx"),
        ("sub/deeper/../a.css", "EPUB/text/sub/a.css"),
        // The fragment is not part of the path, and nearly every real `href`
        // carries one.
        ("chapter2.xhtml#part3", "EPUB/text/chapter2.xhtml"),
    ] {
        assert_eq!(
            resolve_reference(base, reference, &l).as_deref(),
            Ok(want),
            "{reference} against {base}"
        );
    }
}

/// Each of §4.2.3's rules refuses by its **own** name.
///
/// One assertion per rule rather than a sweep asserting "it failed", because a
/// test that only knows a reference was rejected cannot tell a working check
/// from a deleted one — and two of these map to different `ArchiveRefusal`s,
/// so the distinction is visible to a caller as well as to this file.
#[test]
fn each_of_the_path_restrictions_refuses_by_its_own_name() {
    let l = limits();
    let cases: &[(&str, PathDefect)] = &[
        ("", PathDefect::Empty),
        ("#fragment-only", PathDefect::Empty),
        ("/EPUB/package.opf", PathDefect::Absolute),
        ("//example.com/package.opf", PathDefect::Absolute),
        ("http://example.com/package.opf", PathDefect::Scheme),
        ("data:text/xml,%3Ca/%3E", PathDefect::Scheme),
        ("../package.opf", PathDefect::ClimbsOut),
        ("EPUB/../../package.opf", PathDefect::ClimbsOut),
        ("EPUB//package.opf", PathDefect::EmptySegment),
        ("EPUB/", PathDefect::EmptySegment),
        ("EPUB/pack?age.opf", PathDefect::RestrictedCharacter),
        ("EPUB/pack*age.opf", PathDefect::RestrictedCharacter),
        ("EPUB/pack|age.opf", PathDefect::RestrictedCharacter),
        ("EPUB/pack\"age.opf", PathDefect::RestrictedCharacter),
        ("EPUB/pack<age>.opf", PathDefect::RestrictedCharacter),
        ("EPUB/pack\\age.opf", PathDefect::RestrictedCharacter),
        ("EPUB/package.opf\u{7f}", PathDefect::RestrictedCharacter),
        ("EPUB/package.", PathDefect::RestrictedCharacter),
        // A colon in a later segment is not a scheme and is still forbidden.
        ("EPUB/pack:age.opf", PathDefect::RestrictedCharacter),
    ];
    for (reference, want) in cases {
        assert_eq!(
            resolve_reference(OCF_ROOT, reference, &l),
            Err(*want),
            "{reference:?}"
        );
    }

    // And the control: the same shapes with the offending byte removed resolve,
    // so what the table above measures is the rule and not the fixture.
    for reference in ["EPUB/package.opf", "EPUB/pack-age.opf", "a/b/c/d.opf"] {
        assert!(
            resolve_reference(OCF_ROOT, reference, &l).is_ok(),
            "{reference}"
        );
    }
}

/// A `..` that climbs above the root is **refused**, where RFC 3986 clamps.
///
/// The two resolvers in this repository deliberately disagree, and the
/// disagreement is asserted rather than described: `opc::resolve_reference` is
/// RFC 3986 §5.2.4 and discards the over-climbing segment, which gap 30's
/// milestone 8 recorded as the standard's own behaviour. Inside a container
/// that silently renames a reference to a **different** resource, which may
/// well exist — so §4.2.3, which forbids `..` in a container path at all, is
/// taken at its word here.
#[cfg(feature = "epub")]
#[test]
fn a_climb_above_the_container_root_is_refused_where_rfc_3986_clamps() {
    let l = limits();
    assert_eq!(
        resolve_reference("a/b.xhtml", "../../../secret.opf", &l),
        Err(PathDefect::ClimbsOut)
    );
    // The other resolver, on the same shape, keeps going and lands on a name.
    #[cfg(feature = "xps")]
    assert_eq!(
        crate::xps::opc::resolve_reference("/a/b.xml", "../../../secret.opf").as_deref(),
        Some("/secret.opf")
    );
}

/// Percent-escapes are decoded per segment, after dot removal, and a decoded
/// separator does not become one.
///
/// The order is the load-bearing part. RFC 3986 removes dot segments **before**
/// decoding, so `%2E%2E` is a directory called `..` and not a climb; and a
/// `%2F` decodes to a `/` that belongs inside its segment rather than splitting
/// it, which is why such a segment is refused instead of quietly becoming two.
#[test]
fn a_percent_escape_is_decoded_per_segment_and_a_decoded_separator_is_refused() {
    let l = limits();
    assert_eq!(
        resolve_reference(OCF_ROOT, "EPUB/my%20book.opf", &l).as_deref(),
        Ok("EPUB/my book.opf")
    );
    assert_eq!(
        resolve_reference(OCF_ROOT, "EPUB/caf%C3%A9.opf", &l).as_deref(),
        Ok("EPUB/caf\u{e9}.opf")
    );
    // The order, proved by the one input the two orders disagree about.
    // Decoding first turns `a/%2E%2E/b.opf` into `a/../b.opf` and resolves it
    // to `b.opf`; removing dot segments first leaves a **segment** spelled
    // `..`, which §4.2.3 does not allow a file to be called. The control below
    // is the same shape written honestly, and it does resolve — so what this
    // pair measures is the order and not a blanket refusal.
    assert_eq!(
        resolve_reference(OCF_ROOT, "a/%2E%2E/b.opf", &l),
        Err(PathDefect::RestrictedCharacter)
    );
    assert_eq!(
        resolve_reference(OCF_ROOT, "a/../b.opf", &l).as_deref(),
        Ok("b.opf")
    );
    assert_eq!(
        resolve_reference(OCF_ROOT, "EPUB%2F..%2Fpackage.opf", &l),
        Err(PathDefect::RestrictedCharacter)
    );
    // Escapes that spell no UTF-8 are kept as written rather than replaced,
    // because a lossily rewritten name resolves to a file nobody wrote.
    assert_eq!(
        resolve_reference(OCF_ROOT, "EPUB/%FF%FE.opf", &l).as_deref(),
        Ok("EPUB/%FF%FE.opf")
    );
}

/// The document a reference is written in is named by a path, and a path
/// holds no escapes: a folder whose name has a percent sign in it is the
/// folder its files are looked for in, and only what the reference wrote is
/// decoded.
#[test]
fn a_percent_sign_in_the_referring_path_is_not_an_escape() {
    let l = limits();
    assert_eq!(
        resolve_reference("100%25/text/ch1.xhtml", "../img/a%20b.png", &l).as_deref(),
        Ok("100%25/img/a b.png")
    );
    assert_eq!(
        resolve_reference("a%20b/ch1.xhtml", "ch2.xhtml", &l).as_deref(),
        Ok("a%20b/ch2.xhtml")
    );
}

/// The length cap is charged against the reference **as written**, before the
/// merge and before dot removal.
///
/// A permit is what has been promised — `tinker-pdf-zip`'s posture. Charging
/// after the merge would mean building the whole path first and refusing it
/// second, which is the allocation the cap exists to prevent.
#[test]
fn a_content_path_past_the_length_cap_is_refused_before_it_is_merged() {
    let l = limits();
    let at_the_cap = format!("{}.opf", "a".repeat(MAX_OCF_PATH_LEN - 4));
    assert_eq!(at_the_cap.len(), MAX_OCF_PATH_LEN);
    assert!(resolve_reference(OCF_ROOT, &at_the_cap, &l).is_ok());

    let one_past = format!("a{at_the_cap}");
    assert_eq!(one_past.len(), MAX_OCF_PATH_LEN + 1);
    assert_eq!(
        resolve_reference(OCF_ROOT, &one_past, &l),
        Err(PathDefect::TooLong)
    );

    // **The charge is before the merge, and this is the input that says so.**
    // Written out it is nine bytes past the cap; after dot removal it is five
    // bytes long. A build that charged only the finished path would allocate
    // the whole reference, resolve it, and let it through — which is the
    // allocation the cap exists to prevent, so a cap that fires only on the
    // answer is a cap that fires after the damage.
    let climbing = format!("{}/../x.opf", "a".repeat(MAX_OCF_PATH_LEN));
    assert!(climbing.len() > MAX_OCF_PATH_LEN);
    assert_eq!(
        resolve_reference(OCF_ROOT, &climbing, &l),
        Err(PathDefect::TooLong)
    );

    // And the merged form is charged too, so a short reference under a long
    // base cannot get past it either. The two checks are independent: this one
    // is the only thing that sees a base the caller chose, and the one above is
    // the only thing that sees a reference that shrinks.
    let base = format!("{}/x.xhtml", "b".repeat(MAX_OCF_PATH_LEN - 8));
    assert_eq!(
        resolve_reference(&base, "chapter.xhtml", &l),
        Err(PathDefect::TooLong)
    );
}

// ---- META-INF's six names, and the seventh file -----------------------------

/// The six are recognised, a seventh file there is not one of them, and the
/// comparison is **case-sensitive**.
///
/// The case-sensitivity is §4.2.3's, and it is the near miss that matters:
/// `META-INF/Container.xml` in a comic archive must stay a comic, and a build
/// that folded ASCII case — which is what OPC 6.2.2.3 does one module over —
/// would route it into this layer and refuse it as a broken book.
#[cfg(feature = "epub")]
#[test]
fn the_six_reserved_names_are_recognised_and_a_seventh_file_is_not() {
    for (item, want) in [
        ("META-INF/container.xml", Some(Reserved::Container)),
        ("META-INF/encryption.xml", Some(Reserved::Encryption)),
        ("META-INF/manifest.xml", Some(Reserved::Manifest)),
        ("META-INF/metadata.xml", Some(Reserved::Metadata)),
        ("META-INF/rights.xml", Some(Reserved::Rights)),
        ("META-INF/signatures.xml", Some(Reserved::Signatures)),
        // The file one of milestone 1's two producers writes into every book.
        ("META-INF/com.apple.ibooks.display-options.xml", None),
        ("META-INF/Container.xml", None),
        ("META-INF/CONTAINER.XML", None),
        ("META-INF/sub/container.xml", None),
        ("container.xml", None),
    ] {
        assert_eq!(Reserved::from_item(item), want, "{item}");
    }
}

/// And classification, which is a different question from recognition: an entry
/// is one of five things and the directory record is the one a walk trips over.
#[cfg(feature = "epub")]
#[test]
fn an_entry_is_classified_by_its_name_and_a_directory_record_is_not_a_file() {
    fn entry(name: &str) -> Entry {
        Entry {
            name: name.to_owned(),
            method: Method::Stored,
            crc: Some(0),
            compressed_size: 0,
            uncompressed_size: 0,
            encrypted: false,
            streamed: false,
            header_offset: 0,
            index: 0,
        }
    }
    for (name, want) in [
        ("mimetype", Item::Mimetype),
        (
            "META-INF/container.xml",
            Item::Reserved(Reserved::Container),
        ),
        (
            "META-INF/com.apple.ibooks.display-options.xml",
            Item::UnreservedMetaInf,
        ),
        // Written by one of the two producers, deflated, zero bytes long. A
        // walk that took every entry under `META-INF/` for a file meets this
        // one first.
        ("META-INF/", Item::Directory),
        ("EPUB/", Item::Directory),
        ("EPUB/package.opf", Item::Resource),
        // Not the directory: `starts_with("META-INF")` without the separator
        // would have said otherwise.
        ("META-INFORMATION.txt", Item::Resource),
    ] {
        assert_eq!(classify(&entry(name)), want, "{name}");
    }
}

// ---- container.xml ----------------------------------------------------------

#[cfg(feature = "epub")]
fn container(rootfiles: &str) -> Vec<u8> {
    format!(
        "<?xml version=\"1.0\"?>\n\
         <container version=\"1.0\" \
         xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\">\
         <rootfiles>{rootfiles}</rootfiles></container>"
    )
    .into_bytes()
}

/// Every `<rootfile>` comes back in document order, media type and all.
///
/// Choosing the default rendition here would throw away what §4.2.6.3.1 allows
/// a container to say — more than one rendition, of more than one media type —
/// and milestone 12's fixed-layout work is the caller that will need the rest.
#[cfg(feature = "epub")]
#[test]
fn container_xml_yields_every_rootfile_in_document_order() {
    let bytes = container(
        "<rootfile full-path=\"EPUB/package.opf\" \
         media-type=\"application/oebps-package+xml\"/>\
         <rootfile full-path=\"other/thing.xml\" media-type=\"application/x-other\"/>",
    );
    let parsed = parse_container(&bytes, &XmlLimits::DEFAULT).expect("a container");
    assert_eq!(
        parsed,
        vec![
            RootfileRef {
                full_path: "EPUB/package.opf".to_owned(),
                media_type: "application/oebps-package+xml".to_owned(),
            },
            RootfileRef {
                full_path: "other/thing.xml".to_owned(),
                media_type: "application/x-other".to_owned(),
            },
        ]
    );
}

/// A root that is not `container` in OCF's namespace is not this file.
///
/// Both halves are asserted, because they are two rules: the right element in
/// the wrong namespace is somebody else's `<container>`, and the wrong element
/// in the right namespace is not §4.2.6.3.1's document at all. A build checking
/// only the local name would pass the first.
///
/// **The first two cases are the ones that made this test able to fail**, and
/// they were added after the injection matrix found the root check was doing
/// nothing any test could see. The obvious fixtures — a wrong root over an
/// empty `<rootfiles>`, or over one whose children are in the wrong namespace —
/// are refused by `out.is_empty()` whether the root is checked or not, so
/// deleting the check entirely left every one of them passing. What separates
/// them is a **usable `<rootfile>` under a root that is not a container**: the
/// correct build refuses it and a build without the check hands back a package
/// document, which is the shape a `META-INF/container.xml` holding somebody
/// else's XML has.
#[cfg(feature = "epub")]
#[test]
fn a_container_whose_root_is_not_the_container_element_is_refused() {
    // The right namespace, the wrong element, and a `<rootfile>` that would
    // otherwise resolve.
    let wrong_element_usable =
        b"<manifest xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\"><rootfiles>\
        <rootfile full-path=\"a.opf\" media-type=\"application/oebps-package+xml\"/>\
        </rootfiles></manifest>";
    assert_eq!(
        parse_container(wrong_element_usable, &XmlLimits::DEFAULT),
        Err(ArchiveRefusal::UnreadableContainer)
    );
    // The right element, the wrong namespace, and children that *are* in OCF's
    // — which is what a document borrowing the name from another vocabulary
    // looks like.
    let wrong_namespace_usable = b"<container xmlns=\"urn:example:other\" \
        xmlns:ocf=\"urn:oasis:names:tc:opendocument:xmlns:container\"><ocf:rootfiles>\
        <ocf:rootfile full-path=\"a.opf\" media-type=\"application/oebps-package+xml\"/>\
        </ocf:rootfiles></container>";
    assert_eq!(
        parse_container(wrong_namespace_usable, &XmlLimits::DEFAULT),
        Err(ArchiveRefusal::UnreadableContainer)
    );

    let wrong_namespace = b"<container xmlns=\"urn:example:other\"><rootfiles>\
        <rootfile full-path=\"a.opf\" media-type=\"application/oebps-package+xml\"/>\
        </rootfiles></container>";
    assert_eq!(
        parse_container(wrong_namespace, &XmlLimits::DEFAULT),
        Err(ArchiveRefusal::UnreadableContainer)
    );
    let wrong_element = b"<manifest xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\">\
        </manifest>";
    assert_eq!(
        parse_container(wrong_element, &XmlLimits::DEFAULT),
        Err(ArchiveRefusal::UnreadableContainer)
    );
    assert_eq!(
        parse_container(b"<container", &XmlLimits::DEFAULT),
        Err(ArchiveRefusal::UnreadableContainer)
    );
    // Well formed, in the right namespace, and naming nothing.
    assert_eq!(
        parse_container(&container(""), &XmlLimits::DEFAULT),
        Err(ArchiveRefusal::UnreadableContainer)
    );

    // And the control the two new cases need: the same shape with the root put
    // right resolves, so what they measure is the root and not the payload.
    let right = parse_container(
        &container("<rootfile full-path=\"a.opf\" media-type=\"application/oebps-package+xml\"/>"),
        &XmlLimits::DEFAULT,
    )
    .expect("a container");
    assert_eq!(right.len(), 1);
}

/// An element the schema allows and this build has no opinion about is
/// **ignored**, not refused.
///
/// §4.2.6.3.1's own grammar puts a `<links>` element beside `<rootfiles>`, and
/// milestone 1 found a producer writing a file into `META-INF` that no version
/// of the specification names. A reader that refuses what it has not been
/// introduced to refuses the future; what it may not do is ignore the root,
/// which the test above pins.
#[cfg(feature = "epub")]
#[test]
fn an_element_this_build_does_not_know_is_ignored_rather_than_refused() {
    let bytes = b"<container version=\"1.0\" \
        xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\">\
        <rootfiles>\
        <rootfile full-path=\"EPUB/package.opf\" \
        media-type=\"application/oebps-package+xml\"/></rootfiles>\
        <links><link href=\"a\" rel=\"b\"/></links></container>";
    let parsed = parse_container(bytes, &XmlLimits::DEFAULT).expect("a container");
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].full_path, "EPUB/package.opf");
}

/// A `<rootfile>` missing a required attribute is skipped and the container is
/// still the book it is.
#[cfg(feature = "epub")]
#[test]
fn a_rootfile_missing_an_attribute_is_skipped_rather_than_fatal() {
    let bytes = container(
        "<rootfile media-type=\"application/oebps-package+xml\"/>\
         <rootfile full-path=\"EPUB/package.opf\" \
         media-type=\"application/oebps-package+xml\"/>",
    );
    let parsed = parse_container(&bytes, &XmlLimits::DEFAULT).expect("a container");
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].full_path, "EPUB/package.opf");
}

/// `container.xml` is read under [`tinker_pdf_xml::Doctype::Refuse`], which is
/// milestone 2's relaxation **not** applied here.
///
/// That mode exists because 100 % of one producer's XHTML content documents
/// carry a document type declaration. Milestone 1 measured **zero** on any
/// `container.xml` in either corpus, so widening the grammar for this file
/// would buy nothing and cost the one defence that keeps the four committed
/// bombs out.
#[cfg(feature = "epub")]
#[test]
fn a_doctype_on_container_xml_is_refused_rather_than_skipped() {
    let bytes = b"<!DOCTYPE container>\
        <container xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\">\
        <rootfiles><rootfile full-path=\"a.opf\" \
        media-type=\"application/oebps-package+xml\"/></rootfiles></container>";
    assert_eq!(
        parse_container(bytes, &XmlLimits::DEFAULT),
        Err(ArchiveRefusal::UnreadableContainer)
    );
}

// ---- encryption.xml ---------------------------------------------------------

#[cfg(feature = "epub")]
fn encryption(body: &str) -> Vec<u8> {
    format!(
        "<encryption xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\" \
         xmlns:enc=\"http://www.w3.org/2001/04/xmlenc#\">{body}</encryption>"
    )
    .into_bytes()
}

#[cfg(feature = "epub")]
fn encrypted_data(algorithm: &str, uri: &str) -> String {
    format!(
        "<enc:EncryptedData><enc:EncryptionMethod Algorithm=\"{algorithm}\"/>\
         <enc:CipherData><enc:CipherReference URI=\"{uri}\"/></enc:CipherData>\
         </enc:EncryptedData>"
    )
}

/// Both obfuscations are read, and the **resource each covers** is read with
/// them.
///
/// Collecting the `<CipherReference>` is what makes this a parse rather than a
/// substring search for two URLs — and a substring search is exactly what would
/// survive every other test in this file.
#[cfg(feature = "epub")]
#[test]
fn the_two_obfuscations_are_read_and_the_resources_they_cover_are_named() {
    let bytes = encryption(&format!(
        "{}{}",
        encrypted_data(IDPF_OBFUSCATION, "EPUB/fonts/serif.otf"),
        encrypted_data(ADOBE_OBFUSCATION, "EPUB/fonts/sans.otf"),
    ));
    let parsed = parse_encryption(&bytes, &limits()).expect("obfuscation only");
    let named: Vec<(&str, Obfuscation)> = parsed
        .entries()
        .iter()
        .map(|e| (e.path.as_str(), e.algorithm))
        .collect();
    assert_eq!(
        named,
        [
            ("EPUB/fonts/serif.otf", Obfuscation::Idpf),
            ("EPUB/fonts/sans.otf", Obfuscation::Adobe),
        ]
    );
}

/// A resource under an algorithm that is neither is **encrypted**, and named with the
/// algorithm.
///
/// AES-256 here rather than a made-up URL, because a book encrypted with a key
/// this engine does not have is the case it is told apart for, and it is a
/// real thing a real distributor produces. What is obfuscated beside it is read.
#[cfg(feature = "epub")]
#[test]
fn an_algorithm_that_is_not_an_obfuscation_is_encryption() {
    let aes = "http://www.w3.org/2001/04/xmlenc#aes256-cbc";
    let bytes = encryption(&format!(
        "{}{}",
        encrypted_data(aes, "EPUB/text/chapter1.xhtml"),
        encrypted_data(IDPF_OBFUSCATION, "EPUB/fonts/serif.otf"),
    ));
    let parsed = parse_encryption(&bytes, &limits()).expect("it reads");
    assert_eq!(
        parsed.encrypted(),
        [EncryptedResource {
            path: "EPUB/text/chapter1.xhtml".to_owned(),
            algorithm: Some(aes.to_owned()),
        }]
    );
    assert_eq!(parsed.entries().len(), 1);
}

/// And so is one whose `<EncryptedData>` names **no** algorithm, which is a different
/// fact.
///
/// XML Encryption makes `<EncryptionMethod>` optional, on the grounds that the
/// key may imply it. This build has no key, so an algorithm it cannot see is
/// one it cannot agree to — and a reader that treated the absence as "nothing
/// to worry about" would hand ciphertext to a font parser. The algorithm of one
/// is not taken for that of the next.
#[cfg(feature = "epub")]
#[test]
fn an_encrypted_data_that_names_no_algorithm_is_encryption_too() {
    let bytes = encryption(&format!(
        "{}{}",
        encrypted_data(ADOBE_OBFUSCATION, "EPUB/fonts/sans.otf"),
        "<enc:EncryptedData><enc:CipherData>\
         <enc:CipherReference URI=\"EPUB/fonts/serif.otf\"/>\
         </enc:CipherData></enc:EncryptedData>",
    ));
    let parsed = parse_encryption(&bytes, &limits()).expect("it reads");
    assert_eq!(
        parsed.encrypted(),
        [EncryptedResource {
            path: "EPUB/fonts/serif.otf".to_owned(),
            algorithm: None,
        }]
    );
    assert_eq!(parsed.entries().len(), 1);
}

/// A file at that name whose root is not `encryption`, or whose markup will not
/// read, is the container being wrong rather than the book being encrypted.
///
/// Two different refusals for two different facts, and the pair matters: a
/// build that collapsed them would tell a host "this book is encrypted" about a
/// book that is merely malformed.
#[cfg(feature = "epub")]
#[test]
fn an_encryption_file_that_will_not_read_is_unreadable_and_not_encrypted() {
    assert_eq!(
        parse_encryption(b"<encryption", &limits()),
        Err(ArchiveRefusal::UnreadableContainer)
    );
    assert_eq!(
        parse_encryption(
            b"<enc:EncryptedData xmlns:enc=\"http://www.w3.org/2001/04/xmlenc#\"/>",
            &limits()
        ),
        Err(ArchiveRefusal::UnreadableContainer)
    );
    // A `CipherReference` that is not a container path: the file is wrong, and
    // believing it would mean not knowing which resource is obfuscated.
    let bytes = encryption(&encrypted_data(IDPF_OBFUSCATION, "http://elsewhere/x.otf"));
    assert_eq!(
        parse_encryption(&bytes, &limits()),
        Err(ArchiveRefusal::UnreadableContainer)
    );
}

/// An `encryption.xml` with no `<EncryptedData>` at all is an empty answer and
/// not a refusal.
#[cfg(feature = "epub")]
#[test]
fn an_empty_encryption_file_leaves_the_book_readable() {
    let parsed = parse_encryption(&encryption(""), &limits()).expect("nothing encrypted");
    assert!(parsed.entries().is_empty() && parsed.encrypted().is_empty());
}

// ---- Section 5: the package document ----------------------------------------

/// A package document around a body, at version 3.0.
#[cfg(feature = "epub")]
fn opf(body: &str) -> Vec<u8> {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="pub-id">{body}</package>"#
    )
    .into_bytes()
}

/// §5.5.3.1's three required elements, spelled the way both producers do.
const METADATA: &str = concat!(
    r#"<metadata xmlns:dc="http://purl.org/dc/elements/1.1/">"#,
    r#"<dc:identifier id="pub-id">urn:uuid:00000000-0000-4000-8000-000000000000</dc:identifier>"#,
    r#"<dc:title>A Book</dc:title>"#,
    r#"<dc:language>en</dc:language>"#,
    r#"<dc:creator>Somebody</dc:creator>"#,
    r#"</metadata>"#
);

/// One manifest item and one spine itemref naming it.
const ONE_CHAPTER: &str = concat!(
    r#"<manifest><item id="c1" href="ch1.xhtml" media-type="application/xhtml+xml"/></manifest>"#,
    r#"<spine><itemref idref="c1"/></spine>"#
);

#[cfg(feature = "epub")]
fn package(body: &str) -> Result<Package, ArchiveRefusal> {
    parse_package(&opf(body), "EPUB/content.opf", &limits())
}

/// §5.5.3.1's three, and the `unique-identifier` milestone 9's key is the SHA-1
/// of.
///
/// Four claims and not one: the three elements are independent, and the fourth
/// — which `dc:identifier` the `unique-identifier` attribute *points at* — is
/// independent of all of them. A book may carry three identifiers and name
/// none of them, which is `PackageDefect::UniqueIdentifierUnresolved` and is
/// the only one of the four that leaves milestone 9 with no key.
#[cfg(feature = "epub")]
#[test]
fn the_three_required_dublin_core_elements_and_the_unique_identifier() {
    let read = package(&format!("{METADATA}{ONE_CHAPTER}")).expect("a book");
    assert_eq!(read.title(), Some("A Book"));
    assert_eq!(read.language(), Some("en"));
    assert_eq!(read.creator(), Some("Somebody"));
    assert_eq!(
        read.unique_identifier(),
        Some("urn:uuid:00000000-0000-4000-8000-000000000000")
    );
    assert!(read.defects().is_empty(), "{:?}", read.defects());

    // Each of the two that stand alone, missing on its own and reported on its
    // own.
    for (drop_from, want) in [
        (r#"<dc:title>A Book</dc:title>"#, PackageDefect::NoTitle),
        (
            r#"<dc:language>en</dc:language>"#,
            PackageDefect::NoLanguage,
        ),
    ] {
        let read = package(&format!("{}{ONE_CHAPTER}", METADATA.replace(drop_from, "")))
            .expect("still a book");
        assert_eq!(read.defects(), [want], "dropping {drop_from}");
    }

    // The identifier is a pair: dropping it loses *two* facts, because the
    // `unique-identifier` then points at nothing either. A build reporting one
    // of the two would pass a test that only looked for the other.
    let no_id = METADATA.replace(
        r#"<dc:identifier id="pub-id">urn:uuid:00000000-0000-4000-8000-000000000000</dc:identifier>"#,
        "",
    );
    let read = package(&format!("{no_id}{ONE_CHAPTER}")).expect("still a book");
    assert_eq!(
        read.defects(),
        [
            PackageDefect::NoIdentifier,
            PackageDefect::UniqueIdentifierUnresolved
        ]
    );
    assert_eq!(read.unique_identifier(), None);

    // And the sharper half: identifiers present, and the attribute names none
    // of them. Only the second defect fires, and there is still no key.
    let elsewhere = METADATA.replace(r#"id="pub-id""#, r#"id="somewhere-else""#);
    let read = package(&format!("{elsewhere}{ONE_CHAPTER}")).expect("still a book");
    assert_eq!(read.defects(), [PackageDefect::UniqueIdentifierUnresolved]);
    assert_eq!(read.unique_identifier(), None);
}

/// A manifest `href` resolves against the **package document**, which is the
/// general rule milestone 3 built and had no caller for.
///
/// Both real shapes are here because both are real: 213 of the 412 hrefs in the
/// two corpora are flat and 199 name a directory, and one producer puts its
/// package document at the archive root while the other puts it under `EPUB/`.
/// A build that resolved against the container root reads every flat book
/// correctly and loses every nested one, which is the direction that looks like
/// a missing file.
#[cfg(feature = "epub")]
#[test]
fn a_manifest_href_resolves_against_the_package_document() {
    for (opf_path, href, want) in [
        ("EPUB/content.opf", "text/ch1.xhtml", "EPUB/text/ch1.xhtml"),
        ("EPUB/content.opf", "ch1.xhtml", "EPUB/ch1.xhtml"),
        ("EPUB/content.opf", "../images/a.png", "images/a.png"),
        ("content.opf", "ch1.xhtml", "ch1.xhtml"),
        ("OEBPS/content.opf", "ch1.xhtml", "OEBPS/ch1.xhtml"),
        // A fragment is not part of a path, and milestone 8's cross-references
        // carry one on nearly every href.
        ("EPUB/content.opf", "ch1.xhtml#top", "EPUB/ch1.xhtml"),
        // Percent-decoded per segment, per §4.2.5 and RFC 3986.
        ("EPUB/content.opf", "a%20b.xhtml", "EPUB/a b.xhtml"),
    ] {
        let body = format!(
            r#"{METADATA}<manifest><item id="c1" href="{href}" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c1"/></spine>"#
        );
        let read = parse_package(&opf(&body), opf_path, &limits()).expect("a book");
        assert_eq!(
            read.items()[0].path.as_deref(),
            Some(want),
            "{href} from {opf_path}"
        );
    }

    // And a reference that is not a container path at all leaves no path, which
    // is a different fact from a path naming no entry.
    let body = format!(
        r#"{METADATA}<manifest><item id="c1" href="http://example.invalid/a.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c1"/></spine>"#
    );
    let read = parse_package(&opf(&body), "EPUB/content.opf", &limits()).expect("a book");
    assert_eq!(read.items()[0].path, None);
}

/// §5.4.1's version: 2.0 and 3.x are read, everything else is refused **by
/// name**, and an absent attribute lands in the same place with the same
/// argument.
#[cfg(feature = "epub")]
#[test]
fn a_package_version_is_two_or_three_and_anything_else_is_refused_by_name() {
    for (value, want) in [
        ("2.0", Some(PackageVersion::Epub2)),
        ("2.0.1", Some(PackageVersion::Epub2)),
        ("3.0", Some(PackageVersion::Epub3)),
        ("3.1", Some(PackageVersion::Epub3)),
        ("3.3", Some(PackageVersion::Epub3)),
        ("1.0", None),
        ("4.0", None),
        ("3", None),
        ("3.0beta", None),
        ("", None),
        ("three", None),
    ] {
        assert_eq!(PackageVersion::from_attribute(value), want, "{value:?}");
    }

    // Through the parser, which is where the refusal is a caller's answer.
    for value in ["2.0", "3.0"] {
        let markup = format!(
            r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="{value}" unique-identifier="pub-id">{METADATA}{ONE_CHAPTER}</package>"#
        );
        assert!(parse_package(markup.as_bytes(), "content.opf", &limits()).is_ok());
    }
    for value in ["4.0", "1.0", "0.999"] {
        let markup = format!(
            r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="{value}" unique-identifier="pub-id">{METADATA}{ONE_CHAPTER}</package>"#
        );
        assert_eq!(
            parse_package(markup.as_bytes(), "content.opf", &limits()),
            Err(ArchiveRefusal::UnsupportedPackageVersion),
            "{value}"
        );
    }
    // Absent, which §5.4.1 forbids and which this build cannot guess at.
    let markup = format!(
        r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" unique-identifier="pub-id">{METADATA}{ONE_CHAPTER}</package>"#
    );
    assert_eq!(
        parse_package(markup.as_bytes(), "content.opf", &limits()),
        Err(ArchiveRefusal::UnsupportedPackageVersion)
    );
}

/// EPUB 2.0's OPF reads through the same parser, with the shapes only it has.
///
/// `opf:role` and `opf:file-as` on a `dc:` element, `opf:scheme` on the
/// identifier, a `<guide>` beside the spine and no `properties` anywhere:
/// exactly what milestone 1 measured both producers writing into their EPUB 2
/// output. None of it changes what a spine is, which is the whole claim behind
/// calling EPUB 2 a compatibility surface rather than a second reader.
#[cfg(feature = "epub")]
#[test]
fn an_epub_2_package_reads_through_the_same_parser() {
    let markup = concat!(
        r#"<?xml version='1.0' encoding='utf-8'?>"#,
        r#"<package xmlns="http://www.idpf.org/2007/opf" version="2.0" unique-identifier="uuid_id">"#,
        r#"<metadata xmlns:opf="http://www.idpf.org/2007/opf" xmlns:dc="http://purl.org/dc/elements/1.1/">"#,
        r#"<dc:title>A Short Account of Containers</dc:title>"#,
        r#"<dc:language>en</dc:language>"#,
        r#"<dc:creator opf:file-as="Unknown" opf:role="aut">The tinker-pdf authors</dc:creator>"#,
        r#"<dc:identifier id="uuid_id" opf:scheme="uuid">dce0f952-1c42-416b-85ab-c87b15b1125d</dc:identifier>"#,
        r#"</metadata>"#,
        r#"<manifest><item id="html4" href="index_split_000.html" media-type="application/xhtml+xml"/>"#,
        r#"<item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/></manifest>"#,
        r#"<spine toc="ncx"><itemref idref="html4"/></spine>"#,
        r#"<guide><reference type="toc" title="TOC" href="toc.html"/></guide>"#,
        r#"</package>"#
    );
    let read = parse_package(markup.as_bytes(), "content.opf", &limits()).expect("a book");
    assert_eq!(read.version(), PackageVersion::Epub2);
    assert_eq!(read.title(), Some("A Short Account of Containers"));
    assert_eq!(read.creator(), Some("The tinker-pdf authors"));
    assert_eq!(
        read.unique_identifier(),
        Some("dce0f952-1c42-416b-85ab-c87b15b1125d")
    );
    assert_eq!(read.toc(), Some("ncx"));
    assert_eq!(read.spine().len(), 1);
    assert!(read.defects().is_empty(), "{:?}", read.defects());
    // `<guide>` is at depth two and is not a section this build reads; its
    // `<reference>` is neither an item nor an itemref.
    assert_eq!(read.items().len(), 2);
    assert_eq!(read.items()[1].core, Some(CoreMediaType::Ncx));
}

/// §3.2's core media types, and the two of them that are content documents.
#[cfg(feature = "epub")]
#[test]
fn the_core_media_types_are_the_closed_set_section_3_2_names() {
    for (spelled, want) in [
        ("application/xhtml+xml", Some(CoreMediaType::Xhtml)),
        ("image/svg+xml", Some(CoreMediaType::Svg)),
        ("text/css", Some(CoreMediaType::Css)),
        // Case-insensitive and parameters discarded, per RFC 2045 §5.1.
        ("TEXT/CSS", Some(CoreMediaType::Css)),
        ("text/css; charset=utf-8", Some(CoreMediaType::Css)),
        ("  text/css  ", Some(CoreMediaType::Css)),
        ("image/png", Some(CoreMediaType::Png)),
        ("image/jpeg", Some(CoreMediaType::Jpeg)),
        ("image/gif", Some(CoreMediaType::Gif)),
        ("image/webp", Some(CoreMediaType::WebP)),
        ("audio/mpeg", Some(CoreMediaType::Mp3)),
        ("audio/ogg; codecs=opus", Some(CoreMediaType::OggOpus)),
        ("font/otf", Some(CoreMediaType::OpenType)),
        // 3.0's spelling of the same face, which both obfuscated samples use.
        ("application/vnd.ms-opentype", Some(CoreMediaType::OpenType)),
        ("application/font-woff", Some(CoreMediaType::Woff)),
        ("font/woff2", Some(CoreMediaType::Woff2)),
        ("text/javascript", Some(CoreMediaType::JavaScript)),
        ("application/x-dtbncx+xml", Some(CoreMediaType::Ncx)),
        ("application/pls+xml", Some(CoreMediaType::Pls)),
        // Real, from the fetched corpus, and in nobody's core set.
        ("application/x-epub-quiz", None),
        ("application/pdf", None),
        ("", None),
    ] {
        assert_eq!(CoreMediaType::from_media_type(spelled), want, "{spelled}");
    }

    // The two that are content documents, and the ones that are not. A build
    // that answered "core" where §5.7.2 asks "content document" would put a PNG
    // in the spine and call it a chapter.
    assert!(CoreMediaType::Xhtml.content_document());
    assert!(CoreMediaType::Svg.content_document());
    for other in [
        CoreMediaType::Css,
        CoreMediaType::Png,
        CoreMediaType::Ncx,
        CoreMediaType::OpenType,
    ] {
        assert!(!other.content_document(), "{other:?}");
    }
}

/// §5.6.2's `properties`, including a token no version of the specification
/// defines.
#[cfg(feature = "epub")]
#[test]
fn manifest_properties_are_read_and_an_unknown_token_is_kept_as_written() {
    let body = format!(
        r#"{METADATA}<manifest>
           <item id="c1" href="ch1.xhtml" media-type="application/xhtml+xml" properties="mathml scripted"/>
           <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
           <item id="t" href="t.xhtml" media-type="application/xhtml+xml" properties="svg calibre:title-page"/>
           <item id="cover" href="c.png" media-type="image/png" properties="cover-image"/>
           </manifest><spine><itemref idref="c1"/></spine>"#
    );
    let read = package(&body).expect("a book");
    assert!(read.items()[0].has(Property::MathMl));
    assert!(read.items()[0].has(Property::Scripted));
    assert!(!read.items()[0].has(Property::Nav));
    assert_eq!(read.nav().map(|i| i.id.as_str()), Some("nav"));
    assert_eq!(read.cover_image().map(|i| i.id.as_str()), Some("cover"));
    // An extension token is kept and matches nothing, which is the honest
    // answer rather than an eighth property nobody defined.
    assert_eq!(read.items()[2].properties, ["svg", "calibre:title-page"]);
    assert_eq!(Property::from_token("calibre:title-page"), None);

    // Counted per book with the count, and `nav`, `cover-image` and `mathml`
    // are absent because they are honoured rather than unimplemented.
    let mut counted = read.unimplemented();
    counted.sort_by_key(|(p, _)| format!("{p:?}"));
    assert_eq!(counted, vec![(Property::Scripted, 1), (Property::Svg, 1)]);
}

/// §3.5.1's fallback chain, and the two rules that bound it.
///
/// **A depth cap and a cycle guard are not one rule.** A chain of seventeen
/// links is not a cycle, and a cycle of two is not deep; each case is
/// here with its own name, so deleting either check fails a test the other
/// cannot.
#[cfg(feature = "epub")]
#[test]
fn a_fallback_chain_reaches_a_content_document_or_says_why_it_did_not() {
    // A foreign resource falling back to XHTML: what §3.5.1 exists for.
    let body = format!(
        r#"{METADATA}<manifest>
           <item id="odd" href="a.pdf" media-type="application/pdf" fallback="c1"/>
           <item id="c1" href="ch1.xhtml" media-type="application/xhtml+xml"/>
           </manifest><spine><itemref idref="odd"/></spine>"#
    );
    let read = package(&body).expect("a book");
    let start = read.item_by_id("odd").expect("the foreign item");
    assert_eq!(
        read.content_document(start).map(|i| i.id.as_str()),
        Ok("c1")
    );

    // A core media type that is not a content document does not terminate a
    // chain: a PNG is core and is not a chapter.
    let body = format!(
        r#"{METADATA}<manifest>
           <item id="odd" href="a.pdf" media-type="application/pdf" fallback="pic"/>
           <item id="pic" href="a.png" media-type="image/png"/>
           </manifest><spine><itemref idref="odd"/></spine>"#
    );
    let read = package(&body).expect("a book");
    let start = read.item_by_id("odd").expect("the foreign item");
    assert_eq!(
        read.content_document(start),
        Err(FallbackDefect::NoFallback)
    );

    // A fallback naming nothing.
    let body = format!(
        r#"{METADATA}<manifest>
           <item id="odd" href="a.pdf" media-type="application/pdf" fallback="nobody"/>
           <item id="c1" href="ch1.xhtml" media-type="application/xhtml+xml"/>
           </manifest><spine><itemref idref="odd"/></spine>"#
    );
    let read = package(&body).expect("a book");
    let start = read.item_by_id("odd").expect("the foreign item");
    assert_eq!(
        read.content_document(start),
        Err(FallbackDefect::Unresolved)
    );

    // A cycle of two, which is not deep.
    let body = format!(
        r#"{METADATA}<manifest>
           <item id="a" href="a.pdf" media-type="application/pdf" fallback="b"/>
           <item id="b" href="b.pdf" media-type="application/pdf" fallback="a"/>
           </manifest><spine><itemref idref="a"/></spine>"#
    );
    let read = package(&body).expect("a book");
    let start = read.item_by_id("a").expect("the foreign item");
    assert_eq!(read.content_document(start), Err(FallbackDefect::Cyclic));

    // And a chain one past the cap, with every link distinct — which no cycle
    // guard can see.
    let links: String = (0..=MAX_EPUB_FALLBACK_DEPTH)
        .map(|at| {
            format!(
                r#"<item id="f{at}" href="f{at}.pdf" media-type="application/pdf" fallback="f{}"/>"#,
                at + 1
            )
        })
        .collect();
    let body = format!(
        r#"{METADATA}<manifest>{links}<item id="f{}" href="ch1.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="f0"/></spine>"#,
        MAX_EPUB_FALLBACK_DEPTH + 1
    );
    let read = package(&body).expect("a book");
    let start = read.item_by_id("f0").expect("the first link");
    assert_eq!(read.content_document(start), Err(FallbackDefect::TooDeep));

    // One link shorter and it resolves, which is what says the cap is where it
    // says it is rather than somewhere near it.
    let links: String = (0..MAX_EPUB_FALLBACK_DEPTH)
        .map(|at| {
            format!(
                r#"<item id="f{at}" href="f{at}.pdf" media-type="application/pdf" fallback="f{}"/>"#,
                at + 1
            )
        })
        .collect();
    let body = format!(
        r#"{METADATA}<manifest>{links}<item id="f{}" href="ch1.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="f0"/></spine>"#,
        MAX_EPUB_FALLBACK_DEPTH
    );
    let read = package(&body).expect("a book");
    let start = read.item_by_id("f0").expect("the first link");
    let found = read.content_document(start).map(|item| item.href.as_str());
    assert_eq!(found, Ok("ch1.xhtml"));
}

/// §5.7's spine: order, `linear`, and the spine element's own attributes.
#[cfg(feature = "epub")]
#[test]
fn the_spine_is_read_in_document_order_and_non_linear_items_stay_in_it() {
    let body = format!(
        r#"{METADATA}<manifest>
           <item id="a" href="a.xhtml" media-type="application/xhtml+xml"/>
           <item id="b" href="b.xhtml" media-type="application/xhtml+xml"/>
           <item id="c" href="c.xhtml" media-type="application/xhtml+xml"/>
           </manifest>
           <spine toc="ncx" page-progression-direction="rtl">
           <itemref idref="a"/><itemref idref="b" linear="no"/><itemref idref="c" linear="yes"/>
           </spine>"#
    );
    let read = package(&body).expect("a book");
    let order: Vec<&str> = read.spine().iter().map(|s| s.idref.as_str()).collect();
    assert_eq!(order, ["a", "b", "c"], "document order is reading order");
    assert_eq!(
        read.spine().iter().map(|s| s.linear).collect::<Vec<_>>(),
        [true, false, true],
        "a non-linear item is recorded and keeps its place"
    );
    assert_eq!(read.toc(), Some("ncx"));
    assert!(read.right_to_left());
}

/// A package document with no `<manifest>`, no `<spine>` or an empty spine is
/// refused, and each by the name that is true of it.
#[cfg(feature = "epub")]
#[test]
fn a_package_document_without_a_spine_is_refused_by_its_own_name() {
    for (body, want) in [
        (
            format!("{METADATA}<manifest/><spine/>"),
            ArchiveRefusal::EmptySpine,
        ),
        (
            format!("{METADATA}<manifest/>"),
            ArchiveRefusal::UnreadablePackageDocument,
        ),
        (
            format!(r#"{METADATA}<spine><itemref idref="c1"/></spine>"#),
            ArchiveRefusal::UnreadablePackageDocument,
        ),
    ] {
        assert_eq!(package(&body), Err(want), "{body}");
    }

    // Markup that is not a package document at all.
    assert_eq!(
        parse_package(b"<package", "content.opf", &limits()),
        Err(ArchiveRefusal::UnreadablePackageDocument)
    );
    // The right element in the wrong namespace, which is the near miss a
    // local-name comparison would take for a package document.
    let wrong_ns = format!(
        r#"<package xmlns="http://example.invalid/opf" version="3.0">{METADATA}{ONE_CHAPTER}</package>"#
    );
    assert_eq!(
        parse_package(wrong_ns.as_bytes(), "content.opf", &limits()),
        Err(ArchiveRefusal::UnreadablePackageDocument)
    );
}

/// A `<manifest>` and a `<spine>` past their caps refuse rather than truncate.
///
/// Truncating would produce a book with the right shape and the wrong pages,
/// which is this gap's own failure mode wearing a smaller hat — gap 30's
/// argument for refusing a package whose work total is spent, one format over.
#[cfg(feature = "epub")]
#[test]
fn the_manifest_and_spine_caps_refuse_rather_than_truncate() {
    let l = limits();

    let items: String = (0..=l.max_manifest_items)
        .map(|at| {
            format!(r#"<item id="i{at}" href="c{at}.xhtml" media-type="application/xhtml+xml"/>"#)
        })
        .collect();
    let body =
        format!(r#"{METADATA}<manifest>{items}</manifest><spine><itemref idref="i0"/></spine>"#);
    assert_eq!(package(&body), Err(ArchiveRefusal::TooLarge));

    let refs: String = (0..=l.max_spine_items)
        .map(|_| r#"<itemref idref="c1"/>"#.to_owned())
        .collect();
    let body = format!(
        r#"{METADATA}<manifest><item id="c1" href="ch1.xhtml" media-type="application/xhtml+xml"/></manifest><spine>{refs}</spine>"#
    );
    assert_eq!(package(&body), Err(ArchiveRefusal::TooLarge));

    // **The spine cap is not bounded by the manifest cap**, which is what this
    // fixture says out loud: four thousand and ninety-six itemrefs naming
    // *one* manifest item. Gap 30 found the same shape in `PageContent`.
    let refs: String = (0..l.max_spine_items)
        .map(|_| r#"<itemref idref="c1"/>"#.to_owned())
        .collect();
    let body = format!(
        r#"{METADATA}<manifest><item id="c1" href="ch1.xhtml" media-type="application/xhtml+xml"/></manifest><spine>{refs}</spine>"#
    );
    let read = package(&body).expect("at the cap it is a book");
    assert_eq!(read.spine().len(), l.max_spine_items);
    assert_eq!(read.items().len(), 1);
}

/// §5.6.1 makes an item's `id` unique; two items with one `id` are read as the
/// first and warned about.
#[cfg(feature = "epub")]
#[test]
fn two_manifest_items_with_one_id_are_read_as_the_first() {
    let body = format!(
        r#"{METADATA}<manifest>
           <item id="c1" href="first.xhtml" media-type="application/xhtml+xml"/>
           <item id="c1" href="second.xhtml" media-type="application/xhtml+xml"/>
           </manifest><spine><itemref idref="c1"/></spine>"#
    );
    let read = package(&body).expect("still a book");
    assert_eq!(read.defects(), [PackageDefect::DuplicateItemId]);
    assert_eq!(
        read.item_by_id("c1").map(|i| i.href.as_str()),
        Some("first.xhtml")
    );
}

/// The manifest's index answers every `id` with its first item, wherever in
/// the manifest it stands, and nothing for an `id` no item carries; two `id`s
/// repeated are one defect, as one is.
#[cfg(feature = "epub")]
#[test]
fn every_id_finds_its_first_item_through_the_index() {
    let items: String = (0..40)
        .map(|at| {
            format!(
                r#"<item id="c{}" href="ch{at}.xhtml" media-type="application/xhtml+xml"/>"#,
                at % 30
            )
        })
        .collect();
    let body =
        format!(r#"{METADATA}<manifest>{items}</manifest><spine><itemref idref="c0"/></spine>"#);
    let read = package(&body).expect("a book");
    assert_eq!(read.defects(), [PackageDefect::DuplicateItemId]);
    for id in 0..30 {
        assert_eq!(
            read.item_by_id(&format!("c{id}")).map(|i| i.href.as_str()),
            Some(format!("ch{id}.xhtml").as_str()),
            "c{id} answers with its first item"
        );
    }
    assert_eq!(read.item_by_id("c30"), None);
    assert_eq!(read.item_by_id(""), None);
}

/// A package document is read under `Doctype::Refuse`, which is a measurement
/// rather than milestone 2's relaxation being forgotten.
///
/// **Zero of the twenty-six package documents in either corpus carries a
/// document type declaration**, where 100 % of one producer's XHTML content
/// documents do. Extending the relaxation to a file that has never needed it
/// would widen the attack surface for nothing.
#[cfg(feature = "epub")]
#[test]
fn a_doctype_on_a_package_document_is_refused_rather_than_skipped() {
    let markup = format!(
        r#"<?xml version="1.0"?><!DOCTYPE package><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="pub-id">{METADATA}{ONE_CHAPTER}</package>"#
    );
    assert_eq!(
        parse_package(markup.as_bytes(), "content.opf", &limits()),
        Err(ArchiveRefusal::UnreadablePackageDocument)
    );
}

// ---- The page box a caller states -------------------------------------------

/// [`BookLayout::sanitised`] replaces each unusable number **on its own**, and
/// names each on its own.
///
/// Three fields, three defects, and a caller that passed a bad width and a bad
/// font size has two bugs rather than "unusable options". A build that replaced
/// the whole struct when one field was wrong would throw away a page box the
/// caller meant.
#[test]
fn an_unusable_open_option_is_replaced_on_its_own_and_named_on_its_own() {
    let (layout, defects) = BookLayout::sanitised(DEFAULT_PAGE, DEFAULT_FONT_SIZE);
    assert_eq!(layout.page, DEFAULT_PAGE);
    assert_eq!(layout.font_size, DEFAULT_FONT_SIZE);
    assert!(defects.is_empty());

    // Each field alone, and the others survive.
    let (layout, defects) = BookLayout::sanitised((f64::NAN, 800.0), 11.0);
    assert_eq!(layout.page, (DEFAULT_PAGE.0, 800.0));
    assert_eq!(layout.font_size, 11.0);
    assert_eq!(defects, [BookOptionDefect::PageWidth]);

    let (layout, defects) = BookLayout::sanitised((600.0, -1.0), 11.0);
    assert_eq!(layout.page, (600.0, DEFAULT_PAGE.1));
    assert_eq!(defects, [BookOptionDefect::PageHeight]);

    let (layout, defects) = BookLayout::sanitised((600.0, 800.0), 0.0);
    assert_eq!(layout.page, (600.0, 800.0));
    assert_eq!(layout.font_size, DEFAULT_FONT_SIZE);
    assert_eq!(defects, [BookOptionDefect::FontSize]);

    // Annex C.2's ceiling: 14 400 is a page and 14 401 is not.
    let (layout, defects) = BookLayout::sanitised((MAX_PAGE_SIDE, MAX_PAGE_SIDE), 12.0);
    assert_eq!(layout.page, (MAX_PAGE_SIDE, MAX_PAGE_SIDE));
    assert!(defects.is_empty());
    let (_, defects) = BookLayout::sanitised((MAX_PAGE_SIDE + 1.0, MAX_PAGE_SIDE + 1.0), 12.0);
    assert_eq!(
        defects,
        [BookOptionDefect::PageWidth, BookOptionDefect::PageHeight]
    );

    // A font larger than the page it would be set on is not a book. The bound
    // is the page rather than a constant, so a tall page keeps a large font.
    let (layout, defects) = BookLayout::sanitised((432.0, 648.0), 649.0);
    assert_eq!(layout.font_size, DEFAULT_FONT_SIZE);
    assert_eq!(defects, [BookOptionDefect::FontSize]);
    let (layout, defects) = BookLayout::sanitised((432.0, 2000.0), 649.0);
    assert_eq!(layout.font_size, 649.0);
    assert!(defects.is_empty());

    // And all three at once, each named.
    let (layout, defects) = BookLayout::sanitised((f64::INFINITY, f64::NEG_INFINITY), f64::NAN);
    assert_eq!(layout, BookLayout::default());
    assert_eq!(
        defects,
        [
            BookOptionDefect::PageWidth,
            BookOptionDefect::PageHeight,
            BookOptionDefect::FontSize
        ]
    );
}

// ---- The element tree (gap 31, milestone 8) ---------------------------------

fn dom(markup: &str) -> super::xhtml::Dom {
    super::xhtml::read(markup.as_bytes(), &XmlLimits::DEFAULT).expect("markup")
}

/// A tree put inside more elements is the tree that the markup with those elements round it
/// is, and a document's own namespace is XHTML's where it says so.
#[test]
fn a_tree_goes_inside_more_elements() {
    let within = "<p dir=\"auto\">\u{5D0}<b>b</b> <i>c</i></p>d";
    let body = format!(
        "<body xmlns=\"{}\">{within}</body>",
        super::xhtml::XHTML_NAMESPACE
    );
    let whole = format!(
        "<html xmlns=\"{}\"><x>{body}</x></html>",
        super::xhtml::XHTML_NAMESPACE
    );
    let inside = dom(&body).inside(&["html", "x"]);
    let expected = dom(&whole);
    assert_eq!(inside.root, expected.root);
    let without_namespaces = |tree: &super::xhtml::Dom| {
        let mut nodes = tree.nodes.clone();
        for node in &mut nodes {
            node.attributes.retain(|(name, _)| name != "xmlns");
        }
        nodes
    };
    assert_eq!(without_namespaces(&inside), without_namespaces(&expected));
    assert_eq!(dom(&body).inside(&[]).nodes, dom(&body).nodes);

    let misspelled = body.replace("1999/xhtml", "1999/xtml");
    assert!(!dom(&misspelled).nodes[0].is_html());
    let taken = dom(&misspelled).taken_as_xhtml();
    assert_eq!(without_namespaces(&taken), without_namespaces(&dom(&body)));
    let picture = "<svg xmlns=\"http://www.w3.org/2000/svg\"><p/></svg>";
    assert_eq!(dom(picture).taken_as_xhtml().nodes, dom(picture).nodes);
}

/// **A sibling is an *element* sibling**, and the text between two of them is
/// not one.
///
/// `selectors-4` §14's `+` and `~` walk element siblings; a build that took the
/// previous *node* would find a text node for every indented producer's output
/// and would match `li + li` on nothing at all. The fixture is indented the way
/// milestone 1's real books are, which is the only way this can be seen.
#[test]
fn siblings_skip_the_whitespace_between_them() {
    let tree = dom("<ul>\n  <li>a</li>\n  <li>b</li>\n  <li>c</li>\n</ul>");
    let items: Vec<usize> = tree
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| node.name == "li")
        .map(|(at, _)| at)
        .collect();
    assert_eq!(items.len(), 3);
    assert_eq!(tree.nodes[items[0]].previous, None);
    assert_eq!(tree.nodes[items[0]].next, Some(items[1]));
    assert_eq!(tree.nodes[items[1]].previous, Some(items[0]));
    assert_eq!(tree.nodes[items[1]].next, Some(items[2]));
    assert_eq!(tree.nodes[items[2]].next, None);
}

/// Elements arrive in document order with every parent before its child.
///
/// `tinker_pdf_css::cascade::cascade` refuses a slice that is not, by name, and
/// this is the producer that has to satisfy it. The tree is deliberately deep
/// and wide so that a builder that appended a child before its parent would be
/// caught rather than happening to agree.
#[test]
fn elements_are_in_document_order() {
    let tree = dom("<a><b><c/></b><d><e><f/></e></d></a>");
    for (index, node) in tree.nodes.iter().enumerate() {
        if let Some(parent) = node.parent {
            assert!(parent < index, "{} is after its parent", node.name);
        }
    }
    let names: Vec<&str> = tree.nodes.iter().map(|node| node.name.as_str()).collect();
    assert_eq!(names, ["a", "b", "c", "d", "e", "f"]);
}

/// **The tree of a document with an `epub:switch` is that of the document in which the
/// switch holds nothing but the branch that is drawn**, every link of it, whatever else is
/// written in the switch and however the elements after it were numbered.
#[test]
fn the_branches_that_are_not_drawn_are_in_no_tree() {
    use super::xhtml::MarkupDefect;

    let document = |before: &str, after: &str| {
        dom(&format!(
            concat!(
                "<d xmlns:e=\"http://www.idpf.org/2007/ops\"><p/>x<e:switch>{}",
                "<e:default><i>a</i> <b/></e:default>{}</e:switch>y<p id=\"p\"><q/></p><p/></d>"
            ),
            before, after
        ))
    };
    let case = "<e:case required-namespace=\"urn:x\"><u><s/></u>t</e:case>";
    let alone = document("", "");
    assert_eq!(alone.nodes.len(), 9);
    let two = format!("\n  {case}\n  {case}\n");
    let nested = case.replace("<s/>", &format!("<e:switch>{case}</e:switch>"));
    for (before, after) in [
        (case, ""),
        ("\n  ", "\n"),
        (&*two, "<e:default><u/></e:default>"),
        (case, &*two),
        (&*nested, "<u/>"),
    ] {
        let read = document(before, after);
        assert_eq!(read.nodes, alone.nodes, "{before} {after}");
        assert_eq!((read.root, read.defects), (Some(0), Vec::new()));
        assert_eq!(read.nodes[6].id.as_deref(), Some("p"));
    }
    let undrawn = dom(&format!(
        "<e:switch xmlns:e=\"http://www.idpf.org/2007/ops\">{two}</e:switch>"
    ));
    assert_eq!(undrawn.nodes.len(), 1);
    assert_eq!(undrawn.defects, [MarkupDefect::SwitchWithoutDefault]);
    let empty = dom("<e:switch xmlns:e=\"http://www.idpf.org/2007/ops\"> </e:switch>");
    assert_eq!((empty.nodes.len(), empty.defects), (1, Vec::new()));
}

/// A CDATA section is character data, and losing it loses a stylesheet.
///
/// Not hypothetical: it is where a producer puts a `<style>` element's body.
#[test]
fn a_cdata_section_is_text_and_not_markup() {
    let tree = dom("<style><![CDATA[p { color: red }]]></style>");
    let text: String = tree.nodes[0]
        .children
        .iter()
        .map(|child| match child {
            super::xhtml::Child::Text(text) => text.clone(),
            super::xhtml::Child::Element(_) => String::new(),
        })
        .collect();
    assert_eq!(text, "p { color: red }");
}

/// **A document that stops half way keeps the tree it had**, and says so.
///
/// Ruling 2: a chapter with one unescaped `&` in its last paragraph should lose
/// the paragraph and not the chapter. Two claims — the defect is named and the
/// text before it survives — because a build that returned an empty tree with
/// the defect set would pass a test for either one alone.
#[test]
fn truncated_markup_keeps_what_it_read_and_names_the_defect() {
    let tree = dom("<body><p>kept</p><p>lost");
    assert!(tree
        .defects
        .contains(&super::xhtml::MarkupDefect::Truncated));
    assert!(tree.nodes.iter().any(|node| node.name == "p"));
    let text: String = tree
        .nodes
        .iter()
        .flat_map(|node| node.children.iter())
        .filter_map(|child| match child {
            super::xhtml::Child::Text(text) => Some(text.as_str()),
            super::xhtml::Child::Element(_) => None,
        })
        .collect();
    assert!(text.contains("kept"), "{text:?}");
}

/// `class` is a token list and `id` is not.
#[test]
fn the_class_attribute_is_a_token_list() {
    let tree = dom(r#"<p id="one two" class="  a   b  " style="color: red"/>"#);
    assert_eq!(tree.nodes[0].id.as_deref(), Some("one two"));
    assert_eq!(tree.nodes[0].classes, ["a", "b"]);
    assert_eq!(tree.nodes[0].style.as_deref(), Some("color: red"));
}

/// An element outside the XHTML namespace is **kept and known to be foreign**.
///
/// Two of the six committed books wrap their cover in an SVG `<image>`. Keeping
/// it costs a handful of nodes; forgetting that it is foreign would let this
/// build's user-agent rule for HTML's `<title>` hide an SVG one, or — worse —
/// let an SVG `<a>` become a link annotation.
#[test]
fn a_foreign_element_is_kept_and_is_not_html() {
    let tree = dom(concat!(
        r#"<html xmlns="http://www.w3.org/1999/xhtml">"#,
        r#"<body><svg xmlns="http://www.w3.org/2000/svg"><title>a</title></svg></body></html>"#
    ));
    let svg = tree
        .nodes
        .iter()
        .find(|node| node.name == "svg")
        .expect("the svg survived");
    assert!(!svg.is_html());
    let title = tree
        .nodes
        .iter()
        .find(|node| node.name == "title")
        .expect("its title survived");
    assert!(!title.is_html(), "an SVG title is not HTML's");
    let body = tree
        .nodes
        .iter()
        .find(|node| node.name == "body")
        .expect("the body");
    assert!(body.is_html());
}

/// A document with no namespace at all is treated as XHTML.
///
/// EPUB 2's XHTML 1.1 profile permits it and one committed producer writes it,
/// so a build that required the namespace would set two of the six books with
/// no user-agent rules whatever.
#[test]
fn a_document_with_no_namespace_is_still_html() {
    let tree = dom("<html><body><p>a</p></body></html>");
    assert!(tree.nodes.iter().all(super::xhtml::Node::is_html));
}

/// `Dom::contains` walks **up**, and it is what turns a positioned run back
/// into the element it came from.
#[test]
fn containment_is_the_ancestor_chain() {
    let tree = dom("<a><b><c/></b><d/></a>");
    let at = |name: &str| tree.nodes.iter().position(|n| n.name == name).unwrap();
    assert!(tree.contains(at("a"), at("c")));
    assert!(tree.contains(at("b"), at("c")));
    assert!(
        tree.contains(at("c"), at("c")),
        "an element contains itself"
    );
    assert!(!tree.contains(at("d"), at("c")));
    assert!(
        !tree.contains(at("c"), at("a")),
        "containment is not symmetric"
    );
}

// ---- The anonymous inline box -----------------------------------------------

/// **A paragraph does not pay its own margin twice.**
///
/// CSS 2.2 §9.2.2.1 wraps a text node in an anonymous inline box that inherits
/// from its parent and has no margin, no padding, no border and no background.
/// Giving the text the parent's own computed style instead is the shortcut that
/// looks identical on a `<span>` and doubles every margin on a `<p>` —
/// `tinker-pdf-layout` would see a block-level child and open a second box for
/// it.
#[test]
fn a_paragraph_does_not_pay_its_own_margin_twice() {
    use tinker_pdf_css::cascade::ComputedStyle;
    use tinker_pdf_css::property::{
        Color, Display, LengthPercentage, MarginValue, Sides, TextDecoration,
    };

    let mut parent = ComputedStyle::initial();
    parent.display = Display::Block;
    parent.margin = Sides::all(MarginValue::Length(LengthPercentage::Px(16.0)));
    parent.background_color = Color::BLACK;
    parent.text_decoration = TextDecoration::Underline;
    parent.font_size = 24.0;

    let inline = super::read::inline_box(&parent);
    assert_eq!(inline.display, Display::Inline, "the text is not a block");
    assert_eq!(
        inline.margin,
        Sides::all(MarginValue::Length(LengthPercentage::ZERO)),
        "the text carries the paragraph's margin"
    );
    assert_eq!(inline.background_color, Color::TRANSPARENT);
    // Inherited, because §7.2 says so.
    assert_eq!(inline.font_size, 24.0);
    // Nor has it §16.3.1's line, which is the paragraph's: layout has that go with
    // the text, and one that the text had as well would be drawn over it.
    assert_eq!(inline.text_decoration, TextDecoration::None);
}

/// `rel` is a token list, and two of its tokens decide whether a sheet is
/// applied.
///
/// **Neither corpus contains an alternate stylesheet**, so this rule is
/// unreachable from any real book and a defect injected into it survived the
/// whole suite. It is a function and a test for that reason: `rel="alternate
/// stylesheet"` is a theme the author marked as *not the default*, and applying
/// it would set the book in it.
#[test]
fn a_rel_token_list_decides_whether_a_stylesheet_is_applied() {
    use super::read::applies_as_stylesheet;
    assert!(applies_as_stylesheet("stylesheet"));
    assert!(applies_as_stylesheet("StyleSheet"), "the tokens fold case");
    assert!(
        applies_as_stylesheet("stylesheet next"),
        "a second token is not a reason to drop the sheet"
    );
    assert!(!applies_as_stylesheet("alternate stylesheet"));
    assert!(!applies_as_stylesheet("stylesheet alternate"));
    assert!(!applies_as_stylesheet(""));
    assert!(!applies_as_stylesheet("next"));
    assert!(
        !applies_as_stylesheet("stylesheets"),
        "a token is a whole token"
    );
}

/// The reader refuses a document that ends inside an element, so a partial tree
/// arrives **only** through that refusal.
///
/// The other half of the rule whose second enforcement was deleted: the tree
/// keeps what it read, the defect is named, and there is exactly one place that
/// names it.
#[test]
fn an_unterminated_element_is_the_readers_refusal_and_not_a_second_check() {
    let tree = dom("<body><p>kept</p><p>lost");
    assert_eq!(tree.defects, [super::xhtml::MarkupDefect::Truncated]);
    assert_eq!(
        tree.nodes.iter().filter(|node| node.name == "p").count(),
        2,
        "the element that was open when the document ended is still in the tree"
    );
    // And a document that ends properly has no defect at all, which is what
    // says the assertion above is about the document rather than about every
    // document.
    assert!(dom("<body><p>kept</p></body>").defects.is_empty());
}

// ---- Faces, and the codes a character is drawn with --------------------------

/// The twelve faces are twelve, and their indices are a bijection.
///
/// The resource names a document uses are `Bk{index}`, so two faces sharing an
/// index would draw one in the other's font and neither test nor renderer would
/// see it.
#[test]
fn every_face_has_its_own_index_and_its_own_base_font() {
    use std::collections::BTreeSet;
    let faces = super::paint::Face::all();
    assert_eq!(faces.len(), 12);
    let indices: BTreeSet<usize> = faces.iter().map(|face| face.index()).collect();
    assert_eq!(indices.len(), 12);
    assert_eq!(indices.iter().copied().max(), Some(11));
    let names: BTreeSet<&[u8]> = faces.iter().map(|face| face.base_font()).collect();
    assert_eq!(names.len(), 12, "two faces share a /BaseFont");
    let resources: BTreeSet<Vec<u8>> = faces.iter().map(|face| face.resource()).collect();
    let overflow: BTreeSet<Vec<u8>> = faces.iter().map(|face| face.overflow_resource()).collect();
    assert_eq!(resources.len(), 12);
    assert_eq!(overflow.len(), 12);
    assert!(
        resources.is_disjoint(&overflow),
        "a face's two fonts share a resource name"
    );
}

/// `css-fonts-4` §5's list is walked in the author's order, and a family this
/// build has never heard of moves to the next entry rather than ending the
/// walk.
#[test]
fn a_family_this_build_does_not_have_falls_through_to_the_next() {
    use super::paint::{Face, Generic};
    use tinker_pdf_css::property::{FontFamily, FontKerning, FontStyle};
    use tinker_pdf_layout::metrics::FontRequest;

    let face = |families: Vec<FontFamily>, weight: u16, style: FontStyle| {
        Face::of(&FontRequest {
            families: &families,
            weight,
            style,
            size: 16.0,
            kerning: FontKerning::Auto,
            features: &[],
            variations: &[],
            optical_sizing: tinker_pdf_css::property::FontOpticalSizing::Auto,
            language: None,
        })
    };

    // `Georgia, serif` is what pandoc writes on every book it produced here.
    let georgia = face(
        vec![FontFamily::Named("Georgia".to_owned()), FontFamily::Serif],
        400,
        FontStyle::Normal,
    );
    assert_eq!(georgia.generic, Generic::Serif);

    // A name nothing recognises, followed by one that is: the walk continues.
    let unknown = face(
        vec![
            FontFamily::Named("Nonesuch Display".to_owned()),
            FontFamily::Monospace,
        ],
        400,
        FontStyle::Normal,
    );
    assert_eq!(unknown.generic, Generic::Monospace);

    // And a list of nothing but names this build has never heard of resolves to
    // the initial family rather than to no face at all.
    let none = face(
        vec![FontFamily::Named("Nonesuch Display".to_owned())],
        400,
        FontStyle::Normal,
    );
    assert_eq!(none.generic, Generic::Serif);

    // `css-fonts-4` §2.2's threshold, either side of it.
    assert!(!face(vec![FontFamily::Serif], 500, FontStyle::Normal).bold);
    assert!(face(vec![FontFamily::Serif], 600, FontStyle::Normal).bold);
    assert!(face(vec![FontFamily::Serif], 400, FontStyle::Italic).italic);
    assert!(face(vec![FontFamily::Serif], 400, FontStyle::Oblique).italic);
}

/// The `WinAnsiEncoding` map, at the three ranges it is made of and at the
/// characters that are in none of them.
#[test]
fn the_encoding_covers_what_it_covers_and_says_so() {
    use super::paint::winansi_code;
    // Below 0x80 the encoding is ASCII by construction.
    assert_eq!(winansi_code('A'), Some(0x41));
    assert_eq!(winansi_code(' '), Some(0x20));
    // 0x80..=0x9F is the table, and this is where an em dash lives — the
    // character milestone 1's books carry ten of.
    assert_eq!(winansi_code('\u{2014}'), Some(0x97));
    assert_eq!(winansi_code('\u{2026}'), Some(0x85));
    assert_eq!(winansi_code('\u{2019}'), Some(0x92));
    // At and above 0xA0 it is Latin-1 by construction.
    assert_eq!(winansi_code('\u{e9}'), Some(0xE9));
    assert_eq!(winansi_code('\u{a0}'), Some(0xA0));
    // And the ones it does not cover, including the non-breaking hyphen the
    // corpus carries three of and the Japanese line it carries in five books.
    assert_eq!(winansi_code('\u{2011}'), None);
    assert_eq!(winansi_code('\u{65e5}'), None);
    assert_eq!(winansi_code('\u{4e00}'), None);
}

/// A character outside the encoding gets an **overflow code**, and the same
/// character gets the same one twice.
///
/// A build that allocated a fresh code per occurrence would exhaust the 224 on
/// the first paragraph of Japanese and would draw the same kanji from two
/// codes, which is a page that looks right and a `/Differences` array that is
/// nonsense.
#[test]
fn an_unencodable_character_gets_one_stable_code() {
    use super::paint::{Chosen, Coded, Face, Fonts, Generic, OVERFLOW_FIRST};
    use tinker_pdf_css::property::{FontFamily, FontKerning, FontStyle, FontVariant};
    use tinker_pdf_layout::TextRun;

    let run = |text: &str| TextRun {
        x: 0.0,
        y: 0.0,
        rise: 0.0,
        width: 0.0,
        text: text.to_owned(),
        font_size: 16.0,
        families: vec![FontFamily::Serif],
        weight: 400,
        style: FontStyle::Normal,
        variant: FontVariant::Normal,
        kerning: FontKerning::Auto,
        features: Vec::new(),
        variations: Vec::new(),
        optical_sizing: tinker_pdf_css::property::FontOpticalSizing::Auto,
        language: None,
        paragraph_rtl: Some(false),
        paragraph: 0,
        embeddings: Default::default(),
        bidi_level: None,
        bidi_gap: None,
        bidi_line_rtl: false,
        hyphenated: false,
        color: tinker_pdf_css::property::Color::BLACK,
        decorations: Default::default(),
        painted: true,
        letter_spacing: 0.0,
        word_spacing: 0.0,
        justified: None,
        generated: false,
        anchor: None,
        order: 1,
        math: None,
    };

    let faces = super::typeface::FaceSet::new();
    let mut fonts = Fonts::new(&faces);
    fonts.note(&run("a\u{65e5}b\u{672c}"));
    fonts.note(&run("\u{65e5}\u{65e5}"));
    assert_eq!(fonts.unrepresented(), 0);
    assert_eq!(
        fonts.overflow_fonts(),
        1,
        "one face needed one overflow font"
    );
    // **Two codes for two characters**, over four occurrences across two runs.
    // A build that allocated a code per occurrence encodes every book
    // identically -- `encode` finds the first entry either way -- and exhausts
    // the 224 four times as fast, which no page and no extracted string can
    // show.
    assert_eq!(
        fonts.codes(Face {
            generic: Generic::Serif,
            bold: false,
            italic: false
        }),
        2
    );

    let face = Face {
        generic: Generic::Serif,
        bold: false,
        italic: false,
    };
    let chosen = Chosen::Standard(face);
    // The encodable characters stay in the primary font.
    assert_eq!(
        fonts.encode(chosen, 'a'),
        Some(Coded::Simple {
            resource: face.resource(),
            code: b'a'
        })
    );
    // The others are in the overflow font, in the order they were first met,
    // and stably.
    assert_eq!(
        fonts.encode(chosen, '\u{65e5}'),
        Some(Coded::Simple {
            resource: face.overflow_resource(),
            code: OVERFLOW_FIRST
        })
    );
    assert_eq!(
        fonts.encode(chosen, '\u{672c}'),
        Some(Coded::Simple {
            resource: face.overflow_resource(),
            code: OVERFLOW_FIRST + 1
        })
    );
    assert_eq!(
        fonts.encode(chosen, '\u{65e5}'),
        Some(Coded::Simple {
            resource: face.overflow_resource(),
            code: OVERFLOW_FIRST
        }),
        "the same character was given two codes"
    );
    // A character nothing ever noted has no code at all, which is what stops a
    // page drawing a glyph the font dictionary does not describe.
    assert_eq!(fonts.encode(chosen, '\u{4e00}'), None);
    // And a face that drew nothing has no font.
    let bold = Face {
        generic: Generic::Serif,
        bold: true,
        italic: false,
    };
    assert_eq!(fonts.encode(Chosen::Standard(bold), '\u{65e5}'), None);
}

/// Past 224 distinct unencodable characters for one face, the rest are
/// **counted** rather than silently dropped.
///
/// `/Differences` has 256 codes and this build has no font program to embed
/// until milestone 9. What it must not do is lose the characters without
/// saying so, because text that is missing from a page and missing from
/// `Page::text()` is what text conservation exists to find.
#[test]
fn characters_past_the_overflow_font_are_counted() {
    use super::paint::{Fonts, OVERFLOW_CODES};
    use tinker_pdf_css::property::{Color, FontFamily, FontKerning, FontStyle, FontVariant};
    use tinker_pdf_layout::TextRun;

    // 300 distinct CJK ideographs, of which 224 fit.
    let text: String = (0..300u32)
        .filter_map(|at| char::from_u32(0x4E00 + at))
        .collect();
    let faces = super::typeface::FaceSet::new();
    let mut fonts = Fonts::new(&faces);
    fonts.note(&TextRun {
        x: 0.0,
        y: 0.0,
        rise: 0.0,
        width: 0.0,
        text,
        font_size: 16.0,
        families: vec![FontFamily::Serif],
        weight: 400,
        style: FontStyle::Normal,
        variant: FontVariant::Normal,
        kerning: FontKerning::Auto,
        features: Vec::new(),
        variations: Vec::new(),
        optical_sizing: tinker_pdf_css::property::FontOpticalSizing::Auto,
        language: None,
        paragraph_rtl: Some(false),
        paragraph: 0,
        embeddings: Default::default(),
        bidi_level: None,
        bidi_gap: None,
        bidi_line_rtl: false,
        hyphenated: false,
        color: Color::BLACK,
        decorations: Default::default(),
        painted: true,
        letter_spacing: 0.0,
        word_spacing: 0.0,
        justified: None,
        generated: false,
        anchor: None,
        order: 1,
        math: None,
    });
    assert_eq!(fonts.unrepresented(), 300 - OVERFLOW_CODES);
}

/// An East Asian character is one em wide, and a Latin one is its face's own
/// advance.
///
/// The standard 14 have no CJK glyph at all, so `Standard14::advance` answers
/// with a Latin space's width — which would set a Japanese line at a third of
/// its measure and would put the line breaker's UAX #14 work on the wrong
/// column.
#[test]
fn an_east_asian_character_is_one_em_wide() {
    use super::paint::BookMetrics;
    use tinker_pdf_css::property::{FontFamily, FontKerning, FontStyle};
    use tinker_pdf_layout::metrics::{FontRequest, Metrics};

    let families = vec![FontFamily::Serif];
    let font = FontRequest {
        families: &families,
        weight: 400,
        style: FontStyle::Normal,
        size: 20.0,
        kerning: FontKerning::Auto,
        features: &[],
        variations: &[],
        optical_sizing: tinker_pdf_css::property::FontOpticalSizing::Auto,
        language: None,
    };
    let metrics = BookMetrics::STANDARD;
    assert!((metrics.advance('\u{65e5}', &font) - 20.0).abs() < 1e-9);
    // Times-Roman's own published advance for `a` is 444/1000.
    assert!((metrics.advance('a', &font) - 20.0 * 0.444).abs() < 1e-9);
    // And the vertical metrics scale with the size rather than being constants.
    let vertical = metrics.vertical(&font);
    assert!((vertical.ascent - 20.0 * 0.683).abs() < 1e-9);
    assert!((vertical.descent - 20.0 * 0.217).abs() < 1e-9);
}

// ---- A run cut at its levels -------------------------------------------------

/// **Each glyph finds its piece by a search, not a scan** (review of lane 8C).
///
/// `cut_run` shapes a run once and hands each glyph's advance to the piece
/// its cluster starts in. It found that piece by walking the pieces from the
/// first, so a run cut into a piece per character cost `O(glyphs x pieces)`,
/// and one line can be such a run: a paragraph at a tiny `font-size` is one
/// line, and a word of each direction in turn cuts it in two pieces a word.
/// The review timed `ab بحم ` x 20 000 at 51.8 s to open, against 8.0 s for
/// as many characters of `ab ab ab `.
///
/// The bound is held by count, not by a clock: `paint::step` counts each
/// piece the lookup looks at, under `cfg(test)` only, and a run of 4 096
/// one-character pieces is held to `glyphs x (log2 pieces + 2)` steps — a
/// binary search's — where the scan takes `n (n + 1) / 2`, 8 390 656. And
/// the pieces still partition the run: each has its own character, the
/// level it was cut at and its glyph's advance, and the last ends where the
/// run did.
#[test]
fn a_run_cut_in_a_piece_per_character_finds_each_glyphs_piece_by_search() {
    use super::paint::{cut_run, BookMetrics, STEPS};
    use tinker_pdf_css::property::{Color, FontFamily, FontKerning, FontStyle, FontVariant};
    use tinker_pdf_layout::metrics::{Metrics, ShapingContext};
    use tinker_pdf_layout::TextRun;
    use tinker_pdf_shape::bidi::Level;

    const N: usize = 4096;
    let text = "ab".repeat(N / 2);
    let pieces: Vec<(core::ops::Range<usize>, Level)> = (0..N)
        .map(|at| {
            (
                at..at + 1,
                if at % 2 == 0 { Level::LTR } else { Level::RTL },
            )
        })
        .collect();
    let metrics = BookMetrics::STANDARD;
    let mut run = TextRun {
        x: 7.0,
        y: 0.0,
        rise: 0.0,
        width: 0.0,
        text,
        font_size: 10.0,
        families: vec![FontFamily::Serif],
        weight: 400,
        style: FontStyle::Normal,
        variant: FontVariant::Normal,
        kerning: FontKerning::Auto,
        features: Vec::new(),
        variations: Vec::new(),
        optical_sizing: tinker_pdf_css::property::FontOpticalSizing::Auto,
        language: None,
        paragraph_rtl: Some(false),
        paragraph: 1,
        embeddings: Default::default(),
        bidi_level: None,
        bidi_gap: None,
        bidi_line_rtl: false,
        hyphenated: false,
        color: Color::BLACK,
        decorations: Default::default(),
        painted: true,
        letter_spacing: 0.0,
        word_spacing: 0.0,
        justified: None,
        generated: false,
        anchor: None,
        order: 1,
        math: None,
    };
    let font = super::paint::request(&run);
    let (a, b) = (metrics.advance('a', &font), metrics.advance('b', &font));
    run.width = (a + b) * (N / 2) as f64;

    STEPS.with(|steps| steps.set(0));
    let cut = cut_run(&run, &pieces, &metrics, &ShapingContext::NONE);
    let steps = STEPS.with(core::cell::Cell::get);

    let search = N * (N.ilog2() as usize + 2);
    assert!(
        steps <= search,
        "{steps} pieces looked at for {N} glyphs in {N} pieces; a search looks at {search}"
    );
    assert_eq!(cut.len(), N);
    let mut x = run.x;
    for (at, piece) in cut.iter().enumerate() {
        let (ch, width, level) = if at % 2 == 0 {
            ("a", a, 0)
        } else {
            ("b", b, 1)
        };
        assert_eq!(piece.text, ch, "piece {at}");
        assert_eq!(piece.bidi_level, Some(level), "piece {at}");
        assert!(
            (piece.x - x).abs() < 1e-6,
            "piece {at} is at {}, not {x}",
            piece.x
        );
        assert!(
            (piece.width - width).abs() < 1e-6,
            "piece {at}: {}",
            piece.width
        );
        x += piece.width;
    }
    assert!(
        (x - (run.x + run.width)).abs() < 1e-9,
        "the pieces end at {x}"
    );
}

// ---- The table of contents ---------------------------------------------------

/// An NCX's `navMap`, nested, with the labels and the references it names.
#[cfg(feature = "epub")]
#[test]
fn an_ncx_navmap_becomes_nested_entries() {
    let ncx = concat!(
        r#"<?xml version="1.0" encoding="utf-8"?>"#,
        r#"<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1">"#,
        r#"<head/><docTitle><text>A Book</text></docTitle><navMap>"#,
        r#"<navPoint id="a" playOrder="1"><navLabel><text>One</text></navLabel>"#,
        // The NCX DTD gives a `navPoint` an optional `navInfo` beside its
        // `navLabel`, and both hold a `<text>`. A build that took the last one
        // it saw would title this entry with its description.
        r#"<navInfo><text>A description nobody titles a chapter with</text></navInfo>"#,
        r#"<content src="ch1.xhtml"/>"#,
        "<navPoint id=\"b\" playOrder=\"2\"><navLabel><text>One  and\n  a half</text></navLabel>",
        r#"<content src="ch1.xhtml#half"/></navPoint>"#,
        r#"</navPoint>"#,
        r#"<navPoint id="c" playOrder="3"><navLabel><text>Two</text></navLabel>"#,
        r#"<content src="ch2.xhtml"/></navPoint>"#,
        r#"</navMap></ncx>"#
    );
    let entries = super::nav::from_ncx(ncx.as_bytes(), &XmlLimits::DEFAULT);
    assert_eq!(entries.len(), 2, "two top-level navPoints");
    assert_eq!(entries[0].title, "One");
    assert_eq!(entries[0].href.as_deref(), Some("ch1.xhtml"));
    assert_eq!(entries[0].children.len(), 1, "the nested one is nested");
    // The `docTitle`'s own `<text>` is outside `navMap` and is not an entry —
    // a build that took every `<text>` in the file would open every book with a
    // phantom first chapter.
    assert!(entries.iter().all(|entry| entry.title != "A Book"));
    // And the `navInfo` beside the `navLabel` is not the title either.
    assert_eq!(entries[0].title, "One");
    // Whitespace in a label is collapsed, because an outline entry is a PDF
    // text string and not a flow.
    assert_eq!(entries[0].children[0].title, "One and a half");
    assert_eq!(
        entries[0].children[0].href.as_deref(),
        Some("ch1.xhtml#half")
    );
    assert_eq!(entries[1].title, "Two");
    assert!(entries[1].children.is_empty());
}

/// A `navPoint` deeper than an outline is read is passed over with all that is
/// in it: every entry after it is on the level that it is on in the file, and
/// nothing of it is taken for the entry that it is in.
#[cfg(feature = "epub")]
#[test]
fn what_follows_a_navpoint_that_is_too_deep_keeps_its_level() {
    let most = super::nav::MAX_NAV_DEPTH;
    let point = |says: &str, inside: &str| format!("<navPoint>{says}{inside}</navPoint>");
    let named = |name: &str| {
        format!(r#"<navLabel><text>{name}</text></navLabel><content src="{name}.xhtml"/>"#)
    };
    // On each level an entry with the next one in it, and one after that.
    let read = |innermost: &str| {
        let levels = (1..most).rev();
        let points = levels.fold(innermost.to_owned(), |inside, level| {
            let after = point(&named(&format!("after {level}")), "");
            point(&named(&format!("{level}")), &inside) + &after
        });
        let ncx = format!(
            r#"<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/"><navMap>{points}</navMap></ncx>"#
        );
        super::nav::from_ncx(ncx.as_bytes(), &XmlLimits::DEFAULT)
    };
    let last = |says: &str, inside: &str| point(says, inside) + &point(&named("last"), "");
    let deeper = point(&named("too deep"), &point(&named("deeper"), "")) + &point("", "");

    let entries = read(&last(&named("innermost"), &deeper));
    let mut on_level = &entries[..];
    for level in 1..most {
        let titles: Vec<&str> = on_level.iter().map(|entry| entry.title.as_str()).collect();
        assert_eq!(titles, [level.to_string(), format!("after {level}")]);
        on_level = &on_level[0].children;
    }
    let titles: Vec<&str> = on_level.iter().map(|entry| entry.title.as_str()).collect();
    assert_eq!(titles, ["innermost", "last"]);
    assert!(on_level.iter().all(|entry| entry.children.is_empty()));

    assert_eq!(entries, read(&last(&named("innermost"), "")));
    // One that says nothing of itself has no title and leads nowhere.
    assert_eq!(read(&last("", &deeper)), read(&last("", "")));
}

/// A navigation document's `<nav epub:type="toc">` is the one §5.4.1.2
/// requires, and it is preferred over any other `<nav>` in the file.
///
/// Every pandoc book here writes a `landmarks` nav beside the toc, so a build
/// that took the first `<nav>` in document order would get the right answer on
/// a book whose toc happens to come first and the wrong one otherwise.
#[cfg(feature = "epub")]
#[test]
fn the_toc_nav_wins_over_the_landmarks_nav() {
    let markup = concat!(
        r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">"#,
        r#"<body>"#,
        r#"<nav epub:type="landmarks"><ol><li><a href="cover.xhtml">Cover</a></li></ol></nav>"#,
        r#"<nav epub:type="toc"><ol>"#,
        r#"<li><a href="ch1.xhtml">One</a><ol><li><a href="ch1.xhtml#a">One A</a></li></ol></li>"#,
        r#"<li><span>A heading</span></li>"#,
        r#"</ol></nav></body></html>"#
    );
    let entries = super::nav::from_navigation_document(&dom(markup));
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].title, "One");
    assert_eq!(entries[0].href.as_deref(), Some("ch1.xhtml"));
    assert_eq!(entries[0].children.len(), 1);
    assert_eq!(entries[0].children[0].title, "One A");
    // §5.4.1.2's second content model: a `<span>` is a heading that groups and
    // points nowhere, and 12.3.3 makes `/Dest` optional for exactly that.
    assert_eq!(entries[1].title, "A heading");
    assert_eq!(entries[1].href, None);
    assert!(
        entries.iter().all(|entry| entry.title != "Cover"),
        "the landmarks nav was read as the table of contents"
    );
}

/// A navigation document with **no `epub:type` at all** still yields its list.
///
/// pandoc's EPUB 2 output writes a bare `<div>` with an `<ol>` in it, and one
/// of the six committed books is that. Refusing it would lose a real book's
/// outline over an attribute.
#[cfg(feature = "epub")]
#[test]
fn a_navigation_document_with_no_epub_type_still_has_a_list() {
    let markup = concat!(
        r#"<html xmlns="http://www.w3.org/1999/xhtml"><body><div id="toc">"#,
        r#"<ol><li><a href="ch1.xhtml">One</a></li></ol>"#,
        r#"</div></body></html>"#
    );
    let entries = super::nav::from_navigation_document(&dom(markup));
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].title, "One");
}

// ---- Where a content document's references are read from --------------------

/// A provider over a handful of named files, recording every question it was
/// asked — the shape a loose document's own resolver has, with nothing behind
/// it but this list.
struct Files {
    files: Vec<(&'static str, &'static [u8])>,
    asked: Vec<(String, String)>,
}

impl super::read::Resources for Files {
    fn fetch(
        &mut self,
        referring: &str,
        reference: &str,
        limits: &Limits,
    ) -> Result<(String, Vec<u8>), super::read::Unavailable> {
        self.asked
            .push((referring.to_owned(), reference.to_owned()));
        let path = resolve_reference(referring, reference, limits)
            .map_err(|_| super::read::Unavailable::Missing)?;
        self.files
            .iter()
            .find(|(name, _)| *name == path)
            .map(|(name, bytes)| ((*name).to_owned(), bytes.to_vec()))
            .ok_or(super::read::Unavailable::Missing)
    }
}

/// Reads `markup` as `text/doc.xhtml` against `resources`, with no user-agent
/// sheet, and hands back the `<p>`'s computed `font-size` and the reading.
fn read_through<R: super::read::Resources>(
    resources: &mut R,
    markup: &str,
) -> (f64, super::read::Reading) {
    use tinker_pdf_css::cascade::ComputedStyle;
    use tinker_pdf_css::media::MediaContext;
    use tinker_pdf_css::Budget as CssBudget;

    let l = limits();
    let media = MediaContext::screen(400.0, 600.0);
    let initial = ComputedStyle::initial();
    let context = super::read::Context {
        ua: &[],
        author: &[],
        limits: &l,
        css_limits: &l.css,
        media: &media,
        pre_paginated: false,
        initial: &initial,
    };
    let mut budget = CssBudget::new(&l.css);
    let reading = super::read::read_document(
        resources,
        "text/doc.xhtml",
        markup.as_bytes(),
        &context,
        &mut budget,
    )
    .expect("a cascade");
    let p = reading
        .dom
        .nodes
        .iter()
        .position(|node| node.name == "p")
        .expect("a paragraph");
    (reading.styles.styles[p].font_size, reading)
}

/// **Every reference a content document makes goes through its provider, and
/// each is asked against the document that wrote it** — the `<link>` against
/// the content document, the `@import` against the sheet that imported it, and
/// the `<img>` against the content document again.
///
/// The `@import` is the one no committed book exercises (`epub_css.rs` asserts
/// that none uses it), so before the provider seam nothing in the tree held the
/// resolver that answers it: a build that dropped it would set this paragraph
/// at the linked sheet's size and every other test would still pass.
#[test]
fn every_reference_a_document_makes_is_asked_of_its_provider() {
    const MARKUP: &str = concat!(
        r#"<html xmlns="http://www.w3.org/1999/xhtml"><head>"#,
        r#"<link rel="stylesheet" href="../css/a.css"/></head>"#,
        r#"<body><p>text</p><img src="../img/missing.png"/></body></html>"#
    );
    let mut files = Files {
        files: vec![
            (
                "css/a.css",
                b"@import url(b.css); p { font-size: 20px }".as_slice(),
            ),
            ("css/b.css", b"p { font-size: 30px !important }".as_slice()),
        ],
        asked: Vec::new(),
    };
    let (size, reading) = read_through(&mut files, MARKUP);
    assert_eq!(size, 30.0, "the imported sheet's rule did not apply");
    assert_eq!(
        files.asked,
        [
            ("text/doc.xhtml".to_owned(), "../css/a.css".to_owned()),
            ("css/a.css".to_owned(), "b.css".to_owned()),
            ("text/doc.xhtml".to_owned(), "../img/missing.png".to_owned()),
        ],
        "a reference was asked against the wrong base, or not asked at all"
    );
    assert_eq!(
        reading.pictures.refused.len(),
        1,
        "the missing picture is named rather than guessed at"
    );
}

/// **A picture that many elements show is asked for once and held once**, by its
/// reference; one whose reference spells the same path otherwise is asked for as well
/// and is the same file.
#[test]
fn a_picture_many_elements_show_is_read_once() {
    /// A GIF of one sample.
    const DOT: &[u8] = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff\
        ,\0\0\0\0\x01\0\x01\0\0\x02\x02\x44\x01\0;";
    const MARKUP: &str = concat!(
        r#"<html xmlns="http://www.w3.org/1999/xhtml"><body><p>text"#,
        r#"<img src="../img/dot.gif"/><img src="none.gif"/><img src="../img/dot.gif"/>"#,
        r#"<img src="../text/../img/dot.gif"/><img src="none.gif"/></p></body></html>"#
    );
    let mut files = Files {
        files: vec![("img/dot.gif", DOT)],
        asked: Vec::new(),
    };
    let (_, reading) = read_through(&mut files, MARKUP);
    let asked: Vec<&str> = files.asked.iter().map(|(_, name)| name.as_str()).collect();
    assert_eq!(
        asked,
        ["../img/dot.gif", "none.gif", "../text/../img/dot.gif"]
    );
    let drawn = &reading.pictures.drawn;
    assert_eq!(drawn.len(), 3);
    for picture in drawn {
        assert_eq!(&*picture.path, "img/dot.gif");
        assert!(std::sync::Arc::ptr_eq(&picture.data, &drawn[0].data));
    }
    assert_eq!(reading.pictures.refused.len(), 2);
}

/// **A picture that a document in parts shows is asked for once**, by any of them: when it is
/// in the document, what is held of it is its size. One that is forgotten is asked for again.
#[test]
fn a_picture_that_is_in_the_document_is_held_by_its_size() {
    use super::read::{pictures, PictureData, PictureFiles, Pictures};
    use std::sync::Arc;

    /// A GIF of one sample.
    const DOT: &[u8] = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff\
        ,\0\0\0\0\x01\0\x01\0\0\x02\x02\x44\x01\0;";
    const MARKUP: &str = concat!(
        r#"<html xmlns="http://www.w3.org/1999/xhtml"><body><p>text"#,
        r#"<img src="../img/dot.gif"/><img src="none.gif"/>"#,
        r#"<img src="../text/../img/dot.gif"/></p></body></html>"#
    );
    let mut files = Files {
        files: vec![("img/dot.gif", DOT)],
        asked: Vec::new(),
    };
    let (_, reading) = read_through(&mut files, MARKUP);
    let mut held: PictureFiles<Arc<str>> = PictureFiles::default();
    // What a part shows of them, and what it asks for.
    let mut part = |held: &mut PictureFiles<Arc<str>>| -> (Pictures, Vec<String>) {
        files.asked.clear();
        let (dom, styles, l) = (&reading.dom, &reading.styles, limits());
        let shown = pictures(&mut files, "text/doc.xhtml", dom, styles, &l, held);
        let asked = files.asked.iter().map(|(_, name)| name.clone());
        (shown, asked.collect())
    };
    let is_there = |shown: &Pictures| {
        let there = shown.drawn.iter().map(|picture| match &*picture.data {
            PictureData::Jpeg(bytes) => !bytes.is_empty(),
            _ => true,
        });
        there.collect::<Vec<_>>()
    };
    let all = ["../img/dot.gif", "none.gif", "../text/../img/dot.gif"].map(str::to_owned);
    let (first, asked) = part(&mut held);
    assert_eq!((is_there(&first), &asked[..]), (vec![true; 2], &all[..]));
    let (again, asked) = part(&mut held);
    assert_eq!((is_there(&again), asked), (vec![true; 2], vec![]));

    held.let_go(&first.drawn[0]);
    let (shown, asked) = part(&mut held);
    assert_eq!((is_there(&shown), asked), (vec![false; 2], vec![]));
    assert_eq!(shown.refused, first.refused);
    for (shown, first) in shown.drawn.iter().zip(&first.drawn) {
        assert_eq!((&shown.path, shown.element), (&first.path, first.element));
        assert_eq!(shown.intrinsic, first.intrinsic);
        assert_eq!(shown.orientation, first.orientation);
    }

    // By one reference, which the other is then found by.
    held.forget(&all[0]);
    held.forget(&all[1]);
    held.forget("never.gif");
    let (shown, asked) = part(&mut held);
    assert_eq!((is_there(&shown), &asked[..]), (vec![true; 2], &all[..2]));
}

/// **A document with nothing beside it** reads every reference as missing:
/// the stylesheet is not applied, and the picture is refused by name.
#[test]
fn a_document_with_no_resources_reads_every_reference_as_missing() {
    const MARKUP: &str = concat!(
        r#"<html xmlns="http://www.w3.org/1999/xhtml"><head>"#,
        r#"<link rel="stylesheet" href="a.css"/></head>"#,
        r#"<body><p>text</p><img src="cover.png"/></body></html>"#
    );
    let (size, reading) = read_through(&mut super::read::NoResources, MARKUP);
    assert_eq!(
        size,
        tinker_pdf_css::cascade::ComputedStyle::initial().font_size
    );
    let img = reading
        .dom
        .nodes
        .iter()
        .position(|node| node.name == "img")
        .expect("an img");
    assert_eq!(
        reading.pictures.refused,
        [(img, crate::cbz::ImageDefect::Unresolved)]
    );
}

/// **HTML §15.3.8's list attributes, as the presentational hints they are**,
/// with §2.3.4.1's integer rules: leading white space and a sign are read,
/// anything after the digits is not, and a value with no digit has no effect.
/// `reversed` becomes the `reversed()` counter this build refuses by value, so
/// it is counted against `counter-reset` rather than numbered upwards.
#[test]
fn list_attributes_are_presentational_hints() {
    use tinker_pdf_css::Element;
    let tree = dom(
        "<body><ol start=\" 3x\"><li value=\"-2\">a</li><li value=\"x\">b</li></ol>\
         <ol reversed=\"reversed\" start=\"9\"><li>c</li></ol><ol start=\"\"><li>d</li></ol>\
         <ol start=\"99999999999\"><li>e</li></ol></body>",
    );
    let hints: Vec<Option<String>> = tree
        .nodes
        .iter()
        .filter(|node| node.name == "ol" || node.name == "li")
        .map(|node| node.presentational_hints())
        .collect();
    let some = |text: &str| Some(text.to_owned());
    assert_eq!(
        hints,
        [
            some("counter-reset: list-item 2"),
            some("counter-set: list-item -2"),
            None,
            some("counter-reset: reversed(list-item)"),
            None,
            None,
            None,
            some("counter-reset: list-item 2147483646"),
            None,
        ]
    );
}

/// **HTML §15.3.4's page margins, which a `<body>` states in its attributes**: a side
/// by the first of its two that is there, and by the user agent's sheet where neither
/// is or the one that is there is no length.
#[test]
fn a_bodys_margins_are_presentational_hints() {
    use tinker_pdf_css::Element;
    for (attributes, expected) in [
        ("", None),
        (
            "marginwidth=\"0\" marginheight=\" 12px\"",
            Some("margin-top: 12px; margin-right: 0px; margin-bottom: 12px; margin-left: 0px"),
        ),
        (
            "leftmargin=\"3\" topmargin=\"4\" rightmargin=\"-1\"",
            Some("margin-top: 4px; margin-left: 3px"),
        ),
        ("marginwidth=\"none\" leftmargin=\"5\"", None),
        (
            "bottommargin=\"6\" dir=\"rtl\"",
            Some("margin-bottom: 6px; direction: rtl; unicode-bidi: isolate"),
        ),
    ] {
        let tree = dom(&format!("<body {attributes}><p>text</p></body>"));
        let body = tree.nodes.iter().find(|node| node.name == "body");
        let hints = body.expect("a body").presentational_hints();
        assert_eq!(hints.as_deref(), expected, "<body {attributes}>");
    }
}

/// **HTML §15.3.5's `dir`, as presentational hints**: `ltr` and `rtl` set
/// `direction` and isolate, `auto` and a bare `<bdi>` isolate with the
/// direction their content's first strong character gives them (`c` and `e`
/// are `L`), and `<bdo>` is the override this build refuses by value. The
/// keyword is ASCII
/// case-insensitive, a value that is none of the three is no `dir`, an
/// element outside XHTML's namespace has none of HTML's hints, and a list's
/// hint and its `dir` are one declaration block.
#[test]
fn dir_is_a_presentational_hint() {
    use tinker_pdf_css::Element;
    let tree = dom(
        "<body><p dir=\"RTL\">a</p><p dir=\"ltr\">b</p><p dir=\"auto\">c</p>\
         <p dir=\"sideways\">d</p><bdi>e</bdi><bdi dir=\"rtl\">f</bdi><bdo dir=\"rtl\">g</bdo>\
         <bdo>h</bdo><ol dir=\"rtl\" start=\"3\"><li>i</li></ol>\
         <x:p xmlns:x=\"urn:x\" dir=\"rtl\">j</x:p></body>",
    );
    let hints: Vec<Option<String>> = tree
        .nodes
        .iter()
        .filter(|node| node.name != "body" && node.name != "li")
        .map(|node| node.presentational_hints())
        .collect();
    let some = |text: &str| Some(text.to_owned());
    assert_eq!(
        hints,
        [
            some("direction: rtl; unicode-bidi: isolate"),
            some("direction: ltr; unicode-bidi: isolate"),
            some("direction: ltr; unicode-bidi: isolate"),
            None,
            some("direction: ltr; unicode-bidi: isolate"),
            some("direction: rtl; unicode-bidi: isolate"),
            some("direction: rtl; unicode-bidi: isolate-override"),
            some("unicode-bidi: isolate-override"),
            some("counter-reset: list-item 2; direction: rtl; unicode-bidi: isolate"),
            None,
        ]
    );
}

/// **`dir="auto"` is HTML's auto directionality**: the first character of
/// type `L`, `R` or `AL` in the element's text, in tree order, skipping every
/// `bdi`, `script`, `style` and `textarea` inside it and every element with a
/// `dir` of its own, with what they hold — `ltr` where there is none — and
/// only `<pre dir="auto">` and `<textarea dir="auto">` are `plaintext`
/// (HTML §3.2.6.4 and §15.3.5; review of lane 8C).
///
/// The digits in the first paragraph are `EN`, which is not strong, so its
/// `ب` decides. The second paragraph's `a` is in a `span` with its own `dir`,
/// its `b` in a `bdi` and its `c` in a `script`, all skipped, so `ب` decides
/// there too, while the `bdi` resolves itself from its own `b`. Digits alone
/// are `ltr`. The `pre` says `AUTO`, the keyword being ASCII
/// case-insensitive, and is the one `plaintext`. An `em` is walked into.
#[test]
fn dir_auto_is_resolved_on_the_tree_htmls_parser_builds() {
    use tinker_pdf_css::Element;
    // Not XML — a `<p>` left open and an attribute unquoted — so the tree is
    // the one HTML's parser builds, and it is in the auto state as an XHTML
    // chapter's is: the first strong character decides, digits passed over.
    let tree = super::xhtml::read_markup_or_html(
        "<!DOCTYPE html><body><p dir=auto>1 \u{628} a<p dir=\"auto\">2 a \u{628}<p>b".as_bytes(),
        &XmlLimits::DEFAULT,
    );
    assert!(
        tree.defects.contains(&super::xhtml::MarkupDefect::NotXml),
        "{:?}",
        tree.defects
    );
    let paragraphs: Vec<(Option<bool>, Option<String>)> = tree
        .nodes
        .iter()
        .filter(|node| node.name == "p")
        .map(|node| (node.auto_rtl, node.presentational_hints()))
        .collect();
    assert_eq!(
        paragraphs,
        [
            (
                Some(true),
                Some("direction: rtl; unicode-bidi: isolate".to_owned())
            ),
            (
                Some(false),
                Some("direction: ltr; unicode-bidi: isolate".to_owned())
            ),
            (None, None),
        ]
    );
}

#[test]
fn dir_auto_is_the_direction_of_the_first_strong_character() {
    use tinker_pdf_css::Element;
    let tree = dom("<body><p dir=\"auto\">1 \u{628} a</p>\
         <p dir=\"auto\"><span dir=\"ltr\">a</span><bdi>b</bdi><script>c</script>\u{628}</p>\
         <p dir=\"auto\">1 2</p><pre dir=\"AUTO\">\u{628}\na</pre>\
         <p dir=\"auto\"><em>\u{628}</em></p></body>");
    let read: Vec<(&str, Option<bool>, Option<String>)> = tree
        .nodes
        .iter()
        .filter(|node| node.name != "body")
        .map(|node| {
            (
                node.name.as_str(),
                node.auto_rtl,
                node.presentational_hints(),
            )
        })
        .collect();
    let some = |text: &str| Some(text.to_owned());
    assert_eq!(
        read,
        [
            (
                "p",
                Some(true),
                some("direction: rtl; unicode-bidi: isolate")
            ),
            (
                "p",
                Some(true),
                some("direction: rtl; unicode-bidi: isolate")
            ),
            ("span", None, some("direction: ltr; unicode-bidi: isolate")),
            (
                "bdi",
                Some(false),
                some("direction: ltr; unicode-bidi: isolate")
            ),
            ("script", None, None),
            (
                "p",
                Some(false),
                some("direction: ltr; unicode-bidi: isolate")
            ),
            (
                "pre",
                Some(true),
                some("direction: rtl; unicode-bidi: plaintext")
            ),
            (
                "p",
                Some(true),
                some("direction: rtl; unicode-bidi: isolate")
            ),
            ("em", None, None),
        ]
    );
}

/// **A gradient's angle is turned by the deterministic sine** (ruling 4;
/// review of lane 8C).
///
/// An axial shading's coordinates are bytes in the file, and a platform
/// `sin` rounds its last bit its own way: at 9.2° the C library's sine and
/// `tinker-pdf-math`'s differ in the last place on the machine this was
/// written on. The line's ends are worked out here from
/// `tinker_pdf_svg::transform::rotation`, the turn `transform: rotate()`
/// takes, by `paint::gradient_paint`'s own arithmetic — the line through the
/// centre, `|w sin A| + |h cos A|` long, the end colours held 0.001 pt past
/// the end stops — and must be those bits. A corner's direction is the box's
/// sides over its diagonal, with no `atan2`: `to top right` in a 150 by 75
/// box.
#[test]
fn a_gradients_angle_is_turned_by_the_deterministic_sine() {
    use super::paint::{gradient_paint, GradientPaint};
    use tinker_pdf_cos::build::Shading;
    use tinker_pdf_css::property::{
        Color, ColorStop, Gradient, GradientShape, LengthPercentage, LinearDirection,
    };
    let (w, h) = (150.0_f64, 75.0_f64);
    let stop = |r: u8, b: u8| ColorStop::<LengthPercentage> {
        color: Color { r, g: 0, b, a: 255 },
        position: None,
    };
    let coords = |direction: LinearDirection| {
        let gradient = Gradient {
            shape: GradientShape::Linear(direction),
            stops: vec![stop(255, 0), stop(0, 255)],
        };
        match gradient_paint(&gradient, (w, h)) {
            Some(GradientPaint::Shaded { shading, .. }) => match *shading {
                Shading::Axial { coords, .. } => coords,
                other => panic!("not an axial shading: {other:?}"),
            },
            other => panic!("not a shading: {other:?}"),
        }
    };
    let expected = |sin: f64, cos: f64| {
        let length = (w * sin).abs() + (h * cos).abs();
        let start = (w / 2.0 - sin * length / 2.0, h / 2.0 - cos * length / 2.0);
        let point = |along: f64| (start.0 + sin * along, start.1 + cos * along);
        let (a, b) = (point(-1e-3), point(length + 1e-3));
        [a.0, a.1, b.0, b.1]
    };
    let [cos, sin, ..] = tinker_pdf_svg::transform::rotation(9.2);
    let bits = |c: [f64; 4]| c.map(f64::to_bits);
    assert_eq!(
        bits(coords(LinearDirection::Angle(9.2))),
        bits(expected(sin, cos)),
        "9.2deg"
    );
    let diagonal = (w * w + h * h).sqrt();
    assert_eq!(
        bits(coords(LinearDirection::Corner {
            right: true,
            bottom: false,
        })),
        bits(expected(h / diagonal, w / diagonal)),
        "to top right"
    );
}

/// `paint::draw_page` keeps the public signature it had before the book path's
/// tagging moved to a crate-internal form (the review of the tagged-writing
/// lane found the public function gone): given the element tree, it still
/// tags the page into it, each element under its standard type, and the run
/// reads back through the structure tree.
#[test]
fn the_public_draw_page_still_tags_a_page_from_its_element_tree() {
    use super::paint::{draw_page, Effects, Fonts, Frame};
    use tinker_pdf_css::property::{FontFamily, FontKerning, FontStyle, FontVariant};
    use tinker_pdf_layout::{Page as LayoutPage, TextRun};

    let dom = super::xhtml::read(
        br#"<html xmlns="http://www.w3.org/1999/xhtml"><body><p>Words</p></body></html>"#,
        &XmlLimits::DEFAULT,
    )
    .expect("well-formed");
    let paragraph = dom
        .nodes
        .iter()
        .position(|node| node.name == "p")
        .and_then(|at| u32::try_from(at).ok());
    let run = TextRun {
        x: 0.0,
        y: 0.0,
        rise: 0.0,
        width: 40.0,
        text: "Words".to_owned(),
        font_size: 16.0,
        families: vec![FontFamily::Serif],
        weight: 400,
        style: FontStyle::Normal,
        variant: FontVariant::Normal,
        kerning: FontKerning::Auto,
        features: Vec::new(),
        variations: Vec::new(),
        optical_sizing: tinker_pdf_css::property::FontOpticalSizing::Auto,
        language: None,
        paragraph_rtl: Some(false),
        paragraph: 0,
        embeddings: Default::default(),
        bidi_level: None,
        bidi_gap: None,
        bidi_line_rtl: false,
        hyphenated: false,
        color: tinker_pdf_css::property::Color::BLACK,
        decorations: Default::default(),
        painted: true,
        letter_spacing: 0.0,
        word_spacing: 0.0,
        justified: None,
        generated: false,
        anchor: paragraph,
        order: 1,
        math: None,
    };
    let faces = super::typeface::FaceSet::new();
    let mut fonts = Fonts::new(&faces);
    fonts.note(&run);
    let mut builder = tinker_pdf_cos::build::DocumentBuilder::new();
    fonts.register(&mut builder);
    let frame = Frame {
        page: (300.0, 200.0),
        margin: 10.0,
    };
    let laid = LayoutPage {
        boxes: Vec::new(),
        replaced: Vec::new(),
        runs: vec![run],
        clips: Vec::new(),
        cuts: Vec::new(),
        atomics: Vec::new(),
        frames: None,
        repeated: Vec::new(),
    };
    // No element of this one asks for an effect, so the page is drawn under
    // none — the default the book path gives a chapter with no styles.
    let effects = Effects::default();
    let mut page = builder.begin_page(300.0, 200.0);
    let refused = draw_page(
        &mut builder,
        &mut page,
        &laid,
        &frame,
        &fonts,
        &[],
        Some(&dom),
        0,
        &effects.on(&laid, &frame, 0),
    );
    assert_eq!(refused, 0);
    builder.push_page(page);

    let bytes = builder.finish();
    crate::subset::tests_support::written_support::authored(
        "the public draw page still tags a page from its element tree",
        &bytes,
    );
    let doc = crate::Document::open(bytes).expect("opens");
    let tree = doc.structure().expect("the page is tagged");
    let kinds: Vec<String> = tree
        .elements()
        .iter()
        .map(|element| element.standard_type.clone())
        .collect();
    assert_eq!(kinds, ["Document", "P"]);
    let text = tree.text_for_page(0, &doc.page(0).expect("a page").text());
    assert_eq!(text.plain_text().trim(), "Words");
    assert_eq!(text.unmarked, 0);
}

// ---- The read-back's work ----------------------------------------------------

/// **A run is drawn from its plan by its place in the page.** The read-back
/// plans each run of a line it reads (`paint::Fonts::set_readings`), and the
/// page writes each run as planned, found by where the run stands in the
/// page's list of runs: runs held somewhere else by the time they are drawn
/// are written from their plans, none planned anew, and a copy drawn with no
/// place, as a text shadow is, is planned anew.
#[test]
fn a_run_is_drawn_from_its_plan_by_its_place_in_the_page() {
    use super::paint::{artifact_or_run, Effects, Fonts, Frame, UNPLANNED};
    use tinker_pdf_css::property::{Color, FontFamily, FontKerning, FontStyle, FontVariant};
    use tinker_pdf_layout::{Page as LayoutPage, TextRun};

    let run = |x: f64, width: f64, text: &str, order: usize| TextRun {
        x,
        y: 20.0,
        rise: 0.0,
        width,
        text: text.to_owned(),
        font_size: 16.0,
        families: vec![FontFamily::Serif],
        weight: 400,
        style: FontStyle::Normal,
        variant: FontVariant::Normal,
        kerning: FontKerning::Auto,
        features: Vec::new(),
        variations: Vec::new(),
        optical_sizing: tinker_pdf_css::property::FontOpticalSizing::Auto,
        language: None,
        paragraph_rtl: Some(true),
        paragraph: 1,
        embeddings: Default::default(),
        bidi_level: Some(1),
        bidi_gap: None,
        bidi_line_rtl: true,
        hyphenated: false,
        color: Color::BLACK,
        decorations: Default::default(),
        painted: true,
        letter_spacing: 0.0,
        word_spacing: 0.0,
        justified: None,
        generated: false,
        anchor: None,
        order,
        math: None,
    };
    // A styled `?!` and a Hebrew word at a right-to-left level: a line the
    // read-back reads, since the `?!` may be drawn with its neutrals turned.
    let laid = LayoutPage {
        boxes: Vec::new(),
        replaced: Vec::new(),
        runs: vec![run(10.0, 9.0, "?!", 2), run(19.0, 40.0, "שלום", 1)],
        clips: Vec::new(),
        cuts: Vec::new(),
        atomics: Vec::new(),
        frames: None,
        repeated: Vec::new(),
    };
    let faces = super::typeface::FaceSet::new();
    let mut fonts = Fonts::new(&faces);
    for each in &laid.runs {
        fonts.note(each);
    }
    let mut builder = tinker_pdf_cos::build::DocumentBuilder::new();
    fonts.register(&mut builder);
    let frame = Frame {
        page: (300.0, 200.0),
        margin: 10.0,
    };
    let effects = Effects::default();
    let on = effects.on(&laid, &frame, 0);
    fonts.set_contexts(&laid.runs, &on);
    fonts.set_readings(&laid.runs, &frame, &on);

    // The same runs, held somewhere else by the time they are drawn.
    let moved: Vec<TextRun> = laid.runs.clone();
    let mut page = builder.begin_page(300.0, 200.0);
    UNPLANNED.with(|unplanned| unplanned.set(0));
    for (place, each) in moved.iter().enumerate() {
        let refused = artifact_or_run(
            &mut builder,
            &mut page,
            each,
            Some(place),
            &frame,
            &fonts,
            &on,
        );
        assert_eq!(refused, 0);
    }
    assert_eq!(
        UNPLANNED.with(core::cell::Cell::get),
        0,
        "every run is written from the plan its place keeps"
    );

    // A copy drawn with no place, as a text shadow is, is planned anew.
    artifact_or_run(
        &mut builder,
        &mut page,
        &moved[0],
        None,
        &frame,
        &fonts,
        &on,
    );
    assert_eq!(UNPLANNED.with(core::cell::Cell::get), 1);
    builder.push_page(page);
}

/// A book of one chapter whose `<style>` is `style` and whose `<body>` is
/// `body`, in `language`: what the integration tests' `styled_book` writes,
/// with every entry stored, for the counts below, which only a unit test
/// reads.
fn stored_book(language: &str, style: &str, body: &str) -> Vec<u8> {
    let container = concat!(
        r#"<?xml version="1.0" encoding="UTF-8"?>"#,
        r#"<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">"#,
        r#"<rootfiles><rootfile full-path="EPUB/content.opf" media-type="application/oebps-package+xml"/>"#,
        r#"</rootfiles></container>"#
    );
    let package = format!(
        concat!(
            r#"<?xml version="1.0" encoding="utf-8"?>"#,
            r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="pub-id">"#,
            r#"<metadata xmlns:dc="http://purl.org/dc/elements/1.1/">"#,
            r#"<dc:identifier id="pub-id">urn:uuid:1f0c2c1e-0000-4000-8000-00000000000c</dc:identifier>"#,
            r#"<dc:title>A Styled Book</dc:title><dc:language>{language}</dc:language>"#,
            r#"</metadata><manifest>"#,
            r#"<item id="c1" href="ch1.xhtml" media-type="application/xhtml+xml"/>"#,
            r#"</manifest><spine><itemref idref="c1"/></spine></package>"#
        ),
        language = language
    );
    let chapter = format!(
        concat!(
            r#"<?xml version="1.0" encoding="utf-8"?>"#,
            r#"<html xmlns="http://www.w3.org/1999/xhtml" xml:lang="{language}"><head>"#,
            r#"<title>A Chapter</title><style>{style}</style>"#,
            r#"</head><body>{body}</body></html>"#
        ),
        language = language,
        style = style,
        body = body
    );
    let entries: [(&str, &[u8]); 4] = [
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", container.as_bytes()),
        ("EPUB/content.opf", package.as_bytes()),
        ("EPUB/ch1.xhtml", chapter.as_bytes()),
    ];
    let mut out: Vec<u8> = Vec::new();
    let mut directory: Vec<u8> = Vec::new();
    for (name, data) in entries {
        let at = u32::try_from(out.len()).expect("a small book");
        let size = u32::try_from(data.len()).expect("a small book");
        let crc = tinker_pdf_filters::crc32(data);
        let length = u16::try_from(name.len()).expect("a short name");
        // A local header and a directory record, each stored (method 0),
        // version 2.0, the name UTF-8 (bit 11), no time, no extra field.
        out.extend_from_slice(b"PK\x03\x04");
        for field in [20u16, 1 << 11, 0, 0, 0] {
            out.extend_from_slice(&field.to_le_bytes());
        }
        for field in [crc, size, size] {
            out.extend_from_slice(&field.to_le_bytes());
        }
        out.extend_from_slice(&length.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        directory.extend_from_slice(b"PK\x01\x02");
        for field in [20u16, 20, 1 << 11, 0, 0, 0] {
            directory.extend_from_slice(&field.to_le_bytes());
        }
        for field in [crc, size, size] {
            directory.extend_from_slice(&field.to_le_bytes());
        }
        directory.extend_from_slice(&length.to_le_bytes());
        for field in [0u16, 0, 0, 0] {
            directory.extend_from_slice(&field.to_le_bytes());
        }
        directory.extend_from_slice(&0u32.to_le_bytes());
        directory.extend_from_slice(&at.to_le_bytes());
        directory.extend_from_slice(name.as_bytes());
    }
    let start = u32::try_from(out.len()).expect("a small book");
    let size = u32::try_from(directory.len()).expect("a small book");
    out.extend_from_slice(&directory);
    out.extend_from_slice(b"PK\x05\x06");
    for field in [0u16, 0, 4, 4] {
        out.extend_from_slice(&field.to_le_bytes());
    }
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// **A page's atomic inlines are each set on their line from layout's
/// record, however many there are.** Layout lists every atomic inline a
/// page's lines set (`tinker_pdf_layout::Page::atomics`), and the painter
/// sets a stand-in for each from it in one walk of the page's runs
/// (`paint::set_objects`): a page a book crafts with thousands sets every
/// one, and its text is all there.
#[cfg(feature = "epub")]
#[test]
fn a_page_of_many_atomic_inlines_sets_each_from_its_record() {
    use super::paint::OBJECTS_SET;
    // Small enough that every block is on one page.
    let style = "body, p { margin: 0; padding: 0 } p { font-size: 0.25px; line-height: 0.25px }";
    let open = |blocks: usize| {
        let body: String = (0..blocks)
            .map(|_| "א <span style=\"display: inline-block\">ב</span> ")
            .collect();
        let book = stored_book("he", style, &format!("<p dir=\"rtl\">{body}</p>"));
        OBJECTS_SET.with(|set| set.set(0));
        let doc = crate::Document::open(book).expect("opens");
        let text: String = (0..doc.page_count())
            .map(|at| doc.page(at).expect("a page").text().plain_text())
            .collect();
        let set = OBJECTS_SET.with(core::cell::Cell::get);
        // Held once its count is read, so the count is the open's alone.
        let doc = crate::subset::tests_support::written_support::synthesised(
            "a page of many atomic inlines",
            doc,
        );
        (set, text.matches('ב').count(), doc.page_count())
    };
    for blocks in [3000, 20] {
        let (set, found, pages) = open(blocks);
        assert_eq!(
            set, blocks,
            "{blocks} blocks over {pages} pages: {set} stand-ins set"
        );
        assert_eq!(found, blocks, "every block's letter is on the page");
    }
}

/// How many lines `book` reads back to open (`paint::READINGS`).
fn readings_to_open(book: Vec<u8>) -> usize {
    use super::paint::READINGS;
    READINGS.with(|readings| readings.set(0));
    let doc = crate::Document::open(book).expect("opens");
    assert!(doc.page_count() > 0);
    let readings = READINGS.with(core::cell::Cell::get);
    // Held once its count is read, so the count is the open's alone.
    crate::subset::tests_support::written_support::synthesised("a book read back to open", doc);
    readings
}

/// **A line whose rules' drawing a reader reads the letters of in order is
/// searched on for a drawing that reads its words** (ruling 14: a reading is
/// held to the line's words).
///
/// The read-back compares what a reader reads off a line with the line's
/// letters and its words (`paint::Words`). Under word spacing a reader runs
/// a number into the word before it on the rules' drawing, and the first
/// drawing tried reads the words: the line is read back twice. A reader
/// parts letter-spaced text at its spacing, and reads `٦٠.` as `٦٠ .`,
/// whatever the writer draws, so no drawing reads that line's words: it
/// spends the read-back's whole budget, `paint::READINGS_PER_LINE`, and
/// keeps the rules' drawing, a time ruling 14 takes for the words the search
/// reads where a drawing does. Held by count, as `paint::step` holds
/// `cut_run`, not by a clock. A line whose rules' drawing a reader reads the
/// letters of out of order, a styled `?!` glued to an Arabic word, is
/// searched too, in either build (a guard).
#[cfg(feature = "epub")]
#[test]
fn a_line_whose_rules_drawing_reads_its_letters_in_order_is_searched_for_its_words() {
    let he = [
        "בראשית",
        "ברא",
        "אלהים",
        "את",
        "השמים",
        "ואת",
        "הארץ",
        "אור",
    ];
    let spaced: String = (0..8)
        .map(|i| format!("<b>{}</b> <i>!</i> {} ", he[i % 8], he[(i + 1) % 8]))
        .collect();
    let cut = readings_to_open(stored_book(
        "he",
        "p { letter-spacing: 0.6em; white-space: nowrap }",
        &format!("<p>{spaced}\u{666}\u{660}.</p>"),
    ));
    // Where the build's face draws the Hebrew, a word is shaped and written
    // one way whatever the drawing, and a run's drawings differ only where
    // they write its standard-14 stretches otherwise
    // (`paint::Fonts::coded_stretches`): here its word spaces and `!`s, which
    // each drawing writes alike, so the line is read back twice and states
    // its text. With `bundled-fonts` as well the stand-in draws the Hebrew, a
    // standard-14 stretch each drawing writes otherwise, and the search
    // spends the budget as without the fallback faces; the digits are a
    // fallback face's, an embedded stretch, so the line, which states its
    // text, is read once more for whether each run states its own.
    let budget = if cfg!(all(feature = "fallback-scripts", feature = "bundled-fonts")) {
        129
    } else if cfg!(feature = "fallback-scripts") {
        2
    } else {
        128
    };
    assert_eq!(
        cut, budget,
        "the letter-spaced line was read back {cut} times, not the whole budget"
    );
    let joined = readings_to_open(stored_book(
        "ar",
        "p { word-spacing: 1em; white-space: nowrap }",
        "<p dir=\"rtl\">كتاب 25\u{66A} <b>مدرسة</b> \u{661}\u{662}\u{663} الطالب 2010\u{60C} جميل.</p>",
    ));
    // Shaped in the face the build carries, no drawing of the line reads its
    // words: the search reads each drawing that writes a run's standard-14
    // stretches otherwise, and the line states its text.
    let together = if cfg!(feature = "fallback-scripts") {
        22
    } else {
        2
    };
    assert_eq!(
        joined, together,
        "a line whose rules' drawing runs two words together was read back {joined} times"
    );
    let turned = readings_to_open(stored_book(
        "ar",
        "p { word-spacing: 0.6em }",
        "<p dir=\"rtl\">كتاب <b>?!</b> مدرسة.</p>",
    ));
    // Shaped in the face the build carries, the line's rules' drawing reads
    // its words on more lines than one, which is searched on as a reading of
    // its letters (`paint::read_as_line`): through the styled run's drawings
    // and those that write the words' runs' standard-14 stretches otherwise,
    // before the line states its text.
    assert!(
        if cfg!(feature = "fallback-scripts") {
            turned == 8
        } else {
            turned > 1
        },
        "a line whose rules' drawing reads its letters out of order was read back {turned} times"
    );
}

/// How many lines `book` reads back to open, and how many lines of units
/// those readings searched for their reading in logical order
/// (`paint::READINGS`, `text_order::SEARCHES`).
fn searches_to_open(book: Vec<u8>) -> (usize, usize) {
    use crate::text_order::SEARCHES;
    SEARCHES.with(|searches| searches.set(0));
    let readings = readings_to_open(book);
    (readings, SEARCHES.with(core::cell::Cell::get))
}

/// **A line of units the read-back has put in logical order is not searched
/// for its reading again** (round 6, lane F:search).
///
/// A reading puts each line a reader reads off the page in logical order, and
/// the order is a search, the bidi readings of the line's units
/// (`text_order`'s `drawn_reading`), made for every line a reader parts off
/// it: a letter-spaced line is parted at every text object, into lines of a
/// word or two. A letter-spaced line, which no drawing reads with its
/// words, is read in every drawing the budget allows, under a transform as
/// without one, and states its text: the same lines of units, met again and
/// again. A line's reading is a function of its units alone, so the page's
/// read-back keeps each it found (`text_order::Readings`) and searches none
/// again: not a pair of words a line repeats, a line another line of the
/// page repeats, nor the line of units every drawing a search tries reads
/// alike. Each is held to how often it is read back (a guard: what is read
/// does not change; the line of styled neutrals under a transform, each of
/// its distinct drawings and their pairs read once, within the budget, which
/// is 93 readings in a default build and 94 with `bundled-fonts`, and
/// without one read right at once in the direction its paragraph declares)
/// and to the lines of units it may search. Held by count, as
/// [`a_line_whose_rules_drawing_reads_its_letters_in_order_is_searched_for_its_words`]
/// holds the readings, not by a clock.
#[cfg(feature = "epub")]
#[test]
fn a_line_of_units_the_read_back_has_read_is_not_searched_again() {
    let he = [
        "בראשית",
        "ברא",
        "אלהים",
        "את",
        "השמים",
        "ואת",
        "הארץ",
        "אור",
    ];
    let spaced = "p { letter-spacing: 0.6em; white-space: nowrap }";
    let scaled = "p { letter-spacing: 0.6em; white-space: nowrap; transform: scaleX(2) }";
    let words: String = (0..8)
        .map(|i| format!("<b>{}</b> <i>!</i> {} ", he[i % 8], he[(i + 1) % 8]))
        .collect();
    let line = format!("<p>{words}\u{666}\u{660}.</p>");
    let (read, searched) = searches_to_open(stored_book("he", spaced, &line));
    // Where the build's face draws the Hebrew, a word is shaped and written
    // one way whatever the drawing, and a run's drawings differ only where
    // they write its standard-14 stretches otherwise
    // (`paint::Fonts::coded_stretches`). With `bundled-fonts` as well the
    // stand-in draws the Hebrew and a fallback face the digits, and a line
    // that states its text with a run in an embedded face is read once more
    // ([`a_line_whose_rules_drawing_reads_its_letters_in_order_is_searched_for_its_words`]).
    let combined = cfg!(all(feature = "fallback-scripts", feature = "bundled-fonts"));
    let fallback = cfg!(feature = "fallback-scripts") && !combined;
    assert_eq!(
        read,
        if combined {
            129
        } else if fallback {
            2
        } else {
            128
        },
        "the letter-spaced line was read back {read} times, not the whole budget"
    );
    let pair: String = (0..8)
        .map(|_| format!("<b>{}</b> <i>!</i> {} ", he[0], he[1]))
        .collect();
    let neutrals: String = (0..2)
        .map(|i| format!("{} <b>!</b> {} <i>,</i> ", he[i], he[i + 1]))
        .collect();
    let neutrals = format!("<p>{neutrals}אור \u{666}\u{660}.</p>");
    // What each shows, its style and body, how often it is read back, and
    // the most lines of units it may search.
    let rows = [
        (
            "the line under scaleX(2), read on the page",
            scaled,
            line.clone(),
            if combined {
                129
            } else if fallback {
                3
            } else {
                128
            },
            if fallback { 10 } else { searched },
        ),
        (
            "a pair of words repeated eight times",
            spaced,
            format!("<p>{pair}\u{666}\u{660}.</p>"),
            if combined {
                129
            } else if fallback {
                2
            } else {
                128
            },
            if fallback { 2 } else { 3 },
        ),
        (
            "the line twice on one page",
            spaced,
            format!("{line}{line}"),
            if combined {
                258
            } else if fallback {
                4
            } else {
                256
            },
            searched,
        ),
        (
            "a line of styled neutrals under word spacing, read in its declared direction",
            "p { word-spacing: 0.5em; white-space: nowrap }",
            neutrals.clone(),
            if combined {
                25
            } else if fallback {
                8
            } else {
                1
            },
            if combined {
                8
            } else if fallback {
                6
            } else {
                127
            },
        ),
        (
            "the same under scaleX(2), searched over its distinct drawings",
            "p { word-spacing: 0.5em; white-space: nowrap; transform: scaleX(2) }",
            neutrals,
            // The stand-in draws one more of the line's drawings distinctly
            // than the overflow font does.
            if combined {
                120
            } else if cfg!(feature = "bundled-fonts") {
                94
            } else if fallback {
                26
            } else {
                93
            },
            128,
        ),
    ];
    let mut wrong = Vec::new();
    for (shows, style, body, readings, most) in rows {
        let (read, searches) = searches_to_open(stored_book("he", style, &body));
        if read != readings {
            wrong.push(format!("{shows}: read back {read} times, not {readings}"));
        }
        if searches > most {
            wrong.push(format!(
                "{shows}: searched {searches} lines of units for their reading, more than {most}"
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "a line of units the read-back had read was searched again:\n{}",
        wrong.join("\n")
    );
}

// ---- The declared direction ---------------------------------------------------

/// Each element of `book`'s structure tree, in the tree's order: its
/// standard type, and the owner of each attribute object its `/A` holds,
/// a Layout one's with its `/WritingMode` (`Layout:RlTb`).
fn attribute_owners(book: Vec<u8>) -> Vec<(String, Vec<String>)> {
    use tinker_pdf_cos::Object;
    let doc = crate::subset::tests_support::written_support::synthesised(
        "attribute owners",
        crate::Document::open(book).expect("opens"),
    );
    let cos = doc.cos();
    let name = |object: &Object| {
        object
            .as_name()
            .and_then(|name| cos.name_bytes(name))
            .map(|name| String::from_utf8_lossy(&name).into_owned())
    };
    let tree = doc.structure().expect("tagged");
    tree.elements()
        .iter()
        .map(|element| {
            let dict = element.reference.and_then(|at| cos.get(at).ok());
            let value = dict
                .as_deref()
                .and_then(Object::as_dict)
                .map(|dict| cos.resolve_key(dict, cos.intern(b"A")));
            let objects = match value.as_deref() {
                Some(Object::Array(items)) => items.iter().map(|item| cos.resolve(item)).collect(),
                Some(Object::Dict(_)) => value.into_iter().collect(),
                _ => Vec::new(),
            };
            let owners = objects
                .iter()
                .filter_map(|object| object.as_dict())
                .map(|attributes| {
                    let owner = name(&cos.resolve_key(attributes, cos.intern(b"O")));
                    let mode = name(&cos.resolve_key(attributes, cos.intern(b"WritingMode")));
                    match (owner, mode) {
                        (Some(owner), Some(mode)) => format!("{owner}:{mode}"),
                        (owner, _) => owner.unwrap_or_default(),
                    }
                })
                .collect();
            (element.standard_type.clone(), owners)
        })
        .collect()
}

/// **Each element whose runs hold a right-to-left character declares its
/// paragraph's direction** (ISO 32000-2 §14.8.5.4.2; ruling 14,
/// *What a page says*): an Arabic paragraph with `dir="rtl"` `/RlTb`; a
/// Hebrew paragraph with no `dir` that ends a number and a stop, drawn
/// `٦٠ רוא .תישארב.` as a right-to-left paragraph draws `.בראשית. אור ٦٠`,
/// `/LrTb`, so that it reads as typed, its stop last; a header cell holding
/// Hebrew, its row and its table `/LrTb`, the cell's Table attributes beside
/// the Layout ones; and a Latin paragraph and a Latin cell nothing.
#[cfg(feature = "epub")]
#[test]
fn each_element_holding_right_to_left_text_declares_its_paragraphs_direction() {
    let book = stored_book(
        "he",
        "",
        concat!(
            r#"<p dir="rtl">مرحبا بالعالم.</p>"#,
            "<p>Plain words.</p>",
            "<p>בראשית. אור ٦٠.</p>",
            r#"<table><tr><th scope="col">שם</th><td>Words</td></tr></table>"#,
        ),
    );
    let owners: Vec<(String, Vec<String>)> = attribute_owners(book.clone());
    let expect = |kind: &str, owners: &[&str]| {
        (
            kind.to_string(),
            owners.iter().map(|owner| (*owner).to_string()).collect(),
        )
    };
    assert_eq!(
        owners,
        [
            expect("Document", &[]),
            expect("P", &["Layout:RlTb"]),
            expect("P", &[]),
            expect("P", &["Layout:LrTb"]),
            expect("Table", &["Layout:LrTb"]),
            expect("TR", &["Layout:LrTb"]),
            expect("TH", &["Table", "Layout:LrTb"]),
            expect("TD", &[]),
        ]
    );
    let doc = crate::subset::tests_support::written_support::synthesised(
        "each element holding right to left text declares its paragraphs direction",
        crate::Document::open(book).expect("opens"),
    );
    let text = doc.page(0).expect("a page").text().plain_text();
    for typed in ["مرحبا بالعالم.", "Plain words.", "בראשית. אור ٦٠.", "שם"]
    {
        assert!(text.contains(typed), "{typed:?} in {text:?}");
    }
}

/// **An element whose runs are set in paragraphs of both directions
/// declares nothing**, and each paragraph its own: a `<div>` holding a
/// right-to-left paragraph and a left-to-right one that holds Hebrew. And a
/// paragraph whose `unicode-bidi: plaintext` leaves its direction to P2 and
/// P3 declares the one they find: right to left for one opening with
/// Hebrew, left to right for one opening with Latin.
#[cfg(feature = "epub")]
#[test]
fn mixed_directions_declare_nothing_and_plaintext_declares_what_p2_finds() {
    let book = stored_book(
        "he",
        "p.plain { unicode-bidi: plaintext }",
        concat!(
            r#"<div><p dir="rtl">مرحبا.</p><p>Hello שלום.</p></div>"#,
            r#"<p class="plain">שלום world.</p>"#,
            r#"<p class="plain">Hello שלום.</p>"#,
        ),
    );
    let owners: Vec<(String, Vec<String>)> = attribute_owners(book);
    let expect = |kind: &str, owners: &[&str]| {
        (
            kind.to_string(),
            owners.iter().map(|owner| (*owner).to_string()).collect(),
        )
    };
    assert_eq!(
        owners,
        [
            expect("Document", &[]),
            expect("Div", &[]),
            expect("P", &["Layout:RlTb"]),
            expect("P", &["Layout:LrTb"]),
            expect("P", &["Layout:RlTb"]),
            expect("P", &["Layout:LrTb"]),
        ]
    );
}

/// **The read-back reads a line in the direction its structure declares**,
/// as the reader will (`paint::Fonts::read_back`). A right-to-left line
/// that opens with stops before a styled pair, `?!(<b>בראשית</b>) עולם`, read
/// off the line alone reads its stops after the pair, and the drawing a
/// read-back reading it so finds for it reads `(!?בראשית) עולם` in the
/// direction its paragraph declares; read back in that direction, the
/// rules' drawing reads as typed, and is the one drawn.
#[cfg(feature = "epub")]
#[test]
fn a_line_is_read_back_in_the_direction_its_structure_declares() {
    let book = stored_book("he", "", r#"<p dir="rtl">?!(<b>בראשית</b>) עולם</p>"#);
    let doc = crate::subset::tests_support::written_support::synthesised(
        "a line is read back in the direction its structure declares",
        crate::Document::open(book).expect("opens"),
    );
    let text = doc.page(0).expect("a page").text().plain_text();
    assert_eq!(text, "?!(בראשית) עולם\n");
}

// ---- The stated line ----------------------------------------------------------

/// **A line no drawing reads right states its text** (14.9.4; ruling 14,
/// *What a page says*): drawn by the rules inside one `/Span` whose
/// `/ActualText` is the text its runs draw, as typed, round the sequences its
/// runs are drawn in, each in its own element's. A letter-spaced line, which
/// a reader parts at its spacing whatever is drawn, `٦٠.` reading `٦٠ .`,
/// reads as typed; and a line a drawing reads right states nothing.
#[cfg(feature = "epub")]
#[test]
fn a_line_no_drawing_reads_right_states_its_text_round_its_runs_sequences() {
    let book = stored_book(
        "he",
        "p.spaced { letter-spacing: 0.6em; white-space: nowrap }",
        concat!(
            r#"<p class="spaced">בראשית <b>ברא</b> ٦٠.</p>"#,
            r#"<p dir="rtl">שלום עולם.</p>"#,
        ),
    );
    let doc = crate::subset::tests_support::written_support::synthesised(
        "a line no drawing reads right states its text round its runs sequences",
        crate::Document::open(book).expect("opens"),
    );
    let page = doc.page(0).expect("a page");
    let text = page.text();
    assert_eq!(
        text.stated,
        ["בראשית ברא ٦٠."],
        "one span, stating the spaced line"
    );
    assert_eq!(text.plain_text(), "בראשית ברא ٦٠.\nשלום עולם.\n");

    // The span holds whole sequences, and the line's runs are drawn in two,
    // its paragraph's and its `<b>`'s.
    let cos = doc.cos();
    let content =
        tinker_pdf_cos::pages::content_bytes(cos, &tinker_pdf_cos::pages::collect(cos)[0]);
    let content = String::from_utf8_lossy(&content);
    let tokens: Vec<&str> = content.split_whitespace().collect();
    let stating = |token: &str| token.contains("/ActualText");
    let opened = tokens
        .iter()
        .position(|token| stating(token))
        .expect("the span");
    assert_eq!(tokens.iter().filter(|token| stating(token)).count(), 1);
    let (mut depth, mut sequences, mut closed) = (0usize, 0usize, None);
    for (at, token) in tokens.iter().enumerate().skip(opened) {
        match *token {
            "BDC" | "BMC" => {
                depth += 1;
                if tokens.get(at.saturating_sub(2)) == Some(&"<</MCID") {
                    sequences += 1;
                }
            }
            "EMC" => {
                depth -= 1;
                if depth == 0 {
                    closed = Some(at);
                    break;
                }
            }
            _ => {}
        }
    }
    assert!(closed.is_some(), "the span is closed");
    assert!(
        sequences >= 2,
        "{sequences} sequences inside the span, its runs' elements' each"
    );

    // Each element reads its own text through the structure tree.
    let tree = doc.structure().expect("tagged");
    let structured = tree.text_for_page(0, &text);
    let texts: Vec<(&str, &str)> = structured
        .nodes
        .iter()
        .map(|node| (node.raw_type.as_str(), node.text.trim()))
        .collect();
    assert!(
        texts
            .iter()
            .any(|(kind, text)| *kind == "b" && *text == "ברא"),
        "{texts:?}"
    );
    assert_eq!(structured.unmarked, 0);
}

// ---- Font choice by a plan of the family list (P-18.1) -----------------------

/// A font program whose `cmap` (3, 1) format 4 subtable maps each of `ranges`
/// to glyphs counted from 1, and nothing else: enough of an sfnt for
/// coverage, which is all font choice asks of one.
fn coverage_program(ranges: &[(char, char)]) -> Vec<u8> {
    let mut segments: Vec<(u16, u16, u16)> = Vec::new();
    let mut glyph = 1u16;
    for &(first, last) in ranges {
        let (first, last) = (u32::from(first) as u16, u32::from(last) as u16);
        segments.push((first, last, glyph.wrapping_sub(first)));
        glyph += last - first + 1;
    }
    // The closing segment, whose one code maps to glyph 0.
    segments.push((0xFFFF, 0xFFFF, 1));
    let count = segments.len() as u16;
    let mut power = 1u16;
    let mut selector = 0u16;
    while power * 2 <= count {
        power *= 2;
        selector += 1;
    }
    let mut sub = Vec::new();
    for value in [
        4,
        16 + 8 * count,
        0,
        2 * count,
        2 * power,
        selector,
        2 * count - 2 * power,
    ] {
        sub.extend_from_slice(&value.to_be_bytes());
    }
    for (_, last, _) in &segments {
        sub.extend_from_slice(&last.to_be_bytes());
    }
    sub.extend_from_slice(&0u16.to_be_bytes());
    for (first, _, _) in &segments {
        sub.extend_from_slice(&first.to_be_bytes());
    }
    for (_, _, delta) in &segments {
        sub.extend_from_slice(&delta.to_be_bytes());
    }
    for _ in &segments {
        sub.extend_from_slice(&0u16.to_be_bytes());
    }
    let mut cmap = Vec::new();
    for value in [0u16, 1, 3, 1] {
        cmap.extend_from_slice(&value.to_be_bytes());
    }
    cmap.extend_from_slice(&12u32.to_be_bytes());
    cmap.extend_from_slice(&sub);

    let mut out = Vec::new();
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&[0; 6]);
    out.extend_from_slice(b"cmap");
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(&28u32.to_be_bytes());
    out.extend_from_slice(&(cmap.len() as u32).to_be_bytes());
    out.extend_from_slice(&cmap);
    out
}

/// A book's faces for the matching tests: a family in three faces that
/// cover different letters, a kana face, and a face under a name the
/// standard 14 also answer to.
fn matching_faces() -> super::typeface::FaceSet {
    use super::typeface::{EmbeddedFace, FaceSet};
    use tinker_pdf_css::property::FontStyle;

    let face = |family: &str, weight: (u16, u16), style: FontStyle, ranges: &[(char, char)]| {
        EmbeddedFace {
            family: family.to_owned(),
            weight,
            style,
            variations: Vec::new(),
            path: format!("fonts/{family}.otf"),
            program: coverage_program(ranges),
            resource: Vec::new(),
            plans: tinker_pdf_shape::Plans::new(),
            coordinates: Vec::new(),
        }
    };
    FaceSet::of(vec![
        face("body", (400, 400), FontStyle::Normal, &[('a', 'z')]),
        face("body", (700, 700), FontStyle::Normal, &[('a', 'z')]),
        face("body", (400, 400), FontStyle::Italic, &[('A', 'Z')]),
        face(
            "cjk",
            (400, 400),
            FontStyle::Normal,
            &[('\u{3040}', '\u{30FF}')],
        ),
        face("times", (100, 900), FontStyle::Normal, &[('0', '9')]),
    ])
}

/// The family names and generic families the matching tests draw lists from:
/// the book's families in two spellings, names the standard 14 answer to,
/// names they do not, and every generic.
fn family_pool() -> Vec<tinker_pdf_css::property::FontFamily> {
    use tinker_pdf_css::property::FontFamily;
    let mut pool: Vec<FontFamily> = [
        "Body",
        "BODY",
        "cjk",
        "Times",
        "Times New Roman",
        "Helvetica Neue",
        "Arial Black",
        "Courier New",
        "Georgia",
        "Symbol",
        "Zapf Dingbats",
    ]
    .into_iter()
    .map(|name| FontFamily::Named(name.to_owned()))
    .collect();
    pool.extend([
        FontFamily::Serif,
        FontFamily::SansSerif,
        FontFamily::Monospace,
        FontFamily::Cursive,
        FontFamily::Fantasy,
    ]);
    pool
}

/// **A run folds each family once, whatever its length** (P-18.1): the
/// names a run's list folds and the `Standard14::from_base_font` calls it
/// makes are one for each distinct name, for a run of one character and of a
/// thousand alike — the plan is made once a run and asked at each character.
#[test]
fn a_run_folds_each_family_once_whatever_its_length() {
    use super::paint::{face_runs, BASE_FONT_CALLS, FAMILY_FOLDS};
    use tinker_pdf_css::property::{FontFamily, FontKerning, FontStyle};
    use tinker_pdf_layout::metrics::FontRequest;

    let faces = matching_faces();
    // Three distinct names, one of them twice, and a generic.
    let families = vec![
        FontFamily::Named("Georgia".to_owned()),
        FontFamily::Named("Body".to_owned()),
        FontFamily::Serif,
        FontFamily::Named("Georgia".to_owned()),
        FontFamily::Named("Times New Roman".to_owned()),
    ];
    let font = FontRequest {
        families: &families,
        weight: 400,
        style: FontStyle::Normal,
        size: 12.0,
        kerning: FontKerning::Auto,
        features: &[],
        variations: &[],
        optical_sizing: tinker_pdf_css::property::FontOpticalSizing::Auto,
        language: None,
    };
    for length in [1usize, 10, 1000] {
        let text: String = "body text \u{3042}7 \u{e9}"
            .chars()
            .cycle()
            .take(length)
            .collect();
        FAMILY_FOLDS.with(|n| n.set(0));
        BASE_FONT_CALLS.with(|n| n.set(0));
        let runs = face_runs(&faces, &font, &text);
        assert!(!runs.is_empty(), "{length} characters make a run");
        assert_eq!(
            FAMILY_FOLDS.with(std::cell::Cell::get),
            3,
            "{length} characters: Georgia, Body and Times New Roman, folded once each"
        );
        assert_eq!(
            BASE_FONT_CALLS.with(std::cell::Cell::get),
            3,
            "{length} characters: each name's standard face read once"
        );
    }
}

/// **The plan chooses what `choose` chose** (P-18.1): over generated family
/// lists, weights, slopes and characters — covered by one face of a family
/// and not another, by the kana face alone, by the standard 14 alone, by
/// every Liberation stand-in but not the encoding, by one stand-in alone, by
/// nothing, and the coverage-blind question a line height asks — a run's
/// plan answers every character as the walk of the list at every character
/// did, embedded face, standard face, stand-in and last resort alike.
#[test]
fn the_plan_chooses_what_choose_chose() {
    use super::paint::{choose_by_walk, Chosen, FamilyPlan};
    use tinker_pdf_css::property::{FontFamily, FontKerning, FontStyle};
    use tinker_pdf_layout::metrics::FontRequest;

    let faces = matching_faces();
    let pool = family_pool();
    let characters = [
        Some('a'),
        Some('Q'),
        Some('7'),
        Some('\u{e9}'),
        Some('\u{20ac}'),
        Some('\u{3042}'),
        Some('\u{4e2d}'),
        Some('\u{301}'),
        Some('\u{436}'),
        Some('\u{3bb}'),
        Some('\u{2009}'),
        Some('\u{2641}'),
        Some(' '),
        None,
    ];
    let mut state = 0x2545_F491u32;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    };
    let mut asked = 0usize;
    let mut embedded = 0usize;
    for _ in 0..600 {
        let length = (next() % 5) as usize;
        let families: Vec<FontFamily> = (0..length)
            .map(|_| pool[(next() as usize) % pool.len()].clone())
            .collect();
        for weight in [100u16, 400, 600, 700, 900] {
            for style in [FontStyle::Normal, FontStyle::Italic, FontStyle::Oblique] {
                let font = FontRequest {
                    families: &families,
                    weight,
                    style,
                    size: 12.0,
                    kerning: FontKerning::Auto,
                    features: &[],
                    variations: &[],
                    optical_sizing: tinker_pdf_css::property::FontOpticalSizing::Auto,
                    language: None,
                };
                let plan = FamilyPlan::new(&faces, &font);
                for ch in characters {
                    let walked = choose_by_walk(&faces, &font, ch);
                    assert_eq!(
                        plan.choose(ch),
                        walked,
                        "{families:?} at {weight} {style:?}, {ch:?}"
                    );
                    if matches!(walked, Chosen::Embedded(_)) {
                        embedded += 1;
                    }
                    asked += 1;
                }
            }
        }
    }
    assert_eq!(asked, 600 * 5 * 3 * characters.len());
    assert!(
        embedded > asked / 10 && embedded < asked,
        "the lists reach the book's faces and the standard ones both: {embedded} of {asked}"
    );
}

// ---- Variable faces at the instance each run asks for -----------------------

/// The committed variable `glyf` face (`tinker-pdf-font`'s `tests/variable/`):
/// `wght` 100 to 900 about 400, `wdth`, `slnt`, and `opsz` 8 to 72 about 12.
const VARIABLE_GLYF: &[u8] =
    include_bytes!("../../../tinker-pdf-font/tests/variable/variable-glyf.ttf");

/// A set of one face, `program`, declared as the family `var` at weights 100
/// to 900, as a book declaring it so would load it.
fn variable_set(program: Vec<u8>) -> super::typeface::FaceSet {
    use super::typeface::{EmbeddedFace, FaceSet};
    FaceSet::of(vec![EmbeddedFace {
        family: "var".to_owned(),
        weight: (100, 900),
        style: tinker_pdf_css::property::FontStyle::Normal,
        variations: Vec::new(),
        path: "fonts/var.ttf".to_owned(),
        program,
        resource: b"Bf0".to_vec(),
        plans: tinker_pdf_shape::Plans::new(),
        coordinates: Vec::new(),
    }])
}

/// A run's request for `Var` at a weight and a size in CSS pixels, the unit
/// the layout measures in and hands a request.
fn variable_request(
    families: &[tinker_pdf_css::property::FontFamily],
    weight: u16,
    size: f64,
    optical_sizing: tinker_pdf_css::property::FontOpticalSizing,
) -> tinker_pdf_layout::metrics::FontRequest<'_> {
    tinker_pdf_layout::metrics::FontRequest {
        families,
        weight,
        style: tinker_pdf_css::property::FontStyle::Normal,
        size,
        kerning: tinker_pdf_css::property::FontKerning::Auto,
        features: &[],
        variations: &[],
        optical_sizing,
        language: None,
    }
}

/// The instances written on this thread since the count was last cleared.
fn instances_written() -> u64 {
    super::typeface::INSTANCES_WRITTEN.with(std::cell::Cell::get)
}

/// A copy of a face with one table's bytes edited in place.
fn with_table(face: &[u8], tag: &[u8; 4], edit: impl Fn(&mut [u8])) -> Vec<u8> {
    let mut out = face.to_vec();
    let count = usize::from(u16::from_be_bytes([face[4], face[5]]));
    for i in 0..count {
        let record = 12 + i * 16;
        if &face[record..record + 4] == tag {
            let field = |at: usize| {
                usize::try_from(u32::from_be_bytes([
                    face[at],
                    face[at + 1],
                    face[at + 2],
                    face[at + 3],
                ]))
                .expect("a field")
            };
            let (offset, length) = (field(record + 8), field(record + 12));
            edit(&mut out[offset..offset + length]);
            return out;
        }
    }
    panic!("the face has no {}", String::from_utf8_lossy(tag));
}

/// A copy of a face with one more table, `zpad`, of `bytes` bytes: the face
/// made as large as a test needs, the instancer copying a table it does not
/// know as it is.
fn padded(face: &[u8], bytes: usize) -> Vec<u8> {
    let count = usize::from(u16::from_be_bytes([face[4], face[5]]));
    let field = |at: usize| {
        usize::try_from(u32::from_be_bytes([
            face[at],
            face[at + 1],
            face[at + 2],
            face[at + 3],
        ]))
        .expect("a field")
    };
    let mut tables: Vec<([u8; 4], Vec<u8>)> = (0..count)
        .map(|i| {
            let record = 12 + i * 16;
            let mut tag = [0u8; 4];
            tag.copy_from_slice(&face[record..record + 4]);
            let (offset, length) = (field(record + 8), field(record + 12));
            (tag, face[offset..offset + length].to_vec())
        })
        .collect();
    // `zpad` sorts after every tag the face has, so the directory stays in
    // order.
    tables.push((*b"zpad", vec![0x5A; bytes]));
    let tables_count = u16::try_from(tables.len()).expect("few");
    let selector = 15 - tables_count.leading_zeros();
    let search = 16u16 << selector;
    let mut out = face[..4].to_vec();
    out.extend_from_slice(&tables_count.to_be_bytes());
    out.extend_from_slice(&search.to_be_bytes());
    out.extend_from_slice(&u16::try_from(selector).expect("small").to_be_bytes());
    out.extend_from_slice(&(tables_count * 16 - search).to_be_bytes());
    let mut offset = 12 + tables.len() * 16;
    let mut data = Vec::new();
    for (tag, bytes) in &tables {
        let mut sum = 0u32;
        for word in bytes.chunks(4) {
            let mut padded = [0u8; 4];
            padded[..word.len()].copy_from_slice(word);
            sum = sum.wrapping_add(u32::from_be_bytes(padded));
        }
        out.extend_from_slice(tag);
        out.extend_from_slice(&sum.to_be_bytes());
        out.extend_from_slice(&u32::try_from(offset).expect("small").to_be_bytes());
        out.extend_from_slice(&u32::try_from(bytes.len()).expect("small").to_be_bytes());
        data.extend_from_slice(bytes);
        while data.len() % 4 != 0 {
            data.push(0);
        }
        offset = 12 + tables.len() * 16 + data.len();
    }
    out.extend_from_slice(&data);
    out
}

/// **A book instances each face once per coordinates** (FT-05.15, a
/// `cfg(test)` count): a hundred runs at two weights, each measured, its
/// line height read, shaped and chosen through as a book's runs are, write
/// two instances — each the font crate's at its weight and the optical size
/// of the runs' 20 CSS pixels — and every run at a weight draws in that
/// weight's one, past the declared face, under a resource of its own. The
/// face's default location is the face itself and writes nothing, and a
/// second size under `auto` optical sizing is a third location.
#[test]
fn a_book_instances_each_face_once_per_coordinates() {
    use super::paint::{choose, BookMetrics, Chosen};
    use tinker_pdf_css::property::{FontFamily, FontOpticalSizing};
    use tinker_pdf_font::instance::instantiate;
    use tinker_pdf_font::variation::{Instance, UserCoordinate};
    use tinker_pdf_layout::metrics::{Metrics, Shaper};

    let faces = variable_set(VARIABLE_GLYF.to_vec());
    let families = vec![FontFamily::Named("Var".to_owned())];
    super::typeface::INSTANCES_WRITTEN.with(|n| n.set(0));
    let metrics = BookMetrics::with(&faces);
    let mut chosen = Vec::new();
    for _ in 0..50 {
        for weight in [400u16, 700] {
            let font = variable_request(&families, weight, 20.0, FontOpticalSizing::Auto);
            let _ = metrics.advance('H', &font);
            let _ = metrics.vertical(&font);
            let _ = Shaper::shape(&metrics, "HIO", &font, false);
            chosen.push(choose(&faces, &font, Some('H')));
        }
    }
    assert_eq!(
        instances_written(),
        2,
        "two locations, two instances, however many runs ask"
    );
    let (regular, bold) = (chosen[0], chosen[1]);
    assert_ne!(regular, bold, "two weights draw in two faces");
    assert!(
        chosen.chunks(2).all(|pair| pair == [regular, bold]),
        "every run at a weight draws in that weight's one instance"
    );
    for (picked, weight) in [(regular, 400.0), (bold, 700.0)] {
        let Chosen::Embedded(index) = picked else {
            panic!("{weight}: an embedded face, not {picked:?}");
        };
        assert!(
            index >= faces.faces().len(),
            "{weight}: past the declared face, an instance"
        );
        let face = faces.face(index).expect("the instance");
        let expected = instantiate(
            VARIABLE_GLYF,
            &Instance::User(vec![
                UserCoordinate::new(*b"wght", weight),
                UserCoordinate::new(*b"opsz", 20.0),
            ]),
        )
        .expect("the font crate's instance");
        assert!(
            face.program == expected,
            "{weight}: the static instance at its weight and an optical size of 20"
        );
        assert_eq!(
            face.resource,
            format!("Bf{index}").into_bytes(),
            "{weight}: a resource of its own"
        );
        assert_eq!(face.family, "var", "{weight}: the family it varies");
    }
    assert_eq!(
        choose(
            &faces,
            &variable_request(&families, 400, 20.0, FontOpticalSizing::None),
            Some('H')
        ),
        Chosen::Embedded(0),
        "400 with no optical size is the face's default, the face itself"
    );
    assert_eq!(instances_written(), 2, "and writes nothing");
    let large = choose(
        &faces,
        &variable_request(&families, 400, 30.0, FontOpticalSizing::Auto),
        Some('H'),
    );
    assert!(
        large != regular && large != Chosen::Embedded(0),
        "another size, another location"
    );
    assert_eq!(instances_written(), 3);
    assert!(faces.instance_defects().is_empty(), "nothing refused");
    assert_eq!(faces.face_count(), 1 + 64, "the face and every slot");
    assert!(faces.face(faces.face_count()).is_none(), "past every slot");
    let drawn: Vec<usize> = faces.drawn().map(|(index, _)| index).collect();
    assert_eq!(
        drawn.len(),
        4,
        "the face and its three instances: {drawn:?}"
    );
}

/// A face that does not vary is never instanced, whatever its runs ask: the
/// matching tests' faces carry no `fvar`, and every weight, size and optical
/// sizing draws in the declared faces and writes nothing.
#[test]
fn a_face_that_does_not_vary_is_never_instanced() {
    use super::paint::{choose, Chosen};
    use tinker_pdf_css::property::{FontFamily, FontOpticalSizing};

    let faces = matching_faces();
    let families = vec![FontFamily::Named("Body".to_owned())];
    super::typeface::INSTANCES_WRITTEN.with(|n| n.set(0));
    for weight in [100u16, 400, 700, 900] {
        for size in [8.0, 15.0, 40.0] {
            for sizing in [FontOpticalSizing::Auto, FontOpticalSizing::None] {
                let font = variable_request(&families, weight, size, sizing);
                let picked = choose(&faces, &font, Some('a'));
                assert!(
                    matches!(picked, Chosen::Embedded(index) if index < faces.faces().len()),
                    "{weight} at {size}: a declared face, {picked:?}"
                );
            }
        }
    }
    assert_eq!(instances_written(), 0);
    assert!(faces.instance_defects().is_empty());
}

/// **A run past the instance count is drawn at the face's default, and the
/// book says so once**: sixty-five sizes under `auto` optical sizing are
/// sixty-five locations of the face's `opsz` axis; the first sixty-four are
/// written, the sixty-fifth draws in the face itself, and asked again a
/// location the set has is still its instance.
#[test]
fn instances_past_the_count_are_drawn_at_the_default_and_named() {
    use super::paint::{choose, Chosen};
    use super::typeface::FaceDefect;
    use tinker_pdf_css::property::{FontFamily, FontOpticalSizing};

    let faces = variable_set(VARIABLE_GLYF.to_vec());
    let families = vec![FontFamily::Named("Var".to_owned())];
    super::typeface::INSTANCES_WRITTEN.with(|n| n.set(0));
    // Half a pixel apart from 13 CSS pixels: 13 to 45, inside the axis's 8
    // to 72 and past its default of 12, so no two land on one location and
    // none on the face's own.
    let size = |step: u32| 13.0 + f64::from(step) * 0.5;
    let chosen: Vec<Chosen> = (0..=64u32)
        .map(|step| {
            choose(
                &faces,
                &variable_request(&families, 400, size(step), FontOpticalSizing::Auto),
                Some('H'),
            )
        })
        .collect();
    assert_eq!(instances_written(), 64, "the count's own instances");
    let mut indices: Vec<usize> = chosen[..64]
        .iter()
        .map(|picked| match picked {
            Chosen::Embedded(index) if *index >= 1 => *index,
            other => panic!("an instance, not {other:?}"),
        })
        .collect();
    indices.sort_unstable();
    indices.dedup();
    assert_eq!(
        indices.len(),
        64,
        "sixty-four locations, sixty-four instances"
    );
    assert_eq!(
        chosen[64],
        Chosen::Embedded(0),
        "the run past the count is drawn at the face's default"
    );
    assert_eq!(
        faces.instance_defects(),
        vec![("var".to_owned(), FaceDefect::InstancesSpent)],
        "said once"
    );
    assert_eq!(
        choose(
            &faces,
            &variable_request(&families, 400, size(0), FontOpticalSizing::Auto),
            Some('H')
        ),
        chosen[0],
        "a location the set has is still drawn in its instance"
    );
    assert_eq!(instances_written(), 64, "and nothing more is written");
}

/// **A run past the instance bytes is drawn at the face's default, and
/// named**: a face of 22 MiB — the committed face with a table of padding,
/// which the instancer copies as it is — has room for two instances in the
/// 64 MiB a book's hold, since the third would be charged its face's size on
/// top of the two; the third location asked for is drawn in the face itself,
/// is never written, and is named as the bound it met, while the two written
/// still draw.
#[test]
fn instances_past_the_bytes_are_drawn_at_the_default_and_named() {
    use super::paint::{choose, Chosen};
    use super::typeface::FaceDefect;
    use tinker_pdf_css::property::{FontFamily, FontOpticalSizing};

    let face = padded(VARIABLE_GLYF, 22 << 20);
    let length = face.len();
    let faces = variable_set(face);
    let families = vec![FontFamily::Named("Var".to_owned())];
    super::typeface::INSTANCES_WRITTEN.with(|n| n.set(0));
    let chosen: Vec<Chosen> = [300u16, 500, 700]
        .iter()
        .map(|&weight| {
            choose(
                &faces,
                &variable_request(&families, weight, 15.0, FontOpticalSizing::None),
                Some('H'),
            )
        })
        .collect();
    assert_eq!(instances_written(), 2, "two instances fit");
    let held: usize = chosen[..2]
        .iter()
        .map(|picked| match picked {
            Chosen::Embedded(index) if *index >= 1 => {
                faces.face(*index).expect("an instance").program.len()
            }
            other => panic!("an instance, not {other:?}"),
        })
        .sum();
    assert!(
        held + length > 64 << 20,
        "a third would pass the bytes: {held} held and {length} to charge"
    );
    assert_eq!(
        chosen[2],
        Chosen::Embedded(0),
        "the third is drawn at the face's default"
    );
    assert_eq!(
        faces.instance_defects(),
        vec![("var".to_owned(), FaceDefect::InstancesSpent)]
    );
}

/// **An instance the instancer refuses is drawn at the face's default, and
/// named, once for its location**: the committed face with its `gvar` given
/// a version no reader knows, asked at 700 twice, is written once and refused
/// once; and with its `fvar` given one, its design space is refused, nothing
/// is written, and the face is named once however many runs ask.
#[test]
fn an_instance_or_a_design_space_refused_is_drawn_at_the_default_and_named() {
    use super::paint::{choose, Chosen};
    use super::typeface::{FaceDefect, InstanceError};
    use tinker_pdf_css::property::{FontFamily, FontOpticalSizing};

    let families = vec![FontFamily::Named("Var".to_owned())];
    let bold = variable_request(&families, 700, 15.0, FontOpticalSizing::None);

    let no_gvar = variable_set(with_table(VARIABLE_GLYF, b"gvar", |gvar| gvar[1] = 9));
    super::typeface::INSTANCES_WRITTEN.with(|n| n.set(0));
    for _ in 0..2 {
        assert_eq!(choose(&no_gvar, &bold, Some('H')), Chosen::Embedded(0));
    }
    assert_eq!(instances_written(), 1, "tried once for its location");
    let defects = no_gvar.instance_defects();
    assert_eq!(defects.len(), 1, "{defects:?}");
    assert!(
        matches!(
            &defects[0],
            (family, FaceDefect::InstanceRefused(InstanceError::Variation(_))) if family == "var"
        ),
        "{defects:?}"
    );

    let no_fvar = variable_set(with_table(VARIABLE_GLYF, b"fvar", |fvar| fvar[1] = 9));
    super::typeface::INSTANCES_WRITTEN.with(|n| n.set(0));
    for weight in [300u16, 700] {
        let font = variable_request(&families, weight, 15.0, FontOpticalSizing::Auto);
        assert_eq!(choose(&no_fvar, &font, Some('H')), Chosen::Embedded(0));
    }
    assert_eq!(instances_written(), 0, "nothing to write from");
    let defects = no_fvar.instance_defects();
    assert_eq!(defects.len(), 1, "named once for the face: {defects:?}");
    assert!(
        matches!(
            &defects[0],
            (family, FaceDefect::InstanceRefused(InstanceError::Variation(_))) if family == "var"
        ),
        "{defects:?}"
    );
}

/// **A colour that a document may not have seen through is painted as paper has it, and is
/// counted** by the property that has it and by the element (ISO 19005-1 6.4). Nothing is
/// refused for it, as a shadow's is; and in part 2, which has transparency, nothing is counted.
#[test]
fn a_colour_that_may_not_be_seen_through_is_counted() {
    use crate::cbz::ArchiveWarning;
    use tinker_pdf_cos::{
        ArchivalLevel, ArchivalPart, ArchivalProfile, ArchivalRefusal, DeviceSpace, DocumentBuilder,
    };
    const COLOURS: &str = "div { height: 40px; background-color: rgba(255, 0, 0, 0.5); \
        border: 1px solid rgba(0, 0, 0, 0.25); outline: 1px solid rgba(0, 0, 0, 0.75) } \
        p { color: rgba(0, 0, 0, 0.5); text-decoration: underline } b { color: transparent }";
    // What was counted, and how much transparency was refused.
    let written = |part: ArchivalPart, more: &str| {
        let markup = "<html><body><div></div><p>one<b>two</b></p><div></div></body></html>";
        let sheet = super::Sheet {
            author: &format!("{COLOURS} {more}"),
            layout: BookLayout::default(),
            typography: super::Typography::default(),
            margin: 36.0,
            paginated: true,
        };
        let mut builder = DocumentBuilder::archival(ArchivalProfile {
            part,
            level: Some(ArchivalLevel::B),
            destination_profile: vec![0; 128],
            destination_space: DeviceSpace::Rgb,
            output_condition: "Custom".to_owned(),
            language: None,
        });
        let laid = super::lay_out_one(
            &mut super::read::NoResources,
            &mut builder,
            "a.html",
            super::Loose::Markup(dom(markup)),
            &sheet,
            &limits(),
        );
        let counted = laid.warnings.iter().filter_map(|warning| match warning {
            ArchiveWarning::UnimplementedProperty { property, elements } => {
                Some((*property, *elements))
            }
            _ => None,
        });
        let is_transparency =
            |refusal: &&ArchivalRefusal| matches!(refusal, ArchivalRefusal::Transparency { .. });
        let refused = builder.refusals().iter().filter(is_transparency).count();
        (counted.collect::<Vec<_>>(), refused)
    };
    let mut counted = vec![
        ("background-color", 2),
        ("border-color", 2),
        ("color", 1),
        ("outline-color", 2),
    ];
    assert_eq!(written(ArchivalPart::One, ""), (counted.clone(), 0));
    let shadow = "p + div { box-shadow: 1px 1px rgba(0, 0, 0, 0.5) }";
    counted.insert(2, ("box-shadow", 1));
    assert_eq!(written(ArchivalPart::One, shadow), (counted, 1));
    assert_eq!(written(ArchivalPart::Two, shadow), (Vec::new(), 0));
}
