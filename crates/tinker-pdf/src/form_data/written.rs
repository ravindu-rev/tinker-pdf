//! A whole FDF file, written (12.7.7.2, 12.7.7.3).

use std::collections::HashMap;
use std::sync::Arc;

use tinker_pdf_cos::write::write_object;
use tinker_pdf_cos::{
    encode_text_string, CosDocument, DocumentEditor, FieldValue, FlagChange, NameTable, Object,
    PdfString,
};

use super::applied::{Looks, Names, Said};
use super::fdf::{write_names, Beside};
use super::file::{ButtonLooks, FdfData, FdfField, FdfFile, FdfNamedFile, FdfObject, FdfScripts};
use super::pages::{FdfNamedPage, FdfPage, FdfTemplate};
use super::{fdf_fields, write_fdf_node, write_name, write_string, FieldData};

impl FdfFile {
    /// Writes this as an FDF file (12.7.7): the values as [`FormData::to_fdf`] writes them,
    /// and beside them all that this file says.
    ///
    /// It reads as this file does, whichever encoding this one was read in, but for what this
    /// one had that was not read. What this one says of a name several times is there once, as
    /// what is left of it all, and a field of which it says something and no value is among
    /// those of [`FdfFile::data`] without one, and those of a template among
    /// [`FdfTemplate::values`]. A page of no template is not there.
    ///
    /// [`FormData::to_fdf`]: super::FormData::to_fdf
    ///
    /// ```
    /// # use tinker_pdf::form_data::FdfFile;
    /// // What a server answers that a form was sent to.
    /// let mut answer = FdfFile::default();
    /// answer.status = Some("Thank you".to_string());
    /// answer.target = Some("_blank".to_string());
    /// let file = answer.to_fdf();
    /// assert!(file.starts_with(b"%FDF-"));
    /// assert_eq!(FdfFile::read(&file)?, answer);
    /// # Ok::<(), tinker_pdf::form_data::FormDataError>(())
    /// ```
    #[must_use]
    pub fn to_fdf(&self) -> Vec<u8> {
        let mut sheet = Sheet::default();
        let pages = sheet.pages(&self.pages);
        sheet.fields(&self.data.fields, &self.fields);

        let source = self.document.as_ref();
        let source = source.filter(|file| self.data.source.as_ref() == Some(&file.name));
        if let Some(source) = source {
            sheet.beside.source = Some(sheet.file(source, "application/pdf"));
        }
        let mut entries = Vec::new();
        if let Some(id) = &self.id {
            entries.extend_from_slice(b" /ID [");
            for part in id {
                write_string(&mut entries, &PdfString::literal(part.clone()));
            }
            entries.push(b']');
        }
        for (key, text) in [("Status", &self.status), ("Target", &self.target)] {
            if let Some(text) = text {
                write_text(&mut entries, key, text);
            }
        }
        if self.target.is_some() {
            sheet.beside.is_of((1, 4));
        }
        if let Some(differences) = &self.differences {
            write_entry(&mut entries, "Differences", &sheet.data(differences, None));
            sheet.beside.is_of((1, 4));
        }
        if !self.embedded.is_empty() {
            entries.extend_from_slice(b" /EmbeddedFDFs [");
            for file in &self.embedded {
                entries.push(b' ');
                entries.extend(sheet.file(file, "application/vnd.fdf"));
            }
            entries.extend_from_slice(b" ]");
            sheet.beside.is_of((1, 4));
        }
        entries.extend(sheet.scripts(&self.scripts));
        if let Some(annotations) = &self.annotations {
            entries.extend(annotations.entry(&mut sheet.beside));
        }
        entries.extend(pages);
        sheet.beside.entries = entries;
        self.data.to_fdf_with(sheet.beside)
    }
}

/// Writes an entry whose value is `value` after what is there.
fn write_entry(out: &mut Vec<u8>, key: &str, value: &[u8]) {
    out.extend(format!(" /{key} ").into_bytes());
    out.extend_from_slice(value);
}

