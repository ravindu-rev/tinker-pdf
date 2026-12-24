//! What each entry of a document's dictionaries is there for, as far as a redaction asks:
//! which of them say something to whoever reads them, which are what a program goes by, and
//! which lead to others.
//!
//! A string that nothing is known of is taken for text: what a producer keeps in an entry of
//! its own says the words as well as any other.

use tinker_pdf_cos::{Dict, DocumentEditor, Name, Resolve};

/// Which of the places something stands in that a redaction may leave as they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    AnnotationText,
    FieldValues,
    /// The property lists of marked content (14.6.2).
    Marks,
    Structure,
    Outline,
    Destinations,
    Attachments,
    Metadata,
    PrivateData,
    OtherText,
}

/// What a string is there for, and the data of a stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sort {
    /// To be read by someone.
    Text,
    /// The same, in the place of what is drawn (14.9.4).
    Replacement,
    /// The same, with how it looks written into it.
    Markup,
    /// The packet of a document's metadata (14.3.2).
    Packet,
    /// To be the value of something, which is none without a word of it.
    Value,
    /// What something is called by, which is said wherever that is named.
    Key,
    /// An address, or a script.
    Address,
    /// The form as another format has it (12.7.8): it is none without a word of it.
    OtherForm,
    /// A file (7.11.4).
    File,
    /// Content, which is no text (7.8.2).
    Content,
    /// For a program alone.
    Nothing,
}

/// What a dictionary is, as far as what stands in it goes by that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Trailer,
    Catalog,
    Page,
    Resources,
    /// Those of a category that are drawn, by their names.
    Drawings,
    /// What is drawn, or a dictionary of that.
    Drawn,
    /// The property lists that resources have, by their names.
    Lists,
    /// The fonts that resources have, by their names.
    Fonts,
    Font,
    /// What draws the glyphs of a Type 3 font, by their names (9.6.5).
    Procedures,
    Procedure,
    Form,
    /// An annotation or a field, both of which one that is a widget can be (12.5.6.19).
    Annotation,
    /// What an annotation looks like for each way in which it is used (12.5.5).
    Looks,
    /// The same by the states that it can be in; or a stream, where that is for every one.
    States,
    /// What a widget is drawn from (Table 192).
    Look,
    /// An action (12.6), or a destination, which stands where one can.
    Action,
    /// The actions that what this is of has, by the events they come after (12.6.3).
    Actions,
    /// Where an action goes in a file that is in another (12.6.4.4).
    Target,
    /// The outline, or an item of it (12.3.3).
    Outline,
    /// The names dictionary (7.7.4).
    Names,
    /// A node of a name tree (7.9.6).
    Tree,
    /// The keys and the values that one has.
    Pairs,
    /// A dictionary whose keys are names of destinations (12.3.2.3).
    Named,
    /// A file specification (7.11.3).
    File,
    /// The structure tree's root, or an element of it (14.7.2).
    Element,
    /// The document's information (14.3.3).
    Information,
    /// One of no other kind, which it may turn out to be of ([`Kind::shown`]).
    Other,
    /// One that nothing is looked for in.
    Unknown,
}

/// What stands at an entry of a dictionary: what a string is there, and what a dictionary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct At {
    pub(super) place: Place,
    pub(super) sort: Sort,
    pub(super) kind: Kind,
}

/// What says nothing, whatever it stands in: how something is encoded, painted or checked,
/// what is registered elsewhere, and in which language something is.
const OF_NO_WORDS: [&[u8]; 24] = [
    b"ByteRange",
    b"CIDSystemInfo",
    b"CS",
    b"Cert",
    b"CharSet",
    b"CheckSum",
    b"ColorSpace",
    b"DSS",
    b"DecodeParms",
    b"DestOutputProfile",
    b"DestOutputProfileRef",
    b"Encrypt",
    b"Filter",
    b"FontDescriptor",
    b"FontFamily",
    b"Function",
    b"HT",
    b"Lang",
    b"OutputConditionIdentifier",
    b"Panose",
    b"Perms",
    b"RegistryName",
    b"Shading",
    b"TR",
];

