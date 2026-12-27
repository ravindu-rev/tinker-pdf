# Encryption

The standard security handler, both directions: documents encrypted at any
revision from R2 to R6 open, authenticate and decrypt, and documents are
encrypted on save at R6 (AES-256), or, where an old reader is asked for by name,
at R2, R3 or R4. An *incremental* save is the one place the
writer does not choose: it appends into a file whose `/Encrypt` still stands,
so it re-encrypts with that file's own key and methods, whichever of the four
they are ([writing](writing.md)). The public-key handler goes both ways
too: a document sealed to certificates opens with the holder's key, and a
document can be sealed on save to certificates the caller supplies. Every
primitive — MD5, SHA-1, SHA-2, RC4, AES-CBC, and RSA's public-key half — is
the project's own, living in the `tinker-pdf-crypto` leaf
crate (bytes and plain scalars in, bytes and values out, no PDF types on
its surface — ruling 8, [rulings](../rulings.md)), which is what lets it be
fuzzed on its own and gated on published vectors. PDF permissions are
advisory and nothing here pretends otherwise: a document that says printing
is denied is asking, not enforcing.

## What it does

**Reading.** `/Encrypt` and the trailer's `/ID` are flattened to plain
values and handed to the handler. Revisions 2–4 derive the file key by
7.6.4.3.2 Algorithm 2 and check the password against `/U` (7.6.4.4.4
Algorithm 4, 7.6.4.4.5 Algorithm 5), recovering the user password from
`/O` first (7.6.4.4.8 Algorithm 7) so the owner password is always tried
before the user one — a document whose two passwords are equal
authenticates at the higher level. R6 runs the hardened hash of 7.6.4.3.4
Algorithm 2.B and unwraps the file key from `/UE` or `/OE` (7.6.4.3.3
Algorithm 2.A); R5, the withdrawn draft, reads with a warning and a single
SHA-256 in place of the rounds ([pdf20-deltas](../pdf20-deltas.md)). Every
password and hash comparison is constant-time (`constant_time_eq`).

**A password is characters and, before R5, a file is encrypted under bytes.**
Which bytes a character was is the business of the program that made the file,
and the file does not say. A password of ASCII is the same bytes everywhere and
is tried once, and so is any at R5 and R6, which take UTF-8 alone. Another is
tried at most four times, in this order (`PasswordEncoding`): as it was given, in
UTF-8, so that a password which opens a file that way costs what it costs alone;
in PDFDocEncoding, PDF's own encoding of text a byte to a character (7.9.2.2);
and in WinAnsiEncoding and MacRomanEncoding, which Annex D has as those of two
platforms, for the programs that passed on what theirs gave them. An encoding
with no code for one of the characters is passed over, and so is one that comes
to the bytes of an earlier.

**The file key opens a document by itself**
(`Document::authenticate_with_file_key`), whichever handler would have led to
it. The standard handler's document knows its own: before R5 `/U` is a constant
encrypted under it, and from then on `/Perms` has a marker inside, so a wrong key
is `FileKeyError::WrongKey` and not a document of noise. A document of another
handler has nothing to know its key by, and is opened under whatever key of the
right length it is given; that is also how one of a vendor's own handler opens,
where its `/V` and its crypt filters name ciphers this engine has. A file key says
nothing of who holds it, so it gives the user's authority. Embedded files that
have recipients of their own have a key of their own, which it is not.

**Until it is opened, a document tells what it has and not what it says.** Each
text that is encrypted reads as empty, as one that a host cannot decrypt does,
whether it stands in a string or in a stream (7.9.3): so there is a title, a
script, a layer or a checksum to count, and no words that a cipher made of them
(`a_locked_document_reads_the_same_whatever_its_key_is`,
`a_locked_document_tells_what_it_has`). One that the file leaves in the clear is
read all the same, under `/Identity` or a `/Crypt` filter that says so
(`a_text_says_nothing_until_the_document_is_opened`), and so is whatever is no
text, as the pages and their boxes, the names and the numbers. The data of a
stream is handed out as it was encrypted (`stream_decoded()`, `xmp_metadata()`,
`embedded_file_data()`, where the checksum differs), and `Document::readable()`
says that the document wants its password.

An editor has the strings as the file has them, so that an update keeps the texts
of the objects that it writes again, for whoever opens the document later
(`an_edit_of_a_locked_document_keeps_its_texts`). A text that is read through an
editor of such a document, or through a view of one, is its ciphertext.

**A host can bring a security handler of its own.** `/Filter` names whose
handler a document is, and a vendor's own is nothing the engine can have. Where
`OpenOptions::security_handler` is a host's (`SecurityHandler`, a trait like
`ResourceProvider`), it is asked as such a document is opened: once, with the
whole encryption dictionary and the file's identifier as values
(`EncryptionDictionary`), and never for a document of the standard or the
public-key handler. It answers in one of three ways:

- with the file key and the ciphers of the streams, the strings and the embedded
  files (`HostKey`), which is all the engine needs for reading and for sealing an
  update;
- that it decrypts every string and stream itself (`Unlocked::PerObject`), and is
  then handed each, from whichever thread reads it, with the number of its object
  and whether it is a string, a stream or an embedded file;
- with nothing, which leaves the document locked.

