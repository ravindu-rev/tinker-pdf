# Digital signatures

Both directions, with the cryptography hand-rolled. Opening a
signed document reports what each signature actually proves — which bytes it
covers, whether those bytes still hash to what was signed, whether the
signature was made by the key in the signer's certificate, how far the
certificate chain reaches toward an anchor the *caller* supplied, and what
later revisions changed measured against the signature's own `/DocMDP`.
`DocumentEditor` produces signatures of its own on an incremental save, with
the private key held by a caller-supplied callback so key material never
enters the engine. One layer down, `tinker-pdf-crypto` signs with a key the
caller does hand it: `RsaPrivateKey`, RSASSA-PKCS1-v1_5 and RSASSA-PSS over
any digest but SHA-1 the caller names, on a constant-time path
(`docs/design/signing.md`), and `tinker-pdf-pki` writes the
`RSASSA-PSS-params` a PSS signature is read by (`pss::encode`); no
`SignedData` is built around them yet.

Every primitive is the project's own: DER, X.509 and CMS in the
`tinker-pdf-pki` leaf crate, and big-integer arithmetic, RSASSA-PKCS1-v1_5,
RSASSA-PSS, ECDSA and DSA in `tinker-pdf-crypto` beside the ciphers
([encryption](encryption.md)).

Reading and checking are in every build. Making a signature, a timestamp or the store that
they are checked by is behind the feature `signing`, on by default
([architecture](../architecture.md), *What a build leaves out*).

**There is no boolean.** A verdict answers four questions separately, because
they come apart in practice: a signature can *verify* over bytes the document
no longer *has*, and no single flag can say that.

## What it does

**Finding them.** `Document::signatures()` walks two roots. 12.7.4.5 says a
signature is the `/V` of a `/FT /Sig` field, but some signatures are reachable
only through the catalog's `/Perms` (12.8.4). Each entry records which root
found it, because a `/UR3` usage-rights signature grants a reader capabilities
and makes no claim about the document's content.

**Coverage, classified rather than reported.** `/ByteRange` is four numbers a
producer wrote. Every span is checked against the file it claims to describe:
`WholeFile`, `Revision` for a signature a later incremental update was layered
on (7.5.6), or `Suspicious` with the reason named — a range past the end of
the file, spans that overlap, a gap that lands somewhere that is not a
hexadecimal string, or a signature that is not read whole because the
document's signatures say too much.

`/Contents` is read from the gap between the spans rather than from the object
model. That is the only reading that can disagree with a lying `/ByteRange` —
and in an encrypted document the object model returns a *decrypted* string
where a signature covers the bytes as stored. A gap that is not a hexadecimal
string yields no contents, so no CMS reaches a parser: reading a CMS the
coverage classifier will not vouch for would be a verdict about the wrong
bytes.

**CMS and certificates.** `tinker-pdf-pki` reads RFC 5652 `SignedData`: both
`SignerIdentifier` shapes, signed and unsigned attributes, `contentType`,
`messageDigest`, `signingTime`, ESS `signingCertificate` and
`signingCertificateV2`, and RFC 3161 timestamp tokens — whose `TSTInfo`
`tinker_pdf_pki::tsp` reads — and, for an RSASSA-PSS signer or certificate,
the `RSASSA-PSS-params` that say how to verify it. RFC 5652
§5.4's re-encoding (the stored `[0] IMPLICIT` tag replaced by `SET OF` before
digesting) lives in one function and is **adjudicated by data**: the CMS
census (`crates/tinker-pdf/tests/cms_census.rs`) verifies real signatures from
several producers with the substitution and asserts that none verifies
without it.

**The digests** a document, a signature or a timestamp may be over are SHA-1,
reported as weak, the whole of SHA-2 — SHA-224, SHA-256, SHA-384, SHA-512,
SHA-512/224 and SHA-512/256 — and ISO/TS 32001's: SHA3-256, SHA3-384, SHA3-512
and SHAKE256 with 64 octets of output. Each is read under the identifiers its
RFC gives it for the digest alone and together with RSASSA-PKCS1-v1_5 and ECDSA
(RFC 5754, 5758, 9688 and 8702), and RSASSA-PSS names it in its parameters, but
for SHAKE256, whose identifier says the digest, the mask generation function,
which is SHAKE256 itself, and the salt. DSA has the identifiers of RFC 3279 and
5758 and of NIST's register, for SHA-1 and for SHA-224 to SHA-512 and SHA-3.
`DigestAlgorithm` has them all, so a caller can ask `Signature::digest` for any,
and a `Signer` can be handed any.

**DSA is read for the signatures that were made with it**, and nothing signs
with it: `tinker_pdf_crypto::dsa` verifies (FIPS 186-4 §4.7) under primes of 512
to 4 096 bits, ISO 32000-1's Table 257 stopping there too, and subgroups of 160,
224 and 256. A DSA key comes with the group it is in, and before a signature is
looked at the group is checked to be one: `q` divides `p - 1`, and the generator
and the key are of order `q`. Under a generator of 1 anybody could sign. A signer's
key whose prime is under 2 048 bits, or whose subgroup is of 160, verifies with
`Weakness::ShortDsaKey`, as an RSA one under 2 048 does with `ShortRsaKey`: NIST
SP 800-131A has both lines, and past them the old signatures and no new ones.

