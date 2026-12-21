// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;
pub(super) use crate::parser::core::Parser;
pub(super) use crate::parser::diagnostic::DiagnosticKind;
pub(super) use crate::parser::marker::CompletedMarker;
pub(super) use vlie_common::SyntaxKind;

#[path = "expressions/01_public_api.rs"]
mod s01_public_api;
#[path = "expressions/02_pratt_loop.rs"]
mod s02_pratt_loop;
#[path = "expressions/03_prefix_parsing.rs"]
mod s03_prefix_parsing;
#[path = "expressions/04_postfix_suffixes.rs"]
mod s04_postfix_suffixes;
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
pub(crate) use s02_pratt_loop::*;
pub(crate) use s03_prefix_parsing::*;
pub(crate) use s04_postfix_suffixes::*;
pub(crate) use s05_infix_binding_power::*;
pub(crate) use s06_helpers::*;
pub(crate) use s07_when_expression::*;
pub(crate) use s08_try_expression::*;
pub(crate) use s09_label::*;
