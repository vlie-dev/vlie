// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Conversion between the plugin API's Rust model and Starlark values.
//!
//! A plugin's return value crosses a trust boundary here: every field is
//! read by name and checked for its type and its allowed values, and the
//! first value that fails names itself in the error.

use smol_str::SmolStr;
use starlark::values::dict::{AllocDict, DictRef};
use starlark::values::float::StarlarkFloat;
use starlark::values::list::{AllocList, ListRef};
use starlark::values::structs::{AllocStruct, StructRef};
use starlark::values::{Heap, UnpackValue, Value};

use crate::api::{
    Access, AnnotationDecl, AnnotationValue, ClassDecl, ConstructorOut, EnumConstantOut, Fact,
    FieldConstant, FieldOut, FunctionKind, LocalKind, Member, MethodOut, Modality, NestedClassOut,
    NestedKind, Nullness, PRIMITIVES, ParamDecl, ParamOut, PluginOutput, PropertyOut, Type,
    TypeParamDecl, WildcardBound, is_java_identifier,
};

/// The deepest nesting of types or nested classes a plugin may return.
const MAX_DEPTH: usize = 32;

fn str_value<'v>(heap: Heap<'v>, s: &str) -> Value<'v> {
    heap.alloc(s)
}

fn list<'v>(heap: Heap<'v>, values: Vec<Value<'v>>) -> Value<'v> {
    heap.alloc(AllocList(values))
}

fn strings<'v>(heap: Heap<'v>, values: &[SmolStr]) -> Value<'v> {
    let values = values.iter().map(|s| str_value(heap, s)).collect();
    list(heap, values)
}

fn optional_str<'v>(heap: Heap<'v>, s: Option<&str>) -> Value<'v> {
    s.map_or_else(Value::new_none, |s| str_value(heap, s))
}

fn type_value<'v>(heap: Heap<'v>, ty: &Type) -> Value<'v> {
    match ty {
        Type::Class {
            name,
            args,
            nullable,
        } => {
            let args = args.iter().map(|a| type_value(heap, a)).collect();
            heap.alloc(AllocStruct([
                ("kind", str_value(heap, "class")),
                ("name", str_value(heap, name)),
                ("args", list(heap, args)),
                ("nullable", str_value(heap, nullable.as_str())),
            ]))
        }
        Type::Primitive(name) => heap.alloc(AllocStruct([
            ("kind", str_value(heap, "primitive")),
            ("name", str_value(heap, name)),
        ])),
        Type::Array { element, nullable } => heap.alloc(AllocStruct([
            ("kind", str_value(heap, "array")),
            ("element", type_value(heap, element)),
            ("nullable", str_value(heap, nullable.as_str())),
        ])),
        Type::Wildcard { bound } => {
            let (bound_name, bound_type) = match bound {
                Some((WildcardBound::Extends, t)) => {
                    (str_value(heap, "extends"), type_value(heap, t))
                }
                Some((WildcardBound::Super, t)) => (str_value(heap, "super"), type_value(heap, t)),
                None => (Value::new_none(), Value::new_none()),
            };
            heap.alloc(AllocStruct([
                ("kind", str_value(heap, "wildcard")),
                ("bound", bound_name),
                ("type", bound_type),
            ]))
        }
        Type::Intersection(types) => {
            let types = types.iter().map(|t| type_value(heap, t)).collect();
            heap.alloc(AllocStruct([
                ("kind", str_value(heap, "intersection")),
                ("types", list(heap, types)),
            ]))
        }
        Type::Function {
            receiver,
            params,
            ret,
            suspend,
            kind,
            nullable,
        } => heap.alloc(AllocStruct([
            ("kind", str_value(heap, "function")),
            (
                "receiver",
                receiver
                    .as_ref()
                    .map_or_else(Value::new_none, |t| type_value(heap, t)),
            ),
            (
                "params",
                list(heap, params.iter().map(|t| type_value(heap, t)).collect()),
            ),
            ("ret", type_value(heap, ret)),
            ("suspend", Value::new_bool(*suspend)),
            (
                "function_kind",
                str_value(
                    heap,
                    match kind {
                        FunctionKind::Function => "function",
                        FunctionKind::Reflective => "reflective",
                    },
                ),
            ),
            ("nullable", str_value(heap, nullable.as_str())),
        ])),
        Type::Other => heap.alloc(AllocStruct([("kind", str_value(heap, "other"))])),
    }
}

fn element_value<'v>(heap: Heap<'v>, value: &AnnotationValue) -> Value<'v> {
    match value {
        AnnotationValue::Bool(b) => Value::new_bool(*b),
        AnnotationValue::Str(s) | AnnotationValue::EnumConstant(s) => str_value(heap, s),
        AnnotationValue::Class(ty) => type_value(heap, ty),
        AnnotationValue::List(values) => {
            let values = values.iter().map(|v| element_value(heap, v)).collect();
            list(heap, values)
        }
        AnnotationValue::Annotation(a) => annotation_value(heap, a),
        AnnotationValue::Other => Value::new_none(),
    }
}

