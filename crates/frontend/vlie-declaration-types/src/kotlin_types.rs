// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source-level declaration types decoded from Kotlin metadata.

use crate::TypeParamDecl;
use crate::bytecode_mapping::map_kotlin_variance;
use vlie_binary_declarations::kotlin_model::{
    KotlinAnnotationValue, KotlinClassifier, KotlinType, KotlinTypeParameter, KotlinTypeProjection,
    KotlinVariance,
};
use vlie_item_tree::item_tree::{Name, Nullability, TypeRef, WildcardBound};

/// What Kotlin metadata declares a class-file member to be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KotlinDeclaration {
    /// The name Kotlin code calls the member by.
    pub name: Name,
    /// Whether no subclass can override the member.
    pub is_final: bool,
    /// Whether the member has no implementation.
    pub is_abstract: bool,
}

/// How metadata reads a class-file member.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KotlinMemberDeclaration {
    /// A function or property the class declares.
    Declared(KotlinDeclaration),
    /// An accessor, a `$default` bridge, a constructor or a member the
    /// compiler added.
    Generated,
}

pub fn parameter(p: &KotlinTypeParameter) -> TypeParamDecl {
    TypeParamDecl {
        name: Name::new(p.name.clone()),
        bounds: p.upper_bounds.iter().map(declared).collect(),
        variance: map_kotlin_variance(p.variance),
        is_reified: p.reified,
        is_only_input_types: p
            .annotations
            .iter()
            .any(|a| a.class == "kotlin.internal.OnlyInputTypes"),
    }
}

fn argument(arg: &KotlinTypeProjection) -> TypeRef {
    let KotlinTypeProjection::Type { variance, ty } = arg else {
        return TypeRef::Wildcard { bound: None };
    };
    let ty = declared(ty);
    let kind = match variance {
        KotlinVariance::Invariant => return ty,
        KotlinVariance::In => WildcardBound::Super,
        KotlinVariance::Out => WildcardBound::Extends,
    };
    TypeRef::Wildcard {
        bound: Some((kind, Box::new(ty))),
    }
}

/// The type a star projection leaves at a part of a function type. Nothing can
/// be passed for a parameter, and the result can be anything, as kotlinc reads
/// `Function1<*, *>`.
pub fn starred_function_part(is_result: bool) -> TypeRef {
    let (name, nullable) = if is_result {
        ("Any", Nullability::Nullable)
    } else {
        ("Nothing", Nullability::NotNull)
    };
    TypeRef::Named {
        qualifier: Box::new([Name::new("kotlin")]),
        name: Name::new(name),
        type_args: Box::default(),
        qualifier_args: Box::default(),
        nullable,
    }
}

fn context_param_count(ty: &KotlinType) -> usize {
    ty.annotations
        .iter()
        .find(|ann| ann.class == "kotlin.ContextFunctionTypeParams")
        .and_then(|ann| {
            ann.arguments
                .iter()
                .find(|(name, _)| name == "count")
                .or_else(|| ann.arguments.first())
        })
        .and_then(|(_, val)| match val {
            KotlinAnnotationValue::Int(n) => usize::try_from(*n).ok(),
            _ => None,
        })
        .unwrap_or(0)
}

/// Decoded structural parts of a Kotlin metadata function type
/// (`context(...) Receiver.(Params) -> Ret`), parameterized over the caller's
/// lowered argument representation.
pub struct DecodedFunctionType<T> {
    pub context: Vec<T>,
    pub receiver: Option<T>,
    pub params: Vec<T>,
    pub ret: T,
    pub suspend: bool,
}

pub fn is_suspend_function_type(ty: &KotlinType) -> bool {
    ty.suspend
        || ty
            .class_name()
            .is_some_and(|name| name.starts_with("kotlin.coroutines.SuspendFunction"))
}

/// Splits a Kotlin metadata function type's lowered arguments (`values`, ordered
/// `[context..., receiver?, params..., ret]`) into context parameters,
/// optional extension receiver, value parameters, return type, and suspend
/// flag. Returns `None` when `values` is empty.
pub fn decode_function_type_parts<T>(
    ty: &KotlinType,
    mut values: Vec<T>,
) -> Option<DecodedFunctionType<T>> {
    let ret = values.pop()?;
    let ctx_count = context_param_count(ty).min(values.len());
    let context: Vec<T> = values.drain(..ctx_count).collect();
    let mut values = values.into_iter();
    let receiver = if ty.is_extension_function_type() {
        values.next()
    } else {
        None
    };
    let params: Vec<T> = values.collect();
    Some(DecodedFunctionType {
        context,
        receiver,
        params,
        ret,
        suspend: is_suspend_function_type(ty),
    })
}