/// The same for a text string.
fn write_text(out: &mut Vec<u8>, key: &str, text: &str) {
    write_entry(out, key, b"");
    write_string(out, &encode_text_string(text, (1, 7)));
}

/// A file that is being written.
#[derive(Default)]
struct Sheet {
    beside: Beside,
    /// The documents that something of it is in, by where they are held.
    views: HashMap<*const CosDocument, DocumentEditor>,
    /// The values that stand in place in what is written, by where that holds them, each with
    /// the number of the one object that it is here.
    made: HashMap<*const Object, u32>,
}

impl Sheet {
    /// What names the copy of `object` here.
    fn object(&mut self, object: &FdfObject) -> Vec<u8> {
        if let Object::Ref(_) = &*object.value {
            return self.copy(&object.document, &object.value);
        }
        let place = Arc::as_ptr(&object.value);
        let made = self.made.get(&place).copied().unwrap_or_else(|| {
            let copy = self.copy(&object.document, &object.value);
            let made = self.beside.object(copy);
            self.made.insert(place, made);
            made
        });
        format!("{made} 0 R").into_bytes()
    }

    /// `value`, one of `document`, in the syntax of the file.
    fn copy(&mut self, document: &Arc<CosDocument>, value: &Object) -> Vec<u8> {
        let view = self.views.entry(Arc::as_ptr(document));
        let view = view.or_insert_with(|| DocumentEditor::new(Arc::clone(document)));
        // What is in a file of this kind is of the version that this one is.
        if document.header_version().is_some() {
            self.beside.is_of(view.text_version());
        }
        self.beside.copy_of(view, value)
    }

    /// What names the stream that `data` is here, a file of `media_type` where that is there.
    fn data(&mut self, data: &FdfData, media_type: Option<&str>) -> Vec<u8> {
        if let Some((document, stream)) = data.stream() {
            return self.copy(document, &Object::Ref(stream));
        }
        let data = data.read().unwrap_or_default();
        let stream = match media_type {
            Some(media_type) => self.beside.contents(media_type, &data),
            None => self.beside.stream("", &data),
        };
        format!("{stream} 0 R").into_bytes()
    }

    /// The specification of `file` (7.11.3), a file of `media_type`: where the file is with it an
    /// object of its own, as Table 44 has one.
    fn file(&mut self, file: &FdfNamedFile, media_type: &str) -> Vec<u8> {
        let mut specification = b"<< ".to_vec();
        if file.is_url {
            specification.extend_from_slice(b"/Type /Filespec /FS /URL");
            write_text(&mut specification, "F", &file.name);
        } else {
            write_names(&mut specification, &file.name);
            // `/UF`.
            self.beside.is_of((1, 7));
        }
        let Some(data) = &file.data else {
            specification.extend_from_slice(b" >>");
            return specification;
        };
        let stream = self.data(data, Some(media_type));
        specification.extend_from_slice(b" /EF <<");
        write_entry(&mut specification, "F", &stream);
        write_entry(&mut specification, "UF", &stream);
        specification.extend_from_slice(b" >> >>");
        self.beside.is_of((1, 4));
        format!("{} 0 R", self.beside.object(specification)).into_bytes()
    }

    /// Has the list of `values` that is written next have beside them what `fields` say.
    fn fields(&mut self, values: &[FieldData], fields: &[FdfField]) {
        let mut places: HashMap<&str, usize> = HashMap::new();
        for (at, field) in values.iter().enumerate() {
            places.entry(&field.name).or_insert(at);
        }
        let names = Names::of(&[], fields);
        let mut files: HashMap<&str, &FdfNamedFile> = HashMap::new();
        for (name, said) in &names.said {
            files.extend(said.file.map(|file| (*name, file)));
            let entries = self.of_a_field(said);
            if entries.is_empty() {
                continue;
            }
            match places.get(name) {
                Some(at) => {
                    self.beside.said.insert(*at, entries);
                }
                None => self.beside.others.push(((*name).to_owned(), entries)),
            }
        }
        for (at, field) in values.iter().enumerate() {
            let FieldValue::Text(path) = &field.value else {
                continue;
            };
            let file = files.get(field.name.as_str());
            if let Some(file) = file.filter(|file| file.name == *path) {
                let file = self.file(file, "application/octet-stream");
                self.beside.fields.insert(at, [&b"/V "[..], &file].concat());
            }
        }
    }

