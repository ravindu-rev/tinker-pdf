//! Small PDFs, written object by object.

/// A PDF of `objects`, numbered from 1, whose first is its catalog.
pub fn pdf(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (nth, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", nth + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let table = out.len();
    let size = objects.len() + 1;
    out.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    let trailer = format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n");
    out.extend_from_slice(trailer.as_bytes());
    out
}

/// `text` as an object.
pub fn object(text: impl AsRef<str>) -> Vec<u8> {
    text.as_ref().as_bytes().to_vec()
}

/// A stream of `data`, with `dict` in its dictionary beside its length.
pub fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"\nendstream");
    out
}

/// A PDF of one page 200 points square, `catalog` in its catalog and `page` in its page, and
/// after those `more`, from object 4 on.
pub fn one_page(catalog: &str, page: &str, more: Vec<Vec<u8>>) -> Vec<u8> {
    let mut objects = vec![
        object(format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>")),
        object("<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
        object(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] {page} >>"
        )),
    ];
    objects.extend(more);
    pdf(&objects)
}

/// A PDF of one page whose objects from 4 on are `more`, which are no part of it.
pub fn with_objects(more: Vec<Vec<u8>>) -> Vec<u8> {
    one_page("", "", more)
}

/// `file` with an update that says nothing of any object, chained to what it updates.
pub fn updated(mut file: Vec<u8>) -> Vec<u8> {
    let marker = b"startxref\n";
    let at = file
        .windows(marker.len())
        .rposition(|window| window == marker)
        .expect("the file says where its table is");
    let said = &file[at + marker.len()..];
    let said: String = said
        .iter()
        .map(|byte| char::from(*byte))
        .take_while(char::is_ascii_digit)
        .collect();
    let table = file.len();
    let update = format!(
        "xref\n0 0\ntrailer\n<< /Size 9 /Root 1 0 R /Prev {said} >>\nstartxref\n{table}\n%%EOF\n"
    );
    file.extend_from_slice(update.as_bytes());
    file
}
