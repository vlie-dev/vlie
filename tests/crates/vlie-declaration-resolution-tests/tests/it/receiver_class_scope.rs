// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a type name in the code of a class and in its header denotes, by the
//! scopes of the classes around it (JLS 6.3, 6.4.1, 6.5.5, 8.5, and kotlinc's
//! classifier scopes).

use crate::common::{ClassFile, class, jar_of, named_in_class, shown, written};
use smol_str::SmolStr;
use vlie_declaration_index::ClassViewKey;
use vlie_declaration_resolution::{
    class_inherits_member_type, class_on_path, enclosing_member_type_is_ambiguous, file_import_map,
    resolve_supertype_ref, resolve_supertype_ref_in, resolve_type_ref_in_class,
    resolve_type_ref_in_class_in,
};
use vlie_salsa::TestDb;

fn path(segments: &[&str]) -> Vec<SmolStr> {
    segments.iter().map(SmolStr::new).collect()
}

#[test]
fn java_code_sees_the_members_of_its_class_then_of_the_classes_around_it() {
    for (source, at, ty, expected) in [
        ("class N {} class C {}", &["C"][..], "N", "N"),
        ("class N {} class C { class N {} }", &["C"], "N", "C.N"),
        ("class N {} class C { class N {} }", &[], "N", "N"),
        (
            "class N {} class C { class N {} class D {} }",
            &["C", "D"],
            "N",
            "C.N",
        ),
        (
            "class S { class N {} } class C extends S { class D {} } class N {}",
            &["C", "D"],
            "N",
            "S.N",
        ),
        (
            "class S { class N {} } class C { class N {} class D extends S {} }",
            &["C", "D"],
            "N",
            "S.N",
        ),
        // A type variable comes between what its class declares and inherits.
        ("class N {} class C<N> {}", &["C"], "N", "-"),
        ("class C<N> { class N {} }", &["C"], "N", "C.N"),
        (
            "class S { class N {} } class C<N> extends S {}",
            &["C"],
            "N",
            "-",
        ),
        (
            "class N {} class C<N> { static class D {} }",
            &["C", "D"],
            "N",
            "-",
        ),
        // A class that names nothing leaves it to the file.
        ("class C {}", &["C"], "Missing", "-"),
        ("class C { class D {} }", &["C", "Gone"], "D", "C.D"),
    ] {
        let (mut db, file) = TestDb::single_java(source);
        db.seal_workspace();
        assert_eq!(
            named_in_class(db.db(), file, at, ty),
            expected,
            "{ty} in {at:?} of {source}"
        );
    }
}

#[test]
fn the_first_name_of_a_java_type_decides_what_the_rest_selects_from() {
    let library = "package n; public class Top { public static class In {} }";
    for (source, ty, expected) in [
        (
            "class C { static class N { static class In {} } }",
            "N.In",
            "p.C.N.In",
        ),
        (
            "class N { static class In {} } class C { static class N {} }",
            "N.In",
            "-",
        ),
        (
            "class S { static class In {} } class C { static class N extends S {} }",
            "N.In",
            "p.S.In",
        ),
        ("class C {}", "n.Top.In", "n.Top.In"),
        ("class C {}", "n.Top.Missing", "-"),
        ("class C { class n {} }", "n.Top", "-"),
        (
            "interface I { class N {} } interface J { class N {} } class C implements I, J {}",
            "N.In",
            "-",
        ),
    ] {
        let mut db = TestDb::new();
        db.add_java(library);
        let (file, _) = db.add_java(&format!("package p; {source}"));
        db.seal_workspace();
        assert_eq!(
            named_in_class(db.db(), file, &["C"], ty),
            expected,
            "{ty} in {source}"
        );
    }
}

#[test]
fn kotlin_code_sees_the_parameters_then_the_classifiers_of_its_classes() {
    for (source, at, ty, expected) in [
        ("class N\nclass C", &["C"][..], "N", "N"),
        ("class N\nclass C { class N }", &["C"], "N", "C.N"),
        ("class N\nclass C<N>", &["C"], "N", "-"),
        ("class C<N> { class N }", &["C"], "N", "-"),
        (
            "class C<N> { class N { class In } }",
            &["C"],
            "N.In",
            "C.N.In",
        ),
        ("class N\nclass C<N> { class D }", &["C", "D"], "N", "N"),
        (
            "class N\nclass C<N> { inner class D }",
            &["C", "D"],
            "N",
            "-",
        ),
        (
            "class N\nclass C { companion object { class N } }",
            &["C"],
            "N",
            "C.Companion.N",
        ),
        (
            "open class S { class N }\nclass C : S()",
            &["C"],
            "N",
            "S.N",
        ),
        (
            "class N\ninterface S { class N }\nclass C : S",
            &["C"],
            "N",
            "N",
        ),
        (
            "interface I { class N }\ninterface J { class N }\nclass N\nclass C : I, J",
            &["C"],
            "N",
            "N",
        ),
        (
            "class N\nopen class S { private class N }\nclass C : S()",
            &["C"],
            "N",
            "N",
        ),
        ("class N\nclass C { typealias A = N }", &["C"], "A", "N"),
        (
            "class N\nclass C { class T\n typealias Id<X> = X }",
            &["C"],
            "Id",
            "-",
        ),
        (
            "class N { class In }\nclass C { class N }",
            &["C"],
            "N.In",
            "N.In",
        ),
    ] {
        let (mut db, file) = TestDb::single_kotlin(source);
        db.seal_workspace();
        assert_eq!(
            named_in_class(db.db(), file, at, ty),
            expected,
            "{ty} in {at:?} of {source}"
        );
    }
}

