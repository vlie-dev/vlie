// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa-free generated typed Kotlin AST wrappers and builders.

#[cfg(test)]
use vlie_test_support as _;

pub mod generated;
pub mod labels;
pub mod make;

pub use generated::*;

use vlie_syntax::parser::{Parse, ParseMode};

/// Parse a Kotlin source file into a typed [`Parse<KtSourceFile>`].
pub fn parse_kotlin(source: &str, mode: ParseMode) -> Parse<KtSourceFile> {
    vlie_parser_kotlin::parse_kotlin_as(source, mode)
}

/// Parse a Kotlin script (`.kts`) into a typed [`Parse<KtSourceFile>`].
pub fn parse_kotlin_script(source: &str, mode: ParseMode) -> Parse<KtSourceFile> {
    vlie_parser_kotlin::parse_kotlin_script_as(source, mode)
}

/// Parse a Kotlin type reference into a typed [`Parse<KtSourceFile>`].
pub fn parse_kotlin_type(source: &str) -> Parse<KtSourceFile> {
    vlie_parser_kotlin::parse_kotlin_type_as(source)
}

/// Parse a Kotlin expression into a typed [`Parse<KtSourceFile>`].
pub fn parse_kotlin_expr(source: &str) -> Parse<KtSourceFile> {
    vlie_parser_kotlin::parse_kotlin_expr_as(source)
}
