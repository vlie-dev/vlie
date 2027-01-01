// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! HIR body lowering entry points — dispatches to `vlie-hir-lower-java` and
//! `vlie-hir-lower-kotlin`.

pub(crate) mod annotations;
mod entry;
mod inner;

pub(crate) use vlie_hir_model::lower::ctx;
#[cfg(test)]
pub(crate) use vlie_hir_model::lower::test_support;
#[cfg(test)]
mod util_tests;
pub(crate) use vlie_hir_model::lower::{LoweringCtx, node_ident_text};
pub use vlie_hir_lower_java::{
    FieldInit, FieldInitBody, JavaFieldInitLowering, lower_detached_java_expression, lower_java,
};
pub use vlie_hir_lower_kotlin::{
    class_init, lower_detached_kotlin_function, lower_kotlin, lower_kotlin_default,
    lower_kotlin_member,
};

pub use entry::{is_default_constructor, is_enum_constant, is_initializer, lower_function_body};
pub(crate) use entry::{member_ast_id, record_sites};
pub(crate) use inner::inner_class_members;
pub use inner::{
    anonymous_method_item, declaring_function, function_declaration_node, inner_field_item,
    inner_member_item, inner_method_info, inner_property_item, is_static_inner_member,
};
