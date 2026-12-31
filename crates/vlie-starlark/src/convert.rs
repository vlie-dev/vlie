// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Conversion of a plugin's Starlark values to the API's Rust model, the way
//! back from [`crate::values`].
//!
//! A plugin's return value crosses a trust boundary here: every field is
//! read by name and checked for its type and its allowed values, and the
//! first value that fails names itself in the error.

use smol_str::SmolStr;
use starlark::values::dict::DictRef;
use starlark::values::float::StarlarkFloat;
use starlark::values::list::ListRef;
use starlark::values::structs::StructRef;
use starlark::values::{UnpackValue, Value};

use crate::api::{
    Access, AnnotationDecl, AnnotationValue, ConstructorOut, EnumConstantOut, Fact, FieldConstant,
    FieldOut, FunctionKind, LocalKind, Member, MethodOut, Modality, NestedClassOut, NestedKind,
    Nullness, PRIMITIVES, ParamOut, PluginOutput, PropertyOut, Type, TypeParamDecl, WildcardBound,
    is_java_identifier,
};

/// The deepest nesting of types or nested classes a plugin may return.
const MAX_DEPTH: usize = 32;

/// The most members and facts one call may return, including nested members.
pub(crate) const MAX_OUTPUT_ITEMS: usize = 10_000;

/// The most converted AST nodes (members, facts, types, annotations, values,
/// parameters) one plugin call may produce. Bounds shared-reference DAGs that
/// fit in a small Starlark heap and shallow depth.
const MAX_OUTPUT_NODES: usize = 100_000;

/// Tracks cumulative members/facts and converted nodes across one output tree.
#[derive(Default)]
struct OutputBudget {
    items: usize,
    nodes: usize,
}

impl OutputBudget {
    fn take_item(&mut self) -> Result<(), String> {
        self.items = self.items.saturating_add(1);
        if self.items > MAX_OUTPUT_ITEMS {
            return Err(format!(
                "the result holds more than {MAX_OUTPUT_ITEMS} members and facts"
            ));
        }
        self.take_node()
    }

    fn take_node(&mut self) -> Result<(), String> {
        self.nodes = self.nodes.saturating_add(1);
        if self.nodes > MAX_OUTPUT_NODES {
            return Err(format!(
                "the result expands to more than {MAX_OUTPUT_NODES} output nodes"
            ));
        }
        Ok(())
    }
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
        .map(|a| dotted_name(*a, "PLUGIN.annotations entry"))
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
fn annotation_out(
    value: Value<'_>,
    depth: usize,
    budget: &mut OutputBudget,
) -> Result<AnnotationDecl, String> {
    budget.take_node()?;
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
            let key_name = identifier(key, "an annotation element's name")?;
            let element = annotation_element(v, depth + 1, budget)
                .map_err(|err| format!("annotation element `{key_name}`: {err}"))?;
            Ok((key_name, element))
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(AnnotationDecl {
        name,
        qualified_name: None,
        values,
    })
}

fn annotation_element(
    value: Value<'_>,
    depth: usize,
    budget: &mut OutputBudget,
) -> Result<AnnotationValue, String> {
    budget.take_node()?;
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
            .map(|v| annotation_element(*v, depth + 1, budget))
            .collect::<Result<Vec<_>, _>>()
            .map(AnnotationValue::List);
    }
    let is_annotation = StructRef::from_value(value)
        .is_some_and(|s| s.iter().any(|(key, _)| key.as_str() == "values"));
    if is_annotation {
        return annotation_out(value, depth + 1, budget)
            .map(|a| AnnotationValue::Annotation(Box::new(a)));
    }
    type_of(value, depth + 1, budget).map(AnnotationValue::Class)
}

fn annotations_out(
    value: Value<'_>,
    what: &str,
    budget: &mut OutputBudget,
) -> Result<Vec<AnnotationDecl>, String> {
    items(value, what)?
        .iter()
        .map(|a| annotation_out(*a, 0, budget))
        .collect()
}