What it answers is checked: a key of a length its cipher does not take is
`OpenError::SecurityHandler`, and nothing is decrypted under it. A string or a
stream the host cannot decrypt is read as empty. What is exempt is the engine's to
know all the same: `/Encrypt`, the cross-reference streams and the strings in
object streams never come to a host. A rewrite of such a document is as of any
other's; an update of one that its host decrypts would be in the clear in a file
whose every reader decrypts it, so `check_save` refuses it.

**`Document::encryption()` reports** the handler and its numbers, the length of
the key, the ciphers of the streams, the strings and the embedded files, whether
the metadata is encrypted, `/P` as it is stored, and what opened the document
(`OpenedBy`): the user's or the owner's password and in which encoding, a
recipient's key, the file key, or the host's handler, whose ciphers it then gives
as the host named them. It is answered before anything has opened the document
too. No password and no key is in it, nor is one in what `Debug` prints of a
`FileKey`, whose bytes are wiped when it is dropped; the computed key is handed
out by `Document::file_key()` and by nothing else.

A file of form data that stands encrypted within another has a scheme of its own,
RC4 under a key made of the password alone ([forms](forms.md), *An encrypted FDF
file*).

**AES is constant-time, both ways** ([design](../design/crypto-throughput.md)).
It runs on a sliced core: the state is eight planes of 64-bit words, each
plane one bit of every byte of four blocks, SubBytes a boolean circuit over the
planes and InvSubBytes the same circuit between two inverse affine maps, and
the linear layers shifts and XORs, so no table is read at an index a state or
key byte chooses and nothing branches on either; the key schedule runs SubWord
through the same circuit, and a decryption's padding check reads its whole last
block and decides by masks, reporting `AesNote::BadPadding` exactly where the
check byte by byte would. A word of the core holds four blocks, and a pass of
it runs every block it holds through every round at once. A lone CBC chain is
one block a pass of one word. CBC decryption is not sequential — each
plaintext block is the inverse cipher of a ciphertext block the input already
holds, XORed with the block before it — so it decrypts eight blocks a pass of
two words, a shorter tail through the same pass with its other lanes empty,
into output reserved once; `AesNote::TooShort` and `AesNote::RaggedTail` are
decided by the lengths before any block is, and the padding check reads the
last block whichever pass gave it, so the notes are the ones decryption a
block at a time gives. The circuits and both ciphers are held to FIPS 197, at
both widths of a pass, when the crate compiles. That is a claim
about the source; H-67 reviews the machine code. An `Aes` is an expanded key,
its round keys wiped when it is dropped and never printed, and a `FileKey`
expands an `/AESV3` file key once, as it is made, for every string and stream
of the file; `/AESV2` expands its per-object key an object.

**AES in Galois/Counter Mode** (`gcm.rs`, NIST SP 800-38D), ISO/TS 32003's
cipher, stands beside CBC in the crypto crate, for keys of 16 and 32 bytes; no
crypt filter is read or written with it. `AesGcm::seal` gives the ciphertext and
a tag of 16 bytes over it and over data left in clear, and `open` compares the
tag in constant time before it decrypts anything, so a changed message gives a
typed refusal and no plaintext. The counter blocks go through the same sliced
core, eight a pass. GHASH, which makes the tag, multiplies in GF(2¹²⁸) by a
number that comes from the key, and does it with no table: a carry-less product
is 32 integer products of numbers whose bits stand four apart, and the reduction
is shifts and XORs, so nothing is read at an index, and nothing branched on, that
the key or the data choose. The number is wiped when the key is dropped. That no
nonce is used twice under a key is the caller's to see to.

Ciphers are resolved through `/CF`, `/StmF` and `/StrF` (7.6.5 Tables 24
and 25): `V2` is RC4, `AESV2` is AES-128-CBC with an IV prefix, `AESV3` is
AES-256-CBC keyed by the file key itself. Before `/V 4` everything is RC4.
Pre-R5 revisions salt a per-object key with the containing object's number
and generation (7.6.2 Algorithm 1); strings decrypt when their containing
indirect object loads, streams in `stream_raw`/`stream_decoded`, and three
things are never handed to a decryptor at all (7.6.2): the `/Encrypt`
dictionary itself, cross-reference streams with the strings of their
dictionaries (7.5.8.2), and strings inside object streams — the container was
decrypted whole, so its contents already are.

**Embedded files** are under the filter `/EFF` names (Table 20), and under
`/StmF`'s where there is none: a document may encrypt nothing but its
attachments, or everything but them. A stream is one by its `/Type`, or without a
`/Type`, which Table 45 lets a writer leave out, by the `/Params` that no other
stream has. The standard handler has one key for every filter; the public-key
handler has one for each filter's `/Recipients` (7.6.4.3), so whoever opens the
document may be none of the files' recipients, and then they are read as they are
stored and `HandlerNote::FilesNotOpened` is among the warnings.

