//! What says beside the content of a page what was under a rectangle on it.

use tinker_pdf_cos::{Dict, DocumentEditor, Name, Object, Resolve};

/// The places beside what is under the rectangles that a redaction leaves as they are, each
/// of which may go on saying what went. All are scrubbed by default.
///
/// What is under a rectangle goes whatever this says: it is of what stands nowhere on the
/// page and says in other words what was there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Residue {
    /// What the content that something went of is said to be, for whoever does not see it
    /// (14.9): `/ActualText`, `/Alt` and `/E` of the elements of the structure tree, and
    /// whatever says words in the property lists of marked content (14.6.2), but the
    /// language. And the elements whose content all went; and the words that went off a page
    /// and that no page shows any more, wherever another element or list says them.
    pub structure: bool,
    /// What other programs keep beside the content: the `/PieceInfo` of the page, of the
    /// document and of a form that something went of (14.5), the picture of the page that is
    /// its thumbnail (12.3.4), and the file that such a form stands for or is a copy of
    /// (8.10.4, 14.11.7).
    pub private_data: bool,
    /// The annotations that are all under the rectangles, and every link that a rectangle is
    /// over any of, which has no words that could be cut (12.5). Left, one says what it says
    /// beside what it shows, but for what [`Residue::annotation_text`] is of.
    pub annotations: bool,
    /// What an annotation says for itself, which something went of that it shows: the text of
    /// a note, plain and formatted (Table 166, Table 172). And the words that went off a page
    /// and that no page shows any more, wherever another annotation says them.
    pub annotation_text: bool,
    /// The value of a field, that it had and that it is reset to, where something went of
    /// what one of its widgets shows; and any field's that says a word which no page shows any
    /// more, with what the choices of one are and what it is called to its user (12.7.4), and
    /// the names of the fields.
    pub field_values: bool,
    /// The titles of the outline (12.3.3) that say a word which went off a page and which no
    /// page shows any more, as all that follows is of those.
    pub outline: bool,
    /// The names of destinations (12.3.2.3), each of which is another then wherever it is
    /// named.
    pub destinations: bool,
    /// The files that the document has in it (7.11.4), what they are called and what is said
    /// of them. One goes whole.
    pub attachments: bool,
    /// What the document says of itself: its information and its metadata, and the metadata
    /// of anything in it (14.3).
    pub metadata: bool,
    /// Everything else: the names of layers, the labels of pages, addresses and scripts, and
    /// content that no page draws.
    pub other_text: bool,
}

impl Residue {
    /// Nothing is left: the default.
    pub const NONE: Residue = Residue {
        structure: false,
        private_data: false,
        annotations: false,
        annotation_text: false,
        field_values: false,
        outline: false,
        destinations: false,
        attachments: false,
        metadata: false,
        other_text: false,
    };
    /// Everything is left. The rectangles are redacted, and what the document says of what
    /// was under them stays in it.
    pub const ALL: Residue = Residue {
        structure: true,
        private_data: true,
        annotations: true,
        annotation_text: true,
        field_values: true,
        outline: true,
        destinations: true,
        attachments: true,
        metadata: true,
        other_text: true,
    };

    /// Whether anything goes by the words it says.
    pub(super) fn asks_for_words(&self) -> bool {
        let by_words = [
            self.structure,
            self.private_data,
            self.annotation_text,
            self.field_values,
            self.outline,
            self.destinations,
            self.attachments,
            self.metadata,
            self.other_text,
        ];
        by_words.contains(&false)
    }
}

/// What a redaction took out of the places that said beside the rectangles what was under
/// them ([`Residue`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scrubbed {
    /// How many property lists of marked content say no words any more, and how many strings
    /// say less in others.
    pub marks: usize,
    /// How many elements of the structure tree say none or went, and how many entries say
    /// less in others.
    pub elements: usize,
    /// How many entries went that other programs keep their own data by, a thumbnail among
    /// them.
    pub private_data: usize,
    /// How many annotations went, the windows of others not among them.
    pub annotations: usize,
    /// How many entries of annotations say less, or nothing.
    pub annotation_text: usize,
    /// How many entries of fields do.
    pub field_values: usize,
    /// How many titles of the outline do.
    pub outline: usize,
    /// How often a destination is named otherwise.
    pub destinations: usize,
    /// How many of the files went, and how many entries say less of one.
    pub attachments: usize,
    /// How many entries say less of the document, or of something in it.
    pub metadata: usize,
    /// How many of everything else say less, or nothing.
    pub other_text: usize,
}

impl Scrubbed {
    pub(super) fn count(&mut self, other: &Scrubbed) {
        self.marks += other.marks;
        self.elements += other.elements;
        self.private_data += other.private_data;
        self.annotations += other.annotations;
        self.annotation_text += other.annotation_text;
        self.field_values += other.field_values;
        self.outline += other.outline;
        self.destinations += other.destinations;
        self.attachments += other.attachments;
        self.metadata += other.metadata;
        self.other_text += other.other_text;
    }
}

/// What the dictionary of a form says it is a copy of, or of what another program made it:
/// a reader that knows the entry shows the content of another file in its place
/// (8.10.4.3, 14.11.7.1), and that is as it was.
const OF_A_FORM: [&[u8]; 3] = [b"PieceInfo", b"Ref", b"OPI"];

/// What a page has beside its content that is made of that.
const OF_A_PAGE: [&[u8]; 2] = [b"Thumb", b"PieceInfo"];

/// Whether `form` has what [`shed_form`] takes.
pub(super) fn has_private_data(editor: &DocumentEditor, form: &Dict) -> bool {
    OF_A_FORM
        .iter()
        .any(|key| form.contains_key(editor.intern(key)))
}

/// Takes out of the dictionary of a form what it says of its content as it was.
pub(super) fn shed_form(editor: &DocumentEditor, form: &mut Dict) -> usize {
    shed(editor, form, &OF_A_FORM)
}

/// Takes out of the dictionary of a page what is made of its content as it was.
pub(super) fn shed_page(editor: &DocumentEditor, page: &mut Dict) -> usize {
    shed(editor, page, &OF_A_PAGE)
}

/// Takes the entries `keys` out of `dict`, and says how many there were.
pub(super) fn shed(editor: &DocumentEditor, dict: &mut Dict, keys: &[&[u8]]) -> usize {
    let keys: Vec<Name> = keys.iter().map(|key| editor.intern(key)).collect();
    let stays = |(key, _): &&(Name, Object)| !keys.contains(key);
    let left: Dict = dict.iter().filter(stays).cloned().collect();
    let gone = dict.len() - left.len();
    if gone > 0 {
        *dict = left;
    }
    gone
}

/// Takes out of the catalog what other programs keep of the document (14.5).
pub(super) fn shed_document(editor: &mut DocumentEditor) -> usize {
    let pieces = [&b"PieceInfo"[..]];
    let catalog = Resolve::catalog(editor);
    let has_some = catalog.is_some_and(|catalog| catalog.contains_key(editor.intern(pieces[0])));
    if !has_some {
        return 0;
    }
    let mut catalog = editor.catalog().unwrap_or_default();
    let gone = shed(editor, &mut catalog, &pieces);
    editor.update_catalog(|held| *held = catalog);
    gone
}
