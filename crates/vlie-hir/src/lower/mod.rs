// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! HIR body lowering — CST → HIR dehydration gateway.
//!
//! This module owns the `LoweringCtx` and the top-level entry point
//! `lower_function_body`. Language-specific lowering is in `lower_java` and
//! `lower_kotlin`.

use text_size::TextSize;
use vlie_parser::SyntaxNode;

pub(crate) mod annotations;
pub mod class_init;
mod ctx;
mod detached;
mod detached_java;
mod entry;
mod inner;
mod java_field_init;
pub(crate) use inner::inner_class_members;
mod util;

#[cfg(test)]
pub(crate) mod test_support;
#[cfg(test)]
mod util_tests;

pub(crate) mod lower_java;
pub(crate) mod lower_kotlin;

pub(crate) use ctx::LoweringCtx;
pub use detached::{DetachedBody, lower_detached_kotlin_function};
pub use detached_java::lower_detached_java_expression;
pub use entry::{is_default_constructor, is_enum_constant, is_initializer, lower_function_body};
pub(crate) use entry::{member_ast_id, record_sites};
pub use inner::{
    anonymous_method_item, declaring_function, function_declaration_node, inner_field_item,
    inner_member_item, inner_method_info, inner_property_item, is_static_inner_member,
};
pub use java_field_init::{FieldInitBody, JavaFieldInitLowering};
pub use lower_java::FieldInit;
pub(crate) use util::{
    child_node, child_nodes, kt_value_arg_expr, kt_value_arg_name, left_spine, node_ident_range,
    node_ident_text, parse_java_int_literal, parse_kotlin_int_literal_checked,
    parse_kotlin_unsigned_literal_checked, ptr_of,
};

/// Lower a detached Kotlin parameter list in the scope of `func`, with the
/// last parameter's default expression as the body's root. The caller owns
/// the syntax nodes and this operation does not enter a tracked query.
pub fn lower_kotlin_default<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: crate::FunctionLoc<'db>,
    parameters: impl IntoIterator<Item = vlie_parser::SyntaxNode>,
) -> Option<crate::BodyWithSourceMap<'db>> {
    let mut ctx = LoweringCtx::new(db, func);
    let params: Box<[_]> = parameters
        .into_iter()
        .map(|parameter| lower_kotlin::lower_param(&mut ctx, &parameter))
        .collect();
    let &(parameter, default) = ctx.param_defaults.last()?;
    if params.last() != Some(&parameter) {
        return None;
    }
    Some(ctx.finish(params, Some(default)))
}

/// `node` and its ancestors that lie in the body at `body_base`, innermost
/// first. A search outward for a range a body's site records ends here:
/// what starts before the body belongs to an outer one, and a site never
/// holds it.
fn ancestors_in_body(node: &SyntaxNode, body_base: TextSize) -> impl Iterator<Item = SyntaxNode> {
    node.ancestors()
        .take_while(move |ancestor| ancestor.text_range().start() >= body_base)
}
