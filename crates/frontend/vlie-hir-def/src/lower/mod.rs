// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared HIR lowering context, CST utilities, and annotation collectors.

pub mod annotations;
pub mod ctx;
#[cfg(any(test, feature = "test-utils"))]
pub mod test_support;
pub mod util;

pub use crate::ancestors_in_body;
pub use ctx::{Introduced, LoweringCtx};
pub use util::{
    child_node, child_nodes, kt_value_arg_expr, kt_value_arg_name, left_spine, node_ident_range,
    node_ident_text, parse_java_int_literal, parse_kotlin_int_literal_checked,
    parse_kotlin_unsigned_literal_checked, pattern_is_final, ptr_of,
};
#[cfg(any(test, feature = "test-utils"))]
pub use util::{parse_kotlin_int_literal, parse_kotlin_unsigned_literal};
