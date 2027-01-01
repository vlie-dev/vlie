// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Subtyping of Kotlin function types.

use vlie_salsa::Db;
use vlie_type_model::{Type, TypeArg, TypeKind};

pub use vlie_type_views::function_class::{
    class_arguments, function_class, is_kotlin_function_class, is_kotlin_function_type,
    is_kotlin_reflection_callable_class, reflected_function_class, reflected_property_class,
};

/// Extract `(params, ret, suspend)` from a function value type: either a
/// native `TypeKind::Function` (with no extension receiver, or including the
/// receiver as first parameter when `include_receiver` is set) or an applied
/// Kotlin function/reflection class (`kotlin.FunctionN`,
/// `kotlin.jvm.functions.FunctionN`, `kotlin.coroutines.SuspendFunctionN`,
/// `kotlin.reflect.KFunctionN`, `kotlin.reflect.KSuspendFunctionN`).
pub fn function_value_signature<'db>(
    db: &'db dyn Db,
    ty: Type<'db>,
    include_receiver: bool,
) -> Option<(Vec<Type<'db>>, Type<'db>, bool)> {
    match ty.kind(db) {
        TypeKind::Function {
            receiver,
            params,
            ret,
            suspend,
        } => {
            if receiver.is_some() && !include_receiver {
                return None;
            }
            let all_params: Vec<_> = receiver
                .iter()
                .filter(|_| include_receiver)
                .chain(params.iter())
                .copied()
                .collect();
            Some((all_params, *ret, *suspend))
        }
        TypeKind::Applied { base, args, .. } => {
            let fqn = base.fqn_ref(db);
            let [name] = &*fqn.class_path else {
                return None;
            };
            let name = name.as_str();
            let (arity_str, suspend) = match fqn.package.as_str() {
                "kotlin" | "kotlin.jvm.functions" => (name.strip_prefix("Function")?, false),
                "kotlin.coroutines" => (name.strip_prefix("SuspendFunction")?, true),
                "kotlin.reflect" => {
                    if let Some(n) = name.strip_prefix("KFunction") {
                        (n, false)
                    } else {
                        (name.strip_prefix("KSuspendFunction")?, true)
                    }
                }
                _ => return None,
            };
            if arity_str.is_empty() || !arity_str.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let arity: usize = arity_str.parse().ok()?;
            if args.len().checked_sub(1) != Some(arity) {
                return None;
            }
            let arg_ty = |arg: &TypeArg<'db>| match arg {
                TypeArg::Invariant(t) | TypeArg::Covariant(t) | TypeArg::Contravariant(t) => {
                    Some(*t)
                }
                TypeArg::Star => None,
            };
            let params = args[..arity]
                .iter()
                .map(arg_ty)
                .collect::<Option<Vec<_>>>()?;
            let ret = arg_ty(args.last()?)?;
            Some((params, ret, suspend))
        }
        _ => None,
    }
}

/// A Kotlin nominal value can inherit a function class rather than be a
/// FunctionN itself. Read the actual substituted inherited signature for
/// invocation conversions. An unrelated fun interface does not acquire a
/// function value signature simply because it has a single abstract method.
pub fn function_value_signature_in_view<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    mut ty: Type<'db>,
    include_receiver: bool,
) -> Option<(Vec<Type<'db>>, Type<'db>, bool)> {
    let mut unwrap_depth = 0u8;
    while unwrap_depth < 16 {
        match ty.kind(db) {
            TypeKind::Flexible { lower, .. } => ty = *lower,
            _ => break,
        }
        unwrap_depth += 1;
    }
    if let Some(signature) = function_value_signature(db, ty, include_receiver) {
        return Some(signature);
    }
    if !vlie_type_views::kotlin_view::is_kotlin(view) {
        return None;
    }
    let mut pending = vec![ty];
    let mut seen = rustc_hash::FxHashSet::default();
    while let Some(part) = pending.pop() {
        if !seen.insert(part) {
            continue;
        }
        if let Some(signature) = function_value_signature(db, part, include_receiver) {
            return Some(signature);
        }
        match part.kind(db) {
            TypeKind::Flexible { lower, .. } => pending.push(*lower),
            TypeKind::Intersection(parts) => {
                if let Some(signature) = parts
                    .iter()
                    .find_map(|&c| function_value_signature(db, c, include_receiver))
                {
                    return Some(signature);
                }
                for &component in parts.iter().rev() {
                    if !matches!(component.kind(db), TypeKind::Applied { .. }) {
                        pending.push(component);
                    }
                }
                if let Some(signature) =
                    vlie_type_hierarchy::supertypes::parameterized_supertypes(db, view, part)
                        .iter()
                        .find_map(|&supertype| {
                            function_value_signature(db, supertype, include_receiver)
                        })
                {
                    return Some(signature);
                }
            }
            TypeKind::Applied { .. } => {
                if let Some(signature) =
                    vlie_type_hierarchy::supertypes::parameterized_supertypes(db, view, part)
                        .iter()
                        .find_map(|&supertype| {
                            function_value_signature(db, supertype, include_receiver)
                        })
                {
                    return Some(signature);
                }
            }
            TypeKind::TypeParam { owner, index } => {
                if let Some(bounds) = vlie_type_hierarchy::declared_bounds::declared_bound_types(
                    db, view, *owner, *index,
                ) {
                    pending.extend(bounds);
                }
            }
            _ => {}
        }
    }
    None
}

impl<'db> super::SubtypeChecker<'db> {
    /// Whether the function type `sub` is a subtype of the class type `sup`,
    /// as `(Int) -> String` is one of `kotlin.Function<Any>`.
    pub(super) fn check_function_against_class(&mut self, sub: Type<'db>, sup: Type<'db>) -> bool {
        vlie_type_views::kotlin_view::is_kotlin(self.view)
            && function_class(self.db, self.view, sub)
                .is_some_and(|class| self.check_subtype(class, sup))
    }

    /// Whether the class type `sub` is a subtype of the function type `sup`,
    /// as a class that implements `(Int) -> String` is.
    pub(super) fn check_class_against_function(&mut self, sub: Type<'db>, sup: Type<'db>) -> bool {
        vlie_type_views::kotlin_view::is_kotlin(self.view)
            && function_class(self.db, self.view, sup)
                .is_some_and(|class| self.check_subtype(sub, class))
    }

    /// Rule 11: a function type takes its parameters contravariantly and
    /// gives its result covariantly. An extension function type's receiver is
    /// its first parameter.
    pub(super) fn check_function_subtype(
        &mut self,
        sub_kind: &TypeKind<'db>,
        sup_kind: &TypeKind<'db>,
    ) -> bool {
        let (
            TypeKind::Function {
                receiver: sub_receiver,
                params: sub_params,
                ret: sub_ret,
                suspend: sub_suspend,
            },
            TypeKind::Function {
                receiver: sup_receiver,
                params: sup_params,
                ret: sup_ret,
                suspend: sup_suspend,
            },
        ) = (sub_kind, sup_kind)
        else {
            return false;
        };
        let sub_arity = usize::from(sub_receiver.is_some()) + sub_params.len();
        let sup_arity = usize::from(sup_receiver.is_some()) + sup_params.len();
        let sub_params = sub_receiver.iter().chain(sub_params);
        let sup_params = sup_receiver.iter().chain(sup_params);
        sub_suspend == sup_suspend
            && sub_arity == sup_arity
            && sub_params
                .zip(sup_params)
                .all(|(sub, sup)| self.check_subtype(*sup, *sub))
            && self.check_subtype(*sub_ret, *sup_ret)
    }
}
