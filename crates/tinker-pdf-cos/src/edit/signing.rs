//! Saving with a signature: the signature field, `/SigFlags`, certification.

use super::DocumentEditor;
use crate::appearance::{self, Picture, Seal};
use crate::extensions::DeveloperExtension;
use crate::name::Name;
use crate::object::PdfString;
use crate::object::{Dict, ObjRef, Object};
use crate::pages::Rect;
use crate::resolve::{integer_at, Resolve};
use crate::sign::{
    SignError, SignatureAppearance, SignatureImage, SignatureLine, SignaturePlace, Signer,
    SigningRequest, SigningTarget, TimestampRequest, ValidationData,
};
use crate::text_string::encode_text_string;
use crate::write::{self, WriteMode, WriteOptions};

impl DocumentEditor {
    /// Saves the edits and signs the result (12.8.1).
    ///
    /// The signature covers every byte of the output except the `/Contents`
    /// string holding it, which is the only coverage that means "this document,
    /// as you have it". Everything the original file already contained is
    /// inside it, because an incremental save leaves the original bytes alone.
    ///
    /// It is a save, and leaves this editor as it was, signed or refused: the
    /// field, the signature and what the catalog says of them are in the file
    /// alone, and no entry of a journal.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, DigestAlgorithm, DocumentBuilder, DocumentEditor, FieldKind,
    /// #     SignRefused, Signer, SigningRequest, SigningTarget, WriteMode, WriteOptions,
    /// # };
    /// # /// Hands back the digest itself, where a card would have signed it.
    /// # struct Card;
    /// # impl Signer for Card {
    /// #     fn digest_algorithm(&self) -> DigestAlgorithm {
    /// #         DigestAlgorithm::Sha256
    /// #     }
    /// #     fn sign(&self, digest: &[u8]) -> Result<Vec<u8>, SignRefused> {
    /// #         Ok(digest.to_vec())
    /// #     }
    /// # }
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let original = builder.finish();
    /// // `Card` is a type of the program's own that has a key and implements `Signer`.
    /// let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(original.clone())?));
    /// let target = SigningTarget::NewInvisibleField { name: "approval".to_string() };
    /// let mut request = SigningRequest::new(target, &Card);
    /// request.reason = Some("I approve this".to_string());
    /// let update = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
    /// let signed = editor.save_signed(&update, &request)?;
    /// assert!(signed.starts_with(&original));
    /// let field = DocumentEditor::new(Arc::new(CosDocument::open(signed)?)).fields().remove(0);
    /// assert_eq!((field.name.as_str(), field.kind), ("approval", FieldKind::Signature));
    /// assert!(editor.fields().is_empty() && !editor.is_dirty());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// What comes out is made of the editor as it stands each time, so asked
    /// twice, one editor makes two files that are signed once. A second
    /// signature over the first is made by an editor of the file that was
    /// signed:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, DigestAlgorithm, DocumentBuilder, DocumentEditor, SignRefused, Signer,
    /// #     SigningRequest, SigningTarget, WriteMode, WriteOptions,
    /// # };
    /// # struct Card;
    /// # impl Signer for Card {
    /// #     fn digest_algorithm(&self) -> DigestAlgorithm {
    /// #         DigestAlgorithm::Sha256
    /// #     }
    /// #     fn sign(&self, digest: &[u8]) -> Result<Vec<u8>, SignRefused> {
    /// #         Ok(digest.to_vec())
    /// #     }
    /// # }
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let lease = builder.finish();
    /// # let update = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
    /// let signed_by = |who: &str, file: Vec<u8>| -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    ///     let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(file)?));
    ///     let target = SigningTarget::NewInvisibleField { name: who.to_string() };
    ///     Ok(editor.save_signed(&update, &SigningRequest::new(target, &Card))?)
    /// };
    /// let by_one = signed_by("tenant", lease)?;
    /// let by_both = signed_by("landlord", by_one.clone())?;
    /// assert!(by_both.starts_with(&by_one));
    /// let fields = DocumentEditor::new(Arc::new(CosDocument::open(by_both)?)).fields();
    /// assert_eq!(fields.len(), 2);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # How the circle is broken
    ///
    /// `/Contents` signs bytes that surround it, so the space is reserved,
    /// the file is finished, `/ByteRange` is patched to describe the finished
    /// file, and only then is the digest taken and the blob written into the
    /// reservation. Patching order is load-bearing: `/ByteRange` is *inside*
    /// the range it describes, so digesting before it was patched would sign
    /// a placeholder.
    ///
    /// # Errors
    /// [`SignError`], including the host's own refusal carried verbatim: the
    /// same can be asked for again, since nothing is changed by it. A CMS
    /// blob larger than [`SigningRequest::reserve`] is refused rather than
    /// truncated: the reservation cannot grow once the cross-reference table
    /// has recorded every offset around it, and a truncated signature is a
    /// file that looks signed and is not.
    pub fn save_signed(
        &mut self,
        options: &WriteOptions,
        request: &SigningRequest<'_>,
    ) -> Result<Vec<u8>, SignError> {
        self.to_be_signed().sign(options, request)
    }

