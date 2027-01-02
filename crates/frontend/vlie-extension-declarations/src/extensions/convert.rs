// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Conversions from extension ABI outputs into [`vlie_item_tree::ItemTree`] items and
//! the member comparison used when merging synthesized nested types.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_extension_abi::{self as api, Member};
use vlie_type_model::constant::Constant;

use crate::api_model::class_kind;
use vlie_item_tree::item_tree::{
    Annotation, AnnotationArgument, ClassItem, ClassKind, ConstructorItem, EnumConstantItem,
    FieldItem, FileAstId, FunctionItem, MemberItem, Modifiers, Name, Nullability, ParamItem,
    PrimitiveType, TypeParam, TypeRef, Variance, Visibility, WildcardBound,
};

use super::MemberExtras;

pub(super) fn visibility(access: api::Access) -> Visibility {
    match access {
        api::Access::Public => Visibility::Public,
        api::Access::Protected => Visibility::Protected,
        api::Access::Package => Visibility::PackagePrivate,
        api::Access::Internal => Visibility::Internal,
        api::Access::Private => Visibility::Private,
    }
}

fn java_output_visibility(access: api::Access, output: &str) -> Result<Visibility, String> {
    if access == api::Access::Internal {
        return Err(format!(
            "{output} output with internal visibility is unsupported"
        ));
    }
    Ok(visibility(access))
}

fn nullability(n: api::Nullness) -> Nullability {
    match n {
        api::Nullness::NotNull => Nullability::NotNull,
        api::Nullness::Nullable => Nullability::Nullable,
        api::Nullness::Unknown => Nullability::Unknown,
    }
}

fn primitive_of(name: &str) -> Option<PrimitiveType> {
    Some(match name {
        "boolean" => PrimitiveType::Boolean,
        "byte" => PrimitiveType::Byte,
        "short" => PrimitiveType::Short,
        "int" => PrimitiveType::Int,
        "long" => PrimitiveType::Long,
        "float" => PrimitiveType::Float,
        "double" => PrimitiveType::Double,
        "char" => PrimitiveType::Char,
        "void" => PrimitiveType::Void,
        _ => return None,
    })
}

/// The item tree's form of a type a plugin returned.
pub(super) fn type_ref(ty: &api::Type) -> Result<TypeRef, String> {
    Ok(match ty {
        api::Type::Class {
            name,
            args,
            nullable,
        } => {
            let mut segments: Vec<Name> = name.split('.').map(Name::new).collect();
            let last = segments.pop().unwrap_or_else(|| Name::new(""));
            TypeRef::Named {
                qualifier: segments.into_boxed_slice(),
                name: last,
                type_args: args.iter().map(type_ref).collect::<Result<_, _>>()?,
                qualifier_args: Box::default(),
                nullable: nullability(*nullable),
            }
        }
        api::Type::Primitive(name) => TypeRef::Primitive(
            primitive_of(name).ok_or_else(|| format!("`{name}` names no primitive type"))?,
        ),
        api::Type::Array { element, nullable } => TypeRef::Array {
            nullable: nullability(*nullable),
            element: Box::new(type_ref(element)?),
        },
        api::Type::Wildcard { bound } => TypeRef::Wildcard {
            bound: bound
                .as_ref()
                .map(|(direction, t)| {
                    let direction = match direction {
                        api::WildcardBound::Extends => WildcardBound::Extends,
                        api::WildcardBound::Super => WildcardBound::Super,
                    };
                    Ok::<_, String>((direction, Box::new(type_ref(t)?)))
                })
                .transpose()?,
        },
        api::Type::Intersection(types) => {
            TypeRef::Intersection(types.iter().map(type_ref).collect::<Result<_, _>>()?)
        }
        api::Type::Function { .. } => return Err("function_type output is unsupported".into()),
        api::Type::Other => TypeRef::Error,
    })
}

/// The declaration a plugin names as a cause.
pub(super) struct Cause<'a> {
    pub(super) at: FileAstId,
    /// The record component named, which its record's declaration stands for.
    pub(super) component: Option<u32>,
    pub(super) annotations: &'a [Annotation],
}

/// The declaration `cause` names: a record component or a field of `class`,
/// or the class itself when there is no name.
pub(super) fn cause_of<'a>(
    class: &'a ClassItem,
    cause: Option<&SmolStr>,
) -> Result<Cause<'a>, String> {
    let Some(name) = cause else {
        return Ok(Cause {
            at: class.ast_id,
            component: None,
            annotations: &class.annotations,
        });
    };
    // A component comes first: its field has none of its annotations.
    if let Some((index, component)) = class
        .record_components
        .iter()
        .enumerate()
        .find(|(_, c)| c.name.as_str() == name.as_str())
    {
        return Ok(Cause {
            at: class.ast_id,
            component: Some(index as u32),
            annotations: &component.annotations,
        });
    }
    class
        .members
        .iter()
        .find_map(|m| match m {
            MemberItem::Field(f) if f.name.as_str() == name.as_str() => Some(Cause {
                at: f.ast_id,
                component: None,
                annotations: &f.annotations,
            }),
            _ => None,
        })
        .ok_or_else(|| format!("cause `{name}` names no field of the class"))
}

