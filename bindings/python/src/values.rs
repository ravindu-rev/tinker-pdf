//! The facade's values as Python's own objects, made of the trees of nodes
//! `tinker-pdf-values` takes them apart into, by the table of what each type
//! is made of (`docs/design/bindings-write.md`, *Values*).
//!
//! A struct is an object of a class of its own, whose attributes are its
//! fields; an enum that carries something is one whose `kind` is the arm, in
//! snake case, and whose other attributes are that arm's fields; and an enum
//! that carries nothing is the arm's name. The classes are made at import,
//! each a subclass of [`Value`], and the calls on them are functions the area
//! modules under `projected/` hang on them. What is no data is a live object,
//! of a class of its own that holds it.

use std::collections::HashMap;
use std::sync::Mutex;

use pyo3::exceptions::{PyAttributeError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyByteArray, PyBytes, PyDict, PyList, PyString, PyTuple, PyType};
use pyo3::{PyClass, PyClassInitializer};

use tinker_pdf_values::table::{self, snake, Field, Is, Shape, Type};
use tinker_pdf_values::{
    default_of, show, Cx, Holds, Make, Mistake, Node, Object, Spent, Take, RESULT, TYPES,
};

use crate::projected::objects;

/// The class of each type that is a record, by the type's number.
static CLASSES: PyOnceLock<HashMap<u16, Py<PyType>>> = PyOnceLock::new();

/// A value of the facade: its fields as read-only attributes, compared and
/// shown by them.
#[pyclass(name = "Value", module = "tinker_pdf", subclass, frozen)]
pub struct Value {
    ty: &'static Type,
    arm: u16,
    fields: Vec<Py<PyAny>>,
}

/// What the engine hands a class to make an object of, which no caller can.
#[pyclass(frozen)]
struct Parts(Mutex<Option<(u16, Vec<Py<PyAny>>)>>);

/// What went right or what went wrong, where a value holds either: one of
/// the two is `None`.
#[pyclass(name = "Result", module = "tinker_pdf", frozen, get_all)]
pub struct Either {
    ok: Option<Py<PyAny>>,
    error: Option<Py<PyAny>>,
}

#[pymethods]
impl Either {
    #[new]
    #[pyo3(signature = (ok=None, error=None))]
    fn new(ok: Option<Py<PyAny>>, error: Option<Py<PyAny>>) -> Either {
        Either { ok, error }
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        let (name, one) = match (&self.error, &self.ok) {
            (Some(error), _) => ("error", error.bind(py).repr()?.to_string()),
            (None, Some(ok)) => ("ok", ok.bind(py).repr()?.to_string()),
            (None, None) => ("ok", "None".to_string()),
        };
        Ok(format!("Result({name}={one})"))
    }

    fn __eq__(&self, py: Python<'_>, other: &Bound<'_, PyAny>) -> PyResult<bool> {
        let Ok(other) = other.cast::<Either>() else {
            return Ok(false);
        };
        let other = other.get();
        let same = |own: &Option<Py<PyAny>>, other: &Option<Py<PyAny>>| match (own, other) {
            (Some(own), Some(other)) => own.bind(py).eq(other),
            (None, None) => Ok(true),
            _ => Ok(false),
        };
        Ok(same(&self.ok, &other.ok)? && same(&self.error, &other.error)?)
    }
}

impl Value {
    fn known(&self) -> &'static [Field] {
        self.ty.fields(self.arm).unwrap_or_default()
    }

    /// The arm's name, where the type is an enum.
    fn kind(&self) -> Option<String> {
        let arm = self.ty.arms().find(|arm| arm.number == self.arm);
        arm.map(|arm| snake(arm.name))
    }
}

