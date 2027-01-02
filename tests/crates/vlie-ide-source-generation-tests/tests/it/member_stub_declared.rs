// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Direct unit tests of `vlie_ide_source_generation::member_stub::Declared::read`.

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_hir_queries::MemberId;
use vlie_ide_source_generation::member_stub::Declared;
use vlie_ide_symbol_queries::access::Access;
use vlie_item_tree::{Modifiers, PrimitiveType, TypeRef, Visibility};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, SourceFile, TestDb, TypeId};
use vlie_type_model::{Nullability, TypeKind};

const JDK_STUBS: &[&str] = &[
    "package java.lang; public class Object {}",
    "package java.lang; public final class String {}",
    "package java.lang; public class Exception {}",
    "package java.util.function; public interface Supplier<T> {}",
];

fn setup(others: &[(Language, &str)], lang: Language, main: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    for stub in JDK_STUBS {
        db.add_java(stub);
    }
    for &(l, text) in others {
        db.add_file_lang(text, l);
    }
    let file = db.add_file_lang(main, lang).0;
    db.seal_workspace();
    (db, file)
}

fn access_at<'db>(db: &'db dyn Db, file: SourceFile, needle: &str) -> Access<'db> {
    let parse = vlie_parse_queries::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let text = file.content(db);
    let offset = TextSize::try_from(text.find(needle).expect("needle")).expect("offset");
    Access::at(db, file, &root, offset)
}

fn find_member<'db>(access: &Access<'db>, owner: TypeId<'db>, name: &str) -> MemberId<'db> {
    let decl = vlie_declaration_index::type_decl_in(access.db, access.view, owner);
    let member = decl
        .members(access.db)
        .iter()
        .find(|m| m.name.as_str() == name)
        .cloned()
        .unwrap_or_else(|| panic!("member {name} not found"));
    MemberId {
        owner,
        index: member.member_index,
    }
}

fn expr_type_id<'db>(db: &'db dyn Db, file: SourceFile) -> TypeId<'db> {
    let text = file.content(db);
    let start = text.find("/*<*/").expect("start") + "/*<*/".len();
    let end = text.find("/*>*/").expect("end");
    let range = TextRange::new(
        TextSize::try_from(start).expect("start"),
        TextSize::try_from(end).expect("end"),
    );
    let ty = vlie_ide_symbol_queries::expression_types::expression_type(db, file, range)
        .expect("expression type");
    match ty.kind(db) {
        TypeKind::Applied { base, .. } => *base,
        other => panic!("expected Applied type, got {other:?}"),
    }
}

#[test]
fn declared_read_reads_java_source_class_methods_and_rejects_fields() {
    let src = "package p;\n\
               public class Base {\n\
                   public int field = 1;\n\
                   protected <T extends String> String compute(int n, String... tags) throws Exception { return \"\"; }\n\
                   void doNothing() {}\n\
               }\n";
    let main = "package p; class Sub extends Base { /*^*/ }";
    let (db, file) = setup(&[(Language::Java, src)], Language::Java, main);
    let access = access_at(db.db(), file, "/*^*/");
    let owner = vlie_declaration_index::resolve_type_id(db.db(), "p", "Base").expect("Base");

    // Method with type params, varargs, throws, and return type.
    let compute = Declared::read(&access, find_member(&access, owner, "compute")).expect("compute");
    assert_eq!(compute.name, "compute");
    assert_eq!(compute.visibility, Visibility::Protected);
    assert_eq!(compute.type_params.len(), 1);
    assert_eq!(compute.type_params[0].0, "T");
    assert_eq!(compute.params.len(), 2);
    assert_eq!(compute.params[0].name, "n");
    assert!(!compute.params[0].vararg);
    assert_eq!(compute.params[1].name, "tags");
    assert!(compute.params[1].vararg);
    assert!(compute.returns.is_some());
    assert_eq!(compute.throws.len(), 1);
    assert_eq!(compute.property, None);
    assert_eq!(compute.language, Language::Java);

    // Void method has returns == None.
    let void_fn =
        Declared::read(&access, find_member(&access, owner, "doNothing")).expect("doNothing");
    assert_eq!(void_fn.visibility, Visibility::PackagePrivate);
    assert!(void_fn.returns.is_none());

    // Field is not a method or property -> None.
    assert!(Declared::read(&access, find_member(&access, owner, "field")).is_none());
}

#[test]
fn declared_read_makes_java_interface_methods_implicitly_public() {
    let iface = "package p; public interface Iface { void act(); String label(); }";
    let main = "package p; class Sub implements Iface { /*^*/ }";
    let (db, file) = setup(&[(Language::Java, iface)], Language::Java, main);
    let access = access_at(db.db(), file, "/*^*/");
    let owner = vlie_declaration_index::resolve_type_id(db.db(), "p", "Iface").expect("Iface");

    let act = Declared::read(&access, find_member(&access, owner, "act")).expect("act");
    assert_eq!(act.visibility, Visibility::Public);
    assert!(act.returns.is_none());

    let label = Declared::read(&access, find_member(&access, owner, "label")).expect("label");
    assert_eq!(label.visibility, Visibility::Public);
    assert!(label.returns.is_some());
}