    /// The entry `/Pages` (Table 248), where there is one that is made of something.
    fn pages(&mut self, pages: &[FdfPage]) -> Vec<u8> {
        let mut out = Vec::new();
        for page in pages.iter().filter(|page| !page.templates.is_empty()) {
            let start: &[u8] = match out.is_empty() {
                true => b" /Pages [",
                false => b"",
            };
            out.extend_from_slice(start);
            out.extend_from_slice(b" << /Templates [");
            for template in &page.templates {
                out.push(b' ');
                out.extend(self.template(template));
            }
            out.extend_from_slice(b" ]");
            if let Some(info) = &page.info {
                write_entry(&mut out, "Info", &self.object(info));
            }
            out.extend_from_slice(b" >>");
        }
        if !out.is_empty() {
            out.extend_from_slice(b" ]");
            self.beside.has_pages = true;
            self.beside.is_of((1, 3));
        }
        out
    }

    /// The dictionary of a template (Table 249).
    fn template(&mut self, template: &FdfTemplate) -> Vec<u8> {
        let mut out = b"<<".to_vec();
        write_entry(&mut out, "TRef", &self.named_page(&template.page));
        self.fields(&template.values, &template.fields);
        // Its fields are named, and stand in objects of their own.
        let mut roots = Vec::new();
        fdf_fields(&template.values, &mut self.beside, |root| {
            let mut field = Vec::new();
            write_fdf_node(&mut field, root);
            roots.push(field);
        });
        if !roots.is_empty() {
            out.extend_from_slice(b" /Fields [");
            for root in roots {
                out.extend(format!(" {} 0 R", self.beside.object(root)).into_bytes());
            }
            out.extend_from_slice(b" ]");
        }
        if !template.is_renamed {
            write_entry(&mut out, "Rename", b"false");
        }
        out.extend_from_slice(b" >>");
        out
    }

    /// The dictionary that refers to `page` (Table 250).
    fn named_page(&mut self, page: &FdfNamedPage) -> Vec<u8> {
        let mut out = b"<< /Name ".to_vec();
        write_string(&mut out, &PdfString::literal(page.name.clone()));
        if let Some(file) = &page.file {
            write_entry(&mut out, "F", &self.file(file, "application/pdf"));
        }
        out.extend_from_slice(b" >>");
        out
    }

    /// The entry `key` of a button that has these looks, each of which `write` writes.
    fn looks<T>(
        &mut self,
        key: &str,
        looks: &ButtonLooks<T>,
        write: impl Fn(&mut Sheet, &T) -> Vec<u8>,
    ) -> Vec<u8> {
        let mut out = Vec::new();
        write_entry(&mut out, key, b"<<");
        for (key, look) in [
            ("N", Some(&looks.normal)),
            ("R", looks.rollover.as_ref()),
            ("D", looks.down.as_ref()),
        ] {
            if let Some(look) = look {
                write_entry(&mut out, key, &write(self, look));
            }
        }
        out.extend_from_slice(b" >>");
        out
    }

