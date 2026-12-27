//! The production boundaries of a page (14.11.2): bleed, trim and art boxes,
//! and any of the five by name; and what a page has of the page tree written
//! on the page itself.

use std::collections::BTreeMap;

use super::DocumentEditor;
use crate::name::Name;
use crate::object::{ObjRef, Object};
use crate::pages::{self, PageBoundary};
use crate::write::long_reals;

impl DocumentEditor {
    /// Sets one of a page's five boundaries (14.11.2), in the page's own user
    /// space, on the page dictionary itself.
    ///
    /// [`DocumentEditor::set_crop_box`]'s rules, for every boundary: the
    /// rectangle is written as the caller gives it, corners ordered, and
    /// **not** clipped to the media box — 14.11.2.1 has a reader reduce a box
    /// to its intersection with the media box, and doing it here as well would
    /// mean the editor could not write the file its caller asked for. A
    /// rectangle with a coordinate that is not finite, or of no area, is
    /// refused: 7.9.5 wants two distinct corners, and a `NaN` is not a PDF
    /// number at all.
    ///
    /// Written on the page, never on a `/Pages` node: `/BleedBox`, `/TrimBox`
    /// and `/ArtBox` are not inheritable (7.7.3.3 Table 30), so that is the
    /// only place they mean anything, and a media or crop box written there
    /// overrides whatever the page inherited, which is what setting it means.
    ///
    /// Returns false, changing nothing, for a refused rectangle or a page that
    /// does not exist.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder, DocumentEditor, PageBoundary};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(600.0, 850.0, |_| {});
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// // What is shown of the page is what is left of it once it is cut, too.
    /// for boundary in [PageBoundary::CropBox, PageBoundary::TrimBox] {
    ///     assert!(editor.set_page_boundary(0, boundary, 10.0, 10.0, 590.0, 840.0));
    /// }
    /// // A box needs an area.
    /// assert!(!editor.set_page_boundary(0, PageBoundary::ArtBox, 10.0, 10.0, 10.0, 840.0));
    /// let page = pages::at(&*editor.view()?, 0).ok_or("no page")?;
    /// assert_eq!(page.boundary(PageBoundary::TrimBox), page.crop_box);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_page_boundary(
        &mut self,
        index: u32,
        boundary: PageBoundary,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
    ) -> bool {
        let _entry = self.enter("set_page_boundary");
        if ![x0, y0, x1, y1].iter().all(|v| v.is_finite()) {
            return false;
        }
        let (left, right) = (x0.min(x1), x0.max(x1));
        let (bottom, top) = (y0.min(y1), y0.max(y1));
        if right - left <= 0.0 || top - bottom <= 0.0 {
            return false;
        }
        let Some(reference) = self.page_ref(index) else {
            return false;
        };
        let Some(Object::Dict(mut dict)) = self.get(reference) else {
            return false;
        };
        dict.insert(
            self.intern(boundary.key()),
            Object::Array(vec![
                Object::Real(left),
                Object::Real(bottom),
                Object::Real(right),
                Object::Real(top),
            ]),
        );
        self.put(reference, Object::Dict(dict));
        true
    }

    /// Sets a page's `/BleedBox` (14.11.2): where its content is clipped in a
    /// production environment. See [`DocumentEditor::set_page_boundary`].
    ///
    /// A page for a printer: a sheet with three millimetres on every side that are cut off, over
    /// which its ground is drawn, and the text within another ten:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder, DocumentEditor};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(612.0, 859.0, |_| {});
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// let sheet = editor.page_box(0).ok_or("no page")?;
    /// let within = |millimetres: f64| {
    ///     let by = millimetres * 72.0 / 25.4;
    ///     [sheet.x0 + by, sheet.y0 + by, sheet.x1 - by, sheet.y1 - by]
    /// };
    /// let [cut, text] = [within(3.0), within(13.0)];
    /// editor.set_bleed_box(0, sheet.x0, sheet.y0, sheet.x1, sheet.y1);
    /// editor.set_trim_box(0, cut[0], cut[1], cut[2], cut[3]);
    /// editor.set_art_box(0, text[0], text[1], text[2], text[3]);
    /// let page = pages::at(&*editor.view()?, 0).ok_or("no page")?;
    /// assert!(page.bleed_box.width() > page.trim_box.width());
    /// assert!(page.trim_box.width() > page.art_box.width());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_bleed_box(&mut self, index: u32, x0: f64, y0: f64, x1: f64, y1: f64) -> bool {
        let _entry = self.enter("set_bleed_box");
        self.set_page_boundary(index, PageBoundary::BleedBox, x0, y0, x1, y1)
    }

    /// Sets a page's `/TrimBox` (14.11.2): the finished page after trimming.
    /// See [`DocumentEditor::set_page_boundary`].
    pub fn set_trim_box(&mut self, index: u32, x0: f64, y0: f64, x1: f64, y1: f64) -> bool {
        let _entry = self.enter("set_trim_box");
        self.set_page_boundary(index, PageBoundary::TrimBox, x0, y0, x1, y1)
    }

    /// Sets a page's `/ArtBox` (14.11.2): the extent of its meaningful
    /// content. See [`DocumentEditor::set_page_boundary`].
    pub fn set_art_box(&mut self, index: u32, x0: f64, y0: f64, x1: f64, y1: f64) -> bool {
        let _entry = self.enter("set_art_box");
        self.set_page_boundary(index, PageBoundary::ArtBox, x0, y0, x1, y1)
    }

    /// Has pages, each given by its place, state what the page tree hands them
    /// (7.7.3.4): the media box, the crop box, the rotation and the resources,
    /// each as the nearest node above the page states it.
    ///
    /// The nodes keep what they state, for the other pages under them, and an
    /// attribute that a page states itself, or that nothing above it does,
    /// stays as it is. Resources that a node holds directly are written once
    /// for all the pages given them.
    ///
    /// Returns those of `pages` that were given something. One that does not
    /// exist is passed over.
    ///
    /// Plumbing, hidden as [`DocumentEditor::record_copy`] is: the facade's
    /// page geometry is made of it.
    #[doc(hidden)]
    pub fn state_inherited(&mut self, pages: &[u32]) -> Vec<u32> {
        let _entry = self.enter("state_inherited");
        let order = self.page_refs();
        let above = pages::nodes_handing(self, self.work.as_deref());
        let keys = pages::inheritable_keys(&self.doc);
        // The objects made of resources that nodes hold directly, by the node.
        let mut shared: BTreeMap<u32, ObjRef> = BTreeMap::new();
        let mut given = Vec::new();
        for index in pages {
            let page = usize::try_from(*index).ok();
            let page = page.and_then(|index| order.get(index)).copied();
            let Some((page, Object::Dict(mut dict))) =
                page.and_then(|page| Some((page, self.get(page)?)))
            else {
                continue;
            };
            // One that is new to the tree is handed nothing by it.
            let Some(nodes) = above.get(&page.num) else {
                continue;
            };
            let own = pages::stated(self, &dict);
            let mut stated = Vec::new();
            let mut any = false;
            for ((key, node), own) in keys.into_iter().zip(nodes).zip(own) {
                let (Some(node), None) = (*node, own) else {
                    continue;
                };
                let known = shared.get(&node.num).filter(|_| key == Name::RESOURCES);
                let value = match known {
                    Some(resources) => Some(Object::Ref(*resources)),
                    None => self.reading(node, |node| node.get(key).cloned()).flatten(),
                };
                let value = match value {
                    Some(direct @ Object::Dict(_)) => {
                        let resources = self.allocate();
                        self.put_stated(resources, direct);
                        shared.insert(node.num, resources);
                        Object::Ref(resources)
                    }
                    Some(value) => value,
                    None => continue,
                };
                long_reals(&value, &mut stated);
                dict.insert(key, value);
                any = true;
            }
            if any {
                self.put_among(page, Object::Dict(dict), stated);
                given.push(*index);
            }
        }
        given
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::doc::CosDocument;
    use crate::write::write_object;

    /// What a page has of the nodes above it, the nearest first, it has itself
    /// afterwards, and the nodes have what they had.
    #[test]
    fn pages_state_what_the_tree_hands_them() {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Count 4 /Kids [4 0 R 3 0 R] /Rotate 90 \
             /Resources << /Font << >> >> >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 20 20] >>",
            "<< /Type /Pages /Parent 2 0 R /Count 3 /Kids [5 0 R 6 0 R 7 0 R] \
             /MediaBox [0 0 90 90.123456789] /CropBox [50 5 5 50] \
             /Resources << /XObject << >> >> >>",
            "<< /Type /Page /Parent 4 0 R >>",
            "<< /Type /Page /Parent 4 0 R /MediaBox [0 0 10 10] /CropBox null /Rotate 0 >>",
            "<< /Type /Page /Parent 4 0 R >>",
            "<< /Type /Page /MediaBox [0 0 5 5] >>",
        ];
        let mut bytes = String::from("%PDF-1.7\n");
        for (number, object) in (1..).zip(objects) {
            bytes.push_str(&format!("{number} 0 obj\n{object}\nendobj\n"));
        }
        bytes.push_str("trailer\n<< /Size 9 /Root 1 0 R >>\n%%EOF\n");
        let doc = CosDocument::open(bytes.into_bytes()).expect("it opens");
        let mut editor = DocumentEditor::new(Arc::new(doc));
        let written = |editor: &DocumentEditor, number: u32| {
            let object = editor.get(ObjRef::new(number, 0)).expect("an object");
            let mut out = Vec::new();
            write_object(&mut out, &object, editor.document().names_table());
            String::from_utf8(out).expect("it is text")
        };

        // The third is not asked for, and there is no tenth.
        assert_eq!(editor.state_inherited(&[0, 1, 3, 9]), [0, 1, 3]);
        assert_eq!(
            written(&editor, 5),
            "<</Type /Page/Parent 4 0 R/Resources 9 0 R\
             /MediaBox [0 0 90 90.123456789]/CropBox [50 5 5 50]/Rotate 90>>"
        );
        assert_eq!(written(&editor, 9), "<</XObject <<>>>>");
        // What is nothing a reader makes something of is not stated.
        assert_eq!(
            written(&editor, 6),
            "<</Type /Page/Parent 4 0 R/MediaBox [0 0 10 10]/CropBox [50 5 5 50]/Rotate 0\
             /Resources 9 0 R>>"
        );
        // Nothing hands it a crop box.
        assert_eq!(
            written(&editor, 3),
            "<</Type /Page/Parent 2 0 R/MediaBox [0 0 20 20]/Resources 10 0 R/Rotate 90>>"
        );
        assert_eq!(written(&editor, 10), "<</Font <<>>>>");
        for left in [2, 4, 7] {
            assert!(!editor.overlay.contains_key(&left), "{left}");
        }
        // Once is enough.
        assert_eq!(editor.state_inherited(&[0, 1, 3]), []);

        // A page that is to hang from the root is handed what the root states,
        // and one that is taken from under a node what it had there.
        assert!(editor.move_page(2, 0));
        assert_eq!(editor.state_inherited(&[0]), [0]);
        assert_eq!(
            written(&editor, 7),
            "<</Type /Page/Parent 4 0 R/Resources 11 0 R\
             /MediaBox [0 0 90 90.123456789]/CropBox [50 5 5 50]/Rotate 90>>"
        );
    }
}
