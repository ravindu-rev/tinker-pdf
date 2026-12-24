//! The flags of a form's fields, the bits of `/Ff`: those any field may have (12.7.3.1
//! Table 221), and those of a button (12.7.4.2.1 Table 226), of a text field (12.7.4.3
//! Table 228) and of a choice field (12.7.4.4 Table 230).
//!
//! Four of them say what a field is, not how it behaves: [`RADIO`], [`PUSH_BUTTON`],
//! [`COMBO`] and [`EDIT`]. A field is created as what they say by its
//! [`NewFieldKind`](crate::edit::NewFieldKind).

/// A user does not change the value.
pub const READ_ONLY: i64 = 1;
/// There is a value by the time the form is submitted.
pub const REQUIRED: i64 = 1 << 1;
/// The field is not submitted.
pub const NO_EXPORT: i64 = 1 << 2;

/// Of a text field: its text is of any number of lines.
pub const MULTILINE: i64 = 1 << 12;
/// Of a text field: its text is a password, which is shown as as many asterisks. 12.7.4.3
/// would not have a password kept in a file, so a value is written only where one is given.
pub const PASSWORD: i64 = 1 << 13;
/// Of a radio group: the button that is on is turned off only by turning on another.
pub const NO_TOGGLE_TO_OFF: i64 = 1 << 14;
/// A button that is one of a radio group.
pub const RADIO: i64 = 1 << 15;
/// A button that is a push button.
pub const PUSH_BUTTON: i64 = 1 << 16;
/// A choice field that is a combo box.
pub const COMBO: i64 = 1 << 17;
/// A combo box whose text is typed as well as chosen.
pub const EDIT: i64 = 1 << 18;
/// Of a choice field: whoever writes its options has them in alphabetical order. They are
/// shown in the order they are written in, whether or not this is set.
pub const SORT: i64 = 1 << 19;
/// Of a text field: its text is the path of a file, and the file is what is submitted.
pub const FILE_SELECT: i64 = 1 << 20;
/// Of a list box: any number of its options are selected, not one at most.
pub const MULTI_SELECT: i64 = 1 << 21;
/// Of a text field, or a combo box whose text is typed: its text is not spell-checked.
pub const DO_NOT_SPELL_CHECK: i64 = 1 << 22;
/// Of a text field: it takes no more text than its box shows.
pub const DO_NOT_SCROLL: i64 = 1 << 23;
/// Of a text field with a greatest length: its box is divided into as many cells, and each
/// character has one. Not with [`MULTILINE`], [`PASSWORD`] or [`FILE_SELECT`].
pub const COMB: i64 = 1 << 24;
/// Of a text field: its text is rich, as its `/RV` has it.
pub const RICH_TEXT: i64 = 1 << 25;
/// Of a radio group: buttons that turn on the same state are on together.
pub const RADIOS_IN_UNISON: i64 = 1 << 25;
/// Of a choice field: a value is taken as soon as it is chosen, not when the field is left.
pub const COMMIT_ON_SELECTION: i64 = 1 << 26;