fn annotation_value<'v>(heap: Heap<'v>, a: &AnnotationDecl) -> Value<'v> {
    let values: Vec<(Value<'v>, Value<'v>)> = a
        .values
        .iter()
        .map(|(name, value)| (str_value(heap, name), element_value(heap, value)))
        .collect();
    heap.alloc(AllocStruct([
        ("name", str_value(heap, &a.name)),
        (
            "qualified_name",
            optional_str(heap, a.qualified_name.as_deref()),
        ),
        ("values", heap.alloc(AllocDict(values))),
    ]))
}

fn annotations<'v>(heap: Heap<'v>, list_of: &[AnnotationDecl]) -> Value<'v> {
    let values = list_of.iter().map(|a| annotation_value(heap, a)).collect();
    list(heap, values)
}

fn param_value<'v>(heap: Heap<'v>, p: &ParamDecl) -> Value<'v> {
    heap.alloc(AllocStruct([
        ("name", str_value(heap, &p.name)),
        ("type", type_value(heap, &p.ty)),
        ("annotations", annotations(heap, &p.annotations)),
    ]))
}

fn params<'v>(heap: Heap<'v>, ps: &[ParamDecl]) -> Value<'v> {
    let values = ps.iter().map(|p| param_value(heap, p)).collect();
    list(heap, values)
}

fn type_param_value<'v>(heap: Heap<'v>, tp: &TypeParamDecl) -> Value<'v> {
    let bounds = tp.bounds.iter().map(|b| type_value(heap, b)).collect();
    heap.alloc(AllocStruct([
        ("name", str_value(heap, &tp.name)),
        ("bounds", list(heap, bounds)),
    ]))
}

/// The frozen-shape struct `cls` a plugin's `members` receives.
pub(crate) fn class_value<'v>(heap: Heap<'v>, c: &ClassDecl) -> Value<'v> {
    let type_params = c
        .type_params
        .iter()
        .map(|tp| type_param_value(heap, tp))
        .collect();
    let types = |ts: &[Type]| {
        let values = ts.iter().map(|t| type_value(heap, t)).collect();
        list(heap, values)
    };
    let type_params_of = |tps: &[TypeParamDecl]| {
        let values = tps.iter().map(|tp| type_param_value(heap, tp)).collect();
        list(heap, values)
    };
    let fields = c
        .fields
        .iter()
        .map(|f| {
            heap.alloc(AllocStruct([
                ("slot", heap.alloc(f.slot)),
                ("name", str_value(heap, &f.name)),
                ("type", type_value(heap, &f.ty)),
                ("access", str_value(heap, f.access.as_str())),
                ("modifiers", strings(heap, &f.modifiers)),
                ("annotations", annotations(heap, &f.annotations)),
                ("has_initializer", Value::new_bool(f.has_initializer)),
            ]))
        })
        .collect();
    let constructors = c
        .constructors
        .iter()
        .map(|k| {
            heap.alloc(AllocStruct([
                ("slot", heap.alloc(k.slot)),
                ("params", params(heap, &k.params)),
                ("access", str_value(heap, k.access.as_str())),
                ("annotations", annotations(heap, &k.annotations)),
                ("type_params", type_params_of(&k.type_params)),
                ("throws", types(&k.throws)),
            ]))
        })
        .collect();
    let methods = c
        .methods
        .iter()
        .map(|m| {
            heap.alloc(AllocStruct([
                ("slot", heap.alloc(m.slot)),
                ("name", str_value(heap, &m.name)),
                ("params", params(heap, &m.params)),
                (
                    "returns",
                    m.returns
                        .as_ref()
                        .map_or_else(Value::new_none, |t| type_value(heap, t)),
                ),
                ("modality", str_value(heap, m.modality.as_str())),
                (
                    "receiver",
                    m.receiver
                        .as_ref()
                        .map_or_else(Value::new_none, |t| type_value(heap, t)),
                ),
                ("access", str_value(heap, m.access.as_str())),
                ("modifiers", strings(heap, &m.modifiers)),
                ("annotations", annotations(heap, &m.annotations)),
                ("type_params", type_params_of(&m.type_params)),
                ("throws", types(&m.throws)),
            ]))
        })
        .collect();
    let properties = c
        .properties
        .iter()
        .map(|p| {
            heap.alloc(AllocStruct([
                ("slot", heap.alloc(p.slot)),
                ("name", str_value(heap, &p.name)),
                (
                    "type",
                    p.ty.as_ref()
                        .map_or_else(Value::new_none, |t| type_value(heap, t)),
                ),
                (
                    "receiver",
                    p.receiver
                        .as_ref()
                        .map_or_else(Value::new_none, |t| type_value(heap, t)),
                ),
                ("access", str_value(heap, p.access.as_str())),
                ("modality", str_value(heap, p.modality.as_str())),
                ("modifiers", strings(heap, &p.modifiers)),
                ("annotations", annotations(heap, &p.annotations)),
                ("mutable", Value::new_bool(p.is_var)),
                ("has_initializer", Value::new_bool(p.has_initializer)),
            ]))
        })
        .collect();
    let config = c
        .config
        .iter()
        .map(|f| {
            let imports = f
                .imports
                .iter()
                .map(|i| {
                    heap.alloc(AllocStruct([
                        ("path", str_value(heap, &i.path)),
                        ("text", str_value(heap, &i.text)),
                    ]))
                })
                .collect();
            heap.alloc(AllocStruct([
                ("dir", str_value(heap, &f.dir)),
                ("text", str_value(heap, &f.text)),
                ("imports", list(heap, imports)),
            ]))
        })
        .collect();
    let nested = c
        .nested
        .iter()
        .map(|n| {
            heap.alloc(AllocStruct([
                ("slot", heap.alloc(n.slot)),
                ("name", str_value(heap, &n.name)),
                ("kind", str_value(heap, n.kind.as_str())),
            ]))
        })
        .collect();
    let imports = c
        .imports
        .iter()
        .map(|i| {
            heap.alloc(AllocStruct([
                ("path", str_value(heap, &i.path)),
                ("static", Value::new_bool(i.is_static)),
                ("star", Value::new_bool(i.star)),
            ]))
        })
        .collect();
    heap.alloc(AllocStruct([
        ("name", str_value(heap, &c.name)),
        ("kind", str_value(heap, c.kind.as_str())),
        ("modality", str_value(heap, c.modality.as_str())),
        ("properties", list(heap, properties)),
        ("access", str_value(heap, c.access.as_str())),
        ("modifiers", strings(heap, &c.modifiers)),
        ("annotations", annotations(heap, &c.annotations)),
        ("type_params", list(heap, type_params)),
        ("fields", list(heap, fields)),
        ("record_components", params(heap, &c.record_components)),
        ("constructors", list(heap, constructors)),
        ("methods", list(heap, methods)),
        ("nested", list(heap, nested)),
        ("enclosing", strings(heap, &c.enclosing)),
        ("package", str_value(heap, &c.package)),
        ("imports", list(heap, imports)),
        (
            "superclass",
            c.superclass
                .as_ref()
                .map_or_else(Value::new_none, |t| type_value(heap, t)),
        ),
        ("interfaces", types(&c.interfaces)),
        ("config", list(heap, config)),
    ]))
}