#[test]
fn a_typealias_of_its_parameter_is_the_class_of_the_argument_in_the_scope_of_the_use() {
    let (mut db, file) = TestDb::single_kotlin(
        "typealias Id<X> = X\ntypealias Twice<X> = Id<X>\nclass N\nclass C { class N }",
    );
    db.seal_workspace();
    let db = db.db();
    let imports = file_import_map(db, file);
    let of = |alias: &str, arg: vlie_item_tree::TypeRef| vlie_item_tree::TypeRef::Named {
        qualifier: Box::default(),
        name: vlie_item_tree::Name::new(alias),
        type_args: Box::new([arg]),
        qualifier_args: Box::default(),
        nullable: vlie_type_model::Nullability::NotNull,
    };
    let in_c = |ty| {
        let found = vlie_declaration_resolution::resolve_type_ref_to_id_in_class_scope(
            db,
            &imports,
            &ty,
            &path(&["C"]),
        );
        shown(db, found)
    };
    assert_eq!(in_c(of("Id", written("N"))), "C.N");
    assert_eq!(in_c(of("Twice", written("N"))), "C.N");
    assert_eq!(in_c(of("Id", of("Twice", written("N")))), "C.N");
    assert_eq!(in_c(of("Id", written("Missing"))), "-");
    // Each use is one expansion deeper, and there is a limit to the depth.
    let deep = (0..1_000).fold(written("N"), |ty, _| of("Id", ty));
    assert_eq!(in_c(deep), "-");
}

#[test]
fn a_header_sees_the_scopes_around_its_class_and_its_own_parameters() {
    for (is_java, source, owner, ty, expected) in [
        (true, "class N {} class C { class N {} }", "C", "N", "N"),
        (true, "class N {} class C<N> {}", "C", "N", "-"),
        (
            true,
            "class N { class In {} } class C<N> {}",
            "C",
            "N.In",
            "-",
        ),
        (
            true,
            "class O { class N {} class C {} } class N {}",
            "O.C",
            "N",
            "O.N",
        ),
        (
            true,
            "class S { class N {} } class O<N> extends S { class C {} }",
            "O.C",
            "N",
            "S.N",
        ),
        (
            true,
            "class B { static class K {} } class O<T extends B> { class C {} }",
            "O.C",
            "T.K",
            "B.K",
        ),
        (false, "class N\nclass C { class N }", "C", "N", "N"),
        (false, "class N\nclass C<N>", "C", "N", "-"),
        (
            false,
            "class N { class In }\nclass C<N>",
            "C",
            "N.In",
            "N.In",
        ),
        (
            false,
            "class N\nclass O { companion object { class N } }",
            "O.Companion",
            "N",
            "N",
        ),
        (
            false,
            "class N\nclass O { companion object { class N }\n class C }",
            "O.C",
            "N",
            "O.Companion.N",
        ),
        (false, "class N\nclass O<N> { class C }", "O.C", "N", "N"),
        (
            false,
            "class N\nclass O<N> { inner class C }",
            "O.C",
            "N",
            "-",
        ),
    ] {
        let (mut db, _) = if is_java {
            TestDb::single_java(source)
        } else {
            TestDb::single_kotlin(source)
        };
        db.seal_workspace();
        let db = db.db();
        let found = resolve_supertype_ref(db, class(db, owner), &written(ty));
        assert_eq!(shown(db, found), expected, "{ty} of {owner} in {source}");
    }
}

