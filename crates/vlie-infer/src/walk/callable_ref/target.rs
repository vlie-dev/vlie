// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Expected callable target decomposition for Kotlin callable references.

use vlie_salsa::TypeId;
use vlie_types::{InferTy, Type, TypeArg, TypeKind};

use crate::context::{Expected, InferenceContext};

/// Unparameterized reflective or base function interfaces whose arity is not
/// fixed by the interface name.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum BaseReflectionKind {
    /// `kotlin.reflect.KCallable<out R>` — accepts functions, constructors, and properties.
    KCallable,
    /// `kotlin.reflect.KFunction<out R>` — accepts functions and constructors only.
    KFunction,
    /// `kotlin.reflect.KProperty<out V>` — accepts read-only and mutable properties.
    KProperty,
    /// `kotlin.reflect.KMutableProperty<V>` — accepts mutable (`var`) properties only.
    KMutableProperty,
    /// `kotlin.Function<out R>` — accepts functions and constructors only.
    KotlinFunction,
}

/// The kind of callable target a Kotlin context expects.
#[derive(Clone, Debug)]
pub(super) enum TargetKind<'db> {
    /// `TypeKind::Function`, `kotlin.FunctionN`, `SuspendFunctionN`.
    Function,
    /// `kotlin.reflect.KFunctionN` or `KSuspendFunctionN`.
    ReflectionFunction,
    /// `kotlin.reflect.KProperty0`/`1` or `KMutableProperty0`/`1`.
    ReflectionProperty { mutable: bool },
    /// `KCallable`, `KFunction`, `KProperty`, `KMutableProperty`, `kotlin.Function`.
    BaseReflection(BaseReflectionKind),
    /// Kotlin `fun interface` or Java SAM interface.
    Sam(Type<'db>),
    /// Shared input types from competing overloads (`Expected::CallbackInputs`).
    CallbackInputs,
}

impl TargetKind<'_> {
    pub(super) fn is_reflection(&self) -> bool {
        matches!(
            self,
            Self::ReflectionFunction | Self::ReflectionProperty { .. } | Self::BaseReflection(_)
        )
    }
}

/// A decomposed callable target type that guides Kotlin callable-reference
/// resolution.
#[derive(Clone, Debug)]
pub(super) struct ExpectedCallable<'db> {
    /// Expected parameter types, receiver first; `None` for unparameterized
    /// base reflection interfaces (`KCallable<R>`, `KFunction<R>`, etc.).
    pub(super) params: Option<Vec<Type<'db>>>,
    /// Expected return type, when specified by the target.
    pub(super) ret: Option<Type<'db>>,
    /// Whether the target is an extension function type (`A.(B) -> C`).
    pub(super) takes_receiver: bool,
    /// Whether the target is a `suspend` function type.
    pub(super) suspend: bool,
    /// The peeled target type (including variance/projections) when known.
    pub(super) target_ty: Option<Type<'db>>,
    pub(super) kind: TargetKind<'db>,
}

/// Unwrap type aliases up to a fixed depth guard.
pub(in crate::walk) fn peel_alias<'db>(
    db: &'db dyn vlie_salsa::Db,
    mut ty: Type<'db>,
) -> Type<'db> {
    let mut depth = 0u8;
    while let TypeKind::Alias { expansion, .. } = ty.kind(db) {
        if depth >= 16 {
            break;
        }
        depth += 1;
        ty = *expansion;
    }
    ty
}

/// Extract the expected callable signature from `ty`, covering Kotlin function
/// types, `FunctionN`/`SuspendFunctionN`, `KFunctionN`/`KSuspendFunctionN`,
/// `KProperty*`/`KMutableProperty*`, base reflection interfaces, and Kotlin
/// SAM interfaces.
pub(super) fn expected_callable_of<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
) -> Option<ExpectedCallable<'db>> {
    let db = ctx.db;
    let ty = peel_alias(db, ty);
    match ty.kind(db) {
        TypeKind::Function {
            receiver,
            params,
            ret,
            suspend,
        } => Some(ExpectedCallable {
            params: Some(receiver.iter().chain(params.iter()).copied().collect()),
            ret: Some(*ret),
            takes_receiver: receiver.is_some(),
            suspend: *suspend,
            target_ty: Some(ty),
            kind: TargetKind::Function,
        }),
        TypeKind::Applied { base, args, .. } => {
            if let Some(expected) = reflection_or_function_class_target(db, ty, *base, args) {
                return Some(expected);
            }
            let f = super::super::functional::function_type(ty, ctx)?;
            let takes_receiver = f.receiver.is_some();
            let params = f.receiver.into_iter().chain(f.params).collect();
            Some(ExpectedCallable {
                params: Some(params),
                ret: Some(f.ret),
                takes_receiver,
                suspend: f.suspend,
                target_ty: Some(ty),
                kind: TargetKind::Sam(ty),
            })
        }
        _ => None,
    }
}

