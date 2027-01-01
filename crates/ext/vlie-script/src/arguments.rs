// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A script's own `ARGS` declaration, and an invocation's values as the
//! `args` its `main` receives.

use crate::api::{Method, Param, Pass, Type, record};
use std::sync::Arc;
use vlie_extension_starlark::Stability;

use allocative::Allocative;
use starlark::any::ProvidesStaticType;
use starlark::environment::GlobalsBuilder;
use starlark::values::dict::DictRef;
use starlark::values::list::AllocList;
use starlark::values::list_or_tuple::UnpackListOrTuple;
use starlark::values::structs::AllocStruct;
use starlark::values::{Heap, NoSerialize, StarlarkValue, Value, ValueLike, starlark_value};
use starlark::{starlark_module, starlark_simple_value};
use vlie_extension_starlark::args::{ArgDecl, ArgSchema, ArgType, ArgValue, ArgValues};

use crate::declaration::DeclarationValue;
use crate::error::ScriptError;
use crate::key;
use crate::run::{Run, refuse};

/// The candidates an error about an ambiguous target names.
const NAMED_CANDIDATES: usize = 5;

/// What an invocation gives for the arguments, before they are checked.
#[derive(Copy, Clone, Debug)]
pub enum Arguments<'a> {
    /// `name=value` pairs of a command line.
    Text(&'a [(String, String)]),
    /// A JSON object.
    Json(&'a serde_json::Map<String, serde_json::Value>),
}

impl Arguments<'_> {
    pub(crate) fn check(self, schema: &ArgSchema, run: &Run) -> Result<ArgValues, ScriptError> {
        let has_paths = schema.args().iter().any(|decl| *decl.ty() == ArgType::Path);
        Ok(match self {
            Arguments::Text(given) => {
                if !has_paths {
                    schema.from_text(given)?
                } else {
                    let translated: Vec<(String, String)> = given
                        .iter()
                        .map(|(name, value)| {
                            let is_path = schema
                                .args()
                                .iter()
                                .any(|decl| decl.name() == name && *decl.ty() == ArgType::Path);
                            let value = if is_path {
                                run.analysis()
                                    .argument_path(value)
                                    .map_err(|error| ScriptError::Raised(error.to_string()))?
                            } else {
                                value.clone()
                            };
                            Ok((name.clone(), value))
                        })
                        .collect::<Result<_, ScriptError>>()?;
                    schema.from_text(&translated)?
                }
            }
            Arguments::Json(given) => {
                if !has_paths {
                    schema.from_json(given)?
                } else {
                    let mut given = given.clone();
                    for decl in schema
                        .args()
                        .iter()
                        .filter(|decl| *decl.ty() == ArgType::Path)
                    {
                        if let Some(value) = given.get_mut(decl.name())
                            && let Some(path) = value.as_str()
                        {
                            *value = serde_json::Value::String(
                                run.analysis()
                                    .argument_path(path)
                                    .map_err(|error| ScriptError::Raised(error.to_string()))?,
                            );
                        }
                    }
                    schema.from_json(&given)?
                }
            }
        })
    }
}

/// One `arg.<type>(...)` of an `ARGS` declaration.
#[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
struct ArgSpec {
    #[allocative(skip)]
    ty: ArgType,
    #[allocative(skip)]
    default: Option<serde_json::Value>,
    doc: String,
}
starlark_simple_value!(ArgSpec);

impl std::fmt::Display for ArgSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "arg.{}(...)", self.ty.as_str())
    }
}

#[starlark_value(type = "arg")]
impl<'v> StarlarkValue<'v> for ArgSpec {}

fn spec(
    name: &str,
    values: Option<Vec<String>>,
    doc: &str,
    default: Option<Value<'_>>,
) -> starlark::Result<ArgSpec> {
    let default = match default.filter(|value| !value.is_none()) {
        Some(value) => Some(
            value
                .to_json_value()
                .map_err(|e| refuse(format!("`default`: {e}")))?,
        ),
        None => None,
    };
    Ok(ArgSpec {
        ty: ArgType::parse(name, values).map_err(|e| refuse(e.to_string()))?,
        default,
        doc: doc.to_owned(),
    })
}

