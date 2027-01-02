// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Direct unit tests of `vlie_ide_source_generation::member_stub` for Kotlin
//! overrides: `suspend`, properties, `vararg`, receivers, `where`, visibility,
//! `equals`, and mapped Java-to-Kotlin overrides.

use rowan::TextSize;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_hir_queries::{DefKind, MemberId};
use vlie_ide_source_generation::member_stub::{Inherited, Rendered, Written, render};
use vlie_ide_symbol_queries::access::Access;
use vlie_item_tree::Visibility;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, SourceFile, TestDb, TypeId};

const COMMON_STUBS: &[(Language, &str)] = &[
    (
        Language::Java,
        "package java.lang; public class Object { public boolean equals(Object o) { return false; } }",
    ),
    (
        Language::Java,
        "package java.lang; public final class String {}",
    ),
    (
        Language::Java,
        "package java.util; public interface Set<E> {}",
    ),
    (
        Language::Java,
        "package java.util; public interface NavigableSet<E> extends Set<E> {}",
    ),
    (
        Language::Java,
        "package java.util; public interface Map<K, V> { Set<K> keySet(); }",
    ),
    (
        Language::Kotlin,
        "package kotlin.collections\ninterface Set<out E>\ninterface Map<K, out V> { val keys: Set<K> }",
    ),
];

