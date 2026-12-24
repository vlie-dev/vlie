// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source-level library signatures. Java callers continue to read the JVM
//! descriptor, including continuation and bridge parameters.

use std::sync::Arc;

use vlie_stubs::kotlin_model::{
    KotlinClassifier, KotlinMemberInfo, KotlinType, KotlinTypeParameter, KotlinTypeProjection,
    KotlinVariance,
};

use crate::item_tree::{Name, Nullability, TypeRef, WildcardBound};

use super::{SupertypeTypeArg, TypeDecl, TypeParamDecl, map_kotlin_variance};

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
                            nullable: vlie_types::Nullability::Unknown,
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

pub(crate) fn declared(ty: &KotlinType) -> TypeRef {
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

/// The type arguments the Kotlin metadata of `stub` gives the supertype its
/// class file names `base`, `count` of them.
pub(super) fn declared_supertype<'a>(
    stub: &'a vlie_stubs::ClassStub,
    base: &str,
    count: usize,
) -> Option<&'a [KotlinTypeProjection]> {
    let platform = vlie_common::TargetPlatform::default();
    stub.kotlin_info
        .as_ref()?
        .supertypes
        .iter()
        .find(|ty| {
            matches!(&ty.classifier, KotlinClassifier::Class(name)
                if name == base || super::jvm_mapped_name(name, platform) == base)
        })
        .map(|ty| ty.arguments.as_slice())
        .filter(|arguments| arguments.len() == count)
}

/// `argument`, read from a class file's signature, with the nullness the
/// Kotlin type `written` states at every depth. A platform type states none.
pub(super) fn state_nullness<'db>(
    argument: SupertypeTypeArg<'db>,
    written: &KotlinTypeProjection,
) -> SupertypeTypeArg<'db> {
    let KotlinTypeProjection::Type { ty, .. } = written else {
        return argument;
    };
    let stated = match argument {
        SupertypeTypeArg::Extends(bound) => {
            return SupertypeTypeArg::Extends(Arc::new(state_nullness(
                Arc::unwrap_or_clone(bound),
                written,
            )));
        }
        SupertypeTypeArg::Super(bound) => {
            return SupertypeTypeArg::Super(Arc::new(state_nullness(
                Arc::unwrap_or_clone(bound),
                written,
            )));
        }
        SupertypeTypeArg::Concrete(class, arguments, enclosing)
            if arguments.len() == ty.arguments.len() =>
        {
            let arguments = arguments
                .iter()
                .zip(&ty.arguments)
                .map(|(argument, written)| state_nullness(argument.clone(), written))
                .collect();
            SupertypeTypeArg::Concrete(class, arguments, enclosing)
        }
        SupertypeTypeArg::Array(element) => match ty.arguments.as_slice() {
            [written] => SupertypeTypeArg::Array(Arc::new(state_nullness(
                Arc::unwrap_or_clone(element),
                written,
            ))),
            _ => SupertypeTypeArg::Array(element),
        },
        other => other,
    };
    if ty.flexible_upper_bound.is_some() {
        return stated;
    }
    stated.stated(ty.nullable)
}

#[cfg(test)]
mod tests {
    use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};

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

    /// A class file writes `Supplier<List<String>>` for the Kotlin supertype
    /// `Supplier<List<String?>>`, and only the metadata has the `?`.
    #[test]
    fn metadata_states_the_nullness_a_class_file_leaves_out() {
        let db = TestDb::new();
        let db = db.db();
        let class = |package: &str, name: &str| {
            let fqn = FqName::new(package.into(), Box::new([name.into()]));
            TypeId::new(db, DeclOrigin::Bytecode, fqn)
        };
        let string = SupertypeTypeArg::Concrete(class("java.lang", "String"), Arc::from([]), None);
        let list = |argument| {
            SupertypeTypeArg::Concrete(class("java.util", "List"), Arc::from([argument]), None)
        };
        let invariant = |ty| KotlinTypeProjection::Type {
            variance: KotlinVariance::Invariant,
            ty,
        };
        let mut nullable = KotlinType::class("kotlin.String");
        nullable.nullable = true;
        let mut written = KotlinType::class("kotlin.collections.List");
        written.arguments = vec![invariant(nullable.clone())];

        assert_eq!(
            state_nullness(list(string.clone()), &invariant(written)),
            list(string.clone().stated(true)).stated(false)
        );
        nullable.flexible_upper_bound = Some(Box::new(nullable.clone()));
        assert_eq!(
            state_nullness(string.clone(), &invariant(nullable)),
            string,
            "a platform type states no nullness"
        );
    }
}
