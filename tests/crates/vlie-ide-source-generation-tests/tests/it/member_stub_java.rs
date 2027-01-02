// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Direct unit tests of `vlie_ide_source_generation::member_stub` for Java
//! overrides, `MemberStub`, `snippet_escape`, `Inherited`, and `Written`.

use rowan::TextSize;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_hir_queries::{DefKind, MemberId};
use vlie_ide_source_generation::member_stub::{
    Inherited, Rendered, Written, render, snippet_escape,
};
use vlie_ide_symbol_queries::access::Access;
use vlie_item_tree::Visibility;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, SourceFile, TestDb, TypeId};

const JDK_STUBS: &[&str] = &[
    "package java.lang; public class Object {}",
    "package java.lang; public final class String {}",
    "package java.lang; public class Exception {}",
    "package java.lang; public @interface Override {}",
    "package java.io; public class IOException extends Exception {}",
    "package java.util; public interface List<E> {}",
];

fn setup(others: &[(Language, &str)], main: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    for stub in JDK_STUBS {
        db.add_java(stub);
    }
    for &(lang, text) in others {
        db.add_file_lang(text, lang);
    }
    let file = db.add_java(main).0;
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

#[expect(
    clippy::too_many_arguments,
    reason = "test helper takes fixture sources, target coordinates, and override flags"
)]
fn render_java(
    others: &[(Language, &str)],
    main: &str,
    sub_pkg: &str,
    sub_name: &str,
    owner_pkg: &str,
    owner_name: &str,
    member_name: &str,
    is_abstract: bool,
    from_interface: bool,
    written: &Written,
) -> Option<Rendered> {
    let (db, file) = setup(others, main);
    let access = access_at(db.db(), file, "/*^*/");
    let class =
        vlie_declaration_index::resolve_type_id(db.db(), sub_pkg, sub_name).expect("subclass");
    let owner =
        vlie_declaration_index::resolve_type_id(db.db(), owner_pkg, owner_name).expect("owner");
    let member = find_member(&access, owner, member_name);
    let inherited = Inherited {
        member,
        is_abstract,
        from_interface,
        mapped: None,
    };
    render(&access, class, inherited, written)
}

#[test]
fn snippet_escape_escapes_backslash_dollar_and_closing_brace() {
    assert_eq!(snippet_escape("plain text"), "plain text");
    assert_eq!(snippet_escape(r"a\b"), r"a\\b");
    assert_eq!(snippet_escape("$foo"), r"\$foo");
    assert_eq!(snippet_escape("a}b"), r"a\}b");
    assert_eq!(snippet_escape("${0:val}"), r"\${0:val\}");
    assert_eq!(snippet_escape(r"\$}"), r"\\\$\}");
    assert_eq!(snippet_escape("{open only"), "{open only");
}

#[test]
fn inherited_is_property_only_for_property_def_kind() {
    let (db, file) = setup(
        &[(
            Language::Java,
            "package p; public class Base { public void f() {} }",
        )],
        "package p; class Sub extends Base { /*^*/ }",
    );
    let access = access_at(db.db(), file, "/*^*/");
    let owner = vlie_declaration_index::resolve_type_id(db.db(), "p", "Base").expect("Base");
    let member = find_member(&access, owner, "f");

    let plain = Inherited {
        member,
        is_abstract: false,
        from_interface: false,
        mapped: None,
    };
    assert!(!plain.is_property());

    let as_fn = Inherited {
        member,
        is_abstract: false,
        from_interface: false,
        mapped: Some(DefKind::Function(member)),
    };
    assert!(!as_fn.is_property());

    let as_prop = Inherited {
        member,
        is_abstract: false,
        from_interface: false,
        mapped: Some(DefKind::Property(member)),
    };
    assert!(as_prop.is_property());
}