Two opt-outs the file can declare are honoured. `/EncryptMetadata false`
leaves the metadata stream in the clear (and mixes `0xFFFFFFFF` into the
legacy key derivation, 7.6.4.3.2 step f, and the public-key handler's); it is
read from `/Encrypt`, and for a public-key document from the crypt filter that
`/StmF` names, where Table 27 puts it, before that. And a stream whose `/Crypt`
filter names `/Identity` (7.4.10) — an appearance stream a signature covers, most
often — passes through undecrypted. A `/Crypt` that names one of the document's
other filters is not followed: its stream is read under the filter it would have
without it.

`/P` is kept exactly as the file stores it and read bit by bit (7.6.4.2
Table 22). This is deliberate: the specification requires the reserved
bits to be 1, so a strict bitflags-style parse rejects every genuine value
and falls back to reporting everything as permitted. At R6, `/Perms` is
decrypted and checked against `/P` and the `adb` sentinel (7.6.4.3.3 step
f); a mismatch means the permissions may have been edited after the fact
and is reported as a warning.

Leniency is typed, never silent (ruling 10): a missing `/R` is inferred
from `/V`, a short `/U` or `/O` is noted, an over-long R6 password is
truncated at 127 bytes (7.6.4.3.3) — each becomes a
`WarningKind::SecurityHandler(HandlerNote)` on the document's warning
list: `RevisionInferred`, `ShortPasswordEntry`, `PasswordTruncated`,
`PermsMismatch`, `DeprecatedRevision5`, `FilesNotOpened`. A `/Length` written
in bytes rather than bits is the one tolerance without a note: the key-length
rule reads either spelling into the legal 5–16 byte range and both land on the same
key, so there is nothing to report.

**Writing.** `WriteOptions::encryption` encrypts a rewrite at R6:
`build_r6` derives `/U`, `/UE`, `/O`, `/OE` and `/Perms` (7.6.4.3.3
Algorithms 8, 9 and 10) from the two passwords and 48 caller-supplied
bytes of entropy — the 32-byte file key and two 8-byte salts. The engine
links no random number generator: `wasm32-unknown-unknown` has no
operating system to ask, so the caller supplies randomness (the
`EntropySource` trait states the contract). Every string and stream is
encrypted (7.6.2, 7.6.3.2) with a per-object initialisation vector derived
from the file key and object number, so identical plaintexts never
encrypt identically; ciphertext strings are written in hex form. That
includes the strings in a stream's own dictionary — an embedded file's
`/Params` `/CheckSum` and `/ModDate`, a form's `/PieceInfo` — on a rewrite
and on an update under an inherited key
(`strings_in_a_stream_dictionary_are_encrypted_too`).

A stream that a reader takes as it stands is written as it stands: a
cross-reference stream, as a file that had one leaves it in a rewrite, with the
strings of its dictionary; a stream whose `/Crypt` filter is `/Identity`; and,
in an update of a file that says `/EncryptMetadata false`, a metadata stream. A
rewrite's own `/Encrypt` has metadata sealed. A `/Crypt` filter that names any
other crypt filter means one of its own file's `/CF`: a rewrite has no such
filter, and an update seals a stream with the one every stream has that names
none, so the filter is taken off and the stream is sealed as the others are. An
update seals an embedded file with the filter the document's `/EFF` names, which
Table 20 has a writer respect and is the one it is read by. Of the strings, a
signature's `/Contents` alone is written in the clear.

**An older revision is written where it is asked for, and by nothing else.**
`WriteOptions::legacy_encryption` takes a `LegacyEncryption`: a cipher by its
name, RC4 under 40 bits (R2) or 128 (R3) or AES-128 (R4), with the passwords, the
permissions and the entropy an `Encryption` has. It is for readers that stop at
PDF 1.6. What is weak about each is typed (`EncryptionWeakness`: a key of 40
bits, RC4, passwords hashed by MD5), said by the cipher and, of a save that used
it, by `Saved::encryption_weaknesses`, which is empty for R6. `/O` and `/U` are
made by Algorithms 3 to 5 (`build_legacy`), the file key by Algorithm 2 from the
password, the permissions and the first string of the new file's `/ID`, which the
entropy goes into, and each object has a key of its own (7.6.2) and, under AES, an
IV derived as an update's is. Before R5 a password is bytes, and it is written in
PDFDocEncoding, PDF's own encoding of text a byte to a character (7.9.2.2); one with
a character that has no code there is refused when the `LegacyEncryption` is made,
by the character's place and not by the character. A file written as it is built
cannot have one of these, since its `/ID` comes last
(`SinkRefusal::LegacyEncryption`). R5, the withdrawn draft, is not offered.

Encryption composes with object streams and with linearized output
(Annex F) — the linearized writer encrypts each object as it serialises it
and measures the layout from the ciphertext. The file key is expanded once
for the save, and the streams are sealed a window at a time, side by side:
CBC is sequential within a stream and each stream is a chain of its own under
its own IV, so a pass of the core takes the next block of up to eight streams,
a lane each, and a stream that ends gives its lane to the next. A pass is one
word while four streams or fewer are carried, so a stream alone is the
single-chain path. Every stream's bytes are what sealing it alone writes,
since the IVs are derived rather than drawn (ruling 4), and strings are
sealed alone. An update to a file whose method is `/AESV3`, keyed by the file
key itself, seals its streams side by side the same way under that key; RC4
and `/AESV2`, which key each object apart (7.6.2), seal an object at a time.
A rewrite of an opened
encrypted document without the option decrypts on the way through and
drops `/Encrypt`, because carrying it forward over plaintext would make
every reader decrypt clear bytes into garbage.

**Writing to recipients.** `PublicKeyEncryption::seal(certificates,
permissions, entropy)` seals a document to DER X.509 certificates instead of a
password (7.6.5), and `DocumentEditor::save_sealed(options, &sealed)` writes
it: `/Filter /Adobe.PubSec`, `/SubFilter /adbe.pkcs7.s5`, `/V 5`, and one
`/AESV3` crypt filter whose `/Recipients` is a single CMS `EnvelopedData`
that every recipient can open. Sealing draws a twenty-byte seed, seals it with
the permissions to each certificate's RSA key, of up to 16 384 bits
(RSAES-PKCS1-v1_5 key transport, AES-256-CBC content, the shape
`openssl cms -encrypt -aes256` writes), and derives the file key from the seed and the envelope; from there
the file is encrypted exactly as an R6 password write is, object streams and
linearized layout included. The randomness is the caller's `EntropySource`,
as for a password. Every certificate is checked before any entropy is drawn,
so a bad one costs nothing, and each refusal names the recipient by its index. The
sealing happens in `seal`, which can fail; `save_sealed` fails only when it is
asked for an incremental save or for a password as well. It sits beside
`save` rather than in `WriteOptions`, because `Encryption` is a struct its
callers build by field and `save` has no error to return
([design/pubsec.md](../design/pubsec.md)).

**An empty owner password is the user's.** Algorithm 2.A tries the owner
password before the user's, and a reader tries the empty password before
asking for one, so an `/O` derived from the empty string — which is what the
C ABI's null owner password and the Python binding's default both give —
would open the file with the owner's authority, and the file key, for
anybody, whatever the user password was. So the writer takes Algorithm 3
step (a)'s rule for R2 to R4 — "if there is no owner password, use the user
password instead" — for R6 too, and a document with only a user password
opens with it and with nothing else
(`an_empty_owner_password_is_the_user_password`, and through the C ABI
`an_owner_password_left_null_is_the_users`). Whoever has the user password
then has the owner's authority, so `permissions` restrict nobody who can open
the file unless an owner password is given. With neither password the empty
one is both.

**A save that would undo the encryption is the editor's question.** A
rewrite of an encrypted document asking for no encryption drops `/Encrypt`
and writes the plaintext — the objects were decrypted to be read — and so
does any save, of any document, of a page or a stamp copied in from an
encrypted one (`import_page`, `import_page_as_form`, `Stamps`), with no
encryption of its own. What comes from one by a way the editor does not see,
`note_encrypted_source` says; and `DocumentBuilder::holds_encrypted` says it of
a document that is built with a page of one placed in it. Replacing or
removing the encryption of a document opened with the user's password lifts
whatever the owner withheld from that user (7.6.4.2, Table 22).
`DocumentEditor::check_save(&WriteOptions)` answers both before
anything is written: `SaveRefusal::WouldDecrypt` for the first, unless the
save is a rewrite that brings its own encryption, or an incremental update
sealed with the key the document was opened with, where that key encrypts
both streams and strings — those of a stream's dictionary among them
(`a_string_in_a_stream_dictionary_is_sealed_wherever_the_answer_is_ok`); and
`SaveRefusal::OwnerAuthorityNeeded` for the second, whose `withheld()`
names the Table 22 permissions in the table's order. An incremental update
is sealed with that key and nothing else (7.6.2): it does not read
`WriteOptions::encryption`, so encryption asked of one seals nothing and
replaces nothing, and a document that is not encrypted, or was opened
without its password, has no key — an update of it writes anything copied
in from an encrypted source in the clear, and is refused. So is an update
under a key whose `/StmF`, `/StrF` or `/EFF` is `/Identity` (an absent one of the
first two is, and so is a crypt filter whose `/CFM` is `/None`, 7.6.5): the update
reproduces the file's own encryption, which passes that part through unchanged,
so what was copied in is written as the file stores its own, in the clear. So too
an update with an embedded file, in a document that encrypts those for recipients
of their own and was opened by none of them. So too an update under an AES method whose key AES does not take: Algorithm 1 (7.6.2)
keys `/AESV2` with n + 5 bytes of hash, so a `/V 4` document with a 40-bit
key — a `/Length` of 40, or none, which reads as 40 — authenticates with a
key that gets a ten-byte AES key, and encryption under it hands the bytes
back unchanged. `FileKey::seals` asks the encryption itself rather than
the method names.
`DocumentEditor::check_decrypt()` asks whether decrypting on purpose is
allowed: the document is encrypted (`SaveRefusal::NotEncrypted` otherwise),
and whoever opened it holds the owner's authority or was withheld nothing.
A rollback forgets an import it undoes
(`tinker-pdf-cos/tests/save_refusals.rs`). Permissions stay advisory and
the save doors do not ask — `save` returns bytes, so whether they refuse is
an open API question — but `tpdf` asks before every write.

## API

On `Document`: `is_encrypted()`, `authenticate(&self, password)`
returning which password matched, `authenticate_with_file_key(&self, key)`,
`file_key()`, `encryption()`, `auth_level()`, `permissions()`, and
`readable()`, which distinguishes "this is not a PDF" from "this is a PDF
and it wants a password" (`DocumentError::PasswordRequired`,
`DocumentError::UnsupportedEncryption`). `authenticate` takes `&self` and
installs the decryptor through interior mutability, so it works on a
document that has already been shared — cloned, or had a page taken from
it. `AuthLevel` is ordered (`None < User < Owner`) so `>=` expresses "at
least this much authority"; the owner password lifts every restriction,
and `Permissions` reads its named bits (`print`, `modify`, `copy`,
`annotate`, `fill_forms`, `accessibility`, `assemble`, `print_high_res`)
from the raw `/P`, which `raw()` round-trips exactly.

