// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::java::lookahead::{self, Scope};

// === Compilation Unit ===

/// Parse a full Java compilation unit (SOURCE_FILE).
pub(crate) fn parse_compilation_unit(p: &mut Parser) {
    parse_unit_prologue(p);
    parse_unit_body(p);
}

/// Parse what follows a unit's prologue: the top-level declarations of an
/// ordinary compilation unit, or the members of a compact one.
pub(crate) fn parse_unit_body(p: &mut Parser) {
    // JLS 7.3: a compact compilation unit holds at least one top-level method
    // or field outside any explicit class declaration. Every top-level
    // declaration in the unit — methods, fields, and member types in any order
    // — belongs to that one implicitly declared final class.
    if lookahead::unit_has_implicit_class_member(p) {
        while p.at(SyntaxKind::SEMICOLON) {
            p.bump();
        }
        let class_m = p.start();
        let body_m = p.start();
        while !p.at_end() {
            if p.at(SyntaxKind::SEMICOLON) {
                p.bump();
                continue;
            }
            parse_class_member(p, BodyOwner::Unit);
            recovery::resync_after_fault(p, recovery::ResyncStops::MEMBERS);
        }
        body_m.complete(p, SyntaxKind::CLASS_BODY);
        class_m.complete(p, SyntaxKind::CLASS_DECL);
        return;
    }

    // Type declarations or orphan keywords
    while !p.at_end() {
        if p.at(SyntaxKind::SEMICOLON) {
            p.bump(); // stray semicolons allowed
            continue;
        }
        parse_type_declaration(p, Scope::Unit);
        recovery::resync_after_fault(p, recovery::ResyncStops::TYPE_DECLARATIONS);
    }
}

/// Parse what opens every Java unit, an ordinary compilation unit or a module
/// descriptor: the optional package declaration (which annotations may
/// precede) and the import declarations after it.
pub(crate) fn parse_unit_prologue(p: &mut Parser) {
    if lookahead::annotations_end(p, 0).is_some_and(|end| p.nth(end) == SyntaxKind::PACKAGE_KW) {
        parse_package_decl(p);
    }

    // A semicolon before an import is no declaration there (JLS 7.3), and
    // javac reports it and goes on reading imports.
    loop {
        if p.at(SyntaxKind::IMPORT_KW) {
            parse_import_decl(p);
            continue;
        }
        let semicolons = lookahead::semicolons_end(p);
        if semicolons == 0 || p.nth(semicolons) != SyntaxKind::IMPORT_KW {
            break;
        }
        report_extraneous_semicolons(p, semicolons);
    }
}

/// Pass the `count` semicolons at the cursor, reporting the first, as javac
/// reports one run of them.
pub(crate) fn report_extraneous_semicolons(p: &mut Parser, count: usize) {
    if count > 0 {
        p.error_diagnostic(DiagnosticKind::JExtraneousSemicolon);
    }
    for _ in 0..count {
        p.bump();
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
    let named = parse_name_ref(p, DiagnosticKind::JExpectedQualifiedName);
    // A type is imported from a package and a member from a type, so one name
    // alone is never enough (JLS 7.5).
    if named && !p.at(SyntaxKind::DOT) {
        p.missing_token_diagnostic(DiagnosticKind::JExpectedDot);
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
        ) || lookahead::is_modifier_keyword(kind)
    };
    let current = p.current();
    current == SyntaxKind::IMPORT_KW
        || declares(current)
        || lookahead::record_decl_at(p, 0, Scope::Unit)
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