/// Reads a struct's field `name`, failing when it is missing.
fn field<'v>(value: Value<'v>, name: &str, what: &str) -> Result<Value<'v>, String> {
    let fields = StructRef::from_value(value)
        .ok_or_else(|| format!("{what} is a {}, not a struct", value.get_type()))?;
    fields
        .iter()
        .find(|(key, _)| key.as_str() == name)
        .map(|(_, v)| v)
        .ok_or_else(|| format!("{what} has no `{name}`"))
}

fn string(value: Value<'_>, what: &str) -> Result<SmolStr, String> {
    value
        .unpack_str()
        .map(SmolStr::new)
        .ok_or_else(|| format!("{what} is a {}, not a string", value.get_type()))
}

fn boolean(value: Value<'_>, what: &str) -> Result<bool, String> {
    value
        .unpack_bool()
        .ok_or_else(|| format!("{what} is a {}, not a bool", value.get_type()))
}

fn items<'v>(value: Value<'v>, what: &str) -> Result<&'v [Value<'v>], String> {
    ListRef::from_value(value)
        .map(|l| l.content())
        .ok_or_else(|| format!("{what} is a {}, not a list", value.get_type()))
}

fn identifier(value: Value<'_>, what: &str) -> Result<SmolStr, String> {
    let name = string(value, what)?;
    if is_java_identifier(&name) {
        Ok(name)
    } else {
        Err(format!("{what} `{name}` isn't a Java identifier"))
    }
}

fn kotlin_identifier(value: Value<'_>, what: &str) -> Result<SmolStr, String> {
    let name = string(value, what)?;
    let mut chars = name.chars();
    let valid = chars
        .next()
        .is_some_and(|c| c == '_' || unicode_ident::is_xid_start(c))
        && chars.all(unicode_ident::is_xid_continue)
        && name.chars().any(|c| c != '_')
        && ![
            "as",
            "break",
            "class",
            "continue",
            "do",
            "else",
            "false",
            "for",
            "fun",
            "if",
            "in",
            "interface",
            "is",
            "null",
            "object",
            "package",
            "return",
            "super",
            "this",
            "throw",
            "true",
            "try",
            "typealias",
            "typeof",
            "val",
            "var",
            "when",
            "while",
        ]
        .contains(&name.as_str());
    if valid {
        Ok(name)
    } else {
        Err(format!("{what} `{name}` isn't a Kotlin identifier"))
    }
}

