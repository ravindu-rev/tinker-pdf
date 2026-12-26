//! What every call of `projected/` is made of: what a host hands in read, what
//! the facade answers handed over, and what goes wrong said.
//!
//! What a set of areas needs of this is for its calls to say, so some of it
//! may be none's.

#![allow(dead_code)]

use std::cell::RefCell;
use std::ffi::{c_char, c_int, c_void, CStr};
use std::ptr;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use tinker_pdf_values::{Cx, Holds, Make, Mistake, Node, Spent, Take};

use crate::projected::status_of;
use crate::{set_error, text_for_host, TpdfBuffer, TpdfStatus, TpdfValue};

thread_local! {
    /// The facade's error the last refused call on this thread answered with.
    static LAST_ERROR: RefCell<Option<Node>> = const { RefCell::new(None) };
}

/// The facade's error the last refused call on this thread answered with,
/// taken.
pub(crate) fn last_error() -> Option<Node> {
    LAST_ERROR.with(|slot| slot.borrow_mut().take())
}

/// Forgets that error: what is refused next is not the facade's.
pub(crate) fn forget_error() {
    LAST_ERROR.with(|slot| *slot.borrow_mut() = None);
}

/// Runs a projected call: what it refuses is its status, its message left for
/// [`crate::tpdf_last_error_message`].
pub(crate) fn call(run: impl FnOnce(&Cx) -> Result<(), TpdfStatus>) -> TpdfStatus {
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
    cx: &'a Cx,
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
pub(crate) fn arm_of(one: impl Take, cx: &Cx) -> c_int {
    match one.take(cx) {
        Node::Arm { arm, .. } => c_int::from(arm),
        _ => -1,
    }
}

/// A function of the host's, for the call it is handed to
/// (`docs/design/bindings-write.md`, *Closures*).
///
/// It is called with `ctx` and with a list of what it is called with, which is
/// the engine's and lasts for that call; a live object is taken out of the list
/// by its place, `tpdf_<type>_take`. It hands back a value the engine takes, or
/// null for nothing. No unwind may leave it.
type HostFunction = extern "C" fn(*mut c_void, *const TpdfValue) -> *mut TpdfValue;

/// One, held while the call it is handed to runs.
pub(crate) struct Host {
    call: HostFunction,
    ctx: *mut c_void,
    name: &'static str,
    /// What was wrong with an answer of its, the first time one was.
    wrong: Mutex<Option<Mistake>>,
}

// SAFETY: a call that asks a function from its workers says so, and the host
// that hands one over promises it may be.
unsafe impl Send for Host {}
unsafe impl Sync for Host {}

/// The function of the argument `name`.
pub(crate) fn host(
    call: Option<HostFunction>,
    ctx: *mut c_void,
    name: &'static str,
) -> Result<Host, TpdfStatus> {
    let call = there(call, name)?;
    Ok(Host {
        call,
        ctx,
        name,
        wrong: Mutex::new(None),
    })
}

/// What a function of the host's answers when it is called with `args`.
fn asked<T: for<'a> Make<'a>>(
    call: HostFunction,
    ctx: *mut c_void,
    args: impl FnOnce(&Cx) -> Vec<Node>,
) -> Result<T, Mistake> {
    let cx = Cx::new();
    let args = TpdfValue(Node::List(args(&cx)));
    let answer = call(ctx, &args);
    let answer = if answer.is_null() {
        Node::Nothing
    } else {
        // SAFETY: a function hands back a value of the engine's, once.
        unsafe { Box::from_raw(answer) }.0
    };
    T::make(&answer, &cx)
}

impl Host {
    /// What it answers when it is called with `args`, and a `T`'s default where
    /// that is none.
    pub(crate) fn ask<T>(&self, args: impl FnOnce(&Cx) -> Vec<Node>) -> T
    where
        T: Default + for<'a> Make<'a>,
    {
        asked(self.call, self.ctx, args).unwrap_or_else(|mistake| {
            let mut wrong = self.wrong.lock().unwrap_or_else(PoisonError::into_inner);
            wrong.get_or_insert(mistake);
            T::default()
        })
    }

    /// Whether every answer was what is asked for, once the call is over.
    pub(crate) fn done(self) -> Result<(), TpdfStatus> {
        let wrong = self.wrong.into_inner();
        match wrong.unwrap_or_else(PoisonError::into_inner) {
            Some(mistake) => Err(bad(&mistake.inside(self.name).to_string())),
            None => Ok(()),
        }
    }
}

/// What lets go of the context of a function a host hands over for good.
type HostFree = extern "C" fn(*mut c_void);

/// A function of the host's that the engine keeps, and may call from any thread
/// until it lets go of it.
///
/// Nobody is there to be told of a wrong answer, whatever call it is asked in:
/// one of another kind than the facade takes is as none.
pub(crate) struct Kept {
    call: Option<HostFunction>,
    ctx: *mut c_void,
    free: Option<HostFree>,
}

// SAFETY: a call that keeps a function says that any thread may call it and let
// go of it, and the host that hands one over promises that it may.
unsafe impl Send for Kept {}
unsafe impl Sync for Kept {}

/// A function a host hands over for good: its context is the engine's from
/// here on, whatever comes of the call.
pub(crate) fn kept(call: Option<HostFunction>, ctx: *mut c_void, free: Option<HostFree>) -> Kept {
    Kept { call, ctx, free }
}

impl Kept {
    /// The same, where the argument `name` has a function.
    pub(crate) fn there(self, name: &str) -> Result<Kept, TpdfStatus> {
        there(self.call, name)?;
        Ok(self)
    }

    /// What it answers when it is called with `args`, and a `T`'s default where
    /// that is none.
    pub(crate) fn ask<T>(&self, args: impl FnOnce(&Cx) -> Vec<Node>) -> T
    where
        T: Default + for<'a> Make<'a>,
    {
        let answer = self.call.map(|call| asked(call, self.ctx, args));
        answer.and_then(Result::ok).unwrap_or_default()
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        if let Some(free) = self.free {
            free(self.ctx);
        }
    }
}

/// Lets go of a function a host handed over for good, for a host whose own
/// language may not be called from wherever the engine lets go of one: hand
/// this over as its `free`, and as its context the address of an `int32_t` of
/// the host's, which this sets to 1 and which stays there until it is.
///
/// # Safety
///
/// `ctx` is null or the address of an aligned `int32_t` that only this writes
/// to.
#[no_mangle]
pub extern "C" fn tpdf_host_let_go(ctx: *mut c_void) {
    if let Some(flag) = ptr::NonNull::new(ctx.cast::<i32>()) {
        // SAFETY: the host says it is there, aligned, and written to by nobody
        // else.
        let flag = unsafe { AtomicI32::from_ptr(flag.as_ptr()) };
        flag.store(1, Ordering::Release);
    }
}

/// A number, a boolean or a character of the facade as the ABI has it.
pub(crate) trait Plain<N> {
    fn number(self) -> N;
}

macro_rules! plain {
    ($($own:ty => $to:ty: |$one:ident| $number:expr;)+) => {$(
        impl Plain<$to> for $own {
            fn number(self) -> $to {
                let $one = self;
                $number
            }
        }
    )+};
}

plain! {
    bool => c_int: |one| c_int::from(one);
    char => u32: |one| u32::from(one);
    u8 => u8: |one| one;
    u16 => u16: |one| one;
    u32 => u32: |one| one;
    u64 => u64: |one| one;
    usize => u64: |one| one as u64;
    i8 => i8: |one| one;
    i16 => i16: |one| one;
    i32 => i32: |one| one;
    i64 => i64: |one| one;
    isize => i64: |one| one as i64;
    f32 => f64: |one| f64::from(one);
    f64 => f64: |one| one;
    // Nanoseconds.
    Duration => u64: |one| u64::try_from(one.as_nanos()).unwrap_or(u64::MAX);
}

/// The number `one` crosses as.
pub(crate) fn plain<T: Plain<N>, N>(one: T) -> N {
    one.number()
}

/// Holds the build to it that a handle may be read from any thread and freed
/// on whichever a host's collector runs.
macro_rules! shared {
    ($handle:ty) => {
        const _: () = {
            const fn shared<T: Send + Sync>() {}
            shared::<$handle>()
        };
    };
}
#[allow(unused_imports)] // Where there is a live object.
pub(crate) use shared;

fn used_up(spent: Spent) -> TpdfStatus {
    set_error(&spent.to_string());
    TpdfStatus::SpentHandle
}

/// The live object a host handed in as the argument `name`, which the call
/// reads.
///
/// # Safety
///
/// `handle` is null or one the engine made and the host has not freed, and no
/// other call changes it meanwhile.
pub(crate) unsafe fn held<'a, H: Holds>(
    handle: *const H,
    name: &str,
) -> Result<&'a H::Of, TpdfStatus> {
    let handle: Option<&'a H> = unsafe { handle.as_ref() };
    there(handle, name)?.lend(name).map_err(used_up)
}