    /// The entries of what is `said` of a field beside its value (Table 246).
    fn of_a_field(&mut self, said: &Said<'_>) -> Vec<u8> {
        let mut out = Vec::new();
        for (change, [all, set, clear]) in [
            (said.flags, ["Ff", "SetFf", "ClrFf"]),
            (said.widget_flags, ["F", "SetF", "ClrF"]),
        ] {
            let entries = match change {
                None => String::new(),
                Some(FlagChange::To(flags)) => format!(" /{all} {flags}"),
                Some(FlagChange::By {
                    set: on,
                    clear: off,
                }) => {
                    format!(" /{set} {on} /{clear} {off}")
                }
            };
            out.extend(entries.into_bytes());
        }
        if let Some(options) = said.options {
            out.extend_from_slice(b" /Opt [");
            for option in options {
                let text = encode_text_string(&option.text, (1, 7));
                out.push(b' ');
                match &option.appearance {
                    None => write_string(&mut out, &text),
                    Some(appearance) => {
                        out.push(b'[');
                        write_string(&mut out, &text);
                        write_string(&mut out, &PdfString::literal(appearance.clone()));
                        out.push(b']');
                    }
                }
            }
            out.extend_from_slice(b" ]");
        }
        if let Some(rich) = said.rich_text {
            write_text(&mut out, "RV", rich);
            self.beside.is_of((1, 5));
        }
        match said.looks {
            Some(Looks::Forms(looks)) => out.extend(self.looks("AP", looks, Sheet::object)),
            Some(Looks::Pages(pages)) => {
                out.extend(self.looks("APRef", pages, Sheet::named_page));
                self.beside.is_of((1, 3));
            }
            None => {}
        }
        if let Some(fit) = said.icon_fit {
            let names = NameTable::new();
            out.extend_from_slice(b" /IF ");
            write_object(&mut out, &Object::Dict(fit.entries(&names)), &names);
            self.beside.is_of((1, 3));
        }
        if let Some(action) = said.action {
            write_entry(&mut out, "A", &self.object(action));
        }
        if let Some(events) = said.events {
            out.extend_from_slice(b" /AA <<");
            for (event, action) in events {
                let key = String::from_utf8_lossy(event.key());
                write_entry(&mut out, &key, &self.object(action));
            }
            out.extend_from_slice(b" >>");
        }
        out
    }

    /// The entry `/JavaScript` (Table 245), where there is a script.
    fn scripts(&mut self, scripts: &FdfScripts) -> Vec<u8> {
        if *scripts == FdfScripts::default() {
            return Vec::new();
        }
        self.beside.is_of((1, 4));
        let mut out = b" /JavaScript <<".to_vec();
        for (key, script) in [
            ("Before", &scripts.before),
            ("After", &scripts.after),
            ("AfterPermsReady", &scripts.after_permissions),
        ] {
            if let Some(script) = script {
                write_text(&mut out, key, script);
            }
        }
        if scripts.after_permissions.is_some() {
            self.beside.is_of((1, 6));
        }
        if !scripts.document.is_empty() {
            out.extend_from_slice(b" /Doc [");
            for (name, script) in &scripts.document {
                out.push(b' ');
                write_name(&mut out, name.as_bytes());
                out.push(b' ');
                write_string(&mut out, &encode_text_string(script, (1, 7)));
            }
            out.extend_from_slice(b" ]");
        }
        out.extend_from_slice(b" >>");
        out
    }
}

#[cfg(test)]
mod tests {
    use tinker_pdf_cos::appearance::IconFit;
    use tinker_pdf_cos::{FieldEvent, ObjRef};

    use super::*;
    use crate::form_data::{ButtonLooks, FdfField, FdfOption, FormData};
    use crate::Document;

    /// What is written of `file` up to its table, but for the header.
    fn said(file: &FdfFile) -> String {
        let written = file.to_fdf();
        let said = String::from_utf8_lossy(&written);
        let said = said.split_once("1 0 obj\n").expect("its catalogue").1;
        said.split_once("xref").expect("its table").0.to_owned()
    }

    fn field(change: impl FnOnce(&mut FdfField)) -> FdfFile {
        let mut field = FdfField::new("a.b");
        change(&mut field);
        let mut file = FdfFile::default();
        file.fields.push(field);
        file
    }

