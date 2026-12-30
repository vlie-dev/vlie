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
        // An import after the first declaration or an annotation is an error,
        // but the names it brings in are still known.
        let at = skip_modifiers(p, 0);
        if p.nth_is_ident(at, "import") && p.nth(at + 1) == SyntaxKind::IDENT {
            p.error_diagnostic(DiagnosticKind::KUnexpectedInImport);
            if at > 0 {
                let em = p.start();
                parse_modifiers(p);
                em.complete(p, SyntaxKind::ERROR);
            }
            if p.at_ident("import") {
                parse_import_directive(p);
            }
            continue;
        }
        if !parse_top_level_or_member_declaration(p) {
            skip_non_declaration(p, DiagnosticKind::KUnexpectedInDeclaration);
        }
    }
}

/// Skip what stands in the place of a declaration and starts none, and report
/// it with the context's kind or `kind`. A run of modifiers is taken as a whole,
/// so it isn't read again from each of its tokens, and the fault is at the token
/// after it. Its `ERROR` node shows that they modify nothing.
pub(crate) fn skip_non_declaration(p: &mut Parser, kind: DiagnosticKind) {
    if is_modifier_start(p) {
        let skipped = p.start();
        parse_modifiers(p);
        skipped.complete(p, SyntaxKind::ERROR);
        p.error_context_diagnostic(kind);
    } else {
        p.error_and_bump_context_diagnostic(kind);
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
    while p.at_ident("import") {
        parse_import_directive(p);
    }
}

/// Whether a package directive starts at the current token, past modifiers and
/// annotations: `@Ann package foo`.
pub(crate) fn at_package_directive_start(p: &Parser) -> bool {
    p.nth(skip_modifiers(p, 0)) == SyntaxKind::KT_PACKAGE_KW
}

/// Parse `package com.example.foo`, optionally preceded by modifiers and annotations.
pub(crate) fn parse_package_directive(p: &mut Parser) {
    let m = p.start();
    // Consume any annotations and modifier soft-keywords that appear before `package`
    // (e.g. `public package foo`, `@Ann package foo`, `public @Ann package foo`).
    while is_modifier_start(p) {
        if p.at(SyntaxKind::AT) {
            // An annotation of the file needs its target: `@file:Ann`.
            p.error_diagnostic(DiagnosticKind::KUnexpectedInDeclaration);
            parse_annotation(p);
        } else {
            p.error_and_bump_diagnostic(DiagnosticKind::KUnexpectedInDeclaration);
        }
    }
    p.eat(SyntaxKind::KT_PACKAGE_KW);
    parse_header_name(p, DiagnosticKind::KExpectedPackageName);
    while p.eat(SyntaxKind::DOT) {
        parse_header_name(p, DiagnosticKind::KExpectedPackageName);
    }
    p.eat(SyntaxKind::SEMICOLON);
    m.complete(p, SyntaxKind::KT_PACKAGE_DIRECTIVE);
}

/// Parse one segment of a package's or an import's name, which stands on the
/// line of the token before it. `kind` reports a missing one at the end of its
/// own line, and a token in its place is skipped, so what comes after the name
/// is still read.
fn parse_header_name(p: &mut Parser, kind: DiagnosticKind) {
    if p.at_end() || p.has_newline_before_nth(0) {
        p.missing_token_diagnostic(kind);
    } else if p.at(SyntaxKind::IDENT) {
        kt_parse_name_ref(p);
    } else if matches!(
        p.current(),
        SyntaxKind::DOT | SyntaxKind::KT_AS_KW | SyntaxKind::SEMICOLON
    ) {
        p.missing_token_diagnostic(kind);
    } else {
        p.error_and_bump_diagnostic(kind);
    }
}

/// Parse `import com.example.Foo`, `import com.example.Foo as Bar` or
/// `import com.example.*`
pub(crate) fn parse_import_directive(p: &mut Parser) {
    let m = p.start();
    p.bump(); // import
    parse_header_name(p, DiagnosticKind::KExpectedImportPath);
    let mut is_star = false;
    while !is_star && p.eat(SyntaxKind::DOT) {
        is_star = p.eat(SyntaxKind::STAR);
        if !is_star {
            parse_header_name(p, DiagnosticKind::KUnexpectedInImport);
        }
    }
    if p.at(SyntaxKind::KT_AS_KW) {
        parse_import_alias(p, is_star);
    }
    p.eat(SyntaxKind::SEMICOLON);
    m.complete(p, SyntaxKind::KT_IMPORT_DIRECTIVE);
}

/// Parse the `as Name` of an import. One name can't stand for all that a star
/// import brings in, so there it is an error.
fn parse_import_alias(p: &mut Parser, is_star: bool) {
    let rejected = is_star.then(|| {
        let em = p.start();
        p.error_diagnostic(DiagnosticKind::KUnexpectedInImport);
        em
    });
    p.bump(); // as
    if p.at(SyntaxKind::IDENT) && !p.has_newline_before_nth(0) {
        kt_parse_name(p);
    } else {
        p.missing_token_diagnostic(DiagnosticKind::KUnexpectedInImport);
    }
    if let Some(em) = rejected {
        em.complete(p, SyntaxKind::ERROR);
    }
}
