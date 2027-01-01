// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a Java `instanceof` asks of its operand and its release that its
//! syntax doesn't show.

use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::{Body, Expr, ExprId, InferenceResult, TypeRefSource};
use vlie_salsa::Db;
use vlie_type_model::{Type, TypeKind};

use crate::SubtypeChecker;
use crate::castability::{Castability, castability};

/// Whether the operand of the `instanceof` at `test` casts to the tested type,
/// as it has to (JLS 15.20.2). `None` where either type can't be judged.
pub fn tests_castable_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    body: &Body<'db>,
    types: &InferenceResult<'db>,
    test: ExprId<'db>,
) -> Option<bool> {
    let Expr::TypeCheck { expr: operand, .. } = &body.exprs[test] else {
        return None;
    };
    let operand = types.expr_types.get(*operand)?;
    let tested = types.type_ref_resolution(&TypeRefSource::TypeCheck { expr: test })?;
    match castability(db, view, operand, tested) {
        Castability::Never => Some(false),
        Castability::Checked | Castability::Unchecked => Some(true),
        Castability::Unknown => None,
    }
}

/// Whether the type that the `instanceof` at `test` names isn't reifiable
/// (JLS 4.7), which Java allows from release 16. A type that doesn't resolve
/// counts as reifiable.
pub fn tests_non_reifiable_type<'db>(
    db: &'db dyn Db,
    body: &Body<'db>,
    types: &InferenceResult<'db>,
    test: ExprId<'db>,
) -> bool {
    matches!(body.exprs[test], Expr::TypeCheck { .. })
        && types
            .type_ref_resolution(&TypeRefSource::TypeCheck { expr: test })
            .is_some_and(|tested| !tested.is_reifiable(db))
}

/// Whether the `instanceof` at `test` has a type pattern that matches every
/// value of its operand's type but null, which Java allows from release 21.
pub fn tests_unconditional_pattern<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    body: &Body<'db>,
    types: &InferenceResult<'db>,
    test: ExprId<'db>,
) -> bool {
    let Expr::TypeCheck {
        expr: operand,
        binding: Some(binding),
        pattern: None,
        negated: false,
        ..
    } = &body.exprs[test]
    else {
        return false;
    };
    let operand = types
        .expr_types
        .get(*operand)
        .map(|ty| ty.capture_upper_bound(db));
    let Some((operand, pattern)) = operand.zip(types.binding_types.get(*binding).copied()) else {
        return false;
    };
    let reference =
        |ty: Type<'db>| matches!(ty.kind(db), TypeKind::Applied { .. } | TypeKind::Array(_));
    reference(operand)
        && reference(pattern)
        && SubtypeChecker::new(db, view).is_subtype(operand, pattern)
}
