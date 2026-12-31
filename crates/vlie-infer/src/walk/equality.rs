// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What Kotlin's `==` and `===` tell about the types of two equal operands.
//!
//! Two values that are one object, or that the `equals` of `Any` calls equal,
//! have each other's type. Whether `==` calls that `equals` depends on the
//! left operand, which it is called on.

use vlie_common::{KotlincChange, Language};
use vlie_def::{DeclKind, MemberDeclKind, Modifiers};
use vlie_hir::ExprId;
use vlie_salsa::{TypeId, WellKnownType};
use vlie_types::{InferTy, Nullability, Type, TypeKind};

use super::receivers::member_classes;
use super::resolve::is_final_class;
use crate::context::InferenceContext;
use crate::refinements::{
    NarrowingVec, checker_for, collect_assigned_targets, excludes_null,
    is_non_null_equality_literal, type_facts,
};
use crate::subtype_checker::redeclares_object_method;

/// Which comparison Kotlin code writes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Equality {
    /// `==`, `!=` and a condition of a `when` with a subject, which call
    /// `equals`.
    Structural,
    /// `===` and `!==`, which compare the objects.
    Identity,
}

/// The facts that hold where `lhs` and `rhs` compared equal and each has the
/// type of the other: those about `lhs`, and those about `rhs`. A comparison
/// with `null` gives other facts (`null_comparison_subject`).
pub(crate) fn equal_type_facts<'db>(
    ctx: &InferenceContext<'db>,
    lhs: ExprId<'db>,
    rhs: ExprId<'db>,
    equality: Equality,
) -> (NarrowingVec<'db>, NarrowingVec<'db>) {
    let none = || (Vec::new(), Vec::new());
    // A literal on the right tells nothing but that the value isn't null.
    if ctx.fim().language == Language::Java || is_non_null_equality_literal(ctx, rhs) {
        return none();
    }
    let known = |operand| {
        ctx.table
            .peek_resolved(&ctx.expr_ty(operand), ctx.db)
            .filter(|ty| {
                !crate::infer::contains_unresolved_type(ctx.db, *ty) && !ty.has_infer_var(ctx.db)
            })
    };
    let (Some(left), Some(right)) = (known(lhs), known(rhs)) else {
        return none();
    };
    let nullable = |ty: Type<'db>| ty.nullability(ctx.db) == Nullability::Nullable;
    if nullable(left) && nullable(right) {
        return none();
    }
    let identity = equality == Equality::Identity && !is_non_null_equality_literal(ctx, lhs);
    if !identity && !compares_by_identity(ctx, left) {
        return none();
    }
    // Both operands have types in this body, including its rigid type
    // parameters. Only a genuine subtype relation makes a fact redundant.
    let adds = |own: Type<'db>, other: Type<'db>| {
        (excludes_null(ctx.db, ctx.view, other) && !excludes_null(ctx.db, ctx.view, own))
            || !checker_for(ctx.db, ctx.view, [own, other]).is_subtype(own, other)
    };
    let (mut of_left, mut of_right) = none();
    let right_for_left = if excludes_null(ctx.db, ctx.view, left) {
        crate::kotlin_view::non_null(ctx.db, ctx.view, right)
    } else {
        right
    };
    let left_for_right = if excludes_null(ctx.db, ctx.view, right) {
        crate::kotlin_view::non_null(ctx.db, ctx.view, left)
    } else {
        left
    };
    if adds(left, right_for_left) {
        // The right operand can assign the place the left one read.
        let written = collect_assigned_targets(ctx, rhs);
        of_left.extend(
            type_facts(ctx, lhs, right_for_left)
                .into_iter()
                .filter(|(target, _)| !written.iter().any(|w| target.is_within(w))),
        );
    }
    if adds(right, left_for_right) {
        of_right = type_facts(ctx, rhs, left_for_right);
    }
    (of_left, of_right)
}

/// Whether the `equals` of a value of type `ty` accepts no value of another
/// class: it is that of `Any`, of an enum or of `String`. One of the classes
/// that `ty` is, or that bound it, is enough.
fn compares_by_identity<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    if matches!(ty.kind(ctx.db), TypeKind::TypeParam { .. })
        && !ctx.kotlinc_has(KotlincChange::TypeParameterEquality)
    {
        return true;
    }
    member_classes(ctx, ty)
        .into_iter()
        .any(|class| class_compares_by_identity(ctx, class))
}