```rust
let doc = Document::open(bytes)?;
if doc.is_encrypted() {
    let level = doc.authenticate("open-sesame")?; // AuthLevel::User or ::Owner
    if level == AuthLevel::User && !doc.permissions().print() {
        // the document asks that printing be denied
    }
}
```

A document of a handler the engine does not have is opened with the host's:

```rust
let options = OpenOptions::default().with_security_handler(Arc::new(vendors_handler));
let doc = Document::open_with(bytes, &options)?;
let is_open = doc.auth_level() > AuthLevel::None; // where the handler answered
```

Encrypting on save goes through `DocumentEditor::save` (see
[writing](writing.md)) with `WriteOptions::encryption`:

```rust
let bytes = doc.editor().save(&WriteOptions {
    encryption: Some(Encryption {
        user_password: "open-sesame".into(),
        owner_password: "owner-secret".into(),
        permissions: -1,
        entropy, // 48 random bytes from the host
    }),
    ..WriteOptions::default()
});
```

Sealing to recipients instead, with certificates the host holds and the
host's randomness:

```rust
let sealed = PublicKeyEncryption::seal(&[certificate_der], permissions, &mut entropy)?;
let bytes = doc.editor().save_sealed(&WriteOptions::default(), &sealed)?;
// A holder opens it with Document::authenticate_with_recipient(&their_key).
```

