//! What ends a walk of a tree that a file's dictionaries make by listing their
//! kids: the page tree (7.7.3) and the field tree (12.7.3.1).
//!
//! The file is asked for a tree and may state any graph. Both walks follow a
//! node as often as it is listed, since a page that two nodes list stands in
//! the document twice, and so what they refuse to enter is only a node on the
//! way down to the one they stand at. That ends a way that comes round on
//! itself and nothing else: the ways through nodes that list each other are as
//! many as the orders those can be passed in, close to a million for ten.

use std::collections::HashSet;

use crate::doc::CosDocument;
use crate::object::ObjRef;

/// How far one walk has gone.
#[derive(Debug)]
pub(crate) struct Walked {
    /// How many it follows of lists it has followed.
    most: usize,
    /// The nodes on the way down to the one it stands at.
    way: HashSet<u32>,
    /// The nodes it came back to from under themselves, each once.
    round: HashSet<u32>,
    /// Those, in the order it met them in.
    rounds: Vec<ObjRef>,
    /// The lists of kids it has followed.
    followed: HashSet<u32>,
    /// How many kids it has followed of lists it had followed.
    again: usize,
    /// Whether it left out some of what the file states.
    is_cut: bool,
}

impl Walked {
    /// A walk of a tree of `doc`'s, which has gone nowhere yet.
    pub(crate) fn of(doc: &CosDocument) -> Walked {
        Walked::within(doc.limits().model.max_kids_followed_again)
    }

    /// A walk that follows at most so many kids of lists it has followed.
    fn within(most: usize) -> Walked {
        Walked {
            most,
            way: HashSet::new(),
            round: HashSet::new(),
            rounds: Vec::new(),
            followed: HashSet::new(),
            again: 0,
            is_cut: false,
        }
    }

    /// Steps down to `node`: `false` for one already on the way, which would
    /// be followed for ever.
    pub(crate) fn enter(&mut self, node: ObjRef) -> bool {
        let is_new = self.way.insert(node.num);
        if !is_new && self.round.insert(node.num) {
            self.rounds.push(node);
        }
        is_new
    }

    /// Steps back up from `node`.
    pub(crate) fn leave(&mut self, node: ObjRef) {
        self.way.remove(&node.num);
    }

    /// The nodes it did not enter, for it stood under them: each once, which is
    /// how often there is something to tell of it.
    pub(crate) fn rounds(&self) -> &[ObjRef] {
        &self.rounds
    }

    /// Whether the walk goes on to the `count` kids of `list`, the object they
    /// are written in: always the first time, which over a whole walk costs
    /// what the file spends on listing them, and after that until it has
    /// followed as many as the document is held to,
    /// [`crate::limits::MAX_KIDS_FOLLOWED_AGAIN`] where nobody set them.
    pub(crate) fn follow(&mut self, list: ObjRef, count: usize) -> bool {
        if self.followed.insert(list.num) {
            return true;
        }
        let again = self.again.saturating_add(count);
        if again > self.most {
            self.cut();
            return false;
        }
        self.again = again;
        true
    }

    /// Notes that the walk stops where the file goes on.
    pub(crate) fn cut(&mut self) {
        self.is_cut = true;
    }