/// The `arg` namespace.
#[starlark_module]
pub(crate) fn arg_types(builder: &mut GlobalsBuilder) {
    fn string<'v>(
        #[starlark(require = named)] doc: &str,
        #[starlark(require = named)] default: Option<Value<'v>>,
    ) -> starlark::Result<ArgSpec> {
        spec("string", None, doc, default)
    }

    fn int<'v>(
        #[starlark(require = named)] doc: &str,
        #[starlark(require = named)] default: Option<Value<'v>>,
    ) -> starlark::Result<ArgSpec> {
        spec("int", None, doc, default)
    }

    fn bool<'v>(
        #[starlark(require = named)] doc: &str,
        #[starlark(require = named)] default: Option<Value<'v>>,
    ) -> starlark::Result<ArgSpec> {
        spec("bool", None, doc, default)
    }

    fn list<'v>(
        #[starlark(require = named)] doc: &str,
        #[starlark(require = named)] default: Option<Value<'v>>,
    ) -> starlark::Result<ArgSpec> {
        spec("list", None, doc, default)
    }

    fn path<'v>(
        #[starlark(require = named)] doc: &str,
        #[starlark(require = named)] default: Option<Value<'v>>,
    ) -> starlark::Result<ArgSpec> {
        spec("path", None, doc, default)
    }

    fn target<'v>(
        #[starlark(require = named)] doc: &str,
        #[starlark(require = named)] default: Option<Value<'v>>,
    ) -> starlark::Result<ArgSpec> {
        spec("target", None, doc, default)
    }

    fn r#enum<'v>(
        #[starlark(require = pos)] values: UnpackListOrTuple<String>,
        #[starlark(require = named)] doc: &str,
        #[starlark(require = named)] default: Option<Value<'v>>,
    ) -> starlark::Result<ArgSpec> {
        spec("enum", Some(values.items), doc, default)
    }
}

/// The schema the value of `ARGS` declares.
pub(crate) fn declared(value: Value<'_>) -> Result<ArgSchema, ScriptError> {
    let invalid = |reason: String| ScriptError::Declaration(reason);
    let Some(entries) = DictRef::from_value(value) else {
        return Err(invalid(format!(
            "it must be a dict of `arg` values, not `{}`",
            value.get_type()
        )));
    };
    let mut args = Vec::with_capacity(entries.len());
    for (name, value) in entries.iter() {
        let (Some(name), Some(spec)) = (name.unpack_str(), value.downcast_ref::<ArgSpec>()) else {
            return Err(invalid(format!(
                "`{}: {}` isn't a name and an `arg` value",
                name.to_repr(),
                value.to_repr()
            )));
        };
        args.push(ArgDecl::new(
            name,
            spec.ty.clone(),
            spec.default.as_ref(),
            &spec.doc,
        )?);
    }
    Ok(ArgSchema::new(args))
}

/// The struct `main` receives. A `target` argument becomes the one
/// declaration it selects.
pub(crate) fn alloc<'v>(
    run: &Arc<Run>,
    heap: Heap<'v>,
    schema: &ArgSchema,
    values: &ArgValues,
) -> Result<Value<'v>, ScriptError> {
    let mut fields = Vec::with_capacity(values.len());
    for (decl, (name, value)) in schema.args().iter().zip(values) {
        let value = match value {
            ArgValue::Str(target) if *decl.ty() == ArgType::Target => {
                let target = run
                    .input_target(target)
                    .map_err(|error| ScriptError::Raised(error.to_string()))?;
                heap.alloc(select(run, name, &target)?)
            }
            ArgValue::Str(text) => heap.alloc(text.as_str()),
            ArgValue::Int(number) => heap.alloc(*number),
            ArgValue::Bool(flag) => Value::new_bool(*flag),
            ArgValue::List(items) => {
                let items: Vec<Value<'v>> =
                    items.iter().map(|item| heap.alloc(item.as_str())).collect();
                heap.alloc(AllocList(items))
            }
        };
        fields.push((name.as_str(), value));
    }
    Ok(heap.alloc(AllocStruct(fields)))
}

