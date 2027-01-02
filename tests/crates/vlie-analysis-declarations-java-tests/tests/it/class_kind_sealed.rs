// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use crate::support::{assert_kinds, cases, diagnostic_text, run, set_release};
use vlie_analysis_declarations_java::class_kind::*;
use vlie_analysis_semantic_context::semantic::SemanticContext;
use vlie_analysis_semantic_context::semantic::common::{
    class_item_of, declared_class, java_declared_methods,
};
use vlie_core::JavaVersion;
use vlie_diagnostics::DiagnosticKind as K;
use vlie_syntax_kind::SyntaxKind as S;
use vlie_test_mocks::{ClassFileSpec, TestDb, class_file_bytes, install_class_archive};

#[test]
fn record_constructor_matches_components_and_override_validity_contracts() {
    let source = "\
        record R(int... x) { \
            R {} \
            R(int[] x, int extra) { this(x); } \
            public int clone() { return 0; } \
            public boolean equals(Object o) { return false; } \
        } \
        record Exact(int x) { Exact(int x) { this.x = x; } } \
        record Renamed(int x) { Renamed(int y) { this.x = y; } } \
        record Mistyped(Box<String> x) { Mistyped(Box<Object> x) { this.x = null; } } \
        class Box<T> {} \
        enum E { A; protected void finalize() {} void finalize(int n) {} void helper() {} } \
        class Plain { protected void finalize() {} }";
    let (mut db, file) = TestDb::single_java(source);
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public final class String {}");
    db.seal_workspace();

    let cx = SemanticContext::new(db.db(), file);
    let root = cx.cst_root();
    let records: Vec<_> = root
        .children()
        .filter(|n| n.kind() == S::RECORD_DECL)
        .collect();
    let ctors_of = |rec: &vlie_parse_queries::SyntaxNode| -> Vec<_> {
        rec.descendants()
            .filter(|n| n.kind() == S::CONSTRUCTOR_DECL)
            .collect()
    };
    let r_ctors = ctors_of(&records[0]);
    assert!(record_constructor_matches_components(
        &cx,
        &records[0],
        &r_ctors[0]
    ));
    assert!(!record_constructor_matches_components(
        &cx,
        &records[0],
        &r_ctors[1]
    ));
    assert!(record_constructor_matches_components(
        &cx,
        &records[1],
        &ctors_of(&records[1])[0]
    ));
    assert!(!record_constructor_matches_components(
        &cx,
        &records[2],
        &ctors_of(&records[2])[0]
    ));
    assert!(!record_constructor_matches_components(
        &cx,
        &records[3],
        &ctors_of(&records[3])[0]
    ));

    let r_tid = declared_class(&cx, &records[0]).unwrap();
    let r_cls = class_item_of(&cx, r_tid).unwrap();
    let r_methods = java_declared_methods(&cx, r_tid, &records[0]).unwrap();
    assert!(!valid_override_declaration(
        r_cls.kind,
        true,
        &r_methods[0].1
    ));
    assert!(valid_override_declaration(
        r_cls.kind,
        false,
        &r_methods[0].1
    ));
    assert!(valid_override_declaration(
        r_cls.kind,
        true,
        &r_methods[1].1
    ));

    let enum_node = root.children().find(|n| n.kind() == S::ENUM_DECL).unwrap();
    let e_tid = declared_class(&cx, &enum_node).unwrap();
    let e_cls = class_item_of(&cx, e_tid).unwrap();
    let e_methods = java_declared_methods(&cx, e_tid, &enum_node).unwrap();
    assert!(!valid_override_declaration(
        e_cls.kind,
        false,
        &e_methods[0].1
    ));
    assert!(valid_override_declaration(
        e_cls.kind,
        false,
        &e_methods[1].1
    ));
    assert!(valid_override_declaration(
        e_cls.kind,
        false,
        &e_methods[2].1
    ));

    let plain_node = root
        .children()
        .filter(|n| n.kind() == S::CLASS_DECL)
        .last()
        .unwrap();
    let p_tid = declared_class(&cx, &plain_node).unwrap();
    let p_cls = class_item_of(&cx, p_tid).unwrap();
    let p_methods = java_declared_methods(&cx, p_tid, &plain_node).unwrap();
    assert!(valid_override_declaration(
        p_cls.kind,
        false,
        &p_methods[0].1
    ));
}

