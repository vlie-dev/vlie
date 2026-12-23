// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Java `module-info.java` parsing.
//
// Handles module declarations with requires, exports, opens, uses, and provides directives.
// All module keywords (module, requires, exports, opens, uses, provides, to, with,
// transitive, open) are contextual - they are lexed as IDENT and matched by text.

use vlie_common::SyntaxKind;

use crate::parser::core::Parser;
use crate::parser::diagnostic::DiagnosticKind;

/// Parse a module-info.java file.
///
/// ```text
/// ModuleDecl = Annotation* 'open'? 'module' QualifiedName '{' ModuleDirective* '}'
/// ```
pub(crate) fn parse_module_file(p: &mut Parser) {
    // Optional package declaration (invalid in module-info but parsed for error tolerance)
    if p.at(SyntaxKind::PACKAGE_KW) {
        let m = p.start();
        p.bump(); // package
        while !p.at(SyntaxKind::SEMICOLON) && !p.at_end() {
            p.bump_any();
        }
        p.eat(SyntaxKind::SEMICOLON);
        m.complete(p, SyntaxKind::PACKAGE_DECL);
    }

    // Optional import declarations (invalid but parse for tolerance)
    while p.at(SyntaxKind::IMPORT_KW) {
        let m = p.start();
        p.bump(); // import
        while !p.at(SyntaxKind::SEMICOLON) && !p.at_end() {
            p.bump_any();
        }
        p.eat(SyntaxKind::SEMICOLON);
        m.complete(p, SyntaxKind::IMPORT_DECL);
    }

    // Optional annotations
    while p.at(SyntaxKind::AT) {
        super::declarations::parse_annotation(p);
    }

    // Optional `open` keyword
    if p.at_ident("open") {
        p.bump(); // open
    }

    // `module` keyword
    if p.at_ident("module") {
        let m = p.start();
        p.bump(); // module keyword (lexed as IDENT)
        parse_qualified_name(p, &[]);

        // Module body: { directives } — wrapped in MODULE_BODY, matching the inline
        // module path and the CLASS_BODY/ENUM_BODY/SWITCH_BODY convention.
        let bm = p.start();
        p.expect_diagnostic(SyntaxKind::L_BRACE, DiagnosticKind::JExpectedLBrace);
        parse_module_directives(p);
        if !p.eat(SyntaxKind::R_BRACE) {
            p.missing_token_diagnostic(DiagnosticKind::JExpectedRBrace);
        }
        bm.complete(p, SyntaxKind::MODULE_BODY);

        m.complete(p, SyntaxKind::MODULE_DECL);
    } else if !p.at_end() {
        p.error_diagnostic(DiagnosticKind::JExpectedIdent);
    }
}

/// Parse a module body's directives, up to its `}`. A token that starts no
/// directive is reported, and the rest of the body, up to the `}` that closes
/// it, is skipped with no report, as javac reads a module. A skip passes at
/// most `MAX_RECOVERY_TOKENS` tokens; the directives resume after it.
pub(crate) fn parse_module_directives(p: &mut Parser) {
    while !p.at(SyntaxKind::R_BRACE) && !p.at_end() {
        if !parse_module_directive(p) {
            skip_rest_of_module_body(p);
        }
    }
}

/// Report the token that starts no directive, and wrap it and the tokens after
/// it in one `ERROR` node, stopping before the body's closing `}`.
fn skip_rest_of_module_body(p: &mut Parser) {
    if p.at(SyntaxKind::IDENT) {
        p.error_diagnostic(DiagnosticKind::JExpectedModuleDirective);
    } else {
        // javac reports the `}` it expected at the end of the token before.
        p.error_after_previous(DiagnosticKind::JUnexpectedInModule);
    }
    let mut depth = 0u32;
    p.skip_to_recovery_point(|p| {
        match p.current() {
            SyntaxKind::L_BRACE => depth += 1,
            SyntaxKind::R_BRACE if depth == 0 => return true,
            SyntaxKind::R_BRACE => depth -= 1,
            _ => {}
        }
        false
    });
}

/// Parse a single module directive, or return `false`, consuming nothing,
/// at a token that starts none.
fn parse_module_directive(p: &mut Parser) -> bool {
    if !p.at(SyntaxKind::IDENT) {
        return false;
    }

    let text = p.current_text().to_owned();
    match text.as_str() {
        "requires" => parse_requires_directive(p),
        "exports" => parse_exports_directive(p),
        "opens" => parse_opens_directive(p),
        "uses" => parse_uses_directive(p),
        "provides" => parse_provides_directive(p),
        _ => return false,
    }
    true
}

