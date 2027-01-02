// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Java `module-info.java` parsing.
//
// Handles module declarations with requires, exports, opens, uses, and provides directives.
// All module keywords (module, requires, exports, opens, uses, provides, to, with,
// transitive, open) are contextual - they are lexed as IDENT and matched by text.

use vlie_syntax_kind::SyntaxKind;

use crate::lookahead;
use vlie_diagnostics::DiagnosticKind;
use vlie_syntax::parser::core::Parser;

/// Parse a module descriptor, the module entry point's grammar.
///
/// ```text
/// ModuleFile = PackageDecl? ImportDecl* ';'* ModuleDecl+
///            | PackageDecl? ImportDecl* TypeDecl*
/// ```
///
/// A package or an import is invalid here but parsed, through the productions
/// of an ordinary compilation unit, for the checks that report them. A file
/// that declares no module is an ordinary compilation unit past its prologue,
/// as javac reads it in single-module mode (`J25044` reports it where a module
/// source path says it should declare one). A second declaration is kept as a
/// second `MODULE_DECL` for the check that reports it.
pub(crate) fn parse_module_file(p: &mut Parser) {
    super::declarations::parse_unit_prologue(p);

    if !lookahead::module_decl_at(p, lookahead::semicolons_end(p)) {
        super::declarations::parse_unit_body(p);
        return;
    }

    loop {
        let semicolons = lookahead::semicolons_end(p);
        if !lookahead::module_decl_at(p, semicolons) {
            break;
        }
        // A semicolon before a module declaration is javac's one
        // `extraneous semicolon`, an error from Java 21 and a warning below.
        super::declarations::report_extraneous_semicolons(p, semicolons);
        parse_module_decl(p);
    }

    // What follows the declarations is one fault: javac expects the end of
    // the input where the last declaration ends, and reads nothing more. The
    // skip is bounded, as every recovery skip is.
    if !p.at_end() {
        let m = p.start();
        p.error_after_previous(DiagnosticKind::JUnexpectedInModule);
        p.skip_into_error(m, |_| false);
    }
}

/// Parse a module declaration:
///
/// ```text
/// ModuleDecl = ModifierList 'open'? 'module' QualifiedName ModuleBody
/// ModuleBody = '{' ModuleDirective* '}'
/// ```
///
/// The modifier list holds the annotations, and any modifier written there,
/// which a check reports; as on every declaration it is the node's first child
/// even when empty. The `open` word belongs to the declaration's node. A `module`
/// word that is missing or malformed after `open` is recovered separately from
/// module-body directives before reading the module's name and body. The one
/// production reads a descriptor's declaration and recovers a misplaced one in
/// an ordinary compilation unit, so both yield the same tree.
pub(crate) fn parse_module_decl(p: &mut Parser) {
    let m = p.start();
    super::declarations::parse_modifiers(p);
    if p.at_ident("open") {
        p.bump(); // open
    }
    let (has_module_kw, recovery) = if p.at_ident("module") {
        p.bump(); // module keyword (lexed as IDENT)
        (true, HeaderRecovery::ParseNameAndBody)
    } else {
        (false, recover_missing_module_keyword(p))
    };
    if matches!(recovery, HeaderRecovery::Stop) {
        m.complete(p, SyntaxKind::MODULE_DECL);
        return;
    }
    if matches!(recovery, HeaderRecovery::ParseNameAndBody) {
        if has_module_kw {
            parse_qualified_name(p, &[]);
        } else {
            parse_recovered_module_name(p);
        }
    }
    if !has_module_kw {
        if p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::L_BRACE {
            let em = p.start();
            p.bump();
            em.complete(p, SyntaxKind::ERROR);
        }
        if !p.at(SyntaxKind::L_BRACE) {
            skip_recovered_header_tail(p);
            m.complete(p, SyntaxKind::MODULE_DECL);
            return;
        }
    }

    // Module body: { directives } — wrapped in MODULE_BODY, as the
    // CLASS_BODY/ENUM_BODY/SWITCH_BODY nodes are.
    let bm = p.start();
    p.expect_diagnostic(SyntaxKind::L_BRACE, DiagnosticKind::JExpectedLBrace);
    parse_module_directives(p);
    if !p.eat(SyntaxKind::R_BRACE) {
        p.missing_token_diagnostic(DiagnosticKind::JExpectedRBrace);
    }
    bm.complete(p, SyntaxKind::MODULE_BODY);

    m.complete(p, SyntaxKind::MODULE_DECL);
}

/// How [`parse_module_decl`] continues when `open` is not followed by `module`.
enum HeaderRecovery {
    /// Continue with the module's qualified name and `{ ... }` body (if present).
    ParseNameAndBody,
    /// Skip the absent qualified name and parse the `{ ... }` body directly.
    ParseBodyOnly,
    /// End the declaration without expecting a `{ ... }` body (e.g. EOF or `;`).
    Stop,
}

/// Whether the token after `open` starts a qualified module name (`m`,
/// `com.example`, `com.example { }`) rather than a malformed keyword followed
/// by a module name (`modul com.example { }`).
fn qualified_name_after_open(p: &Parser) -> bool {
    let Some(idx) = lookahead::name_end(p, 0) else {
        return false;
    };
    // A dotted name (`com.example ...`) is unambiguously a module name; a
    // single identifier is a name when not followed by another identifier
    // (which is `<malformed-keyword> <name>`, as in `open modul com.example`).
    idx > 1
        || matches!(
            p.nth(idx),
            SyntaxKind::L_BRACE
                | SyntaxKind::R_BRACE
                | SyntaxKind::EOF
                | SyntaxKind::SEMICOLON
                | SyntaxKind::DOT
        )
}