#[test]
fn permits_clause_checks_bytecode_local_members_and_package_or_module_reachability() {
    // 1. Bytecode direct subtype vs bytecode non-subtype in the same package.
    let source = "package p; public sealed class Base permits Allowed, Unrelated {}";
    let (mut db, file) = TestDb::single_java(source);
    let allowed = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Allowed",
        super_internal: "p/Base",
        access_flags: 0x0011,
        ..Default::default()
    });
    let unrelated = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Unrelated",
        access_flags: 0x0011,
        ..Default::default()
    });
    install_class_archive(
        &mut db,
        "permits-bytecode.jar",
        &[
            ("p/Allowed.class", &allowed),
            ("p/Unrelated.class", &unrelated),
        ],
    );
    db.seal_workspace();
    let found = run(&db, file, InvalidPermitsClauseCheck);
    assert_kinds(&found, &[K::PermitsNonSubtype], source);
    assert_eq!(found[0].args[0], "Unrelated");

    // 2. Cross-package non-subtype in unnamed module reports package reachability first.
    let mut pkg_db = TestDb::new();
    let (sealed_file, sealed_id) = pkg_db.add_file_at(
        "/w/p/Shape.java",
        "package p; public sealed class Shape permits q.Foreign, q.Foreign {}",
        vlie_salsa::Language::Java,
    );
    let (_, foreign_id) = pkg_db.add_file_at(
        "/w/q/Foreign.java",
        "package q; public final class Foreign {}",
        vlie_salsa::Language::Java,
    );
    pkg_db.seal_workspace();
    let pkg_found = run(&pkg_db, sealed_file, InvalidPermitsClauseCheck);
    assert_kinds(
        &pkg_found,
        &[K::PermittedSubtypeInOtherPackage, K::PermitsEntryDuplicated],
        "cross-package permits",
    );

    // 3. Cross-module patch reports PermittedSubtypeInOtherModule, same-module patch is clean.
    let placements = vlie_salsa::ModulePlacements::new(
        pkg_db.db_mut(),
        BTreeMap::from([
            (
                sealed_id,
                vlie_salsa::ModulePlacement::Patch { name: "m.a".into() },
            ),
            (
                foreign_id,
                vlie_salsa::ModulePlacement::Patch { name: "m.b".into() },
            ),
        ]),
    );
    pkg_db.db_mut().set_module_placements(placements);
    assert_kinds(
        &run(&pkg_db, sealed_file, InvalidPermitsClauseCheck),
        &[K::PermittedSubtypeInOtherModule, K::PermitsEntryDuplicated],
        "cross-module permits",
    );

    // 4. Local-class sealed member and type-variable permits entries.
    cases(
        InvalidPermitsClauseCheck,
        &[
            (
                "class Outer { void run() { class Local { sealed interface S permits Good, Bad, S, Good {} enum Good implements S { A } enum Bad { A } } } }",
                &[
                    K::PermitsNonSubtype,
                    K::PermitsSelf,
                    K::PermitsEntryDuplicated,
                ],
            ),
            (
                "class Outer<T> { sealed class Inner permits T {} static sealed class StaticInner permits T {} }",
                &[K::PermitsTypeVariable],
            ),
        ],
    );
}

