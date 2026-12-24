// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Parser and lexer infrastructure for the Vlie language server platform.
//!
//! This crate provides:
//! - Lexers for Java and Kotlin
//! - Line index for byte offset ↔ line/column conversion
//! - Shared parser infrastructure (events, markers, tree sink)
//! - Parse entry points producing lossless Rowan green trees
//! - Salsa tracked queries for parsing
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Speculation checks the continuation after a whole generic closer and leaves the token stream and events intact. | pure data structure or algorithm | REQ-8052 | `parser::java::types::tests::java_type_argument_probe_rolls_back` |

pub mod analysis;
pub mod ast;
pub mod counters;
pub mod doc_comment;
pub mod lexer;
pub mod line_index;
pub mod parser;
pub mod positioning;
pub mod queries;
pub mod token_cache;

pub use lexer::java::token_stream;
pub use lexer::kotlin_literal::identifier_name;
pub use lexer::{LexOutput, Token};
pub use line_index::LineIndex;
pub use parser::reparse::{
    Language, TextEdit, apply_edits, find_reparse_boundary, incremental_reparse,
};
pub use parser::{
    AstNode, Diagnostic, JavaFile, KotlinFile, Parse, ParseMode, SyntaxNode, SyntaxToken, VlieLang,
    is_java_module_info_path, parse_java, parse_java_at, parse_java_module, parse_java_raw,
    parse_kotlin, parse_kotlin_raw, parse_kotlin_script,
};
pub use queries::parse_text;
pub use vlie_common::DiagnosticKind;