    #[test]
    fn a_file_that_says_no_more_than_its_values_is_theirs() {
        let mut file = FdfFile::default();
        assert_eq!(file.to_fdf(), FormData::default().to_fdf());
        file.data.source = Some("form.pdf".to_owned());
        assert_eq!(file.to_fdf(), file.data.to_fdf());
        // A field of which nothing is said is none, and a document that is not the one the
        // values are for is not said.
        file.fields.push(FdfField::new("a"));
        file.document = Some(FdfNamedFile::new("another.pdf").with_data("%PDF"));
        assert_eq!(file.to_fdf(), file.data.to_fdf());
    }

    /// Each entry is spelt as Tables 243 to 247 have it, and the version is the one that the
    /// latest of them is of.
    #[test]
    fn each_entry_is_written_as_the_standard_has_it() {
        let written = |change: fn(&mut FdfField)| said(&field(change));
        assert_eq!(
            written(|field| field.flags = Some(FlagChange::To(3))),
            "<< /FDF << /Fields [ << /T (a) /Kids [ << /T (b) /Ff 3 >> ] >> ] >> >>\nendobj\n"
        );
        let flags = FlagChange::By { set: 2, clear: 1 };
        for (of_the_field, of_its_widgets, entries) in [
            (Some(flags), None, " /SetFf 2 /ClrFf 1"),
            (None, Some(flags), " /SetF 2 /ClrF 1"),
            (None, Some(FlagChange::To(4)), " /F 4"),
        ] {
            let said = said(&field(|field| {
                (field.flags, field.widget_flags) = (of_the_field, of_its_widgets);
            }));
            assert!(said.contains(&format!("/T (b){entries} >>")), "{said}");
        }
        let options = written(|field| {
            let appearance = Some(b"/Helv 9 Tf".to_vec());
            let of = |text: &str, appearance| FdfOption {
                text: text.to_owned(),
                appearance,
            };
            field.options = Some(vec![of("one", None), of("two", appearance)]);
        });
        assert!(options.contains("/T (b) /Opt [ (one) [(two)(/Helv 9 Tf)] ] >>"));
        let rich = written(|field| field.rich_text = Some("<p>a</p>".to_owned()));
        assert!(rich.starts_with("<< /Version /1.5 /FDF"));
        assert!(rich.contains("/T (b) /RV (<p>a</p>) >>"));
        let fit = written(|field| field.icon_fit = Some(IconFit::default()));
        assert!(fit.starts_with("<< /Version /1.3 /FDF"));
        assert!(fit.contains("/T (b) /IF <<"));

        let mut file = FdfFile {
            id: Some([b"a".to_vec(), vec![0]]),
            status: Some("b".to_owned()),
            ..FdfFile::default()
        };
        assert!(said(&file).starts_with("<< /FDF << /Fields [ ] /ID [(a)<00>] /Status (b) >> >>"));
        file.scripts.document = vec![("c d".to_owned(), "e".to_owned())];
        file.scripts.after = Some("f".to_owned());
        let scripts = "/JavaScript << /After (f) /Doc [ /c#20d (e) ] >>";
        assert!(said(&file).starts_with("<< /Version /1.4 /FDF"));
        assert!(said(&file).contains(scripts), "{}", said(&file));
        file.scripts.after_permissions = Some("g".to_owned());
        assert!(said(&file).starts_with("<< /Version /1.6 /FDF"));
        assert!(said(&file).contains("/AfterPermsReady (g) /Doc"));
    }

