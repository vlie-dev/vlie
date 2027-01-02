// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The names a file's imports bring into every scope of it.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{FunctionLoc, function_body};
use vlie_name_completion::CompletionCandidateKind;
use vlie_name_resolution::{Namespace, ResolvedName, file_import_map};
use vlie_salsa::Language::{Java, Kotlin};
use vlie_salsa::TestDb;

use crate::common::{
    files, func_loc, named_here, resolve_name_in_body, visible_here, visible_names_at,
};

#[test]
fn visible_names_includes_explicit_import_types() {
    let mut db = TestDb::new();
    db.add_java("package com.example; public class Foo {}");
    let (sf, _) = db.add_java("package other; import com.example.Foo; class Bar { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);

    let result = visible_names_at(db.db(), func, bws.scopes.root, Namespace::Type, None);
    let names: Vec<_> = result.iter().map(|c| c.name.as_str()).collect();
    assert!(
        names.contains(&"Foo"),
        "expected Foo from explicit import, got {names:?}"
    );
}

#[test]
fn visible_names_star_import_types_included() {
    let mut db = TestDb::new();
    db.add_java("package com.example; public class Foo {}");
    let (sf, _) = db.add_java("package other; import com.example.*; class Bar { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);

    let result = visible_names_at(db.db(), func, bws.scopes.root, Namespace::Type, None);
    let names: Vec<_> = result.iter().map(|c| c.name.as_str()).collect();
    assert!(
        names.contains(&"Foo"),
        "expected Foo from star import, got {names:?}"
    );
}

#[test]
fn a_value_import_does_not_hide_a_type_of_the_same_name() {
    // A name another namespace claims first leaves the candidate of the
    // namespace asked for in place: the static field `Item` is no type, so
    // the type `Item` the star import brings in stays visible as one.
    let mut db = TestDb::new();
    db.add_java("package a; public class Consts { public static int Item; }");
    db.add_java("package b; public class Item {}");
    let (sf, _) = db
        .add_java("package c; import static a.Consts.Item; import b.*; class User { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let types = visible_names_at(
        db.db(),
        func,
        bws.scopes.root,
        Namespace::Type,
        Some("Item"),
    );
    assert!(
        types
            .iter()
            .any(|c| c.name == "Item" && matches!(c.kind, CompletionCandidateKind::Type(_))),
        "{types:?}"
    );
    let values = visible_names_at(
        db.db(),
        func,
        bws.scopes.root,
        Namespace::Value,
        Some("Item"),
    );
    assert!(
        values
            .iter()
            .any(|c| c.name == "Item" && matches!(c.kind, CompletionCandidateKind::Member { .. })),
        "{values:?}"
    );
}

#[test]
fn script_owned_names_resolve_and_are_visible() {
    let mut db = TestDb::new();
    let (sf, _) = db.add_file_lang(
        "val seed = 1\nfun helper() = seed\nfun read() = helper()",
        vlie_core::Language::KotlinScript,
    );
    db.seal_workspace();
    let file = sf.file_id(db.db());
    let imports = file_import_map(db.db(), sf);
    for (name, item_index, expected) in [
        (
            "seed",
            0,
            ResolvedName::ScriptProperty {
                file,
                item_index: 0,
            },
        ),
        (
            "helper",
            1,
            ResolvedName::TopLevelFn {
                file,
                item_index: 1,
            },
        ),
    ] {
        let func = FunctionLoc::of_member(db.db(), file, ItemLoc::top_level(item_index + 1), 0);
        let body = function_body(db.db(), func);
        let scope = body.scopes.root;
        let found = resolve_name_in_body(
            db.db(),
            &imports,
            func,
            &body,
            scope,
            name,
            Namespace::Value,
        );
        assert_eq!(found.as_slice(), &[expected], "{name}");
        let visible = visible_names_at(db.db(), func, scope, Namespace::Value, Some(name));
        assert_eq!(visible.len(), 1, "{name}: {visible:?}");
        assert_eq!(
            visible[0].kind,
            CompletionCandidateKind::TopLevel { file, item_index }
        );
    }
}

#[test]
fn module_import_lists_jdk_types_below_explicit_imports() {
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let mut db = TestDb::new();
    let cp = vlie_salsa::ClasspathInput::new(db.db(), Arc::from(std::slice::from_ref(jdk)));
    db.db_mut().set_classpath(cp);
    db.add_java("package p; public class List {}");
    let base = db
        .add_java("import module java.base; class A { void f() {} }")
        .0;
    let shadow = db
        .add_java("import module java.base; import p.List; class B { void f() {} }")
        .0;
    db.seal_workspace();
    for (sf, expected) in [(base, "java.util"), (shadow, "p")] {
        let func = func_loc(&db, sf, 0);
        let body = function_body(db.db(), func);
        let scope = body.scopes.root;
        let visible = visible_names_at(db.db(), func, scope, Namespace::Type, Some("List"));
        let types: Vec<_> = visible.iter().filter(|c| c.name == "List").collect();
        assert_eq!(types.len(), 1, "{expected}: {types:?}");
        let CompletionCandidateKind::Type(t) = types[0].kind else {
            panic!("{types:?}")
        };
        assert_eq!(t.fqn(db.db()).package.as_str(), expected);
    }
}

#[test]
fn visible_names_static_star_import_excludes_same_file_private_and_cross_package_protected() {
    let mut db = TestDb::new();
    db.add_java(
        "package lib;\n\
         public class Lib {\n\
             protected static int PROT = 1;\n\
             public static int PUB = 2;\n\
         }\n",
    );
    let (sf, _) = db.add_java(
        "package app;\n\
         import static app.Host.*;\n\
         import static lib.Lib.*;\n\
         class Host {\n\
             private static int SECRET = 1;\n\
             public static int OPEN = 2;\n\
         }\n\
         class Use { void m() {} }\n",
    );
    db.seal_workspace();

    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(1), 0);
    let body = function_body(db.db(), func);
    let names: Vec<SmolStr> =
        visible_names_at(db.db(), func, body.scopes.root, Namespace::Value, None)
            .into_iter()
            .map(|c| c.name)
            .collect();
    assert!(names.iter().any(|n| n == "OPEN"), "{names:?}");
    assert!(names.iter().any(|n| n == "PUB"), "{names:?}");
    assert!(
        !names.iter().any(|n| n == "SECRET"),
        "same-file private static member must not appear via static star import: {names:?}"
    );
    assert!(
        !names.iter().any(|n| n == "PROT"),
        "cross-package protected static member must not appear via static star import: {names:?}"
    );
}

#[test]
fn visible_names_diamond_hiding_uses_exact_path_intersection() {
    let mut db = TestDb::new();
    // Case 1: `Top { A, B }`, `Left extends Top { A }`, `Right extends Top { B }`,
    // `Bottom extends Left, Right` -> neither `A` nor `B` uniquely offered.
    db.add_java(
        "package d1;\n\
         public interface Top { interface A {} interface B {} }\n\
         public interface Left extends Top { interface A {} }\n\
         public interface Right extends Top { interface B {} }\n\
         public interface Bottom extends Left, Right {}\n",
    );
    let (use1, _) = db.add_java(
        "package u1;\n\
         import static d1.Bottom.*;\n\
         class Use { void m() {} }\n",
    );

    // Case 2: `Top { X }`, `Base implements Top { private static class X {} }`,
    // `Right extends Top { interface Y {} }`, `Sub extends Base implements Right`
    // -> `Top.X` IS uniquely offered via `Right`.
    db.add_java(
        "package d2;\n\
         public interface Top { interface X {} }\n\
         public class Base implements Top { private static class X {} }\n\
         public interface Right extends Top { interface Y {} }\n\
         public class Sub extends Base implements Right {}\n",
    );
    let (use2, _) = db.add_java(
        "package u2;\n\
         import static d2.Sub.*;\n\
         class Use { void m() {} }\n",
    );

    // Case 3: Field diamond (`Left` private static int X, `Right` int Y,
    // `Top` int X) -> `Top.X` IS uniquely visible via `Right` (both in static
    // star import and in local-class capture shadowing).
    db.add_java(
        "package d3;\n\
         public interface Top { int X = 1; }\n\
         public class Left implements Top { private static int X = 2; }\n\
         public interface Right extends Top { int Y = 3; }\n\
         public class Sub extends Left implements Right {}\n",
    );
    let (use3, _) = db.add_java(
        "package u3;\n\
         import static d3.Sub.*;\n\
         class Use { void m() {} }\n",
    );
    let (use3_local, _) = db.add_java(
        "package u3l;\n\
         import d3.Left;\n\
         import d3.Right;\n\
         class Host {\n\
             void outer() {\n\
                 int X = 99;\n\
                 class Local extends Left implements Right {\n\
                     int read() { return X; }\n\
                 }\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db_ref = db.db();

    // Verify Case 1: neither A nor B is uniquely offered.
    let f1 = FunctionLoc::of_member(db_ref, use1.file_id(db_ref), ItemLoc::top_level(0), 0);
    let b1 = function_body(db_ref, f1);
    let types1: Vec<SmolStr> = visible_names_at(db_ref, f1, b1.scopes.root, Namespace::Type, None)
        .into_iter()
        .map(|c| c.name)
        .collect();
    assert!(
        !types1.iter().any(|n| n == "A"),
        "A is ambiguous across Left.A and Top.A via Right: {types1:?}"
    );
    assert!(
        !types1.iter().any(|n| n == "B"),
        "B is ambiguous across Right.B and Top.B via Left: {types1:?}"
    );

    // Verify Case 2: Top.X IS uniquely offered via Right (alongside Right.Y).
    let f2 = FunctionLoc::of_member(db_ref, use2.file_id(db_ref), ItemLoc::top_level(0), 0);
    let b2 = function_body(db_ref, f2);
    let cands2 = visible_names_at(db_ref, f2, b2.scopes.root, Namespace::Type, None);
    let x2 = cands2
        .iter()
        .find(|c| c.name == "X")
        .expect("Top.X must be uniquely offered via Right");
    match x2.kind {
        CompletionCandidateKind::Type(tid) => {
            assert_eq!(tid.fqn(db_ref).display(), "d2.Top.X");
        }
        ref other => panic!("expected Type(d2.Top.X), got {other:?}"),
    }
    assert!(cands2.iter().any(|c| c.name == "Y"));

    // Verify Case 3a: static star import offers Top.X via Right.
    let f3 = FunctionLoc::of_member(db_ref, use3.file_id(db_ref), ItemLoc::top_level(0), 0);
    let b3 = function_body(db_ref, f3);
    let cands3 = visible_names_at(db_ref, f3, b3.scopes.root, Namespace::Value, None);
    let x3 = cands3
        .iter()
        .find(|c| c.name == "X")
        .expect("d3.Top.X must be visible via Right in static star import");
    match x3.kind {
        CompletionCandidateKind::Member { owner, .. } => {
            assert_eq!(owner.fqn(db_ref).display(), "d3.Top");
        }
        ref other => panic!("expected Member on d3.Top, got {other:?}"),
    }

    // Verify Case 3b: local class `collect_layer_variable_members` resolves X to
    // `d3.Top.X` (shadowing captured local `int X = 99`).
    let outer_f =
        FunctionLoc::of_member(db_ref, use3_local.file_id(db_ref), ItemLoc::top_level(0), 0);
    let local_read = outer_f.child(
        db_ref,
        vlie_hir_queries::InnerStep {
            class: vlie_hir_queries::InnerClass::Local(0),
            member: vlie_hir_queries::InnerMember::Method(0),
        },
    );
    let local_body = function_body(db_ref, local_read);
    let cands3l = visible_names_at(
        db_ref,
        local_read,
        local_body.scopes.root,
        Namespace::Value,
        None,
    );
    let x3l = cands3l
        .iter()
        .find(|c| c.name == "X")
        .expect("X must be visible in Local.read");
    match x3l.kind {
        CompletionCandidateKind::Member { owner, .. } => {
            assert_eq!(owner.fqn(db_ref).display(), "d3.Top");
        }
        ref other => panic!("expected Member on d3.Top shadowing captured local, got {other:?}"),
    }
}

#[test]
fn explicit_import_visible_names_are_sorted_deterministically() {
    let mut db = TestDb::new();
    for name in ["Zebra", "Alpha", "Middle", "Beta", "Gamma", "Delta"] {
        db.add_java(&format!("package lib; public class {name} {{}}"));
    }
    let (sf, _) = db.add_java(
        "package app; \
         import lib.Zebra; import lib.Alpha; import lib.Middle; \
         import lib.Beta; import lib.Gamma; import lib.Delta; \
         class User { void m() {} }",
    );
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let names: Vec<SmolStr> =
        visible_names_at(db.db(), func, bws.scopes.root, Namespace::Type, None)
            .into_iter()
            .filter(|c| {
                matches!(
                    c.name.as_str(),
                    "Zebra" | "Alpha" | "Middle" | "Beta" | "Gamma" | "Delta"
                )
            })
            .map(|c| c.name)
            .collect();
    assert_eq!(
        names,
        vec!["Alpha", "Beta", "Delta", "Gamma", "Middle", "Zebra"],
        "explicit import candidates must not depend on FxHashMap bucket order"
    );
}

#[test]
fn java_star_imports_list_what_the_class_declares_or_inherits() {
    let mut db = TestDb::new();
    db.add_java(
        "package lib; \
         public class Base { \
             public static int INHERITED_CONST = 1; \
             public static int HIDDEN_CONST = 2; \
             protected static class ProtNested {} \
         } \
         public class Outer extends Base { \
             private static int HIDDEN_CONST = 3; \
             public static class DirectNested {} \
         }",
    );
    let (sf, _) = db.add_java(
        "package app; \
         import lib.Outer.*; \
         import static lib.Outer.*; \
         class User { void m() {} }",
    );
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let names = |ns| -> Vec<SmolStr> {
        visible_names_at(db.db(), func, bws.scopes.root, ns, None)
            .into_iter()
            .map(|c| c.name)
            .collect()
    };
    let values = names(Namespace::Value);
    assert!(values.iter().any(|n| n == "INHERITED_CONST"), "{values:?}");
    assert!(
        !values.iter().any(|n| n == "HIDDEN_CONST"),
        "private static field in Outer must hide Base.HIDDEN_CONST in completion: {values:?}"
    );
    let types = names(Namespace::Type);
    assert!(types.iter().any(|n| n == "DirectNested"), "{types:?}");
    assert!(
        !types.iter().any(|n| n == "ProtNested"),
        "cross-package protected member type must not appear in completion: {types:?}"
    );
}

#[test]
fn a_type_star_import_lists_a_binary_nested_type() {
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let mut db = TestDb::new();
    let cp = vlie_salsa::ClasspathInput::new(db.db(), Arc::from(std::slice::from_ref(jdk)));
    db.db_mut().set_classpath(cp);
    let (user, _) = db.add_java("package app; import java.util.Map.*; class User { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, user, 0);
    let bws = function_body(db.db(), func);
    assert!(
        visible_names_at(
            db.db(),
            func,
            bws.scopes.root,
            Namespace::Type,
            Some("Entry"),
        )
        .iter()
        .any(|c| c.name == "Entry" && matches!(c.kind, CompletionCandidateKind::Type(_)))
    );
}

/// What a star import of a class brings in: for Java what the class declares
/// and inherits, for Kotlin the same of a Java class, and of a Kotlin class
/// its nested classes alone.
#[test]
fn a_star_import_of_a_class_lists_its_static_members() {
    let java = (
        Java,
        "package j; public class B implements I { public static int s; public int i; \
         public static void m() {} static int pkg; public static class T {} public class U {} }",
    );
    let interface = (
        Java,
        "package j; public interface I { int C = 1; static void sm() {} }",
    );
    let kotlin = (
        Kotlin,
        "package k\nopen class K : j.B() { val p = 1; class N; companion object { val c = 1 } }\n\
         enum class E { ONE; val q = 1 }",
    );
    for (case, language, source, values, types) in [
        (
            "Java, static",
            Java,
            "package a; import static j.B.*; class A { void f() { here(); } }",
            &["A.f()", "B.s", "B.m()", "I.C"][..],
            &["type j.B.T"][..],
        ),
        (
            "Java, types",
            Java,
            "package a; import j.B.*; class A { void f() { here(); } }",
            &["A.f()"],
            &["type j.B.T", "type j.B.U"],
        ),
        (
            "Kotlin, of a Java class",
            Kotlin,
            "package a\nimport j.B.*\nfun f() { here() }",
            &["own f:0", "B.s", "B.m()", "I.C"],
            &["type j.B.T", "type j.B.U"],
        ),
        (
            "Kotlin, of a Kotlin class",
            Kotlin,
            "package a\nimport k.K.*\nfun f() { here() }",
            &["own f:0"],
            &["type k.K.N"],
        ),
        (
            "Kotlin, of an enum",
            Kotlin,
            "package a\nimport k.E.*\nfun f() { here() }",
            &["own f:0", "E.ONE", "E.values()", "E.valueOf()", "E.entries"],
            &[],
        ),
    ] {
        let (db, sf) = files(&[interface, java, kotlin, (language, source)]);
        assert_eq!(visible_here(&db, sf, Namespace::Value), values, "{case}");
        let listed: Vec<_> = visible_here(&db, sf, Namespace::Type)
            .into_iter()
            .filter(|name| name.starts_with("type j.B.") || name.starts_with("type k."))
            .filter(|name| !name.contains("Companion"))
            .collect();
        assert_eq!(listed, types, "{case}, types");
    }
}

/// An import the file writes ranks above its package, and its package above a
/// star import.
#[test]
fn an_import_takes_a_name_ahead_of_what_ranks_below_it() {
    let texts =
        |imports: &str| format!("package app\n{imports}\nclass A {{ fun f() {{ here() }} }}");
    for (case, imports, own, expected) in [
        (
            "a named import",
            "import lib.T\nimport star.*",
            true,
            "type lib.T",
        ),
        ("the package", "import star.*", true, "type app.T"),
        ("a star import", "import star.*", false, "type star.T"),
    ] {
        let source = texts(imports);
        let own = if own {
            "package app\nclass T"
        } else {
            "package other\nclass T"
        };
        let (db, sf) = files(&[
            (Kotlin, "package lib\nclass T"),
            (Kotlin, "package star\nclass T"),
            (Kotlin, own),
            (Kotlin, &source),
        ]);
        assert_eq!(
            named_here(&db, sf, Namespace::Type, &["T"]),
            [expected],
            "{case}"
        );
    }
}

/// A named import brings a name in under its alias, and nothing the file can't
/// access.
#[test]
fn a_named_import_lists_what_it_gives_access_to() {
    let lib = "package lib\nfun g() {}\nval v = 1\nprivate fun hidden() {}\n\
         object O { val inner = 1 }\nclass R\nval R.ext: Int get() = 1";
    for (case, import, name, expected) in [
        ("a function", "lib.g", "g", &["other g:0"][..]),
        ("an alias", "lib.g as h", "h", &["other h:0"]),
        ("the name behind an alias", "lib.g as h", "g", &[]),
        ("a property", "lib.v", "v", &["File0Kt.v"]),
        ("a private function", "lib.hidden", "hidden", &[]),
        (
            "a member of an object",
            "lib.O.inner",
            "inner",
            &["O.inner"],
        ),
        ("an extension property", "lib.ext", "ext", &[]),
    ] {
        let source = format!("package app\nimport {import}\nfun f() {{ here() }}");
        let (db, sf) = files(&[(Kotlin, lib), (Kotlin, &source)]);
        assert_eq!(
            named_here(&db, sf, Namespace::Value, &[name]),
            expected,
            "{case}"
        );
    }
}

#[test]
fn static_import_completion_respects_package_private_inheritance_paths() {
    use crate::common::{files, named_here};
    use vlie_salsa::Language::Java;
    for (owner, visible) in [("p.Direct", true), ("p.Indirect", false)] {
        for import in ["*", "s"] {
            let (db, sf) = files(&[
                (Java, "package p; public class Base { static int s; }"),
                (Java, "package p; public class Direct extends Base {}"),
                (Java, "package q; public class Middle extends p.Base {}"),
                (Java, "package p; public class Indirect extends q.Middle {}"),
                (
                    Java,
                    &format!(
                        "package p; import static {owner}.{import}; class Use {{ void f() {{ here(); }} }}"
                    ),
                ),
            ]);
            assert_eq!(
                !named_here(&db, sf, Namespace::Value, &["s"]).is_empty(),
                visible,
                "{owner}.{import}"
            );
        }
    }
}