fn select(run: &Arc<Run>, name: &str, target: &str) -> Result<DeclarationValue, ScriptError> {
    let refused = |reason: String| ScriptError::Target {
        name: name.to_owned(),
        reason,
    };
    let found = run
        .read(|db| {
            key::find(run, db, target).map(|keys| {
                let mut named: Vec<_> = keys
                    .into_iter()
                    .map(|key| (key.order(run, db), key))
                    .collect();
                named.sort_by(|a, b| a.0.cmp(&b.0));
                let targets: Vec<String> = named
                    .iter()
                    .take(NAMED_CANDIDATES)
                    .filter_map(|(_, key)| key.target(run, db))
                    .map(|target| format!("`{target}`"))
                    .collect();
                (named, targets)
            })
        })
        // The run's own reason for stopping replaces this one.
        .map_err(|_| ScriptError::Cancelled)?;
    let (mut keys, targets) = found.map_err(|reason| refused(format!("`{target}` {reason}")))?;
    match (keys.pop(), keys.len()) {
        (Some((_, key)), 0) => Ok(DeclarationValue::new(run, key)),
        (None, _) => Err(refused(format!("`{target}` selects no declaration"))),
        (Some(_), others) => {
            let count = others + 1;
            Err(refused(ambiguous_target_message(target, count, &targets)))
        }
    }
}

fn ambiguous_target_message(target: &str, count: usize, targets: &[String]) -> String {
    if targets.is_empty() {
        format!("`{target}` selects {count} declarations")
    } else {
        format!(
            "`{target}` selects {count} declarations, such as {}",
            targets.join(", ")
        )
    }
}

