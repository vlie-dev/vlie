// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;
pub(super) use crate::parser::core::Parser;
pub(super) use crate::parser::marker::CompletedMarker;
pub(super) use vlie_common::SyntaxKind;

#[path = "statements/01_public_api.rs"]
mod s01_public_api;
#[path = "statements/02_statement_parsers.rs"]
mod s02_statement_parsers;
#[path = "statements/03_local_variable_declaration.rs"]
mod s03_local_variable_declaration;
#[path = "statements/04_disambiguation_helpers.rs"]
mod s04_disambiguation_helpers;

pub(crate) use s01_public_api::*;
pub(crate) use s02_statement_parsers::*;
pub(crate) use s03_local_variable_declaration::*;
pub(crate) use s04_disambiguation_helpers::*;
