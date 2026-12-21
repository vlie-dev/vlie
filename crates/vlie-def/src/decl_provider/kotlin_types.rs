// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source-level library signatures. Java callers continue to read the JVM
//! descriptor, including continuation and bridge parameters.

use vlie_stubs::kotlin_model::{
    KotlinClassifier, KotlinMemberInfo, KotlinType, KotlinTypeParameter, KotlinTypeProjection,
    KotlinVariance,
};

use crate::item_tree::{Name, Nullability, TypeRef, WildcardBound};

use super::{TypeDecl, TypeParamDecl, map_kotlin_variance};

impl TypeDecl {
    /// The extension receiver in the Kotlin signature, separate from value parameters.
    pub fn kotlin_receiver_type(&self, index: u32) -> Option<TypeRef> {
        let receiver = match self.kotlin_member(index)? {
            KotlinMemberInfo::Function(f) => &f.receiver,
            KotlinMemberInfo::Property(p) => &p.receiver,
            _ => return None,
        };
        receiver.as_ref().map(declared)
    }

    /// Kotlin return or property type before JVM erasure and suspend lowering.
    pub fn kotlin_return_type(&self, index: u32) -> Option<TypeRef> {
        match self.kotlin_member(index)? {
            KotlinMemberInfo::Function(f) => Some(declared(&f.return_type)),
            KotlinMemberInfo::Property(p) => Some(declared(&p.return_type)),
            _ => None,
        }
    }

    /// The value parameters visible to Kotlin argument matching. The receiver
    /// and context parameters are supplied separately by the calling scope.
    pub fn kotlin_value_parameters(&self, index: u32) -> Option<Vec<TypeRef>> {
        let parameters = match self.kotlin_member(index)? {
            KotlinMemberInfo::Function(f) => &f.value_parameters,
            KotlinMemberInfo::Constructor(c) => &c.value_parameters,
            _ => return None,
        };
        Some(
            parameters
                .iter()
                .map(|p| {
                    if let Some(element) = &p.vararg_element_type {
                        TypeRef::Array {
                            element: Box::new(declared(element)),
                        }
                    } else {
                        declared(&p.ty)
                    }
                })
                .collect(),
        )
    }

    /// Type parameters in the callable's Kotlin scope.
    pub fn kotlin_type_parameters(&self, index: u32) -> Option<Vec<TypeParamDecl>> {
        let parameters = match self.kotlin_member(index)? {
            KotlinMemberInfo::Function(f) => &f.type_parameters,
            KotlinMemberInfo::Property(p) => &p.type_parameters,
            _ => return None,
        };
        Some(parameters.iter().map(parameter).collect())
    }
}

pub(super) fn parameter(p: &KotlinTypeParameter) -> TypeParamDecl {
    TypeParamDecl {
        name: Name::new(p.name.clone()),
        bounds: p.upper_bounds.iter().map(declared).collect(),
        variance: map_kotlin_variance(p.variance),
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

pub(super) fn declared(ty: &KotlinType) -> TypeRef {
    let path = match &ty.classifier {
        KotlinClassifier::Class(name)
        | KotlinClassifier::TypeAlias(name)
        | KotlinClassifier::TypeParameter { name, .. } => name.as_str(),
        KotlinClassifier::Unresolved => return TypeRef::Error,
    };
    let nullable = if ty.flexible_upper_bound.is_some() {
        Nullability::Unknown
    } else if ty.nullable {
        Nullability::Nullable
    } else {
        Nullability::NotNull
    };
    let mut args: Vec<_> = ty.arguments.iter().map(argument).collect();
    let mut segments = path.split(['.', '$']);
    let Some(simple) = segments.next_back() else {
        return TypeRef::Error;
    };
    let qualifier: Box<[_]> = segments.map(Name::new).collect();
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
    let is_function = ["kotlin.Function", "kotlin.coroutines.SuspendFunction"]
        .iter()
        .any(|prefix| {
            path.strip_prefix(prefix).is_some_and(|arity| {
                arity
                    .parse::<usize>()
                    .is_ok_and(|n| n.checked_add(1) == Some(args.len()))
            })
        });
    if is_function && let Some(result) = args.pop() {
        let mut values = args.into_iter();
        let receiver = if ty.is_extension_function_type() {
            values.next().map(Box::new)
        } else {
            None
        };
        return TypeRef::Function {
            context: Box::default(),
            receiver,
            params: values.collect(),
            ret: Box::new(result),
            suspend: ty.suspend || simple.starts_with("SuspendFunction"),
            nullable,
        };
    }
    let named = TypeRef::Named {
        qualifier,
        name: Name::new(simple),
        nullable,
        qualifier_args: qualifier_args.into_boxed_slice(),
        type_args: args.into_boxed_slice(),
    };
    if ty.definitely_non_null {
        TypeRef::DefinitelyNonNull(Box::new(named))
    } else {
        named
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_metadata_retains_nullable_arguments() {
        let mut list = KotlinType::class("kotlin.collections.List");
        let mut value = KotlinType::class("kotlin.String");
        value.nullable = true;
        list.arguments.push(KotlinTypeProjection::Type {
            variance: KotlinVariance::Invariant,
            ty: value,
        });
        let TypeRef::Named { type_args, .. } = declared(&list) else {
            panic!("list")
        };
        assert!(matches!(
            type_args[0],
            TypeRef::Named {
                nullable: Nullability::Nullable,
                ..
            }
        ));
    }
}
