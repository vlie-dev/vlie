// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa-free syntax infrastructure for the Vlie language server platform.
//!
//! Provides Java and Kotlin lexers, the incremental token cache, line indexing,
//! positioning helpers, CST structural verification, the shared parser core
//! (events, markers, tree sink, AST node traits, and incremental body reparse),
//! and the single-pass syntax-check framework.

#[cfg(test)]
use vlie_test_support as _;

pub mod analysis;
pub mod counters;
pub mod lexer;
pub mod line_index;
pub mod parser;
pub mod positioning;
pub mod structural;
pub mod token_cache;

pub use lexer::java::token_stream;
pub use lexer::kotlin_literal::{identifier_name, kotlin_string_ref_name};
pub use lexer::{LexOutput, Token};
pub use line_index::LineIndex;
pub use parser::core::MAX_ERRORS_PER_FILE;
pub use parser::reparse::{Language, TextEdit, apply_edits, find_reparse_boundary};
pub use parser::{
    AstNode, Diagnostic, Parse, ParseMode, ParseResult, SyntaxElement, SyntaxNode, SyntaxToken,
    VlieLang, is_java_module_info_path,
};
pub use vlie_diagnostics::DiagnosticKind;
