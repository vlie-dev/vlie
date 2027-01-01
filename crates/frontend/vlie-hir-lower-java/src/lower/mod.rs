// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java lowering modules and re-exports of shared lowering utilities from
//! `vlie-hir-def`.

pub mod detached_java;
pub mod java_field_init;
pub mod lower_java;

pub use vlie_hir_def::DetachedBody;
pub use vlie_hir_def::lower::ctx::{self, Introduced, LoweringCtx};
#[cfg(test)]
pub use vlie_hir_def::lower::test_support;
pub use vlie_hir_def::lower::util::{
    self, child_node, child_nodes, kt_value_arg_expr, kt_value_arg_name, left_spine,
    node_ident_range, node_ident_text, parse_java_int_literal,     parse_kotlin_int_literal_checked,     parse_kotlin_unsigned_literal_checked, pattern_is_final, ptr_of,
};
pub use vlie_hir_def::lower::ancestors_in_body;

/// Java annotation value collectors and lowering helper.
pub mod annotations {
    pub use vlie_hir_def::lower::annotations::*;

    /// Lowers the values of the annotations on `decl`, a Java declaration in
    /// an inner class member body. Active lowering drivers push annotations
    /// onto their own worklist instead via [`java_exprs_on`].
    pub fn lower_on_java(
        ctx: &mut crate::lower::LoweringCtx<'_>,
        decl: &vlie_parser::SyntaxNode,
    ) {
        let exprs = java_exprs_on(decl);
        if !exprs.is_empty() {
            let values = crate::lower::lower_java::driver::run_annotation_exprs(ctx, exprs);
            ctx.annotation_values.extend(values);
        }
    }
}
