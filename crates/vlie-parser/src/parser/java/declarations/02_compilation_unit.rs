// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use crate::parser::diagnostic::DiagnosticKind;

// === Compilation Unit ===

/// Parse a full Java compilation unit (SOURCE_FILE).
pub(crate) fn parse_compilation_unit(p: &mut Parser) {
    parse_unit_prologue(p);
    parse_unit_body(p);
}

/// Parse what follows a unit's prologue: the top-level declarations of an
/// ordinary compilation unit, or the members of a compact one.
pub(crate) fn parse_unit_body(p: &mut Parser) {
    parse_unit_declarations(p);
    // javac reads an unclosed comment as a token of the unit and then finds
    // the file ended where it expected the declaration.
    if p.after_unclosed_comment() {
        p.error_diagnostic(DiagnosticKind::JPrematureEOF);
    }
}

fn parse_unit_declarations(p: &mut Parser) {
    // JLS 7.3: a compact compilation unit holds at least one top-level method
    // or field outside any explicit class declaration. Every top-level
    // declaration in the unit — methods, fields, and member types in any order
    // — belongs to that one implicitly declared final class. The scan ahead
    // counts braces, so it takes a member after a body whose `{` is missing
    // for a top-level one. Only the parse finds where that class ends.
    if unit_has_implicit_class_member(p) {
        while p.at(SyntaxKind::SEMICOLON) {
            p.bump();
        }
        let class_m = p.start();
        let body_m = p.start();
        let mut is_compact = false;
        while !p.at_end() {
            if p.at(SyntaxKind::SEMICOLON) {
                p.bump();
                continue;
            }
            is_compact |= looks_like_implicit_class_member_at(p, 0);
            parse_class_member(p, BodyOwner::Other);
            recovery::resync_after_fault(p, recovery::ResyncStops::MEMBERS);
        }
        if is_compact {
            body_m.complete(p, SyntaxKind::CLASS_BODY);
            class_m.complete(p, SyntaxKind::CLASS_DECL);
        } else {
            body_m.abandon(p);
            class_m.abandon(p);
        }
        return;
    }

    // Type declarations or orphan keywords
    while !p.at_end() {
        if p.at(SyntaxKind::SEMICOLON) {
            p.bump(); // stray semicolons allowed
            continue;
        }
        // Handle orphan statement keywords at file level
        match p.current() {
            SyntaxKind::CATCH_KW => {
                let m = p.start();
                p.error_diagnostic(DiagnosticKind::JUnexpectedInDeclaration);
                p.bump_any(); // catch
                skip_orphan_block(p); // skip (...) {...} if present
                m.complete(p, SyntaxKind::ERROR);
            }
            SyntaxKind::FINALLY_KW => {
                let m = p.start();
                p.error_diagnostic(DiagnosticKind::JUnexpectedInDeclaration);
                p.bump_any(); // finally
                skip_orphan_block(p); // skip {...} if present
                m.complete(p, SyntaxKind::ERROR);
            }
            SyntaxKind::ELSE_KW => {
                let m = p.start();
                p.error_diagnostic(DiagnosticKind::JUnexpectedInDeclaration);
                p.bump_any(); // else
                if p.at(SyntaxKind::L_BRACE) {
                    skip_orphan_block(p);
                }
                m.complete(p, SyntaxKind::ERROR);
            }
            _ => parse_type_declaration(p),
        }
        recovery::resync_after_fault(p, recovery::ResyncStops::TYPE_DECLARATIONS);
    }
}

/// Parse what opens every Java unit, an ordinary compilation unit or a module
/// descriptor: the optional package declaration (which annotations may
/// precede) and the import declarations after it.
pub(crate) fn parse_unit_prologue(p: &mut Parser) {
    if p.at(SyntaxKind::PACKAGE_KW) || looks_like_package_decl(p) {
        parse_package_decl(p);
    }

    // A semicolon before an import is no declaration there (JLS 7.3), and
    // javac reports it and goes on reading imports.
    loop {
        if p.at(SyntaxKind::IMPORT_KW) {
            parse_import_decl(p);
            continue;
        }
        if p.at(SyntaxKind::SEMICOLON) && semicolons_then_import(p) {
            p.error_diagnostic(DiagnosticKind::JExtraneousSemicolon);
            p.bump();
            continue;
        }
        break;
    }
}

/// Whether the semicolons at the current token are followed by an import.
fn semicolons_then_import(p: &Parser) -> bool {
    let mut n = 0;
    while p.nth(n) == SyntaxKind::SEMICOLON {
        n += 1;
    }
    p.nth(n) == SyntaxKind::IMPORT_KW
}