/// Decodes a raw Kotlin metadata `ClassId` (such as `"p/Outer$1.Inner$2"` or
/// `".Local$1"`) into `(package_segments, class_segments)`, preserving literal
/// `$` characters inside class names while splitting packages on `/` and nested
/// classes on `.`. Returns `None` when no class segment exists.
pub fn decode_raw_class_id(raw: &str) -> Option<(Vec<&str>, Vec<&str>)> {
    let raw = raw.strip_prefix('.').unwrap_or(raw);
    let (pkg, classes) = match raw.rsplit_once('/') {
        Some((pkg, classes)) => (pkg, classes),
        None => ("", raw),
    };
    let class_segments: Vec<&str> = classes.split('.').filter(|s| !s.is_empty()).collect();
    if class_segments.is_empty() {
        return None;
    }
    let pkg_segments: Vec<&str> = pkg.split('/').filter(|s| !s.is_empty()).collect();
    Some((pkg_segments, class_segments))
}

/// Converts a decoded Kotlin metadata type to its source-level declaration type.
pub fn declared(ty: &KotlinType) -> TypeRef {
    let nullable = if ty.flexible_upper_bound.is_some() {
        Nullability::Unknown
    } else if ty.nullable {
        Nullability::Nullable
    } else {
        Nullability::NotNull
    };
    let (qualifier, simple): (Box<[Name]>, &str) = match &ty.classifier {
        KotlinClassifier::TypeParameter { name, .. } => (Box::default(), name.as_str()),
        KotlinClassifier::Class(path) | KotlinClassifier::TypeAlias(path) => {
            if let Some(raw) = ty.raw_class_id() {
                let Some((pkg_segments, mut class_segments)) = decode_raw_class_id(raw) else {
                    return TypeRef::Error;
                };
                let Some(simple) = class_segments.pop() else {
                    return TypeRef::Error;
                };
                let qualifier: Box<[Name]> = pkg_segments
                    .into_iter()
                    .chain(class_segments)
                    .map(Name::new)
                    .collect();
                (qualifier, simple)
            } else {
                crate::bytecode_mapping::split_stub_type_path(path)
            }
        }
        KotlinClassifier::Unresolved => return TypeRef::Error,
    };
    if simple.is_empty() {
        return TypeRef::Error;
    }
    let mut qualifier_args = Vec::new();
    if ty.outer.is_some() {
        qualifier_args.resize_with(qualifier.len(), Box::default);
        let mut outer = ty.outer.as_deref();
        for slot in qualifier_args.iter_mut().rev() {
            let Some(parent) = outer else { break };
            *slot = parent.arguments.iter().map(argument).collect();
            outer = parent.outer.as_deref();
        }
    }
    if ty.is_function_type() {
        let written = ty.function_arguments();
        let values: Vec<_> = written
            .iter()
            .enumerate()
            .map(|(index, arg)| match arg {
                KotlinTypeProjection::Type { ty, .. } => declared(ty),
                KotlinTypeProjection::Star => starred_function_part(index + 1 == written.len()),
            })
            .collect();
        let Some(decoded) = decode_function_type_parts(ty, values) else {
            return TypeRef::Error;
        };
        return TypeRef::Function {
            context: decoded.context.into_boxed_slice(),
            receiver: decoded.receiver.map(Box::new),
            params: decoded.params.into_boxed_slice(),
            ret: Box::new(decoded.ret),
            suspend: decoded.suspend,
            nullable,
        };
    }
    let named = TypeRef::Named {
        qualifier,
        name: Name::new(simple),
        nullable,
        qualifier_args: qualifier_args.into_boxed_slice(),
        type_args: ty.arguments.iter().map(argument).collect(),
    };
    if ty.definitely_non_null {
        TypeRef::DefinitelyNonNull(Box::new(named))
    } else {
        named
    }
}