/// The same in a dictionary that the standard has the entries of. In one of a producer's own
/// they may be there for anything.
const OF_NO_WORDS_THERE: [&[u8]; 11] = [
    b"DA",
    b"DS",
    b"Extensions",
    b"Group",
    b"ID",
    b"LastModified",
    b"M",
    b"MarkInfo",
    b"State",
    b"StateModel",
    b"ViewerPreferences",
];

/// The entries that every document's information may have (Table 349).
const OF_THE_INFORMATION: [&[u8]; 9] = [
    b"Author",
    b"CreationDate",
    b"Creator",
    b"Keywords",
    b"ModDate",
    b"Producer",
    b"Subject",
    b"Title",
    b"Trapped",
];

/// Whether a property of a document that is called `name` says which standard that is held to,
/// as those of PDF/X, PDF/VT and PDF/E do.
pub(super) fn is_of_a_standard(name: &[u8]) -> bool {
    name.starts_with(b"GTS_") || name.starts_with(b"ISO_")
}

impl At {
    pub(super) const UNKNOWN: At = At::a(Kind::Unknown);

    pub(super) const fn a(kind: Kind) -> At {
        At {
            place: Place::OtherText,
            sort: Sort::Nothing,
            kind,
        }
    }

    pub(super) const fn says(place: Place, sort: Sort) -> At {
        At {
            place,
            sort,
            kind: Kind::Unknown,
        }
    }

    /// Text, or what has some in it.
    const fn text(place: Place) -> At {
        At {
            place,
            sort: Sort::Text,
            kind: Kind::Other,
        }
    }

    /// The tree that has `place` by its names.
    pub(super) const fn tree(place: Place) -> At {
        At {
            place,
            sort: Sort::Key,
            kind: Kind::Tree,
        }
    }

