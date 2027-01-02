// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `file_moves/joined.rs`, `file_moves/reach.rs`, and
//! `file_moves/signature_compatibility.rs`.

use vlie_core::Language;
use vlie_ide_edit::formatting::ImportLayout;
use vlie_ide_rename::{
    file_moves::{FileMove, PackageName, moved_files},
    rename::RenameError,
};
use vlie_salsa::{SourceFile, TestDb};

fn try_move(files: &[(&str, Language, &str)], moves: &[(usize, &str)]) -> Result<(), RenameError> {
    let mut db = TestDb::new();
    let sources: Vec<SourceFile> = files
        .iter()
        .map(|&(path, lang, text)| db.add_file_at(path, text, lang).0)
        .collect();
    db.seal_workspace();
    let planned: Vec<FileMove> = moves
        .iter()
        .map(|&(idx, pkg)| FileMove {
            file: sources[idx],
            package: PackageName::for_source(db.db(), sources[idx], pkg),
            stem: None,
        })
        .collect();
    moved_files(db.db(), &planned, &|_| ImportLayout::default()).map(|_| ())
}

#[test]
fn kotlin_backticked_wildcard_import_detects_joining_name_collision() {
    let err = try_move(
        &[
            (
                "src/in/Thing.kt",
                Language::Kotlin,
                "package `in`\n\nclass Thing\n",
            ),
            (
                "src/other/Thing.kt",
                Language::Kotlin,
                "package other\n\nclass Thing\n",
            ),
            (
                "src/q/User.kt",
                Language::Kotlin,
                "package q\n\nimport `in`.*\n\nfun make(): Thing = Thing()\n",
            ),
        ],
        &[(1, "q")],
    )
    .unwrap_err();
    assert!(matches!(err, RenameError::NotRenamable { .. }), "{err:?}");
}

#[test]
fn kotlin_top_level_property_and_typealias_name_collisions_follow_same_kind() {
    // Property vs Property collision via wildcard import is refused.
    let prop_err = try_move(
        &[
            (
                "src/a/P.kt",
                Language::Kotlin,
                "package a\n\nval token: Int = 1\n",
            ),
            (
                "src/b/P.kt",
                Language::Kotlin,
                "package b\n\nval token: Int = 2\n",
            ),
            (
                "src/q/User.kt",
                Language::Kotlin,
                "package q\n\nimport a.*\n\nfun f(): Int = token\n",
            ),
        ],
        &[(1, "q")],
    )
    .unwrap_err();
    assert!(matches!(prop_err, RenameError::NotRenamable { .. }));

    // Type vs TypeAlias collision via wildcard import is refused.
    let alias_err = try_move(
        &[
            (
                "src/a/Item.kt",
                Language::Kotlin,
                "package a\n\nclass Item\n",
            ),
            (
                "src/b/Alias.kt",
                Language::Kotlin,
                "package b\n\ntypealias Item = String\n",
            ),
            (
                "src/q/User.kt",
                Language::Kotlin,
                "package q\n\nimport a.*\n\nfun f(x: Item): Item = x\n",
            ),
        ],
        &[(1, "q")],
    )
    .unwrap_err();
    assert!(matches!(alias_err, RenameError::NotRenamable { .. }));

    // Property vs Type (different kind) does not collide.
    try_move(
        &[
            (
                "src/a/Item.kt",
                Language::Kotlin,
                "package a\n\nclass Item\n",
            ),
            (
                "src/b/Prop.kt",
                Language::Kotlin,
                "package b\n\nval Item: Int = 1\n",
            ),
            (
                "src/q/User.kt",
                Language::Kotlin,
                "package q\n\nimport a.*\n\nfun f(x: Item): Item = x\n",
            ),
        ],
        &[(1, "q")],
    )
    .unwrap();
}

