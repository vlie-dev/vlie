// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Edge-case tests for `file_moves/reach.rs` (package-private/protected access,
//! implicit constructors, body-class overrides) and `file_moves/modules.rs`
//! (multi-target `exports`/`opens`, `uses`/`provides`, partial package moves).

use smol_str::SmolStr;
use vlie_core::Language;
use vlie_ide_edit::{
    formatting::ImportLayout,
    transaction::{RefactoringTransaction, apply},
};
use vlie_ide_rename::{
    file_moves::{FileMove, PackageName, moved_files},
    rename::RenameError,
};
use vlie_salsa::{SourceFile, TestDb};

fn applied(db: &TestDb, tx: &RefactoringTransaction, files: &[SourceFile]) -> Vec<String> {
    files
        .iter()
        .map(|file| {
            let id = file.file_id(db.db());
            let text = file.content(db.db());
            match tx.file_edits.iter().find(|e| e.file == id) {
                Some(edit) => apply(text, &edit.edits),
                None => text.to_string(),
            }
        })
        .collect()
}

fn try_move(
    files: &[(&str, Language, &str)],
    moves: &[(usize, Option<&str>, Option<&str>)],
) -> Result<Vec<String>, RenameError> {
    let mut db = TestDb::new();
    let sources: Vec<SourceFile> = files
        .iter()
        .map(|&(path, lang, text)| db.add_file_at(path, text, lang).0)
        .collect();
    db.seal_workspace();
    let planned: Vec<FileMove> = moves
        .iter()
        .map(|&(idx, pkg, stem)| FileMove {
            file: sources[idx],
            package: pkg.map(|p| PackageName::for_source(db.db(), sources[idx], p).unwrap()),
            stem: stem.map(SmolStr::from),
        })
        .collect();
    let tx = moved_files(db.db(), &planned, &|_| ImportLayout::default())?;
    Ok(applied(&db, &tx, &sources))
}

#[test]
fn moving_away_from_package_private_constructor_via_explicit_or_implicit_super_is_refused() {
    let base = "package p;\npublic class Base {\n    Base() {}\n}\n";
    let explicit_sub =
        "package p;\npublic class ExplicitSub extends Base {\n    ExplicitSub() { super(); }\n}\n";
    let implicit_sub = "package p;\npublic class ImplicitSub extends Base {}\n";

    assert!(
        try_move(
            &[
                ("src/p/Base.java", Language::Java, base),
                ("src/p/ExplicitSub.java", Language::Java, explicit_sub),
            ],
            &[(1, Some("q"), None)],
        )
        .is_err()
    );

    assert!(
        try_move(
            &[
                ("src/p/Base.java", Language::Java, base),
                ("src/p/ImplicitSub.java", Language::Java, implicit_sub),
            ],
            &[(1, Some("q"), None)],
        )
        .is_err()
    );
}

#[test]
fn moving_away_from_protected_constructor_via_super_or_anonymous_subclass_is_allowed() {
    let base = "package p;\npublic class Base {\n    protected Base() {}\n}\n";
    let sub = "package p;\npublic class Sub extends Base {\n    public Sub() { super(); }\n}\n";
    let anon = "package p;\npublic class Maker {\n    Base make() { return new Base() {}; }\n}\n";

    try_move(
        &[
            ("src/p/Base.java", Language::Java, base),
            ("src/p/Sub.java", Language::Java, sub),
        ],
        &[(1, Some("q"), None)],
    )
    .unwrap();

    // An anonymous subclass is a subclass, so `new Base() {}` still reaches `protected Base()`.
    try_move(
        &[
            ("src/p/Base.java", Language::Java, base),
            ("src/p/Maker.java", Language::Java, anon),
        ],
        &[(1, Some("q"), None)],
    )
    .unwrap();
}

#[test]
fn moving_away_from_package_private_override_in_local_or_anonymous_class_is_refused() {
    let base = "package p;\npublic class Base {\n    void hook() {}\n}\n";
    let local_override = r#"package p;
public class Host {
    void f() {
        class Local extends Base {
            void hook() {}
        }
    }
}
"#;
    let anon_override = r#"package p;
public class Host2 {
    Base f() {
        return new Base() {
            void hook() {}
        };
    }
}
"#;

    assert!(
        try_move(
            &[
                ("src/p/Base.java", Language::Java, base),
                ("src/p/Host.java", Language::Java, local_override),
            ],
            &[(1, Some("q"), None)],
        )
        .is_err()
    );

    assert!(
        try_move(
            &[
                ("src/p/Base.java", Language::Java, base),
                ("src/p/Host2.java", Language::Java, anon_override),
            ],
            &[(1, Some("q"), None)],
        )
        .is_err()
    );
}

