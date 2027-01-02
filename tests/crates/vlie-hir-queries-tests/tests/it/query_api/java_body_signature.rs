// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_salsa::TestDb;

use vlie_hir_queries::java_body_class_signatures;

#[test]
fn java_body_class_signatures_preserves_parameterized_outer_qualifier() {
    let source = "\
class Outer<T> {
    class Inner {}
    void m() {
        class Local {
            Outer<String>.Inner f;
        }
    }
}
";
    let (mut db, sf) = TestDb::single_java(source);
    db.seal_workspace();
    let sigs = java_body_class_signatures(db.db(), sf);
    assert_eq!(sigs.len(), 1);
    let paths: Vec<Vec<&str>> = sigs[0]
        .1
        .iter()
        .map(|sig| sig.names.iter().map(SmolStr::as_str).collect())
        .collect();
    assert!(
        paths.contains(&vec!["Outer", "Inner"]),
        "expected Outer.Inner in {paths:?}"
    );
    assert!(
        paths.contains(&vec!["String"]),
        "expected type argument String in {paths:?}"
    );
}

#[test]
fn kotlin_file_has_no_java_body_class_signatures() {
    let log = crate::query_log::QueryLog::default();
    let mut fixture = log.database();
    let (file, _) = fixture.add_kotlin("fun f() { class Local(val s: String) }");
    fixture.seal_workspace();
    log.start();
    assert!(java_body_class_signatures(fixture.db(), file).is_empty());
    assert_eq!(log.executions("function_body"), 0);
}

#[test]
fn record_recovery_ignores_illegal_extends_and_keeps_component_and_member_types() {
    use vlie_hir_queries::BodyClassSignaturePlace;
    let (mut fixture, file) = TestDb::single_java(
        "class C { void f() { record R(Component value) extends IllegalBase implements Marker { Member get() { return null; } } } }",
    );
    fixture.seal_workspace();
    let signatures = java_body_class_signatures(fixture.db(), file);
    assert_eq!(signatures.len(), 1);
    let members = signatures[0]
        .1
        .iter()
        .map(|sig| {
            assert_eq!(sig.names.len(), 1);
            (sig.names[0].as_str(), sig.place)
        })
        .collect::<Vec<_>>();
    assert_eq!(
        members,
        [
            ("Marker", BodyClassSignaturePlace::SupertypeClause),
            ("Component", BodyClassSignaturePlace::Member),
            ("Member", BodyClassSignaturePlace::Member),
        ]
    );
}

#[test]
fn local_enum_members_and_interface_supertype_are_part_of_the_signature() {
    use vlie_hir_queries::BodyClassSignaturePlace;
    let (mut fixture, file) = TestDb::single_java(
        "class C { void f() { enum E implements Marker { A; Member get() { return null; } } interface I extends Parent { Result method(); } } }",
    );
    fixture.seal_workspace();
    let signatures = java_body_class_signatures(fixture.db(), file);
    assert_eq!(signatures.len(), 2);
    let names = |index: usize| {
        signatures[index]
            .1
            .iter()
            .map(|sig| {
                assert_eq!(sig.names.len(), 1);
                (sig.names[0].as_str(), sig.place)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(0),
        [
            ("Marker", BodyClassSignaturePlace::SupertypeClause),
            ("Member", BodyClassSignaturePlace::Member),
        ]
    );
    assert_eq!(
        names(1),
        [
            ("Parent", BodyClassSignaturePlace::SupertypeClause),
            ("Result", BodyClassSignaturePlace::Member),
        ]
    );
}