fn setup(others: &[(Language, &str)], main: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    for &(lang, text) in COMMON_STUBS.iter().chain(others) {
        db.add_file_lang(text, lang);
    }
    let file = db.add_kotlin(main).0;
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
fn render_kotlin(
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
) -> Rendered {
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
    render(&access, class, inherited, written).expect("rendered")
}

#[test]
fn kotlin_suspend_function_concrete_and_abstract_overrides() {
    let base = "package p\n\
                abstract class Base {\n\
                    open suspend fun fetch(id: Int): String = \"\"\n\
                    abstract suspend fun close()\n\
                }\n";
    let main = "package p\nclass Sub : Base() { /*^*/ }\n";

    let concrete = render_kotlin(
        &[(Language::Kotlin, base)],
        main,
        "p",
        "Sub",
        "p",
        "Base",
        "fetch",
        false,
        false,
        &Written::default(),
    );
    assert_eq!(
        concrete.signature,
        "override suspend fun fetch(id: Int): String"
    );
    assert_eq!(
        concrete.stub.text("    "),
        "override suspend fun fetch(id: Int): String {\n    return super.fetch(id)\n}"
    );

    let abstract_fn = render_kotlin(
        &[(Language::Kotlin, base)],
        main,
        "p",
        "Sub",
        "p",
        "Base",
        "close",
        true,
        false,
        &Written::default(),
    );
    assert_eq!(abstract_fn.signature, "override suspend fun close()");
    assert_eq!(
        abstract_fn.stub.text("    "),
        "override suspend fun close() {\n    TODO(\"Not yet implemented\")\n}"
    );
}

#[test]
fn kotlin_val_and_var_property_overrides_and_mutable_widening() {
    let base = "package p\n\
                abstract class Base {\n\
                    open val readOnly: Int = 1\n\
                    open var mutableProp: String = \"\"\n\
                    abstract var abstractVar: Int\n\
                }\n";
    let main = "package p\nclass Sub : Base() { /*^*/ }\n";

    // Concrete val -> getter calls super.
    let val_stub = render_kotlin(
        &[(Language::Kotlin, base)],
        main,
        "p",
        "Sub",
        "p",
        "Base",
        "readOnly",
        false,
        false,
        &Written::default(),
    );
    assert_eq!(
        val_stub.stub.text("    "),
        "override val readOnly: Int\n    get() = super.readOnly"
    );
    assert_eq!(val_stub.stub.selected_line(), "get() = super.readOnly");

    // Concrete val overridden with `var` (Written.mutable = true): getter calls
    // super, setter has no super setter so uses a placeholder body.
    let val_as_var = render_kotlin(
        &[(Language::Kotlin, base)],
        main,
        "p",
        "Sub",
        "p",
        "Base",
        "readOnly",
        false,
        false,
        &Written {
            mutable: true,
            ..Written::default()
        },
    );
    assert_eq!(
        val_as_var.stub.text("    "),
        "override var readOnly: Int\n    get() = super.readOnly\n    set(value) { TODO(\"Not yet implemented\") }"
    );

    // Concrete var -> both getter and setter call super.
    let var_stub = render_kotlin(
        &[(Language::Kotlin, base)],
        main,
        "p",
        "Sub",
        "p",
        "Base",
        "mutableProp",
        false,
        false,
        &Written::default(),
    );
    assert_eq!(
        var_stub.stub.text("    "),
        "override var mutableProp: String\n    get() = super.mutableProp\n    set(value) { super.mutableProp = value }"
    );

    // Abstract var -> both getter and setter use a placeholder body.
    let abs_var = render_kotlin(
        &[(Language::Kotlin, base)],
        main,
        "p",
        "Sub",
        "p",
        "Base",
        "abstractVar",
        true,
        false,
        &Written::default(),
    );
    assert_eq!(
        abs_var.stub.text("    "),
        "override var abstractVar: Int\n    get() = TODO(\"Not yet implemented\")\n    set(value) { TODO(\"Not yet implemented\") }"
    );
}

#[test]
fn kotlin_vararg_uses_spread_operator_in_super_call() {
    let base = "package p\nopen class Base { open fun join(prefix: String, vararg parts: String): String = \"\" }\n";
    let main = "package p\nclass Sub : Base() { /*^*/ }\n";
    let rendered = render_kotlin(
        &[(Language::Kotlin, base)],
        main,
        "p",
        "Sub",
        "p",
        "Base",
        "join",
        false,
        false,
        &Written::default(),
    );
    assert_eq!(
        rendered.signature,
        "override fun join(prefix: String, vararg parts: String): String"
    );
    assert_eq!(
        rendered.stub.selected_line(),
        "return super.join(prefix, *parts)"
    );
}

#[test]
fn kotlin_function_type_receiver_is_parenthesized_and_disables_super_call() {
    let base = "package p\n\
                open class Base {\n\
                    open fun ((Int) -> String).invokeWith(x: Int): String = \"\"\n\
                    open fun String.trimSelf(): String = \"\"\n\
                }\n";
    let main = "package p\nclass Sub : Base() { /*^*/ }\n";

    let fn_recv = render_kotlin(
        &[(Language::Kotlin, base)],
        main,
        "p",
        "Sub",
        "p",
        "Base",
        "invokeWith",
        false,
        false,
        &Written::default(),
    );
    assert_eq!(
        fn_recv.signature,
        "override fun ((Int) -> String).invokeWith(x: Int): String"
    );
    // Member extensions cannot call `super`.
    assert_eq!(
        fn_recv.stub.selected_line(),
        "TODO(\"Not yet implemented\")"
    );

    let str_recv = render_kotlin(
        &[(Language::Kotlin, base)],
        main,
        "p",
        "Sub",
        "p",
        "Base",
        "trimSelf",
        false,
        false,
        &Written::default(),
    );
    assert_eq!(str_recv.signature, "override fun String.trimSelf(): String");
    assert_eq!(
        str_recv.stub.selected_line(),
        "TODO(\"Not yet implemented\")"
    );
}

#[test]
fn kotlin_multiple_bounds_emit_where_clause_and_single_bound_stays_inline() {
    let others = [
        (Language::Kotlin, "package p\ninterface A\ninterface B"),
        (
            Language::Kotlin,
            "package p\n\
             open class Base {\n\
                 open fun <T, U : A> multi(t: T, u: U): T where T : A, T : B = t\n\
             }\n",
        ),
    ];
    let main = "package p\nclass Sub : Base() { /*^*/ }\n";
    let rendered = render_kotlin(
        &others,
        main,
        "p",
        "Sub",
        "p",
        "Base",
        "multi",
        false,
        false,
        &Written::default(),
    );
    assert_eq!(
        rendered.signature,
        "override fun <T, U : A> multi(t: T, u: U): T where T : A, T : B"
    );
}

#[test]
fn kotlin_visibility_widening_and_modifiers() {
    let base = "package p\n\
                open class Base {\n\
                    protected open fun prot() {}\n\
                    internal open fun inter() {}\n\
                    open fun pub() {}\n\
                }\n";
    let main = "package p\nclass Sub : Base() { /*^*/ }\n";

    // Protected stays protected by default.
    let prot = render_kotlin(
        &[(Language::Kotlin, base)],
        main,
        "p",
        "Sub",
        "p",
        "Base",
        "prot",
        false,
        false,
        &Written::default(),
    );
    assert_eq!(prot.signature, "protected override fun prot()");

    // Protected widened to public emits explicit `public`.
    let widened = render_kotlin(
        &[(Language::Kotlin, base)],
        main,
        "p",
        "Sub",
        "p",
        "Base",
        "prot",
        false,
        false,
        &Written {
            visibility: Some(Visibility::Public),
            modifiers: vec![SmolStr::new("final")],
            ..Written::default()
        },
    );
    assert_eq!(widened.signature, "public final override fun prot()");

    // Internal stays internal.
    let inter = render_kotlin(
        &[(Language::Kotlin, base)],
        main,
        "p",
        "Sub",
        "p",
        "Base",
        "inter",
        false,
        false,
        &Written::default(),
    );
    assert_eq!(inter.signature, "internal override fun inter()");

    // Public inherited omits redundant `public`.
    let pub_stub = render_kotlin(
        &[(Language::Kotlin, base)],
        main,
        "p",
        "Sub",
        "p",
        "Base",
        "pub",
        false,
        false,
        &Written::default(),
    );
    assert_eq!(pub_stub.signature, "override fun pub()");
    assert_eq!(pub_stub.stub.selected_line(), "super.pub()");
}

#[test]
fn kotlin_java_equals_override_uses_nullable_any() {
    let main = "package p\nclass Sub { /*^*/ }\n";
    let rendered = render_kotlin(
        &[],
        main,
        "p",
        "Sub",
        "java.lang",
        "Object",
        "equals",
        false,
        false,
        &Written::default(),
    );
    assert_eq!(rendered.signature, "override fun equals(o: Any?): Boolean");
    assert_eq!(rendered.stub.selected_line(), "return super.equals(o)");
}

#[test]
fn kotlin_backtick_quotes_keyword_method_and_parameter_names() {
    let java_base =
        "package p; public class Base { public int object(int in, String val) { return in; } }";
    let main = "package p\nclass Sub : Base() { /*^*/ }\n";
    let rendered = render_kotlin(
        &[(Language::Java, java_base)],
        main,
        "p",
        "Sub",
        "p",
        "Base",
        "object",
        false,
        false,
        &Written::default(),
    );
    assert_eq!(
        rendered.signature,
        "override fun `object`(`in`: Int, `val`: String): Int"
    );
    assert_eq!(
        rendered.stub.selected_line(),
        "return super.`object`(`in`, `val`)"
    );
}

#[test]
fn kotlin_mapped_member_uses_kotlin_property_and_preserves_narrowed_java_return_type() {
    let narrow_map = "package p;\n\
                      import java.util.Map;\n\
                      import java.util.NavigableSet;\n\
                      public interface NarrowMap<K, V> extends Map<K, V> {\n\
                          NavigableSet<K> keySet();\n\
                      }\n";
    let main = "package p\nclass Sub : NarrowMap<String, Int> { /*^*/ }\n";
    let (db, file) = setup(&[(Language::Java, narrow_map)], main);
    let access = access_at(db.db(), file, "/*^*/");
    let class = vlie_declaration_index::resolve_type_id(db.db(), "p", "Sub").expect("Sub");
    let narrow =
        vlie_declaration_index::resolve_type_id(db.db(), "p", "NarrowMap").expect("NarrowMap");
    let kt_map =
        vlie_declaration_index::resolve_type_id(db.db(), "kotlin.collections", "Map").expect("Map");

    let java_member = find_member(&access, narrow, "keySet");
    let kt_prop = find_member(&access, kt_map, "keys");

    // Because `NavigableSet` narrows `Set`, `narrows()` is true: the override
    // takes the Kotlin property name `keys` and keeps `java.util.NavigableSet<String>`.
    let rendered = render(
        &access,
        class,
        Inherited {
            member: java_member,
            is_abstract: true,
            from_interface: true,
            mapped: Some(DefKind::Property(kt_prop)),
        },
        &Written::default(),
    )
    .expect("mapped narrowed");
    assert_eq!(rendered.name, "keys");
    assert!(
        rendered
            .signature
            .starts_with("override val keys: java.util.NavigableSet<String>"),
        "{}",
        rendered.signature
    );

    // Without narrowing (plain `Map.keySet()` -> `kotlin.collections.Map.keys`):
    let plain_main = "package p\nclass PlainSub : java.util.Map<String, Int> { /*^*/ }\n";
    let (db2, file2) = setup(&[], plain_main);
    let access2 = access_at(db2.db(), file2, "/*^*/");
    let plain_sub =
        vlie_declaration_index::resolve_type_id(db2.db(), "p", "PlainSub").expect("PlainSub");
    let java_map =
        vlie_declaration_index::resolve_type_id(db2.db(), "java.util", "Map").expect("java Map");
    let kt_map2 = vlie_declaration_index::resolve_type_id(db2.db(), "kotlin.collections", "Map")
        .expect("kt Map");
    let j_keyset = find_member(&access2, java_map, "keySet");
    let k_keys = find_member(&access2, kt_map2, "keys");
    let plain_rendered = render(
        &access2,
        plain_sub,
        Inherited {
            member: j_keyset,
            is_abstract: true,
            from_interface: true,
            mapped: Some(DefKind::Property(k_keys)),
        },
        &Written::default(),
    )
    .expect("mapped plain");
    assert_eq!(plain_rendered.name, "keys");
    assert_eq!(plain_rendered.signature, "override val keys: Set<String>");
}
