// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The data model's declarations as Starlark values.
//!
//! Each declaration converts one field at a time, by the name an extension
//! reads it under. A plugin receives a class as one struct of every field; a
//! script's host answers a field when the script reads it, so both read the
//! same value under the same name (REQ-0780).

use smol_str::SmolStr;
use starlark::values::dict::AllocDict;
use starlark::values::list::AllocList;
use starlark::values::structs::AllocStruct;
use starlark::values::{Heap, Value};

use crate::api::{
    AnnotationDecl, AnnotationValue, ClassDecl, ConfigFile, ConstructorDecl, EnumConstantDecl,
    FieldDecl, FunctionDecl, FunctionKind, ImportDecl, MethodDecl, NestedDecl, ParamDecl,
    PropertyDecl, Type, TypeAliasDecl, TypeParamDecl, WildcardBound,
};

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

/// A type, as a struct whose `kind` says which other fields it has.
pub fn type_value<'v>(heap: Heap<'v>, ty: &Type) -> Value<'v> {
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

/// The fields of an annotation, in the order a plugin's struct has them.
pub const ANNOTATION_FIELDS: &[&str] = &["name", "qualified_name", "values"];

/// The field `name` of the annotation `a`, or `None` for another name.
pub fn annotation_field<'v>(heap: Heap<'v>, a: &AnnotationDecl, name: &str) -> Option<Value<'v>> {
    Some(match name {
        "name" => str_value(heap, &a.name),
        "qualified_name" => optional_str(heap, a.qualified_name.as_deref()),
        "values" => {
            let values: Vec<(Value<'v>, Value<'v>)> = a
                .values
                .iter()
                .map(|(name, value)| (str_value(heap, name), element_value(heap, value)))
                .collect();
            heap.alloc(AllocDict(values))
        }
        _ => return None,
    })
}

/// An annotation: its written and qualified names and its `values`.
pub fn annotation_value<'v>(heap: Heap<'v>, a: &AnnotationDecl) -> Value<'v> {
    record(heap, ANNOTATION_FIELDS, |name| {
        annotation_field(heap, a, name)
    })
}

fn annotations<'v>(heap: Heap<'v>, list_of: &[AnnotationDecl]) -> Value<'v> {
    let values = list_of.iter().map(|a| annotation_value(heap, a)).collect();
    list(heap, values)
}

/// The fields of a parameter or record component, in the order a plugin's
/// struct has them.
pub const PARAM_FIELDS: &[&str] = &["name", "type", "annotations"];

/// The field `name` of the parameter `p`, or `None` for another name.
pub fn param_field<'v>(heap: Heap<'v>, p: &ParamDecl, name: &str) -> Option<Value<'v>> {
    Some(match name {
        "name" => str_value(heap, &p.name),
        "type" => type_value(heap, &p.ty),
        "annotations" => annotations(heap, &p.annotations),
        _ => return None,
    })
}

fn param_value<'v>(heap: Heap<'v>, p: &ParamDecl) -> Value<'v> {
    record(heap, PARAM_FIELDS, |name| param_field(heap, p, name))
}

fn params<'v>(heap: Heap<'v>, ps: &[ParamDecl]) -> Value<'v> {
    let values = ps.iter().map(|p| param_value(heap, p)).collect();
    list(heap, values)
}

/// The fields of a type parameter, in the order a plugin's struct has them.
pub const TYPE_PARAM_FIELDS: &[&str] = &["name", "bounds"];

/// The field `name` of the type parameter `tp`, or `None` for another name.
pub fn type_param_field<'v>(heap: Heap<'v>, tp: &TypeParamDecl, name: &str) -> Option<Value<'v>> {
    Some(match name {
        "name" => str_value(heap, &tp.name),
        "bounds" => types(heap, &tp.bounds),
        _ => return None,
    })
}

fn type_param_value<'v>(heap: Heap<'v>, tp: &TypeParamDecl) -> Value<'v> {
    record(heap, TYPE_PARAM_FIELDS, |name| {
        type_param_field(heap, tp, name)
    })
}

fn types<'v>(heap: Heap<'v>, types: &[Type]) -> Value<'v> {
    let values = types.iter().map(|t| type_value(heap, t)).collect();
    list(heap, values)
}

fn optional_type<'v>(heap: Heap<'v>, ty: Option<&Type>) -> Value<'v> {
    ty.map_or_else(Value::new_none, |t| type_value(heap, t))
}

fn type_params<'v>(heap: Heap<'v>, params: &[TypeParamDecl]) -> Value<'v> {
    let values = params.iter().map(|tp| type_param_value(heap, tp)).collect();
    list(heap, values)
}

/// The struct of every one of `fields` that `get` answers, in their order.
fn record<'v>(
    heap: Heap<'v>,
    fields: &'static [&'static str],
    get: impl Fn(&str) -> Option<Value<'v>>,
) -> Value<'v> {
    let values: Vec<(&str, Value<'v>)> = fields
        .iter()
        .filter_map(|name| Some((*name, get(name)?)))
        .collect();
    heap.alloc(AllocStruct(values))
}