/// Skip an orphan block {...} or (...).{ } structure after an orphan keyword.
fn skip_orphan_block(p: &mut Parser) {
    // Skip parenthesized expression if present
    if p.at(SyntaxKind::L_PAREN) {
        let mut depth = 1u32;
        p.bump_any();
        while depth > 0 && !p.at_end() {
            match p.current() {
                SyntaxKind::L_PAREN => {
                    depth += 1;
                    p.bump_any();
                }
                SyntaxKind::R_PAREN => {
                    depth -= 1;
                    p.bump_any();
                }
                SyntaxKind::L_BRACE => {
                    // Block inside parens - skip it with depth tracking
                    let mut brace_depth = 1u32;
                    p.bump_any();
                    while brace_depth > 0 && !p.at_end() {
                        match p.current() {
                            SyntaxKind::L_BRACE => {
                                brace_depth += 1;
                                p.bump_any();
                            }
                            SyntaxKind::R_BRACE => {
                                brace_depth -= 1;
                                p.bump_any();
                            }
                            _ => p.bump_any(),
                        }
                    }
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {
                    if depth > 0 {
                        p.bump_any();
                    }
                }
            }
        }
    }
    // Skip block if present
    if p.at(SyntaxKind::L_BRACE) {
        let mut depth = 1u32;
        p.bump_any();
        while depth > 0 && !p.at_end() {
            match p.current() {
                SyntaxKind::L_BRACE => {
                    depth += 1;
                    p.bump_any();
                }
                SyntaxKind::R_BRACE => {
                    depth -= 1;
                    p.bump_any();
                }
                _ => p.bump_any(),
            }
        }
    }
}

pub(crate) fn parse_package_decl(p: &mut Parser) {
    let m = p.start();
    // Annotations on package are allowed
    if p.at(SyntaxKind::AT) {
        parse_modifiers(p);
    }
    p.expect_diagnostic(
        SyntaxKind::PACKAGE_KW,
        DiagnosticKind::JExpectedQualifiedName,
    );
    // Qualified name — each segment wrapped in NAME_REF. A missing/invalid name
    // here is distinct from a missing `package` keyword.
    if parse_name_ref(p, DiagnosticKind::JExpectedQualifiedName) {
        while p.at(SyntaxKind::DOT) {
            p.bump();
            if !parse_name_ref(p, DiagnosticKind::JExpectedDot) {
                break;
            }
        }
    } else {
        // No name: the tokens up to the `;` are one fault, wrapped in one
        // `ERROR` node, reported once, and bounded as every skip is.
        p.skip_to_recovery_point(|p| p.at(SyntaxKind::SEMICOLON));
    }
    p.expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
    m.complete(p, SyntaxKind::PACKAGE_DECL);
}

/// Check if annotations are followed by `package` keyword.
pub(crate) fn looks_like_package_decl(p: &mut Parser) -> bool {
    if !p.at(SyntaxKind::AT) {
        return false;
    }
    // Scan forward past annotations
    let mut i = 0usize;
    loop {
        if p.nth(i) == SyntaxKind::PACKAGE_KW {
            return true;
        }
        if p.nth(i) == SyntaxKind::AT {
            i += 1;
            // skip annotation name
            if p.nth(i) == SyntaxKind::IDENT {
                i += 1;
                while p.nth(i) == SyntaxKind::DOT && p.nth(i + 1) == SyntaxKind::IDENT {
                    i += 2;
                }
            }
            // skip optional parens
            if p.nth(i) == SyntaxKind::L_PAREN {
                let mut depth = 1u32;
                i += 1;
                while depth > 0 && i < 200 {
                    match p.nth(i) {
                        SyntaxKind::L_PAREN => depth += 1,
                        SyntaxKind::R_PAREN => depth -= 1,
                        SyntaxKind::EOF => return false,
                        _ => {}
                    }
                    i += 1;
                }
            }
        } else {
            return false;
        }
    }
}

pub(crate) fn parse_import_decl(p: &mut Parser) {
    let m = p.start();
    p.expect_diagnostic(
        SyntaxKind::IMPORT_KW,
        DiagnosticKind::JExpectedQualifiedName,
    );

    // `import module M;` (JEP 511, Java 25+): the restricted keyword `module`
    // (lexed as an IDENT) directly followed by another IDENT — the module name.
    // Distinguished from a normal `import module.Foo;` where `module` is a
    // package segment followed by a `.`.
    if p.at_ident("module") && p.nth(1) == SyntaxKind::IDENT {
        p.bump(); // `module` restricted keyword
        parse_name_ref(p, DiagnosticKind::JExpectedQualifiedName);
        while p.at(SyntaxKind::DOT) {
            p.bump();
            if !p.at(SyntaxKind::IDENT) {
                skip_rest_of_import_after_missing_name(p);
                break;
            }
            parse_name_ref(p, DiagnosticKind::JExpectedDot);
        }
        p.expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
        m.complete(p, SyntaxKind::IMPORT_MODULE_DECL);
        return;
    }

    p.eat(SyntaxKind::STATIC_KW);
    // Qualified name (possibly ending in .*) — each segment wrapped in NAME_REF.
    // A missing/invalid name here is distinct from a missing `import` keyword.
    let missing_name = p.start();
    if parse_name_ref(p, DiagnosticKind::JExpectedQualifiedName) {
        missing_name.abandon(p);
    } else {
        missing_name.complete(p, SyntaxKind::ERROR);
    }
    while p.at(SyntaxKind::DOT) {
        p.bump();
        if p.at(SyntaxKind::STAR) {
            p.bump();
            break;
        }
        if !p.at(SyntaxKind::IDENT) {
            skip_rest_of_import_after_missing_name(p);
            break;
        }
        parse_name_ref(p, DiagnosticKind::JExpectedDot);
    }
    // Recovery: unexpected tokens before the terminating semicolon (J01036).
    // javac reports the `;` it expected at the end of the name and reads on
    // from the token after it, so a declaration that starts there is no part
    // of the import: the `;` alone is missing (J01001).
    let mut reported = false;
    if !p.at(SyntaxKind::SEMICOLON) && !p.at_end() && !starts_top_level_declaration(p) {
        let em = p.start();
        p.error_after_previous(DiagnosticKind::JUnexpectedInImport);
        p.skip_into_error(em, |p| {
            p.at(SyntaxKind::SEMICOLON) || starts_top_level_declaration(p)
        });
        reported = true;
    }
    if !(reported && starts_top_level_declaration(p)) {
        p.expect_diagnostic(SyntaxKind::SEMICOLON, DiagnosticKind::JExpectedSemicolon);
    }
    m.complete(p, SyntaxKind::IMPORT_DECL);
}

/// Whether the current token starts an import or a type declaration, where
/// javac's parser resynchronizes after an import with no `;`
/// (`JavacParser.skip`): `import`, `@`, a modifier keyword, `class`,
/// `interface`, `enum`, `record` before a name, or `sealed` before a class
/// keyword or another modifier.
fn starts_top_level_declaration(p: &Parser) -> bool {
    let declares = |kind: SyntaxKind| {
        matches!(
            kind,
            SyntaxKind::AT | SyntaxKind::CLASS_KW | SyntaxKind::INTERFACE_KW | SyntaxKind::ENUM_KW
        ) || is_modifier_keyword(kind)
    };
    let current = p.current();
    current == SyntaxKind::IMPORT_KW
        || declares(current)
        || (p.at_ident("record") && p.nth(1) == SyntaxKind::IDENT)
        || (p.at_ident("sealed") && declares(p.nth(1)))
}

/// After a `.` with no name after it: report the name missing, where javac
/// finds it, after the dot, and skip what's left of the import up to its
/// `;`, reporting nothing more for it.
fn skip_rest_of_import_after_missing_name(p: &mut Parser) {
    p.missing_token_diagnostic(DiagnosticKind::JExpectedDot);
    if p.at(SyntaxKind::SEMICOLON) || p.at_end() {
        return;
    }
    p.skip_to_recovery_point(|p| p.at(SyntaxKind::SEMICOLON));
}

#[cfg(test)]
mod import_module_tests {
    use crate::parser::{ParseMode, parse_java};
    use vlie_common::SyntaxKind;

    fn kinds(src: &str) -> Vec<SyntaxKind> {
        use crate::parser::AstNode;
        parse_java(src, ParseMode::Full)
            .tree()
            .syntax()
            .children()
            .map(|c| c.kind())
            .collect()
    }

    #[test]
    fn import_module_makes_import_module_decl() {
        // `import module M;` (JEP 511) — the restricted keyword `module` followed
        // by a name is a module import.
        assert!(kinds("import module java.base;").contains(&SyntaxKind::IMPORT_MODULE_DECL));
        assert!(kinds("import module a;").contains(&SyntaxKind::IMPORT_MODULE_DECL));
        assert!(kinds("import module com.example.mod;").contains(&SyntaxKind::IMPORT_MODULE_DECL));
    }

    #[test]
    fn ordinary_import_of_module_package_is_not_module_import() {
        // `import module.Foo;` — `module` is a package segment (followed by `.`),
        // so this is an ordinary single-type import, never a module import.
        let ks = kinds("import module.Foo;");
        assert!(ks.contains(&SyntaxKind::IMPORT_DECL));
        assert!(!ks.contains(&SyntaxKind::IMPORT_MODULE_DECL));
    }

    #[test]
    fn ordinary_static_import_is_not_module_import() {
        let ks = kinds("import static a.B.c;");
        assert!(ks.contains(&SyntaxKind::IMPORT_DECL));
        assert!(!ks.contains(&SyntaxKind::IMPORT_MODULE_DECL));
    }
}
