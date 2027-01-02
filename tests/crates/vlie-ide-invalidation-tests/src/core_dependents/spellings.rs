// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Dependent search through source and JVM spellings.

use super::*;

/// Java dependents may name an internal member only by its JVM name.
#[test]
fn kotlin_internal_module_names_in_dependent_search() {
    use std::{collections::BTreeMap, sync::Arc};
    use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions};

    let before = "package p\nclass A { internal fun echo(): Int = 0; internal val count: Int = 0 }";
    let after =
        "package p\nclass A { internal fun echo(): Long = 0; internal val count: Long = 0 }";
    let mut fixture = TestDb::new();
    let (_, kt_id) = fixture.add_file_at("p/A.kt", after, Language::Kotlin);
    let (_, java_id) = fixture.add_file_at(
        "p/B.java",
        "package p; class B { long f(Factory x) { return x.make().echo$core_lib(); } }",
        Language::Java,
    );
    let (_, accessor_id) = fixture.add_file_at(
        "p/C.java",
        "package p; class C { long f(Factory x) { return x.make().getCount$core_lib(); } }",
        Language::Java,
    );
    // As in the spelling-only tests below, the receiver type is deliberately
    // absent from the workspace. The Java callers never spell A.
    let _ = fixture.add_file_at(OTHER.0, OTHER.1, Language::Java);
    fixture.seal_workspace();
    let id = CompilationId {
        module: "core".into(),
        name: "main".into(),
    };
    let table = FileCompilations::builder(
        BTreeMap::from([
            (kt_id, id.clone()),
            (java_id, id.clone()),
            (accessor_id, id.clone()),
        ]),
        BTreeMap::from([(
            id,
            Compilation {
                kotlinc: Some(Arc::new(KotlincOptions::parse(&[
                    "-module-name=core-lib".to_string()
                ]))),
                ..Default::default()
            },
        )]),
    )
    .new(fixture.db());
    fixture.db_mut().set_file_compilations(table);
    let found = dependent_files(
        fixture.db(),
        &[ChangedFile {
            path: "p/A.kt".into(),
            before: Some(Arc::from(before)),
            after: Some(Arc::from(after)),
        }],
    );
    assert_eq!(found.files, [java_id, accessor_id]);
    assert!(found.whole_workspace_reason.is_none());
    let (_, reason) = search(&[("p/A.kt", Some(before), None)], &[OTHER]);
    assert_eq!(
        reason,
        Some(WholeWorkspaceReason::UnknownKotlinModule {
            path: "p/A.kt".into()
        })
    );
}