    /// An editor of the same edits, for a signing to write its field and its signature in on
    /// their way to the file: this one stays as it is.
    fn to_be_signed(&self) -> DocumentEditor {
        DocumentEditor {
            sheds_loose: self.sheds_loose,
            ..self.twin()
        }
    }

    fn sign(
        &mut self,
        options: &WriteOptions,
        request: &SigningRequest<'_>,
    ) -> Result<Vec<u8>, SignError> {
        if options.mode != WriteMode::Incremental {
            return Err(SignError::NotIncremental);
        }
        let states = |date| crate::sign::stated_date(date).is_some();
        if !request.signed_at.is_none_or(states) {
            return Err(SignError::DateUnusable);
        }

        let signature_ref = self.allocate();
        match &request.target {
            SigningTarget::Field(name) => self.attach_to_field(name, signature_ref)?,
            SigningTarget::NewInvisibleField { name } => {
                self.attach_to_new_field(name, signature_ref)?;
            }
            SigningTarget::NewVisibleField {
                name,
                page,
                rect,
                appearance,
            } => {
                let seal = Seen {
                    page: *page,
                    rect: *rect,
                    appearance,
                    lines: seal_lines(request, appearance),
                    name: request.name.as_deref().map(one_line),
                };
                self.attach_to_new_visible_field(name, &seal, signature_ref)?;
            }
        }

        // Before the object set is taken, or the catalog's `/Perms` is an edit
        // made and never written — which is what it was: the signature's own
        // `/Reference` still said DocMDP, so reading the certification back
        // did not notice the catalog entry 12.8.4 asks for was missing.
        if request.certification.is_some() {
            self.certify(signature_ref);
        }
        self.seal_update(
            options,
            signature_ref,
            |catalog, writing| crate::sign::Reserved::build(request, catalog, writing),
            request.signer,
        )
    }

    /// Saves the edits and adds a **document timestamp** (ISO 32000-2
    /// 12.8.5): a `/DocTimeStamp` dictionary whose `/Contents` is an RFC 3161
    /// token over the covered bytes, from the host's [`crate::Timestamper`].
    ///
    /// The same reservation, layout and patching as
    /// [`DocumentEditor::save_signed`], so the token covers every byte of
    /// the output but its own `/Contents` — including every signature already
    /// in the file, which is what a document timestamp is for: it says those
    /// bytes, signatures and all, existed by the authority's time.
    ///
    /// It leaves this editor as it was, as a signing does. A signature is
    /// stamped by an editor of the file that was signed.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, DigestAlgorithm, DocumentBuilder, DocumentEditor, Object, SignRefused,
    /// #     SigningTarget, TimestampRequest, Timestamper, WriteMode, WriteOptions,
    /// # };
    /// # /// Hands back the digest itself, where an authority would have stamped it.
    /// # struct Authority;
    /// # impl Timestamper for Authority {
    /// #     fn digest_algorithm(&self) -> DigestAlgorithm {
    /// #         DigestAlgorithm::Sha256
    /// #     }
    /// #     fn timestamp(&self, digest: &[u8]) -> Result<Vec<u8>, SignRefused> {
    /// #         Ok(digest.to_vec())
    /// #     }
    /// # }
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// // `Authority` is a type of the program's own that asks one and implements `Timestamper`.
    /// let target = SigningTarget::NewInvisibleField { name: "received".to_string() };
    /// let request = TimestampRequest::new(target, &Authority);
    /// let update = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
    /// let stamped = editor.save_timestamped(&update, &request)?;
    /// let stamped = DocumentEditor::new(Arc::new(CosDocument::open(stamped)?));
    /// let kind = stamped.object_at("/Root/AcroForm/Fields/0/V/Type")?;
    /// assert_eq!(kind, Object::Name(stamped.intern(b"DocTimeStamp")));
    /// assert!(!editor.is_dirty(), "the timestamp is in the file alone");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    /// As [`DocumentEditor::save_signed`], and [`SignError::VisibleTimestamp`]
    /// for a target that would draw.
    pub fn save_timestamped(
        &mut self,
        options: &WriteOptions,
        request: &TimestampRequest<'_>,
    ) -> Result<Vec<u8>, SignError> {
        self.to_be_signed().timestamp(options, request)
    }

