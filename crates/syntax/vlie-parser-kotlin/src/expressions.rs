// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;
pub(super) use vlie_syntax::parser::core::Parser;
pub(super) use vlie_syntax::parser::marker::CompletedMarker;
pub(super) use vlie_diagnostics::DiagnosticKind;
pub(super) use vlie_syntax_kind::SyntaxKind;

#[path = "expressions/01_public_api.rs"]
mod s01_public_api;
#[path = "expressions/03_prefix_parsing.rs"]
mod s03_prefix_parsing;
#[path = "expressions/05_infix_binding_power.rs"]
mod s05_infix_binding_power;
#[path = "expressions/06_helpers.rs"]
mod s06_helpers;
#[path = "expressions/07_when_expression.rs"]
mod s07_when_expression;
#[path = "expressions/08_try_expression.rs"]
mod s08_try_expression;
#[path = "expressions/09_label.rs"]
mod s09_label;

pub(crate) use s01_public_api::*;
pub(crate) use s03_prefix_parsing::*;
pub use s05_infix_binding_power::{InfixKind, operator_binding_power};
pub use s06_helpers::is_expr_start;
pub(crate) use s05_infix_binding_power::*;
pub(crate) use s06_helpers::*;
pub(crate) use s07_when_expression::*;
pub(crate) use s08_try_expression::*;
pub(crate) use s09_label::*;