A certificate may leave the group out, and then it is its issuer's (RFC 3279
§2.3.2). **It is taken from the certificate the trust is taken from**: one rule
says who issued a certificate — somebody the caller trusts, by name, before
anybody the message carries — and both the chain and the group go by it. Whoever
may name a key's group knows a private key for it, and can compute a second key
under which the issuer's real signature over the certificate still verifies; so
a group believed from any certificate with the issuer's name is a forgery
accepted under a trusted chain. A signer's certificate that is itself what the
caller trusts vouches for no issuer, and leaves such a key with no group.

`SignedData` is read as BER, which RFC 5652 §5.1 permits and real producers
write — Acrobat Distiller, Adobe LiveCycle and LibreOffice all emit indefinite
lengths. The scan **walks** to the end-of-contents pair rather than searching
for `00 00`, because those two bytes occur constantly inside real content and
searching for them produces a different well-formed reading of the same
bytes. `signedAttrs` is held to DER regardless, because that is what gets
digested.

**`GeneralNames` are decoded** (RFC 5280 §4.2.1.6), wherever a certificate or
an attribute names something other than by distinguished name: the
`subjectAltName` and `issuerAltName` extensions, `authorityKeyIdentifier`'s
`authorityCertIssuer`, and an ESS `signingCertificateV2`'s `issuerSerial`,
which `IssuerSerial::identifies` holds to the certificate it names. Six of
the nine alternatives decode — mailbox, DNS name and URI held to ASCII, the
address held to four or sixteen octets, the registered OID, and the directory
name, whose `[4]` is explicit because `Name` is a `CHOICE` — and `otherName`
decodes as far as its type and its value's encoding; `x400Address` and
`ediPartyName` are carried. Each is read on request, so a name this build
cannot read refuses that accessor rather than the certificate.

**The verdict.** `Document::verify_signatures(&anchors, at)` returns one
`Verdict` per signature: the coverage, whether the CMS could be read, whether
the `messageDigest` equals a digest recomputed over the covered bytes, whether
the signature verifies against the signer's key, how far the chain reached,
and the weaknesses accepted along the way. Every check that did not run says
*why* rather than reporting a failure — "we did not look" and "we looked and
it was wrong" are the two answers a caller must never confuse.

**What signatures share is done once.** Any number of dictionaries may name one
range of the file, or one CMS. A range is digested once under an algorithm, and
what ranges begin with once for them all, so a document that was signed again and
again is gone through once however many its signatures are; and a CMS over one
range is verified once. What is left is bounded by the length of the file:
`verdict::MAX_SIGNATURE_WORK_MULTIPLE` bytes digested for each byte of it, a
verification under a public key counting as 16 KiB. No signature that has its own
bytes in the file comes to that; past it a check is
`NotChecked(TooMuchToVerify)`, the signatures that cover the least of the file
having been verified first.

**Timestamps are validated.** Every RFC 3161 token in a signer's unsigned
attributes gets a `TimestampVerdict` in `Verdict::timestamps`, asking the same
separate questions a signature gets and two of its own: whether the
`messageImprint` is the digest of the signature octets it countersigns (RFC
3161 Appendix A); whether the authority's key signed this `TSTInfo` — the
signature verifies *and* its `messageDigest` is the `TSTInfo`'s own, which is
what catches a time rewritten after stamping, and a token whose signed
attributes carry no `messageDigest` at all has signed no `TSTInfo` and reads
`NotChecked(NoMessageDigest)`; whether the authority's
certificate is `Fit` — `id-kp-timeStamping` as its only extended key usage,
critical (§2.3), and named by the token's ESS `signingCertificate` or
`signingCertificateV2` (§2.4.1, RFC 5816); and how far its chain reaches,
judged at the token's own `genTime`, which is the token's claim rather than a
clock. `genTime` is read with RFC 3161's fractional seconds; the `tsa` hint is
a `GeneralName`. A timestamp's verdict never changes its signature's — a bad
token is a token that proves nothing, not a signature that does.

A signer with **no signed attributes** is checked rather than refused. RFC
5652 §5.4 then puts the signature over the content's own digest — for a
detached signature, the digest of the covered bytes — so there is no
`messageDigest` to compare and questions 2 and 3 are one question: a signature
that verifies answers both, and the digest reads `Matches`; one that does not
cannot say whether the bytes changed or the signature was never theirs, and
the digest stays `NotChecked(NoSignedAttributes)` rather than borrowing the
signature's answer. Signed attributes *without* a `messageDigest` are another
shape, which RFC 5652 §5.3 forbids: the signature is over attributes that
name no content, so it may verify and still bind nothing, and the digest
reads `NotChecked(NoMessageDigest)`.

**`adbe.pkcs7.sha1`** (12.8.3.3.1), the legacy subfilter ISO 32000-2
deprecates, is verified too. Its `SignedData` *encapsulates* the SHA-1 of the
covered bytes rather than standing detached from them, so the document digest
is two links where a detached signature has one: the twenty octets the message
carries must be the covered bytes' SHA-1, and the signer's `messageDigest`
must be the digest of those twenty octets under the signer's own algorithm. A
reader that checked only the first would accept a document and its
encapsulated digest replaced together — the signature over the attributes
still verifies. Every such verdict carries `Weakness::Sha1Digest`, because the
subfilter fixes the document digest at SHA-1, and a message under it that is
detached is `NotChecked(ContentNotEncapsulated)` — even where it has no signed
attributes and its signature verifies over the covered bytes, because that is
not the shape the subfilter names. Signed attributes with no `messageDigest`
are `NotChecked(NoMessageDigest)` here too: the message then carries the right
digest and nothing signs it.

