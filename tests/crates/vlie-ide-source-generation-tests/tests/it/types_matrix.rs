// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Multi-interaction tests across `types.rs`, `types/java.rs`, `types/kotlin.rs`,
//! and `types/scope.rs`.

use rowan::TextSize;
use smol_str::SmolStr;
use vlie_core::{AliasImports, IndentStyle, Language, StaticImports};
use vlie_declaration_index::ClassViewKey;
use vlie_ide_source_generation::formatting::{FormatOptions, ImportLayout};
use vlie_ide_source_generation::types::scope::NameScope;
use vlie_ide_source_generation::types::{Slot, TypeWriter, Unrepresentable, import_edit};
use vlie_salsa::{Db, DeclOrigin, FqName, SourceFile, TestDb, TypeId};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

const STUBS: &[(Language, &str)] = &[
    (Language::Java, "package java.lang; public class Object {}"),
    (
        Language::Java,
        "package java.lang; public final class String {}",
    ),
    (
        Language::Java,
        "package java.util; public interface List<E> {}",
    ),
    (
        Language::Java,
        "package java.util; public interface Map<K, V> {}",
    ),
    (
        Language::Kotlin,
        "package kotlin\nclass Any\nclass String\nclass Int",
    ),
    (
        Language::Kotlin,
        "package kotlin.collections\ninterface List<out E>",
    ),
];

fn setup(others: &[(Language, &str)], lang: Language, main: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    for &(l, text) in STUBS.iter().chain(others) {
        db.add_file_lang(text, l);
    }
    let file = db.add_file_lang(main, lang).0;
    db.seal_workspace();
    (db, file)
}

fn marker(db: &TestDb, file: SourceFile, needle: &str) -> TextSize {
    let offset = file.content(db.db()).find(needle).expect("marker");
    TextSize::try_from(offset).expect("offset")
}

fn applied<'db>(
    db: &'db dyn Db,
    base: TypeId<'db>,
    args: Vec<TypeArg<'db>>,
    outer: Option<Type<'db>>,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: args.into(),
            outer,
        },
        Nullability::NotNull,
    )
}

#[test]
fn type_writer_rollback_rewinds_qualified_package_heads_too() {
    // Package `foo` has `Box`; package `bar` has class `foo`.
    // In `C`, `class Box {}` shadows `foo.Box`, so writing `Map<foo.Box, $anon>`
    // first writes `foo.Box` qualified (recording `foo` in `heads`), then fails
    // on `$anon`. Rollback MUST rewind `heads` so that a subsequent write of
    // `bar.foo` can still import `bar.foo` cleanly!
    let others = [
        (Language::Java, "package foo; public class Box {}"),
        (Language::Java, "package bar; public class foo {}"),
    ];
    let main = "package p; class C { class Box {} void f() { /*^*/ } }";
    let (db, file) = setup(&others, Language::Java, main);
    let at = marker(&db, file, "/*^*/");
    let map = vlie_declaration_index::resolve_type_id(db.db(), "java.util", "Map").expect("Map");
    let foo_box = vlie_declaration_index::resolve_type_id(db.db(), "foo", "Box").expect("foo.Box");
    let bar_foo = vlie_declaration_index::resolve_type_id(db.db(), "bar", "foo").expect("bar.foo");
    let anon = TypeId::new(
        db.db(),
        DeclOrigin::Anonymous {
            file: file.file_id(db.db()),
            top_level: Some(0),
            nesting: Box::default(),
            owner: vlie_salsa::BodyOwner::Member(0),
            inner: Box::default(),
            anon_index: 0,
        },
        FqName::from_segments("p", &["$anon"]),
    );

    let failing = applied(
        db.db(),
        map,
        vec![
            TypeArg::Invariant(applied(db.db(), foo_box, Vec::new(), None)),
            TypeArg::Invariant(applied(db.db(), anon, Vec::new(), None)),
        ],
        None,
    );
    let mut writer = TypeWriter::new(db.db(), file, at);
    assert_eq!(
        writer.write(failing, Slot::Other).map(|_| ()),
        Err(Unrepresentable::Anonymous)
    );
    assert!(writer.imports().is_empty());

    // Because `heads` was rewound, `bar.foo` is NOT blocked and imports cleanly!
    let bar_foo_ty = applied(db.db(), bar_foo, Vec::new(), None);
    let written = writer.write(bar_foo_ty, Slot::Other).expect("bar.foo");
    assert_eq!(written.syntax().text().to_string(), "foo");
    assert_eq!(writer.imports(), ["bar.foo"]);
}

