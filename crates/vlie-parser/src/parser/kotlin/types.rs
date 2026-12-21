// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use crate::parser::core::Parser;
pub(super) use crate::parser::diagnostic::DiagnosticKind;
pub(super) use crate::parser::marker::CompletedMarker;
pub(super) use vlie_common::SyntaxKind;

#[path = "types/01_public_api.rs"]
mod s01_public_api;
#[path = "types/02_user_type.rs"]
mod s02_user_type;
#[path = "types/03_function_type.rs"]
mod s03_function_type;
#[path = "types/04_type_arguments.rs"]
mod s04_type_arguments;
#[path = "types/05_type_parameters.rs"]
mod s05_type_parameters;
#[path = "types/06_speculation.rs"]
mod s06_speculation;
#[path = "types/07_disambiguation.rs"]
mod s07_disambiguation;

pub(crate) use s01_public_api::*;
pub(crate) use s02_user_type::*;
pub(crate) use s03_function_type::*;
pub(crate) use s04_type_arguments::*;
pub(crate) use s05_type_parameters::*;
pub(crate) use s06_speculation::*;
pub(crate) use s07_disambiguation::*;