**Modification detection.** `Signature::modifications()` lists every object a revision
after the signed bytes added, wrote again or took away, classifies it, and marks it
against the signature's `/DocMDP` level (12.8.2.2) and `/FieldMDP` field lock
(12.8.2.4), as it was made with them. A certification that states no level is of Table
254's default, 2. It compares **cross-reference entries** rather than object values:
7.5.6 says an update writes a new entry for exactly the objects it changed, so a
differing entry is a changed object. The streams a save stores objects in are not
listed, and what lies in one that was written again is; a trailer that names another
catalog has changed the catalog. What an object is is asked of the signed revision as
well as of the whole file, and where they do not agree it is `Other`, which no level
permits, so a later revision cannot excuse a change by having a field draw what it
changed. An annotation is what a page's `/Annots` leads to, whether it says so or not
and over however many objects (`what_a_page_leads_to_as_an_annotation_is_one`). What a
field or an annotation is drawn as is of it, with the images and the fonts that a later
revision added for that. An object that was written again as it was changes nothing.

What is added for signatures to be validated by is no change of the document, whatever
the level and the lock (ISO 32000-2 Table 236, as an approved erratum has it): a document
security store and what it has are `Touched::ValidationData`, a catalog that gains one
with them, and the field of a document timestamp and the lists that gain it are permitted
where nothing else of them moved
(`a_security_store_added_later_is_no_change_at_any_level`,
`a_document_timestamp_is_no_change_at_any_level`). A store that loses something, a
timestamp whose widget shows or does something, and an object that the signed revision
names and did not have are changes like any other
(`a_store_that_loses_something_or_hides_something_is_a_change`).

A page made of a page template (12.7.6), which levels 2 and 3 permit, is
`Touched::TemplateInstance`: one whose `/TemplateInstantiated` names a template of the
signed revision and that is drawn as that is, by the same content and resources and in the
same boxes, with its copies of the template's annotations and the tree of the pages that it
is put in, where every page that there was is in it still, in its place and reading as it
did (`a_page_made_of_a_template_is_permitted_at_levels_two_and_three`). A page that says so
and is another, and one of a template that was not signed, is a page that was added
(`a_page_that_only_says_that_it_is_of_a_template_is_added`).

**Usage rights.** A signature that the catalog's `/Perms` names as `/UR3`, or
as `/UR`, the entry before it, lets programs do more with the document than
they do for any (12.8.4). `Signature::usage_rights` has what it grants, as the
parameters of its `/UR` transform say it (12.8.2.3 Table 255), and is `None`
for every other signature. `UsageRights::granted` lists the rights, each a
`UsageRight` called by the entry that names it and its name there. `FullSave` is
among them where another implies it: in a document that has a `/UR3`, one that
lets the annotations be changed does; in one that has none, and where `/P`
restricts the document to what is granted, any does that lets the document be
changed; the right to sign never does. The four names that PDF 1.6 added count
under `/UR3` alone, a version other than 2.2 grants nothing, and what stands in
the place of a right and is none is named in `UsageRights::ignored`.

That is what the dictionary says, and no more is made of it. Whether the
signature holds is asked of its verdict, as of any other's; who may grant a
right is for the caller to say, by the anchors it trusts; and no call of this
engine asks for a right. A change that none of the rights is to ends them, so
`Signature::modifications` holds what came after to them: a field that is filled
in takes `/Form /FillIn` or `/Import`, one that is added `/Add`, a signature in
a field that is there `/Signature /Modify`, a comment that is changed
`/Annots /Modify` or `/Import`, and a page made of a template, with the fields on it,
`/Form /SpawnTemplate`. Changing an embedded file is reported as not permitted whatever
is granted, because what it writes, the tree of the names, says other things as well.

**Writing.** `DocumentEditor::save_signed` reserves the `/Contents` gap,
finishes the file, patches `/ByteRange` to describe what it finished, digests
the covered spans and hands the digest to a `Signer` that returns finished CMS
bytes. It can certify the document at any of 12.8.2.2's three levels and lock
fields per 12.8.2.4; a certifying save writes the catalog's `/Perms /DocMDP`
(12.8.4). The writer and the reader share one `digest_spans`, so what is
signed and what is checked cannot drift. What the request says in words — its
reason, place, name and contact, the date, and the names of the fields it locks
— is written as text strings (7.9.2.2), and in an encrypted document sealed as
every other string there is: 7.6.2 leaves a signature's `/Contents` in the
clear, and nothing else of its dictionary.

**A signing is a save**, and leaves the editor as every other save does: the
field it writes, its look, the flags of the form and the entry of `/Perms` are
in the file alone. A plain save after it is the one it would have been before it
(`a_signing_leaves_the_editor_as_it_was`), and no journal has an entry of it
(`the_journal_is_inspected_and_snapshots_keep_it`). So a signature that was
refused, because the signer declines or its answer has no room in the
reservation, can be asked for again
(`a_signature_that_was_refused_can_be_asked_for_again`), and one editor that is
asked for two makes two files, each signed once. A second signature over the
first is made by an editor of the file that was signed. A field that the
document has a signature in is refused (`SignError::FieldAlreadySigned`).

**A document timestamp.** `DocumentEditor::save_timestamped` adds ISO 32000-2
12.8.5's `/Type /DocTimeStamp` with `/SubFilter /ETSI.RFC3161`, through the
same reservation, layout and patching as a signature, so it covers every byte
but its own `/Contents` — every signature already in the file included, which
is what one is for. It leaves the editor as a signing does, so a signature is
stamped by an editor of the file that has it. The engine performs no I/O and
cannot ask an authority anything, so a `Timestamper` the host implements does:
it is handed the digest of the covered bytes and returns the RFC 3161 token,
which goes into `/Contents` as it is. The dictionary carries none of a signer's
claims — no `/M`, `/Name` or `/Reason`; the time is the authority's. A
timestamp is never drawn (`SignError::VisibleTimestamp`). Reading one, the
verdict's four answers describe the token — the imprint against the covered
bytes, the authority's signature over its `TSTInfo`, its chain at `genTime` —
and the token's own `TimestampVerdict`, with its time and its certificate's
fitness, rides in `timestamps`; `Verdict::is_trusted` requires that one too.