/// REQ-0734: each changed declaration is found by every name another
/// file spells it by, though the file doesn't spell its type.
#[test]
fn a_declaration_is_found_by_each_of_its_spellings() {
    let cases = [
        // A Kotlin property, its accessors and its file's facade.
        (
            "p/U.kt",
            "class U { var name = 1 }",
            "class U { var name = \"\" }",
            (
                "p/B.java",
                "class B { Object g(X x) { return x.u().getName(); } }",
            ),
        ),
        (
            "p/U.kt",
            "class U { var name = 1 }",
            "class U { val name = 1 }",
            ("p/B.java", "class B { void g(X x) { x.u().setName(1); } }"),
        ),
        (
            "p/users.kt",
            "fun find() = 1",
            "fun find() = 2L",
            ("p/B.java", "import static p.UsersKt.*; class B {}"),
        ),
        (
            "p/U.kt",
            "class U { @JvmName(\"run\") fun go() {} }",
            "class U { @JvmName(\"run\") fun go(x: Int) {} }",
            ("p/B.java", "class B { void g(X x) { x.u().run(); } }"),
        ),
        // A Java accessor Kotlin reads as a property.
        (
            "p/U.java",
            "class U { int getName() { return 1; } }",
            "class U { long getName() { return 1; } }",
            ("p/b.kt", "fun g(x: X) = x.u().name"),
        ),
        // An accessor an extension generates.
        (
            "p/U.java",
            "@Data class U { private int name; }",
            "@Data class U { private long name; }",
            (
                "p/B.java",
                "class B { Object g(X x) { return x.u().getName(); } }",
            ),
        ),
        (
            "p/U.java",
            "class U { @Getter Boolean isOpen; }",
            "class U { @Getter String isOpen; }",
            (
                "p/B.java",
                "class B { Object g(X x) { return x.u().getIsOpen(); } }",
            ),
        ),
        (
            "p/U.java",
            "class U { @Setter boolean isOpen; }",
            "class U { @Setter int isOpen; }",
            (
                "p/B.java",
                "class B { void g(X x) { x.u().setOpen(true); } }",
            ),
        ),
        (
            "p/U.java",
            "class U { @With int size; }",
            "class U { @With long size; }",
            (
                "p/B.java",
                "class B { U g(X x) { return x.u().withSize(1); } }",
            ),
        ),
        // The members of a data class and of a record.
        (
            "p/U.kt",
            "data class U(val a: Int, val b: Long)",
            "data class U(val b: Long, val a: Int)",
            ("p/b.kt", "fun g(x: X) { val (c, d) = x.u() }"),
        ),
        (
            "p/U.kt",
            "data class U(val a: Int)",
            "data class U(val a: Long)",
            ("p/b.kt", "fun g(x: X) = x.u().copy(1)"),
        ),
        (
            "p/U.java",
            "record U(int a) {}",
            "record U(long a) {}",
            ("p/B.java", "class B { int g(X x) { return x.u().a(); } }"),
        ),
        // An exhaustive switch spells the constants beside the new one.
        (
            "p/U.java",
            "enum U { ONE, TWO }",
            "enum U { ONE, TWO, THREE }",
            (
                "p/B.java",
                "class B { int g(X x) { return switch (x.u()) { case ONE -> 1; case TWO -> 2; }; } }",
            ),
        ),
        // An implementor spells the interface alone.
        (
            "p/U.java",
            "interface U { default void f() {} }",
            "interface U { void f(); }",
            ("p/B.java", "class B implements U {}"),
        ),
        // A constructor.
        (
            "p/U.java",
            "class U { U() {} }",
            "class U { U(int x) {} }",
            ("p/B.java", "class B { Object o = new U(); }"),
        ),
        // An override of an operator, which spells no `operator`.
        (
            "p/U.kt",
            "class U : L { override fun get(i: Int) = 1 }",
            "class U : L { override fun get(i: Int) = 2L }",
            ("p/b.kt", "fun g(x: X) = x.u()[0]"),
        ),
    ];
    for (path, before, after, user) in cases {
        assert_eq!(
            edit(path, before, after, &[user, OTHER]),
            [user.0],
            "{before} -> {after}"
        );
    }
}

#[test]
fn source_names_do_not_invent_removed_internal_module_suffixes_for_top_level_declarations() {
    let text = Some("package p\ninternal fun utility() = 1\ninternal val value = 2");
    let users = [
        (
            "p/User.java",
            "package p; class User { Object x = OldKt.utility(); }",
        ),
        OTHER,
    ];
    let (paths, reason) = search(&[("p/Old.kt", text, None)], &users);
    assert_eq!(paths, ["p/User.java"]);
    assert_eq!(reason, None);
}

#[test]
fn a_plain_java_field_does_not_invent_extension_generated_spellings() {
    let before = "class A { int count; }";
    let after = "class A { long count; }";
    let users = [
        (
            "B.java",
            "class B { long f(Api x) { return x.value().getCount(); } }",
        ),
        (
            "C.java",
            "class C { long f(Api x) { return x.value().count; } }",
        ),
        OTHER,
    ];
    assert_eq!(edit("A.java", before, after, &users), ["C.java"]);
    assert_eq!(
        edit(
            "A.java",
            "@Getter class A { int count; }",
            "@Getter class A { long count; }",
            &users
        ),
        ["B.java", "C.java"]
    );
}

#[test]
fn companion_and_named_object_functions_keep_their_projected_names() {
    let cases = [
        (
            "class Owner { companion object { @JvmName(\"build\") fun make() = 1 } }",
            "class Owner { companion object { @JvmName(\"build\") fun make() = 1L } }",
        ),
        (
            "object Owner { @JvmName(\"build\") fun make() = 1 }",
            "object Owner { @JvmName(\"build\") fun make() = 1L }",
        ),
    ];
    for (before, after) in cases {
        let user = (
            "B.java",
            "class B { Object f(Api a) { return a.factory().build(); } }",
        );
        assert_eq!(edit("Owner.kt", before, after, &[user, OTHER]), ["B.java"]);
    }
}