/// Read the valid `IDENT ('.' IDENT)*` segments of a module name after
/// header-keyword recovery without emitting follow-up dot or member-name
/// diagnostics (the fault was already reported at the malformed header).
fn parse_recovered_module_name(p: &mut Parser) {
    if !p.at(SyntaxKind::IDENT) {
        return;
    }
    crate::declarations::parse_name_ref(p, DiagnosticKind::JExpectedIdent);
    while p.at(SyntaxKind::DOT) && p.nth(1) == SyntaxKind::IDENT {
        p.bump();
        crate::declarations::parse_name_ref(p, DiagnosticKind::JExpectedMemberName);
    }
}

/// Consume the remaining tokens of a recovered module header that has no `{`
/// body into one `ERROR` node without emitting additional diagnostics. Stops
/// after consuming `;` or before a subsequent module declaration.
fn skip_recovered_header_tail(p: &mut Parser) {
    if p.at_end() || lookahead::module_decl_at(p, 0) {
        return;
    }
    let mut passed_semi = false;
    p.skip_to_recovery_point(|p| {
        if passed_semi || lookahead::module_decl_at(p, 0) {
            return true;
        }
        if p.at(SyntaxKind::SEMICOLON) {
            passed_semi = true;
        }
        false
    });
}

/// Recover from a missing or malformed `module` keyword after `open`.
///
/// Matches javac 25 (`compiler.err.expected.module` at the token after `open`,
/// or `compiler.err.premature.eof` at EOF; pinned by
/// `UnexpectedInDeclaration_malformed_open_module_header`,
/// `UnexpectedInDeclaration_open_without_module`,
/// `UnexpectedInDeclaration_open_incomplete_name`,
/// `UnexpectedInDeclaration_open_before_brace`,
/// `UnexpectedInDeclaration_open_before_semicolon`, and
/// `PrematureEOF_open_at_eof`).
fn recover_missing_module_keyword(p: &mut Parser) -> HeaderRecovery {
    if p.at_end() {
        // javac reports the keyword missing at the token found in its place.
        p.error_diagnostic(DiagnosticKind::JPrematureEOF);
        return HeaderRecovery::Stop;
    }
    if p.at(SyntaxKind::L_BRACE) {
        p.error_diagnostic(DiagnosticKind::JUnexpectedInDeclaration);
        return HeaderRecovery::ParseBodyOnly;
    }
    if p.at(SyntaxKind::SEMICOLON) {
        p.error_and_bump_diagnostic(DiagnosticKind::JUnexpectedInDeclaration);
        return HeaderRecovery::Stop;
    }
    if qualified_name_after_open(p) {
        // `open m { }` or incomplete `open com.example` — the `module` keyword
        // was omitted before the module's name; report at the name and still
        // read it as the module's.
        p.error_diagnostic(DiagnosticKind::JUnexpectedInDeclaration);
        return HeaderRecovery::ParseNameAndBody;
    }
    // Malformed header keyword (e.g. `open modul com.example { }` or
    // `open int com.example { }`): wrap the offending token in an ERROR node
    // and skip any stray header tokens until the module name, `{`, or `;`.
    p.error_and_bump_diagnostic(DiagnosticKind::JUnexpectedInDeclaration);
    p.skip_to_recovery_point(|p| {
        matches!(
            p.current(),
            SyntaxKind::IDENT | SyntaxKind::L_BRACE | SyntaxKind::SEMICOLON
        )
    });
    if p.at(SyntaxKind::IDENT) {
        HeaderRecovery::ParseNameAndBody
    } else if p.at(SyntaxKind::L_BRACE) {
        HeaderRecovery::ParseBodyOnly
    } else {
        HeaderRecovery::Stop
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

    match p.current_text() {
        "requires" => parse_requires_directive(p),
        "exports" | "opens" => parse_package_directive(p),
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

/// `exports package.name [to module1, module2, ...];`, or the same with
/// `opens`.
fn parse_package_directive(p: &mut Parser) {
    let m = p.start();
    p.bump(); // exports or opens
    parse_qualified_name(p, &["to"]);
    if p.at_ident("to") {
        parse_directive_targets(p);
    }
    p.expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
    m.complete(p, SyntaxKind::MODULE_DIRECTIVE);
}

/// Parse `to` or `with` at the cursor and the names after it.
fn parse_directive_targets(p: &mut Parser) {
    p.bump(); // to or with
    parse_qualified_name(p, &[]);
    while p.eat(SyntaxKind::COMMA) {
        parse_qualified_name(p, &[]);
    }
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
        parse_directive_targets(p);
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
        crate::declarations::parse_name_ref(p, DiagnosticKind::JExpectedIdent);
    } else {
        // javac reports the missing name at the end of the token before: a
        // point where the directive ends there, as in `requires ;`, or over
        // the token standing in the name's place (ADR-0531). It names the
        // directive's module, package or service by an error value then.
        p.start().complete(p, SyntaxKind::ERROR);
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
            crate::declarations::parse_name_ref(p, DiagnosticKind::JExpectedMemberName);
        } else {
            // After dot, we expect an identifier (member name)
            p.error_diagnostic(DiagnosticKind::JExpectedMemberName);
            if !p.at_end()
                && !p.at(SyntaxKind::SEMICOLON)
                && !p.at(SyntaxKind::R_BRACE)
                && !p.at(SyntaxKind::COMMA)
            {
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