**Long-term validation material.** `DocumentEditor::add_validation_data`
writes ISO 32000-2 12.8.4.3's document security store from bytes the host
gathered — certificates, CRLs and OCSP responses, as DER — into the catalog's
`/DSS`: `/Certs`, `/CRLs` and `/OCSPs` arrays of streams, and a `/VRI` entry
for each signature named, keyed by `Signature::validation_key` (the SHA-1 of
its `/Contents` as uppercase hexadecimal, ETSI EN 319 142-1 §5.4.2.2) and
listing exactly that material, with `/TU` where the host says when it gathered
it. It is an ordinary edit saved incrementally, so it lands after every
signature's `/ByteRange` and breaks none of them, and a later document
timestamp covers it. A store already there is extended rather than replaced,
and a stream whose bytes are already listed is not written twice. A document
below 2.0 gains the `/ESIC` developer extension a 1.7 file declares the store
with, unless it has one ([document model](document-model.md), *Developer
extensions*). `Document::security_store` reads one back — as references to its
streams, by the attachments precedent, so listing a store costs nothing like
decoding it — and names what it skipped: a member that is not a stream, an
entry that is not an array, a `/VRI` or a `/DSS` that is not a dictionary, a
`/TU` that is not a date, each a `SecurityStoreWarning`, as a store that lists
more than is read is. Nothing parses a CRL or an OCSP response, and the verdict
does not consult the store: whether revocation data is fresh is a question with a
clock in it.

**A visible seal.** `SigningTarget::NewVisibleField { name, page, rect,
appearance }` adds a signature field whose widget draws: a normal appearance
built by `appearance::signature`, beside the synthesis every other annotation
appearance comes from, showing who signed, when, why and where — taken from
the request's own `name`, `signed_at`, `reason` and `location`, so the seal
cannot say something the signature dictionary does not. The date is written as
a person reads it, in the zone `/M` states. The text is Helvetica in
`WinAnsiEncoding`
carried in the appearance's own resources; a character above the single-byte
range is drawn as `?` and named against the widget as
`FieldCharacterUnrepresentable`, the rule a filled field's value follows. The
seal is an object of the same incremental update as the signature, so the
`/ByteRange` covers it: changing what it draws afterwards is a modification
the signature detects. The page, the rectangle and the image are checked
before anything is written (`SignError::NoSuchPage`, `RectUnusable`,
`ImageUnusable`), and so is `signed_at`, seal or none: a time with a field a
date has no digits for (7.9.4), such as a thirteenth month, is
`DateUnusable`. An invisible field has a zero `/Rect` and `/F 132`, which is
Print and Locked.

**How a seal is laid out** is for the caller to say, by the
`SignatureAppearance` it passes. `lines` are what is written, a line for each
and in that order: the four above unless it says otherwise, and the request's
`contact` where it asks for that. With `labels` each says what it is, as in
`Reason: I agree`. `image`, a `SignatureImage` (a JPEG placed as it is, or
eight-bit grey or RGB samples), stands to the left of the text, or where
`image_place` has it: to the right, above, below, or behind. With `large_name`
and no image the signer's name stands there, as large as it fits. `logo` is a
second image, behind all the rest unless `logo_place` has it at a side. The box
is shared out from its sides: a quarter for the logo, then two fifths of the
width or half of the height for the image, each drawn as large as its part
holds it with its aspect ratio kept, and the rest for the text, which is set at
the largest size up to twelve points that holds all of it. What nothing is
written beside has the whole box. `layered` makes the look of the layers that
viewers before Acrobat 6 look for, a form `FRM` that draws a blank `n0` and
the look itself as `n2`: it is drawn the same, and no viewer needs it that
draws what a page says.

**Clearing a signature.** `signature::clear(&mut editor, field)` takes the
signature out of a signature field, which is a place to sign again
(12.7.4.5). Its value goes, with what shows it: a widget that is seen is drawn
as an empty box, with the ground and the border it states. What the catalog's
`/Perms` has of it goes too, and once no signature is left the form no longer
says that a rewrite would break one (12.7.2 Table 219, bit 2). It is an edit
for an incremental save, so the revision that was signed keeps its bytes, and
the signature verifies in it as it did.

It is refused where another signature of the document does not permit it, by the
rule `Signature::modifications` reports by: one that certifies the document at
level 1 (`ClearSignatureError::Certified`), and one that locks the field
(`Locked`), each named by its field. Levels 2 and 3 permit signing, and Table 255
counts putting a signature into a field and clearing one as one thing. What the
signature says for itself ends with it, so its own lock is not asked. That it is
the document's certification is: what `/Perms` names is to be enforced (12.8.4
Table 258), so `clear` refuses it at every level, and
`signature::clear_certification` is the call for whoever may take the
certification away. A signature that a later one was made over is cleared as any
other is: the later one still verifies over its own revision and lists the
change, and `ClearedSignature::covered_by` names it. A reset of the form
(12.7.5.3) takes signatures out in the same way, and asks none of this.

## API

