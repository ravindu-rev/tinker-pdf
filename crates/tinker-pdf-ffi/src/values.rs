//! A value of the facade as C sees it: a tree of nodes, read, built, copied,
//! freed and moved as one block.
//!
//! `docs/design/bindings-write.md`, *Values*, has the rules. Every type of
//! the facade that is data has a name of its own for [`TpdfValue`], so a
//! declaration says what it takes and gives, and `tinker_pdf_values.h` reads
//! and builds each by its fields over the calls here.

use std::ffi::{c_char, c_int};
use std::ptr;

use tinker_pdf_values::{block, show, Node};

use crate::crossing::{bad, bytes, call, hand_bytes, hand_text, last_error, ready, there};
use crate::{set_error, TpdfBuffer, TpdfStatus};

/// A value of the facade, or a node inside one. Opaque.
///
/// One a call hands over is its caller's, and is released whole by
/// [`tpdf_value_free`]; what is read out of it is borrowed until then.
///
/// cbindgen:no-export
#[repr(transparent)]
pub struct TpdfValue(pub(crate) Node);

/// What a node of a value is.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TpdfValueKind {
    /// What is not there.
    Nothing = 0,
    /// A boolean, which [`tpdf_value_bool`] reads.
    Bool = 1,
    /// A signed integer, which [`tpdf_value_int`] reads.
    Int = 2,
    /// An unsigned integer, which [`tpdf_value_uint`] reads.
    Uint = 3,
    /// A double, which [`tpdf_value_real`] reads.
    Real = 4,
    /// Text, which [`tpdf_value_text`] reads.
    Text = 5,
    /// Bytes, which [`tpdf_value_bytes`] reads.
    Bytes = 6,
    /// A list of [`tpdf_value_count`] nodes, which [`tpdf_value_at`] reads.
    List = 7,
    /// An arm of an enum that carries nothing, which [`tpdf_value_arm`]
    /// numbers.
    Arm = 8,
    /// A struct, or an arm of an enum with what it carries: a list of its
    /// fields, and an arm.
    Record = 9,
    /// A live object.
    Object = 10,
}

// ---- reading ------------------------------------------------------------------

/// What the value or the node is; `NOTHING` for null.
///
/// # Safety
///
/// `value` must be null or a value that has not been freed, or a node of one.
#[no_mangle]
pub unsafe extern "C" fn tpdf_value_kind(value: *const TpdfValue) -> TpdfValueKind {
    let Some(value) = (unsafe { value.as_ref() }) else {
        return TpdfValueKind::Nothing;
    };
    match value.0 {
        Node::Nothing => TpdfValueKind::Nothing,
        Node::Bool(_) => TpdfValueKind::Bool,
        Node::Int(_) => TpdfValueKind::Int,
        Node::Uint(_) => TpdfValueKind::Uint,
        Node::Real(_) => TpdfValueKind::Real,
        Node::Text(_) => TpdfValueKind::Text,
        Node::Bytes(_) => TpdfValueKind::Bytes,
        Node::List(_) => TpdfValueKind::List,
        Node::Arm { .. } => TpdfValueKind::Arm,
        Node::Record { .. } => TpdfValueKind::Record,
        Node::Object(_) => TpdfValueKind::Object,
    }
}

/// The number of the type a record, an arm or an object is of, which
/// `tinker_pdf_values.h` names; 0 for anything else.
///
/// # Safety
///
/// As [`tpdf_value_kind`].
#[no_mangle]
pub unsafe extern "C" fn tpdf_value_type(value: *const TpdfValue) -> u16 {
    match unsafe { value.as_ref() } {
        Some(TpdfValue(Node::Arm { of, .. } | Node::Record { of, .. })) => *of,
        Some(TpdfValue(Node::Object(object))) => object.of,
        _ => 0,
    }
}

/// The number of the arm of its enum a value is; 0 for a struct, and for what
/// is neither.
///
/// # Safety
///
/// As [`tpdf_value_kind`].
#[no_mangle]
pub unsafe extern "C" fn tpdf_value_arm(value: *const TpdfValue) -> u16 {
    match unsafe { value.as_ref() } {
        Some(TpdfValue(Node::Arm { arm, .. } | Node::Record { arm, .. })) => *arm,
        _ => 0,
    }
}

/// How many nodes a list holds or fields a record; 0 for anything else.
///
/// # Safety
///
/// As [`tpdf_value_kind`].
#[no_mangle]
pub unsafe extern "C" fn tpdf_value_count(value: *const TpdfValue) -> usize {
    match unsafe { value.as_ref() } {
        Some(TpdfValue(Node::List(all) | Node::Record { fields: all, .. })) => all.len(),
        _ => 0,
    }
}

