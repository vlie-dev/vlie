// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Subtyping of function types.
//!
//! A Kotlin function type is a class type: `A.(B) -> C` and `(A, B) -> C` are
//! both `kotlin.Function2<A, B, C>`, and a `suspend` one a
//! `SuspendFunctionN`. [`TypeKind::Function`] keeps the way the type was
//! written, so the rules here read one form as the other. A Java body's
//! function type is that of a lambda or method reference, which converts to
//! a functional interface and is a subtype of none (JLS 15.27.3).

use vlie_salsa::Db;
use vlie_salsa::TypeId;
use vlie_types::{Type, TypeArg, TypeKind};

/// The parts of the Kotlin function type `ty` as its class's type arguments,
/// the receiver first and the result last, and whether it is a `suspend` one.
fn class_arguments<'db>(db: &'db dyn Db, ty: Type<'db>) -> Option<(Box<[TypeArg<'db>]>, bool)> {
    let TypeKind::Function {
        receiver,
        params,
        ret,
        suspend,
    } = ty.kind(db)
    else {
        return None;
    };
    let args = receiver
        .iter()
        .chain(params)
        .chain([ret])
        .map(|part| TypeArg::Invariant(*part))
        .collect();
    Some((args, *suspend))
}

/// Extract `(params, ret, suspend)` from a function value type: either a
/// native `TypeKind::Function` (with no extension receiver, or including the
/// receiver as first parameter when `include_receiver` is set) or an applied
/// Kotlin function/reflection class (`kotlin.FunctionN`,
/// `kotlin.jvm.functions.FunctionN`, `kotlin.coroutines.SuspendFunctionN`,
/// `kotlin.reflect.KFunctionN`, `kotlin.reflect.KSuspendFunctionN`).
pub(crate) fn function_value_signature<'db>(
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
pub(crate) fn function_value_signature_in_view<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    mut ty: Type<'db>,
    include_receiver: bool,
) -> Option<(Vec<Type<'db>>, Type<'db>, bool)> {
    let mut unwrap_depth = 0u8;
    while unwrap_depth < 16 {
        match ty.kind(db) {
            TypeKind::Alias { expansion, .. } => ty = *expansion,
            TypeKind::Flexible { lower, .. } => ty = *lower,
            _ => break,
        }
        unwrap_depth += 1;
    }
    if let Some(signature) = function_value_signature(db, ty, include_receiver) {
        return Some(signature);
    }
    if !crate::kotlin_view::is_kotlin(view) {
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
            TypeKind::Alias { expansion, .. } => pending.push(*expansion),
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
                if let Some(signature) = crate::parameterized_supertypes(db, view, part)
                    .iter()
                    .find_map(|&supertype| {
                        function_value_signature(db, supertype, include_receiver)
                    })
                {
                    return Some(signature);
                }
            }
            TypeKind::Applied { .. } => {
                if let Some(signature) = crate::parameterized_supertypes(db, view, part)
                    .iter()
                    .find_map(|&supertype| {
                        function_value_signature(db, supertype, include_receiver)
                    })
                {
                    return Some(signature);
                }
            }
            TypeKind::TypeParam { owner, index } => {
                if let Some(bounds) =
                    crate::declared_bounds::declared_bound_types(db, view, *owner, *index)
                {
                    pending.extend(bounds);
                }
            }
            _ => {}
        }
    }
    None
}

/// The class type the Kotlin function type `ty` is, with `ty`'s nullability.
pub(crate) fn function_class<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    ty: Type<'db>,
) -> Option<Type<'db>> {
    let (args, suspend) = class_arguments(db, ty)?;
    let family = if suspend {
        "SuspendFunction"
    } else {
        "Function"
    };
    let name = format!("{family}{}", args.len() - 1);
    let class = crate::kotlin_view::kotlin_class(db, view, &name, args)?;
    Some(Type::new(db, class.kind(db).clone(), ty.nullability(db)))
}

/// The type of a callable reference that gives the Kotlin function type
/// `ty`: `kotlin.reflect.KFunction1<Int, String>` for `(Int) -> String`.
pub(crate) fn reflected_function_class<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    ty: Type<'db>,
) -> Option<Type<'db>> {
    let (args, suspend) = class_arguments(db, ty)?;
    let family = if suspend {
        "KSuspendFunction"
    } else {
        "KFunction"
    };
    let name = format!("{family}{}", args.len() - 1);
    let base = vlie_def::resolve_type_id_in_view(db, view, "kotlin.reflect", &name)?;
    let kind = TypeKind::Applied {
        base,
        args,
        outer: None,
    };
    Some(Type::new(db, kind, ty.nullability(db)))
}

