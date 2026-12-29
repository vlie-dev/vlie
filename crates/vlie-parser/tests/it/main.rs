// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The lexer and parser integration tests, built as one test binary so a
//! change relinks one executable instead of one per file. `layer_lexer` and
//! `layer_cst` stay their own binaries, because each runs its own harness.

mod corpus_regressions;
mod edit_durability;
mod java_lexer_error_recovery_basic;
mod java_lexer_error_recovery_diagnostics;
mod java_make;
mod kotlin_lexer_errors;
mod kotlin_make;
mod lexer_properties;
mod operator_precedence;
mod parser_properties;
mod parser_recovery_budgets;
mod reparse_properties;
mod token_cache;
mod type_argument_continuations;
mod type_param_owners;