```rust
let document = Document::open(bytes)?;

for signature in document.signatures() {
    signature.coverage;                 // WholeFile | Revision | Suspicious
    signature.field;                    // the field's qualified name, if any
    signature.anchor;                   // which root found it
    signature.certification;            // /DocMDP, if it certifies
    signature.usage_rights;             // what a /UR3 grants, if it is one
    signature.cms();                    // the DER, with the reservation trimmed
    signature.digest(&document, alg);   // over the covered spans
    signature.modifications(&document); // what came after, classified
}

let mut anchors = TrustAnchors::new();
anchors.add(root_certificate_der)?;     // the caller says what it trusts
for verdict in document.verify_signatures(&anchors, Some(now)) {
    verdict.document_digest;            // Matches | Differs | NotChecked(why)
    verdict.signature;                  // Verified | Failed | NotChecked(why)
    verdict.chain;                      // AnchoredTo | SelfSigned | Incomplete | …
    verdict.weaknesses;                 // SHA-1, short keys, coverage
    for stamp in &verdict.timestamps {  // RFC 3161 tokens, each its own verdict
        stamp.time;                     // genTime, the authority's claim
        stamp.imprint;                  // over what it stamps
        stamp.authority_certificate;    // Fit | NotForTimestamping | NotBound | …
        stamp.is_trusted();
    }
}
```

Signing takes a `Signer` the host implements — two calls, `digest_algorithm`
and `sign(&[u8]) -> Result<Vec<u8>, SignRefused>` — and a `SigningRequest`
naming where the signature goes, how much space to reserve, and what to
certify. Where it goes is a `SigningTarget`: an existing empty field, a new
invisible one, or a new visible one on a page and in a `Rect` with a
`SignatureAppearance` (`new()` for text alone, `with_image(SignatureImage)`
for a picture beside it, and its fields for the rest). `SigningTarget`,
`SignatureAppearance` and `SignError` are `#[non_exhaustive]`, and
`SigningTarget` is not `Eq`, since the rectangle is four `f64`s.

```rust
let mut request = SigningRequest::new(
    SigningTarget::NewVisibleField {
        name: "Seal".into(),
        page: 0,
        rect: Rect { x0: 300.0, y0: 100.0, x1: 540.0, y1: 180.0 },
        appearance: SignatureAppearance::with_image(SignatureImage::Jpeg(logo)),
    },
    &signer,
);
request.name = Some("Ada Lovelace".into());
request.reason = Some("I approve this document".into());
request.signed_at = Some(date); // supplied, never read from a clock
let signed = document.editor().save_signed(&options, &request)?;

// Another over that one, by an editor of the file that has it.
let witnessed = Document::open(signed)?.editor().save_signed(&options, &witness)?;
```

Clearing one is an edit, saved behind what was signed:

```rust
let mut editor = Document::open(signed)?.editor();
let cleared = signature::clear(&mut editor, "Seal")?; // or which signature is against it
cleared.covered_by;                                   // who signed over it
let unsigned = editor.save(&incremental);
```

A document timestamp takes a `Timestamper` — `digest_algorithm` and
`timestamp(&[u8]) -> Result<Vec<u8>, SignRefused>`, the token over the digest
— and a `TimestampRequest` (`#[non_exhaustive]`, built with `new` and its
16 KiB reservation adjusted in place):

```rust
let request = TimestampRequest::new(
    SigningTarget::NewInvisibleField { name: "DocumentTimestamp".into() },
    &authority, // the host's: it posts a TimeStampReq, the engine does not
);
let stamped = Document::open(signed)?.editor().save_timestamped(&options, &request)?;
```

Long-term validation material is a `ValidationData` (`#[non_exhaustive]`,
built with `new`) of DER the host fetched, and comes back as a
`SecurityStore` of stream references:

```rust
let mut data = ValidationData::new();
data.crls = vec![crl_der];                    // fetched by the host
data.ocsp_responses = vec![ocsp_der];
data.signatures = vec![signature.contents.clone()];
let mut editor = document.editor();
editor.add_validation_data(&data);            // false only without a catalog
let saved = editor.save(&incremental);

let store = Document::open(saved)?.security_store().expect("a /DSS");
let entry = store.entry_for(&signature);      // its /VRI entry
let crl = document.cos().stream_decoded(store.crls[0]);
```

## Refused by name

