//! What every call of `projected/` is made of: what a host hands in read, what
//! the facade answers handed over, and what goes wrong said.
//!
//! What a set of areas needs of this is for its calls to say, so some of it
//! may be none's.

#![allow(dead_code)]

use std::cell::RefCell;
use std::ffi::{c_char, c_int, CStr};
use std::ptr;

use tinker_pdf_values::{Cx, Make, Node, Take};

use crate::projected::status_of;
use crate::{hand_over_string, set_error, TpdfBuffer, TpdfStatus, TpdfValue};

thread_local! {
    /// The facade's error the last refused call on this thread answered with.
    static LAST_ERROR: RefCell<Option<Node>> = const { RefCell::new(None) };
}

/// The facade's error the last refused call on this thread answered with,
/// taken.
pub(crate) fn last_error() -> Option<Node> {
    LAST_ERROR.with(|slot| slot.borrow_mut().take())
}

/// Runs a projected call: what it refuses is its status, its message left for
/// [`crate::tpdf_last_error_message`].
pub(crate) fn call(run: impl FnOnce(&Cx<'_>) -> Result<(), TpdfStatus>) -> TpdfStatus {
    let cx = Cx::new();
    match run(&cx) {
        Ok(()) => TpdfStatus::Ok,
        Err(status) => status,
    }
}

/// Refuses a host's own mistake, which `message` names.
pub(crate) fn bad(message: &str) -> TpdfStatus {
    set_error(message);
    TpdfStatus::BadArgument
}

/// Refuses a call with nowhere to write its answer.
pub(crate) fn ready<T>(out: *mut T) -> Result<(), TpdfStatus> {
    if out.is_null() {
        return Err(bad("the pointer the answer is written to is null"));
    }
    Ok(())
}

/// The value a host handed in as the argument `name`.
///
/// # Safety
///
/// `value` is null or a value the engine made and the host has not freed.
pub(crate) unsafe fn given<'a>(
    value: *const TpdfValue,
    name: &str,
) -> Result<&'a Node, TpdfStatus> {
    match unsafe { value.as_ref() } {
        Some(value) => Ok(&value.0),
        None => Err(bad(&format!("{name} is null"))),
    }
}

/// `node`, the argument `name`, as the type the facade takes.
pub(crate) fn made<'a, T: Make<'a>>(
    node: &'a Node,
    name: &str,
    cx: &'a Cx<'a>,
) -> Result<T, TpdfStatus> {
    T::make(node, cx).map_err(|mistake| bad(&mistake.inside(name).to_string()))
}

/// The text a host handed in as the argument `name`, null where it left it
/// out.
///
/// # Safety
///
/// `text` is null or a null-terminated string that lasts the call.
pub(crate) unsafe fn text<'a>(
    text: *const c_char,
    name: &str,
) -> Result<Option<&'a str>, TpdfStatus> {
    if text.is_null() {
        return Ok(None);
    }
    let text = unsafe { CStr::from_ptr(text) }.to_str();
    let text = text.map_err(|_| bad(&format!("{name} is not UTF-8")))?;
    Ok(Some(text))
}

/// The bytes a host handed in as the argument `name`, null where it left them
/// out.
///
/// # Safety
///
/// `bytes` is null or points to `len` bytes that last the call.
pub(crate) unsafe fn bytes<'a>(bytes: *const u8, len: usize) -> Option<&'a [u8]> {
    (!bytes.is_null()).then(|| unsafe { std::slice::from_raw_parts(bytes, len) })
}

/// The arm a host numbered `raw` of the enum numbered `of`: one no enum has is
/// refused where the node is made the enum.
pub(crate) fn arm(of: u16, raw: c_int) -> Node {
    let arm = u16::try_from(raw).unwrap_or(u16::MAX);
    Node::Arm { of, arm }
}

/// The number of the arm `one` is.
pub(crate) fn arm_of(one: impl Take, cx: &Cx<'_>) -> c_int {
    match one.take(cx) {
        Node::Arm { arm, .. } => c_int::from(arm),
        _ => -1,
    }
}

/// `found`, or the refusal of the argument `name` left out.
pub(crate) fn there<T>(found: Option<T>, name: &str) -> Result<T, TpdfStatus> {
    found.ok_or_else(|| bad(&format!("{name} is null")))
}

/// Hands `answer` over as a value, null where it is nothing.
///
/// # Safety
///
/// `out` is a valid pointer, which [`ready`] has held not to be null.
pub(crate) unsafe fn hand(out: *mut *mut TpdfValue, answer: impl Take, cx: &Cx<'_>) {
    let answer = match answer.take(cx) {
        Node::Nothing => ptr::null_mut(),
        node => Box::into_raw(Box::new(TpdfValue(node))),
    };
    unsafe { *out = answer };
}

/// Hands `answer` over as text, null where it is nothing.
///
/// # Safety
///
/// As [`hand`].
pub(crate) unsafe fn hand_text(
    out: *mut *mut c_char,
    answer: Option<String>,
) -> Result<(), TpdfStatus> {
    match unsafe { hand_over_string(out, answer.as_deref()) } {
        TpdfStatus::Ok => Ok(()),
        status => Err(status),
    }
}

/// Hands `answer` over as a buffer, null where it is nothing.
///
/// # Safety
///
/// As [`hand`].
pub(crate) unsafe fn hand_bytes(out: *mut *mut TpdfBuffer, answer: Option<Vec<u8>>) {
    let answer = match answer {
        Some(inner) => Box::into_raw(Box::new(TpdfBuffer { inner })),
        None => ptr::null_mut(),
    };
    unsafe { *out = answer };
}

/// Hands over a number, a boolean or an arm that may not be there.
///
/// # Safety
///
/// As [`hand`], of both pointers.
pub(crate) unsafe fn hand_option<T>(has: *mut c_int, out: *mut T, answer: Option<T>) {
    unsafe { *has = c_int::from(answer.is_some()) };
    if let Some(answer) = answer {
        unsafe { *out = answer };
    }
}

/// What a call refuses with where the facade does: its arm's status, the
/// error's own sentence for the message, and the error for
/// [`crate::tpdf_last_error_value`].
pub(crate) fn refused(error: impl Take + std::fmt::Display, cx: &Cx<'_>) -> TpdfStatus {
    set_error(&error.to_string());
    let error = error.take(cx);
    let status = match error {
        Node::Arm { of, arm } | Node::Record { of, arm, .. } => status_of(of, arm),
        _ => TpdfStatus::ValueRefused,
    };
    LAST_ERROR.with(|slot| *slot.borrow_mut() = Some(error));
    status
}

/// Lends what a constant is, its length written to `len`.
///
/// # Safety
///
/// `len` is null or a valid pointer.
pub(crate) unsafe fn lent(found: &'static [u8], len: *mut usize) -> *const u8 {
    unsafe { crate::values::lend(Some(found), len) }
}