    fn timestamp(
        &mut self,
        options: &WriteOptions,
        request: &TimestampRequest<'_>,
    ) -> Result<Vec<u8>, SignError> {
        if options.mode != WriteMode::Incremental {
            return Err(SignError::NotIncremental);
        }
        let timestamp_ref = self.allocate();
        match &request.target {
            SigningTarget::Field(name) => self.attach_to_field(name, timestamp_ref)?,
            SigningTarget::NewInvisibleField { name } => {
                self.attach_to_new_field(name, timestamp_ref)?;
            }
            SigningTarget::NewVisibleField { .. } => return Err(SignError::VisibleTimestamp),
        }
        let reserve = request.reserve;
        self.seal_update(
            options,
            timestamp_ref,
            |_, _| crate::sign::Reserved::document_timestamp(reserve),
            &crate::sign::Stamp(request.timestamper),
        )
    }

    /// Writes the update with `signature_ref` reserved and patches the blob
    /// `producer` makes into it — the half of signing a signature and a
    /// document timestamp share.
    fn seal_update(
        &mut self,
        options: &WriteOptions,
        signature_ref: ObjRef,
        reserved: impl FnOnce(Option<ObjRef>, &crate::sign::Writing<'_>) -> crate::sign::Reserved,
        producer: &dyn Signer,
    ) -> Result<Vec<u8>, SignError> {
        let settled = self.without_removed_pages();
        let settled = settled.as_ref().unwrap_or(self);
        let parts = settled.update_to_write(options);
        let key = self.doc.file_key();
        let cipher = key.as_ref().map(|key| write::InheritedCipher { key });
        let plan = write::UpdatePlan {
            names: self.doc.names_table(),
            codings: write::Codings::of_an_update(options, self.doc.names_table()),
            roles: parts.roles.as_ref(),
            metadata: parts.metadata(options, self.doc.names_table()),
            identifier: options.identifier,
            spelling: write::Spelling::of(options),
            crypt: cipher.as_ref().map(|c| c as &dyn write::ObjectCipher),
            enclosing: write::Enclosing::of_an_update(&self.doc),
            lookup: settled,
            reserved: None,
            parallelism: options.parallelism,
            passes: write::Passes::counting(self.work.as_deref()),
            standing: &parts.standing,
        };
        let writing = crate::sign::Writing {
            num: signature_ref.num,
            version: settled.text_version(),
            crypt: plan.crypt,
            speller: plan.making().speller(),
        };
        let root = parts.trailer.get_ref(Name::ROOT);
        let root = root.map(|root| ObjRef::new(root.num, writing.speller.generation(root)));
        let reserved = reserved(root, &writing);
        let (mut out, placeholder) = write::incremental_update_reserving(
            self.doc.bytes(),
            &parts.set,
            &parts.trailer,
            parts.previous,
            &write::UpdatePlan {
                reserved: Some((signature_ref.num, &reserved)),
                ..plan
            },
        );
        let placeholder = placeholder.ok_or(SignError::RangeDoesNotFit)?;
        crate::sign::seal(&mut out, &placeholder, producer)?;
        Ok(out)
    }

    /// Adds long-term validation material to the document security store
    /// (ISO 32000-2 12.8.4.3): the catalog's `/DSS`, with `/Certs`, `/CRLs`
    /// and `/OCSPs` arrays of streams, and a `/VRI` entry per signature in
    /// [`ValidationData::signatures`] naming exactly the material given here.
    ///
    /// **An edit like any other**, saved incrementally: the store is an object
    /// after every signature's `/ByteRange`, so adding it breaks none of them,
    /// and a later document timestamp covers it. A store the document already
    /// has is extended rather than replaced: a stream whose bytes equal one
    /// already listed is not written twice, and an existing `/VRI` entry for
    /// a signature gains the new references beside its own.
    ///
    /// A document declaring a version below 2.0 gains the `/ESIC` developer
    /// extension (`/BaseVersion /1.7 /ExtensionLevel 5`) the PAdES profile
    /// asks a 1.7 file to declare the store with, unless it has one.
    ///
    /// Returns false, changing nothing, when the document has no catalog or
    /// [`ValidationData::gathered_at`] is no date.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, ValidationData};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let (certificate, answer) = (vec![0x30, 0x00], vec![0x30, 0x03, 0x0A, 0x01, 0x00]);
    /// # let contents = vec![0x30, 0x80];
    /// // What was fetched while the certificate was valid, kept for when it no longer is.
    /// let mut data = ValidationData::new();
    /// data.certificates = vec![certificate];
    /// data.ocsp_responses = vec![answer.clone()];
    /// data.signatures = vec![contents];
    /// assert!(editor.add_validation_data(&data));
    /// let kept = editor.entry_at("/Root/DSS/OCSPs/0")?.as_objref().ok_or("not kept")?;
    /// assert_eq!(editor.stream_bytes(kept), Some(answer));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn add_validation_data(&mut self, data: &ValidationData) -> bool {
        let _entry = self.enter("add_validation_data");
        let gathered_at = data.gathered_at.map(crate::sign::stated_date);
        if gathered_at == Some(None) {
            return false;
        }
        let Some(catalog) = self.catalog() else {
            return false;
        };
        let dss_key = self.intern(b"DSS");
        let (mut dss, home) = self.dictionary_in(catalog.get(dss_key));
        dss.insert(Name::TYPE, Object::Name(self.intern(b"DSS")));
        let certificates = self.store(&mut dss, b"Certs", &data.certificates);
        let crls = self.store(&mut dss, b"CRLs", &data.crls);
        let responses = self.store(&mut dss, b"OCSPs", &data.ocsp_responses);

        if !data.signatures.is_empty() {
            let vri_key = self.intern(b"VRI");
            let (mut vri, _) = self.dictionary_in(dss.get(vri_key));
            for contents in &data.signatures {
                let key = self.intern(crate::sign::validation_key(contents).as_bytes());
                let (mut entry, _) = self.dictionary_in(vri.get(key));
                entry.insert(Name::TYPE, Object::Name(self.intern(b"VRI")));
                for (field, refs) in [
                    (&b"Cert"[..], &certificates),
                    (b"CRL", &crls),
                    (b"OCSP", &responses),
                ] {
                    if refs.is_empty() {
                        continue;
                    }
                    let field = self.intern(field);
                    let (mut listed, _) = self.list_in(entry.get(field));
                    for r in refs {
                        if !listed.contains(&Object::Ref(*r)) {
                            listed.push(Object::Ref(*r));
                        }
                    }
                    entry.insert(field, Object::Array(listed));
                }
                if let Some(date) = gathered_at.as_ref().and_then(Option::as_ref) {
                    entry.insert(
                        self.intern(b"TU"),
                        Object::String(PdfString::literal(date.clone().into_bytes())),
                    );
                }
                vri.insert(key, Object::Dict(entry));
            }
            dss.insert(vri_key, Object::Dict(vri));
        }

        let home = home.unwrap_or_else(|| self.allocate());
        self.put(home, Object::Dict(dss));
        self.update_catalog(|catalog| {
            catalog.insert(dss_key, Object::Ref(home));
        });
        self.declare_esic();
        true
    }

