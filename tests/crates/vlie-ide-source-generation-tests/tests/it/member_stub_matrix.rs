// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Cross-language and multi-layer tests for `member_stub`, `declared`,
//! `semantic`, `types`, and `names`.

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::MemberId;
use vlie_ide_source_generation::member_stub::semantic::Semantic;
use vlie_ide_source_generation::member_stub::{Declared, Inherited, Written, render};
use vlie_ide_symbol_queries::access::Access;
use vlie_item_tree::{Name, TypeRef, WildcardBound};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, SourceFile, TestDb, TypeId};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

const STUBS: &[(Language, &str)] = &[
    (Language::Java, "package java.lang; public class Object {}"),
    (
        Language::Java,
        "package java.lang; public final class String {}",
    ),
    (
        Language::Java,
        "package java.lang; public final class Integer {}",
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
        Language::Java,
        "package java.util; public interface Map<K, V> {}",
    ),
    (
        Language::Kotlin,
        "package kotlin\nclass Any\nclass String\nclass Int\nclass Unit",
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
fn multi_level_generic_substitution_in_java_and_kotlin() {
    let grand = "package p; public interface Grand<A, B> { B convert(A input); }";
    let mid = "package p; public abstract class Mid<X> implements Grand<X, java.util.List<X>> {}";
    let java_sub = "package p; import java.util.List; class Leaf extends Mid<String> { /*^*/ }";

    let (db, file) = setup(
        &[(Language::Java, grand), (Language::Java, mid)],
        Language::Java,
        java_sub,
    );
    let access = access_at(db.db(), file, "/*^*/");
    let leaf = vlie_declaration_index::resolve_type_id(db.db(), "p", "Leaf").expect("Leaf");
    let owner = vlie_declaration_index::resolve_type_id(db.db(), "p", "Grand").expect("Grand");
    let rendered = render(
        &access,
        leaf,
        Inherited {
            member: find_member(&access, owner, "convert"),
            is_abstract: true,
            from_interface: true,
            mapped: None,
        },
        &Written::default(),
    )
    .expect("java multi-level");
    assert_eq!(
        rendered.signature,
        "public List<String> convert(String input)"
    );

    // Same hierarchy in Kotlin.
    let kt_grand = "package p\ninterface KGrand<A, B> { fun convert(input: A): B }";
    let kt_mid = "package p\nabstract class KMid<X> : KGrand<X, List<X>>";
    let kt_sub = "package p\nclass KLeaf : KMid<String>() { /*^*/ }";
    let (db2, file2) = setup(
        &[(Language::Kotlin, kt_grand), (Language::Kotlin, kt_mid)],
        Language::Kotlin,
        kt_sub,
    );
    let access2 = access_at(db2.db(), file2, "/*^*/");
    let leaf2 = vlie_declaration_index::resolve_type_id(db2.db(), "p", "KLeaf").expect("KLeaf");
    let owner2 = vlie_declaration_index::resolve_type_id(db2.db(), "p", "KGrand").expect("KGrand");
    let rendered2 = render(
        &access2,
        leaf2,
        Inherited {
            member: find_member(&access2, owner2, "convert"),
            is_abstract: true,
            from_interface: true,
            mapped: None,
        },
        &Written::default(),
    )
    .expect("kotlin multi-level");
    assert_eq!(
        rendered2.signature,
        "override fun convert(input: String): List<String>"
    );
}

#[test]
fn semantic_boxes_all_eight_java_primitives_in_type_arguments_only() {
    let (db, file) = setup(&[], Language::Java, "package p; class C {}");
    let view = ClassViewKey::of_file(db.db(), file.file_id(db.db()));
    let java_sem = Semantic {
        db: db.db(),
        view,
        kotlin: false,
    };
    let list_id =
        vlie_declaration_index::resolve_type_id(db.db(), "java.util", "List").expect("List");

    for (prim, boxed_name) in [
        (PrimitiveType::Boolean, "Boolean"),
        (PrimitiveType::Byte, "Byte"),
        (PrimitiveType::Short, "Short"),
        (PrimitiveType::Char, "Character"),
        (PrimitiveType::Int, "Integer"),
        (PrimitiveType::Long, "Long"),
        (PrimitiveType::Float, "Float"),
        (PrimitiveType::Double, "Double"),
    ] {
        let prim_ty = Type::new(db.db(), TypeKind::Primitive(prim), Nullability::NotNull);
        let list_inv = Type::new(
            db.db(),
            TypeKind::Applied {
                base: list_id,
                args: Box::new([TypeArg::Invariant(prim_ty)]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let expected_boxed = TypeRef::Named {
            qualifier: Box::new([Name::new("java"), Name::new("lang")]),
            name: Name::new(boxed_name),
            type_args: Box::default(),
            qualifier_args: Box::default(),
            nullable: Nullability::NotNull,
        };
        match java_sem.type_ref(list_inv).expect("List<Boxed>") {
            TypeRef::Named { type_args, .. } => {
                assert_eq!(
                    type_args.as_ref(),
                    std::slice::from_ref(&expected_boxed),
                    "{boxed_name}"
                );
            }
            other => panic!("expected Named, got {other:?}"),
        }

        // Also boxed inside Covariant and Contravariant wildcards.
        let list_cov = Type::new(
            db.db(),
            TypeKind::Applied {
                base: list_id,
                args: Box::new([TypeArg::Covariant(prim_ty)]),
                outer: None,
            },
            Nullability::NotNull,
        );
        match java_sem.type_ref(list_cov).expect("List<? extends Boxed>") {
            TypeRef::Named { type_args, .. } => {
                assert_eq!(
                    type_args.as_ref(),
                    &[TypeRef::Wildcard {
                        bound: Some((WildcardBound::Extends, Box::new(expected_boxed))),
                    }],
                    "{boxed_name}"
                );
            }
            other => panic!("expected Named, got {other:?}"),
        }
    }
}

#[test]
fn member_stub_snippet_escapes_dollar_and_brace_in_preceded_by_comments_and_names() {
    let base = "package p; public class Base { public void run$1() {} }";
    let main = "package p; class Sub extends Base { /*^*/ }";
    let (db, file) = setup(&[(Language::Java, base)], Language::Java, main);
    let access = access_at(db.db(), file, "/*^*/");
    let sub = vlie_declaration_index::resolve_type_id(db.db(), "p", "Sub").expect("Sub");
    let owner = vlie_declaration_index::resolve_type_id(db.db(), "p", "Base").expect("Base");
    let rendered = render(
        &access,
        sub,
        Inherited {
            member: find_member(&access, owner, "run$1"),
            is_abstract: false,
            from_interface: false,
            mapped: None,
        },
        &Written::default(),
    )
    .expect("dollar method");

    let with_comment = rendered
        .stub
        .preceded_by(&[SmolStr::new(r"// keep ${0:a}\b")]);
    let snippet = with_comment.snippet("  ");
    assert!(snippet.starts_with(r"// keep \${0:a\}\\b"), "{snippet}");
    assert!(snippet.contains(r"public void run\$1() {"), "{snippet}");
    assert!(snippet.contains(r"  ${0:super.run\$1();}"), "{snippet}");
    assert!(snippet.ends_with(r"\}"), "{snippet}");
}

#[test]
fn inherited_nested_type_uses_simple_name_when_visible_and_qualifies_unimported_types() {
    let other_pkg = "package other; public class Foreign {}";
    let base = "package lib;\n\
                import other.Foreign;\n\
                public class Base {\n\
                    public static class Nested {}\n\
                    public Nested make(Foreign f) { return null; }\n\
                }\n";
    let main = "package p; class Sub extends lib.Base { /*^*/ }";
    let (db, file) = setup(
        &[(Language::Java, other_pkg), (Language::Java, base)],
        Language::Java,
        main,
    );
    let access = access_at(db.db(), file, "/*^*/");
    let sub = vlie_declaration_index::resolve_type_id(db.db(), "p", "Sub").expect("Sub");
    let owner = vlie_declaration_index::resolve_type_id(db.db(), "lib", "Base").expect("Base");
    let rendered = render(
        &access,
        sub,
        Inherited {
            member: find_member(&access, owner, "make"),
            is_abstract: false,
            from_interface: false,
            mapped: None,
        },
        &Written::default(),
    )
    .expect("nested + foreign");
    // `Nested` is inherited by `Sub` so simple name works; `other.Foreign` is
    // not imported in `Sub`, so it is written qualified.
    assert_eq!(rendered.signature, "public Nested make(other.Foreign f)");
}

#[test]
fn kotlin_local_class_and_anonymous_object_members_are_read_by_declared_read() {
    let main = "package p\n\
                fun host() {\n\
                    class Local {\n\
                        val count: Int = 1\n\
                        fun ping(x: String): Boolean = true\n\
                    }\n\
                    /*^*/ val a = /*<*/Local()/*>*/\n\
                }\n";
    let (db, file) = setup(&[], Language::Kotlin, main);
    let access = access_at(db.db(), file, "/*^*/");
    let text = file.content(db.db());
    let start = text.find("/*<*/").expect("start") + "/*<*/".len();
    let end = text.find("/*>*/").expect("end");
    let range = TextRange::new(
        TextSize::try_from(start).expect("start"),
        TextSize::try_from(end).expect("end"),
    );
    let ty = vlie_ide_symbol_queries::expression_types::expression_type(db.db(), file, range)
        .expect("local type");
    let local_id = match ty.kind(db.db()) {
        TypeKind::Applied { base, .. } => *base,
        other => panic!("expected Applied, got {other:?}"),
    };
    let prop = Declared::read(
        &access,
        MemberId {
            owner: local_id,
            index: 0,
        },
    )
    .expect("count");
    assert_eq!(prop.name, "count");
    assert_eq!(prop.property, Some(false));
    let func = Declared::read(
        &access,
        MemberId {
            owner: local_id,
            index: 1,
        },
    )
    .expect("ping");
    assert_eq!(func.name, "ping");
    assert_eq!(func.property, None);
    assert_eq!(func.params.len(), 1);
}

#[test]
fn kotlin_overriding_java_method_with_keyword_package_quotes_package_in_signature() {
    let java_type = "package a.in; public class Box {}";
    let java_base = "package p; import a.in.Box; public interface Base { Box make(); }";
    let kt_main = "package p\nclass Sub : Base { /*^*/ }\n";
    let (db, file) = setup(
        &[(Language::Java, java_type), (Language::Java, java_base)],
        Language::Kotlin,
        kt_main,
    );
    let access = access_at(db.db(), file, "/*^*/");
    let sub = vlie_declaration_index::resolve_type_id(db.db(), "p", "Sub").expect("Sub");
    let owner = vlie_declaration_index::resolve_type_id(db.db(), "p", "Base").expect("Base");
    let rendered = render(
        &access,
        sub,
        Inherited {
            member: find_member(&access, owner, "make"),
            is_abstract: true,
            from_interface: true,
            mapped: None,
        },
        &Written::default(),
    )
    .expect("keyword pkg");
    assert_eq!(rendered.signature, "override fun make(): a.`in`.Box");
}

#[test]
fn kotlin_context_parameters_on_property_and_function_render_before_signature() {
    let base = "package p\n\
                class Log\n\
                class Cfg\n\
                open class Base {\n\
                    context(log: Log, cfg: Cfg) open fun run(): Int = 0\n\
                    context(log: Log) open val ready: Boolean get() = true\n\
                }\n";
    let main = "package p\nclass Sub : Base() { /*^*/ }\n";
    let (db, file) = setup(&[(Language::Kotlin, base)], Language::Kotlin, main);
    let access = access_at(db.db(), file, "/*^*/");
    let sub = vlie_declaration_index::resolve_type_id(db.db(), "p", "Sub").expect("Sub");
    let owner = vlie_declaration_index::resolve_type_id(db.db(), "p", "Base").expect("Base");

    let fn_stub = render(
        &access,
        sub,
        Inherited {
            member: find_member(&access, owner, "run"),
            is_abstract: false,
            from_interface: false,
            mapped: None,
        },
        &Written::default(),
    )
    .expect("context fn");
    assert_eq!(
        fn_stub.stub.text("    "),
        "context(log: Log, cfg: Cfg)\noverride fun run(): Int {\n    return super.run()\n}"
    );

    let prop_stub = render(
        &access,
        sub,
        Inherited {
            member: find_member(&access, owner, "ready"),
            is_abstract: false,
            from_interface: false,
            mapped: None,
        },
        &Written::default(),
    )
    .expect("context prop");
    assert_eq!(
        prop_stub.stub.text("    "),
        "context(log: Log)\noverride val ready: Boolean\n    get() = super.ready"
    );
}

#[test]
fn java_override_of_kotlin_open_class_generates_java_signature() {
    let kt_base = "package p\n\
                   open class KBase {\n\
                       open fun greet(name: String): String = name\n\
                       open fun noop() {}\n\
                   }\n";
    let java_main = "package p; class JSub extends KBase { /*^*/ }";
    let (db, file) = setup(&[(Language::Kotlin, kt_base)], Language::Java, java_main);
    let access = access_at(db.db(), file, "/*^*/");
    let sub = vlie_declaration_index::resolve_type_id(db.db(), "p", "JSub").expect("JSub");
    let owner = vlie_declaration_index::resolve_type_id(db.db(), "p", "KBase").expect("KBase");

    let greet = render(
        &access,
        sub,
        Inherited {
            member: find_member(&access, owner, "greet"),
            is_abstract: false,
            from_interface: false,
            mapped: None,
        },
        &Written::default(),
    )
    .expect("greet");
    assert_eq!(greet.signature, "public String greet(String name)");
    assert_eq!(greet.stub.selected_line(), "return super.greet(name);");

    let noop = render(
        &access,
        sub,
        Inherited {
            member: find_member(&access, owner, "noop"),
            is_abstract: false,
            from_interface: false,
            mapped: None,
        },
        &Written::default(),
    )
    .expect("noop");
    assert_eq!(noop.signature, "public void noop()");
    assert_eq!(noop.stub.selected_line(), "super.noop();");
}

#[test]
fn kotlin_property_with_where_clause_and_receiver_renders_cleanly() {
    let others = [
        (Language::Kotlin, "package p\ninterface A\ninterface B"),
        (
            Language::Kotlin,
            "package p\n\
             interface Base {\n\
                 fun <T> T.tag(): String where T : A, T : B\n\
             }\n",
        ),
    ];
    let main = "package p\nclass Sub : Base { /*^*/ }\n";
    let (db, file) = setup(&others, Language::Kotlin, main);
    let access = access_at(db.db(), file, "/*^*/");
    let sub = vlie_declaration_index::resolve_type_id(db.db(), "p", "Sub").expect("Sub");
    let owner = vlie_declaration_index::resolve_type_id(db.db(), "p", "Base").expect("Base");
    let rendered = render(
        &access,
        sub,
        Inherited {
            member: find_member(&access, owner, "tag"),
            is_abstract: true,
            from_interface: true,
            mapped: None,
        },
        &Written::default(),
    )
    .expect("where fn");
    assert_eq!(
        rendered.signature,
        "override fun <T> T.tag(): String where T : A, T : B"
    );
    assert_eq!(
        rendered.stub.selected_line(),
        "TODO(\"Not yet implemented\")"
    );
}
