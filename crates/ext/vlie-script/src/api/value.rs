// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `api` function, and the declared type of a value it is given.

use starlark::environment::GlobalsBuilder;
use starlark::eval::Evaluator;
use starlark::starlark_module;
use starlark::values::dict::AllocDict;
use starlark::values::list::{AllocList, ListRef};
use starlark::values::structs::StructRef;
use starlark::values::{Heap, Value, ValueLike};

use super::describe::{self, Doc};
use super::{TYPES, Type};
use crate::declaration::DeclarationValue;
use crate::diagnostic::DiagnosticValue;
use crate::file::FileValue;
use crate::syntax::NodeValue;
use crate::workspace::WorkspaceValue;
use vlie_script_execution::run::{Run, refuse};

fn alloc<'v>(heap: Heap<'v>, doc: &Doc) -> Value<'v> {
    match doc {
        Doc::None => Value::new_none(),
        Doc::Bool(flag) => Value::new_bool(*flag),
        Doc::Float(number) => heap.alloc(*number),
        Doc::Text(text) => heap.alloc(text.as_str()),
        Doc::List(items) => {
            let items: Vec<Value<'v>> = items.iter().map(|item| alloc(heap, item)).collect();
            heap.alloc(AllocList(items))
        }
        Doc::Map(entries) => {
            let entries: Vec<(&str, Value<'v>)> = entries
                .iter()
                .map(|(key, value)| (key.as_str(), alloc(heap, value)))
                .collect();
            heap.alloc(AllocDict(entries))
        }
    }
}

