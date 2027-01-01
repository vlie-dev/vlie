// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa-free SyntaxKind taxonomy and token classification for Java and
//! Kotlin.

#[cfg(test)]
use vlie_test_support as _;

mod syntax_kind;
mod token;

pub use syntax_kind::SyntaxKind;
pub use token::Token;
