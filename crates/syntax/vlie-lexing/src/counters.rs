// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Work counters for lexing.
//!
//! Counted where the work happens, not where it is asked for: `FILES_LEXED`
//! counts full-file and standalone lex runs, while incremental token-cache
//! windows count their tokens in `TOKENS_LEXED` without incrementing
//! `FILES_LEXED`.

vlie_runtime::work_counters! {
    FILES_LEXED (Lexing) => "files_lexed", "Full source texts the Java and Kotlin lexers ran over.";
    TOKENS_LEXED (Lexing) => "tokens_lexed", "Tokens the lexers produced (full runs and incremental windows).";
}