/// The declaration of `arg`.
pub(crate) const ARG: Type = Type {
    name: "arg",
    doc: "The argument types a script declares in `ARGS`.",
    example: "",
    base: None,
    fields: &[],
    methods: &[
        Method {
            name: "string",
            params: &[
                Param {
                    name: "doc",
                    ty: "str",
                    default: None,
                    passed: Pass::Named,
                    doc: "What the argument is, in one line.",
                },
                Param {
                    name: "default",
                    ty: "any",
                    default: Some("..."),
                    passed: Pass::Named,
                    doc: "Its value when none is given; without one the argument is required.",
                },
            ],
            returns: "ArgSpec",
            doc: "A string argument.",
            errors: &["the default isn't a JSON value"],
            limits: "None.",
            stability: Stability::Stable,
            example: "arg.string(doc = \"What it is.\")",
        },
        Method {
            name: "int",
            params: &[
                Param {
                    name: "doc",
                    ty: "str",
                    default: None,
                    passed: Pass::Named,
                    doc: "What the argument is, in one line.",
                },
                Param {
                    name: "default",
                    ty: "any",
                    default: Some("..."),
                    passed: Pass::Named,
                    doc: "Its value when none is given; without one the argument is required.",
                },
            ],
            returns: "ArgSpec",
            doc: "An integer argument.",
            errors: &["the default isn't a JSON value"],
            limits: "None.",
            stability: Stability::Stable,
            example: "arg.int(doc = \"What it is.\")",
        },
        Method {
            name: "bool",
            params: &[
                Param {
                    name: "doc",
                    ty: "str",
                    default: None,
                    passed: Pass::Named,
                    doc: "What the argument is, in one line.",
                },
                Param {
                    name: "default",
                    ty: "any",
                    default: Some("..."),
                    passed: Pass::Named,
                    doc: "Its value when none is given; without one the argument is required.",
                },
            ],
            returns: "ArgSpec",
            doc: "A `True` or `False` argument.",
            errors: &["the default isn't a JSON value"],
            limits: "None.",
            stability: Stability::Stable,
            example: "arg.bool(doc = \"What it is.\")",
        },
        Method {
            name: "list",
            params: &[
                Param {
                    name: "doc",
                    ty: "str",
                    default: None,
                    passed: Pass::Named,
                    doc: "What the argument is, in one line.",
                },
                Param {
                    name: "default",
                    ty: "any",
                    default: Some("..."),
                    passed: Pass::Named,
                    doc: "Its value when none is given; without one the argument is required.",
                },
            ],
            returns: "ArgSpec",
            doc: "A list of strings.",
            errors: &["the default isn't a JSON value"],
            limits: "None.",
            stability: Stability::Stable,
            example: "arg.list(doc = \"What it is.\")",
        },
        Method {
            name: "path",
            params: &[
                Param {
                    name: "doc",
                    ty: "str",
                    default: None,
                    passed: Pass::Named,
                    doc: "What the argument is, in one line.",
                },
                Param {
                    name: "default",
                    ty: "any",
                    default: Some("..."),
                    passed: Pass::Named,
                    doc: "Its value when none is given; without one the argument is required.",
                },
            ],
            returns: "ArgSpec",
            doc: "A path inside the workspace, including mapped absolute client paths.",
            errors: &[
                "the default isn't a JSON value",
                "the attachment refuses the path",
            ],
            limits: "None.",
            stability: Stability::Stable,
            example: "arg.path(doc = \"What it is.\")",
        },
        Method {
            name: "target",
            params: &[
                Param {
                    name: "doc",
                    ty: "str",
                    default: None,
                    passed: Pass::Named,
                    doc: "What the argument is, in one line.",
                },
                Param {
                    name: "default",
                    ty: "any",
                    default: Some("..."),
                    passed: Pass::Named,
                    doc: "Its value when none is given; without one the argument is required.",
                },
            ],
            returns: "ArgSpec",
            doc: "A declaration target, which arrives as the declaration.",
            errors: &[
                "the default isn't a JSON value",
                "the attachment refuses the target path",
            ],
            limits: "None.",
            stability: Stability::Stable,
            example: "arg.target(doc = \"What it is.\")",
        },
        Method {
            name: "enum",
            params: &[
                Param {
                    name: "values",
                    ty: "list[str]",
                    default: None,
                    passed: Pass::Positional,
                    doc: "The words it accepts.",
                },
                Param {
                    name: "doc",
                    ty: "str",
                    default: None,
                    passed: Pass::Named,
                    doc: "What the argument is, in one line.",
                },
                Param {
                    name: "default",
                    ty: "any",
                    default: Some("..."),
                    passed: Pass::Named,
                    doc: "Its value when none is given; without one the argument is required.",
                },
            ],
            returns: "ArgSpec",
            doc: "One of some words.",
            errors: &[
                "the default isn't a JSON value",
                "`values` is empty or repeats one",
            ],
            limits: "None.",
            stability: Stability::Stable,
            example: "arg.enum([\"a\", \"b\"], doc = \"Which.\")",
        },
    ],
};

/// The declaration of `ArgSpec`.
pub(crate) const ARG_SPEC: Type = record(
    "ArgSpec",
    "One argument's declaration, a value of `ARGS`.",
    "arg.string(doc = \"What it is.\")",
    &[],
);

#[cfg(test)]
mod tests {
    use super::ambiguous_target_message;

    #[test]
    fn ambiguous_target_message_omits_examples_when_targets_empty() {
        assert_eq!(
            ambiguous_target_message("A", 2, &[]),
            "`A` selects 2 declarations"
        );
        assert_eq!(
            ambiguous_target_message("A", 2, &["`p.A`".to_owned(), "`q.A`".to_owned()]),
            "`A` selects 2 declarations, such as `p.A`, `q.A`"
        );
    }
}