fn type_of(value: Value<'_>, depth: usize, budget: &mut OutputBudget) -> Result<Type, String> {
    budget.take_node()?;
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
                .map(|a| type_of(*a, depth + 1, budget))
                .collect::<Result<Vec<_>, _>>()?;
            let nullable_name = string(
                field(value, "nullable", "a class type")?,
                "a class type's nullable",
            )?;
            let nullable = Nullness::parse(&nullable_name).ok_or_else(|| {
                format!("a class type's nullable `{nullable_name}` is no nullness")
            })?;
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
            let element = type_of(field(value, "element", "an array type")?, depth + 1, budget)?;
            let nullable = match field(value, "nullable", "an array type") {
                Ok(value) => {
                    let name = string(value, "an array type's nullable")?;
                    Nullness::parse(&name).ok_or_else(|| {
                        format!("an array type's nullable `{name}` is no nullness")
                    })?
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
            let ty = field(value, "type", "a wildcard")?;
            if bound.is_none() {
                if !ty.is_none() {
                    return Err("an unbounded wildcard's `type` must be None".into());
                }
                return Ok(Type::Wildcard { bound: None });
            }
            let bound_name = string(bound, "a wildcard's bound")?;
            let direction = WildcardBound::parse(&bound_name)
                .ok_or_else(|| format!("a wildcard's bound `{bound_name}` is unknown"))?;
            let ty = type_of(ty, depth + 1, budget)?;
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
            .map(|t| type_of(*t, depth + 1, budget))
            .collect::<Result<Vec<_>, _>>()?,
        )),
        "function" => {
            let function_kind_name = string(
                field(value, "function_kind", "a function type")?,
                "a function type's function_kind",
            )?;
            let kind = FunctionKind::parse(&function_kind_name).ok_or_else(|| {
                format!("a function type's function_kind `{function_kind_name}` is unknown")
            })?;
            let nullable_name = string(
                field(value, "nullable", "a function type")?,
                "a function type's nullable",
            )?;
            let nullable = Nullness::parse(&nullable_name).ok_or_else(|| {
                format!("a function type's nullable `{nullable_name}` is no nullness")
            })?;
            Ok(Type::Function {
                receiver: optional(field(value, "receiver", "a function type")?, |v| {
                    type_of(v, depth + 1, budget)
                })?
                .map(Box::new),
                params: items(
                    field(value, "params", "a function type")?,
                    "a function type's params",
                )?
                .iter()
                .map(|v| type_of(*v, depth + 1, budget))
                .collect::<Result<_, _>>()?,
                ret: Box::new(type_of(
                    field(value, "ret", "a function type")?,
                    depth + 1,
                    budget,
                )?),
                suspend: boolean(
                    field(value, "suspend", "a function type")?,
                    "a function type's suspend",
                )?,
                kind,
                nullable,
            })
        }
        "other" => Ok(Type::Other),
        other => Err(format!("type kind `{other}` is unknown")),
    }
}

fn params_of(
    value: Value<'_>,
    what: &str,
    budget: &mut OutputBudget,
) -> Result<Vec<ParamOut>, String> {
    items(value, what)?
        .iter()
        .map(|p| {
            budget.take_node()?;
            Ok(ParamOut {
                name: identifier(field(*p, "name", "a param")?, "a param's name")?,
                ty: type_of(field(*p, "type", "a param")?, 0, budget)?,
                annotations: annotations_out(
                    field(*p, "annotations", "a param")?,
                    "a param's annotations",
                    budget,
                )?,
            })
        })
        .collect()
}

