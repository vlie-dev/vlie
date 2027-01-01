// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java and Kotlin lexers, incremental token snapshots, lexer faults,
//! and source-text edits.

#[cfg(test)]
use vlie_test_support as _;

pub mod counters;
pub mod lexer;
mod text_edit;
pub mod token_cache;

pub use lexer::java::token_stream;
pub use lexer::kotlin_literal::{identifier_name, kotlin_string_ref_name};
pub use lexer::{LexOutput, LexerFault, Token};
pub use text_edit::{TextEdit, apply_edits};