#[test]
fn member_stub_text_selected_line_snippet_and_preceded_by() {
    let base = "package p; public class Base { public String label() { return \"\"; } }";
    let main = "package p; class Sub extends Base { /*^*/ }";
    let rendered = render_java(
        &[(Language::Java, base)],
        main,
        "p",
        "Sub",
        "p",
        "Base",
        "label",
        false,
        false,
        &Written::default(),
    )
    .expect("rendered");

    assert_eq!(rendered.name, "label");
    assert_eq!(rendered.signature, "public String label()");
    assert_eq!(rendered.stub.selected_line(), "return super.label();");
    assert_eq!(
        rendered.stub.text("    "),
        "@Override\npublic String label() {\n    return super.label();\n}"
    );
    assert_eq!(
        rendered.stub.text("\t"),
        "@Override\npublic String label() {\n\treturn super.label();\n}"
    );
    assert_eq!(
        rendered.stub.snippet("  "),
        "@Override\npublic String label() {\n  ${0:return super.label();}\n\\}"
    );

    let with_comments = rendered
        .stub
        .preceded_by(&[SmolStr::new("// first"), SmolStr::new("// second")]);
    assert_eq!(with_comments.selected_line(), "return super.label();");
    assert_eq!(
        with_comments.text("  "),
        "// first\n// second\n@Override\npublic String label() {\n  return super.label();\n}"
    );
    assert_eq!(
        with_comments.snippet("  "),
        "// first\n// second\n@Override\npublic String label() {\n  ${0:return super.label();}\n\\}"
    );
}

#[test]
fn java_concrete_void_vs_abstract_vs_interface_default_stubs() {
    let base = "package p; public abstract class Base {\n\
                public void concreteVoid(int a) {}\n\
                public abstract void abstractVoid(int a);\n\
                }\n";
    let main = "package p; class Sub extends Base { /*^*/ }";

    let concrete = render_java(
        &[(Language::Java, base)],
        main,
        "p",
        "Sub",
        "p",
        "Base",
        "concreteVoid",
        false,
        false,
        &Written::default(),
    )
    .expect("concrete");
    assert_eq!(
        concrete.stub.text("    "),
        "@Override\npublic void concreteVoid(int a) {\n    super.concreteVoid(a);\n}"
    );

    let abstract_stub = render_java(
        &[(Language::Java, base)],
        main,
        "p",
        "Sub",
        "p",
        "Base",
        "abstractVoid",
        true,
        false,
        &Written::default(),
    )
    .expect("abstract");
    assert_eq!(
        abstract_stub.stub.text("    "),
        "@Override\npublic void abstractVoid(int a) {\n    throw new UnsupportedOperationException();\n}"
    );

    let iface = "package p; public interface Iface { void act(); }";
    let sub_iface = "package p; interface SubIface extends Iface { /*^*/ }";
    let default_stub = render_java(
        &[(Language::Java, iface)],
        sub_iface,
        "p",
        "SubIface",
        "p",
        "Iface",
        "act",
        true,
        true,
        &Written {
            interface: true,
            ..Written::default()
        },
    )
    .expect("interface default");
    assert_eq!(
        default_stub.stub.text("    "),
        "@Override\ndefault void act() {\n    throw new UnsupportedOperationException();\n}"
    );
}

#[test]
fn java_written_modifiers_visibility_widening_and_annotated_flag() {
    let base = "package p; public class Base {\n\
                protected String prot() { return \"\"; }\n\
                void pkg() {}\n\
                public void pub() {}\n\
                }\n";
    let main = "package p; class Sub extends Base { /*^*/ }";

    // Widen protected -> public, repeat written modifiers, omit @Override.
    let widened = render_java(
        &[(Language::Java, base)],
        main,
        "p",
        "Sub",
        "p",
        "Base",
        "prot",
        false,
        false,
        &Written {
            modifiers: vec![SmolStr::new("final"), SmolStr::new("synchronized")],
            visibility: Some(Visibility::Public),
            annotated: true,
            interface: false,
            mutable: false,
        },
    )
    .expect("widened");
    assert_eq!(
        widened.stub.text("    "),
        "public final synchronized String prot() {\n    return super.prot();\n}"
    );

    // Narrowing written visibility (public -> protected) keeps public.
    let kept_public = render_java(
        &[(Language::Java, base)],
        main,
        "p",
        "Sub",
        "p",
        "Base",
        "pub",
        false,
        false,
        &Written {
            visibility: Some(Visibility::Protected),
            ..Written::default()
        },
    )
    .expect("kept public");
    assert_eq!(kept_public.signature, "public void pub()");

    // Package-private stays package-private when nothing wider is written.
    let pkg_stub = render_java(
        &[(Language::Java, base)],
        main,
        "p",
        "Sub",
        "p",
        "Base",
        "pkg",
        false,
        false,
        &Written::default(),
    )
    .expect("pkg");
    assert_eq!(pkg_stub.signature, "void pkg()");
}