## Refused by name

| What | Typed variant | Why (one line) | See |
| --- | --- | --- | --- |
| A vendor's own `/Filter` that no host's handler answers for | `AuthError::UnsupportedHandler`, `DocumentError::UnsupportedEncryption` | only `Standard` and `Adobe.PubSec` are implemented; a foreign handler is refused rather than guessed | 7.6.1 |
| A host's key that its cipher does not take | `OpenError::SecurityHandler(HandlerFault)` | the answer is checked before anything is decrypted under it | this page |
| An update of a document its host decrypts an object at a time | `SaveRefusal::WouldDecrypt`, from `check_save` | nothing here can encrypt what it would write | this page |
| A password offered to a public-key document | `AuthError::UnsupportedHandler`, not `WrongPassword` | no password was ever going to work, and saying "wrong password" sends a caller looking for a better one | 7.6.5 |
| Sealing to a key that is not RSA | `SealError::NotRsa { index }` | key transport here is RSAES-PKCS1-v1_5, every PDF public-key handler's; key agreement is not read either | [design/pubsec.md](../design/pubsec.md) |
| Sealing to an RSA key its certificate restricts to signing | `SealError::KeyRestricted { index }` | RFC 4055 §1.2: a key published under `id-RSASSA-PSS` is for RSASSA-PSS signatures only, and only `rsaEncryption` leaves it free for key transport; `openssl cms -encrypt` refuses the same certificate | [design/pubsec.md](../design/pubsec.md) |
| A sealed incremental save | `SealError::NotRewrite` | an update appends under an `/Encrypt` that still stands, and cannot change who the file is sealed to | this page |
| A password that PDFDocEncoding cannot spell, for R2 to R4 | `LegacyPasswordError::User`, `LegacyPasswordError::Owner`, with the character's place | in another encoding it would open the file in some readers and not in others | 7.9.2.2 |
| A file streamed to a sink and encrypted below R6 | `SinkRefusal::LegacyEncryption` | the key is made of the `/ID`, and the `/ID` of every object | [creation](creation.md) |
| A password and recipients both | `SealError::PasswordAlsoRequested` | a document has one security handler | 7.6 |
| Recipients sealed with different permissions | none offered — one envelope, one `/P` for all | 7.6.5 allows an envelope per group; the writer writes one | [design/pubsec.md](../design/pubsec.md) |
| Sealing below `/V 5` — `s3`, `s4`, RC4, AES-128 | none offered — the writer emits `AESV3` | as R6 is the password writer's only revision; all of them are read | [ROADMAP](../ROADMAP.md) SE-01 |
| An envelope's content cipher this build does not implement — AES-192-CBC and RC2 are the reachable ones | `PubSecError::UnsupportedContentCipher` | AES-128/256-CBC, RC4 and `des-ede3-cbc` are implemented, the last being what OpenSSL picks by default for older recipients; anything else is named rather than silently unopenable | [design/pubsec.md](../design/pubsec.md) |
| Recipient shapes other than key transport | `EnvelopedError::UnsupportedRecipientKind` | key agreement, KEK and password recipients are recognised by tag and refused; every PDF public-key handler in the wild uses key transport | RFC 5652 §6.2; [ROADMAP](../ROADMAP.md) SE-07 |
| Writing R5 | none offered — `LegacyCipher` has R2, R3 and R4 | R5 is the withdrawn draft; reading it works and carries `HandlerNote::DeprecatedRevision5` | [pdf20-deltas](../pdf20-deltas.md) |
| A file key that is not the document's, or not as long | `FileKeyError::WrongKey`, `FileKeyError::WrongLength` | a standard document can tell; one of another handler cannot, and only the length is checked | this page |
| A file key for a `/V` of 3, or past 5 | `FileKeyError::UnsupportedAlgorithm { version }` | Table 20 calls the first an unpublished algorithm, and names none past 5 | 7.6.1 |
| Wrong password / unencrypted document | `AuthError::WrongPassword`, `AuthError::NotEncrypted` | the ordinary API errors, typed so a prompt loop can tell them apart | — |