| What | Typed variant | Why (one line) | See |
| --- | --- | --- | --- |
| Signing a document with a key the engine holds | none offered — `Signer` returns finished CMS | `tinker-pdf-crypto` signs RSASSA-PKCS1-v1_5 and RSASSA-PSS with an RSA key handed to it as its numbers, blinded and fault-checked on the constant-time path, but no key import or CMS `SignedData` is built on it yet, and key generation is a roadmap row too | [ROADMAP](../ROADMAP.md) SG-01…SG-09, SG-23 |
| A bundled root store | `Chain::NoAnchors` when the caller supplies none | which certificates to trust is a policy, and a library that ships one has made the caller's decision for them; trust lists the host supplies are a roadmap row | [ROADMAP](../ROADMAP.md) SG-14 |
| Deciding whether a certificate is expired, unasked | validity reported; judged only against a caller-supplied instant | ruling 4 bans a clock, and "expired" is a claim about *now* — a library that invents one answers differently on different days | [rulings](../rulings.md) ruling 4 |
| CRL and OCSP fetching | embedded revocation data surfaced, not evaluated | the engine performs no I/O, so fetching stays the host's; parsing and evaluating what the host supplies is a roadmap row | [ROADMAP](../ROADMAP.md) SG-10 |
| An elliptic curve that is none of P-256, P-384 and Brainpool's P256r1, P384r1 and P512r1 | `Unchecked::UnsupportedKey`, naming the curve's OID | each curve needs its own constants and its own vectors; P-521 and EdDSA are roadmap rows | RFC 5480 §2.1.1, RFC 5639 §4.1; [ROADMAP](../ROADMAP.md) SG-02, SG-03 |
| An RSA modulus wider than 16 384 bits | `Unchecked::UnsupportedKey`, naming the limit | a verification costs with the square of a number the document chose, so the widest key's cost is a stated bound, and a wider key is refused before any arithmetic. Beside a modulus of more than 4 096 bits a public exponent has at most 256 (FIPS 186-4 B.3.1), or the cost would grow with the cube | `MAX_RSA_MODULUS_BITS`, `crates/tinker-pdf-crypto/src/rsa.rs` |
| RSASSA-PKCS1-v1_5 over SHAKE256 | `Unchecked::UnsupportedAlgorithm` | no standard gives SHAKE256 a `DigestInfo`; it signs by RSASSA-PSS and ECDSA | RFC 8702 §3.2 |
| A DSA key whose prime is wider than 4 096 bits, whose group is not one, or whose group no certificate at hand says | `Unchecked::UnsupportedKey`, saying which | the widest prime is a stated cost, ISO 32000-1's own; the group is the certificate's to state and is checked before it is used; and RFC 3279 §2.3.2 has a certificate rejected whose parameters are neither in it nor its issuer's to give | `MAX_DSA_PRIME_BITS`, `crates/tinker-pdf-crypto/src/dsa.rs` |
| A compressed elliptic-curve point | `Unchecked::UnsupportedKey`, naming the form octet | recovering `y` means a square root in the field and guessing its sign, which would produce a different key half the time | SEC 1 §2.3.3; [ROADMAP](../ROADMAP.md) SG-02 |
| What the signatures of a document say past 256 MiB: the gaps their `/ByteRange`s leave, their texts and names, and the fields they lock | `CoverageDefect::Unread`, and no contents to verify | any number of signatures may state one gap or name one text, and each has a copy | [rulings](../rulings.md) ruling 1 |
| What verifying a document's signatures takes past 64 bytes digested for each byte of its file, a verification under a public key counting as 16 KiB | `Unchecked::TooMuchToVerify`, as the answer of each check there was nothing left for | any number of signatures may each cover nearly all of a file and end in a place of its own | `MAX_SIGNATURE_WORK_MULTIPLE`, `crates/tinker-pdf/src/verdict.rs` |
| What a security store lists past 256 MiB of references | read as empty; `SecurityStoreWarning::Truncated` | any number of `/VRI` entries may name one array of streams, and each has a copy | [rulings](../rulings.md) ruling 1 |
| An indefinite length inside `signedAttrs` | `CmsError::IndefiniteSignedAttributes` | RFC 5652 §5.4 requires those bytes to be DER and they are what gets digested; BER is read everywhere else in a `SignedData`, and only here is it refused | RFC 5652 §5.4 |

## Verified