fn cause_id(class: &ClassItem, cause: Option<&SmolStr>) -> Result<FileAstId, String> {
    cause_of(class, cause).map(|cause| cause.at)
}

fn params(ps: &[api::ParamOut]) -> Result<Box<[ParamItem]>, String> {
    ps.iter()
        .map(|p| {
            Ok(ParamItem {
                name: Name::new(p.name.as_str()),
                type_ref: type_ref(&p.ty)?,
                has_default: false,
                annotations: item_annotations(&p.annotations),
                modifiers: Modifiers::EMPTY,
            })
        })
        .collect()
}

/// The item tree's form of an annotation a plugin hands back: its written
/// name, and its arguments with their captured values and an empty range,
/// because no source holds them (ADR-0688).
fn item_annotation(a: &api::AnnotationDecl) -> Annotation {
    let mut segments: Vec<Name> = a.name.split('.').map(Name::new).collect();
    let name = segments.pop().unwrap_or_else(|| Name::new(""));
    Annotation {
        name,
        qualifier: (!segments.is_empty()).then(|| segments.into_boxed_slice()),
        arguments: a
            .values
            .iter()
            .map(|(key, value)| {
                item_argument((key != "value").then(|| Name::new(key.as_str())), value)
            })
            .collect(),
        use_site: None,
    }
}

fn item_argument(name: Option<Name>, value: &api::AnnotationValue) -> AnnotationArgument {
    let mut arg = AnnotationArgument {
        name,
        class_literal: None,
        enum_constant: None,
        boolean: None,
        number: None,
        string_value: None,
        elements: None,
        annotation: None,
    };
    match value {
        api::AnnotationValue::Bool(b) => arg.boolean = Some(*b),
        api::AnnotationValue::Str(s) => arg.string_value = Some(s.clone()),
        api::AnnotationValue::EnumConstant(c) => arg.enum_constant = Some(Name::new(c.as_str())),
        api::AnnotationValue::Class(api::Type::Class { name, .. }) => {
            arg.class_literal = Some(name.split('.').map(Name::new).collect());
        }
        api::AnnotationValue::List(values) => {
            arg.elements = Some(values.iter().map(|v| item_argument(None, v)).collect());
        }
        api::AnnotationValue::Annotation(a) => arg.annotation = Some(Box::new(item_annotation(a))),
        api::AnnotationValue::Class(_) | api::AnnotationValue::Other => {}
    }
    arg
}

pub(super) fn item_annotations(list: &[api::AnnotationDecl]) -> Box<[Annotation]> {
    list.iter().map(item_annotation).collect()
}

fn flag(set: bool, flag: Modifiers) -> Modifiers {
    if set { flag } else { Modifiers::EMPTY }
}

fn type_params(tps: &[api::TypeParamDecl]) -> Result<Box<[TypeParam]>, String> {
    tps.iter()
        .map(|tp| {
            Ok(TypeParam {
                name: Name::new(tp.name.as_str()),
                bounds: tp.bounds.iter().map(type_ref).collect::<Result<_, _>>()?,
                variance: Variance::Invariant,
                is_reified: false,
                annotations: Box::default(),
            })
        })
        .collect()
}

