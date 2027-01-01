// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin lowering modules and re-exports of shared lowering utilities from
//! `vlie-hir-model`.

pub mod class_init;
pub mod detached;
pub mod lower_kotlin;

pub use vlie_hir_model::DetachedBody;
pub use vlie_hir_model::lower::ancestors_in_body;
pub use vlie_hir_model::lower::ctx::{self, Introduced, LoweringCtx};
#[cfg(test)]
pub use vlie_hir_model::lower::test_support;
pub use vlie_hir_model::lower::util::{
    self, child_node, child_nodes, kt_value_arg_expr, kt_value_arg_name, left_spine,
    node_ident_range, node_ident_text, parse_java_int_literal, parse_kotlin_int_literal_checked,
    parse_kotlin_unsigned_literal_checked, pattern_is_final, ptr_of,
};

/// Kotlin annotation value collectors and lowering helper.
pub mod annotations {
    pub use vlie_hir_model::lower::annotations::*;

    /// Lowers the values of the annotations on `decl`, a Kotlin declaration
    /// outside an active lowering driver.
    pub fn lower_on_kotlin(
        ctx: &mut crate::lower::LoweringCtx<'_>,
        decl: &vlie_parse_queries::SyntaxNode,
    ) {
        let args = kotlin_args_on(decl);
        if !args.is_empty() {
            let values = crate::lower::lower_kotlin::driver::run_annotation_args(ctx, args);
            ctx.annotation_values.extend(values);
        }
    }
}
