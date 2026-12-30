// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Source File ===

/// Parse a full Kotlin source file: package + imports + declarations.
pub(crate) fn parse_source_file(p: &mut Parser) {
    parse_file_header(p);
    while !p.at_end() {
        // Standalone `;` between top-level declarations is valid Kotlin.
        if p.eat(SyntaxKind::SEMICOLON) {
            continue;
        }
        let cp = p.checkpoint();
        if !parse_top_level_or_member_declaration(p) {
            p.rollback(cp);
            p.error_and_bump_context_diagnostic(DiagnosticKind::KUnexpectedInDeclaration);
        }
    }
}

/// Parse a Kotlin script: package + imports + statements. A property here
/// may have accessors, unlike one in a function body.
pub(crate) fn parse_script_file(p: &mut Parser) {
    parse_file_header(p);
    while !p.at_end() {
        crate::parser::kotlin::statements::parse_statements(p);
        // Only an unmatched `}` ends the statements before the file does.
        if !p.at_end() {
            p.error_and_bump_context_diagnostic(DiagnosticKind::KUnexpectedInStatement);
        }
    }
}

/// Parse what precedes a file's declarations: a `#!` line, file annotations,
/// the package directive and the imports.
fn parse_file_header(p: &mut Parser) {
    p.eat(SyntaxKind::SHEBANG);
    // File-level annotations: @file:Suppress(...), @file:JvmName(...)
    while p.at(SyntaxKind::AT) {
        // Check if this is @file: annotation
        if p.nth(1) == SyntaxKind::IDENT && p.nth_text(1) == "file" && p.nth(2) == SyntaxKind::COLON
        {
            parse_annotation(p);
        } else {
            // Could be annotation on first declaration — break to let declaration parser handle it
            break;
        }
    }

    // Optional package directive (may be preceded by modifier soft-keywords, e.g.
    // `public package foo` — invalid Kotlin but PSI still parses it)
    if at_package_directive_start(p) {
        parse_package_directive(p);
    }

    // Import list
    while p.at(SyntaxKind::IDENT) && p.current_text() == "import" {
        parse_import_directive(p);
    }
}

/// Returns true if the current position is the start of a package directive,
/// accounting for optional modifiers and annotations that may precede `package`
/// (e.g. `public package foo`, `@Ann package foo`, `public @Ann package foo`).
pub(crate) fn at_package_directive_start(p: &Parser) -> bool {
    if p.at(SyntaxKind::KT_PACKAGE_KW) {
        return true;
    }
    // Scan forward past modifier keywords and annotations to see if KT_PACKAGE_KW follows.
    let mut offset = 0;
    loop {
        let kind = p.nth(offset);
        match kind {
            SyntaxKind::KT_PACKAGE_KW => return true,
            SyntaxKind::IDENT if is_modifier_keyword(p.nth_text(offset)) => {
                offset += 1;
            }
            SyntaxKind::AT => {
                // Skip annotation: @name or @[name] or @file:name
                offset += 1;
                // Optional use-site target: file:, get:, etc.
                if p.nth(offset) == SyntaxKind::IDENT && p.nth(offset + 1) == SyntaxKind::COLON {
                    offset += 2;
                }
                // Bracket annotation list: @[A B C]
                if p.nth(offset) == SyntaxKind::L_BRACKET {
                    offset += 1;
                    let mut depth = 1u32;
                    while depth > 0 && p.nth(offset) != SyntaxKind::EOF {
                        match p.nth(offset) {
                            SyntaxKind::L_BRACKET => depth += 1,
                            SyntaxKind::R_BRACKET => depth -= 1,
                            SyntaxKind::EOF => break,
                            _ => {}
                        }
                        offset += 1;
                    }
                } else {
                    // Simple annotation @name
                    if p.nth(offset) == SyntaxKind::IDENT {
                        offset += 1;
                    }
                    // Optional arguments
                    if p.nth(offset) == SyntaxKind::L_PAREN {
                        offset += 1;
                        let mut depth = 1u32;
                        while depth > 0 && p.nth(offset) != SyntaxKind::EOF {
                            match p.nth(offset) {
                                SyntaxKind::L_PAREN => depth += 1,
                                SyntaxKind::R_PAREN => depth -= 1,
                                SyntaxKind::EOF => break,
                                _ => {}
                            }
                            offset += 1;
                        }
                    }
                }
            }
            _ => return false,
        }
    }
}

/// Parse `package com.example.foo`, optionally preceded by modifiers and annotations.
pub(crate) fn parse_package_directive(p: &mut Parser) {
    let m = p.start();
    // Consume any annotations and modifier soft-keywords that appear before `package`
    // (e.g. `public package foo`, `@Ann package foo`, `public @Ann package foo`).
    while p.at(SyntaxKind::AT) || (p.at(SyntaxKind::IDENT) && is_modifier_keyword(p.current_text()))
    {
        if p.at(SyntaxKind::AT) {
            parse_annotation(p);
        } else {
            p.error_and_bump_diagnostic(DiagnosticKind::KUnexpectedInDeclaration);
        }
    }
    // Annotations before `package` may consume the keyword itself, as when an
    // unclosed argument list swallows it.
    if p.at_end() {
        p.missing_token_diagnostic(DiagnosticKind::KExpectedPackageName);
        m.complete(p, SyntaxKind::KT_PACKAGE_DIRECTIVE);
        return;
    }
    p.bump();
    // Qualified name — each segment wrapped in KT_NAME_REF
    if p.at(SyntaxKind::IDENT) {
        kt_parse_name_ref(p);
        while p.eat(SyntaxKind::DOT) {
            let saved = p
                .context_error_code
                .replace(DiagnosticKind::KExpectedPackageName);
            kt_parse_name_ref(p);
            p.context_error_code = saved;
        }
    } else {
        p.missing_token_diagnostic(DiagnosticKind::KExpectedPackageName);
    }
    p.eat(SyntaxKind::SEMICOLON);
    m.complete(p, SyntaxKind::KT_PACKAGE_DIRECTIVE);
}

/// Parse `import com.example.Foo` or `import com.example.*`
pub(crate) fn parse_import_directive(p: &mut Parser) {
    let saved_ctx = p.context_error_code;
    if p.context_error_code.is_none() {
        p.context_error_code = Some(DiagnosticKind::KUnexpectedInImport);
    }
    let m = p.start();
    // `import` is a soft keyword (lexed as IDENT)
    p.bump(); // import
    // Qualified name — each segment wrapped in KT_NAME_REF
    if p.at(SyntaxKind::IDENT) {
        kt_parse_name_ref(p);
        while p.eat(SyntaxKind::DOT) {
            if p.at(SyntaxKind::STAR) {
                p.bump(); // wildcard import
                break;
            }
            kt_parse_name_ref(p);
        }
    } else {
        p.missing_token_diagnostic(DiagnosticKind::KExpectedImportPath);
    }
    // Optional alias: `as Name` — a binding
    if p.at(SyntaxKind::KT_AS_KW) {
        p.bump(); // as
        kt_parse_name(p);
    }
    p.eat(SyntaxKind::SEMICOLON);
    m.complete(p, SyntaxKind::KT_IMPORT_DIRECTIVE);
    p.context_error_code = saved_ctx;
}
