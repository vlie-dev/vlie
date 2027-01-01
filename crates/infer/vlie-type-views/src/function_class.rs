// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin function and reflective callable class helpers.

use vlie_salsa::{Db, TypeId};
use vlie_type_model::{Type, TypeArg, TypeKind};

/// The parts of the Kotlin function type `ty` as its class's type arguments,
/// the receiver first and the result last, and whether it is a `suspend` one.
pub fn class_arguments<'db>(db: &'db dyn Db, ty: Type<'db>) -> Option<(Box<[TypeArg<'db>]>, bool)> {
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

/// The class type the Kotlin function type `ty` is, with `ty`'s nullability.
pub fn function_class<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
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
pub fn reflected_function_class<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
) -> Option<Type<'db>> {
    let (args, suspend) = class_arguments(db, ty)?;
    let family = if suspend {
        "KSuspendFunction"
    } else {
        "KFunction"
    };
    let name = format!("{family}{}", args.len() - 1);
    let base = vlie_declaration_index::resolve_type_id_in_view(db, view, "kotlin.reflect", &name)?;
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
pub fn reflected_property_class<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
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
    let base = vlie_declaration_index::resolve_type_id_in_view(db, view, "kotlin.reflect", name)?;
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
        vlie_type_model::Nullability::NotNull,
    ))
}

/// Whether `class` is a Kotlin reflective callable interface (`KFunctionN`,
/// `KSuspendFunctionN`, `KProperty*`, `KMutableProperty*`, `KCallable`,
/// `KFunction`, or `kotlin.Function`) that a callable reference can target
/// even though a lambda cannot.
pub fn is_kotlin_reflection_callable_class(db: &dyn Db, class: TypeId<'_>) -> bool {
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

/// Whether `base` is one of Kotlin's function-type classes, `kotlin.FunctionN`,
/// `kotlin.jvm.functions.FunctionN`, or `kotlin.coroutines.SuspendFunctionN`,
/// which Kotlin reads as the function type `(P1, .., PN) -> R` a lambda has,
/// not as an interface it converts to: a Java signature names them, and a
/// Kotlin lambda passed there types against the function type.
pub fn is_kotlin_function_class(db: &dyn vlie_salsa::Db, base: TypeId<'_>) -> bool {
    let fqn = base.fqn_ref(db);
    let [name] = fqn.class_path.as_ref() else {
        return false;
    };
    let prefix = match fqn.package.as_str() {
        "kotlin" | "kotlin.jvm.functions" => "Function",
        "kotlin.coroutines" => "SuspendFunction",
        _ => return false,
    };
    name.as_str()
        .strip_prefix(prefix)
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether `ty` is a non-nullable Kotlin functional type — either a function
/// type `(P1, ..) -> R` or an explicit `kotlin.FunctionN` /
/// `kotlin.jvm.functions.FunctionN` / `kotlin.coroutines.SuspendFunctionN`
/// class type — which an `inline` function parameter can inline.
pub fn is_kotlin_function_type<'db>(
    db: &'db dyn vlie_salsa::Db,
    ty: vlie_type_model::Type<'db>,
) -> bool {
    if ty.nullability(db) == vlie_type_model::Nullability::Nullable {
        return false;
    }
    match ty.kind(db) {
        vlie_type_model::TypeKind::Function { .. } => true,
        vlie_type_model::TypeKind::Applied { base, .. } => is_kotlin_function_class(db, *base),
        _ => false,
    }
}