fn class_compares_by_identity<'db>(ctx: &InferenceContext<'db>, class: Type<'db>) -> bool {
    let db = ctx.db;
    if super::operator_call::is_string(db, class) {
        return true;
    }
    let TypeKind::Applied { base, .. } = class.kind(db) else {
        return false;
    };
    if super::operator_call::number(db, &InferTy::Resolved(class)).is_some()
        || !crate::supertypes::hierarchy_resolved(db, ctx.view, class)
    {
        return false;
    }
    let decl = ctx.type_decl(*base);
    // `Enum` declares a final `equals`, which compares by identity.
    if decl.kind(db) == DeclKind::Enum {
        return !decl.modifiers(db).contains(Modifiers::EXPECT);
    }
    if !is_final_class(ctx, *base) {
        return false;
    }
    let supertypes = crate::supertypes::parameterized_supertypes(db, ctx.view, class);
    std::iter::once(&class)
        .chain(supertypes.iter())
        .all(|ty| match ty.kind(db) {
            TypeKind::Applied { base, .. } => {
                base.is(db, WellKnownType::KotlinAny)
                    || base.is(db, WellKnownType::JavaLangObject)
                    || !declares_equality(ctx, *base)
            }
            _ => false,
        })
}

/// Whether `class` has an `equals` of its own that overrides that of `Any`,
/// written or generated, or is an `expect` class, whose actual one may.
fn declares_equality<'db>(ctx: &InferenceContext<'db>, class: TypeId<'db>) -> bool {
    let db = ctx.db;
    let decl = ctx.type_decl(class);
    let kind = decl.kind(db);
    if kind.is_interface_like() {
        return false;
    }
    let modifiers = decl.modifiers(db);
    [
        Modifiers::DATA,
        Modifiers::VALUE,
        Modifiers::INLINE,
        Modifiers::EXPECT,
    ]
    .into_iter()
    .any(|modifier| modifiers.contains(modifier))
        || matches!(kind, DeclKind::Record | DeclKind::ValueClass)
        || decl.members(db).iter().any(|member| {
            member.name.as_str() == "equals"
                && !member.modifiers.contains(Modifiers::STATIC)
                && matches!(
                    member.kind,
                    MemberDeclKind::Method {
                        receiver_type_index: None,
                        ..
                    }
                )
                && redeclares_object_method(db, ctx.view, class, "equals", member.member_index)
        })
}

#[cfg(test)]
mod tests {
    use vlie_common::DiagnosticKind;
    use vlie_hir::{Expr, FunctionLoc};
    use vlie_salsa::TestDb;
    use vlie_types::Nullability;

    #[test]
    fn nullable_string_equal_to_non_null_any_narrows_any_to_non_null_string() {
        let mut fixture = TestDb::new();
        let (_, file) = fixture.add_kotlin(
            "fun takeString(s: String) {}\n\
             fun f(sNullable: String?, aAny: Any) {\n\
                 if (sNullable == aAny) {\n\
                     takeString(aAny)\n\
                 }\n\
             }\n",
        );
        fixture.seal_workspace();
        let db = fixture.db();
        let func = FunctionLoc::of_member(db, file, vlie_def::ItemLoc::top_level(1), 0);
        let bwsm = vlie_hir::function_body(db, func);
        let result = crate::inference_cyclic(db, func);

        assert!(
            !result.diagnostics.iter().any(|d| matches!(
                d.kind,
                DiagnosticKind::KNullabilityMismatch | DiagnosticKind::KTypeMismatch
            )),
            "expected `sNullable == aAny` to narrow `aAny` to non-null `String`, got: {:?}",
            result.diagnostics
        );
        let arg = bwsm
            .body
            .exprs
            .iter()
            .find_map(|(_, e)| match e {
                Expr::Call {
                    method_name, args, ..
                } if method_name.as_str() == "takeString" => args.first().copied(),
                _ => None,
            })
            .expect("argument to takeString");
        let arg_ty = result.expr_types.get(arg).expect("inferred argument type");
        assert_eq!(arg_ty.nullability(db), Nullability::NotNull);
        assert_eq!(crate::TypePrinter::new(db).display_type(arg_ty), "String");
    }
}