/// The fields of a field, in the order a plugin's struct has them.
pub const FIELD_FIELDS: &[&str] = &[
    "slot",
    "name",
    "type",
    "access",
    "modifiers",
    "annotations",
    "has_initializer",
];

/// The field `name` of the declaration `f`, or `None` for another name.
pub fn field_field<'v>(heap: Heap<'v>, f: &FieldDecl, name: &str) -> Option<Value<'v>> {
    Some(match name {
        "slot" => heap.alloc(f.slot),
        "name" => str_value(heap, &f.name),
        "type" => type_value(heap, &f.ty),
        "access" => str_value(heap, f.access.as_str()),
        "modifiers" => strings(heap, &f.modifiers),
        "annotations" => annotations(heap, &f.annotations),
        "has_initializer" => Value::new_bool(f.has_initializer),
        _ => return None,
    })
}

/// The fields of a constructor, in the order a plugin's struct has them.
pub const CONSTRUCTOR_FIELDS: &[&str] = &[
    "slot",
    "params",
    "access",
    "annotations",
    "type_params",
    "throws",
];

/// The field `name` of the constructor `k`, or `None` for another name.
pub fn constructor_field<'v>(heap: Heap<'v>, k: &ConstructorDecl, name: &str) -> Option<Value<'v>> {
    Some(match name {
        "slot" => heap.alloc(k.slot),
        "params" => params(heap, &k.params),
        "access" => str_value(heap, k.access.as_str()),
        "annotations" => annotations(heap, &k.annotations),
        "type_params" => type_params(heap, &k.type_params),
        "throws" => types(heap, &k.throws),
        _ => return None,
    })
}

/// The fields of a method, in the order a plugin's struct has them.
pub const METHOD_FIELDS: &[&str] = &[
    "slot",
    "name",
    "params",
    "returns",
    "modality",
    "receiver",
    "access",
    "modifiers",
    "annotations",
    "type_params",
    "throws",
];

/// The field `name` of the method `m`, or `None` for another name.
pub fn method_field<'v>(heap: Heap<'v>, m: &MethodDecl, name: &str) -> Option<Value<'v>> {
    Some(match name {
        "slot" => heap.alloc(m.slot),
        "name" => str_value(heap, &m.name),
        "params" => params(heap, &m.params),
        "returns" => optional_type(heap, m.returns.as_ref()),
        "modality" => str_value(heap, m.modality.as_str()),
        "receiver" => optional_type(heap, m.receiver.as_ref()),
        "access" => str_value(heap, m.access.as_str()),
        "modifiers" => strings(heap, &m.modifiers),
        "annotations" => annotations(heap, &m.annotations),
        "type_params" => type_params(heap, &m.type_params),
        "throws" => types(heap, &m.throws),
        _ => return None,
    })
}

/// The fields of a property, in the order a plugin's struct has them.
pub const PROPERTY_FIELDS: &[&str] = &[
    "slot",
    "name",
    "type",
    "receiver",
    "access",
    "modality",
    "modifiers",
    "annotations",
    "mutable",
    "has_initializer",
];

/// The field `name` of the property `p`, or `None` for another name.
pub fn property_field<'v>(heap: Heap<'v>, p: &PropertyDecl, name: &str) -> Option<Value<'v>> {
    Some(match name {
        "slot" => heap.alloc(p.slot),
        "name" => str_value(heap, &p.name),
        "type" => optional_type(heap, p.ty.as_ref()),
        "receiver" => optional_type(heap, p.receiver.as_ref()),
        "access" => str_value(heap, p.access.as_str()),
        "modality" => str_value(heap, p.modality.as_str()),
        "modifiers" => strings(heap, &p.modifiers),
        "annotations" => annotations(heap, &p.annotations),
        "mutable" => Value::new_bool(p.is_var),
        "has_initializer" => Value::new_bool(p.has_initializer),
        _ => return None,
    })
}

/// The fields of a top-level function.
pub const FUNCTION_FIELDS: &[&str] = &[
    "name",
    "package",
    "params",
    "returns",
    "receiver",
    "access",
    "modifiers",
    "annotations",
    "type_params",
];

/// The field `name` of the top-level function `f`, or `None` for another
/// name.
pub fn function_field<'v>(heap: Heap<'v>, f: &FunctionDecl, name: &str) -> Option<Value<'v>> {
    Some(match name {
        "name" => str_value(heap, &f.name),
        "package" => str_value(heap, &f.package),
        "params" => params(heap, &f.params),
        "returns" => optional_type(heap, f.returns.as_ref()),
        "receiver" => optional_type(heap, f.receiver.as_ref()),
        "access" => str_value(heap, f.access.as_str()),
        "modifiers" => strings(heap, &f.modifiers),
        "annotations" => annotations(heap, &f.annotations),
        "type_params" => type_params(heap, &f.type_params),
        _ => return None,
    })
}

/// The fields of an enum constant.
pub const ENUM_CONSTANT_FIELDS: &[&str] = &["slot", "name", "annotations"];