/// The Kotlin reflective property class for a property reference:
/// `KProperty0<V>` / `KMutableProperty0<V>` when bound, or
/// `KProperty1<T, V>` / `KMutableProperty1<T, V>` when unbound.
pub(crate) fn reflected_property_class<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    receiver: Option<Type<'db>>,
    value: Type<'db>,
    mutable: bool,
) -> Option<Type<'db>> {
    let name = match (mutable, receiver.is_some()) {
        (true, true) => "KMutableProperty1",
        (true, false) => "KMutableProperty0",
        (false, true) => "KProperty1",
        (false, false) => "KProperty0",
    };
    let base = vlie_def::resolve_type_id_in_view(db, view, "kotlin.reflect", name)?;
    let args: Box<[TypeArg<'db>]> = receiver
        .into_iter()
        .chain([value])
        .map(TypeArg::Invariant)
        .collect();
    Some(Type::new(
        db,
        TypeKind::Applied {
            base,
            args,
            outer: None,
        },
        vlie_types::Nullability::NotNull,
    ))
}

/// Whether `class` is a Kotlin reflective callable interface (`KFunctionN`,
/// `KSuspendFunctionN`, `KProperty*`, `KMutableProperty*`, `KCallable`,
/// `KFunction`, or `kotlin.Function`) that a callable reference can target
/// even though a lambda cannot.
pub(crate) fn is_kotlin_reflection_callable_class(db: &dyn Db, class: TypeId<'_>) -> bool {
    let fqn = class.fqn_ref(db);
    let [name] = &*fqn.class_path else {
        return false;
    };
    let name = name.as_str();
    match fqn.package.as_str() {
        "kotlin" => name == "Function",
        "kotlin.reflect" => {
            matches!(
                name,
                "KCallable"
                    | "KFunction"
                    | "KProperty"
                    | "KMutableProperty"
                    | "KProperty0"
                    | "KProperty1"
                    | "KProperty2"
                    | "KMutableProperty0"
                    | "KMutableProperty1"
                    | "KMutableProperty2"
            ) || name
                .strip_prefix("KFunction")
                .or_else(|| name.strip_prefix("KSuspendFunction"))
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        }
        _ => false,
    }
}

impl<'db> super::SubtypeChecker<'db> {
    /// Whether the function type `sub` is a subtype of the class type `sup`,
    /// as `(Int) -> String` is one of `kotlin.Function<Any>`.
    pub(super) fn check_function_against_class(&mut self, sub: Type<'db>, sup: Type<'db>) -> bool {
        crate::kotlin_view::is_kotlin(self.view)
            && function_class(self.db, self.view, sub)
                .is_some_and(|class| self.check_subtype(class, sup))
    }

