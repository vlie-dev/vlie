// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a caller needs to instantiate a callee's signature: the names of its
//! type parameters and what a receiver says about them.

use vlie_def::TypeRef;
use vlie_resolve::FileImportMap;
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_types::{Nullability, Type, TypeArg, TypeKind};

use super::declared_signature;
use crate::context::resolve_type_ref_with_type_params;

/// The names of the own type parameters of the method, constructor or
/// Kotlin top-level function at `member_index` of `owner`, in declaration
/// order, or `None` for a member that is none of them.
pub fn method_type_param_names<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<Vec<String>> {
    if let Some(signature) = declared_signature(db, view, owner, member_index) {
        return Some(
            signature
                .type_params
                .into_iter()
                .map(|(name, _)| name)
                .collect(),
        );
    }
    // A member of a source file's facade is the file's item at its index.
    let DeclOrigin::Source(file) = owner.origin(db) else {
        return None;
    };
    if !vlie_def::type_decl_in(db, view, owner).is_kotlin_file_facade(db) {
        return None;
    }
    let tree = vlie_def::declarations_in(db, view, db.lookup_file(file)?);
    let vlie_def::Item::Function(function) = tree.items.get(member_index as usize)? else {
        return None;
    };
    Some(
        function
            .type_params
            .iter()
            .map(|p| p.name.to_string())
            .collect(),
    )
}

/// What a call's receiver type `actual` says about the type parameters
/// `params` of an extension declared on `declared`, one entry per parameter
/// of the member `member` of `owner`: `List<String>` gives `T` of
/// `Iterable<T>.map` the type `String`. `fim` resolves the names `declared`
/// writes.
pub fn receiver_type_arguments<'db>(
    db: &'db dyn Db,
    fim: &FileImportMap<'db>,
    declared: &TypeRef,
    actual: Type<'db>,
    owner: TypeId<'db>,
    member: u32,
    params: &[String],
) -> Vec<Option<Type<'db>>> {
    let mut out = vec![None; params.len()];
    let method_owner = vlie_def::method_type_param_owner(db, fim.file, owner, member, "");
    let names: Vec<(&str, u16)> = params
        .iter()
        .enumerate()
        .map(|(i, name)| (name.as_str(), i as u16))
        .collect();
    let formal = resolve_type_ref_with_type_params(db, fim, declared, &names, method_owner, None);
    let view = vlie_def::ClassViewKey::of_file(db, fim.file);
    let mut pending = vec![(formal, actual)];
    while let Some((formal, actual)) = pending.pop() {
        match formal.kind(db) {
            TypeKind::TypeParam { owner, index } if *owner == method_owner => {
                // `T?` against `String?` gives `T` the type `String`.
                let actual = if formal.nullability(db) == Nullability::Nullable {
                    Type::new(db, actual.kind(db).clone(), Nullability::NotNull)
                } else {
                    actual
                };
                if let Some(slot) = out.get_mut(usize::from(*index)) {
                    slot.get_or_insert(actual);
                }
            }
            TypeKind::Applied { base, args, .. } => {
                let is_base = |ty: &Type<'db>| matches!(ty.kind(db), TypeKind::Applied { base: b, .. } if b == base);
                let found = if is_base(&actual) {
                    Some(actual)
                } else {
                    crate::supertypes::parameterized_supertypes(db, view, actual)
                        .iter()
                        .copied()
                        .find(is_base)
                };
                let Some(TypeKind::Applied {
                    args: actual_args, ..
                }) = found.map(|ty| ty.kind(db))
                else {
                    continue;
                };
                // Reversed, so the first argument binds first.
                pending.extend(
                    args.iter()
                        .zip(actual_args)
                        .rev()
                        .filter_map(|pair| Some((named_type(pair.0)?, named_type(pair.1)?))),
                );
            }
            TypeKind::Array(formal) => {
                if let TypeKind::Array(actual) = actual.kind(db) {
                    pending.push((*formal, *actual));
                }
            }
            _ => {}
        }
    }
    out
}

/// The type a type argument names, `None` for a star or a `super` bound.
fn named_type<'db>(arg: &TypeArg<'db>) -> Option<Type<'db>> {
    match arg {
        TypeArg::Invariant(ty) | TypeArg::Covariant(ty) => Some(*ty),
        TypeArg::Contravariant(_) | TypeArg::Star => None,
    }
}