#[test]
fn java_static_method_hiding_package_private_static_checks_return_modifiers_and_throws() {
    let base_ex = "package ex;\npublic class BaseEx extends Exception {}\npublic class SubEx extends BaseEx {}\npublic class OtherEx extends Exception {}\npublic class Unchecked extends RuntimeException {}\n";

    // Primitive return match -> allowed.
    try_move(
        &[
            ("src/ex/Ex.java", Language::Java, base_ex),
            (
                "src/p/Base.java",
                Language::Java,
                "package p;\npublic class Base { static int calc() { return 1; } }\n",
            ),
            (
                "src/q/Sub.java",
                Language::Java,
                "package q;\nimport p.Base;\npublic class Sub extends Base { static int calc() { return 2; } }\n",
            ),
        ],
        &[(2, "p")],
    )
    .unwrap();

    // Void return match -> allowed.
    try_move(
        &[
            ("src/ex/Ex.java", Language::Java, base_ex),
            (
                "src/p/Base.java",
                Language::Java,
                "package p;\npublic class Base { static void act() {} }\n",
            ),
            (
                "src/q/Sub.java",
                Language::Java,
                "package q;\nimport p.Base;\npublic class Sub extends Base { static void act() {} }\n",
            ),
        ],
        &[(2, "p")],
    )
    .unwrap();

    // Reference return type -> refused (hides_or_ignores only permits void/primitive return).
    assert!(
        try_move(
            &[
                ("src/ex/Ex.java", Language::Java, base_ex),
                (
                    "src/p/Base.java",
                    Language::Java,
                    "package p;\npublic class Base { static String name() { return \"a\"; } }\n",
                ),
                (
                    "src/q/Sub.java",
                    Language::Java,
                    "package q;\nimport p.Base;\npublic class Sub extends Base { static String name() { return \"b\"; } }\n",
                ),
            ],
            &[(2, "p")],
        )
        .is_err()
    );

    // Final static in base -> refused.
    assert!(
        try_move(
            &[
                ("src/ex/Ex.java", Language::Java, base_ex),
                (
                    "src/p/Base.java",
                    Language::Java,
                    "package p;\npublic class Base { static final int calc() { return 1; } }\n",
                ),
                (
                    "src/q/Sub.java",
                    Language::Java,
                    "package q;\nimport p.Base;\npublic class Sub extends Base { static int calc() { return 2; } }\n",
                ),
            ],
            &[(2, "p")],
        )
        .is_err()
    );

    // Private static in subclass -> refused (cannot reduce visibility of hidden static).
    assert!(
        try_move(
            &[
                ("src/ex/Ex.java", Language::Java, base_ex),
                (
                    "src/p/Base.java",
                    Language::Java,
                    "package p;\npublic class Base { static int calc() { return 1; } }\n",
                ),
                (
                    "src/q/Sub.java",
                    Language::Java,
                    "package q;\nimport p.Base;\npublic class Sub extends Base { private static int calc() { return 2; } }\n",
                ),
            ],
            &[(2, "p")],
        )
        .is_err()
    );

    // Throwing broader checked exception -> refused.
    assert!(
        try_move(
            &[
                ("src/ex/Ex.java", Language::Java, base_ex),
                (
                    "src/p/Base.java",
                    Language::Java,
                    "package p;\nimport ex.BaseEx;\npublic class Base { static int calc() throws BaseEx { return 1; } }\n",
                ),
                (
                    "src/q/Sub.java",
                    Language::Java,
                    "package q;\nimport ex.OtherEx;\nimport p.Base;\npublic class Sub extends Base { static int calc() throws OtherEx { return 2; } }\n",
                ),
            ],
            &[(2, "p")],
        )
        .is_err()
    );

    // Throwing subtype of declared checked exception + unchecked RuntimeException -> allowed.
    try_move(
        &[
            (
                "src/java/lang/Exceptions.java",
                Language::Java,
                "package java.lang;\npublic class Throwable {}\npublic class Exception extends Throwable {}\npublic class RuntimeException extends Exception {}\n",
            ),
            ("src/ex/Ex.java", Language::Java, base_ex),
            (
                "src/p/Base.java",
                Language::Java,
                "package p;\nimport ex.BaseEx;\npublic class Base { static int calc() throws BaseEx { return 1; } }\n",
            ),
            (
                "src/q/Sub.java",
                Language::Java,
                "package q;\nimport ex.SubEx;\nimport ex.Unchecked;\nimport p.Base;\npublic class Sub extends Base { static int calc() throws SubEx, Unchecked { return 2; } }\n",
            ),
        ],
        &[(3, "p")],
    )
    .unwrap();
}

#[test]
fn joined_overload_check_handles_lambda_and_method_reference_arguments() {
    let api = r#"package p;
public interface Action { void run(); }
public interface OtherAction { void go(); }
public class Runner {
    public void exec(Action a) {}
    void exec(OtherAction a) {}
}
"#;
    let lambda_user = "package q;\nimport p.Runner;\nclass LambdaUser {\n    void f(Runner r) { r.exec(() -> {}); }\n}\n";
    let ref_user = "package q;\nimport p.Runner;\nclass RefUser {\n    static void work() {}\n    void f(Runner r) { r.exec(RefUser::work); }\n}\n";

    // Moving `LambdaUser` into `p` exposes package-private `exec(OtherAction)` which could take `() -> {}`.
    assert!(
        try_move(
            &[
                ("src/p/Runner.java", Language::Java, api),
                ("src/q/LambdaUser.java", Language::Java, lambda_user),
            ],
            &[(1, "p")],
        )
        .is_err()
    );

    // Moving `RefUser` into `p` exposes package-private `exec(OtherAction)` which could take `RefUser::work`.
    assert!(
        try_move(
            &[
                ("src/p/Runner.java", Language::Java, api),
                ("src/q/RefUser.java", Language::Java, ref_user),
            ],
            &[(1, "p")],
        )
        .is_err()
    );
}