/// Node `index` of a list or field `index` of a record, borrowed from it;
/// null past its end.
///
/// # Safety
///
/// As [`tpdf_value_kind`].
#[no_mangle]
pub unsafe extern "C" fn tpdf_value_at(value: *const TpdfValue, index: usize) -> *const TpdfValue {
    let node = match unsafe { value.as_ref() } {
        Some(TpdfValue(Node::List(all) | Node::Record { fields: all, .. })) => all.get(index),
        _ => None,
    };
    // `TpdfValue` is a `Node` and nothing else (`repr(transparent)`).
    node.map_or(ptr::null(), |node| ptr::from_ref(node).cast())
}

/// A boolean as 1 or 0; 0 for anything else.
///
/// # Safety
///
/// As [`tpdf_value_kind`].
#[no_mangle]
pub unsafe extern "C" fn tpdf_value_bool(value: *const TpdfValue) -> c_int {
    let value = unsafe { value.as_ref() };
    c_int::from(matches!(value, Some(TpdfValue(Node::Bool(true)))))
}

/// An integer as a signed one; 0 for one that does not fit, and for anything
/// else.
///
/// # Safety
///
/// As [`tpdf_value_kind`].
#[no_mangle]
pub unsafe extern "C" fn tpdf_value_int(value: *const TpdfValue) -> i64 {
    match unsafe { value.as_ref() } {
        Some(TpdfValue(Node::Int(one))) => *one,
        Some(TpdfValue(Node::Uint(one))) => i64::try_from(*one).unwrap_or(0),
        _ => 0,
    }
}

/// An integer as an unsigned one, a character as its code point; 0 for one
/// below 0, and for anything else.
///
/// # Safety
///
/// As [`tpdf_value_kind`].
#[no_mangle]
pub unsafe extern "C" fn tpdf_value_uint(value: *const TpdfValue) -> u64 {
    match unsafe { value.as_ref() } {
        Some(TpdfValue(Node::Uint(one))) => *one,
        Some(TpdfValue(Node::Int(one))) => u64::try_from(*one).unwrap_or(0),
        _ => 0,
    }
}

/// A double; 0 for anything else.
///
/// # Safety
///
/// As [`tpdf_value_kind`].
#[no_mangle]
pub unsafe extern "C" fn tpdf_value_real(value: *const TpdfValue) -> f64 {
    match unsafe { value.as_ref() } {
        Some(TpdfValue(Node::Real(one))) => *one,
        _ => 0.0,
    }
}

/// Text in UTF-8, borrowed from the value, and its length in bytes written to
/// `len`: it is **not** null-terminated. Null for anything else.
///
/// # Safety
///
/// As [`tpdf_value_kind`]; `len` must be null or a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_value_text(
    value: *const TpdfValue,
    len: *mut usize,
) -> *const c_char {
    let found = match unsafe { value.as_ref() } {
        Some(TpdfValue(Node::Text(text))) => Some(text.as_bytes()),
        _ => None,
    };
    unsafe { lend(found, len) }.cast()
}

/// Bytes, borrowed from the value, and their length written to `len`. Null
/// for anything else.
///
/// # Safety
///
/// As [`tpdf_value_text`].
#[no_mangle]
pub unsafe extern "C" fn tpdf_value_bytes(value: *const TpdfValue, len: *mut usize) -> *const u8 {
    let found = match unsafe { value.as_ref() } {
        Some(TpdfValue(Node::Bytes(bytes))) => Some(bytes.as_slice()),
        _ => None,
    };
    unsafe { lend(found, len) }
}

/// Lends `found`, its length written to `len` where that is not null.
///
/// # Safety
///
/// `len` is null or a valid pointer.
pub(crate) unsafe fn lend(found: Option<&[u8]>, len: *mut usize) -> *const u8 {
    if let Some(len) = unsafe { len.as_mut() } {
        *len = found.map_or(0, <[u8]>::len);
    }
    found.map_or(ptr::null(), <[u8]>::as_ptr)
}

/// The value as the text the parity scripts hash, freed with
/// `tpdf_string_free`: every byte of it specified, the same in every
/// language.
///
/// # Safety
///
/// As [`tpdf_value_kind`]; `out` must be a valid pointer to write to.
#[no_mangle]
pub unsafe extern "C" fn tpdf_value_show(
    value: *const TpdfValue,
    out: *mut *mut c_char,
) -> TpdfStatus {
    call(|_| {
        ready(out)?;
        let text = match unsafe { value.as_ref() } {
            Some(value) => show::show(&value.0),
            None => show::show(&Node::Nothing),
        };
        unsafe { hand_text(out, ptr::null_mut(), Some(text)) };
        Ok(())
    })
}