    /// A page is spelt as Tables 248 to 250 have it, and the list of fields that a file has beside
    /// them is not there where it is empty; the fields of a template are objects that it names.
    #[test]
    fn a_page_is_written_as_the_standard_has_it() {
        let mut template = FdfTemplate::new(FdfNamedPage::new("one"));
        let mut file = FdfFile {
            pages: vec![FdfPage::default(), FdfPage::new(vec![template.clone()])],
            ..FdfFile::default()
        };
        let one = "<< /TRef << /Name (one) >> >>";
        let expected =
            format!("<< /Version /1.3 /FDF << /Pages [ << /Templates [ {one} ] >> ] >> >>");
        assert!(said(&file).starts_with(&expected), "{}", said(&file));
        file.status = Some("ok".to_owned());
        let (before, after) = expected.split_once(" /Pages").expect("its pages");
        let expected = format!("{before} /Status (ok) /Pages{after}");
        assert!(said(&file).starts_with(&expected), "{}", said(&file));

        template.is_renamed = false;
        template.page.file = Some(FdfNamedFile::new("b.pdf"));
        template.values = ["a.b", "a.c", "d"]
            .map(|name| FieldData {
                name: name.to_owned(),
                value: FieldValue::Text("v".to_owned()),
            })
            .into();
        let mut field = FdfField::new("a");
        field.flags = Some(FlagChange::To(1));
        template.fields.push(field);
        file = FdfFile {
            pages: vec![FdfPage::new(vec![template])],
            ..FdfFile::default()
        };
        file.data.fields.push(FieldData {
            name: "e".to_owned(),
            value: FieldValue::None,
        });
        let written = said(&file);
        let own = "/FDF << /Fields [ << /T (e) >> ] /Pages [ << /Templates [ << /TRef << \
                   /Name (one) /F << /Type /Filespec /F (b.pdf) /UF (b.pdf) >> >> \
                   /Fields [ 2 0 R 3 0 R ] /Rename false >> ] >> ] >>";
        assert!(written.contains(own), "{written}");
        let fields =
            "2 0 obj\n<< /T (a) /Ff 1 /Kids [ << /T (b) /V (v) >> << /T (c) /V (v) >> ] >>\n\
                      endobj\n3 0 obj\n<< /T (d) /V (v) >>\nendobj\n";
        assert!(written.contains(fields), "{written}");

        let written = said(&field_of_pages());
        let pages = "/T (a.b) /APRef << /N << /Name (one) >> /D << /Name (two) >> >> >>";
        assert!(written.contains(&pages.replace("a.b", "b")), "{written}");
        assert!(written.starts_with("<< /Version /1.3 /FDF"), "{written}");
    }

    /// A file of a button that looks like two pages.
    fn field_of_pages() -> FdfFile {
        field(|field| {
            field.page_looks = Some(ButtonLooks {
                normal: FdfNamedPage::new("one"),
                rollover: None,
                down: Some(FdfNamedPage::new("two")),
            });
        })
    }

    /// What several entries have of a document is copied once, and the file is of the version of
    /// that; what stands in place there is one object here for all that hold the one value.
    #[test]
    fn what_is_of_a_document_is_copied_once() {
        let document = Document::open(
            b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
              2 0 obj\n<< /Type /Pages /Kids [] /Count 0 >>\nendobj\n\
              3 0 obj\n<< /S /Named /N /NextPage >>\nendobj\n\
              4 0 obj\n<< /Subtype /Form /BBox [0 0 9 9] /Length 1 >>\nstream\nn\nendstream\n\
              endobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF"
                .to_vec(),
        );
        let document = document.expect("it opens");
        let of = |number| FdfObject::new(&document, Object::Ref(ObjRef::new(number, 0)));
        let action = document.cos().get(ObjRef::new(3, 0)).expect("the action");
        let in_place = FdfObject::new(&document, (*action).clone());
        let file = field(|field| {
            field.looks = Some(ButtonLooks {
                normal: of(4),
                rollover: None,
                down: Some(of(4)),
            });
            field.action = Some(of(3));
            field.events = Some(vec![
                (FieldEvent::Enter, in_place.clone()),
                (FieldEvent::Exit, in_place),
                (FieldEvent::Down, of(3)),
            ]);
        });
        let said = said(&file);
        assert!(said.starts_with("<< /Version /1.7 /FDF"), "{said}");
        let entries = "/T (b) /AP << /N 2 0 R /D 2 0 R >> /A 3 0 R \
                       /AA << /E 4 0 R /X 4 0 R /D 3 0 R >> >>";
        assert!(said.contains(entries), "{said}");
        assert_eq!(said.matches(" 0 obj\n").count(), 3, "{said}");
        assert_eq!(said.matches("<</S /Named/N /NextPage>>").count(), 2);
    }
}
