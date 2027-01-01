// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `entry_helpers` in `vlie-infer-flow`.

use vlie_types::InferTy;

use vlie_infer_ctx::context::{Expected, InferenceContext};


// ── Well-known TypeIds ────────────────────────────────────────────────────

/// The `TypeId` for a well-known `java.lang` type. Resolves through the classpath
/// first so a synthesized literal type (`"a"` → `String`) shares its identity
/// with a *declared* reference to the same type (`String s`), which now resolves
/// to a `DeclOrigin::Bytecode` id when a JDK is on the classpath. Falls back to a
/// stable `DeclOrigin::Error` id when no classpath supplies the type (keeping the
/// JDK-less behavior unchanged).

/// Type the default value `default` of the parameter `pat` against the
/// parameter's type, as a local's initializer is typed against the local's.
pub fn infer_param_default<'db, Walk: vlie_infer_ctx::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    pat: vlie_hir::PatId<'db>,
    default: vlie_hir::ExprId<'db>,
) {
    let declared = match &ctx.bwsm.body.pats[pat] {
        vlie_hir::Pat::Bind { binding, .. } => ctx.binding_types.get(binding).cloned(),
        _ => None,
    };
    ctx.push_expected(Expected::of_argument(declared.clone()));
    let value_ty = Walk::infer_expr(ctx, default);
    ctx.pop_expected();
    if let Some(InferTy::Resolved(declared)) = declared {
        crate::property::check_value(ctx, declared, default, value_ty);
    }
}