/// The same of one a host may leave out.
///
/// # Safety
///
/// As [`held`].
pub(crate) unsafe fn held_or_none<'a, H: Holds>(
    handle: *const H,
    name: &str,
) -> Result<Option<&'a H::Of>, TpdfStatus> {
    let handle: Option<&'a H> = unsafe { handle.as_ref() };
    let held = handle.map(|handle| handle.lend(name)).transpose();
    held.map_err(used_up)
}

/// The live object a host handed in as the argument `name`, which the call
/// changes.
///
/// # Safety
///
/// As [`held`], and no other call has it meanwhile.
pub(crate) unsafe fn changed<'a, H: Holds>(
    handle: *mut H,
    name: &str,
) -> Result<&'a mut H::Of, TpdfStatus> {
    let handle: Option<&'a mut H> = unsafe { handle.as_mut() };
    there(handle, name)?.change(name).map_err(used_up)
}

/// The same of one a host may leave out.
///
/// # Safety
///
/// As [`changed`].
pub(crate) unsafe fn changed_or_none<'a, H: Holds>(
    handle: *mut H,
    name: &str,
) -> Result<Option<&'a mut H::Of>, TpdfStatus> {
    let handle: Option<&'a mut H> = unsafe { handle.as_mut() };
    let held = handle.map(|handle| handle.change(name)).transpose();
    held.map_err(used_up)
}