/// The parameters of the function type `ty`, its receiver first.
pub(in crate::walk) fn function_parameters<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
) -> Option<Vec<Type<'db>>> {
    expected_callable_of(ctx, ty)?.params
}

pub(super) fn current_expected_callable<'db>(
    ctx: &InferenceContext<'db>,
) -> Option<ExpectedCallable<'db>> {
    match ctx.expected() {
        Expected::CallbackInputs(inputs) => Some(ExpectedCallable {
            params: Some(
                inputs
                    .receiver
                    .iter()
                    .chain(inputs.params.iter())
                    .copied()
                    .collect(),
            ),
            ret: None,
            takes_receiver: inputs.receiver.is_some(),
            suspend: inputs.suspend,
            target_ty: None,
            kind: TargetKind::CallbackInputs,
        }),
        Expected::Type(InferTy::Resolved(ty)) => expected_callable_of(ctx, *ty),
        _ => None,
    }
}

fn reflection_or_function_class_target<'db>(
    db: &'db dyn vlie_salsa::Db,
    ty: Type<'db>,
    base: TypeId<'db>,
    args: &[TypeArg<'db>],
) -> Option<ExpectedCallable<'db>> {
    let fqn = base.fqn_ref(db);
    let [name] = &*fqn.class_path else {
        return None;
    };
    let name = name.as_str();
    let arg_ty = |a: &TypeArg<'db>| {
        super::super::call::type_arg_inner(a).unwrap_or_else(|| Type::new_error(db))
    };
    let split_fn_args = |arity: usize| -> Option<(Vec<Type<'db>>, Type<'db>)> {
        if args.len().checked_sub(1) != Some(arity) {
            return None;
        }
        let params = args[..arity].iter().map(arg_ty).collect();
        let ret = arg_ty(&args[arity]);
        Some((params, ret))
    };
    match fqn.package.as_str() {
        "kotlin" | "kotlin.jvm.functions" => {
            if name == "Function" {
                return Some(ExpectedCallable {
                    params: None,
                    ret: args.first().map(arg_ty),
                    takes_receiver: false,
                    suspend: false,
                    target_ty: Some(ty),
                    kind: TargetKind::BaseReflection(BaseReflectionKind::KotlinFunction),
                });
            }
            let arity = name.strip_prefix("Function")?.parse::<usize>().ok()?;
            let (params, ret) = split_fn_args(arity)?;
            Some(ExpectedCallable {
                params: Some(params),
                ret: Some(ret),
                takes_receiver: false,
                suspend: false,
                target_ty: Some(ty),
                kind: TargetKind::Function,
            })
        }
        "kotlin.coroutines" => {
            let arity = name
                .strip_prefix("SuspendFunction")?
                .parse::<usize>()
                .ok()?;
            let (params, ret) = split_fn_args(arity)?;
            Some(ExpectedCallable {
                params: Some(params),
                ret: Some(ret),
                takes_receiver: false,
                suspend: true,
                target_ty: Some(ty),
                kind: TargetKind::Function,
            })
        }
        "kotlin.reflect" => {
            let base_kind = match name {
                "KCallable" => Some(BaseReflectionKind::KCallable),
                "KFunction" => Some(BaseReflectionKind::KFunction),
                "KProperty" => Some(BaseReflectionKind::KProperty),
                "KMutableProperty" => Some(BaseReflectionKind::KMutableProperty),
                _ => None,
            };
            if let Some(base_kind) = base_kind {
                return Some(ExpectedCallable {
                    params: None,
                    ret: args.first().map(arg_ty),
                    takes_receiver: false,
                    suspend: false,
                    target_ty: Some(ty),
                    kind: TargetKind::BaseReflection(base_kind),
                });
            }
            if let Some(arity) = name
                .strip_prefix("KFunction")
                .and_then(|n| n.parse::<usize>().ok())
            {
                let (params, ret) = split_fn_args(arity)?;
                return Some(ExpectedCallable {
                    params: Some(params),
                    ret: Some(ret),
                    takes_receiver: false,
                    suspend: false,
                    target_ty: Some(ty),
                    kind: TargetKind::ReflectionFunction,
                });
            }
            if let Some(arity) = name
                .strip_prefix("KSuspendFunction")
                .and_then(|n| n.parse::<usize>().ok())
            {
                let (params, ret) = split_fn_args(arity)?;
                return Some(ExpectedCallable {
                    params: Some(params),
                    ret: Some(ret),
                    takes_receiver: false,
                    suspend: true,
                    target_ty: Some(ty),
                    kind: TargetKind::ReflectionFunction,
                });
            }
            let (mutable, arity) = match name {
                "KProperty0" => (false, 0),
                "KProperty1" => (false, 1),
                "KMutableProperty0" => (true, 0),
                "KMutableProperty1" => (true, 1),
                _ => return None,
            };
            let (params, ret) = split_fn_args(arity)?;
            Some(ExpectedCallable {
                params: Some(params),
                ret: Some(ret),
                takes_receiver: false,
                suspend: false,
                target_ty: Some(ty),
                kind: TargetKind::ReflectionProperty { mutable },
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_def::ItemLoc;
    use vlie_hir::FunctionLoc;
    use vlie_resolve::import_map::file_import_map;
    use vlie_salsa::{DeclOrigin, FqName, TestDb};
    use vlie_types::Nullability;

    #[test]
    fn expected_callable_of_max_usize_function_arity_does_not_panic() {
        let (mut tdb, sf) = TestDb::single_kotlin("fun m() {}");
        tdb.seal_workspace();
        let db = tdb.db();
        let func = FunctionLoc::of_member(db, sf.file_id(db), ItemLoc::top_level(0), 0);
        let bwsm = vlie_hir::function_body(db, func);
        let fim = file_import_map(db, sf);
        let ctx = InferenceContext::new(db, func, bwsm, fim);

        let max_name = format!("Function{}", usize::MAX);
        for name in ["Function18446744073709551615", max_name.as_str()] {
            let base = TypeId::new(
                db,
                DeclOrigin::Bytecode,
                FqName::from_segments("kotlin", &[name]),
            );
            let empty_ty = Type::new(
                db,
                TypeKind::Applied {
                    base,
                    args: Box::new([]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            assert!(expected_callable_of(&ctx, empty_ty).is_none());

            let one_arg_ty = Type::new(
                db,
                TypeKind::Applied {
                    base,
                    args: Box::new([TypeArg::Invariant(Type::new_unit(db))]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            assert!(expected_callable_of(&ctx, one_arg_ty).is_none());
        }
    }

    #[test]
    fn expected_callable_of_suspend_fun_interface_preserves_suspend() {
        let (mut tdb, sf) = TestDb::single_kotlin(
            "fun interface Runner { suspend fun run(x: Int): String }\n\
             suspend fun work(x: Int): String = \"\"\n\
             fun use() { val r: Runner = ::work }",
        );
        tdb.seal_workspace();
        let db = tdb.db();
        let func = FunctionLoc::of_member(db, sf.file_id(db), ItemLoc::top_level(2), 0);
        let bwsm = vlie_hir::function_body(db, func);
        let fim = file_import_map(db, sf);
        let ctx = InferenceContext::new(db, func, bwsm, fim);

        let runner_tid = vlie_resolve::resolve_type_ref_to_id(
            db,
            ctx.fim(),
            &vlie_def::TypeRef::named([], vlie_def::Name::new("Runner")),
        )
        .expect("Runner should resolve");
        let runner_ty = Type::new(
            db,
            TypeKind::Applied {
                base: runner_tid,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let expected = expected_callable_of(&ctx, runner_ty).expect("Runner is a SAM target");
        assert!(
            expected.suspend,
            "suspend fun interface must preserve suspend: true"
        );
        assert!(!expected.takes_receiver);
        assert!(matches!(expected.kind, TargetKind::Sam(_)));
        assert_eq!(expected.params.as_ref().map(Vec::len), Some(1));

        let diags = crate::type_diagnostics(db, sf);
        assert!(diags.is_empty(), "expected no diagnostics, got {diags:?}");
    }
}
