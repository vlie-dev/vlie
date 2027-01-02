// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared parser, lexer and syntax-validation contracts.

mod annotations;
mod doc_markdown;
mod doc_references;
mod java_angles;
mod java_lexer_dispatch;
mod java_lookahead;
mod java_type_probe;
mod kotlin_lexer_dispatch;
mod kotlin_newlines;
mod lex_checkpoints;
mod lex_cursor;
mod parser_groups;
mod parser_slots;
mod parser_speculation;
mod query_diagnostic_order;
mod syntax_context;
mod tree_sink;