    /// Lists each of `items` in `dss`'s stream array `key`, writing a stream
    /// only for bytes not already listed; returns the reference naming each
    /// item, in order.
    fn store(&mut self, dss: &mut Dict, key: &[u8], items: &[Vec<u8>]) -> Vec<ObjRef> {
        let key = self.intern(key);
        let (mut array, _) = self.list_in(dss.get(key));
        let mut known: Vec<(ObjRef, Vec<u8>)> = array
            .iter()
            .filter_map(|item| {
                let at = self.object_named(item)?;
                Some((at, self.stream_bytes(at)?))
            })
            .collect();
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            if let Some((r, _)) = known.iter().find(|(_, bytes)| bytes == item) {
                out.push(*r);
                continue;
            }
            let r = self.allocate();
            self.put_stream(
                r,
                write::StreamData {
                    dict: Dict::new(),
                    data: item.clone(),
                },
            );
            array.push(Object::Ref(r));
            known.push((r, item.clone()));
            out.push(r);
        }
        if !array.is_empty() {
            dss.insert(key, Object::Array(array));
        }
        out
    }

    /// The `/ESIC` developer extension a version 1.7 document declares a
    /// security store with (ISO 32000-1 7.12's `/Extensions`; ETSI EN 319
    /// 142-1 names the prefix), added through the one extension writer
    /// ([`DocumentEditor::declare_extension`]) unless the document declares
    /// 2.0, where the store is the standard's own, or already has one.
    fn declare_esic(&mut self) {
        if self.text_version() < (2, 0) {
            self.declare_extension(&DeveloperExtension::new("ESIC", (1, 7), 5));
        }
    }

    /// 12.8.4: the catalog's `/Perms /DocMDP` names the certifying signature,
    /// which is what lets a reader find the document's certification without
    /// walking every field looking for a `/Reference`.
    fn certify(&mut self, signature: ObjRef) {
        let perms_key = self.intern(b"Perms");
        let docmdp = self.intern(b"DocMDP");
        let Some(catalog) = self.catalog() else {
            return;
        };
        let (mut perms, at) = self.dictionary_in(catalog.get(perms_key));
        perms.insert(docmdp, Object::Ref(signature));
        // An indirect `/Perms` is its own object and is written there.
        if let Some(at) = at {
            self.put(at, Object::Dict(perms));
            return;
        }
        self.update_catalog(|catalog| {
            catalog.insert(perms_key, Object::Dict(perms));
        });
    }

    /// Points an existing empty signature field at `signature`. A field that
    /// went with its page is none: the update does not have it.
    fn attach_to_field(&mut self, name: &str, signature: ObjRef) -> Result<(), SignError> {
        let settled = self.without_removed_pages();
        let field = settled
            .as_ref()
            .unwrap_or(self)
            .fields()
            .into_iter()
            .find(|field| field.name == name)
            .ok_or_else(|| SignError::NoSuchField(name.to_string()))?;
        if field.kind != crate::form::FieldKind::Signature {
            return Err(SignError::NotASignatureField(name.to_string()));
        }
        let value = self.intern(b"V");
        let Some(Object::Dict(mut dict)) = self.get(field.reference) else {
            return Err(SignError::NoSuchField(name.to_string()));
        };
        // Overwriting a signature destroys the evidence it was, and a caller
        // who wanted a second one meant a second field.
        if dict.get(value).is_some() {
            return Err(SignError::FieldAlreadySigned(name.to_string()));
        }
        dict.insert(value, Object::Ref(signature));
        self.put(field.reference, Object::Dict(dict));
        self.register_signature_field(None);
        Ok(())
    }

    /// Adds an invisible signature field on the first page, pointing at
    /// `signature`.
    ///
    /// Invisible because its `/Rect` is zero, for a caller who asked for a
    /// signature and no seal; an empty rectangle where a seal should be is
    /// worse than nothing visible at all. [`SigningTarget::NewVisibleField`]
    /// is the one that draws.
    ///
    /// `/F 132` is Print and Locked (12.5.3 Table 165, bits 3 and 8), the
    /// convention invisible signatures carry. This comment said until
    /// September 2026 that it was "12.5.3's NoView bit", which is bit 6 and
    /// 32; nothing was ever hidden by a flag, only by the empty rectangle.
    fn attach_to_new_field(&mut self, name: &str, signature: ObjRef) -> Result<(), SignError> {
        let page = self.page_ref(0).ok_or(SignError::NoPages)?;
        let widget = self.allocate();

        let dict = self.signature_widget(
            name,
            page,
            Object::Array(vec![Object::Int(0); 4]),
            132,
            signature,
        );
        self.put(widget, Object::Dict(dict));

        self.append_to_page_annots(page, widget);
        self.register_signature_field(Some(widget));
        Ok(())
    }

    /// A signature field merged with its widget (12.7.4.5, 12.7.3.3).
    fn signature_widget(
        &self,
        name: &str,
        page: ObjRef,
        rect: Object,
        flags: i64,
        signature: ObjRef,
    ) -> Dict {
        let mut dict = Dict::new();
        dict.insert(Name::TYPE, Object::Name(self.intern(b"Annot")));
        dict.insert(
            self.intern(b"Subtype"),
            Object::Name(self.intern(b"Widget")),
        );
        dict.insert(self.intern(b"FT"), Object::Name(self.intern(b"Sig")));
        dict.insert(
            self.intern(b"T"),
            // 12.7.3.1 Table 226: `/T` is a text string, and the name a
            // later `fields()` matches is its decoding.
            Object::String(encode_text_string(name, self.text_version())),
        );
        dict.insert(self.intern(b"Rect"), rect);
        dict.insert(self.intern(b"F"), Object::Int(flags));
        dict.insert(self.intern(b"P"), Object::Ref(page));
        dict.insert(self.intern(b"V"), Object::Ref(signature));
        dict
    }

    /// Adds a signature field whose widget draws a seal, pointing at
    /// `signature`.
    ///
    /// Everything that can refuse — the page, the rectangle, the image — is
    /// checked before anything is written. The appearance is built by
    /// [`crate::appearance::signature`], beside the synthesis every other
    /// annotation's appearance comes from, and it is an object of the same
    /// update as the signature dictionary, with the layers round it where they
    /// are asked for: the `/ByteRange` covers it.
    fn attach_to_new_visible_field(
        &mut self,
        name: &str,
        seal: &Seen<'_>,
        signature: ObjRef,
    ) -> Result<(), SignError> {
        let page = self
            .page_ref(seal.page)
            .ok_or(SignError::NoSuchPage(seal.page))?;
        let rect = super::forms::usable_rect(seal.rect).ok_or(SignError::RectUnusable)?;
        let look = seal.appearance;
        let image = look.image.as_ref().map(|image| self.signature_image(image));
        let logo = look.logo.as_ref().map(|logo| self.signature_image(logo));
        let (image, logo) = (image.transpose()?, logo.transpose()?);

        let mut placed = |made: Option<(write::StreamData, u32, u32)>, place| {
            made.map(|(stream, width, height)| Picture {
                object: self.put_new_stream(stream),
                pixels: (width, height),
                place,
            })
        };
        let image = placed(image, look.image_place);
        let logo = placed(logo, look.logo_place);
        let beside = match look.image_place {
            SignaturePlace::Behind => SignaturePlace::Left,
            place => place,
        };
        let shown = seal.name.as_deref().filter(|_| look.large_name);
        let size = (rect.x1 - rect.x0, rect.y1 - rect.y0);
        let mut unwritable = Vec::new();
        let form = appearance::signature(
            &self.doc,
            &Seal {
                size,
                lines: &seal.lines,
                image,
                logo,
                name: shown.map(|name| (name, beside)),
            },
            &mut unwritable,
        );
        let mut form_ref = self.put_new_stream(form);
        if look.layered {
            let blank = self.put_new_stream(appearance::blank(&self.doc));
            let shown = [("n0", blank), ("n2", form_ref)];
            let layers = self.put_new_stream(appearance::layers(&self.doc, size, &shown));
            let whole = appearance::layers(&self.doc, size, &[("FRM", layers)]);
            form_ref = self.put_new_stream(whole);
        }

        let widget = self.allocate();
        let mut dict = self.signature_widget(
            name,
            page,
            Object::Array(vec![
                Object::Real(rect.x0),
                Object::Real(rect.y0),
                Object::Real(rect.x1),
                Object::Real(rect.y1),
            ]),
            // 12.5.3 Table 165: Print, so the seal is on paper too.
            4,
            signature,
        );
        let mut ap = Dict::new();
        ap.insert(self.intern(b"N"), Object::Ref(form_ref));
        dict.insert(self.intern(b"AP"), Object::Dict(ap));
        self.put(widget, Object::Dict(dict));

        // Ruling 10: a character the seal drew as `?` is named against the
        // widget it was drawn in.
        if !unwritable.is_empty() {
            let mut sink = crate::warn::WarningSink::new();
            sink.set_context(Some(widget));
            for character in unwritable {
                sink.warn(
                    0,
                    crate::warn::WarningKind::FieldCharacterUnrepresentable { character },
                );
            }
            self.doc.absorb(sink);
        }

        self.append_to_page_annots(page, widget);
        self.register_signature_field(Some(widget));
        Ok(())
    }

    /// `stream` as an object of its own.
    fn put_new_stream(&mut self, stream: write::StreamData) -> ObjRef {
        let object = self.allocate();
        self.put_stream(object, stream);
        object
    }

    /// An image XObject (8.9.5) for a seal, or the reason it is not one.
    ///
    /// The editor's minimal counterpart of `DocumentBuilder::add_image`: a
    /// JPEG placed as it is with its shape read from its own frame header,
    /// and eight-bit samples placed as they are.
    fn signature_image(
        &self,
        image: &SignatureImage,
    ) -> Result<(crate::write::StreamData, u32, u32), SignError> {
        let mut dict = Dict::new();
        dict.insert(Name::TYPE, Object::Name(self.intern(b"XObject")));
        dict.insert(self.intern(b"Subtype"), Object::Name(self.intern(b"Image")));
        let (width, height, space, data): (u32, u32, &[u8], Vec<u8>) = match image {
            SignatureImage::Jpeg(bytes) => {
                let (width, height, components) =
                    crate::build::jpeg_shape(bytes).ok_or(SignError::ImageUnusable)?;
                dict.insert(Name::FILTER, Object::Name(self.intern(b"DCTDecode")));
                let space: &[u8] = match components {
                    1 => b"DeviceGray",
                    4 => b"DeviceCMYK",
                    _ => b"DeviceRGB",
                };
                if crate::build::jpeg_complemented(bytes) {
                    let decode = crate::build::complemented_decode();
                    dict.insert(self.intern(b"Decode"), decode);
                }
                (width, height, space, bytes.clone())
            }
            SignatureImage::Gray8 {
                width,
                height,
                data,
            }
            | SignatureImage::Rgb8 {
                width,
                height,
                data,
            } => {
                let gray = matches!(image, SignatureImage::Gray8 { .. });
                let per_pixel: u64 = if gray { 1 } else { 3 };
                let expected = u64::from(*width)
                    .saturating_mul(u64::from(*height))
                    .saturating_mul(per_pixel);
                let expected = usize::try_from(expected).map_err(|_| SignError::ImageUnusable)?;
                let samples = data.get(..expected).ok_or(SignError::ImageUnusable)?;
                let space: &[u8] = if gray { b"DeviceGray" } else { b"DeviceRGB" };
                (*width, *height, space, samples.to_vec())
            }
        };
        if width == 0 || height == 0 {
            return Err(SignError::ImageUnusable);
        }
        dict.insert(self.intern(b"Width"), Object::Int(i64::from(width)));
        dict.insert(self.intern(b"Height"), Object::Int(i64::from(height)));
        dict.insert(self.intern(b"BitsPerComponent"), Object::Int(8));
        dict.insert(self.intern(b"ColorSpace"), Object::Name(self.intern(space)));
        Ok((crate::write::StreamData { dict, data }, width, height))
    }

    pub(super) fn append_to_page_annots(&mut self, page: ObjRef, widget: ObjRef) {
        let Some(Object::Dict(mut dict)) = self.get(page) else {
            return;
        };
        // `/Annots` may be the array itself or a reference to one, and the two
        // are written back to different objects.
        if self.push_to_list(&mut dict, self.intern(b"Annots"), Object::Ref(widget)) {
            self.put(page, Object::Dict(dict));
        }
    }

    /// Has the form say that it has a signature field, bit 1 of `/SigFlags` (12.7.2
    /// Table 219).
    pub(super) fn say_signature_fields(&mut self) {
        let Some((home, mut form)) = self.acroform() else {
            return;
        };
        let key = self.intern(b"SigFlags");
        let flags = integer_at(self, &form, key).unwrap_or(0);
        if flags & 1 == 0 {
            form.insert(key, Object::Int(flags | 1));
            self.put_acroform(home, form);
        }
    }

    /// Adds `widget` to `/Fields` and sets `/SigFlags`, in one update.
    ///
    /// 12.7.2 Table 218: `/SigFlags` bit 1 says the document has a signature
    /// and bit 2 says it must only ever be saved incrementally. Both, because
    /// both are true of a file this method produced.
    fn register_signature_field(&mut self, widget: Option<ObjRef>) {
        let Some((home, mut form)) = self.acroform() else {
            return;
        };
        if let Some(widget) = widget {
            let fields = self.intern(b"Fields");
            let (mut list, _) = self.list_in(form.get(fields));
            list.push(Object::Ref(widget));
            form.insert(fields, Object::Array(list));
        }
        let flags = self.intern(b"SigFlags");
        form.insert(flags, Object::Int(3));
        self.put_acroform(home, form);
    }
}