## The public-key handler, and what it is not verified against

`/Adobe.PubSec` (7.6.5) reads: `Document::authenticate_with_recipient` takes a
[`Recipient`] the caller implements, hands it the sealed key and the identifier
saying whose it is, and the caller does the one private-key operation this
engine holds no key material to do. The envelope is CMS `EnvelopedData` and is
parsed by `tinker-pdf-pki`; the file key is the digest 7.6.5 describes over the
unsealed seed and every `/Recipients` string in file order.

No fixture is a public-key-encrypted document another PDF implementation made,
so the evidence splits three ways, and only the middle layer is weak:

- the envelope parsing is checked against structures **OpenSSL produced**,
  which is real interop;
- the **content ciphers are each held to published vectors** — FIPS 197 and
  RFC 6229, and NIST CAVP known answers for `des-ede3-cbc`;
- the key derivation between them is checked against a second implementation
  written from the same clause by the same author, which catches a
  transcription slip and **cannot catch a misreading**.

So a document this code opens is, at the derivation step, a document this code
agrees with itself about. [design/pubsec.md](../design/pubsec.md) records that
as an open risk.

Writing narrows the gap from the other side without closing it. The envelope
the writer seals is RFC 5652's byte for byte outside its random fields, as is
the one OpenSSL sealed to the same certificate, both held to an encoding
written from the RFCs. RSAES-PKCS1-v1_5 is held to RSA Laboratories'
encryption known answers, and under keys of 4 097 to 16 384 bits to ciphertexts
OpenSSL made (`tinker-pdf-crypto/tests/rsa_wide.rs`). The key the writer derives comes from the same
reading of 7.6.5 the reader uses, so the derivation is still one author
agreeing with themselves.

## Verified

Published vectors are merge gates, in-module in `tinker-pdf-crypto`:
FIPS 197 appendix C known-answer blocks, NIST SP 800-38A F.2 CBC vectors and
**NIST CAVP's AESAVS files** for CBC under 128- and 256-bit keys — the GFSbox,
KeySbox, VarKey and VarTxt known answers, the multi-block messages and the
Monte Carlo test's chained checkpoints, every record of both sections in both
directions, from the committed `tests/data/cavp/aes_cbc_*.rsp`
(`aesavs_known_answer_and_cbc_vectors_pass` in `aes.rs`) — FIPS 180-4 examples
for SHA-256/384/512 and **NIST CAVP's byte-oriented SHAVS files** for SHA-224,
SHA-256, SHA-512/224 and SHA-512/256 — every short message length, the long
messages and the Monte Carlo chain, from the committed
`tests/data/cavp/sha*.rsp`, SHA-256's messages also fed in pieces around a
block, and its whole blocks compressed where they lie in the input, no byte of
them copied (`a_whole_block_is_compressed_where_it_lies`, `sha2.rs`), the two
SHA-512/t initial
values recomputed by FIPS 180-4 5.3.6's IV generation function beside them —
and for SHA-1 including the million-`a` vector (`sha1.rs`), RFC 6229
keystream vectors (`rc4.rs`), the complete RFC 1321 appendix A.5 suite
(`md5.rs`), and for Triple DES **NIST CAVP known answers** from the committed
`tests/data/cavp/tdes_cbc_*.rsp` files (`des.rs`) — the variable-plaintext and
variable-key KATs, which between them walk every plaintext and every key bit
position, the substitution-table, permutation-operation and
inverse-permutation KATs, and the two multi-block message tests. The five KATs
are all keyed `K1 = K2 = K3` and all single-block, so between them they cannot
see EDE3's *order*, the CBC chain, or the 16-byte key bundle at all; the
three-key file sees the first two and the two-key file the third. AES's
circuit and its inverse, the slicing and both ciphers are held to FIPS 197's
S-box and its inverse at all 256 inputs and to appendix B's, C.1's and C.3's
blocks both ways, alone and in every lane of a pass of one word and of two,
by `const` items, so a wrong gate fails the build;
`the_core_reads_no_secret_indexed_table_and_branches_alike` and
`the_inverse_core_reads_no_secret_indexed_table_and_branches_alike`
(`aes.rs`) record every table read and branch the cipher, the inverse cipher
and the key schedule make, one trace over random keys and blocks of each key
length and pass width, and `the_padding_check_by_masks_is_the_check_byte_by_byte`
holds the padding check to the check byte by byte at every last byte.
`batched_decryption_is_block_by_block_decryption_at_every_length` holds the
batched decryption to decryption a block a pass — every plaintext length to
three passes of blocks, the padding made bad three ways, ragged tails, random
ciphertext and every length under two blocks, plaintext and notes alike — and
`a_decrypted_block_costs_a_lane_not_a_pass` counts its passes: eight blocks a
pass, where a block at a time and a sealed chain are a pass a block.
`chains_sealed_side_by_side_are_each_chain_sealed_alone` holds chains sealed
side by side — every count to past two passes' lanes, of many lengths and of
one — to each chain sealed alone, and
`a_chain_sealed_beside_others_costs_a_lane_not_a_pass` counts their passes
and the words those run; `handler.rs`'s
`streams_sealed_together_are_each_sealed_alone` holds a file key's streams to
the same, side by side under `/AESV3` and an object at a time otherwise.
**AES-GCM** is held in `tests/gcm.rs` to NIST CAVP's decryption files for 128-
and 256-bit keys — every combination they have of a nonce of 1, 12 and 128
bytes, five lengths of plaintext and five of additional data, one ciphertext
that opens and one that does not of each, those that open sealed again to the
same bytes — and to Wycheproof's vectors, a counter that comes round past 2³²
and an empty nonce among them. In `gcm.rs` GHASH is held to SP 800-38D's own
bit-by-bit algorithms, counter mode to a block at a time at every length to two
passes, and `ghash_counts_alike_over_every_key_and_message` counts every
multiplication over random keys and messages and over the extreme ones: 96 a
block, whatever is in it.

