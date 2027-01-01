// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `entry_helpers` in `vlie-infer-kt-plugins`.

use vlie_types::InferTy;

use vlie_infer_ctx::context::InferenceContext;

use crate::flow::infer_pat;

// ── Well-known TypeIds ────────────────────────────────────────────────────

/// The `TypeId` for a well-known `java.lang` type. Resolves through the classpath
/// first so a synthesized literal type (`"a"` → `String`) shares its identity
/// with a *declared* reference to the same type (`String s`), which now resolves
/// to a `DeclOrigin::Bytecode` id when a JDK is on the classpath. Falls back to a
/// stable `DeclOrigin::Error` id when no classpath supplies the type (keeping the
/// JDK-less behavior unchanged).

/// Establish the types of lexical context parameter bindings.
pub fn bind_context_params<'db, Walk: vlie_infer_ctx::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    params: &[(vlie_hir::PatId<'db>, vlie_def::TypeRef)],
    at: Option<rowan::TextSize>,
) {
    for (pat, written) in params {
        let ty = vlie_infer_java_call::resolve::resolve_type_ref_in_body_scope(ctx, written, at);
        infer_pat::<Walk>(ctx, *pat, InferTy::Resolved(ty));
    }
}

