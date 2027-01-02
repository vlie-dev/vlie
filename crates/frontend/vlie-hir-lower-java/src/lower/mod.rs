// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java lowering modules and re-exports of shared lowering utilities from
//! `vlie-hir-model`.

pub(crate) mod detached_java;
pub(crate) mod java_field_init;
pub mod lower_java;

pub(crate) use vlie_hir_model::DetachedBody;
pub(crate) use vlie_hir_model::lower::ancestors_in_body;
pub(crate) use vlie_hir_model::lower::ctx::{self, LoweringCtx};
pub(crate) use vlie_hir_model::lower::util::{
    self, child_node, child_nodes, left_spine, node_ident_range, node_ident_text,
    parse_java_int_literal, ptr_of,
};

/// Java annotation value collectors and lowering helper.
pub(crate) mod annotations {
    pub(crate) use vlie_hir_model::lower::annotations::{java_exprs_on, on_inner_class_parts};

    /// Lowers the values of the annotations on `decl`, a Java declaration in
    /// an inner class member body. Active lowering drivers push annotations
    /// onto their own worklist instead via `java_exprs_on`.
    pub fn lower_on_java(
        ctx: &mut crate::lower::LoweringCtx<'_>,
        decl: &vlie_parse_queries::SyntaxNode,
    ) {
        let exprs = java_exprs_on(decl);
        if !exprs.is_empty() {
            let values = crate::lower::lower_java::driver::run_annotation_exprs(ctx, exprs);
            ctx.annotation_values.extend(values);
        }
    }
}