**SHA-3**, which no encryption uses and signatures do ([signatures](signatures.md)),
is held to NIST's SHA3VS files in `tests/sha3.rs`: for SHA3-256, SHA3-384 and
SHA3-512 a message of every length to a block, messages of several blocks, and
the Monte Carlo chain of a hundred thousand digests; for SHAKE256 the same to
two blocks, and outputs of every fifth length to 250 octets, short of a block
and past one, each message also fed in pieces round a lane and a block. The
round constants and rotations are held to FIPS 202's own procedures for them by
a `const` item, so a wrong one fails the build.

`handler.rs` pins constant-time comparison, Algorithm 2.B termination and one
expansion of an
`/AESV3` file key a file (`the_aesv3_key_is_expanded_once_per_file`), and
`lib.rs` the `/P -2056` fixture that reads "printing denied, copying
permitted" correctly. `bignum.rs` holds the constant-time path signing stands
on (`docs/design/signing.md`) to the public path's answers and to repeated
multiplication in `u128`, and its operation counts — Montgomery products and
the squarings among them, limb products in all and in the multiplication
halves, window-table reads, masked selections and loop iterations — equal
over exponents of every shape and bases of every size under one modulus, a
1 024-bit CRT half held at RSA's width among them
(`the_private_path_counts_alike_over_every_exponent`). The path's products
are CIOS over the modulus's own limbs and its squarings a squaring of their
own, each cross product formed once:
`a_squaring_forms_each_cross_product_once` counts `n(n+1)/2` limb products in
a sixteen-limb squaring's multiplication half against `n²` in a product's,
the same reduction after each, and holds the squaring to the public product
of a value with itself at every width to sixteen limbs. The secret moduli,
reductions, sums, differences and comparisons beside it are held to the
public path and to `u128`.

`rsa.rs` holds the RSA private operation (`RsaPrivateKey`, by the Chinese
remainder theorem) to every key the committed vectors publish — CAVP
`SigVer15`'s fifteen, whose CRT parts the test computes from `d`, `p` and
`q`, and `pss-vect.txt`'s ten, 1 024 to 4 096 bits — by recovering each of
their 135 published signatures from the representative it was made from
(`crt_equals_the_plain_private_operation_on_every_vector_key`, which also
holds each key to `c^d mod n` without the halves). Blinded runs equal
unblinded ones under three sources and across two refreshes and the
squarings between; under each key of `pss-vect.txt` the operation counts
alike over messages, its squarings four a window under each prime and one a
bit of `e` in the fault check
(`the_private_operation_counts_alike_over_messages`); a half miscomputed
mid-operation and a key with a wrong
`dP` are refused before a result leaves; a key that has signed reads zero in
all nine of its secrets through the hook in each `Drop`, and so does every
secret an operation leaves behind; a source that cannot fill, or whose draws
are zero, never below `n` or a factor of `n`, is refused; a poisoned lock is
refused; and every construction check refuses by name.