#[pymethods]
impl Value {
    /// Made of its fields, by their names or in their order; of an enum that
    /// carries something the arm's name comes first, as `kind`. A field left
    /// out is the facade's default, and an error where it has none.
    #[new]
    #[classmethod]
    #[pyo3(signature = (*args, **kwargs))]
    fn new(
        cls: &Bound<'_, PyType>,
        args: &Bound<'_, PyTuple>,
        kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Value> {
        let py = cls.py();
        let number: u16 = match cls.getattr("_type") {
            Ok(number) => number.extract()?,
            Err(_) => {
                return Err(PyTypeError::new_err(
                    "Value is what every value is, and none",
                ))
            }
        };
        let ty = Type::of(number).ok_or_else(|| PyTypeError::new_err("no type of the facade"))?;
        if let Ok(parts) = args
            .get_item(0)
            .and_then(|one| Ok(one.cast_into::<Parts>()?))
        {
            let mut held = parts
                .get()
                .0
                .lock()
                .unwrap_or_else(|held| held.into_inner());
            if let Some((arm, fields)) = held.take() {
                return Ok(Value { ty, arm, fields });
            }
        }
        let mut given: Vec<Bound<'_, PyAny>> = args.iter().collect();
        let named = match kwargs {
            Some(kwargs) => kwargs.copy()?,
            None => PyDict::new(py),
        };
        let take = |name: &str| -> PyResult<Option<Bound<'_, PyAny>>> {
            let found = named.get_item(name)?;
            if found.is_some() {
                named.del_item(name)?;
            }
            Ok(found)
        };
        let mut defaults = None;
        let arm = if let Shape::Arms(_) = ty.shape {
            let kind = match take("kind")? {
                Some(kind) => Some(kind),
                None if given.is_empty() => None,
                None => Some(given.remove(0)),
            };
            if let Some(kind) = kind {
                let kind: String = kind.extract()?;
                ty.arm(&kind)
                    .ok_or_else(|| PyValueError::new_err(format!("{} has no {kind:?}", ty.name)))?
            } else {
                // One of nothing is the facade's default, where it has one.
                let (arm, fields) = default_of_facade(number)
                    .filter(|_| named.is_empty())
                    .ok_or_else(|| {
                        PyTypeError::new_err(format!("{} asks for its kind", ty.name))
                    })?;
                defaults = Some(fields);
                arm
            }
        } else {
            0
        };
        let known = ty.fields(arm).unwrap_or_default();
        if given.len() > known.len() {
            let most = known.len();
            return Err(PyTypeError::new_err(format!(
                "{} has {most} fields",
                ty.name
            )));
        }
        let mut given = given.into_iter();
        let mut fields = Vec::with_capacity(known.len());
        for (at, field) in known.iter().enumerate() {
            let own = match (given.next(), take(field.name)?) {
                (Some(_), Some(_)) => {
                    let message = format!("{} was given {} twice", ty.name, field.name);
                    return Err(PyTypeError::new_err(message));
                }
                (Some(own), None) | (None, Some(own)) => own.unbind(),
                (None, None) => {
                    let defaults = defaults.get_or_insert_with(|| default_fields(number, arm));
                    match defaults.get_mut(at) {
                        Some(node) => {
                            let node = std::mem::replace(node, Node::Nothing);
                            object(py, node, field.is)?
                        }
                        None if field.is.starts_with('?') => py.None(),
                        None => {
                            let message = format!("{} asks for its {}", ty.name, field.name);
                            return Err(PyTypeError::new_err(message));
                        }
                    }
                }
            };
            // What is no such field is refused where it is written, not where
            // the value is handed in.
            node(own.bind(py), field.is, field.name)?;
            fields.push(own);
        }
        if let Some(name) = named.keys().iter().next() {
            return Err(PyTypeError::new_err(format!("{} has no {name}", ty.name)));
        }
        Ok(Value { ty, arm, fields })
    }

    fn __getattr__(&self, py: Python<'_>, name: &str) -> PyResult<Py<PyAny>> {
        if let (Shape::Arms(_), "kind", Some(kind)) = (self.ty.shape, name, self.kind()) {
            return Ok(kind.into_pyobject(py)?.into_any().unbind());
        }
        let at = self.known().iter().position(|field| field.name == name);
        match at.and_then(|at| self.fields.get(at)) {
            Some(own) => Ok(own.clone_ref(py)),
            None => Err(PyAttributeError::new_err(format!(
                "{} has no {name:?}",
                self.ty.name
            ))),
        }
    }