fn property_modifier(value: Value<'_>) -> Result<SmolStr, String> {
    let name = string(value, "property modifier")?;
    if [
        "static",
        "final",
        "abstract",
        "default",
        "sealed",
        "non-sealed",
        "transient",
        "volatile",
        "native",
        "synchronized",
        "strictfp",
        "open",
        "data",
        "inline",
        "value",
        "inner",
        "lateinit",
        "const",
        "operator",
        "infix",
        "suspend",
        "expect",
        "actual",
    ]
    .contains(&name.as_str())
    {
        Ok(name)
    } else {
        Err(format!("unknown property modifier `{name}`"))
    }
}

fn access(value: Value<'_>, what: &str) -> Result<Access, String> {
    let name = string(value, what)?;
    Access::parse(&name).ok_or_else(|| format!("{what} `{name}` is no access level"))
}

fn cause(value: Value<'_>, what: &str) -> Result<Option<SmolStr>, String> {
    if value.is_none() {
        return Ok(None);
    }
    identifier(value, what).map(Some)
}

/// What a `plugin(...)` registration declares.
pub(crate) struct Registration {
    pub(crate) annotations: Vec<SmolStr>,
    pub(crate) local_types: Vec<(SmolStr, LocalKind)>,
    pub(crate) helpers: Vec<SmolStr>,
    pub(crate) stripped_elements: Vec<SmolStr>,
    pub(crate) sneaky_throws_annotations: Vec<SmolStr>,
}

fn dotted_name(value: Value<'_>, what: &str) -> Result<SmolStr, String> {
    let name = string(value, what)?;
    if name.is_empty() || !name.split('.').all(is_java_identifier) {
        return Err(format!("{what} `{name}` isn't a dotted Java name"));
    }
    Ok(name)
}