fn type_params_of(
    value: Value<'_>,
    what: &str,
    budget: &mut OutputBudget,
) -> Result<Vec<TypeParamDecl>, String> {
    items(value, what)?
        .iter()
        .map(|tp| {
            budget.take_node()?;
            Ok(TypeParamDecl {
                name: identifier(field(*tp, "name", "a type param")?, "a type param's name")?,
                bounds: items(
                    field(*tp, "bounds", "a type param")?,
                    "a type param's bounds",
                )?
                .iter()
                .map(|b| type_of(*b, 0, budget))
                .collect::<Result<Vec<_>, _>>()?,
            })
        })
        .collect()
}

fn member(value: Value<'_>, depth: usize, budget: &mut OutputBudget) -> Result<Member, String> {
    budget.take_item()?;
    if depth > MAX_DEPTH {
        return Err("nested classes nest too deeply".into());
    }
    let tag = string(field(value, "member", "a member")?, "a member's kind")?;
    match tag.as_str() {
        "property" => Ok(Member::Property(Box::new(PropertyOut {
            name: kotlin_identifier(field(value, "name", "a property")?, "a property's name")?,
            ty: type_of(field(value, "type", "a property")?, 0, budget)?,
            receiver: optional(field(value, "receiver", "a property")?, |v| {
                type_of(v, 0, budget)
            })?,
            access: access(field(value, "access", "a property")?, "a property's access")?,
            modality: modality(
                field(value, "modality", "a property")?,
                "a property's modality",
            )?,
            modifiers: items(
                field(value, "modifiers", "a property")?,
                "a property's modifiers",
            )?
            .iter()
            .map(|v| property_modifier(*v))
            .collect::<Result<_, _>>()?,
            annotations: annotations_out(
                field(value, "annotations", "a property")?,
                "a property's annotations",
                budget,
            )?,
            is_var: boolean(
                field(value, "mutable", "a property")?,
                "a property's mutable",
            )?,
        }))),
        "method" => Ok(Member::Method(MethodOut {
            name: identifier(field(value, "name", "a method")?, "a method's name")?,
            returns: type_of(field(value, "returns", "a method")?, 0, budget)?,
            params: params_of(
                field(value, "params", "a method")?,
                "a method's params",
                budget,
            )?,
            access: access(field(value, "access", "a method")?, "a method's access")?,
            is_static: boolean(field(value, "static", "a method")?, "a method's static")?,
            is_final: boolean(field(value, "final", "a method")?, "a method's final")?,
            is_abstract: boolean(field(value, "abstract", "a method")?, "a method's abstract")?,
            type_params: type_params_of(
                field(value, "type_params", "a method")?,
                "a method's type params",
                budget,
            )?,
            annotations: annotations_out(
                field(value, "annotations", "a method")?,
                "a method's annotations",
                budget,
            )?,
            cause: cause(field(value, "cause", "a method")?, "a method's cause")?,
        })),
        "constructor" => Ok(Member::Constructor(ConstructorOut {
            params: params_of(
                field(value, "params", "a constructor")?,
                "a constructor's params",
                budget,
            )?,
            access: access(
                field(value, "access", "a constructor")?,
                "a constructor's access",
            )?,
            annotations: annotations_out(
                field(value, "annotations", "a constructor")?,
                "a constructor's annotations",
                budget,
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
            let ty = type_of(field(value, "type", "a field")?, 0, budget)?;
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
                    budget,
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
                budget,
            )?,
            annotations: annotations_out(
                field(value, "annotations", "a nested class")?,
                "a nested class's annotations",
                budget,
            )?,
            members: items(
                field(value, "members", "a nested class")?,
                "a nested class's members",
            )?
            .iter()
            .map(|m| member(*m, depth + 1, budget))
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
                budget,
            )?,
            superclass: optional(field(value, "superclass", "a nested class")?, |t| {
                type_of(t, 0, budget)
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

fn types_of(value: Value<'_>, what: &str, budget: &mut OutputBudget) -> Result<Vec<Type>, String> {
    items(value, what)?
        .iter()
        .map(|t| type_of(*t, 0, budget))
        .collect()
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
        .ok_or_else(|| format!("{what} is not a non-negative slot number"))
}

fn modality(value: Value<'_>, what: &str) -> Result<Modality, String> {
    let name = string(value, what)?;
    Modality::parse(&name).ok_or_else(|| format!("{what} `{name}` is no modality"))
}

fn fact(value: Value<'_>, budget: &mut OutputBudget) -> Result<Fact, String> {
    budget.take_item()?;
    let tag = string(field(value, "fact", "a fact")?, "a fact's kind")?;
    match tag.as_str() {
        "add_supertype" => {
            let ty = type_of(field(value, "type", "an add_supertype")?, 0, budget)?;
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
                Err("add_supertype's `type` must be a non-null class or function type".into())
            }
        }
        "synthesize_companion" => Ok(Fact::SynthesizeCompanion(
            items(
                field(value, "members", "a synthesize_companion")?,
                "a synthesize_companion's members",
            )?
            .iter()
            .map(|v| member(*v, 0, budget))
            .collect::<Result<_, _>>()?,
        )),
        "synthesize_object" => Ok(Fact::SynthesizeObject {
            name: kotlin_identifier(
                field(value, "name", "a synthesize_object")?,
                "a synthesize_object's name",
            )?,
            members: items(
                field(value, "members", "a synthesize_object")?,
                "a synthesize_object's members",
            )?
            .iter()
            .map(|v| member(*v, 0, budget))
            .collect::<Result<_, _>>()?,
        }),
        "synthesize_top_level" => {
            let declaration = member(
                field(value, "declaration", "a synthesize_top_level")?,
                0,
                budget,
            )?;
            if matches!(
                declaration,
                Member::Constructor(_) | Member::EnumConstant(_)
            ) {
                Err(
                    "synthesize_top_level's `declaration` must be a declaration a file can hold"
                        .into(),
                )
            } else {
                Ok(Fact::SynthesizeTopLevel(Box::new(declaration)))
            }
        }
        "modify" => Ok(Fact::Modify {
            modality: optional(
                field(value, "modality", "a modify").unwrap_or(Value::new_none()),
                |v| modality(v, "a modify's modality"),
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
            ty: optional(field(value, "type", "a modify")?, |v| type_of(v, 0, budget))?,
            annotations: annotations_out(
                field(value, "annotations", "a modify")?,
                "a modify's annotations",
                budget,
            )?,
        }),
        "sneaky_throws" => Ok(Fact::SneakyThrows {
            slot: slot(
                field(value, "slot", "a sneaky_throws")?,
                "a sneaky_throws' slot",
            )?,
            types: types_of(
                field(value, "types", "a sneaky_throws")?,
                "a sneaky_throws' types",
                budget,
            )?,
        }),
        "extension_methods" => Ok(Fact::ExtensionMethods {
            types: types_of(
                field(value, "types", "an extension_methods")?,
                "an extension_methods' types",
                budget,
            )?,
            suppress_base_methods: boolean(
                field(value, "suppress_base_methods", "an extension_methods")?,
                "an extension_methods' suppress_base_methods",
            )?,
        }),
        "delegate" => Ok(Fact::Delegate {
            field: identifier(field(value, "field", "a delegate")?, "a delegate's field")?,
            types: types_of(
                field(value, "types", "a delegate")?,
                "a delegate's types",
                budget,
            )?,
            excludes: types_of(
                field(value, "excludes", "a delegate")?,
                "a delegate's excludes",
                budget,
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
    let mut budget = OutputBudget::default();
    for item in all {
        let is_fact = StructRef::from_value(*item)
            .is_some_and(|s| s.iter().any(|(key, _)| key.as_str() == "fact"));
        if is_fact {
            out.facts.push(fact(*item, &mut budget)?);
        } else {
            out.members.push(member(*item, 0, &mut budget)?);
        }
    }
    Ok(out)
}
