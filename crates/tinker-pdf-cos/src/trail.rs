//! Where a walk of one of a document's trees has been: the page tree (7.7.3.2), the name
//! and the number trees (7.9.6, 7.9.7) and the fields of a form (12.7.3.1).

use std::collections::HashSet;

use crate::limits;
use crate::object::ObjRef;

/// How many entries of its nodes' arrays one walk looks at: more than the longest of these
/// structures has ([`limits::MAX_PAGES`] pages, each a kid of one node, under as many
/// nodes as there are pages).
const MOST: usize = 2 * limits::MAX_PAGES;

/// The nodes a walk does not go into now, and how much it may still look at.
///
/// The standard makes each of these structures a tree, and a file need not: a node can
/// have itself under it, or more than one parent. A walk never goes into a node from
/// inside it. One with two parents it goes into for each of them — a page that is listed
/// twice is two pages — unless it found nothing there: there is nothing there the second
/// time, and nodes that share their kids, level after level, would be walked for every way
/// down to them, of which each level has twice as many as the one above. A name or a
/// number tree has its entries once, so a walk of one never comes out of a node to go into
/// it again.
pub(crate) struct Trail {
    closed: HashSet<u32>,
    left: usize,
}

impl Trail {
    pub(crate) fn new() -> Trail {
        Trail {
            closed: HashSet::new(),
            left: MOST,
        }
    }

    /// Goes into `node`. False for one that the walk is in, or that it found nothing in.
    pub(crate) fn enter(&mut self, node: ObjRef) -> bool {
        self.closed.insert(node.num)
    }

    /// Comes out of `node`, having found something in it or not.
    pub(crate) fn leave(&mut self, node: ObjRef, found: bool) {
        if found {
            self.closed.remove(&node.num);
        }
    }