    /// Whether it left out some of what the file states.
    pub(crate) fn is_cut(&self) -> bool {
        self.is_cut
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits;
    use crate::warn::WarningKind;

    fn at(num: u32) -> ObjRef {
        ObjRef::new(num, 0)
    }

    /// A node on the way is not entered again, and one left is.
    #[test]
    fn a_way_that_comes_round_ends() {
        let mut walked = Walked::within(limits::MAX_KIDS_FOLLOWED_AGAIN);
        assert!(walked.enter(at(2)) && walked.enter(at(3)));
        for _ in 0..2 {
            assert!(!walked.enter(at(2)));
            assert_eq!(walked.rounds(), [at(2)]);
        }
        walked.leave(at(3));
        assert!(walked.enter(at(3)));
        assert!(!walked.is_cut(), "a cycle leaves out nothing of a tree");
    }

    /// Kids are followed the first time whatever their number, and then as
    /// many as the limit: a list that would pass it is not begun, and one that
    /// still fits is.
    #[test]
    fn kids_are_followed_again_up_to_a_limit() {
        let mut walked = Walked::within(limits::MAX_KIDS_FOLLOWED_AGAIN);
        let most = limits::MAX_KIDS_FOLLOWED_AGAIN;
        assert!(walked.follow(at(2), most * 4) && walked.follow(at(3), 3));
        assert!(walked.follow(at(3), 3));
        assert!(!walked.is_cut());
        assert!(!walked.follow(at(2), most * 4), "past the limit at once");
        assert!(walked.is_cut());
        assert!(walked.follow(at(3), 3) && walked.follow(at(4), most));
        assert!(walked.follow(at(4), most - 6), "as many as are left");
        assert!(!walked.follow(at(3), 1));
    }

    /// A document of `objects`, numbered from 1, the first its catalog.
    fn document(objects: impl IntoIterator<Item = String>) -> CosDocument {
        let mut file = String::from("%PDF-1.7\n");
        for (at, object) in objects.into_iter().enumerate() {
            file.push_str(&format!("{} 0 obj\n{object}\nendobj\n", at + 1));
        }
        file.push_str("trailer\n<< /Root 1 0 R >>\n%%EOF\n");
        CosDocument::open(file.into_bytes()).expect("it opens")
    }

    fn warned(doc: &CosDocument, kind: WarningKind) -> bool {
        doc.warnings().iter().any(|warning| warning.kind == kind)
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
    /// though there are 2^200 ways down: one of the pages or of the fields tells that it
    /// stopped, and one of a name or a number tree, which has its entries once, has come
    /// to the end.
    #[test]
    fn a_tree_that_shares_its_kids_and_is_empty_is_walked() {
        let pages = doubled("/Pages 2 0 R", "/Type /Pages", "/Type /Pages /Kids []");
        assert!(crate::pages::collect(&pages).is_empty());
        assert!(warned(&pages, WarningKind::PageTreeTruncated));
        assert!(!warned(&pages, WarningKind::PageTreeCycle));
        assert!(crate::pages::references_of(&pages, None).is_empty());

        let form = doubled("/AcroForm << /Fields [2 0 R] >>", "/T (a)", "/T (b)");
        assert!(crate::form::fields(&form).is_empty());
        assert!(warned(&form, WarningKind::FieldTreeTruncated));

        let tree = doubled("", "", "/Names [] /Nums []");
        let root = at(2);
        assert!(crate::trees::name_tree(&tree, root).is_empty());
        assert!(crate::trees::number_tree(&tree, root).is_empty());
        assert!(!warned(&tree, WarningKind::TreeTruncated));
        assert!(!warned(&tree, WarningKind::TreeCycle));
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
        let root = at(7);
        assert_eq!(crate::trees::name_tree(&doc, root).len(), 1);
        assert_eq!(crate::trees::number_tree(&doc, root).len(), 1);
        assert!(warned(&doc, WarningKind::TreeCycle));
    }

    /// A list that is followed again costs what it lists, whether or not that is a page or
    /// a field: a node with one of them among many kids that are none is gone into as
    /// often as the limit has room for the whole list, however often it is listed.
    #[test]
    fn a_long_list_is_followed_again_as_often_as_it_fits() {
        let none = 1 << 15;
        let long = "null ".repeat(none);
        let twice = "3 0 R ".repeat(1 << 10);
        let doc = document([
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [2 0 R] >> >>".to_string(),
            format!("<< /T (a) /Kids [{twice}] >>"),
            format!("<< /T (b) /Kids [{long} 4 0 R] >>"),
            "<< /T (c) /FT /Tx >>".to_string(),
        ]);
        let most = 1 + limits::MAX_KIDS_FOLLOWED_AGAIN / (none + 1);
        assert_eq!(crate::pages::collect(&doc).len(), most);
        assert!(warned(&doc, WarningKind::PageTreeTruncated));
        assert_eq!(crate::pages::references_of(&doc, None).len(), most);
        assert_eq!(crate::form::fields(&doc).len(), most);
        assert!(warned(&doc, WarningKind::FieldTreeTruncated));
    }
}