#[test]
fn type_writer_writes_two_same_named_classes_importing_first_and_qualifying_second() {
    let others = [
        (Language::Java, "package alpha; public class Item {}"),
        (Language::Java, "package beta; public class Item {}"),
    ];
    let main = "package p; class C { void f() { /*^*/ } }";
    let (db, file) = setup(&others, Language::Java, main);
    let at = marker(&db, file, "/*^*/");
    let alpha = vlie_declaration_index::resolve_type_id(db.db(), "alpha", "Item").expect("alpha");
    let beta = vlie_declaration_index::resolve_type_id(db.db(), "beta", "Item").expect("beta");

    let mut writer = TypeWriter::new(db.db(), file, at);
    let first = writer
        .write(applied(db.db(), alpha, Vec::new(), None), Slot::Other)
        .expect("first");
    let second = writer
        .write(applied(db.db(), beta, Vec::new(), None), Slot::Other)
        .expect("second");
    let first_again = writer
        .write(applied(db.db(), alpha, Vec::new(), None), Slot::Other)
        .expect("first again");

    assert_eq!(first.syntax().text().to_string(), "Item");
    assert_eq!(second.syntax().text().to_string(), "beta.Item");
    assert_eq!(first_again.syntax().text().to_string(), "Item");
    assert_eq!(writer.imports(), ["alpha.Item"]);
}

#[test]
fn type_writer_writes_three_level_nested_generic_inner_classes_in_java_and_kotlin() {
    let nested_java =
        "package lib; public class A<X> { public class B<Y> { public class C<Z> {} } }";
    let (db, file) = setup(
        &[(Language::Java, nested_java)],
        Language::Java,
        "package p; class Use { void f() { /*^*/ } }",
    );
    let view = ClassViewKey::of_file(db.db(), file.file_id(db.db()));
    let a = vlie_declaration_index::resolve_type_id(db.db(), "lib", "A").expect("A");
    let b = vlie_declaration_index::declared_nested_type_id_in(db.db(), view, a, "B").expect("B");
    let c = vlie_declaration_index::declared_nested_type_id_in(db.db(), view, b, "C").expect("C");
    let str_id =
        vlie_declaration_index::resolve_type_id(db.db(), "java.lang", "String").expect("String");
    let str_ty = applied(db.db(), str_id, Vec::new(), None);

    let a_ty = applied(db.db(), a, vec![TypeArg::Invariant(str_ty)], None);
    let b_ty = applied(db.db(), b, vec![TypeArg::Covariant(str_ty)], Some(a_ty));
    let c_ty = applied(db.db(), c, vec![TypeArg::Star], Some(b_ty));

    let mut writer = TypeWriter::new(db.db(), file, marker(&db, file, "/*^*/"));
    let syntax = writer.write(c_ty, Slot::Other).expect("A.B.C");
    assert_eq!(
        syntax.syntax().text().to_string(),
        "A<String>.B<? extends String>.C<?>"
    );
    assert_eq!(writer.imports(), ["lib.A"]);

    // Same 3-level nested generic chain in Kotlin.
    let nested_kt = "package lib\nclass A<X> { inner class B<Y> { inner class C<Z> } }\n";
    let (db2, file2) = setup(
        &[(Language::Kotlin, nested_kt)],
        Language::Kotlin,
        "package p\nfun f() { /*^*/ }\n",
    );
    let view2 = ClassViewKey::of_file(db2.db(), file2.file_id(db2.db()));
    let ka = vlie_declaration_index::resolve_type_id(db2.db(), "lib", "A").expect("kA");
    let kb =
        vlie_declaration_index::declared_nested_type_id_in(db2.db(), view2, ka, "B").expect("kB");
    let kc =
        vlie_declaration_index::declared_nested_type_id_in(db2.db(), view2, kb, "C").expect("kC");
    let kstr_id =
        vlie_declaration_index::resolve_type_id(db2.db(), "kotlin", "String").expect("kString");
    let kstr_ty = applied(db2.db(), kstr_id, Vec::new(), None);
    let ka_ty = applied(db2.db(), ka, vec![TypeArg::Invariant(kstr_ty)], None);
    let kb_ty = applied(db2.db(), kb, vec![TypeArg::Covariant(kstr_ty)], Some(ka_ty));
    let kc_ty = applied(db2.db(), kc, vec![TypeArg::Star], Some(kb_ty));

    let mut writer2 = TypeWriter::new(db2.db(), file2, marker(&db2, file2, "/*^*/"));
    let syntax2 = writer2.write(kc_ty, Slot::Other).expect("k A.B.C");
    assert_eq!(
        syntax2.syntax().text().to_string(),
        "A<String>.B<out String>.C<*>"
    );
    assert_eq!(writer2.imports(), ["lib.A"]);
}