#[test]
fn indirectly_local_classes_records_and_interfaces_use_local_sealed_rule() {
    let source = "\
        sealed interface S permits Allowed {} \
        final class Allowed implements S { \
            void run() { \
                class Local { \
                    final class Nested implements S {} \
                    record Rec() implements S {} \
                    non-sealed interface SubI extends S {} \
                    enum En implements S { V } \
                } \
                Object anon = new Object() { \
                    final class InAnon implements S {} \
                }; \
            } \
        } \
        enum Holder { \
            ONE { \
                final class InConst implements S {} \
            }; \
        }";
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    let local_diags = run(&db, file, LocalAndEnumClassRulesCheck);
    assert_kinds(&local_diags, &[K::LocalClassExtendsSealed; 5], source);
    assert_eq!(
        local_diags
            .iter()
            .map(|d| diagnostic_text(source, d).trim())
            .collect::<Vec<_>>(),
        [
            "final class Nested",
            "record Rec",
            "non-sealed interface SubI",
            "final class InAnon",
            "final class InConst",
        ]
    );
    let illegal = run(&db, file, IllegalSealedSubtypeCheck);
    assert_kinds(&illegal, &[K::IllegalSealedSubtype], source);
    assert_eq!(illegal[0].args[0], "En");
}

#[test]
fn sealed_structure_covers_final_classes_interfaces_and_enum_constant_bodies() {
    cases(
        SealedStructureCheck,
        &[
            (
                "sealed interface S permits I, C {} interface I extends S {} final class C implements S {}",
                &[K::PermittedSubtypeNotClosed],
            ),
            (
                "sealed interface S permits I {} sealed interface I extends S permits C {} final class C implements I {}",
                &[],
            ),
            (
                "enum E { ONE {}; } class Sub extends E {}",
                &[K::PermittedSubtypeNotClosed],
            ),
            (
                "interface Plain {} non-sealed class C implements Plain {}",
                &[K::NonSealedWithoutSealedSupertype],
            ),
        ],
    );

    let unread_permits =
        "sealed class Base permits NonExistent {} final class Implied extends Base {}";
    let (mut db, file) = TestDb::single_java(unread_permits);
    db.seal_workspace();
    set_release(&mut db, JavaVersion(14));
    assert!(run(&db, file, SealedStructureCheck).is_empty());

    let empty_below_15 = "sealed class Alone permits Implied {} final class Implied {}";
    db.set_file_text(file, empty_below_15);
    assert_kinds(
        &run(&db, file, SealedStructureCheck),
        &[K::SealedTypeWithoutSubtypes],
        empty_below_15,
    );
}

#[test]
fn implicit_class_main_checks_visibility_modifiers_and_arity() {
    for (source, expected) in [
        ("private void main() {}", &[K::ImplicitClassWithoutMain][..]),
        ("protected void main() {}", &[][..]),
        ("public static void main(String[] args) {}", &[][..]),
        (
            "void main(String[] a, String[] b) {}",
            &[K::ImplicitClassWithoutMain][..],
        ),
        (
            "void main(int[] args) {}",
            &[K::ImplicitClassWithoutMain][..],
        ),
        (
            "private void main() {} void main(String[] args) {}",
            &[][..],
        ),
    ] {
        let (mut db, file) = TestDb::single_java(source);
        db.add_java("package java.lang; public final class String {}");
        db.seal_workspace();
        assert_kinds(&run(&db, file, ImplicitClassMainCheck), expected, source);
    }
}

#[test]
fn record_canonical_and_noncanonical_constructors_cover_super_delegation_and_nested_returns() {
    cases(
        RecordMemberCheck,
        &[
            (
                "record R(int x) { R() { super(); } }",
                &[K::NonCanonicalConstructorWithoutDelegation],
            ),
            (
                "record R(int x) { R { Object o = new Object() { int f() { return 1; } }; } }",
                &[],
            ),
            (
                "record R(int x) { R { if (x < 0) { return; } } }",
                &[K::CompactConstructorReturns],
            ),
            (
                "record R(int x) { public void x() {} }",
                &[K::InvalidRecordAccessor],
            ),
            (
                "class Box<T> {} record R(Box<Missing> x) { R(Box<OtherMissing> x) { this.x = x; } }",
                &[K::CanonicalConstructorParameterTypes],
            ),
        ],
    );
}
