// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::support::{assert_kinds, run, set_release};
use vlie_analysis_declarations_java::class_kind::ImplicitClassMainCheck;
use vlie_analysis_declarations_java::redeclaration::FileNameCheck;
use vlie_analysis_declarations_java::{in_unread_permits_clause, permits_clause_parsed};
use vlie_analysis_semantic_context::semantic::SemanticContext;
use vlie_core::JavaVersion;
use vlie_diagnostics::DiagnosticKind as K;
use vlie_syntax_kind::SyntaxKind as S;
use vlie_test_mocks::TestDb;

#[test]
fn ordinary_classes_including_malformed_names_are_never_implicit() {
    for (source, implicit_main, bad_file) in [
        ("class A {}", &[][..], &[][..]),
        ("class 123 {}", &[][..], &[][..]),
        ("class Outer { class Inner {} }", &[][..], &[][..]),
        ("class Outer { class 123 {} }", &[][..], &[][..]),
        ("void main() {}", &[][..], &[K::BadSourceFileName][..]),
        (
            "int helper() { return 1; }",
            &[K::ImplicitClassWithoutMain][..],
            &[K::BadSourceFileName][..],
        ),
        (
            "int value = 1;",
            &[K::ImplicitClassWithoutMain][..],
            &[K::BadSourceFileName][..],
        ),
    ] {
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at("/w/123.java", source, vlie_salsa::Language::Java);
        db.seal_workspace();
        assert_kinds(
            &run(&db, file, ImplicitClassMainCheck),
            implicit_main,
            source,
        );
        assert_kinds(&run(&db, file, FileNameCheck), bad_file, source);
    }
}

#[test]
fn permits_context_depends_on_the_project_release_and_ancestor() {
    let (mut db, file) =
        TestDb::single_java("sealed class A permits B {} final class B extends A {}");
    db.seal_workspace();
    for (version, parsed) in [(JavaVersion(8), false), (JavaVersion(17), true)] {
        set_release(&mut db, version);
        let cx = SemanticContext::new(db.db(), file);
        assert_eq!(permits_clause_parsed(&cx), parsed);
        let root = cx.cst_root();
        let list = root
            .descendants()
            .find(|node| node.kind() == S::PERMITS_LIST)
            .unwrap();
        let entry = list
            .children()
            .find(|node| node.kind() == S::CLASS_TYPE)
            .unwrap();
        assert_eq!(in_unread_permits_clause(&entry, &cx), !parsed);
        assert!(!in_unread_permits_clause(&root, &cx));
    }
}