    /// What stands at the entry `key` of a dictionary that stands here, which is a field
    /// where `is_field`.
    pub(super) fn of(self, key: &[u8], is_field: bool) -> At {
        use Place::{
            AnnotationText, Attachments, Destinations, FieldValues, Marks, Metadata, OtherText,
            Outline, PrivateData, Structure,
        };
        // What stands by a name that the file has for it is one of a kind, whatever that is.
        let each = match self.kind {
            Kind::Actions => Some(At::a(Kind::Action)),
            Kind::Drawings | Kind::States => Some(At::a(Kind::Drawn)),
            Kind::Fonts => Some(At::a(Kind::Font)),
            Kind::Information if is_of_a_standard(key) => Some(At::UNKNOWN),
            Kind::Information => Some(At::says(Metadata, Sort::Text)),
            Kind::Lists => Some(At::text(Marks)),
            Kind::Looks => Some(At::a(Kind::States)),
            Kind::Named => Some(self.value_of_a_tree()),
            Kind::Procedures => Some(At::a(Kind::Procedure)),
            _ => None,
        };
        if let Some(each) = each {
            return each;
        }
        let is_an_element = self.kind == Kind::Element && key == b"ID";
        let is_a_producers = self.kind == Kind::Other;
        let is_there = !is_a_producers && OF_NO_WORDS_THERE.contains(&key);
        if OF_NO_WORDS.contains(&key) || is_there && !is_an_element {
            return At::UNKNOWN;
        }
        match key {
            b"Metadata" => return At::says(Metadata, Sort::Packet),
            b"AF" => return At::a(Kind::File),
            b"PieceInfo" | b"Ref" | b"OPI" if self.kind != Kind::Element => {
                return At::text(PrivateData);
            }
            _ => {}
        }
        match (self.kind, key) {
            (Kind::Unknown | Kind::Actions | Kind::Drawings | Kind::Fonts, _)
            | (Kind::Information | Kind::Lists | Kind::Looks | Kind::Named, _)
            | (Kind::Procedures | Kind::States, _) => At::UNKNOWN,

            // Either is read as what it is.
            (Kind::Trailer, b"Info" | b"Root") => At::UNKNOWN,
            (Kind::Trailer, _) => At::text(OtherText),

            (Kind::Catalog, b"AcroForm") => At::a(Kind::Form),
            (Kind::Catalog, b"Dests") => At::a(Kind::Named),
            (Kind::Catalog, b"Names") => At::a(Kind::Names),
            (Kind::Catalog, b"OpenAction") => At {
                place: Destinations,
                sort: Sort::Nothing,
                kind: Kind::Action,
            },
            (Kind::Catalog, b"Outlines") => At::a(Kind::Outline),
            (Kind::Catalog, b"Pages") | (Kind::Page, b"Kids") => At::a(Kind::Page),
            (Kind::Catalog, b"StructTreeRoot") => At::a(Kind::Element),
            (Kind::Catalog, b"URI") | (Kind::Other, b"URI") => At {
                sort: Sort::Address,
                ..At::text(OtherText)
            },
            (Kind::Catalog, b"Collection") => At::text(Attachments),
            (Kind::Catalog, b"DPartRoot") => At::text(Metadata),
            (Kind::Catalog | Kind::Page | Kind::Annotation, b"AA") => At::a(Kind::Actions),
            (Kind::Page, b"PresSteps") => At::a(Kind::Action),
            (Kind::Page, b"Annots") | (Kind::Form, b"Fields") => At::a(Kind::Annotation),
            (Kind::Page | Kind::Form | Kind::Drawn, b"DR" | b"Resources")
            | (Kind::Font | Kind::Procedure, b"Resources") => At::a(Kind::Resources),
            // The content of one that is a page of the document is read as that.
            (Kind::Page, b"Contents") => At::says(OtherText, Sort::Content),
            (Kind::Page, b"DPart" | b"Parent" | b"SeparationInfo" | b"Thumb" | b"Trans") => {
                At::UNKNOWN
            }
            (Kind::Page, _) => At::text(OtherText),

            (Kind::Resources, b"ExtGState" | b"Pattern" | b"XObject") => At::a(Kind::Drawings),
            (Kind::Resources, b"Font") => At::a(Kind::Fonts),
            (Kind::Resources, b"Properties") => At::a(Kind::Lists),
            (Kind::Resources, _) => At::UNKNOWN,
            (Kind::Drawn, b"Font") => At::a(Kind::Font),
            (Kind::Font, b"CharProcs") => At::a(Kind::Procedures),
            (Kind::Font | Kind::Procedure, _) => At::UNKNOWN,
            (Kind::Drawn, b"Measure" | b"OC" | b"PtData") => At::text(OtherText),
            // The soft mask of a graphics state, an image's masks and its other versions:
            // whatever is a stream in there is drawn.
            (Kind::Drawn, _) => At {
                sort: Sort::Text,
                ..At::a(Kind::Drawn)
            },

            (Kind::Form, b"CO") => At::a(Kind::Annotation),
            (Kind::Form, b"XFA") => At::says(FieldValues, Sort::OtherForm),
            (Kind::Form, _) => At::text(FieldValues),
            (Kind::Annotation, b"Kids" | b"Parent" | b"Popup" | b"IRT") => At::a(Kind::Annotation),
            (Kind::Annotation, b"A" | b"PA") => At::a(Kind::Action),
            (Kind::Annotation, b"AP") => At::a(Kind::Looks),
            (Kind::Annotation, b"AS") => At::says(FieldValues, Sort::Key),
            (Kind::Annotation, b"Dest") => At::says(Destinations, Sort::Key),
            (Kind::Annotation, b"FS") => At::a(Kind::File),
            (Kind::Annotation, b"MK") => At::a(Kind::Look),
            (Kind::Annotation, b"NM") => At::says(AnnotationText, Sort::Key),
            (Kind::Annotation, b"RC") => At::says(AnnotationText, Sort::Markup),
            // Whose note it is; and what a field is found by.
            (Kind::Annotation, b"T") if is_field => At::says(FieldValues, Sort::Key),
            (Kind::Annotation, b"TM") => At::says(FieldValues, Sort::Key),
            (Kind::Annotation, b"V" | b"RV" | b"DV") => At {
                place: FieldValues,
                sort: Sort::Value,
                kind: Kind::Other,
            },
            (Kind::Annotation, b"TU" | b"Opt" | b"SV") => At::text(FieldValues),
            (Kind::Annotation, b"Lock") => At {
                sort: Sort::Key,
                ..At::text(FieldValues)
            },
            (Kind::Annotation, b"P" | b"StructParent" | b"Border" | b"QuadPoints") => At::UNKNOWN,
            (Kind::Annotation, _) if is_field => At::text(FieldValues),
            (Kind::Annotation, _) => At::text(AnnotationText),
            (Kind::Look, b"CA" | b"RC" | b"AC") => At::says(FieldValues, Sort::Text),
            (Kind::Look, b"I" | b"RI" | b"IX") => At::a(Kind::Drawn),
            (Kind::Look, _) => At::UNKNOWN,

            (Kind::Action, b"D" | b"DP") => At::says(Destinations, Sort::Key),
            (Kind::Action, b"F") => At {
                place: Attachments,
                sort: Sort::Address,
                kind: Kind::File,
            },
            (Kind::Action, b"Fields") => At {
                place: FieldValues,
                sort: Sort::Key,
                kind: Kind::Annotation,
            },
            (Kind::Action, b"JS" | b"URI" | b"P" | b"Mac" | b"Unix") => {
                At::says(OtherText, Sort::Address)
            }
            (Kind::Action, b"Win") => At {
                sort: Sort::Address,
                ..At::text(OtherText)
            },
            (Kind::Action, b"AN" | b"TA") => At::a(Kind::Annotation),
            (Kind::Action, b"SD" | b"S" | b"N") => At::UNKNOWN,
            // The field that is hidden, the annotation that is, or the file that is in another.
            (Kind::Action, b"T") => At {
                place: FieldValues,
                sort: Sort::Key,
                kind: Kind::Target,
            },
            (Kind::Action, b"Next") => At::a(Kind::Action),
            (Kind::Action, _) => At::text(OtherText),
            (Kind::Target, b"N") => At::says(Attachments, Sort::Key),
            (Kind::Target, b"P") => At::says(Destinations, Sort::Key),
            (Kind::Target, b"A") => At::says(AnnotationText, Sort::Key),
            (Kind::Target, b"T") => At::a(Kind::Target),
            (Kind::Target, _) => At::a(Kind::Annotation).of(key, is_field),

            (Kind::Outline, b"First" | b"Last" | b"Next" | b"Prev" | b"Parent") => {
                At::a(Kind::Outline)
            }
            (Kind::Outline, b"A") => At::a(Kind::Action),
            (Kind::Outline, b"Dest") => At::says(Destinations, Sort::Key),
            (Kind::Outline, b"SE") => At::UNKNOWN,
            (Kind::Outline, _) => At::text(Outline),

            (Kind::Names, b"Dests") => At::tree(Destinations),
            (Kind::Names, b"EmbeddedFiles") => At::tree(Attachments),
            (Kind::Names, _) => At::tree(OtherText),
            (Kind::Tree, b"Kids") => self,
            (Kind::Tree, b"Names") => At {
                kind: Kind::Pairs,
                ..self
            },
            (Kind::Tree, b"Limits") => self.key_of_a_tree(),
            (Kind::Tree | Kind::Pairs, _) => At::UNKNOWN,

            (Kind::File, b"F" | b"UF" | b"DOS" | b"Mac" | b"Unix") => {
                At::says(Attachments, Sort::Address)
            }
            (Kind::File, b"EF" | b"RF") => At {
                place: Attachments,
                sort: Sort::File,
                kind: Kind::Other,
            },
            (Kind::File, b"FS" | b"V") => At::UNKNOWN,
            (Kind::File, _) => At::text(Attachments),

            (Kind::Element, b"K") => At::a(Kind::Element),
            (Kind::Element, b"ID") => At::says(Structure, Sort::Key),
            (Kind::Element, b"IDTree") => At::tree(Structure),
            (Kind::Element, b"PronunciationLexicon") => At::a(Kind::File),
            (Kind::Element, b"ActualText") => At::says(Structure, Sort::Replacement),
            (
                Kind::Element,
                b"P" | b"Pg" | b"S" | b"ParentTree" | b"RoleMap" | b"Namespaces" | b"NS" | b"Ref"
                | b"C" | b"Obj" | b"Stm",
            ) => At::UNKNOWN,
            (Kind::Element, _) => At::text(Structure),

            (Kind::Other, b"ActualText") if self.place == Marks => {
                At::says(Marks, Sort::Replacement)
            }
            (Kind::Other, b"Headers") => At::says(Structure, Sort::Key),
            (Kind::Other, b"JS") => At::says(self.place, Sort::Address),
            (Kind::Other, b"Fields") if self.place == FieldValues => {
                At::says(FieldValues, Sort::Key)
            }
            (Kind::Other, b"D") if self.place == Attachments => At::says(Attachments, Sort::Key),
            // What signs a value and what signed it (12.8.1).
            (Kind::Other, b"Contents" | b"Reference" | b"Prop_Build")
                if self.place == FieldValues =>
            {
                At::UNKNOWN
            }
            // What stands in the value of a field is text, for one that is a dictionary is a
            // signature.
            (Kind::Other, _) if self.sort == Sort::Value => At::text(self.place),
            (Kind::Other, _) => self,
            (Kind::Catalog, _) => At::text(OtherText),
        }
    }