/// The field `name` of the enum constant `c`, or `None` for another name.
pub fn enum_constant_field<'v>(
    heap: Heap<'v>,
    c: &EnumConstantDecl,
    name: &str,
) -> Option<Value<'v>> {
    Some(match name {
        "slot" => heap.alloc(c.slot),
        "name" => str_value(heap, &c.name),
        "annotations" => annotations(heap, &c.annotations),
        _ => return None,
    })
}

/// The fields of a type alias.
pub const TYPE_ALIAS_FIELDS: &[&str] = &[
    "name",
    "package",
    "access",
    "modifiers",
    "annotations",
    "type_params",
    "aliased",
];

/// The field `name` of the type alias `a`, or `None` for another name.
pub fn type_alias_field<'v>(heap: Heap<'v>, a: &TypeAliasDecl, name: &str) -> Option<Value<'v>> {
    Some(match name {
        "name" => str_value(heap, &a.name),
        "package" => str_value(heap, &a.package),
        "access" => str_value(heap, a.access.as_str()),
        "modifiers" => strings(heap, &a.modifiers),
        "annotations" => annotations(heap, &a.annotations),
        "type_params" => type_params(heap, &a.type_params),
        "aliased" => type_value(heap, &a.aliased),
        _ => return None,
    })
}

fn nested_value<'v>(heap: Heap<'v>, n: &NestedDecl) -> Value<'v> {
    heap.alloc(AllocStruct([
        ("slot", heap.alloc(n.slot)),
        ("name", str_value(heap, &n.name)),
        ("kind", str_value(heap, n.kind.as_str())),
    ]))
}

/// The fields of an import, in the order a plugin's struct has them.
pub const IMPORT_FIELDS: &[&str] = &["path", "static", "star"];

/// The field `name` of the import `i`, or `None` for another name.
pub fn import_field<'v>(heap: Heap<'v>, i: &ImportDecl, name: &str) -> Option<Value<'v>> {
    Some(match name {
        "path" => str_value(heap, &i.path),
        "static" => Value::new_bool(i.is_static),
        "star" => Value::new_bool(i.star),
        _ => return None,
    })
}

fn import_value<'v>(heap: Heap<'v>, i: &ImportDecl) -> Value<'v> {
    record(heap, IMPORT_FIELDS, |name| import_field(heap, i, name))
}

fn config_value<'v>(heap: Heap<'v>, f: &ConfigFile) -> Value<'v> {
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
}

/// The fields of a class, in the order a plugin's `cls` has them.
pub const CLASS_FIELDS: &[&str] = &[
    "name",
    "kind",
    "modality",
    "properties",
    "access",
    "modifiers",
    "annotations",
    "type_params",
    "fields",
    "record_components",
    "constructors",
    "methods",
    "nested",
    "enclosing",
    "package",
    "imports",
    "superclass",
    "interfaces",
    "config",
];

/// The field `name` of the class `c`, or `None` for another name.
pub fn class_field<'v>(heap: Heap<'v>, c: &ClassDecl, name: &str) -> Option<Value<'v>> {
    Some(match name {
        "name" => str_value(heap, &c.name),
        "kind" => str_value(heap, c.kind.as_str()),
        "modality" => str_value(heap, c.modality.as_str()),
        "properties" => {
            let value = |p| record(heap, PROPERTY_FIELDS, |name| property_field(heap, p, name));
            list(heap, c.properties.iter().map(value).collect())
        }
        "access" => str_value(heap, c.access.as_str()),
        "modifiers" => strings(heap, &c.modifiers),
        "annotations" => annotations(heap, &c.annotations),
        "type_params" => type_params(heap, &c.type_params),
        "fields" => {
            let value = |f| record(heap, FIELD_FIELDS, |name| field_field(heap, f, name));
            list(heap, c.fields.iter().map(value).collect())
        }
        "record_components" => params(heap, &c.record_components),
        "constructors" => {
            let value = |k| {
                record(heap, CONSTRUCTOR_FIELDS, |name| {
                    constructor_field(heap, k, name)
                })
            };
            list(heap, c.constructors.iter().map(value).collect())
        }
        "methods" => {
            let value = |m| record(heap, METHOD_FIELDS, |name| method_field(heap, m, name));
            list(heap, c.methods.iter().map(value).collect())
        }
        "nested" => list(
            heap,
            c.nested.iter().map(|n| nested_value(heap, n)).collect(),
        ),
        "enclosing" => strings(heap, &c.enclosing),
        "package" => str_value(heap, &c.package),
        "imports" => list(
            heap,
            c.imports.iter().map(|i| import_value(heap, i)).collect(),
        ),
        "superclass" => optional_type(heap, c.superclass.as_ref()),
        "interfaces" => types(heap, &c.interfaces),
        "config" => list(
            heap,
            c.config.iter().map(|f| config_value(heap, f)).collect(),
        ),
        _ => return None,
    })
}

/// The struct `cls` a plugin's `members` receives.
pub(crate) fn class_value<'v>(heap: Heap<'v>, c: &ClassDecl) -> Value<'v> {
    record(heap, CLASS_FIELDS, |name| class_field(heap, c, name))
}