/// `requires [static] [transitive] module.name;`
fn parse_requires_directive(p: &mut Parser) {
    let m = p.start();
    p.bump(); // requires

    // Optional modifiers: static, transitive (in any order). JLS 7.7.1:
    // `transitive` followed by a separator is the module's name, as in
    // `requires transitive;`, and a modifier written twice is an error.
    let mut seen_static = false;
    let mut seen_transitive = false;
    loop {
        let repeated = if p.at(SyntaxKind::STATIC_KW) {
            std::mem::replace(&mut seen_static, true)
        } else if p.at_ident("transitive")
            && !matches!(p.nth(1), SyntaxKind::SEMICOLON | SyntaxKind::DOT)
        {
            std::mem::replace(&mut seen_transitive, true)
        } else {
            break;
        };
        if repeated {
            p.error_diagnostic(DiagnosticKind::JDuplicateModifier);
        }
        p.bump();
    }

    parse_qualified_name(p, &[]);
    p.expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
    m.complete(p, SyntaxKind::MODULE_DIRECTIVE);
}

/// `exports package.name [to module1, module2, ...];`
fn parse_exports_directive(p: &mut Parser) {
    let m = p.start();
    p.bump(); // exports
    parse_qualified_name(p, &["to"]);

    // Optional `to` clause
    if p.at_ident("to") {
        p.bump(); // to
        parse_qualified_name(p, &[]);
        while p.eat(SyntaxKind::COMMA) {
            parse_qualified_name(p, &[]);
        }
    }

    p.expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
    m.complete(p, SyntaxKind::MODULE_DIRECTIVE);
}

/// `opens package.name [to module1, module2, ...];`
fn parse_opens_directive(p: &mut Parser) {
    let m = p.start();
    p.bump(); // opens
    parse_qualified_name(p, &["to"]);

    // Optional `to` clause
    if p.at_ident("to") {
        p.bump(); // to
        parse_qualified_name(p, &[]);
        while p.eat(SyntaxKind::COMMA) {
            parse_qualified_name(p, &[]);
        }
    }

    p.expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
    m.complete(p, SyntaxKind::MODULE_DIRECTIVE);
}

/// `uses service.Type;`
fn parse_uses_directive(p: &mut Parser) {
    let m = p.start();
    p.bump(); // uses
    parse_qualified_name(p, &[]);
    p.expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
    m.complete(p, SyntaxKind::MODULE_DIRECTIVE);
}

/// `provides service.Type with impl.Type1, impl.Type2, ...;`
fn parse_provides_directive(p: &mut Parser) {
    let m = p.start();
    p.bump(); // provides
    parse_qualified_name(p, &["with"]);

    // `with` clause
    if p.at_ident("with") {
        p.bump(); // with
        parse_qualified_name(p, &[]);
        while p.eat(SyntaxKind::COMMA) {
            parse_qualified_name(p, &[]);
        }
    } else {
        p.error_diagnostic(DiagnosticKind::JExpectedIdent);
    }

    p.expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
    m.complete(p, SyntaxKind::MODULE_DIRECTIVE);
}

/// Parse a dot-separated qualified name: `com.example.module`.
fn parse_qualified_name(p: &mut Parser, stop_idents: &[&str]) {
    // Each segment is wrapped in a NAME_REF node (`com.example.module`).
    if p.at(SyntaxKind::IDENT) {
        crate::parser::java::declarations::parse_name_ref(p, DiagnosticKind::JExpectedIdent);
    } else {
        // javac reports the missing name at the end of the token before: a
        // point where the directive ends there, as in `requires ;`, or over
        // the token standing in the name's place (ADR-0531).
        if p.at(SyntaxKind::SEMICOLON) || p.at(SyntaxKind::R_BRACE) || p.at_end() {
            p.missing_token_diagnostic(DiagnosticKind::JExpectedIdent);
        } else {
            p.error_after_previous(DiagnosticKind::JExpectedIdent);
        }
        return;
    }
    while p.at(SyntaxKind::DOT) {
        p.bump();
        if p.at(SyntaxKind::IDENT) {
            crate::parser::java::declarations::parse_name_ref(
                p,
                DiagnosticKind::JExpectedMemberName,
            );
        } else {
            // After dot, we expect an identifier (member name)
            p.error_diagnostic(DiagnosticKind::JExpectedMemberName);
            if !p.at_end() {
                p.bump_any();
            }
            break;
        }
    }
    // Check if there was an expected dot missing (IDENT followed by another IDENT)
    if p.at(SyntaxKind::IDENT) && !stop_idents.iter().any(|text| p.at_ident(text)) {
        p.error_diagnostic(DiagnosticKind::JExpectedDot);
    }
}