#[test]
fn a_class_resolves_what_it_writes_in_its_own_file() {
    let mut db = TestDb::new();
    db.add_java("package q; public class Base { public class N {} }");
    db.add_java("package p; import q.Base; public class C extends Base {}");
    db.add_java("package p; class N {}");
    db.seal_workspace();
    let db = db.db();
    let c = class(db, "p.C");
    let in_class = |ty| shown(db, resolve_type_ref_in_class(db, c, &written(ty)));
    let in_header = |ty| shown(db, resolve_supertype_ref(db, c, &written(ty)));
    assert_eq!(in_class("Base"), "q.Base");
    assert_eq!(in_class("N"), "q.Base.N");
    assert_eq!(in_header("N"), "p.N", "a header sees no inherited member");
    for owner in [
        vlie_salsa::TypeId::new(
            db,
            vlie_salsa::DeclOrigin::Bytecode,
            vlie_salsa::FqName::new("p".into(), Box::new(["C".into()])),
        ),
        vlie_salsa::TypeId::new(
            db,
            vlie_salsa::DeclOrigin::Source(vlie_salsa::FileId::new(999)),
            vlie_salsa::FqName::new("p".into(), Box::new(["C".into()])),
        ),
    ] {
        let base = written("q.Base");
        assert_eq!(resolve_type_ref_in_class(db, owner, &base), None);
        assert_eq!(resolve_supertype_ref(db, owner, &base), None);
    }
}

#[test]
fn a_library_class_a_source_file_names_is_one_class_to_each_reader_that_has_it() {
    let dir = tempfile::tempdir().expect("a directory for the archive");
    let jar = jar_of(&dir.path().join("lib.jar"), &[ClassFile::class("lib/Box")]);
    let mut db = TestDb::new();
    let pool = vlie_salsa::ClasspathInput::new(db.db(), std::sync::Arc::from([jar]));
    db.db_mut().set_classpath(pool);
    let (_, file) = db.add_java("package lib; public class C { Box box; }");
    db.seal_workspace();
    let db = db.db();
    let c = class(db, "lib.C");
    for view in [ClassViewKey::POOL, ClassViewKey::of_file(db, file)] {
        let plain = resolve_type_ref_in_class(db, c, &written("Box"));
        assert_eq!(shown(db, plain), "lib.Box");
        assert_eq!(
            resolve_type_ref_in_class_in(db, view, c, &written("Box")),
            plain
        );
        assert_eq!(
            resolve_supertype_ref_in(db, view, c, &written("Box")),
            plain
        );
        assert_eq!(
            resolve_supertype_ref_in(db, view, c, &written("Missing")),
            None
        );
    }
}

#[test]
fn a_member_type_is_ambiguous_where_the_innermost_class_with_one_inherits_two() {
    let faces = "interface I { class N {} } interface J { class N {} }";
    for (source, at, expected) in [
        ("class C implements I, J {}", &["C"][..], true),
        ("class C implements I, J { class D {} }", &["C", "D"], true),
        ("class C implements I {}", &["C"], false),
        ("class C implements I, J { class N {} }", &["C"], false),
        ("class C<N> implements I, J {}", &["C"], false),
        (
            "class C implements I, J { class D { class N {} } }",
            &["C", "D"],
            false,
        ),
        (
            "class C { class N {} class D implements I, J {} }",
            &["C", "D"],
            true,
        ),
        ("class C implements I, J {}", &[], false),
    ] {
        let (mut db, file) = TestDb::single_java(&format!("{faces} {source}"));
        db.seal_workspace();
        let db = db.db();
        let imports = file_import_map(db, file);
        let ambiguous = enclosing_member_type_is_ambiguous(db, &imports, &path(at), "N");
        assert_eq!(ambiguous, expected, "{at:?} in {source}");
    }
    let (mut db, file) =
        TestDb::single_kotlin("interface I { class N }\ninterface J { class N }\nclass C : I, J");
    db.seal_workspace();
    let db = db.db();
    let imports = file_import_map(db, file);
    assert!(
        !enclosing_member_type_is_ambiguous(db, &imports, &path(&["C"]), "N"),
        "a Kotlin class inherits no classifier from an interface"
    );
}

#[test]
fn a_class_path_tells_the_member_types_its_class_inherits() {
    let (mut db, file) = TestDb::single_java(
        "class S { class N {} private class P {} } class C extends S { class M {} class D {} }",
    );
    db.seal_workspace();
    let db = db.db();
    let imports = file_import_map(db, file);
    assert_eq!(
        class_on_path(db, &imports, &path(&["C", "D"])),
        class(db, "C.D")
    );
    for (at, name, expected) in [
        (&["C"][..], "N", true),
        (&["C"], "P", false),
        (&["C"], "M", false),
        (&["S"], "N", false),
        (&["C", "D"], "N", false),
        (&[], "N", false),
    ] {
        assert_eq!(
            class_inherits_member_type(db, &imports, &path(at), name),
            expected,
            "{name} of {at:?}"
        );
    }
}