// ---- building -----------------------------------------------------------------

fn new_value(node: Node) -> *mut TpdfValue {
    Box::into_raw(Box::new(TpdfValue(node)))
}

/// A value that is nothing, which a list or a record may hold.
///
/// # Safety
///
/// Free it with [`tpdf_value_free`], unless a list or a record takes it.
#[no_mangle]
pub unsafe extern "C" fn tpdf_value_new_nothing() -> *mut TpdfValue {
    new_value(Node::Nothing)
}

/// A boolean, true for anything but 0.
///
/// # Safety
///
/// As [`tpdf_value_new_nothing`].
#[no_mangle]
pub unsafe extern "C" fn tpdf_value_new_bool(value: c_int) -> *mut TpdfValue {
    new_value(Node::Bool(value != 0))
}

/// A signed integer.
///
/// # Safety
///
/// As [`tpdf_value_new_nothing`].
#[no_mangle]
pub unsafe extern "C" fn tpdf_value_new_int(value: i64) -> *mut TpdfValue {
    new_value(Node::Int(value))
}

/// An unsigned integer, or a character's code point.
///
/// # Safety
///
/// As [`tpdf_value_new_nothing`].
#[no_mangle]
pub unsafe extern "C" fn tpdf_value_new_uint(value: u64) -> *mut TpdfValue {
    new_value(Node::Uint(value))
}

/// A double.
///
/// # Safety
///
/// As [`tpdf_value_new_nothing`].
#[no_mangle]
pub unsafe extern "C" fn tpdf_value_new_real(value: f64) -> *mut TpdfValue {
    new_value(Node::Real(value))
}

/// Text, copied; null for what is not UTF-8.
///
/// # Safety
///
/// `text` must be null, which is empty text, or point to `len` bytes; the
/// rest as [`tpdf_value_new_nothing`].
#[no_mangle]
pub unsafe extern "C" fn tpdf_value_new_text(text: *const c_char, len: usize) -> *mut TpdfValue {
    let text = unsafe { bytes(text.cast(), len) }.unwrap_or_default();
    match std::str::from_utf8(text) {
        Ok(text) => new_value(Node::Text(text.to_owned())),
        Err(_) => {
            set_error("the text is not UTF-8");
            ptr::null_mut()
        }
    }
}

/// Bytes, copied.
///
/// # Safety
///
/// `data` must be null, which is no bytes, or point to `len` bytes; the rest
/// as [`tpdf_value_new_nothing`].
#[no_mangle]
pub unsafe extern "C" fn tpdf_value_new_bytes(data: *const u8, len: usize) -> *mut TpdfValue {
    let data = unsafe { bytes(data, len) }.unwrap_or_default();
    new_value(Node::Bytes(data.to_vec()))
}

/// An empty list, which [`tpdf_value_push`] fills.
///
/// # Safety
///
/// As [`tpdf_value_new_nothing`].
#[no_mangle]
pub unsafe extern "C" fn tpdf_value_new_list() -> *mut TpdfValue {
    new_value(Node::List(Vec::new()))
}

/// Arm `arm` of the enum numbered `type_number`, none of whose arms carry
/// anything.
///
/// # Safety
///
/// As [`tpdf_value_new_nothing`].
#[no_mangle]
pub unsafe extern "C" fn tpdf_value_new_arm(type_number: u16, arm: u16) -> *mut TpdfValue {
    let of = type_number;
    new_value(Node::Arm { of, arm })
}

/// A record of the type numbered `type_number` without a field yet, which
/// [`tpdf_value_push`] adds in their order; `arm` is 0 for a struct.
///
/// # Safety
///
/// As [`tpdf_value_new_nothing`].
#[no_mangle]
pub unsafe extern "C" fn tpdf_value_new_record(type_number: u16, arm: u16) -> *mut TpdfValue {
    let of = type_number;
    let fields = Vec::new();
    new_value(Node::Record { of, arm, fields })
}

/// Puts `value` at the end of a list or a record, which takes it: it is not
/// to be freed or used again. A null is nothing. A `to` that is neither frees
/// it.
///
/// # Safety
///
/// `to` must be a value that has not been freed, `value` null or another one
/// that no other holds.
#[no_mangle]
pub unsafe extern "C" fn tpdf_value_push(to: *mut TpdfValue, value: *mut TpdfValue) {
    let node = if value.is_null() {
        Node::Nothing
    } else {
        unsafe { Box::from_raw(value) }.0
    };
    if let Some(TpdfValue(Node::List(all) | Node::Record { fields: all, .. })) =
        unsafe { to.as_mut() }
    {
        all.push(node);
    }
}