    fn __dir__(slf: &Bound<'_, Self>) -> PyResult<Vec<String>> {
        let mut names: Vec<String> = slf.get_type().dir()?.extract()?;
        let own = slf.get();
        if let Shape::Arms(_) = own.ty.shape {
            names.push("kind".to_string());
        }
        names.extend(own.known().iter().map(|field| field.name.to_string()));
        names.sort();
        Ok(names)
    }

    fn __repr__(slf: &Bound<'_, Self>) -> PyResult<String> {
        let own = slf.get();
        let mut all = Vec::new();
        if let (Shape::Arms(_), Some(kind)) = (own.ty.shape, own.kind()) {
            all.push(format!("kind='{kind}'"));
        }
        for (field, one) in own.known().iter().zip(&own.fields) {
            all.push(format!("{}={}", field.name, one.bind(slf.py()).repr()?));
        }
        Ok(format!("{}({})", slf.get_type().name()?, all.join(", ")))
    }

    fn __eq__(&self, py: Python<'_>, other: &Bound<'_, PyAny>) -> PyResult<bool> {
        let Ok(other) = other.cast::<Value>() else {
            return Ok(false);
        };
        let other = other.get();
        if (self.ty.number, self.arm) != (other.ty.number, other.arm) {
            return Ok(false);
        }
        for (own, other) in self.fields.iter().zip(&other.fields) {
            if !own.bind(py).eq(other)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn __hash__(&self, py: Python<'_>) -> PyResult<isize> {
        let fields = self.fields.iter().map(|field| field.clone_ref(py));
        let all = PyTuple::new(py, fields)?;
        (self.ty.number, self.arm, all).into_pyobject(py)?.hash()
    }

    /// The same with these fields set, as a named tuple's.
    #[pyo3(signature = (**changes))]
    fn _replace(slf: &Bound<'_, Self>, changes: Option<&Bound<'_, PyDict>>) -> PyResult<Py<PyAny>> {
        let py = slf.py();
        let own = slf.get();
        let all = PyDict::new(py);
        if let (Shape::Arms(_), Some(kind)) = (own.ty.shape, own.kind()) {
            all.set_item("kind", kind)?;
        }
        for (field, own) in own.known().iter().zip(&own.fields) {
            all.set_item(field.name, own)?;
        }
        if let Some(changes) = changes {
            all.update(changes.as_mapping())?;
        }
        Ok(slf.get_type().call((), Some(&all))?.unbind())
    }
}

/// The facade's default of a type, where it has one: its arm and its fields.
fn default_of_facade(number: u16) -> Option<(u16, Vec<Node>)> {
    match default_of(number, &Cx::new())? {
        Node::Record { arm, fields, .. } => Some((arm, fields)),
        _ => None,
    }
}

/// The fields of that default, where it is of the arm; none where there is no
/// such default.
fn default_fields(number: u16, arm: u16) -> Vec<Node> {
    let own = default_of_facade(number).filter(|(own, _)| *own == arm);
    own.map(|(_, fields)| fields).unwrap_or_default()
}

/// A call on a class, a function that takes the object first: Python binds
/// only functions of its own to one, so this does.
#[pyclass(frozen, module = "tinker_pdf")]
struct Method {
    function: Py<PyAny>,
}

#[pymethods]
impl Method {
    fn __get__(
        &self,
        py: Python<'_>,
        instance: Option<&Bound<'_, PyAny>>,
        _owner: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Py<PyAny>> {
        let Some(instance) = instance else {
            return Ok(self.function.clone_ref(py));
        };
        let bind = py.import("types")?.getattr("MethodType")?;
        Ok(bind.call1((&self.function, instance))?.unbind())
    }
}

/// Makes the classes and puts them in the module.
pub fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = module.py();
    module.add_class::<Value>()?;
    module.add_class::<Either>()?;
    module.add_function(wrap_pyfunction!(show_value, module)?)?;
    let make = py.get_type::<PyType>();
    let base = PyTuple::new(py, [py.get_type::<Value>()])?;
    let none = PyTuple::empty(py);
    let mut classes = HashMap::new();
    for ty in TYPES {
        let own = PyDict::new(py);
        own.set_item("__module__", "tinker_pdf")?;
        own.set_item("__slots__", &none)?;
        let base = match ty.shape {
            Shape::Object => continue,
            // An arm that carries nothing is its name: the class has each, and
            // the calls that take one.
            Shape::Plain(arms) => {
                for arm in arms {
                    let name = snake(arm.name);
                    own.set_item(name.to_uppercase(), name)?;
                }
                &none
            }
            _ => {
                own.set_item("_type", ty.number)?;
                &base
            }
        };
        // A class written by hand has its name first.
        let name = match module.hasattr(ty.name)? {
            true => format!("{}Value", ty.name),
            false => ty.name.to_string(),
        };
        let class = make.call1((&name, base, own))?.cast_into::<PyType>()?;
        module.add(&*name, &class)?;
        if !matches!(ty.shape, Shape::Plain(_)) {
            classes.insert(ty.number, class.unbind());
        }
    }
    let _ = CLASSES.set(py, classes);
    Ok(())
}

/// Hangs a call on a class of the module, by the class's name.
pub fn method(
    module: &Bound<'_, PyModule>,
    class: &str,
    name: &str,
    function: Bound<'_, PyAny>,
) -> PyResult<()> {
    let function = function.unbind();
    module
        .getattr(class)?
        .setattr(name, Py::new(module.py(), Method { function })?)
}

/// Hangs a function that takes no object of it on a class of the module.
#[allow(dead_code)] // For the areas that have one.
pub fn static_method(
    module: &Bound<'_, PyModule>,
    class: &str,
    name: &str,
    function: Bound<'_, PyAny>,
) -> PyResult<()> {
    // A builtin function binds to nothing.
    module.getattr(class)?.setattr(name, function)
}

/// Puts a function or a constant in the module `path` names under this one,
/// which is made where it is not there yet: "epub.ocf", or "" for this one.
pub fn add(
    module: &Bound<'_, PyModule>,
    path: &str,
    name: &str,
    value: Bound<'_, PyAny>,
) -> PyResult<()> {
    let py = module.py();
    let mut at = module.clone();
    let mut full = "tinker_pdf".to_string();
    for part in path.split('.').filter(|part| !part.is_empty()) {
        full = format!("{full}.{part}");
        at = match at.getattr(part) {
            Ok(inner) => inner.cast_into::<PyModule>()?,
            Err(_) => {
                let inner = PyModule::new(py, &full)?;
                at.add(part, &inner)?;
                // So that `import tinker_pdf.epub` finds it.
                let modules = py.import("sys")?.getattr("modules")?;
                modules.set_item(&full, &inner)?;
                inner
            }
        };
    }
    at.add(name, value)
}

/// The value as text, every byte of it specified and the same in every
/// language (`docs/design/bindings-write.md`, *Parity scripts*); `letters`
/// says what it is, as that document's table does.
#[pyfunction]
fn show_value(value: &Bound<'_, PyAny>, letters: &str) -> PyResult<String> {
    if !table::read(letters).is_some_and(|(_, rest)| rest.is_empty()) {
        return Err(PyValueError::new_err(format!("{letters:?} says no kind")));
    }
    Ok(show::show(&node(value, letters, "the value")?))
}

fn wrong(mistake: &Mistake) -> PyErr {
    PyValueError::new_err(mistake.to_string())
}

/// What a host handed in as the argument `name`, which `letters` say it is.
pub fn node(value: &Bound<'_, PyAny>, letters: &str, name: &str) -> PyResult<Node> {
    nodes(value, letters).map_err(|mistake| match mistake {
        Refused::Mistake(mistake) => wrong(&mistake.inside(name)),
        Refused::Raised(error) => error,
    })
}

/// A function of the host's, held while the call it is handed to runs.
///
/// It is called under the interpreter's lock, on whatever thread the engine
/// asks from. The first it raises is kept, it is not called again, and the
/// call raises that when it is over.
pub struct Host {
    own: Py<PyAny>,
    name: &'static str,
    /// What it is called with and what it answers, in letters.
    args: &'static str,
    answer: &'static str,
    raised: Mutex<Option<PyErr>>,
}

/// The function of the argument `name`.
#[allow(dead_code)] // For the calls that take one.
pub fn host(
    own: &Bound<'_, PyAny>,
    name: &'static str,
    args: &'static str,
    answer: &'static str,
) -> PyResult<Host> {
    if !own.is_callable() {
        let found = own.get_type().name()?;
        let why = format!("{name}: a function belongs here, not a {found}");
        return Err(PyTypeError::new_err(why));
    }
    Ok(Host {
        own: own.clone().unbind(),
        name,
        args,
        answer,
        raised: Mutex::new(None),
    })
}

#[allow(dead_code)]
impl Host {
    fn raised(&self) -> std::sync::MutexGuard<'_, Option<PyErr>> {
        let raised = self.raised.lock();
        raised.unwrap_or_else(|raised| raised.into_inner())
    }

    /// What it answers when it is called with `args`, and a `T`'s default where
    /// it raises.
    pub fn ask<T>(&self, args: impl FnOnce(&Cx) -> Vec<Node>) -> T
    where
        T: Default + for<'a> Make<'a>,
    {
        if self.raised().is_some() {
            return T::default();
        }
        Python::attach(|py| {
            let own = self.own.bind(py);
            asked(own, (self.name, self.args, self.answer), args).unwrap_or_else(|error| {
                self.raised().get_or_insert(error);
                T::default()
            })
        })
    }

    /// Raises what it raised, once the call is over.
    pub fn done(self) -> PyResult<()> {
        let raised = self.raised().take();
        raised.map_or(Ok(()), Err)
    }
}

/// A function of the host's that the facade keeps, and may call from any thread
/// until it lets go of it.
///
/// Nobody is there to raise what it raises: that is shown as Python shows what
/// it cannot raise, and it has answered nothing.
pub struct Kept {
    own: Py<PyAny>,
    name: &'static str,
    args: &'static str,
    answer: &'static str,
}

/// The function of the argument `name`, which the call keeps.
#[allow(dead_code)] // For the calls that keep one.
pub fn kept(
    own: &Bound<'_, PyAny>,
    name: &'static str,
    args: &'static str,
    answer: &'static str,
) -> PyResult<Kept> {
    let Host { own, .. } = host(own, name, args, answer)?;
    Ok(Kept {
        own,
        name,
        args,
        answer,
    })
}

#[allow(dead_code)]
impl Kept {
    /// What it answers when it is called with `args`, and a `T`'s default where
    /// it raises.
    pub fn ask<T>(&self, args: impl FnOnce(&Cx) -> Vec<Node>) -> T
    where
        T: Default + for<'a> Make<'a>,
    {
        Python::attach(|py| {
            let own = self.own.bind(py);
            asked(own, (self.name, self.args, self.answer), args).unwrap_or_else(|error| {
                error.write_unraisable(py, Some(own));
                T::default()
            })
        })
    }
}

/// What the function `own` of the argument `name` answers when it is called
/// with `args`, which letters say what they are and what that is.
fn asked<T>(
    own: &Bound<'_, PyAny>,
    (name, args_are, answer_is): (&str, &str, &str),
    args: impl FnOnce(&Cx) -> Vec<Node>,
) -> PyResult<T>
where
    T: for<'a> Make<'a>,
{
    let (py, cx) = (own.py(), Cx::new());
    let args = object(py, Node::List(args(&cx)), args_are)?;
    let answer = own.call1(args.bind(py).cast::<PyTuple>()?)?;
    // What a function answers that nothing is asked of is left.
    let answer = if answer_is == "n" {
        Node::Nothing
    } else {
        node(&answer, answer_is, name)?
    };
    made(&answer, name, &cx)
}

/// The live object a class holds, for a call that reads it.
pub fn lent<'a, H: Holds>(held: &'a H, name: &str) -> PyResult<&'a H::Of> {
    held.lend(name).map_err(spent_already)
}

