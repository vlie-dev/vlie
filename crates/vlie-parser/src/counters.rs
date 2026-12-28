// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Work counters for lexing, parsing and the syntax validator (ADR-0406).
//!
//! Counted where the work happens, not where it is asked for: a body reparse
//! lexes its own slice, and that lexing is real work beside the lex of a whole
//! file that the lexer diagnostics and both parse modes share.

vlie_common::work_counters! {
    FILES_LEXED (Lexing) => "files_lexed", "Source texts the Java and Kotlin lexers ran over.";
    TOKENS_LEXED (Lexing) => "tokens_lexed", "Tokens the lexers produced.";
    FULL_PARSES (Parsing) => "full_parses", "Executions of the full-parse query.";
    DIET_PARSES (Parsing) => "diet_parses", "Executions of the diet-parse query.";
    PARSE_EVENTS (Parsing) => "parse_events", "Events the parser emitted while building trees.";
    POSITION_STEPS (Parsing) => "position_steps", "Children a lookup of the token at an offset read on its way down a tree.";
    SYNTAX_CHECK_FILES (SemanticChecks) => "syntax_check_files", "Files the syntax validator walked.";
    SYNTAX_CHECK_VISITS (SemanticChecks) => "syntax_check_visits", "Node visits made by the syntax validator's checks.";
}
