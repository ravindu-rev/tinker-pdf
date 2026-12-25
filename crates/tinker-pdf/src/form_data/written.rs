//! A whole FDF file, written (12.7.7.2, 12.7.7.3).

use std::collections::HashMap;
use std::sync::Arc;

use tinker_pdf_cos::write::write_object;
use tinker_pdf_cos::{
    encode_text_string, CosDocument, DocumentEditor, FieldValue, FlagChange, NameTable, Object,
    PdfString,
};

use super::applied::{Names, Said};
use super::fdf::{write_names, Beside};
use super::file::{FdfData, FdfFile, FdfNamedFile, FdfObject, FdfScripts};
use super::{write_name, write_string};

impl FdfFile {
    /// Writes this as an FDF file (12.7.7): the values as [`FormData::to_fdf`] writes them,
    /// and beside them all that this file says.
    ///
    /// It reads as this file does, whichever encoding this one was read in, but for what this
    /// one had that was not read. What this one says of a name several times is there once, as
    /// what is left of it all, and a field of which it says something and no value is among
    /// those of [`FdfFile::data`] without one.
    ///
    /// [`FormData::to_fdf`]: super::FormData::to_fdf
    #[must_use]
    pub fn to_fdf(&self) -> Vec<u8> {
        let mut sheet = Sheet::default();
        let mut places: HashMap<&str, usize> = HashMap::new();
        for (at, field) in self.data.fields.iter().enumerate() {
            places.entry(&field.name).or_insert(at);
        }
        let names = Names::of(&[], &self.fields);
        let mut files: HashMap<&str, &FdfNamedFile> = HashMap::new();
        for (name, said) in &names.said {
            files.extend(said.file.map(|file| (*name, file)));
            let entries = sheet.of_a_field(said);
            if entries.is_empty() {
                continue;
            }
            match places.get(name) {
                Some(at) => {
                    sheet.beside.said.insert(*at, entries);
                }
                None => sheet.beside.others.push(((*name).to_owned(), entries)),
            }
        }
        for (at, field) in self.data.fields.iter().enumerate() {
            let FieldValue::Text(path) = &field.value else {
                continue;
            };
            let file = files.get(field.name.as_str());
            if let Some(file) = file.filter(|file| file.name == *path) {
                let file = sheet.file(file, "application/octet-stream");
                sheet
                    .beside
                    .fields
                    .insert(at, [&b"/V "[..], &file].concat());
            }
        }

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
        if let Some(looks) = said.looks {
            out.extend_from_slice(b" /AP <<");
            for (key, look) in [
                ("N", Some(&looks.normal)),
                ("R", looks.rollover.as_ref()),
                ("D", looks.down.as_ref()),
            ] {
                if let Some(look) = look {
                    write_entry(&mut out, key, &self.object(look));
                }
            }
            out.extend_from_slice(b" >>");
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