The signature-generation vectors RSA signing is held to are committed beside
the verification ones: NIST CAVP's `SigGen15` and `SigGenPSS` files and their
SHA-512/224 and SHA-512/256 companions (`tests/data/cavp/rsa_siggen*.rsp`),
each with its private exponent and, for PSS, each signature's salt, and
Wycheproof's RSASSA-PKCS1-v1_5 generation files for 1 024- to 4 096-bit keys
(`tests/data/wycheproof/`, Apache-2.0, with its licence). `tests/rsa_sign.rs`
reads every file, holds each one to the SHA-256 it was fetched with
(`THIRDPARTY.md`), and asserts its counts: keys, signatures per digest, salt
lengths against the file's own header, and every Wycheproof group's PKCS#8 a
two-prime key whose numbers are the group's. RSASSA-PKCS1-v1_5 signing
reproduces every signature of the `SigGen15` files under its published key —
whose primes the test recovers from `n`, `e` and `d` by SP 800-56B's
factoring — and every SHA-2 signature of the Wycheproof files, octet for
octet, refusing their SHA-1 groups by name
(`cavp_pkcs1_v15_generation_vectors_pass`,
`wycheproof_rsa_signature_vectors_pass`); in `rsa.rs` it reproduces CAVP
`SigVer15`'s positives and signs the textbook twelve-bit key by hand.
RSASSA-PSS signing reproduces every signature of the `SigGenPSS` files under
its published key with the salt the file prints, the empty salt among them
(`cavp_pss_generation_vectors_pass_with_their_salts`), and in `rsa.rs` RSA
Laboratories' sixty, on the odd-length keys where `emBits` leaves EM short of
`k`; every signature it makes verifies under its own parameters and no
other, a drawn salt is the source's first bytes, and every refusal is named. The
verifier's `SigVer15` and `SigVerPSS` runs take every digest group,
SHA-224's among them, `DigestAlgorithm` naming the whole SHA-2 family and
SHA-3.

`crates/tinker-pdf-cos/tests/encryption.rs` decrypts real encrypted
fixtures: user and owner passwords told apart, a wrong password refused,
`/P` surviving its reserved bits, the owner password lifting restrictions,
metadata left clear under `/EncryptMetadata false`, an `/Identity` `/Crypt`
filter left alone, and a cross-reference stream never decrypted.
`crates/tinker-pdf/tests/host_security_handler.rs` opens documents of a private
`/Filter` through a test's handler, by the key for each cipher and by a cipher
only the test has, buffered and streamed, and holds what it is asked, what it is
never asked, and each answer that cannot be used; one with object streams and a
cross-reference stream among them.
`crates/tinker-pdf/tests/password_routes.rs` opens documents of R2, R3 and R4,
encrypted by the test's own Algorithms 1 to 5, with a password spelled in each of
the four encodings, as the user's and as the owner's, and by their file keys,
which are the ones the test computes; does the same by file key at R6, for a
public-key document and for one of a vendor's handler; and holds the report of
each to what the file says, with no secret in it.
`crates/tinker-pdf/tests/crypt_filters.rs` builds public-key documents round an
envelope OpenSSL sealed, at `/V 4` and `/V 5`, and reads the metadata of one in
clear and the rest of it decrypted wherever its crypt filter or its `/Encrypt`
says `/EncryptMetadata false`, and where neither does. The same suite has embedded
files under a filter of their own, alone and beside others, by a password, by one
envelope with two ciphers and by an envelope to each filter: they are read, an
update attaches one the test then decrypts for itself, and a recipient of the
document alone is told that they stay shut.
`crates/tinker-pdf-cos/tests/encrypt_on_save.rs` round-trips
encrypt-on-save through the engine's own reader: password required,
content and `/Info` strings ciphertext on disk and intact after
authentication, owner and user passwords distinguished, `/P` surviving
the trip, identical plaintexts encrypting differently, and encryption
composed with object streams;
`a_stream_a_reader_takes_as_it_stands_is_written_so` holds what stays in the
clear, and what a `/Crypt` filter of another file becomes, on every layout and
on an update, and `an_update_leaves_metadata_in_the_clear_where_its_file_does`
a packet written under `/EncryptMetadata false`;
`crates/tinker-pdf/tests/legacy_encryption.rs` writes two documents at R2, R3 and
R4 in every layout, reads every stream, string and annotation of them back for
each password, and computes `/O`, `/U` and the file key of each again by the
test's own Algorithms 2 to 5 from what the file states.
`streams_sealed_together_are_the_bytes_each_seals_alone` holds every stream
of a rewrite — serial, on four threads and linearized — and of an update
under an inherited `/AESV3` key to its plaintext sealed alone with the IV it
carries, and `a_save_seals_its_streams_a_lane_each` counts the passes twenty
equal streams are sealed in, at most one stream's blocks for each eight of
them. `crates/tinker-pdf/tests/pubsec_write.rs`
does the same for a document sealed to a certificate, its key holder a test
`Recipient` over the committed `visible-signer-key.der`.
`crates/tinker-pdf-cos/tests/strict_validator.rs`
holds the encrypted output — plain and linearized — to ISO 32000 read
strictly, including 7.5.5 Table 15's `/ID`.

That identifier is a hash of the document rather than of the moment (ruling 4
bans a clock), and on an encrypted write the caller's entropy goes into the
hash. Without it the identifier would be a confirmation oracle: anybody
holding a candidate document could hash it and check the `/ID`, which is in
the clear, with no password. For the same reason an encrypted write derives
*both* halves instead of inheriting 14.4's permanent one from its source,
unless it is asked to keep them (`FileIdentifier::Kept`,
[writing](writing.md)).

Two fuzz targets are this feature's: `crypt` drives
authentication with input-chosen field widths and both decrypt paths over
a handler the crate built itself, and `crypt_ciphers` drives the raw
primitives; their committed seeds are written by a test inside
`handler.rs` so seeds and carve order cannot drift, including the one
pre-R6 seed that genuinely authenticates.