#[test]
fn protected_static_and_instance_member_access_rules_across_package_move() {
    let base = "package p;\npublic class Base {\n    protected static int STAT = 1;\n    protected int inst = 2;\n}\n";
    // Subclass accessing `STAT`, `this.inst`, `super.inst`, and `sub.inst` -> allowed!
    let good_sub = r#"package p;
public class GoodSub extends Base {
    int f(GoodSub s) {
        return Base.STAT + this.inst + super.inst + s.inst;
    }
}
"#;
    // Subclass accessing `inst` through a `Base`-typed receiver -> refused (JLS 6.6.2.1)!
    let bad_sub = r#"package p;
public class BadSub extends Base {
    int f(Base b) {
        return b.inst;
    }
}
"#;
    // Non-subclass accessing `Base.STAT` -> refused!
    let non_sub = r#"package p;
public class Outsider {
    int f() { return Base.STAT; }
}
"#;

    try_move(
        &[
            ("src/p/Base.java", Language::Java, base),
            ("src/p/GoodSub.java", Language::Java, good_sub),
        ],
        &[(1, Some("q"), None)],
    )
    .unwrap();

    assert!(
        try_move(
            &[
                ("src/p/Base.java", Language::Java, base),
                ("src/p/BadSub.java", Language::Java, bad_sub),
            ],
            &[(1, Some("q"), None)],
        )
        .is_err()
    );

    assert!(
        try_move(
            &[
                ("src/p/Base.java", Language::Java, base),
                ("src/p/Outsider.java", Language::Java, non_sub),
            ],
            &[(1, Some("q"), None)],
        )
        .is_err()
    );
}

#[test]
fn moving_away_from_package_private_top_level_class_is_refused() {
    let pkg_class = "package p;\nclass InternalOnly {}\n";
    let user = "package p;\npublic class User { InternalOnly ref; }\n";

    assert!(
        try_move(
            &[
                ("src/p/InternalOnly.java", Language::Java, pkg_class),
                ("src/p/User.java", Language::Java, user),
            ],
            &[(1, Some("q"), None)],
        )
        .is_err()
    );

    // Moving both together into `q` keeps package-private access intact.
    let ok = try_move(
        &[
            ("src/p/InternalOnly.java", Language::Java, pkg_class),
            ("src/p/User.java", Language::Java, user),
        ],
        &[(0, Some("q"), None), (1, Some("q"), None)],
    )
    .unwrap();
    assert!(ok[0].starts_with("package q;\n"));
    assert!(ok[1].starts_with("package q;\n"));
}

#[test]
fn module_exports_stays_unchanged_when_another_file_remains_in_package() {
    let out = try_move(
        &[
            (
                "src/module-info.java",
                Language::Java,
                "module app {\n    exports p;\n}\n",
            ),
            (
                "src/p/A.java",
                Language::Java,
                "package p;\npublic class A {}\n",
            ),
            (
                "src/p/B.java",
                Language::Java,
                "package p;\npublic class B {}\n",
            ),
        ],
        &[(1, Some("q"), None)],
    )
    .unwrap();

    // `B` remains in `p`, so `p` is not emptied and `exports p;` stays as written.
    assert_eq!(out[0], "module app {\n    exports p;\n}\n");
}

#[test]
fn module_exports_and_opens_of_same_package_both_update_and_multi_target_coverage_works() {
    // Both `exports p;` and `opens p;` rewrite when `p` empties into `q`.
    let both = try_move(
        &[
            (
                "src/module-info.java",
                Language::Java,
                "module app {\n    exports p;\n    opens p;\n}\n",
            ),
            (
                "src/p/A.java",
                Language::Java,
                "package p;\npublic class A {}\n",
            ),
        ],
        &[(1, Some("q"), None)],
    )
    .unwrap();
    assert_eq!(both[0], "module app {\n    exports q;\n    opens q;\n}\n");

    // `exports q to m1, m2;` covers `exports p to m1;` -> moving `p` into `q` drops `exports p to m1;`.
    let superset = try_move(
        &[
            (
                "src/module-info.java",
                Language::Java,
                "module app {\n    exports p to m1;\n    exports q to m2, m1;\n}\n",
            ),
            (
                "src/p/A.java",
                Language::Java,
                "package p;\npublic class A {}\n",
            ),
            (
                "src/q/B.java",
                Language::Java,
                "package q;\npublic class B {}\n",
            ),
        ],
        &[(1, Some("q"), None)],
    )
    .unwrap();
    assert_eq!(superset[0], "module app {\n    exports q to m2, m1;\n}\n");

    // `exports q to m1;` does NOT cover `exports p to m1, m2;` -> refused.
    let subset_err = try_move(
        &[
            (
                "src/module-info.java",
                Language::Java,
                "module app {\n    exports p to m1, m2;\n    exports q to m1;\n}\n",
            ),
            (
                "src/p/A.java",
                Language::Java,
                "package p;\npublic class A {}\n",
            ),
            (
                "src/q/B.java",
                Language::Java,
                "package q;\npublic class B {}\n",
            ),
        ],
        &[(1, Some("q"), None)],
    )
    .unwrap_err();
    assert_eq!(
        subset_err,
        RenameError::NotRenamable {
            reason: "a package into one that the module exports or opens to other modules",
        }
    );
}

#[test]
fn module_uses_and_provides_update_qualified_service_and_provider_class_names() {
    let out = try_move(
        &[
            (
                "src/module-info.java",
                Language::Java,
                "module app {\n    exports api;\n    uses api.Service;\n    provides api.Service with impl.ServiceImpl;\n}\n",
            ),
            (
                "src/api/Service.java",
                Language::Java,
                "package api;\npublic interface Service {}\n",
            ),
            (
                "src/impl/ServiceImpl.java",
                Language::Java,
                "package impl;\nimport api.Service;\npublic class ServiceImpl implements Service {}\n",
            ),
        ],
        &[(1, Some("spi"), None), (2, Some("provider"), None)],
    )
    .unwrap();

    assert_eq!(
        out[0],
        "module app {\n    exports spi;\n    uses spi.Service;\n    provides spi.Service with provider.ServiceImpl;\n}\n"
    );
}
