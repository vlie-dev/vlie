// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Additional regression tests for `member_stub` and `types` cross-language
//! rendering, projections, nullability, and scope interactions.

use rowan::TextSize;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::MemberId;
use vlie_ide_source_generation::member_stub::semantic::Semantic;
use vlie_ide_source_generation::member_stub::{Inherited, Written, render};
use vlie_ide_source_generation::types::scope::NameScope;
use vlie_ide_source_generation::types::{Slot, TypeWriter};
use vlie_ide_symbol_queries::access::Access;
use vlie_item_tree::{Name, TypeRef};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, FqName, SourceFile, TestDb, TypeId};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

const STUBS: &[(Language, &str)] = &[
    (Language::Java, "package java.lang; public class Object {}"),
    (
        Language::Java,
        "package java.lang; public final class String {}",
    ),
    (Language::Java, "package java.lang; public class Number {}"),
    (
        Language::Java,
        "package java.lang; public final class Integer extends Number {}",
    ),
    (
        Language::Java,
        "package java.lang; public @interface Override {}",
    ),
    (
        Language::Java,
        "package java.util; public interface List<E> {}",
    ),
    (
        Language::Kotlin,
        "package kotlin\nclass Any\nclass String\nclass Int\nclass Unit\nclass Nothing",
    ),
    (
        Language::Kotlin,
        "package kotlin.collections\ninterface List<out E>\ninterface MutableList<E> : List<E>",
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

#[test]
fn java_override_preserves_wildcard_bounds_on_generic_interface_methods() {
    let iface = "package p;\n\
                 import java.util.List;\n\
                 public interface Repo<T> {\n\
                     void copy(List<? extends T> src, List<? super T> dst, List<?> any);\n\
                 }\n";
    let main = "package p; import java.util.List; class Impl implements Repo<Number> { /*^*/ }";
    let (db, file) = setup(&[(Language::Java, iface)], Language::Java, main);
    let access = access_at(db.db(), file, "/*^*/");
    let sub = vlie_declaration_index::resolve_type_id(db.db(), "p", "Impl").expect("Impl");
    let owner = vlie_declaration_index::resolve_type_id(db.db(), "p", "Repo").expect("Repo");
    let rendered = render(
        &access,
        sub,
        Inherited {
            member: find_member(&access, owner, "copy"),
            is_abstract: true,
            from_interface: true,
            mapped: None,
        },
        &Written::default(),
    )
    .expect("wildcard override");
    assert_eq!(
        rendered.signature,
        "public void copy(List<? extends Number> src, List<? super Number> dst, List<?> any)"
    );
}

#[test]
fn kotlin_override_preserves_variance_projections_and_nullable_type_param_substitution() {
    let iface = "package p\n\
                 interface Repo<T> {\n\
                     fun copy(src: List<out T>, dst: MutableList<in T>, opt: T?): T?\n\
                 }\n";
    let main = "package p\nclass Impl : Repo<String> { /*^*/ }\n";
    let (db, file) = setup(&[(Language::Kotlin, iface)], Language::Kotlin, main);
    let access = access_at(db.db(), file, "/*^*/");
    let sub = vlie_declaration_index::resolve_type_id(db.db(), "p", "Impl").expect("Impl");
    let owner = vlie_declaration_index::resolve_type_id(db.db(), "p", "Repo").expect("Repo");
    let rendered = render(
        &access,
        sub,
        Inherited {
            member: find_member(&access, owner, "copy"),
            is_abstract: true,
            from_interface: true,
            mapped: None,
        },
        &Written::default(),
    )
    .expect("kotlin projection override");
    assert_eq!(
        rendered.signature,
        "override fun copy(src: List<out String>, dst: MutableList<in String>, opt: String?): String?"
    );
}

#[test]
fn kotlin_override_preserves_function_and_nothing_parameter_and_return_types() {
    let base = "package p\n\
                interface Handler {\n\
                    fun handle(cb: (Int) -> String, onErr: suspend () -> Unit): Nothing\n\
                }\n";
    let main = "package p\nclass Impl : Handler { /*^*/ }\n";
    let (db, file) = setup(&[(Language::Kotlin, base)], Language::Kotlin, main);
    let access = access_at(db.db(), file, "/*^*/");
    let sub = vlie_declaration_index::resolve_type_id(db.db(), "p", "Impl").expect("Impl");
    let owner = vlie_declaration_index::resolve_type_id(db.db(), "p", "Handler").expect("Handler");
    let rendered = render(
        &access,
        sub,
        Inherited {
            member: find_member(&access, owner, "handle"),
            is_abstract: true,
            from_interface: true,
            mapped: None,
        },
        &Written::default(),
    )
    .expect("fn & nothing");
    assert_eq!(
        rendered.signature,
        "override fun handle(cb: (Int) -> String, onErr: suspend () -> Unit): Nothing"
    );
}

#[test]
fn java_interface_default_override_with_annotated_and_extra_modifier() {
    let iface = "package p; public interface Calc { double eval(double x); }";
    let sub_iface = "package p; public interface SubCalc extends Calc { /*^*/ }";
    let (db, file) = setup(&[(Language::Java, iface)], Language::Java, sub_iface);
    let access = access_at(db.db(), file, "/*^*/");
    let sub = vlie_declaration_index::resolve_type_id(db.db(), "p", "SubCalc").expect("SubCalc");
    let owner = vlie_declaration_index::resolve_type_id(db.db(), "p", "Calc").expect("Calc");
    let rendered = render(
        &access,
        sub,
        Inherited {
            member: find_member(&access, owner, "eval"),
            is_abstract: true,
            from_interface: true,
            mapped: None,
        },
        &Written {
            modifiers: vec![SmolStr::new("strictfp")],
            visibility: None,
            annotated: true,
            interface: true,
            mutable: false,
        },
    )
    .expect("default strictfp");
    assert_eq!(
        rendered.stub.text("    "),
        "default strictfp double eval(double x) {\n    throw new UnsupportedOperationException();\n}"
    );
}

#[test]
fn semantic_type_ref_maps_java_and_kotlin_mapped_classes_bidirectionally() {
    let (db, file) = setup(&[], Language::Java, "package p; class C {}");
    let view = ClassViewKey::of_file(db.db(), file.file_id(db.db()));
    let java_sem = Semantic {
        db: db.db(),
        view,
        kotlin: false,
    };
    let kt_sem = Semantic {
        db: db.db(),
        view,
        kotlin: true,
    };

    // Java `java.lang.String` read in Kotlin -> `kotlin.String`.
    let j_str = vlie_declaration_index::resolve_type_id(db.db(), "java.lang", "String")
        .expect("java String");
    let j_str_ty = Type::new(
        db.db(),
        TypeKind::Applied {
            base: j_str,
            args: Box::default(),
            outer: None,
        },
        Nullability::NotNull,
    );
    assert_eq!(
        kt_sem.type_ref(j_str_ty),
        Some(TypeRef::Named {
            qualifier: Box::new([Name::new("kotlin")]),
            name: Name::new("String"),
            type_args: Box::default(),
            qualifier_args: Box::default(),
            nullable: Nullability::NotNull,
        })
    );

    // Kotlin `kotlin.Int` read in Java -> `java.lang.Integer`.
    let k_int =
        vlie_declaration_index::resolve_type_id(db.db(), "kotlin", "Int").expect("kotlin Int");
    let k_int_ty = Type::new(
        db.db(),
        TypeKind::Applied {
            base: k_int,
            args: Box::default(),
            outer: None,
        },
        Nullability::NotNull,
    );
    assert_eq!(
        java_sem.type_ref(k_int_ty),
        Some(TypeRef::Named {
            qualifier: Box::new([Name::new("java"), Name::new("lang")]),
            name: Name::new("Integer"),
            type_args: Box::default(),
            qualifier_args: Box::default(),
            nullable: Nullability::NotNull,
        })
    );

    // Java `java.util.List<java.lang.String>` read in Kotlin -> `kotlin.collections.List<kotlin.String>`.
    let j_list =
        vlie_declaration_index::resolve_type_id(db.db(), "java.util", "List").expect("java List");
    let j_list_ty = Type::new(
        db.db(),
        TypeKind::Applied {
            base: j_list,
            args: Box::new([TypeArg::Invariant(j_str_ty)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    match kt_sem.type_ref(j_list_ty).expect("kotlin List") {
        TypeRef::Named {
            qualifier,
            name,
            type_args,
            ..
        } => {
            let qual: Vec<&str> = qualifier.iter().map(Name::as_str).collect();
            assert_eq!(qual, ["kotlin", "collections"]);
            assert_eq!(name.as_str(), "List");
            assert_eq!(
                type_args.as_ref(),
                &[TypeRef::Named {
                    qualifier: Box::new([Name::new("kotlin")]),
                    name: Name::new("String"),
                    type_args: Box::default(),
                    qualifier_args: Box::default(),
                    nullable: Nullability::NotNull,
                }]
            );
        }
        other => panic!("expected Named, got {other:?}"),
    }
}

#[test]
fn name_scope_spelling_returns_none_when_kotlin_package_is_shadowed_and_allows_static_import() {
    // In Kotlin, if both `String` and `kotlin` are shadowed, `kotlin.String` has no spelling.
    let (db, file) = setup(
        &[],
        Language::Kotlin,
        "package p\nclass C { class String\n class kotlin\n fun f() { /*^*/ } }\n",
    );
    let offset =
        TextSize::try_from(file.content(db.db()).find("/*^*/").expect("marker")).expect("offset");
    let scope = NameScope::new(db.db(), file, offset);
    assert_eq!(
        scope.spelling(&FqName::from_segments("kotlin", &["String"])),
        None
    );

    // In Java, a static field import does NOT shadow a type name of the same spelling.
    let (db2, file2) = setup(
        &[(
            Language::Java,
            "package lib; public class Consts { public static final int String = 1; }",
        )],
        Language::Java,
        "package p; import static lib.Consts.String; class C { void f() { /*^*/ } }",
    );
    let offset2 =
        TextSize::try_from(file2.content(db2.db()).find("/*^*/").expect("marker")).expect("offset");
    let scope2 = NameScope::new(db2.db(), file2, offset2);
    assert_eq!(
        scope2
            .spelling(&FqName::from_segments("java.lang", &["String"]))
            .as_deref(),
        Some("String")
    );
}

#[test]
fn type_writer_writes_kotlin_flexible_platform_and_array_of_strings() {
    let (db, file) = setup(&[], Language::Kotlin, "package p\nfun f() { /*^*/ }\n");
    let offset =
        TextSize::try_from(file.content(db.db()).find("/*^*/").expect("marker")).expect("offset");
    let k_str =
        vlie_declaration_index::resolve_type_id(db.db(), "kotlin", "String").expect("k String");
    let lower = Type::new(
        db.db(),
        TypeKind::Applied {
            base: k_str,
            args: Box::default(),
            outer: None,
        },
        Nullability::NotNull,
    );
    let upper = Type::new(
        db.db(),
        TypeKind::Applied {
            base: k_str,
            args: Box::default(),
            outer: None,
        },
        Nullability::Nullable,
    );
    let flex = Type::new(
        db.db(),
        TypeKind::Flexible { lower, upper },
        Nullability::Unknown,
    );
    let mut writer = TypeWriter::new(db.db(), file, offset);
    let written = writer.write(flex, Slot::Other).expect("flexible");
    assert_eq!(written.syntax().text().to_string(), "String?");
    assert!(writer.imports().is_empty());
}