/// The item-tree member a plugin's `member` becomes, its cause's
/// declaration standing for its own, inside a class of kind `in_kind`, with
/// what it carries besides; a constructor's assignments are the caller's to
/// check.
pub(super) fn member_item(
    owner: &ClassItem,
    member: &Member,
    in_kind: ClassKind,
) -> Result<(MemberItem, MemberExtras), String> {
    let item = match member {
        Member::Property(_) => return Err("property output is unsupported".into()),
        Member::Method(m) => {
            if m.is_abstract && (m.is_final || m.is_static) {
                return Err(format!(
                    "method `{}` is abstract and also final or static",
                    m.name
                ));
            }
            MemberItem::Method(FunctionItem {
                ast_id: cause_id(owner, m.cause.as_ref())?,
                name: Name::new(m.name.as_str()),
                visibility: java_output_visibility(m.access, "method")?,
                modifiers: flag(m.is_static, Modifiers::STATIC)
                    | flag(m.is_final, Modifiers::FINAL)
                    | flag(m.is_abstract, Modifiers::ABSTRACT),
                type_params: type_params(&m.type_params)?,
                params: params(&m.params)?,
                return_type: Some(type_ref(&m.returns)?),
                receiver_type: None,
                context_params: Box::default(),
                annotations: item_annotations(&m.annotations),
                has_body: false,
                has_expression_body: false,
                has_default_value: false,
                throws: Box::default(),
            })
        }
        Member::Constructor(c) => MemberItem::Constructor(ConstructorItem {
            ast_id: cause_id(owner, c.cause.as_ref())?,
            visibility: java_output_visibility(c.access, "constructor")?,
            modifiers: Modifiers::EMPTY,
            type_params: Box::default(),
            params: params(&c.params)?,
            annotations: item_annotations(&c.annotations),
            throws: Box::default(),
        }),
        Member::Field(f) => {
            let field = MemberItem::Field(FieldItem {
                ast_id: cause_id(owner, f.cause.as_ref())?,
                name: Name::new(f.name.as_str()),
                visibility: java_output_visibility(f.access, "field")?,
                modifiers: flag(f.is_static, Modifiers::STATIC)
                    | flag(f.is_final, Modifiers::FINAL),
                type_ref: type_ref(&f.ty)?,
                annotations: item_annotations(&f.annotations),
                // A constant is the field's initializer, as a later plugin
                // reads it.
                has_initializer: f.constant.is_some(),
            });
            let extras = MemberExtras {
                constant: f.constant.as_ref().map(constant),
                ..MemberExtras::default()
            };
            return Ok((field, extras));
        }
        Member::EnumConstant(e) => {
            if in_kind != ClassKind::Enum {
                return Err(format!(
                    "enum constant `{}` is added to a class that isn't an enum",
                    e.name
                ));
            }
            MemberItem::EnumConstant(EnumConstantItem {
                ast_id: cause_id(owner, e.cause.as_ref())?,
                name: Name::new(e.name.as_str()),
                annotations: Box::default(),
                body_members: Box::default(),
                has_body: false,
                deprecated_by_doc: false,
            })
        }
        Member::NestedClass(n) => {
            let kind = match n.kind {
                api::NestedKind::Class => ClassKind::Class,
                api::NestedKind::Interface => ClassKind::Interface,
                api::NestedKind::Enum => ClassKind::Enum,
            };
            if n.is_abstract && n.is_final {
                return Err(format!("nested class `{}` is abstract and final", n.name));
            }
            if kind != ClassKind::Class && (n.superclass.is_some() || n.is_abstract || n.is_final) {
                return Err(format!(
                    "nested {} `{}` can't have a superclass, `abstract` or `final`",
                    class_kind(kind, Modifiers::EMPTY).as_str(),
                    n.name
                ));
            }
            let shell = ClassItem {
                ast_id: cause_id(owner, n.cause.as_ref())?,
                name: Some(Name::new(n.name.as_str())),
                kind,
                visibility: java_output_visibility(n.access, "nested_class")?,
                modifiers: flag(n.is_static, Modifiers::STATIC)
                    | flag(n.is_final, Modifiers::FINAL)
                    | flag(n.is_abstract, Modifiers::ABSTRACT),
                type_params: type_params(&n.type_params)?,
                superclass: n.superclass.as_ref().map(type_ref).transpose()?,
                interfaces: n
                    .interfaces
                    .iter()
                    .map(type_ref)
                    .collect::<Result<_, _>>()?,
                delegates: Box::default(),
                permits: Box::default(),
                record_components: Box::default(),
                members: Box::default(),
                annotations: item_annotations(&n.annotations),
            };
            // A new nested class's members name causes in its owner.
            let (mut members, extras): (Vec<_>, Vec<_>) = n
                .members
                .iter()
                .map(|m| member_item(owner, m, kind))
                .collect::<Result<Vec<_>, _>>()?
                .into_iter()
                .unzip();
            // An enum has the `values()` and `valueOf(String)` every enum
            // has (JLS 8.9.3), as the collector gives a source one.
            if kind == ClassKind::Enum {
                vlie_item_tree::collector::synthesize_enum_members(
                    shell.ast_id,
                    shell.name.as_ref(),
                    &mut members,
                );
            }
            let nested = MemberItem::Nested(Arc::new(ClassItem {
                members: members.into_boxed_slice(),
                ..shell
            }));
            let extras = MemberExtras {
                members: extras,
                ..MemberExtras::default()
            };
            return Ok((nested, extras));
        }
    };
    Ok((item, MemberExtras::default()))
}

/// The value a plugin's field constant gives Java analysis.
fn constant(value: &api::FieldConstant) -> Constant {
    use api::FieldConstant as F;
    match value {
        F::Boolean(v) => Constant::Boolean(*v),
        F::Byte(v) => Constant::Byte(*v),
        F::Short(v) => Constant::Short(*v),
        F::Char(v) => Constant::Char(*v),
        F::Int(v) => Constant::Int(*v),
        F::Long(v) => Constant::Long(*v),
        F::Float(v) => Constant::Float(*v),
        F::Double(v) => Constant::Double(*v),
        F::String(v) => Constant::String(v.clone().into()),
    }
}