/// The live object a host handed in as the argument `name`, which the call
/// `by` uses up: the handle is still its caller's to free.
///
/// # Safety
///
/// As [`changed`].
pub(crate) unsafe fn spent<H: Holds>(
    handle: *mut H,
    name: &str,
    by: &'static str,
) -> Result<H::Of, TpdfStatus> {
    let handle = unsafe { handle.as_mut() };
    there(handle, name)?.spend(name, by).map_err(used_up)
}

/// The same of one a host may leave out.
///
/// # Safety
///
/// As [`changed`].
pub(crate) unsafe fn spent_or_none<H: Holds>(
    handle: *mut H,
    name: &str,
    by: &'static str,
) -> Result<Option<H::Of>, TpdfStatus> {
    let handle = unsafe { handle.as_mut() };
    let own = handle.map(|handle| handle.spend(name, by)).transpose();
    own.map_err(used_up)
}

/// Refuses one handle handed in as two arguments of which the call changes
/// one: it would be two of what may only be one.
pub(crate) fn apart<H>(
    one: *const H,
    other: *const H,
    name: &str,
    other_name: &str,
) -> Result<(), TpdfStatus> {
    if !one.is_null() && ptr::eq(one, other) {
        return Err(bad(&format!("{name} and {other_name} are one handle")));
    }
    Ok(())
}