/// A visible signature: what it draws, and on which page and where on it.
struct Seen<'a> {
    page: u32,
    rect: Rect,
    appearance: &'a SignatureAppearance,
    lines: Vec<String>,
    name: Option<String>,
}

/// The seal's text, from the request's own entries — who, when, why, where —
/// so that what the seal says and what the signature dictionary says are one
/// statement rather than two that can drift.
fn seal_lines(request: &SigningRequest<'_>, look: &SignatureAppearance) -> Vec<String> {
    let line = |line: &SignatureLine| {
        let date = request.signed_at.map(crate::sign::display_date);
        let (label, stated) = match line {
            SignatureLine::Name => ("Digitally signed by ", request.name.as_deref()),
            SignatureLine::Date => ("Date: ", date.as_deref()),
            SignatureLine::Reason => ("Reason: ", request.reason.as_deref()),
            SignatureLine::Location => ("Location: ", request.location.as_deref()),
            SignatureLine::Contact => ("Contact: ", request.contact.as_deref()),
        };
        match (stated, look.labels) {
            (Some(stated), true) => Some(format!("{label}{}", one_line(stated))),
            (Some(stated), false) => Some(one_line(stated)),
            // That it is a signature is said of one that nobody has a name for.
            (None, true) if *line == SignatureLine::Name => Some("Digitally signed".to_owned()),
            (None, _) => None,
        }
    };
    look.lines.iter().filter_map(line).collect()
}

