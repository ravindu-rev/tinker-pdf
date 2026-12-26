//! Generic types and calls of the facade with types in place of their
//! parameters. A surface has no generics to say one with, so the spec says
//! which there are (`generic LayerEntry L=LayerId`), and from here on each is
//! a type or a call as any other.

use std::collections::BTreeMap;

use super::read::{Call, Kind, Surface, Type};
use super::spec::{Generic, Spec};
use super::types::{Name, Reader, Ty};
use crate::coverage::Source;

/// What stands for each parameter.
type Args = BTreeMap<String, Ty>;

/// `surface` with every item `spec` calls generic replaced by what it is of
/// the types said, and every other trait's name by what holds an object of it.
///
/// The second part is each line of the spec that names nothing.
pub fn instantiated(surface: &Surface, spec: &Spec) -> (Surface, Vec<String>) {
    let mut out = surface.clone();
    let mut problems = Vec::new();
    // Each instance of a generic type, by the type and what it is of.
    let mut known: Vec<(String, Vec<Ty>, String)> = Vec::new();
    for generic in &spec.generics {
        let args = match args(generic, surface, spec) {
            Ok(args) => args,
            Err(why) => {
                problems.push(format!("`generic {}`: {why}", generic.item));
                continue;
            }
        };
        if let Some(ty) = surface.types.get(&generic.item) {
            let path = generic.name.clone().unwrap_or_else(|| ty.path.clone());
            let own: Option<Vec<Ty>> = ty
                .parameters
                .iter()
                .map(|one| args.get(one).cloned())
                .collect();
            let Some(own) = own else {
                let all = ty.parameters.join(", ");
                problems.push(format!(
                    "`generic {}`: it is generic over {all}",
                    generic.item
                ));
                continue;
            };
            // The first there is stands where the generic one did.
            let is_first = !known.iter().any(|(of, ..)| *of == ty.path);
            if is_first {
                out.types.remove(&ty.path);
            }
            out.types
                .insert(path.clone(), of_type(ty, &path, own.clone(), &args));
            let calls = surface.calls.values();
            for call in calls.filter(|call| call.owner.as_ref() == Some(&ty.path)) {
                if is_first {
                    out.calls.remove(&call.path);
                }
                let call = of_call(call, Some((ty, &path)), &args);
                out.calls.insert(call.path.clone(), call);
            }
            known.push((ty.path.clone(), own, path));
        } else if let Some(call) = surface.calls.get(&generic.item) {
            let mut call = of_call(call, None, &args);
            // One that is not the first has a name of its own.
            if let Some(name) = &generic.name {
                let (before, _) = call.path.rsplit_once("::").unwrap_or_default();
                call.path = match before {
                    "" => name.clone(),
                    before => format!("{before}::{name}"),
                };
                call.name.clone_from(name);
            }
            out.calls.insert(call.path.clone(), call);
        } else {
            problems.push(format!(
                "the facade has no `{}` to be generic",
                generic.item
            ));
        }
    }
    // One generic type may stand in another, in either's order.
    let named = |ty: &Ty| -> Option<Ty> {
        let Ty::Path {
            name: Name::Facade(path),
            args,
        } = ty
        else {
            return None;
        };
        let own = known.iter().find(|(of, own, _)| of == path && own == args);
        own.map(|(_, _, path)| Ty::Path {
            name: Name::Facade(path.clone()),
            args: Vec::new(),
        })
    };
    for ty in out.types.values_mut() {
        match &mut ty.kind {
            Kind::Struct { fields, .. } => {
                fields
                    .iter_mut()
                    .for_each(|field| field.ty = field.ty.with(&named));
            }
            Kind::Enum(arms) => {
                let fields = arms.iter_mut().flat_map(|arm| &mut arm.fields);
                fields.for_each(|field| field.ty = field.ty.with(&named));
            }
            Kind::Alias(_) | Kind::Trait => {}
        }
    }
    for call in out.calls.values_mut() {
        call.args
            .iter_mut()
            .for_each(|(_, ty)| *ty = ty.with(&named));
        call.answer = call.answer.with(&named);
    }
    (out, problems)
}

/// What the spec has stand for each parameter, read as the facade's sources
/// are.
fn args(generic: &Generic, surface: &Surface, spec: &Spec) -> Result<Args, String> {
    let mut out = Args::new();
    for (parameter, text) in &generic.args {
        let src = Source::new(text);
        let read = Reader::new(&src, 0, src.toks.len()).ty();
        let ty = read.ok_or_else(|| format!("`{text}` is no type"))?;
        let own = |ty: &Ty| -> Option<Ty> {
            let Ty::Path {
                name: Name::Written(segments),
                args,
            } = ty
            else {
                return None;
            };
            let path = segments.join("::");
            let name = if surface.types.contains_key(&path) {
                Name::Facade(path.clone())
            } else {
                Name::Std(path.clone())
            };
            let ty = Ty::Path {
                name,
                args: args.clone(),
            };
            Some(match spec.traits.contains_key(&path) {
                true => shared(ty),
                false => ty,
            })
        };
        out.insert(parameter.clone(), ty.with(&own));
    }
    Ok(out)
}

/// `Arc<dyn T>` of the trait `ty`.
fn shared(ty: Ty) -> Ty {
    let all = vec![ty];
    Ty::Path {
        name: Name::Std("Arc".to_string()),
        args: vec![Ty::Bounds { dynamic: true, all }],
    }
}

/// `ty` with `args` in place of its parameters.
fn filled(ty: &Ty, args: &Args) -> Ty {
    ty.with(&|one| match one {
        Ty::Path {
            name: Name::Parameter(name),
            ..
        } => args.get(name).cloned(),
        _ => None,
    })
}

fn of_type(ty: &Type, path: &str, own: Vec<Ty>, args: &Args) -> Type {
    let mut out = ty.clone();
    out.path = path.to_string();
    out.parameters = Vec::new();
    out.args = own;
    match &mut out.kind {
        Kind::Struct { fields, .. } => {
            fields
                .iter_mut()
                .for_each(|field| field.ty = filled(&field.ty, args));
        }
        Kind::Enum(arms) => {
            let fields = arms.iter_mut().flat_map(|arm| &mut arm.fields);
            fields.for_each(|field| field.ty = filled(&field.ty, args));
        }
        Kind::Alias(_) | Kind::Trait => {}
    }
    out
}

/// A call with `args` in place of its parameters, on the instance `path` of
/// its owner where that is generic.
fn of_call(call: &Call, owner: Option<(&Type, &str)>, args: &Args) -> Call {
    let mut out = call.clone();
    if let Some((_, path)) = owner {
        out.path = format!("{path}::{}", call.name);
        out.owner = Some(path.to_string());
    }
    // What its owner is generic over is said there, and what is left is for
    // the planner to refuse.
    let of_owner = owner.map_or(&[][..], |(ty, _)| &ty.parameters);
    let own = call
        .parameters
        .iter()
        .filter(|(name, _)| !of_owner.contains(name));
    let (said, left): (Vec<_>, Vec<_>) = own.partition(|(name, _)| args.contains_key(name));
    out.generics = said
        .iter()
        .filter_map(|(name, _)| args.get(name).cloned())
        .collect();
    out.parameters = left.into_iter().cloned().collect();
    out.args = call
        .args
        .iter()
        .map(|(name, ty)| (name.clone(), filled(ty, args)))
        .collect();
    out.answer = filled(&call.answer, args);
    out
}