/// The same, for a call that changes it.
pub fn changed<'a, H: Holds>(held: &'a mut H, name: &str) -> PyResult<&'a mut H::Of> {
    held.change(name).map_err(spent_already)
}

/// The same, for the call `by`, which uses it up.
pub fn spent<H: Holds>(held: &mut H, name: &str, by: &'static str) -> PyResult<H::Of> {
    held.spend(name, by).map_err(spent_already)
}

fn spent_already(spent: Spent) -> PyErr {
    PyValueError::new_err(spent.to_string())
}

/// What a call raises where the facade answers with an error: its sentence,
/// and the error itself, which `letters` say what it is, as `error`.
pub fn refused(
    py: Python<'_>,
    error: impl Take + std::fmt::Display,
    letters: &str,
    cx: &Cx,
) -> PyErr {
    let raised = PyValueError::new_err(error.to_string());
    let own = give(py, error, letters, cx).and_then(|own| raised.value(py).setattr("error", own));
    // An error that could not be made one is raised with its sentence alone.
    let _ = own;
    raised
}

/// An object of the class `H` that holds the live object, taken out of its
/// value.
pub fn holding<H>(py: Python<'_>, object: &Object) -> PyResult<Py<PyAny>>
where
    H: Holds + PyClass + Into<PyClassInitializer<H>>,
    H::Of: Send + 'static,
{
    let own = object.take::<H::Of>().ok_or_else(no_class)?;
    Ok(Py::new(py, H::holding(own))?.into_any())
}

pub fn no_class() -> PyErr {
    PyTypeError::new_err("a live object of no class of this module")
}

fn not_of(value: &Bound<'_, PyAny>, wanted: &str) -> Refused {
    let found = match value.get_type().name() {
        Ok(name) => format!("a {name}"),
        Err(_) => "something else".to_string(),
    };
    Refused::Mistake(Mistake {
        at: String::new(),
        wanted: format!("a {wanted}").into(),
        found: found.into(),
    })
}

/// A clone of the live object `value` holds, to stand in a value as one of the
/// type `of`.
pub fn cloned<H>(value: &Bound<'_, PyAny>, of: u16, wanted: &str) -> Result<Object, Refused>
where
    H: Holds + PyClass,
    H::Of: Clone + Send + 'static,
{
    let held = value.cast::<H>().map_err(|_| not_of(value, wanted))?;
    let held = held.try_borrow().map_err(PyErr::from)?;
    Ok(Object::new(of, lent(&*held, wanted)?.clone()))
}

/// The same of one that has no clone, which the value uses up.
#[allow(dead_code)] // Where there is one.
pub fn moved<H>(value: &Bound<'_, PyAny>, of: u16, wanted: &str) -> Result<Object, Refused>
where
    H: Holds + PyClass<Frozen = pyo3::pyclass::boolean_struct::False>,
    H::Of: Send + 'static,
{
    let held = value.cast::<H>().map_err(|_| not_of(value, wanted))?;
    let mut held = held.try_borrow_mut().map_err(PyErr::from)?;
    Ok(Object::new(of, spent(&mut *held, wanted, "a value")?))
}

/// Why a host's object is not what belongs there: a mistake with its place,
/// or what Python raised while it was looked at.
pub enum Refused {
    Mistake(Mistake),
    Raised(PyErr),
}

impl From<PyErr> for Refused {
    fn from(error: PyErr) -> Refused {
        Refused::Raised(error)
    }
}

impl Refused {
    fn inside(self, place: &str) -> Refused {
        match self {
            Refused::Mistake(mistake) => Refused::Mistake(mistake.inside(place)),
            raised => raised,
        }
    }
}

fn nodes(value: &Bound<'_, PyAny>, letters: &str) -> Result<Node, Refused> {
    let mistake = |wanted: &str| {
        let found = match value.get_type().name() {
            Ok(name) => format!("a {name}"),
            Err(_) => "something else".to_string(),
        };
        Refused::Mistake(Mistake {
            at: String::new(),
            wanted: wanted.to_string().into(),
            found: found.into(),
        })
    };
    let Some((is, _)) = table::read(letters) else {
        return Err(mistake("nothing this build knows"));
    };
    // Every part of a list or a tuple, but of no text and no bytes, which
    // Python reads as lists too.
    let parts = || -> Result<Vec<Bound<'_, PyAny>>, Refused> {
        if value.is_instance_of::<PyString>() || value.is_instance_of::<PyBytes>() {
            return Err(mistake("a list"));
        }
        let all = value.try_iter().map_err(|_| mistake("a list"))?;
        Ok(all.collect::<PyResult<_>>()?)
    };
    let each = |all: Vec<Bound<'_, PyAny>>, letters: &mut dyn FnMut(usize) -> String| {
        let all = all.iter().enumerate().map(|(at, one)| {
            nodes(one, &letters(at)).map_err(|refused| refused.inside(&format!("[{at}]")))
        });
        all.collect::<Result<Vec<Node>, Refused>>()
    };
    Ok(match is {
        Is::Option(_) if value.is_none() => Node::Nothing,
        Is::Option(of) => nodes(value, of)?,
        Is::Nothing if value.is_none() => Node::Nothing,
        Is::Nothing => return Err(mistake("None")),
        Is::Bool => Node::Bool(value.extract().map_err(|_: PyErr| mistake("a bool"))?),
        Is::Int(_) | Is::Uint(_) | Is::Size => match value.extract::<i64>() {
            Ok(one) if one < 0 => Node::Int(one),
            Ok(one) => Node::Uint(one.unsigned_abs()),
            Err(_) => match value.extract::<u64>() {
                Ok(one) => Node::Uint(one),
                Err(_) => return Err(mistake("an int of 64 bits")),
            },
        },
        Is::Real => Node::Real(value.extract().map_err(|_: PyErr| mistake("a float"))?),
        Is::Char => {
            let one = value
                .extract::<char>()
                .map_err(|_: PyErr| mistake("a str of one character"));
            Node::Uint(u64::from(u32::from(one?)))
        }
        Is::Text => Node::Text(value.extract().map_err(|_: PyErr| mistake("a str"))?),
        Is::Bytes => {
            if let Ok(bytes) = value.cast::<PyBytes>() {
                Node::Bytes(bytes.as_bytes().to_vec())
            } else if let Ok(bytes) = value.cast::<PyByteArray>() {
                Node::Bytes(bytes.to_vec())
            } else {
                return Err(mistake("bytes"));
            }
        }
        Is::List(of) => Node::List(each(parts()?, &mut |_| of.to_string())?),
        Is::Tuple(own) => {
            let all = parts()?;
            if all.len() != own.len() {
                return Err(mistake(&format!("{} parts", own.len())));
            }
            let mut letters = |at: usize| own.get(at).map_or("", |own| own).to_string();
            Node::List(each(all, &mut letters)?)
        }
        Is::Result(right, wrong) => {
            let Ok(either) = value.cast::<Either>() else {
                return Err(mistake("a Result"));
            };
            let either = either.get();
            let none = value.py().None();
            let (arm, letters, one) = match &either.error {
                Some(error) => (1, wrong, error),
                None => (0, right, either.ok.as_ref().unwrap_or(&none)),
            };
            Node::Record {
                of: RESULT,
                arm,
                fields: vec![nodes(one.bind(value.py()), letters)?],
            }
        }
        Is::Type(number) => {
            let Some(ty) = Type::of(number) else {
                return Err(mistake("a type this build does not know"));
            };
            if let Shape::Plain(_) = ty.shape {
                let name = value
                    .extract::<String>()
                    .map_err(|_: PyErr| mistake("a str"))?;
                let Some(arm) = ty.arm(&name) else {
                    let mut names = ty.arms().map(|arm| snake(arm.name));
                    let first = names.next().unwrap_or_default();
                    return Err(Refused::Mistake(Mistake {
                        at: String::new(),
                        wanted: format!("a {}, {first:?} for one,", ty.name).into(),
                        found: format!("{name:?}").into(),
                    }));
                };
                return Ok(Node::Arm { of: number, arm });
            }
            if let Shape::Object = ty.shape {
                return objects::lent(value, number).map(Node::Object);
            }
            let own = value
                .cast::<Value>()
                .ok()
                .filter(|own| own.get().ty.number == number);
            let Some(own) = own else {
                return Err(mistake(&format!("a {}", ty.name)));
            };
            let own = own.get();
            let mut fields = Vec::with_capacity(own.fields.len());
            for (field, one) in own.known().iter().zip(&own.fields) {
                let one = nodes(one.bind(value.py()), field.is);
                fields.push(one.map_err(|refused| refused.inside(field.name))?);
            }
            Node::Record {
                of: number,
                arm: own.arm,
                fields,
            }
        }
    })
}

/// The nodes of the argument `name` as the type the facade takes.
pub fn made<'a, T: Make<'a>>(node: &'a Node, name: &str, cx: &'a Cx) -> PyResult<T> {
    T::make(node, cx).map_err(|mistake| wrong(&mistake.inside(name)))
}

/// `value`, which `letters` say what it is, as Python's own.
pub fn give(py: Python<'_>, value: impl Take, letters: &str, cx: &Cx) -> PyResult<Py<PyAny>> {
    object(py, value.take(cx), letters)
}

fn object(py: Python<'_>, node: Node, letters: &str) -> PyResult<Py<PyAny>> {
    let is = table::read(letters).map(|(is, _)| is);
    let whole = |object: Bound<'_, PyAny>| Ok(object.unbind());
    match (is, node) {
        (Some(Is::Option(of)), node) if !matches!(node, Node::Nothing) => object(py, node, of),
        (_, Node::Nothing) => Ok(py.None()),
        (_, Node::Bool(one)) => whole(one.into_pyobject(py)?.to_owned().into_any()),
        (_, Node::Int(one)) => whole(one.into_pyobject(py)?.into_any()),
        (Some(Is::Char), Node::Uint(one)) => {
            let one = u32::try_from(one).ok().and_then(char::from_u32);
            whole(
                one.unwrap_or(char::REPLACEMENT_CHARACTER)
                    .into_pyobject(py)?
                    .into_any(),
            )
        }
        (_, Node::Uint(one)) => whole(one.into_pyobject(py)?.into_any()),
        (_, Node::Real(one)) => whole(one.into_pyobject(py)?.into_any()),
        (_, Node::Text(one)) => whole(PyString::new(py, &one).into_any()),
        (_, Node::Bytes(one)) => whole(PyBytes::new(py, &one).into_any()),
        (Some(Is::Tuple(parts)), Node::List(all)) => {
            let each = all.into_iter().zip(parts);
            let all: PyResult<Vec<_>> = each
                .map(|(one, letters)| object(py, one, letters))
                .collect();
            whole(PyTuple::new(py, all?)?.into_any())
        }
        (is, Node::List(all)) => {
            let of = match is {
                Some(Is::List(of)) => of,
                _ => "",
            };
            let all: PyResult<Vec<_>> = all.into_iter().map(|one| object(py, one, of)).collect();
            whole(PyList::new(py, all?)?.into_any())
        }
        (_, Node::Arm { of, arm }) => {
            let ty = Type::of(of);
            let found = ty.and_then(|ty| ty.arms().find(|own| own.number == arm));
            let name = found.map(|arm| snake(arm.name)).unwrap_or_default();
            whole(PyString::new(py, &name).into_any())
        }
        (Some(Is::Result(right, wrong)), Node::Record { arm, fields, .. }) => {
            let one = fields.into_iter().next().unwrap_or(Node::Nothing);
            let own = if arm == 0 {
                let ok = Some(object(py, one, right)?);
                Either { ok, error: None }
            } else {
                let error = Some(object(py, one, wrong)?);
                Either { ok: None, error }
            };
            whole(Bound::new(py, own)?.into_any())
        }
        (_, Node::Record { of, arm, fields }) => {
            let known = Type::of(of)
                .and_then(|ty| ty.fields(arm))
                .unwrap_or_default();
            let each = fields.into_iter().zip(known);
            let fields: PyResult<Vec<_>> =
                each.map(|(one, field)| object(py, one, field.is)).collect();
            let parts = Bound::new(py, Parts(Mutex::new(Some((arm, fields?)))))?;
            let class = CLASSES.get(py).and_then(|classes| classes.get(&of));
            let class = class.ok_or_else(|| PyTypeError::new_err("no class of the module"))?;
            whole(class.bind(py).call1((parts,))?)
        }
        (_, Node::Object(own)) => objects::holding(py, &own),
    }
}
