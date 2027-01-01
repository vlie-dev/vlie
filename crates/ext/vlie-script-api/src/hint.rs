// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `api(...)` call that explains an error of a script.
//!
//! The evaluator names the attribute or the parameter it refused but not the
//! type that declares it. A method records its object's type as it unpacks
//! it, and the error's last frame names the call.

use vlie_core::closest_name;

use super::{GLOBAL_AREA, TYPES, Type, type_named};

/// The most types an error about an unknown attribute names.
const NAMED_OWNERS: usize = 4;

/// What starts the message of an argument a call refused.
const ARGUMENT_ERRORS: &[&str] = &[
    "Type of parameter",
    "Missing ",
    "Found ",
    "Argument ",
    "Wrong number of",
    "expected ",
    "`limit` must be",
];

/// The line to add to `error`, or `None` when it is no misuse of the API.
pub fn hint(error: &starlark::Error, owner: Option<&str>) -> Option<String> {
    let message = error.without_diagnostic().to_string();
    if let Some(rest) = message.strip_prefix("Object of type `") {
        let (owner, rest) = rest.split_once('`')?;
        let (_, rest) = rest.split_once("has no attribute `")?;
        let (attribute, _) = rest.split_once('`')?;
        return no_attribute(owner, attribute);
    }
    if !ARGUMENT_ERRORS
        .iter()
        .any(|start| message.starts_with(start))
    {
        return None;
    }
    let name = error.call_stack().frames.last()?.name.as_str();
    if let Some(owner) = owner {
        let ty = type_named(owner)?;
        ty.method(name)?;
        return Some(format!("see api(\"{}\")", qualified(ty, name)));
    }
    // A function with no object. A type of `arg` shares its name with a
    // builtin, so the source must say which was called.
    let is_arg = error
        .span()
        .is_some_and(|span| span.source_span().starts_with("arg."));
    let area = if is_arg {
        &crate::descriptors::arguments::ARG
    } else {
        type_named(GLOBAL_AREA)?
    };
    area.method(name)?;
    Some(format!("see api(\"{}\")", qualified(area, name)))
}

fn qualified(ty: &Type, member: &str) -> String {
    if ty.name == GLOBAL_AREA {
        member.to_owned()
    } else {
        format!("{}.{member}", ty.name)
    }
}

/// The closest member of the type a script reads as `owner`, or of any type
/// it could be.
fn no_attribute(owner: &str, attribute: &str) -> Option<String> {
    let candidates: Vec<&'static Type> = match owner {
        "declaration" => TYPES
            .iter()
            .filter(|ty| ty.name == "Declaration" || ty.base.is_some())
            .copied()
            .collect(),
        "struct" => TYPES
            .iter()
            .filter(|ty| {
                ty.methods.is_empty()
                    && ty.base.is_none()
                    && ty.name != crate::descriptors::syntax::NODE.name
                    && ty.name != crate::descriptors::diagnostic::DIAGNOSTIC.name
            })
            .copied()
            .collect(),
        "namespace" => vec![&crate::descriptors::arguments::ARG],
        other => vec![type_named(other)?],
    };
    let members: Vec<(&Type, &str)> = candidates
        .iter()
        .flat_map(|&ty| {
            let fields = ty.fields.iter().map(|field| field.name);
            let methods = ty.methods.iter().map(|method| method.name);
            fields.chain(methods).map(move |member| (ty, member))
        })
        .collect();
    let member = closest_name(attribute, members.iter().map(|(_, member)| *member))?;
    // Values of several types read as one here, so each that has it is named.
    let calls: Vec<String> = members
        .iter()
        .filter(|(_, known)| *known == member)
        .take(NAMED_OWNERS)
        .map(|(ty, _)| format!("api(\"{}\")", qualified(ty, member)))
        .collect();
    Some(format!(
        "the closest member is `{member}`, see {}",
        calls.join(" or ")
    ))
}