/// `text` on one line: a control character in a caller's string becomes a space,
/// because a line break inside a literal string is a byte a content stream draws
/// as nothing, and silently dropping it would run two words together.
fn one_line(text: &str) -> String {
    let shown = |c: char| if c.is_control() { ' ' } else { c };
    text.chars().map(shown).collect()
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::Arc;

    use super::*;
    use crate::sign::{DigestAlgorithm, SignRefused, Timestamper};
    use crate::written_support::authored;
    use crate::{DocumentBuilder, NewField, NewFieldKind};

    /// A host that says no the first time it is asked.
    struct Locked(Cell<bool>);

    impl Signer for Locked {
        fn digest_algorithm(&self) -> DigestAlgorithm {
            DigestAlgorithm::Sha256
        }

        fn sign(&self, _: &[u8]) -> Result<Vec<u8>, SignRefused> {
            if self.0.replace(false) {
                return Err(SignRefused::new("locked"));
            }
            Ok(vec![0x30, 0x03, 0x02, 0x01, 0x01])
        }
    }

    impl Timestamper for Locked {
        fn digest_algorithm(&self) -> DigestAlgorithm {
            Signer::digest_algorithm(self)
        }

        fn timestamp(&self, digest: &[u8]) -> Result<Vec<u8>, SignRefused> {
            self.sign(digest)
        }
    }

    const SEAL: Rect = Rect {
        x0: 20.0,
        y0: 20.0,
        x1: 120.0,
        y1: 60.0,
    };

    /// A page with a place for a signature.
    fn form() -> DocumentEditor {
        let mut builder = DocumentBuilder::with_version(2, 0);
        builder.add_page(200.0, 100.0, |_| {});
        let doc = authored("a page", builder.finish());
        let mut editor = DocumentEditor::new(Arc::new(doc));
        let field = NewFieldKind::Signature {
            page: 0,
            rect: SEAL,
        };
        let added = editor.add_field(&NewField::new("Tenant", field));
        added.expect("a field");
        editor
    }

    fn update() -> WriteOptions {
        WriteOptions {
            mode: WriteMode::Incremental,
            ..WriteOptions::default()
        }
    }

    /// The field that is there, a new one that is not seen, and one that is.
    fn targets() -> [SigningTarget; 3] {
        let name = || "Witness".to_owned();
        [
            SigningTarget::Field("Tenant".to_owned()),
            SigningTarget::NewInvisibleField { name: name() },
            SigningTarget::NewVisibleField {
                name: name(),
                page: 0,
                rect: SEAL,
                appearance: SignatureAppearance::new(),
            },
        ]
    }

    /// Where the host says no, or its answer has no room, the next that is asked for is the one
    /// that would have been: no field is signed already that nothing signed, and none is there
    /// twice.
    #[test]
    fn a_signature_that_was_refused_can_be_asked_for_again() {
        let (options, label) = (update(), "a page that is signed");
        for target in targets() {
            let open = Locked(Cell::new(false));
            let request = SigningRequest::new(target.clone(), &open);
            let at_once = form().save_signed(&options, &request).expect("it signs");
            authored(label, at_once.clone());

            let mut editor = form();
            let untouched = editor.save(&options);
            let locked = Locked(Cell::new(true));
            let mut request = SigningRequest::new(target, &locked);
            let refused = editor.save_signed(&options, &request);
            let says = SignRefused::new("locked");
            assert_eq!(refused, Err(SignError::SignerRefused(says)));
            assert!(editor.save(&options) == untouched);

            let reserve = std::mem::replace(&mut request.reserve, 4);
            let refused = editor.save_signed(&options, &request);
            let short = SignError::ReserveTooSmall {
                needed: 5,
                reserved: 4,
            };
            assert_eq!(refused, Err(short));
            request.reserve = reserve;
            assert!(editor.save_signed(&options, &request) == Ok(at_once));
        }

        let locked = Locked(Cell::new(true));
        let request = TimestampRequest::new(SigningTarget::Field("Tenant".to_owned()), &locked);
        let mut editor = form();
        assert!(editor.save_timestamped(&options, &request).is_err());
        let stamped = editor.save_timestamped(&options, &request);
        authored(label, stamped.expect("it is stamped"));
    }

    /// Holds `sign` to leave the editor it is given as it was: a plain save after it is the one
    /// that it would have been before it, what was worked out of the editor's state is of the
    /// state it is in, and signing again makes the same file. What the document sheds as it is
    /// saved is in no signed file either.
    #[track_caller]
    fn leaves_it(sign: impl Fn(&mut DocumentEditor) -> Result<Vec<u8>, SignError>) {
        const LOOSE: &[u8] = b"nothing leads here";
        let mut editor = form();
        let own = editor.allocate();
        let loose = PdfString::literal(LOOSE.to_vec());
        editor.put(own, Object::String(loose));
        editor.shed_loose();
        let saves = |editor: &DocumentEditor| {
            let options = [update(), WriteOptions::default()];
            options.map(|options| editor.save(&options))
        };
        let (was, state) = (saves(&editor), editor.revision());

        let signed = sign(&mut editor).expect("it signs");
        assert!(!signed.windows(LOOSE.len()).any(|part| part == LOOSE));
        assert!(saves(&editor) == was, "it saves something else");
        assert_eq!(editor.revision(), state);
        assert!(sign(&mut editor) == Ok(signed), "it signs another");
    }

    /// **A signing is a save**: what it writes of the form and of the catalog is in the file
    /// alone.
    #[test]
    fn a_signing_leaves_the_editor_as_it_was() {
        let open = Locked(Cell::new(false));
        for target in targets() {
            let mut request = SigningRequest::new(target, &open);
            request.certification = Some(crate::Certification::FormFillAndSigning);
            leaves_it(|editor| editor.save_signed(&update(), &request));
        }
        let request = TimestampRequest::new(SigningTarget::Field("Tenant".to_owned()), &open);
        leaves_it(|editor| editor.save_timestamped(&update(), &request));
    }
}