**Published vectors gate the arithmetic**, as they gate every other primitive
in this tree ([encryption](encryption.md)): NIST CAVP `SigVer15` for RSA
(valid vectors and vectors that must be refused, moduli of 1 024 to 4 096 bits
crossed with SHA-1/224/256/384/512, forged paddings among them), CAVP
`SigVerPSS` for RSASSA-PSS (NIST's five negative kinds), CAVP ECDSA `SigVer`
and `PKV` for P-256 and P-384 (all in `tinker-pdf-crypto/tests/data/cavp/`),
RSA Laboratories' PSS signatures from `pss-vect.txt` with four spoilings each,
and RFC 6979's. Moduli of up to 16 384 bits verify too, held to Wycheproof's
vectors for an 8 192-bit key and to signatures OpenSSL made under keys of
4 097, 8 192 and 16 384 bits (`tinker-pdf-crypto/tests/rsa_wide.rs`). CAVP's exponents are all large, so it never tests the
low-exponent forgery; hand-built negatives cover it by choosing a modulus that
makes the verifier recover any chosen block without a private key. Signatures
over SHA-3 and SHAKE256 are held to Wycheproof's vectors, for RSASSA-PKCS1-v1_5
and RSASSA-PSS (`tinker-pdf-crypto/tests/sha3.rs`) and for ECDSA through the DER
a signature arrives in (`tinker-pdf-pki/tests/wycheproof.rs`). DSA is held to
CAVP's `SigVer` (`tinker-pdf-crypto/tests/dsa.rs`), all four pairs of sizes with
SHA-1 and SHA-224 to SHA-512, valid signatures and ones with the message, the
key, `r` or `s` changed, and through the DER to Wycheproof's; and its key is read
as RFC 5280's Appendix C.3 prints it. Four more
PSS signatures, which no published set has, are OpenSSL's: an MGF1 hash other
than the message hash — SHA-256 under MGF1-SHA-1 among them — each verified
under its own parameters and refused when unmasked with the message hash
(`tinker-pdf-crypto/tests/data/openssl/pss-mgf1.txt`).

**Signing is held to published signatures**, never to the verifier agreeing
with it (`tinker-pdf-crypto/tests/rsa_sign.rs`): every signature of NIST CAVP's
`SigGen15` files — ten for each SHA-2 digest, SHA-512/224 and SHA-512/256
among them, under a 2048- and a 3072-bit key whose primes the test recovers
from `n`, `e` and `d` — and every SHA-2 signature of Wycheproof's five
RSASSA-PKCS1-v1_5 generation files, 1 024 to 4 096 bits, the acceptable ones
with leading zero octets among them, is made by `RsaPrivateKey` from its
message and compared octet for octet; their SHA-1 groups are refused by name.
CAVP's `SigVer15` positives are reproduced the same way under their own keys.
RSASSA-PSS makes every signature of CAVP's `SigGenPSS` files with the salt
each prints — fifteen to sixty-two octets for SHA-224 to SHA-512, the empty
salt for SHA-512/224 and SHA-512/256 — and RSA Laboratories' sixty in
`pss-vect.txt`, whose 1 025- to 1 031-bit keys put the first octet of the
encoding partly outside it. The `RSASSA-PSS-params` a signer writes reads
back as written for every pair of the digests the CMS reader names, and RFC
4055's own SHA-256 parameter set is written octet for octet.

**The corpus adjudicates the parts it can.** Three `#[ignore]`d suites read the
fetched corpora: the census in `crates/tinker-pdf/tests/signatures.rs`
classifies every signature's coverage, `cms_census.rs` parses every CMS blob
and holds RFC 5652 §5.4 to real signatures, and `verdicts.rs` gives every
corpus signature a verdict. Corpus certificates are held to values OpenSSL
produced and this repository committed
(`tests/signature_support/certificates.tsv`, read by `tests/certificates.rs`)
— serial octets, validity window, SubjectPublicKeyInfo digest and both common
names.

**Algorithms no corpus document uses** are each held to a whole document in
`crates/tinker-pdf/tests/signature_algorithms.rs`: one document, laid out by
the test and never by a writer, with the CMS OpenSSL made over its bytes
(`tests/signature_support/algorithms/`). Each verifies and anchors to its root,
and is not trusted with a byte of the page changed, a bit of the signature
flipped, or another root. An RSA signer of 16 384 bits under an issuer of 8 192
is one, and the same signer with a wider modulus is named and never used. Six
more are over SHA3-256, SHA3-384, SHAKE256 and SHA-512/256, by
RSASSA-PKCS1-v1_5, RSASSA-PSS and ECDSA, under roots that sign with SHA-3 and
with SHA-224; four of the six have a `SignedData` the script wrote round
OpenSSL's signature, because OpenSSL 3.0.13 has no identifier to write there.
Four are DSA's: 1 024 bits with SHA-1 under a DSA root; 2 048 with a subgroup of
160, which is short for that and not for its prime; 3 072 with SHA-256 under an
ECDSA root; and a key whose certificate leaves its group to its issuer's. Beside
that one stands a forgery made as the paragraph on DSA above says, which
verifies where nobody is trusted and `Failed` where the root is
(`a_group_is_taken_from_nobody_but_the_issuer_who_is_trusted`).

**ECDSA** is wired against published vectors — on P-256 and P-384 the curve
arithmetic is NIST CAVP's, and on Brainpool's P256r1, P384r1 and P512r1
Wycheproof's (`tinker-pdf-pki/tests/wycheproof.rs`), their parameters held to
RFC 5639 by being made again from the two seeds it prints for each
(`the_brainpool_curves_are_what_their_seeds_make`, `ecdsa.rs`), with a document
OpenSSL signed on each — and two committed fixtures (`tests/signature_support/ecdsa-p256.pdf`
and `-p384.pdf`, built by `ecdsa-fixtures.py` and OpenSSL 3.5.5) carry the CMS,
the certificates and the signature value that a second implementation
produced. `tests/ecdsa_verdict.rs` takes them from the `/ByteRange` to an
anchored chain and, for every way it spoils the file, insists the answer is not
`Verified`. The one link only this repository vouches for is the `/ByteRange`
spans, because the generator and the reader are the same reading of 12.8.1 —
the fixtures' own README says so, and `tests/ecdsa_verdict.rs` says it again at
the top.

**RSASSA-PSS** is wired against the two published vector sets above and one
fixture OpenSSL 3.0.13 built (`tests/signature_support/rsa-pss.pdf`): a
PSS-signed CMS whose signer key is an `id-RSASSA-PSS` key restricted to
SHA-256 and a salt of at least 32, under a root that signs certificates with
PSS too. `tinker_pdf_pki::pss::parameters` reads RFC 4055 §3.1's
`RSASSA-PSS-params` — every field defaulted, explicit tags, MGF1 the only mask
generator, `trailerFieldBC` the only trailer — and the verifier takes the hash,
the mask hash and the salt length from them and never from the recovered
block. RFC 4056 §3's key restrictions are enforced: a signature with a salt
shorter than its key permits is `Failed` even where the arithmetic would
accept it. So is RFC 4055 §1.2's restriction of the key itself: an
`id-RSASSA-PSS` key made no PKCS#1 v1.5 signature, so one is `Failed` as a
signer's and `Broken` as a chain link's, and the sealing writer encrypts
nothing to it. `tests/signature_shapes.rs` takes the fixture to an anchored
chain over a PSS link and refuses its spoiled variants. Two of
EMSA-PSS-VERIFY's checks — the bits above `emBits` and the `0xbc` trailer —
are reached by no published vector, because a signer cannot produce a block
that breaks either while keeping `H` right; a block recovered from RSA
Laboratories' own 1 026-bit example and then spoiled holds them up
(`a_block_a_signer_could_not_have_written_is_refused_even_where_h_matches`).

**A signature this engine writes, verified by this engine.**
`crates/tinker-pdf/tests/visible_signature.rs` signs for real: a throwaway
2048-bit RSA key and self-signed certificate OpenSSL generated
(`tests/signature_support/README.md`), a CMS `SignedData` the test assembles,
and the private exponent applied with `tinker_pdf_crypto::bignum`. Over a
document carrying a drawn seal the verdict is `WholeFile`, `Matches`,
`Verified` and anchored to that certificate; the seal's object sits inside a
covered span, and flipping one bit of what it draws turns the digest to
`Differs`. Both halves of the arithmetic are this repository's, so the
evidence is the vectors that gate `bignum` and the OpenSSL-made key and
certificate, not a second verifier.

**The seal's picture** is a reviewed-golden surface:
`crates/tinker-pdf/tests/surface_goldens.rs`'s `visible-signature` is a new
visible field's seal — a picture and the request's name, date, reason and
location — rendered with its widget and held byte for byte in both builds,
its text drawn from the test's own face through the document's font
provider, and listed unreviewed until a person reads it against 12.7.4.5 and
12.5.5. Each other layout has a golden of its own in
`tests/goldens/signatures/`, held in the same way by
`tests/signature_appearances.rs`, which also finds what each draws by its
colours, with the image at each of its five places and the logo at each of its
own, and holds it to the shares above; reads what is written back; and draws
every layout with its layers and without, to the same pixels.

**A signature with no signed attributes** is held to one OpenSSL 3.0.13
fixture (`tests/signature_support/no-signed-attributes.pdf`, `cms -sign
-noattr`) and to `tests/signature_shapes.rs`: it verifies and anchors; a
changed byte or a flipped signature bit fails it and leaves the digest
unanswered; and naming SHA-384 in the signer's unsigned `digestAlgorithm`
fails it, because the digest is the signer's to name.

**`adbe.pkcs7.sha1`** is held to two OpenSSL 3.0.13 fixtures
(`tests/signature_support/pkcs7-sha1.pdf` and `pkcs7-sha1-no-attributes.pdf`,
`cms -sign -nodetach` over the covered bytes' SHA-1, the signer digesting with
SHA-256 so that the two digests cannot be confused) and to
`tests/signature_shapes.rs`, the test that matters being a document and its
encapsulated digest replaced together
(`a_document_and_its_encapsulated_digest_replaced_together_are_caught`).

**`GeneralNames`** are held to RFC 5280 Appendix C.2's own `subjectAltName`,
octet for octet, and to a CAdES signature OpenSSL 3.0.13 made
(`tests/signature_support/cades-general-names.pdf`, `cms -sign -cades`): its
signer's certificate carries eight of the nine alternatives, an
`issuerAltName` and an `authorityCertIssuer`, and its `signingCertificateV2`
names that certificate by issuer and serial. `tests/signature_shapes.rs`
reads every one back and checks the `issuerSerial` names the signer and not
the root.

**Timestamps** are held to a real RFC 3161 token. OpenSSL 3.0.13's own TSA
(`openssl ts -reply`) stamped the signature of
`tests/signature_support/signature-timestamp.pdf`, with a certificate whose
only purpose is `timeStamping`, critical, under a root of its own, and the
token was spliced into the signer's unsigned attributes.
`tests/signature_shapes.rs` reads it as OpenSSL printed it, validates it end to
end, and refuses it spoiled: an authority nobody anchored, a token over a
different signature, a flipped bit in the token's signature, a `genTime`
rewritten under an intact signature, an extended key usage made
non-critical, and an ESS hash naming another certificate.

**Document timestamps** are held to two real tokens from the same OpenSSL
TSA. One stamps a document the fixture script laid out
(`tests/signature_support/document-timestamp.pdf`); the other stamps a document
**this engine wrote** — `save_timestamped` over the signed
`no-signed-attributes.pdf`, its digest handed to OpenSSL and the token
committed (`engine-timestamp-token.der`). The writer is deterministic, so the
digest is the same on every run, and `tests/document_timestamp.rs` checks that
first. Over the engine's output the earlier signature reads `Revision` and
still verifies, and the timestamp reads `WholeFile`, `Matches`, `Verified`,
anchored and `Fit`; the strict validator finds nothing the update added.

**The document security store** is held to a CRL and an OCSP response
OpenSSL 3.0.13 issued for the `no-signed-attributes.pdf` signer from the CA
that issued it (`openssl ca -gencrl`, `openssl ocsp -index`), in
`tests/security_store.rs`: the four kinds of material come back byte for byte;
they are filed under the key SHA-1 of the stored `/Contents` gives, written
out a second way; the signature still verifies, over a revision; the
`/ESIC` extension is declared; a second round extends the store and writes
nothing twice; a store built malformed by hand is read leniently with each
skip named; and the strict validator finds nothing the update added.

Fixtures cover what the corpus cannot: a signature over a revision, a merged
field dictionary, both `/Contents` gap conventions, every digest
algorithm, an oversized CMS refused rather than truncated, a signer that
declines, and — the shape the whole design exists for — one byte flipped
inside a signed range, which turns the document digest to `Differs` and leaves
the signature `Verified`. Signatures that share one gap, and `/VRI` entries that
share one array, are read at bounds of a few bytes, where what there is no room
for is told of and nothing of it handed back. What the verdicts take is counted:
fifty dictionaries that name one CMS over one range take what one does, and a
hundred and fifty that each end in a place of their own stop at the cap
(`verdict.rs`, `what_signatures_share_is_digested_and_verified_once` and
`what_there_is_no_work_left_for_is_not_verified`).

**What this cannot establish.** Under ruling 13 nothing outside this
repository checks that a signature this code accepts is acceptable, or that
one it rejects is not. The primitives are gated on published vectors and RFC
5652 §5.4 is checked against real signatures, but the assembly is this engine
agreeing with itself. **A signature everything in-tree accepts may still be
rejected by a real validator.** That is not closed.