/// Hands a live object over, null where there is none.
///
/// # Safety
///
/// As [`hand`].
pub(crate) unsafe fn hand_object<H: Holds>(out: *mut *mut H, answer: Option<H::Of>) {
    let answer = answer.map(|answer| Box::into_raw(Box::new(H::holding(answer))));
    unsafe { *out = answer.unwrap_or(ptr::null_mut()) };
}

/// Releases a handle. Null is fine.
///
/// # Safety
///
/// `handle` is null or one the engine made and the host has not freed.
pub(crate) unsafe fn free<H>(handle: *mut H) {
    if !handle.is_null() {
        drop(unsafe { Box::from_raw(handle) });
    }
}

/// The live object at `place` among those of a value, taken out of it.
///
/// # Safety
///
/// `value` is null or a value the engine made and the host has not freed.
pub(crate) unsafe fn take_object<T: std::any::Any>(
    value: *const TpdfValue,
    place: u32,
) -> Result<T, TpdfStatus> {
    let value = there(unsafe { value.as_ref() }, "value")?;
    let objects = value.0.objects();
    let object = usize::try_from(place).ok().and_then(|at| objects.get(at));
    let object = object.ok_or_else(|| bad(&format!("the value has no object {place}")))?;
    object.take().ok_or_else(|| {
        bad(&format!(
            "the value's object {place} is another, or taken already"
        ))
    })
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
pub(crate) unsafe fn hand(out: *mut *mut TpdfValue, answer: impl Take, cx: &Cx) {
    let answer = match answer.take(cx) {
        Node::Nothing => ptr::null_mut(),
        node => Box::into_raw(Box::new(TpdfValue(node))),
    };
    unsafe { *out = answer };
}

/// Hands `answer` over as text, null where it is nothing, and how long it is
/// where that is asked: a null byte may stand inside it.
///
/// # Safety
///
/// As [`hand`]; `len` is null or can be written to.
pub(crate) unsafe fn hand_text(out: *mut *mut c_char, len: *mut usize, answer: Option<String>) {
    let how_long = answer.as_ref().map_or(0, String::len);
    let answer = answer.map_or(ptr::null_mut(), |text| text_for_host(&text));
    unsafe {
        *out = answer;
        if !len.is_null() {
            *len = how_long;
        }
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
pub(crate) fn refused(error: impl Take + std::fmt::Display, cx: &Cx) -> TpdfStatus {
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

#[cfg(test)]
mod tests {
    use super::*;
    use tinker_pdf_values::{show, Held, Object};

    /// A live object as `projected/` has every one.
    struct Handle {
        held: Held<String>,
    }

    tinker_pdf_values::holds!(Handle, String);

    /// A null byte inside a text is one of its own: its length says so, and it
    /// is freed whole.
    #[test]
    fn a_text_is_handed_over_whole_whatever_is_in_it() {
        let (mut out, mut len) = (ptr::null_mut(), usize::MAX);
        for text in ["", "a", "a\0b", "\0\0", "é\0"] {
            unsafe { hand_text(&mut out, &mut len, Some(text.to_owned())) };
            assert_eq!(len, text.len());
            let own = unsafe { std::slice::from_raw_parts(out.cast::<u8>(), len + 1) };
            assert_eq!(own, [text.as_bytes(), &[0]].concat());
            unsafe { crate::tpdf_string_free(out) };
        }
        unsafe {
            hand_text(
                &mut out,
                ptr::null_mut(),
                Some("no length asked".to_owned()),
            )
        };
        assert_eq!(
            unsafe { CStr::from_ptr(out) }.to_str(),
            Ok("no length asked")
        );
        unsafe { crate::tpdf_string_free(out) };
        unsafe { hand_text(&mut out, &mut len, None) };
        assert!(out.is_null());
        assert_eq!(len, 0);
    }

    /// What a message quotes may have a null byte, and it is said all the same.
    #[test]
    fn a_message_with_a_null_byte_in_it_is_said() {
        assert_eq!(bad("no `a\0b` here"), TpdfStatus::BadArgument);
        assert_eq!(message(), "no `a b` here");
    }

    fn message() -> String {
        let text = unsafe { crate::tpdf_last_error_message() };
        assert!(!text.is_null(), "a refusal says why");
        let text = unsafe { CStr::from_ptr(text) };
        text.to_str().expect("a message is UTF-8").to_owned()
    }

    #[test]
    fn a_spent_handle_is_refused_by_the_call_that_spent_it() {
        let mut handle = Handle::holding("one".to_owned());
        let own = unsafe { spent(&mut handle, "text", "tpdf_text_finish") };
        assert_eq!(own, Ok("one".to_owned()));
        let refused = [
            unsafe { held(&handle, "text") }.map(drop),
            unsafe { changed(&mut handle, "text") }.map(drop),
            unsafe { spent(&mut handle, "text", "tpdf_text_again") }.map(drop),
        ];
        for refused in refused {
            assert_eq!(refused, Err(TpdfStatus::SpentHandle));
            assert_eq!(
                message(),
                "text: this handle was consumed by tpdf_text_finish"
            );
        }
    }

    #[test]
    fn a_handle_that_is_not_there_is_refused_by_its_name() {
        let none: *mut Handle = ptr::null_mut();
        let refused = unsafe { held::<Handle>(none, "text") };
        assert_eq!(refused, Err(TpdfStatus::BadArgument));
        assert_eq!(message(), "text is null");
        // One that may be left out is none.
        assert_eq!(unsafe { held_or_none::<Handle>(none, "text") }, Ok(None));
        assert_eq!(unsafe { spent_or_none(none, "text", "a call") }, Ok(None));
        unsafe { free(none) };
    }

    #[test]
    fn one_handle_is_not_two_where_a_call_changes_it() {
        let handle = Handle::holding("one".to_owned());
        let other = Handle::holding("one".to_owned());
        assert_eq!(apart(&handle, &other, "to", "from"), Ok(()));
        let none: *const Handle = ptr::null();
        assert_eq!(apart(none, none, "to", "from"), Ok(()));
        let refused = apart(&handle, &handle, "to", "from");
        assert_eq!(refused, Err(TpdfStatus::BadArgument));
        assert_eq!(message(), "to and from are one handle");
    }

    #[test]
    fn a_value_gives_each_of_its_objects_once() {
        let object = |text: &str| Node::Object(Object::new(3, text.to_owned()));
        let value = TpdfValue(Node::List(vec![object("one"), object("two")]));
        let take = |place: u32| unsafe { take_object::<String>(&value, place) };
        assert_eq!(take(1), Ok("two".to_owned()));
        assert_eq!(take(0), Ok("one".to_owned()));
        for (place, why) in [
            (1, "the value's object 1 is another, or taken already"),
            (2, "the value has no object 2"),
        ] {
            assert_eq!(take(place), Err(TpdfStatus::BadArgument));
            assert_eq!(message(), why);
        }
    }

    #[test]
    fn a_refusal_of_the_facades_has_a_status_a_sentence_and_a_value() {
        let cx = Cx::new();
        let status = refused(tinker_pdf::DocumentError::PasswordRequired, &cx);
        assert_eq!(status, TpdfStatus::DocumentErrorPasswordRequired);
        let sentence = tinker_pdf::DocumentError::PasswordRequired.to_string();
        assert_eq!(message(), sentence);
        let error = last_error().expect("the error is kept");
        let whole = tinker_pdf::DocumentError::PasswordRequired.take(&cx);
        assert_eq!(show::show(&error), show::show(&whole));
        assert!(last_error().is_none(), "it is handed over once");
        // A host's own mistake is none of the facade's.
        refused(tinker_pdf::DocumentError::PasswordRequired, &cx);
        bad("a mistake");
        assert!(last_error().is_none());
    }
}