/// The declared struct `fields` are those of: every field declared, every
/// field it always has given, and among several the narrowest.
fn struct_type(fields: &[(&str, Value<'_>)]) -> Option<&'static Type> {
    let fits = |ty: &&&Type| {
        // An object has calls, a base class, or a custom Starlark type, and is no struct.
        let is_record = ty.methods.is_empty()
            && ty.base.is_none()
            && ty.name != vlie_script_api::descriptors::syntax::NODE.name
            && ty.name != vlie_script_api::descriptors::diagnostic::DIAGNOSTIC.name;
        let declared = fields
            .iter()
            .all(|(name, _)| ty.fields.iter().any(|field| field.name == *name));
        let complete = ty
            .fields
            .iter()
            .filter(|field| !field.optional)
            .all(|field| fields.iter().any(|(name, _)| *name == field.name));
        is_record && !ty.fields.is_empty() && declared && complete
    };
    // A text range and a range of positions have the same names.
    let is_offsets = fields
        .iter()
        .any(|(name, value)| *name == "start" && value.unpack_i32().is_some());
    TYPES
        .iter()
        .filter(fits)
        .filter(|ty| {
            !(is_offsets && ty.name == vlie_script_api::descriptors::place::RANGE.name
                || !is_offsets && ty.name == vlie_script_api::descriptors::syntax::TEXT_RANGE.name)
        })
        .min_by_key(|ty| ty.fields.len())
        .copied()
}

/// The type expression of `value`: the name of its declared or built-in type,
/// with what a list or a page holds.
fn type_of(value: Value<'_>) -> starlark::Result<String> {
    if let Some(list) = ListRef::from_value(value) {
        let items = item_types(list)?;
        return Ok(if items.is_empty() {
            "list".to_owned()
        } else {
            format!("list[{items}]")
        });
    }
    let name = plain_type_of(value)?;
    if name == vlie_script_api::descriptors::paged::PAGE.name
        && let Some(page) = StructRef::from_value(value)
    {
        let mut fields = page.iter();
        let items = fields.find(|(field, _)| field.as_str() == "items");
        if let Some(list) = items.and_then(|(_, items)| ListRef::from_value(items)) {
            let items = item_types(list)?;
            if !items.is_empty() {
                return Ok(format!("{name}[{items}]"));
            }
        }
    }
    Ok(name)
}

/// The types of the items of `list`, each once, as a union.
fn item_types(list: &ListRef<'_>) -> starlark::Result<String> {
    let mut found: Vec<String> = Vec::new();
    for item in list.iter() {
        // A list in a list may hold itself, so it is not looked into.
        let name = match ListRef::from_value(item) {
            Some(_) => "list".to_owned(),
            None => plain_type_of(item)?,
        };
        if !found.contains(&name) {
            found.push(name);
        }
    }
    Ok(found.join(" | "))
}

fn plain_type_of(value: Value<'_>) -> starlark::Result<String> {
    if let Some(declaration) = value.downcast_ref::<DeclarationValue>() {
        return Ok(declaration.schema()?.name.to_owned());
    }
    let object = if value.downcast_ref::<WorkspaceValue>().is_some() {
        Some(&vlie_script_api::descriptors::workspace::WORKSPACE)
    } else if value.downcast_ref::<FileValue>().is_some() {
        Some(&vlie_script_api::descriptors::file::FILE)
    } else if value.downcast_ref::<NodeValue>().is_some() {
        Some(&vlie_script_api::descriptors::syntax::NODE)
    } else if value.downcast_ref::<DiagnosticValue>().is_some() {
        Some(&vlie_script_api::descriptors::diagnostic::DIAGNOSTIC)
    } else {
        StructRef::from_value(value).and_then(|fields| {
            let fields: Vec<(&str, Value<'_>)> = fields
                .iter()
                .map(|(name, value)| (name.as_str(), value))
                .collect();
            struct_type(&fields)
        })
    };
    if let Some(ty) = object {
        return Ok(ty.name.to_owned());
    }
    Ok(match value.get_type() {
        "string" => "str".to_owned(),
        "NoneType" => "None".to_owned(),
        "namespace" => vlie_script_api::descriptors::arguments::ARG.name.to_owned(),
        "arg" => vlie_script_api::descriptors::arguments::ARG_SPEC
            .name
            .to_owned(),
        // A function says its name.
        "function" => value.to_str(),
        other => other.to_owned(),
    })
}

/// The global function `api`.
#[starlark_module]
pub fn globals(builder: &mut GlobalsBuilder) {
    /// Lists, reads or searches the embedded Agent Skills. Search in English.
    fn skills<'v>(
        #[starlark(require = pos)] name: Option<&str>,
        #[starlark(require = named)] search: Option<&str>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        run_of(eval, "skills")?.enter("skills", eval)?;
        if name.is_some() && search.is_some() {
            return Err(refuse("give `skills` a name or `search`, not both"));
        }
        let result = vlie_script_api::skills::read(name, search)
            .ok_or_else(|| refuse("unknown skill or section; see skills() for available names"))?;
        Ok(alloc(eval.heap(), &skill_doc(result)))
    }

    /// Describes the script API, one level at a time.
    fn api<'v>(
        #[starlark(require = pos)] name: Option<Value<'v>>,
        #[starlark(require = named)] search: Option<&str>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        let run = run_of(eval, "api")?;
        run.enter("api", eval)?;
        let scripts = run.scripts();
        let doc = match (name, search) {
            (Some(_), Some(_)) => {
                return Err(refuse("give `api` a name or `search`, not both"));
            }
            (None, Some(word)) => describe::search(word, scripts),
            (None, None) => describe::overview(),
            // A string is a name; any other value, `None` included, is
            // described by its type.
            (Some(name), None) => match name.unpack_str() {
                Some(name) => describe::named(name, scripts),
                None => describe::of_value(&type_of(name)?, scripts),
            }
            .map_err(refuse)?,
        };
        Ok(alloc(eval.heap(), &doc))
    }
}

fn run_of<'a>(eval: &Evaluator<'a, '_, '_>, call: &str) -> starlark::Result<std::sync::Arc<Run>> {
    eval.extra
        .and_then(|extra| extra.downcast_ref::<crate::script::Host>())
        .map(|host| std::sync::Arc::clone(&host.0))
        .ok_or_else(|| refuse(format!("`{call}` isn't available here")))
}

fn skill_doc(json: serde_json::Value) -> Doc {
    use serde_json::Value as Json;
    match json {
        Json::Null => Doc::None,
        Json::Bool(flag) => Doc::Bool(flag),
        Json::Number(number) => Doc::Float(number.as_f64().unwrap_or_default()),
        Json::String(text) => Doc::Text(text),
        Json::Array(items) => Doc::List(items.into_iter().map(skill_doc).collect()),
        Json::Object(fields) => Doc::Map(
            fields
                .into_iter()
                .map(|(key, value)| (key, skill_doc(value)))
                .collect(),
        ),
    }
}