#[test]
fn declared_read_reads_local_and_anonymous_classes() {
    let java_local = "package p; class C { void f() { class Local { public int work(String s) { return 0; } } /*^*/ Object o = /*<*/new Local()/*>*/; } }";
    let (db, file) = setup(&[], Language::Java, java_local);
    let access = access_at(db.db(), file, "/*^*/");
    let local_id = expr_type_id(db.db(), file);
    let work = Declared::read(
        &access,
        MemberId {
            owner: local_id,
            index: 0,
        },
    )
    .expect("local work");
    assert_eq!(work.name, "work");
    assert_eq!(work.params.len(), 1);
    assert_eq!(work.params[0].name, "s");
    assert_eq!(work.returns, Some(TypeRef::Primitive(PrimitiveType::Int)));
    assert_eq!(work.language, Language::Java);

    let java_anon = "package p; class C { void f() { /*^*/ Object o = /*<*/new Object() { public void ping() {} }/*>*/; } }";
    let (db2, file2) = setup(&[], Language::Java, java_anon);
    let access2 = access_at(db2.db(), file2, "/*^*/");
    let anon_id = expr_type_id(db2.db(), file2);
    let ping = Declared::read(
        &access2,
        MemberId {
            owner: anon_id,
            index: 0,
        },
    )
    .expect("anon ping");
    assert_eq!(ping.name, "ping");
    assert!(ping.returns.is_none());
    // Out-of-bounds member index returns None.
    assert!(
        Declared::read(
            &access2,
            MemberId {
                owner: anon_id,
                index: 99
            }
        )
        .is_none()
    );
}

#[test]
fn declared_read_reads_kotlin_properties_context_receiver_type_params_and_suspend() {
    let kt_src = "package p\n\
                  class Ctx\n\
                  interface Base {\n\
                      context(c: Ctx) val <T : Any> String.readProp: T\n\
                      var writeProp: Int\n\
                      suspend fun fetch(x: Int): String\n\
                  }\n";
    let main = "package p\nclass Sub : Base { /*^*/ }\n";
    let (db, file) = setup(&[(Language::Kotlin, kt_src)], Language::Kotlin, main);
    let access = access_at(db.db(), file, "/*^*/");
    let owner = vlie_declaration_index::resolve_type_id(db.db(), "p", "Base").expect("Base");

    let read_prop =
        Declared::read(&access, find_member(&access, owner, "readProp")).expect("readProp");
    assert_eq!(read_prop.property, Some(false));
    assert_eq!(read_prop.context.len(), 1);
    assert_eq!(read_prop.context[0].0, "c");
    assert!(read_prop.receiver.is_some());
    assert_eq!(read_prop.type_params.len(), 1);
    assert_eq!(read_prop.type_params[0].0, "T");
    assert!(read_prop.params.is_empty());
    assert_eq!(read_prop.language, Language::Kotlin);

    let write_prop =
        Declared::read(&access, find_member(&access, owner, "writeProp")).expect("writeProp");
    assert_eq!(write_prop.property, Some(true));
    assert!(write_prop.returns.is_some());

    let fetch = Declared::read(&access, find_member(&access, owner, "fetch")).expect("fetch");
    assert_eq!(fetch.property, None);
    assert!(fetch.modifiers.contains(Modifiers::SUSPEND));
    assert_eq!(fetch.params.len(), 1);
}

#[test]
fn declared_read_handles_non_last_kotlin_vararg_from_java_vs_kotlin() {
    let kt_src = "package p\n\
                  open class Base {\n\
                      open fun nonLast(vararg items: String, tail: Int) {}\n\
                      open fun lastVararg(head: Int, vararg items: String) {}\n\
                  }\n";
    let java_main = "package p; class Sub extends Base { /*^*/ }";
    let (db, file) = setup(&[(Language::Kotlin, kt_src)], Language::Java, java_main);
    let access = access_at(db.db(), file, "/*^*/");
    let owner = vlie_declaration_index::resolve_type_id(db.db(), "p", "Base").expect("Base");

    // In Java view, a non-last Kotlin vararg is an array parameter (`vararg == false`).
    let non_last =
        Declared::read(&access, find_member(&access, owner, "nonLast")).expect("nonLast");
    assert_eq!(non_last.params.len(), 2);
    assert!(!non_last.params[0].vararg);
    assert!(matches!(non_last.params[0].ty, TypeRef::Array { .. }));
    assert!(!non_last.params[1].vararg);

    // Last Kotlin vararg IS a Java vararg with its element type.
    let last =
        Declared::read(&access, find_member(&access, owner, "lastVararg")).expect("lastVararg");
    assert_eq!(last.params.len(), 2);
    assert!(!last.params[0].vararg);
    assert!(last.params[1].vararg);
    assert!(!matches!(last.params[1].ty, TypeRef::Array { .. }));
}