#[test]
fn java_override_annotation_qualifies_when_override_is_shadowed() {
    let base = "package p; public class Base { public void run() {} }";
    for main in [
        "package p; class Sub extends Base { static class Override {} /*^*/ }",
        "package p; class Override {} class Sub extends Base { /*^*/ }",
    ] {
        let rendered = render_java(
            &[(Language::Java, base)],
            main,
            "p",
            "Sub",
            "p",
            "Base",
            "run",
            false,
            false,
            &Written::default(),
        )
        .expect("rendered");
        assert!(
            rendered
                .stub
                .text("    ")
                .starts_with("@java.lang.Override\n"),
            "{}",
            rendered.stub.text("    ")
        );
    }
}

#[test]
fn java_throws_clause_and_multiple_type_parameter_bounds() {
    let others = [
        (Language::Java, "package p; public interface A {}"),
        (Language::Java, "package p; public interface B {}"),
        (
            Language::Java,
            "package p; import java.io.IOException;\n\
             public class Base {\n\
                 public <T extends A & B, U extends Object> T work(T item, U other) throws IOException, Exception { return item; }\n\
             }\n",
        ),
    ];
    let main = "package p; import java.io.IOException; class Sub extends Base { /*^*/ }";
    let rendered = render_java(
        &others,
        main,
        "p",
        "Sub",
        "p",
        "Base",
        "work",
        false,
        false,
        &Written::default(),
    )
    .expect("rendered");
    assert_eq!(
        rendered.signature,
        "public <T extends A & B, U> T work(T item, U other) throws IOException, Exception"
    );
    assert_eq!(
        rendered.stub.selected_line(),
        "return super.work(item, other);"
    );
}

#[test]
fn java_varargs_parameter_writes_ellipsis_and_passes_directly_to_super() {
    let base = "package p; public class Base { public void log(String fmt, Object... args) {} }";
    let main = "package p; class Sub extends Base { /*^*/ }";
    let rendered = render_java(
        &[(Language::Java, base)],
        main,
        "p",
        "Sub",
        "p",
        "Base",
        "log",
        false,
        false,
        &Written::default(),
    )
    .expect("rendered");
    assert_eq!(
        rendered.signature,
        "public void log(String fmt, Object... args)"
    );
    assert_eq!(rendered.stub.selected_line(), "super.log(fmt, args);");
}

#[test]
fn java_renames_kotlin_keyword_and_colliding_parameter_names() {
    let kt_base = "package p\n\
                   open class Base {\n\
                       open fun kw(default: Int, defaultValue: Int) {}\n\
                       open fun nonIdent(`a b`: Int, value: Int) {}\n\
                   }\n";
    let main = "package p; class Sub extends Base { /*^*/ }";

    let kw = render_java(
        &[(Language::Kotlin, kt_base)],
        main,
        "p",
        "Sub",
        "p",
        "Base",
        "kw",
        false,
        false,
        &Written::default(),
    )
    .expect("kw");
    assert_eq!(
        kw.signature,
        "public void kw(int defaultValue2, int defaultValue)"
    );
    assert_eq!(
        kw.stub.selected_line(),
        "super.kw(defaultValue2, defaultValue);"
    );

    let non_ident = render_java(
        &[(Language::Kotlin, kt_base)],
        main,
        "p",
        "Sub",
        "p",
        "Base",
        "nonIdent",
        false,
        false,
        &Written::default(),
    )
    .expect("nonIdent");
    assert_eq!(
        non_ident.signature,
        "public void nonIdent(int value2, int value)"
    );
    assert_eq!(
        non_ident.stub.selected_line(),
        "super.nonIdent(value2, value);"
    );
}

#[test]
fn java_returns_none_for_non_identifier_jvm_method_name() {
    let kt_base = "package p\nopen class Base { open fun `not a java name`() {} }\n";
    let main = "package p; class Sub extends Base { /*^*/ }";
    let rendered = render_java(
        &[(Language::Kotlin, kt_base)],
        main,
        "p",
        "Sub",
        "p",
        "Base",
        "not a java name",
        false,
        false,
        &Written::default(),
    );
    assert!(rendered.is_none());
}