    /// Whether the class type `sub` is a subtype of the function type `sup`,
    /// as a class that implements `(Int) -> String` is.
    pub(super) fn check_class_against_function(&mut self, sub: Type<'db>, sup: Type<'db>) -> bool {
        crate::kotlin_view::is_kotlin(self.view)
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

#[cfg(test)]
mod tests {
    use vlie_def::ClassViewKey;
    use vlie_salsa::TestDb;
    use vlie_types::{Nullability, PrimitiveType};

    use super::*;
    use crate::SubtypeChecker;

    fn function<'db>(
        db: &'db dyn Db,
        receiver: Option<Type<'db>>,
        params: &[Type<'db>],
        ret: Type<'db>,
    ) -> Type<'db> {
        Type::new(
            db,
            TypeKind::Function {
                receiver,
                params: params.into(),
                ret,
                suspend: false,
            },
            Nullability::NotNull,
        )
    }

    fn with_suspend<'db>(db: &'db dyn Db, ty: Type<'db>, flag: bool) -> Type<'db> {
        let mut kind = ty.kind(db).clone();
        if let TypeKind::Function { suspend, .. } = &mut kind {
            *suspend = flag;
        }
        Type::new(db, kind, ty.nullability(db))
    }

    /// The receiver lines up with the first parameter, in both directions,
    /// with and without `suspend`, and no other parameter.
    #[test]
    fn a_receiver_is_the_first_parameter() {
        let db = TestDb::new();
        let db = db.db();
        let view = ClassViewKey::POOL;
        let [int, long, char] = [PrimitiveType::Int, PrimitiveType::Long, PrimitiveType::Char]
            .map(|p| crate::kotlin_view::value_type(db, view, p));
        let mut checker = SubtypeChecker::new(db, view);
        for suspend in [false, true] {
            let flagged = |ty| with_suspend(db, ty, suspend);
            let extension = flagged(function(db, Some(int), &[long], char));
            let plain = flagged(function(db, None, &[int, long], char));
            let swapped = flagged(function(db, None, &[long, int], char));
            assert!(checker.is_subtype(extension, plain));
            assert!(checker.is_subtype(plain, extension));
            assert!(!checker.is_subtype(extension, swapped));
            assert!(!checker.is_subtype(swapped, extension));
        }
    }

    /// `A.(B) -> C`, `(A, B) -> C` and `Function2<A, B, C>` are one type.
    #[test]
    fn a_function_type_is_its_class() {
        let db = TestDb::new();
        let db = db.db();
        let view = ClassViewKey::POOL;
        let [int, long, char] = [PrimitiveType::Int, PrimitiveType::Long, PrimitiveType::Char]
            .map(|p| crate::kotlin_view::value_type(db, view, p));
        let extension = function(db, Some(int), &[long], char);
        let plain = function(db, None, &[int, long], char);
        let class = function_class(db, view, plain).expect("Function2 is built in");
        let mut checker = SubtypeChecker::new(db, view);
        for (a, b) in [(extension, plain), (plain, class), (extension, class)] {
            assert!(checker.is_subtype(a, b));
            assert!(checker.is_subtype(b, a));
        }
        let other = function(db, None, &[int], char);
        assert!(!checker.is_subtype(other, class));
        assert!(!checker.is_assignable(other, class));
    }

    #[test]
    fn function_value_signature_rejects_malformed_and_overflowing_arities() {
        let db = TestDb::new();
        let db = db.db();
        let view = ClassViewKey::POOL;
        let int = crate::kotlin_view::value_type(db, view, PrimitiveType::Int);
        for (name, args) in [
            ("Function18446744073709551615", vec![]),
            (
                "Function18446744073709551615",
                vec![TypeArg::Invariant(int)],
            ),
            ("Function99", vec![TypeArg::Invariant(int)]),
            ("Function0", vec![]),
            (
                "Function+1",
                vec![TypeArg::Invariant(int), TypeArg::Invariant(int)],
            ),
        ] {
            let tid = vlie_salsa::TypeId::new(
                db,
                vlie_salsa::DeclOrigin::Bytecode,
                vlie_salsa::FqName::from_segments("kotlin", &[name]),
            );
            let ty = Type::new(
                db,
                TypeKind::Applied {
                    base: tid,
                    args: args.into_boxed_slice(),
                    outer: None,
                },
                Nullability::NotNull,
            );
            assert!(
                function_value_signature(db, ty, true).is_none(),
                "malformed {name} must return None without panicking"
            );
        }
    }

    #[test]
    fn function_value_signature_in_view_unwraps_alias_flexible_and_intersection() {
        let db = TestDb::new();
        let db = db.db();
        let view = ClassViewKey::POOL;
        let int = crate::kotlin_view::value_type(db, view, PrimitiveType::Int);
        let string = crate::kotlin_view::builtin(db, view, "String");
        let fn_ty = function(db, None, &[int], string);
        let alias = Type::new(
            db,
            TypeKind::Alias {
                alias_id: vlie_salsa::TypeId::new(
                    db,
                    vlie_salsa::DeclOrigin::Error,
                    vlie_salsa::FqName::from_segments("p", &["FnAlias"]),
                ),
                expansion: fn_ty,
            },
            Nullability::NotNull,
        );
        let flex = Type::new(
            db,
            TypeKind::Flexible {
                lower: fn_ty,
                upper: Type::new(db, fn_ty.kind(db).clone(), Nullability::Nullable),
            },
            Nullability::NotNull,
        );
        let inter = Type::new(
            db,
            TypeKind::Intersection(Box::new([string, alias])),
            Nullability::NotNull,
        );
        for candidate in [alias, flex, inter] {
            let sig = function_value_signature_in_view(db, view, candidate, true);
            assert_eq!(sig, Some((vec![int], string, false)), "{candidate:?}");
        }
    }
}