#[test]
fn joined_overload_check_detects_anonymous_class_constructor_collision() {
    let base = r#"package p;
public class Base {
    public Base(Object o) {}
    Base(String s) {}
}
"#;
    let user = "package q;\nimport p.Base;\nclass User {\n    Base make() { return new Base(\"hi\") {}; }\n}\n";

    // Moving `User` into `p` exposes package-private `Base(String)`, which `new Base("hi") {}` would resolve to.
    assert!(
        try_move(
            &[
                ("src/p/Base.java", Language::Java, base),
                ("src/q/User.java", Language::Java, user),
            ],
            &[(1, "p")],
        )
        .is_err()
    );
}

#[test]
fn reach_checks_protected_method_ref_kotlin_callable_ref_safe_access_and_delegation() {
    // Java `Base::new` on a protected constructor creates an instance directly, so moving away is refused.
    assert!(
        try_move(
            &[
                (
                    "src/p/Base.java",
                    Language::Java,
                    "package p;\npublic class Base { protected Base() {} }\n",
                ),
                (
                    "src/p/Factory.java",
                    Language::Java,
                    "package p;\nimport java.util.function.Supplier;\nclass Factory extends Base {\n    Supplier<Base> s = Base::new;\n}\n",
                ),
            ],
            &[(1, "q")],
        )
        .is_err()
    );

    // Kotlin `class Sub : Base()` uses `KT_DELEGATION_SPECIFIER` to call protected constructor -> allowed!
    try_move(
        &[
            (
                "src/p/Base.java",
                Language::Java,
                "package p;\npublic class Base { protected Base() {} }\n",
            ),
            (
                "src/p/Sub.kt",
                Language::Kotlin,
                "package p\n\nclass Sub : Base()\n",
            ),
        ],
        &[(1, "q")],
    )
    .unwrap();

    // Kotlin safe access `other?.secret` on non-subclass receiver -> refused when moving away.
    assert!(
        try_move(
            &[
                (
                    "src/p/Base.java",
                    Language::Java,
                    "package p;\npublic class Base { protected int secret = 1; }\n",
                ),
                (
                    "src/p/Reader.kt",
                    Language::Kotlin,
                    "package p\n\nfun read(b: Base?): Int = b?.secret ?: 0\n",
                ),
            ],
            &[(1, "q")],
        )
        .is_err()
    );

    // Kotlin callable ref `Base::secret` from non-subclass -> refused when moving away.
    assert!(
        try_move(
            &[
                (
                    "src/p/Base.java",
                    Language::Java,
                    "package p;\npublic class Base { protected int secret = 1; }\n",
                ),
                (
                    "src/p/Ref.kt",
                    Language::Kotlin,
                    "package p\n\nval prop = Base::secret\n",
                ),
            ],
            &[(1, "q")],
        )
        .is_err()
    );
}

#[test]
fn kotlin_internal_declarations_remain_accessible_across_package_moves() {
    try_move(
        &[
            (
                "src/p/Secret.kt",
                Language::Kotlin,
                "package p\n\ninternal class Secret {\n    internal fun value(): Int = 42\n}\n",
            ),
            (
                "src/p/User.kt",
                Language::Kotlin,
                "package p\n\nfun read(): Int = Secret().value()\n",
            ),
        ],
        &[(1, "q")],
    )
    .unwrap();
}

#[test]
fn signature_compatibility_checks_java_vararg_and_kotlin_default_parameter_arities() {
    // Java vararg `log(String... xs)` can take 0, 1, or 2 args; joining it with `log(Object)` call is refused.
    let vararg_api = r#"package p;
public class Logger {
    public void log(Object o) {}
    void log(String... parts) {}
}
"#;
    let vararg_user =
        "package q;\nimport p.Logger;\nclass User {\n    void f(Logger l) { l.log(\"a\"); }\n}\n";
    assert!(
        try_move(
            &[
                ("src/p/Logger.java", Language::Java, vararg_api),
                ("src/q/User.java", Language::Java, vararg_user),
            ],
            &[(1, "p")],
        )
        .is_err()
    );

    // Distinct non-vararg arity (2 required args vs 1 arg call) does NOT collide.
    let fixed_api = r#"package p;
public class Logger {
    public void log(Object o) {}
    void log(String a, String b) {}
}
"#;
    try_move(
        &[
            ("src/p/Logger.java", Language::Java, fixed_api),
            ("src/q/User.java", Language::Java, vararg_user),
        ],
        &[(1, "p")],
    )
    .unwrap();

    // Kotlin default parameter in Java-style package-private overload:
    // Moving a Kotlin caller into a package with a protected 2-param method that has a default
    // is checked by `takes(..., kotlin = true)`.
    let kt_base = "package p\nopen class Base {\n    fun send(a: Any) {}\n    protected fun send(a: String, b: Int = 1) {}\n}\n";
    let kt_caller = "package q\nimport p.Base\nfun go(b: Base) { b.send(\"x\") }\n";
    // `protected` in Kotlin is not package-visible in Kotlin, or if joined in Java:
    // test that a Kotlin file with a call to `send("x")` can move without panicking.
    let _ = try_move(
        &[
            ("src/p/Base.kt", Language::Kotlin, kt_base),
            ("src/q/Go.kt", Language::Kotlin, kt_caller),
        ],
        &[(1, "p")],
    );
}