#[test]
fn declared_read_treats_inferred_kotlin_unit_as_void_in_java_but_nullable_unit_not_as_void() {
    let kt_src = "package p\n\
                  open class Base {\n\
                      open fun returnsUnit() = Unit\n\
                      open fun returnsNullableUnit(flag: Boolean) = if (flag) Unit else null\n\
                      open val inferredInt = 42\n\
                  }\n";
    let java_main = "package p; class Sub extends Base { /*^*/ }";
    let (db, file) = setup(&[(Language::Kotlin, kt_src)], Language::Java, java_main);
    let access = access_at(db.db(), file, "/*^*/");
    let owner = vlie_declaration_index::resolve_type_id(db.db(), "p", "Base").expect("Base");

    // Non-null `Unit` inferred return type -> `returns == None` (Java `void`).
    let unit_fn =
        Declared::read(&access, find_member(&access, owner, "returnsUnit")).expect("returnsUnit");
    assert!(unit_fn.returns.is_none());

    // Nullable `Unit?` inferred return type -> NOT `void` (`returns == Some(...)`).
    let nullable_unit = Declared::read(&access, find_member(&access, owner, "returnsNullableUnit"))
        .expect("returnsNullableUnit");
    assert!(
        nullable_unit.returns.is_some(),
        "Unit? must not collapse to Java void"
    );
    if let Some(TypeRef::Named { nullable, .. }) = nullable_unit.returns {
        assert_eq!(nullable, Nullability::Nullable);
    }

    // Inferred property type (read from a Kotlin subclass).
    let kt_sub = "package p\nclass KtSub : Base() { /*^*/ }\n";
    let (kt_db, kt_file) = setup(&[(Language::Kotlin, kt_src)], Language::Kotlin, kt_sub);
    let kt_access = access_at(kt_db.db(), kt_file, "/*^*/");
    let kt_owner = vlie_declaration_index::resolve_type_id(kt_db.db(), "p", "Base").expect("Base");
    let prop = Declared::read(&kt_access, find_member(&kt_access, kt_owner, "inferredInt"))
        .expect("inferredInt");
    assert_eq!(prop.property, Some(false));
    assert!(prop.returns.is_some());
}

#[test]
fn declared_read_synthesizes_bytecode_parameter_names_and_uses_sources_jar_when_present() {
    // Without `-sources.jar`: parameter names come from their types.
    let (db, file, _dir) = vlie_ide_tests::test_jar::nameless_box(
        "package q; class Sub extends p.Box { /*^*/ }",
        None,
    );
    let access = access_at(db.db(), file, "/*^*/");
    let box_id = vlie_declaration_index::resolve_type_id(db.db(), "p", "Box").expect("p.Box");
    let decl = vlie_declaration_index::type_decl_in(db.db(), access.view, box_id);
    let members = decl.members(db.db());

    let put_member = members
        .iter()
        .find(|m| m.name.as_str() == "put")
        .expect("put");
    let put = Declared::read(
        &access,
        MemberId {
            owner: box_id,
            index: put_member.member_index,
        },
    )
    .expect("put declared");
    assert_eq!(put.name, "put");
    assert_eq!(put.params.len(), 2);
    assert_eq!(put.params[0].name, "string");
    assert_eq!(put.params[1].name, "value");
    assert!(put.returns.is_none());

    // Constructor returns None from Declared::read.
    let ctor = members
        .iter()
        .find(|m| m.name.as_str() == "<init>")
        .expect("ctor");
    assert!(
        Declared::read(
            &access,
            MemberId {
                owner: box_id,
                index: ctor.member_index,
            },
        )
        .is_none()
    );

    // With `-sources.jar`: parameter names come from the attached source.
    let box_source = "package p;\n\
                      import java.util.function.Supplier;\n\
                      public abstract class Box {\n\
                          public abstract void put(String key, int count);\n\
                          public abstract void take(Supplier<?> provider, Object fallback);\n\
                          public abstract void take(String label, Object fallback);\n\
                      }\n";
    let (db2, file2, _dir2) = vlie_ide_tests::test_jar::nameless_box(
        "package q; class Sub extends p.Box { /*^*/ }",
        Some(box_source),
    );
    let access2 = access_at(db2.db(), file2, "/*^*/");
    let box_id2 = vlie_declaration_index::resolve_type_id(db2.db(), "p", "Box").expect("p.Box");
    let put2 = Declared::read(&access2, find_member(&access2, box_id2, "put")).expect("put2");
    assert_eq!(put2.params[0].name, "key");
    assert_eq!(put2.params[1].name, "count");
}

#[test]
fn declared_read_reads_bytecode_from_kotlin_file_too() {
    let (db, file, _dir) = vlie_ide_tests::test_jar::nameless_box_in(
        "package q\nclass Sub : p.Box() { /*^*/ }\n",
        None,
        Language::Kotlin,
    );
    let access = access_at(db.db(), file, "/*^*/");
    let box_id = vlie_declaration_index::resolve_type_id(db.db(), "p", "Box").expect("p.Box");
    let put = Declared::read(&access, find_member(&access, box_id, "put")).expect("put");
    assert_eq!(put.name, "put");
    assert_eq!(put.params.len(), 2);
    assert_eq!(put.language, Language::Java);
}