#[test]
fn name_scope_spelling_covers_imports_inherited_members_ambiguous_members_and_locals() {
    let others = [
        (Language::Java, "package q; public class Imported {}"),
        (Language::Java, "package q; public class Starred {}"),
        (
            Language::Java,
            "package r; public interface I1 { class Dup {} }",
        ),
        (
            Language::Java,
            "package r; public interface I2 { class Dup {} }",
        ),
        (
            Language::Java,
            "package r; public interface I3 { class Unique {} }",
        ),
    ];
    let main = "package p;\n\
                import q.Imported;\n\
                import q.*;\n\
                class C implements r.I1, r.I2, r.I3 {\n\
                    void f() {\n\
                        class Local {}\n\
                        /*^*/\n\
                    }\n\
                }\n";
    let (db, file) = setup(&others, Language::Java, main);
    let scope = NameScope::new(db.db(), file, marker(&db, file, "/*^*/"));

    // Explicitly imported -> simple.
    assert_eq!(
        scope
            .spelling(&FqName::from_segments("q", &["Imported"]))
            .as_deref(),
        Some("Imported")
    );
    // Star-imported -> simple.
    assert_eq!(
        scope
            .spelling(&FqName::from_segments("q", &["Starred"]))
            .as_deref(),
        Some("Starred")
    );
    // Uniquely inherited nested type -> simple.
    assert_eq!(
        scope
            .spelling(&FqName::from_segments("r", &["I3", "Unique"]))
            .as_deref(),
        Some("Unique")
    );
    // Ambiguously inherited nested type -> qualified.
    assert_eq!(
        scope
            .spelling(&FqName::from_segments("r", &["I1", "Dup"]))
            .as_deref(),
        Some("r.I1.Dup")
    );
    // Local class shadows a class of the same simple name -> qualified.
    assert_eq!(
        scope
            .spelling(&FqName::from_segments("q", &["Local"]))
            .as_deref(),
        Some("q.Local")
    );
    // Empty class_path returns None.
    assert_eq!(scope.spelling(&FqName::from_segments("p", &[])), None);
}

#[test]
fn name_scope_spelling_for_kotlin_script_and_unsupported_language() {
    let (db, file) = setup(&[], Language::KotlinScript, "val x = 1\n/*^*/\n");
    let scope = NameScope::new(db.db(), file, marker(&db, file, "/*^*/"));
    assert_eq!(
        scope
            .spelling(&FqName::from_segments("kotlin", &["String"]))
            .as_deref(),
        Some("String")
    );
    assert_eq!(
        scope
            .spelling(&FqName::from_segments("q", &["Foo"]))
            .as_deref(),
        Some("q.Foo")
    );

    let (db_g, file_g) = setup(&[], Language::Groovy, "class G {}\n");
    let scope_g = NameScope::new(db_g.db(), file_g, TextSize::from(0));
    // Unsupported language has no implicit package, so `java.lang.String` is qualified.
    assert_eq!(
        scope_g
            .spelling(&FqName::from_segments("java.lang", &["String"]))
            .as_deref(),
        Some("java.lang.String")
    );
}

#[test]
fn import_edit_preserves_crlf_and_respects_custom_layout_in_java_and_kotlin() {
    let java_src = "package p;\r\n\r\nimport static z.Z.z;\r\n\r\nclass C {}\r\n";
    let (db, file) = setup(&[], Language::Java, java_src);
    let mut opts = FormatOptions::new(IndentStyle::Spaces, 4, 100);
    opts.imports = ImportLayout::new(StaticImports::First, AliasImports::Sorted);
    let (range, text) = import_edit(db.db(), file, &[SmolStr::new("java.util.List")], &opts)
        .expect("java import edit");
    let mut out = java_src.to_owned();
    out.replace_range(std::ops::Range::<usize>::from(range), &text);
    assert_eq!(
        out,
        "package p;\r\n\r\nimport static z.Z.z;\r\n\r\nimport java.util.List;\r\n\r\nclass C {}\r\n"
    );

    let kt_src = "package k\r\n\r\nimport a.A as Alias\r\n\r\nclass K\r\n";
    let (db_k, file_k) = setup(&[], Language::Kotlin, kt_src);
    opts.imports = ImportLayout::new(StaticImports::Last, AliasImports::Last);
    let (range_k, text_k) =
        import_edit(db_k.db(), file_k, &[SmolStr::new("z.Z")], &opts).expect("kotlin import edit");
    let mut out_k = kt_src.to_owned();
    out_k.replace_range(std::ops::Range::<usize>::from(range_k), &text_k);
    assert_eq!(
        out_k,
        "package k\r\n\r\nimport z.Z\r\n\r\nimport a.A as Alias\r\n\r\nclass K\r\n"
    );
}

#[test]
fn java_nested_static_class_inside_same_package_writes_simple_or_qualified_without_import() {
    let other = "package p; public class Holder { public static class Entry {} }";
    let main = "package p; class Use { void f() { /*^*/ } }";
    let (db, file) = setup(&[(Language::Java, other)], Language::Java, main);
    let view = ClassViewKey::of_file(db.db(), file.file_id(db.db()));
    let holder = vlie_declaration_index::resolve_type_id(db.db(), "p", "Holder").expect("Holder");
    let entry = vlie_declaration_index::declared_nested_type_id_in(db.db(), view, holder, "Entry")
        .expect("Entry");
    let mut writer = TypeWriter::new(db.db(), file, marker(&db, file, "/*^*/"));
    let written = writer
        .write(applied(db.db(), entry, Vec::new(), None), Slot::Other)
        .expect("Entry");
    assert_eq!(written.syntax().text().to_string(), "Entry");
    assert_eq!(writer.imports(), ["p.Holder.Entry"]);
}