/// Puts `value` in the place of field `index` of a record or node `index` of
/// a list, which takes it as [`tpdf_value_push`] does. Where there is no such
/// place, it is freed.
///
/// # Safety
///
/// As [`tpdf_value_push`].
#[no_mangle]
pub unsafe extern "C" fn tpdf_value_set(of: *mut TpdfValue, index: usize, value: *mut TpdfValue) {
    let node = if value.is_null() {
        Node::Nothing
    } else {
        unsafe { Box::from_raw(value) }.0
    };
    if let Some(TpdfValue(Node::List(all) | Node::Record { fields: all, .. })) =
        unsafe { of.as_mut() }
    {
        if let Some(place) = all.get_mut(index) {
            *place = node;
        }
    }
}

/// Releases a value and everything in it. Null is fine.
///
/// # Safety
///
/// `value` must be null, or a value a call handed over that has not been
/// freed and that no list or record took. A node read out of one is not.
#[no_mangle]
pub unsafe extern "C" fn tpdf_value_free(value: *mut TpdfValue) {
    if !value.is_null() {
        drop(unsafe { Box::from_raw(value) });
    }
}

/// Another value of the same data, freed with [`tpdf_value_free`], with a copy
/// of each live object in it: null where one has none, as an editor has not, or
/// was taken out of the value.
///
/// # Safety
///
/// As [`tpdf_value_kind`].
#[no_mangle]
pub unsafe extern "C" fn tpdf_value_copy(value: *const TpdfValue) -> *mut TpdfValue {
    let own = match unsafe { value.as_ref() } {
        Some(value) => value.0.copy(),
        None => Some(Node::Nothing),
    };
    own.map_or(std::ptr::null_mut(), new_value)
}

// ---- one block ----------------------------------------------------------------

/// The value in one block of bytes, whose form
/// `docs/design/bindings-write.md` gives, freed with `tpdf_buffer_free`.
///
/// # Safety
///
/// As [`tpdf_value_kind`]; `out` must be a valid pointer to write to.
#[no_mangle]
pub unsafe extern "C" fn tpdf_value_encode(
    value: *const TpdfValue,
    out: *mut *mut TpdfBuffer,
) -> TpdfStatus {
    call(|_| {
        ready(out)?;
        let block = match unsafe { value.as_ref() } {
            Some(value) => block::write(&value.0),
            None => block::write(&Node::Nothing),
        };
        unsafe { hand_bytes(out, Some(block)) };
        Ok(())
    })
}

/// The value a block of bytes is, freed with [`tpdf_value_free`]. Bytes that
/// are no block are [`TpdfStatus::BadArgument`], with the byte that is wrong.
///
/// A block names a live object by its place among `objects`, `count` values
/// that are one each (`tpdf_<type>_value`). The call takes every one, whatever
/// comes of it; a block without an object needs none, and null for them.
///
/// # Safety
///
/// `data` must point to `len` bytes, `objects` be null or point to `count`
/// values the engine made and the host has not freed, no two of them one, and
/// `out` be a valid pointer to write to.
#[no_mangle]
pub unsafe extern "C" fn tpdf_value_decode(
    data: *const u8,
    len: usize,
    objects: *const *mut TpdfValue,
    count: usize,
    out: *mut *mut TpdfValue,
) -> TpdfStatus {
    let mut handed = Vec::new();
    for at in 0..if objects.is_null() { 0 } else { count } {
        let object = unsafe { *objects.add(at) };
        handed.push((!object.is_null()).then(|| unsafe { Box::from_raw(object) }));
    }
    call(|_| {
        ready(out)?;
        let data = there(unsafe { bytes(data, len) }, "data")?;
        let mut object = |place: u32| {
            let own = handed.get_mut(usize::try_from(place).ok()?)?.take()?;
            match own.0 {
                Node::Object(object) => Some(object),
                _ => None,
            }
        };
        let node = block::read(data, &mut object).map_err(|wrong| bad(&wrong.to_string()))?;
        unsafe { *out = new_value(node) };
        Ok(())
    })
}

/// The facade's error the last refused call on this thread answered with, as
/// a value the caller frees; null where there was none. It is handed over
/// once.
///
/// # Safety
///
/// `out` must be a valid pointer to write to.
#[no_mangle]
pub unsafe extern "C" fn tpdf_last_error_value(out: *mut *mut TpdfValue) -> TpdfStatus {
    call(|_| {
        ready(out)?;
        unsafe { *out = last_error().map_or(ptr::null_mut(), new_value) };
        Ok(())
    })
}
