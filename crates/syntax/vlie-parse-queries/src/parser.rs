// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Parser facade re-exporting shared parser types, per-language entry points,
//! and incremental body reparsing.

pub use vlie_ast_java::{parse_java, parse_java_at, parse_java_module, parse_java_type};
pub use vlie_ast_kotlin::{parse_kotlin, parse_kotlin_script};
pub use vlie_parser_kotlin::expand_kotlin_declaration_stub;
pub use vlie_syntax::parser::{
    AstNode, Diagnostic, Entry, JAVA_FILE_KIND, KOTLIN_FILE_KIND, Parse, ParseMode, ParseResult,
    SyntaxElement, SyntaxNode, SyntaxToken, VlieLang, core, event, is_java_module_info_path,
    marker, support, test_utils, token_source, tree_sink,
};

/// Incremental body reparsing wired to the Java and Kotlin CST parsers.
pub mod reparse {
    use rowan::GreenNode;
    use vlie_diagnostics::Diagnostic;
    use vlie_lexing::token_cache::TokenSnapshot;
    use vlie_syntax::parser::ParseMode;
    use vlie_syntax::parser::core::Parser;
    use vlie_syntax_kind::SyntaxKind;

    pub use vlie_syntax::parser::reparse::{
        Language, TextEdit, apply_edits, brace_interior, find_reparse_boundary,
        incremental_reparse_with,
    };

    fn parse_body(p: &mut Parser, kind: SyntaxKind, language: Language, mode: ParseMode) -> bool {
        match (kind, mode) {
            (SyntaxKind::BLOCK, ParseMode::Full) => {
                vlie_parser_java::parse_body(p);
                true
            }
            (SyntaxKind::BLOCK_STUB, ParseMode::Diet) if language == Language::Java => {
                vlie_parser_java::parse_body(p);
                true
            }
            (SyntaxKind::BLOCK_STUB, ParseMode::Diet) => {
                p.diet_skip_block();
                true
            }
            (SyntaxKind::KT_BLOCK, ParseMode::Full) => {
                vlie_parser_kotlin::parse_block(p);
                true
            }
            // A diet tree holds a `KT_BLOCK` only for an `inline` function's body, which stays
            // in full with every declaration inside it.
            (SyntaxKind::KT_BLOCK, ParseMode::Diet) => {
                p.with_full_bodies(vlie_parser_kotlin::parse_block);
                true
            }
            _ => false,
        }
    }

    /// The `mode` parse of `old_text` with `edit` applied, built by reparsing only
    /// the body the edit falls inside, or `None` when the reparser can't be sure
    /// the result equals a fresh parse.
    pub fn incremental_reparse(
        old_green: &GreenNode,
        old_errors: &[Diagnostic],
        old_text: &str,
        edit: &TextEdit,
        tokens: &TokenSnapshot,
        mode: ParseMode,
    ) -> Option<(GreenNode, Vec<Diagnostic>)> {
        incremental_reparse_with(
            old_green, old_errors, old_text, edit, tokens, mode, parse_body,
        )
    }
}