/// The candidate annotations and the inferred local types a `plugin(...)`
/// registration lists.
pub(crate) fn registration(value: Value<'_>) -> Result<Registration, String> {
    let annotations = items(field(value, "annotations", "PLUGIN")?, "PLUGIN.annotations")?
        .iter()
        .map(|a| string(*a, "an annotation name"))
        .collect::<Result<Vec<_>, _>>()?;
    let locals = field(value, "local_types", "PLUGIN")?;
    let dict = DictRef::from_value(locals)
        .ok_or_else(|| format!("PLUGIN.local_types is a {}, not a dict", locals.get_type()))?;
    let local_types = dict
        .iter()
        .map(|(key, kind)| {
            let name = dotted_name(key, "a local type")?;
            let kind = match string(kind, "a local type's kind")?.as_str() {
                "final" => LocalKind::Final,
                "mutable" => LocalKind::Mutable,
                other => return Err(format!("local type kind `{other}` is unknown")),
            };
            Ok((name, kind))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let helpers = items(field(value, "helpers", "PLUGIN")?, "PLUGIN.helpers")?
        .iter()
        .map(|h| dotted_name(*h, "a helper annotation"))
        .collect::<Result<Vec<_>, _>>()?;
    let stripped_elements = items(
        field(value, "stripped_elements", "PLUGIN")?,
        "PLUGIN.stripped_elements",
    )?
    .iter()
    .map(|e| identifier(*e, "a stripped element"))
    .collect::<Result<Vec<_>, _>>()?;
    let sneaky_throws_annotations = items(
        field(value, "sneaky_throws_annotations", "PLUGIN")?,
        "PLUGIN.sneaky_throws_annotations",
    )?
    .iter()
    .map(|a| dotted_name(*a, "a sneaky-throws annotation"))
    .collect::<Result<Vec<_>, _>>()?;
    Ok(Registration {
        annotations,
        local_types,
        helpers,
        stripped_elements,
        sneaky_throws_annotations,
    })
}

/// An annotation a plugin hands back, written as `annotation(name, values)`
/// or as one it read (API 1.2).
fn annotation_out(value: Value<'_>, depth: usize) -> Result<AnnotationDecl, String> {
    if depth > MAX_DEPTH {
        return Err("an annotation nests too deeply".into());
    }
    let name = dotted_name(
        field(value, "name", "an annotation")?,
        "an annotation's name",
    )?;
    let values_value = field(value, "values", "an annotation")?;
    let dict = DictRef::from_value(values_value).ok_or_else(|| {
        format!(
            "an annotation's values is a {}, not a dict",
            values_value.get_type()
        )
    })?;
    let values = dict
        .iter()
        .map(|(key, v)| {
            Ok((
                identifier(key, "an annotation element's name")?,
                annotation_element(v, depth + 1)?,
            ))
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(AnnotationDecl {
        name,
        qualified_name: None,
        values,
    })
}

fn annotation_element(value: Value<'_>, depth: usize) -> Result<AnnotationValue, String> {
    if depth > MAX_DEPTH {
        return Err("an annotation value nests too deeply".into());
    }
    if value.is_none() {
        return Ok(AnnotationValue::Other);
    }
    if let Some(b) = value.unpack_bool() {
        return Ok(AnnotationValue::Bool(b));
    }
    if let Some(s) = value.unpack_str() {
        return Ok(AnnotationValue::Str(SmolStr::new(s)));
    }
    if let Some(values) = ListRef::from_value(value) {
        return values
            .content()
            .iter()
            .map(|v| annotation_element(*v, depth + 1))
            .collect::<Result<Vec<_>, _>>()
            .map(AnnotationValue::List);
    }
    let is_annotation = StructRef::from_value(value)
        .is_some_and(|s| s.iter().any(|(key, _)| key.as_str() == "values"));
    if is_annotation {
        return annotation_out(value, depth + 1).map(|a| AnnotationValue::Annotation(Box::new(a)));
    }
    type_of(value, depth + 1).map(AnnotationValue::Class)
}

fn annotations_out(value: Value<'_>, what: &str) -> Result<Vec<AnnotationDecl>, String> {
    items(value, what)?
        .iter()
        .map(|a| annotation_out(*a, 0))
        .collect()
}

fn type_of(value: Value<'_>, depth: usize) -> Result<Type, String> {
    if depth > MAX_DEPTH {
        return Err("a type nests too deeply".into());
    }
    let kind = string(field(value, "kind", "a type")?, "a type's kind")?;
    match kind.as_str() {
        "class" => {
            let name = string(field(value, "name", "a class type")?, "a class type's name")?;
            if name.is_empty() || !name.split('.').all(is_java_identifier) {
                return Err(format!("class type `{name}` isn't a dotted Java name"));
            }
            let args = items(field(value, "args", "a class type")?, "a class type's args")?
                .iter()
                .map(|a| type_of(*a, depth + 1))
                .collect::<Result<Vec<_>, _>>()?;
            let nullable_name = string(
                field(value, "nullable", "a class type")?,
                "a class type's nullable",
            )?;
            let nullable = Nullness::parse(&nullable_name)
                .ok_or_else(|| format!("nullable `{nullable_name}` is no nullness"))?;
            Ok(Type::Class {
                name,
                args,
                nullable,
            })
        }
        "primitive" => {
            let name = string(
                field(value, "name", "a primitive type")?,
                "a primitive name",
            )?;
            if PRIMITIVES.contains(&name.as_str()) {
                Ok(Type::Primitive(name))
            } else {
                Err(format!("`{name}` is no primitive type"))
            }
        }
        "array" => {
            let element = type_of(field(value, "element", "an array type")?, depth + 1)?;
            let nullable = match field(value, "nullable", "an array type") {
                Ok(value) => {
                    let name = string(value, "an array type's nullable")?;
                    Nullness::parse(&name)
                        .ok_or_else(|| format!("nullable `{name}` is no nullness"))?
                }
                // Arrays returned by older plugins have only an element.
                Err(_) => Nullness::Unknown,
            };
            Ok(Type::Array {
                element: Box::new(element),
                nullable,
            })
        }
        "wildcard" => {
            let bound = field(value, "bound", "a wildcard")?;
            if bound.is_none() {
                return Ok(Type::Wildcard { bound: None });
            }
            let direction = match string(bound, "a wildcard's bound")?.as_str() {
                "extends" => WildcardBound::Extends,
                "super" => WildcardBound::Super,
                other => return Err(format!("wildcard bound `{other}` is unknown")),
            };
            let ty = type_of(field(value, "type", "a wildcard")?, depth + 1)?;
            Ok(Type::Wildcard {
                bound: Some((direction, Box::new(ty))),
            })
        }
        "intersection" => Ok(Type::Intersection(
            items(
                field(value, "types", "an intersection")?,
                "an intersection's types",
            )?
            .iter()
            .map(|t| type_of(*t, depth + 1))
            .collect::<Result<Vec<_>, _>>()?,
        )),
        "function" => Ok(Type::Function {
            receiver: optional(field(value, "receiver", "function type")?, |v| {
                type_of(v, depth + 1)
            })?
            .map(Box::new),
            params: items(field(value, "params", "function type")?, "params")?
                .iter()
                .map(|v| type_of(*v, depth + 1))
                .collect::<Result<_, _>>()?,
            ret: Box::new(type_of(field(value, "ret", "function type")?, depth + 1)?),
            suspend: boolean(field(value, "suspend", "function type")?, "suspend")?,
            kind: match string(
                field(value, "function_kind", "function type")?,
                "function kind",
            )?
            .as_str()
            {
                "function" => FunctionKind::Function,
                "reflective" => FunctionKind::Reflective,
                other => return Err(format!("unknown function kind {other}")),
            },
            nullable: Nullness::parse(&string(
                field(value, "nullable", "function type")?,
                "nullable",
            )?)
            .ok_or("invalid nullness")?,
        }),
        "other" => Ok(Type::Other),
        other => Err(format!("type kind `{other}` is unknown")),
    }
}

fn params_of(value: Value<'_>, what: &str) -> Result<Vec<ParamOut>, String> {
    items(value, what)?
        .iter()
        .map(|p| {
            Ok(ParamOut {
                name: identifier(field(*p, "name", "a param")?, "a param's name")?,
                ty: type_of(field(*p, "type", "a param")?, 0)?,
                annotations: annotations_out(
                    field(*p, "annotations", "a param")?,
                    "a param's annotations",
                )?,
            })
        })
        .collect()
}

fn type_params_of(value: Value<'_>, what: &str) -> Result<Vec<TypeParamDecl>, String> {
    items(value, what)?
        .iter()
        .map(|tp| {
            Ok(TypeParamDecl {
                name: identifier(field(*tp, "name", "a type param")?, "a type param's name")?,
                bounds: items(
                    field(*tp, "bounds", "a type param")?,
                    "a type param's bounds",
                )?
                .iter()
                .map(|b| type_of(*b, 0))
                .collect::<Result<Vec<_>, _>>()?,
            })
        })
        .collect()
}

fn member(value: Value<'_>, depth: usize) -> Result<Member, String> {
    if depth > MAX_DEPTH {
        return Err("nested classes nest too deeply".into());
    }
    let tag = string(field(value, "member", "a member")?, "a member's kind")?;
    match tag.as_str() {
        "property" => Ok(Member::Property(Box::new(PropertyOut {
            name: kotlin_identifier(field(value, "name", "property")?, "property name")?,
            ty: type_of(field(value, "type", "property")?, 0)?,
            receiver: optional(field(value, "receiver", "property")?, |v| type_of(v, 0))?,
            access: access(field(value, "access", "property")?, "property access")?,
            modality: modality(field(value, "modality", "property")?)?,
            modifiers: items(field(value, "modifiers", "property")?, "modifiers")?
                .iter()
                .map(|v| property_modifier(*v))
                .collect::<Result<_, _>>()?,
            annotations: annotations_out(field(value, "annotations", "property")?, "annotations")?,
            is_var: boolean(field(value, "mutable", "property")?, "mutable")?,
        }))),
        "method" => Ok(Member::Method(MethodOut {
            name: identifier(field(value, "name", "a method")?, "a method's name")?,
            returns: type_of(field(value, "returns", "a method")?, 0)?,
            params: params_of(field(value, "params", "a method")?, "a method's params")?,
            access: access(field(value, "access", "a method")?, "a method's access")?,
            is_static: boolean(field(value, "static", "a method")?, "a method's static")?,
            is_final: boolean(field(value, "final", "a method")?, "a method's final")?,
            is_abstract: boolean(field(value, "abstract", "a method")?, "a method's abstract")?,
            type_params: type_params_of(
                field(value, "type_params", "a method")?,
                "a method's type params",
            )?,
            annotations: annotations_out(
                field(value, "annotations", "a method")?,
                "a method's annotations",
            )?,
            cause: cause(field(value, "cause", "a method")?, "a method's cause")?,
        })),
        "constructor" => Ok(Member::Constructor(ConstructorOut {
            params: params_of(
                field(value, "params", "a constructor")?,
                "a constructor's params",
            )?,
            access: access(
                field(value, "access", "a constructor")?,
                "a constructor's access",
            )?,
            annotations: annotations_out(
                field(value, "annotations", "a constructor")?,
                "a constructor's annotations",
            )?,
            cause: cause(
                field(value, "cause", "a constructor")?,
                "a constructor's cause",
            )?,
            assigns: optional(field(value, "assigns", "a constructor")?, |v| {
                items(v, "a constructor's assigns")?
                    .iter()
                    .map(|name| identifier(*name, "a constructor's assigned field"))
                    .collect()
            })?,
            origin: optional(field(value, "origin", "a constructor")?, |v| {
                dotted_name(v, "a constructor's origin")
            })?,
        })),
        "field" => {
            let name = identifier(field(value, "name", "a field")?, "a field's name")?;
            let ty = type_of(field(value, "type", "a field")?, 0)?;
            let is_static = boolean(field(value, "static", "a field")?, "a field's static")?;
            let is_final = boolean(field(value, "final", "a field")?, "a field's final")?;
            let constant = optional(field(value, "constant", "a field")?, |v| {
                if !(is_static && is_final) {
                    return Err(format!(
                        "field `{name}` has a constant but isn't both static and final"
                    ));
                }
                field_constant(v, &ty).ok_or_else(|| {
                    format!(
                        "field `{name}`'s constant, a {}, doesn't fit its type",
                        v.get_type()
                    )
                })
            })?;
            Ok(Member::Field(FieldOut {
                access: access(field(value, "access", "a field")?, "a field's access")?,
                annotations: annotations_out(
                    field(value, "annotations", "a field")?,
                    "a field's annotations",
                )?,
                cause: cause(field(value, "cause", "a field")?, "a field's cause")?,
                name,
                ty,
                is_static,
                is_final,
                constant,
            }))
        }
        "enum_constant" => Ok(Member::EnumConstant(EnumConstantOut {
            name: identifier(
                field(value, "name", "an enum constant")?,
                "an enum constant's name",
            )?,
            cause: cause(
                field(value, "cause", "an enum constant")?,
                "an enum constant's cause",
            )?,
        })),
        "nested_class" => Ok(Member::NestedClass(NestedClassOut {
            name: identifier(
                field(value, "name", "a nested class")?,
                "a nested class's name",
            )?,
            kind: match string(
                field(value, "kind", "a nested class")?,
                "a nested class's kind",
            )?
            .as_str()
            {
                "class" => NestedKind::Class,
                "interface" => NestedKind::Interface,
                "enum" => NestedKind::Enum,
                other => return Err(format!("nested class kind `{other}` is unknown")),
            },
            is_final: boolean(
                field(value, "final", "a nested class")?,
                "a nested class's final",
            )?,
            is_abstract: boolean(
                field(value, "abstract", "a nested class")?,
                "a nested class's abstract",
            )?,
            interfaces: types_of(
                field(value, "interfaces", "a nested class")?,
                "a nested class's interfaces",
            )?,
            annotations: annotations_out(
                field(value, "annotations", "a nested class")?,
                "a nested class's annotations",
            )?,
            members: items(
                field(value, "members", "a nested class")?,
                "a nested class's members",
            )?
            .iter()
            .map(|m| member(*m, depth + 1))
            .collect::<Result<Vec<_>, _>>()?,
            access: access(
                field(value, "access", "a nested class")?,
                "a nested class's access",
            )?,
            is_static: boolean(
                field(value, "static", "a nested class")?,
                "a nested class's static",
            )?,
            type_params: type_params_of(
                field(value, "type_params", "a nested class")?,
                "a nested class's type params",
            )?,
            superclass: optional(field(value, "superclass", "a nested class")?, |t| {
                type_of(t, 0)
            })?,
            cause: cause(
                field(value, "cause", "a nested class")?,
                "a nested class's cause",
            )?,
        })),
        other => Err(format!("member kind `{other}` is unknown")),
    }
}

/// The constant `value` as a field of type `ty` holds it (JLS 4.12.4, 5.2),
/// or `None` when it doesn't fit: a bool for `boolean`, an int in range for
/// an integral type or any int for a floating one, a float for `float` or
/// `double`, and a string for `java.lang.String`. The type is written as the
/// plugin wrote it and resolved later in the class's scope, where a class
/// named `String` that the file declares or imports shadows
/// `java.lang.String`, so only the qualified name is known to be the string
/// type here.
fn field_constant(value: Value<'_>, ty: &Type) -> Option<FieldConstant> {
    use FieldConstant as C;
    let keyword = match ty {
        Type::Class { name, args, .. } => {
            let is_string = args.is_empty() && name.as_str() == "java.lang.String";
            return is_string
                .then(|| value.unpack_str())
                .flatten()
                .map(|s| C::String(SmolStr::new(s)));
        }
        Type::Primitive(keyword) => keyword.as_str(),
        _ => return None,
    };
    if let Some(b) = value.unpack_bool() {
        return (keyword == "boolean").then_some(C::Boolean(b));
    }
    if let Some(StarlarkFloat(f)) = StarlarkFloat::unpack_value_opt(value) {
        return match keyword {
            "double" => Some(C::Double(f)),
            // A finite value too large for a `float` doesn't fit it.
            "float" => {
                let narrow = f as f32;
                (narrow.is_finite() || !f.is_finite()).then_some(C::Float(narrow))
            }
            _ => None,
        };
    }
    let i = i64::unpack_value(value).ok().flatten()?;
    Some(match keyword {
        "byte" => C::Byte(i8::try_from(i).ok()?),
        "short" => C::Short(i16::try_from(i).ok()?),
        "char" => C::Char(u16::try_from(i).ok()?),
        "int" => C::Int(i32::try_from(i).ok()?),
        "long" => C::Long(i),
        "float" => C::Float(i as f32),
        "double" => C::Double(i as f64),
        _ => return None,
    })
}

fn types_of(value: Value<'_>, what: &str) -> Result<Vec<Type>, String> {
    items(value, what)?.iter().map(|t| type_of(*t, 0)).collect()
}

fn optional<'v, T>(
    value: Value<'v>,
    read: impl FnOnce(Value<'v>) -> Result<T, String>,
) -> Result<Option<T>, String> {
    if value.is_none() {
        Ok(None)
    } else {
        read(value).map(Some)
    }
}

fn slot(value: Value<'_>, what: &str) -> Result<u32, String> {
    value
        .unpack_i32()
        .and_then(|i| u32::try_from(i).ok())
        .ok_or_else(|| format!("{what} is a {}, not a slot number", value.get_type()))
}

fn modality(value: Value<'_>) -> Result<Modality, String> {
    Modality::parse(&string(value, "modality")?).ok_or_else(|| "invalid modality".into())
}

fn fact(value: Value<'_>) -> Result<Fact, String> {
    let tag = string(field(value, "fact", "a fact")?, "a fact's kind")?;
    match tag.as_str() {
        "add_supertype" => {
            let ty = type_of(field(value, "type", "add_supertype")?, 0)?;
            if matches!(
                ty,
                Type::Class {
                    nullable: Nullness::Unknown | Nullness::NotNull,
                    ..
                } | Type::Function {
                    nullable: Nullness::Unknown | Nullness::NotNull,
                    ..
                }
            ) {
                Ok(Fact::AddSupertype(ty))
            } else {
                Err("add_supertype requires a non-null class or function type".into())
            }
        }
        "synthesize_companion" => Ok(Fact::SynthesizeCompanion(
            items(field(value, "members", "synthesize_companion")?, "members")?
                .iter()
                .map(|v| member(*v, 0))
                .collect::<Result<_, _>>()?,
        )),
        "synthesize_object" => Ok(Fact::SynthesizeObject {
            name: kotlin_identifier(field(value, "name", "synthesize_object")?, "object name")?,
            members: items(field(value, "members", "synthesize_object")?, "members")?
                .iter()
                .map(|v| member(*v, 0))
                .collect::<Result<_, _>>()?,
        }),
        "synthesize_top_level" => {
            let declaration = member(field(value, "declaration", "synthesize_top_level")?, 0)?;
            if matches!(
                declaration,
                Member::Constructor(_) | Member::EnumConstant(_)
            ) {
                Err("synthesize_top_level requires a declaration a file can hold".into())
            } else {
                Ok(Fact::SynthesizeTopLevel(Box::new(declaration)))
            }
        }
        "modify" => Ok(Fact::Modify {
            modality: optional(
                field(value, "modality", "a modify").unwrap_or(Value::new_none()),
                modality,
            )?,
            slot: optional(field(value, "slot", "a modify")?, |v| {
                slot(v, "a modify's slot")
            })?,
            access: optional(field(value, "access", "a modify")?, |v| {
                access(v, "a modify's access")
            })?,
            is_static: optional(field(value, "static", "a modify")?, |v| {
                boolean(v, "a modify's static")
            })?,
            is_final: optional(field(value, "final", "a modify")?, |v| {
                boolean(v, "a modify's final")
            })?,
            ty: optional(field(value, "type", "a modify")?, |v| type_of(v, 0))?,
            annotations: annotations_out(
                field(value, "annotations", "a modify")?,
                "a modify's annotations",
            )?,
        }),
        "sneaky_throws" => Ok(Fact::SneakyThrows {
            slot: slot(
                field(value, "slot", "a sneaky_throws")?,
                "a sneaky_throws' slot",
            )?,
            types: types_of(field(value, "types", "a sneaky_throws")?, "its types")?,
        }),
        "extension_methods" => Ok(Fact::ExtensionMethods {
            types: types_of(field(value, "types", "an extension_methods")?, "its types")?,
            suppress_base_methods: boolean(
                field(value, "suppress_base_methods", "an extension_methods")?,
                "its suppress_base_methods",
            )?,
        }),
        "delegate" => Ok(Fact::Delegate {
            field: identifier(field(value, "field", "a delegate")?, "a delegate's field")?,
            types: types_of(field(value, "types", "a delegate")?, "a delegate's types")?,
            excludes: types_of(
                field(value, "excludes", "a delegate")?,
                "a delegate's excludes",
            )?,
        }),
        "report" => {
            let message = string(field(value, "message", "a report")?, "a report's message")?;
            if message.len() > 1000 {
                return Err("a report's message is longer than 1000 bytes".into());
            }
            Ok(Fact::Report {
                message: message.to_string(),
                cause: cause(field(value, "cause", "a report")?, "a report's cause")?,
                error: boolean(field(value, "error", "a report")?, "a report's error")?,
                slot: optional(field(value, "slot", "a report")?, |v| {
                    slot(v, "a report's slot")
                })?,
                annotation: optional(field(value, "annotation", "a report")?, |v| {
                    dotted_name(v, "a report's annotation")
                })?,
            })
        }
        "report_uses" => {
            let message = string(
                field(value, "message", "a report_uses")?,
                "a report_uses' message",
            )?;
            if message.len() > 1000 {
                return Err("a report_uses' message is longer than 1000 bytes".into());
            }
            Ok(Fact::ReportUses {
                name: dotted_name(
                    field(value, "name", "a report_uses")?,
                    "a report_uses' name",
                )?,
                message: message.to_string(),
                error: boolean(
                    field(value, "error", "a report_uses")?,
                    "a report_uses' error",
                )?,
            })
        }
        other => Err(format!("fact kind `{other}` is unknown")),
    }
}

/// The most members and facts one call may return.
pub const MAX_OUTPUT_ITEMS: usize = 10_000;

/// The members and facts a plugin's `members(cls)` returned, each checked.
pub(crate) fn output(value: Value<'_>) -> Result<PluginOutput, String> {
    let mut out = PluginOutput::default();
    let all = items(value, "the result")?;
    if all.len() > MAX_OUTPUT_ITEMS {
        return Err(format!(
            "the result holds {} members and facts, more than {MAX_OUTPUT_ITEMS}",
            all.len()
        ));
    }
    for item in all {
        let is_fact = StructRef::from_value(*item)
            .is_some_and(|s| s.iter().any(|(key, _)| key.as_str() == "fact"));
        if is_fact {
            out.facts.push(fact(*item)?);
        } else {
            out.members.push(member(*item, 0)?);
        }
    }
    Ok(out)
}