    /// What the key `key` of a dictionary that stands here is, where that is one that the file
    /// has for something and none of the standard's.
    pub(super) fn of_key(self, key: &[u8]) -> Option<At> {
        let is_its_own = !OF_THE_INFORMATION.contains(&key) && !is_of_a_standard(key);
        let place = match self.kind {
            Kind::Named => Place::Destinations,
            Kind::States => Place::FieldValues,
            Kind::Information if is_its_own => Place::Metadata,
            _ => return None,
        };
        Some(At::says(place, Sort::Key))
    }

    /// A key of the tree that stands here. The keys of one are in order, so that one with
    /// another is another tree: what stands there is of its kind, and any other name of none.
    pub(super) const fn key_of_a_tree(self) -> At {
        At::tree(self.place)
    }

    /// What a tree that stands here has by its names.
    pub(super) fn value_of_a_tree(self) -> At {
        match (self.kind, self.place) {
            (Kind::Named, _) | (_, Place::Destinations) => At::a(Kind::Action),
            (_, Place::Attachments) => At::a(Kind::File),
            (_, Place::Structure) => At::a(Kind::Element),
            _ => At::text(Place::OtherText),
        }
    }

    /// What the dictionary `dict` that stands here is, for one that is of no kind that its
    /// place would tell.
    pub(super) fn shown(self, editor: &DocumentEditor, dict: &Dict) -> At {
        if self.kind != Kind::Other || self.sort == Sort::File {
            return self;
        }
        let has = |key: &[u8]| dict.contains_key(editor.intern(key));
        let name = |key: Name| {
            let name = Resolve::resolve_key(editor, dict, key).as_name()?;
            Resolve::name_bytes(editor, name)
        };
        let of_type = name(Name::TYPE);
        let kind = match of_type.as_deref().unwrap_or_default() {
            // A list that is a layer says something of that (8.11.2).
            b"OCG" | b"OCMD" => return At::text(Place::OtherText),
            b"Action" => Kind::Action,
            b"Annot" => Kind::Annotation,
            b"XObject" | b"Pattern" => Kind::Drawn,
            b"Filespec" | b"F" => Kind::File,
            b"Font" => Kind::Font,
            b"Page" | b"Pages" | b"Template" => Kind::Page,
            b"StructElem" => Kind::Element,
            b"Catalog" | b"FontDescriptor" | b"ObjStm" | b"XRef" => Kind::Unknown,
            _ if has(b"EF") || has(b"UF") => Kind::File,
            // Neither of these needs to say its type (Tables 87 and 93).
            _ if has(b"BBox") || has(b"BitsPerComponent") => Kind::Drawn,
            _ if has(b"S") && (has(b"JS") || has(b"URI") || has(b"Next")) => Kind::Action,
            _ => return self,
        };
        At::a(kind)
    }
}