    /// Looks at the `entries` of an array of the node the walk is in. False once a walk
    /// has looked at more than any tree has: a node is gone into as often as it is listed,
    /// any number of nodes may have one array, and there may be little in either.
    pub(crate) fn look_at(&mut self, entries: usize) -> bool {
        let left = self.left.checked_sub(entries);
        self.left = left.unwrap_or(0);
        left.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::CosDocument;
    use crate::warn::WarningKind;

    /// A document of `objects`, numbered from 1, the first its catalog.
    fn document(objects: impl IntoIterator<Item = String>) -> CosDocument {
        let mut file = String::from("%PDF-1.7\n");
        for (at, object) in objects.into_iter().enumerate() {
            file.push_str(&format!("{} 0 obj\n{object}\nendobj\n", at + 1));
        }
        file.push_str("trailer\n<< /Root 1 0 R >>\n%%EOF\n");
        CosDocument::open(file.into_bytes()).expect("it opens")
    }

    fn warned(doc: &CosDocument, kind: &WarningKind) -> bool {
        doc.warnings().iter().any(|warning| warning.kind == *kind)
    }

    /// A catalog that `says` where the tree is, and the tree, from object 2 down: nearly
    /// as many levels as any walk goes down, each node with the one below it for two of
    /// its kids.
    fn doubled(says: &str, node: &str, last: &str) -> CosDocument {
        let levels = 200;
        let kids = |at: usize| format!("<< {node} /Kids [{0} 0 R {0} 0 R] >>", at + 1);
        document(
            [format!("<< /Type /Catalog {says} >>")]
                .into_iter()
                .chain((2..2 + levels).map(kids))
                .chain([format!("<< {last} >>")]),
        )
    }

    /// Every walk ends over nodes that share their kids and have nothing at the bottom,
    /// though there are 2^200 ways down.
    #[test]
    fn a_tree_that_shares_its_kids_and_is_empty_is_walked() {
        let pages = doubled("/Pages 2 0 R", "/Type /Pages", "/Type /Pages /Kids []");
        assert!(crate::pages::collect(&pages).is_empty());
        assert!(warned(&pages, &WarningKind::PageTreeCycle));
        assert!(crate::pages::references_of(&pages, None).is_empty());

        let form = doubled("/AcroForm << /Fields [2 0 R] >>", "/T (a)", "/T (b)");
        assert!(crate::form::fields(&form).is_empty());

        let tree = doubled("", "", "/Names [] /Nums []");
        let root = ObjRef::new(2, 0);
        assert!(crate::trees::name_tree(&tree, root).is_empty());
        assert!(crate::trees::number_tree(&tree, root).is_empty());
    }

    /// A node that something is in is gone into for each parent that lists it, and never
    /// from inside; one of a name or a number tree has its entries once.
    #[test]
    fn a_node_with_two_parents_is_walked_for_each() {
        let doc = document(
            [
                "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [6 0 R 6 0 R] >> >>",
                "<< /Type /Pages /Kids [3 0 R 4 0 R 3 0 R 2 0 R] /MediaBox [0 0 9 9] >>",
                "<< /Type /Pages /Kids [5 0 R 3 0 R] >>",
                "<< /Type /Pages /Kids [5 0 R] >>",
                "<< /Type /Page >>",
                "<< /T (a) /FT /Tx >>",
                "<< /Kids [8 0 R 8 0 R 7 0 R] >>",
                "<< /Names [(a) 1] /Nums [1 1] >>",
            ]
            .map(String::from),
        );
        let pages = crate::pages::collect(&doc);
        let found: Vec<u32> = pages.iter().map(|page| page.reference.num).collect();
        assert_eq!(found, [5, 5, 5]);
        let viewed = crate::pages::references_of(&doc, None);
        assert!(viewed.iter().map(|page| page.num).eq(found));
        assert_eq!(crate::form::fields(&doc).len(), 2);
        let root = ObjRef::new(7, 0);
        assert_eq!(crate::trees::name_tree(&doc, root).len(), 1);
        assert_eq!(crate::trees::number_tree(&doc, root).len(), 1);
        assert!(warned(&doc, &WarningKind::TreeCycle));
    }

    /// A walk ends over a node with one page, or one field, among many kids that are
    /// none, which is gone into as often as it is listed.
    #[test]
    fn a_walk_looks_at_no_more_than_a_tree_has() {
        let long = "null ".repeat(1 << 15);
        let twice = "3 0 R ".repeat(1 << 10);
        let doc = document([
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [2 0 R] >> >>".to_string(),
            format!("<< /T (a) /Kids [{twice}] >>"),
            format!("<< /T (b) /Kids [{long} 4 0 R] >>"),
            "<< /T (c) /FT /Tx >>".to_string(),
        ]);
        let most = MOST >> 15;
        assert_eq!(crate::pages::collect(&doc).len(), most - 1);
        assert!(warned(&doc, &WarningKind::PageTreeTruncated));
        assert_eq!(crate::pages::references_of(&doc, None).len(), most - 1);
        assert_eq!(crate::form::fields(&doc).len(), most - 1);

        // An array that a thousand leaves of a tree have, by one reference.
        let leaves: String = (4..4 + (1 << 10)).map(|at| format!("{at} 0 R ")).collect();
        let leaf = "<< /Names 3 0 R /Nums 3 0 R >>".to_string();
        let doc = document(
            [
                "<< /Type /Catalog >>".to_string(),
                format!("<< /Kids [{leaves}] >>"),
                format!("[(a) 1 1 1 {long}]"),
            ]
            .into_iter()
            .chain(std::iter::repeat_n(leaf, 1 << 10)),
        );
        let root = ObjRef::new(2, 0);
        assert_eq!(crate::trees::name_tree(&doc, root).len(), most - 1);
        assert_eq!(crate::trees::number_tree(&doc, root).len(), most - 1);
        assert!(warned(&doc, &WarningKind::TreeTruncated));
        assert_eq!(crate::trees::name_tree_lookup(&doc, root, b"b"), None);
        assert_eq!(crate::trees::number_tree_lookup(&doc, root, 2), None);
    }
}
