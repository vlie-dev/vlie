// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_analysis_symbols::scope_helpers` covering enclosing
//! class paths, capture boundaries, type-parameter ownership, Java and Kotlin
//! type-parameter scopes, declarations, and `TypeRef` matching.

use rowan::TextSize;
use smol_str::SmolStr;
use vlie_analysis_symbols::counters::TYPE_PARAM_OWNERS;
use vlie_analysis_symbols::navigation::type_name;
use vlie_analysis_symbols::scope_helpers::{
    decl_simple_name, enclosing_class_path, is_non_capturing_member, kotlin_type_parameter_at,
    own_type_param_names, type_param_names_in_scope, type_param_owners, type_parameter_declaration,
    type_parameter_in_scope,
};
use vlie_core::Language;
use vlie_item_tree::{Annotation, Name, PrimitiveType, TypeRef};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::TestDb;
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::Nullability;

use crate::support::{
    full_root, offset_of, single_java_sealed, single_kotlin_sealed, token_at_offset,
};

fn node_at_in(root: &SyntaxNode, source: &str, context: &str, token: &str) -> SyntaxNode {
    let ctx_start = source
        .find(context)
        .unwrap_or_else(|| panic!("no {context:?}"));
    let rel = context
        .find(token)
        .unwrap_or_else(|| panic!("no {token:?} in {context:?}"));
    let offset = TextSize::try_from(ctx_start + rel).expect("offset fits");
    token_at_offset(root, offset)
        .parent()
        .expect("token parent")
}

fn named_decl(root: &SyntaxNode, kind: SyntaxKind, wanted: &str) -> SyntaxNode {
    root.descendants()
        .find(|n| n.kind() == kind && type_name(n).as_deref() == Some(wanted))
        .unwrap_or_else(|| panic!("no {kind:?} named {wanted:?}"))
}

fn first_descendant(root: &SyntaxNode, kind: SyntaxKind) -> SyntaxNode {
    root.descendants()
        .find(|n| n.kind() == kind)
        .unwrap_or_else(|| panic!("no {kind:?}"))
}

fn ancestor_of_kind(node: &SyntaxNode, kind: SyntaxKind) -> SyntaxNode {
    node.ancestors()
        .find(|a| a.kind() == kind)
        .unwrap_or_else(|| panic!("no {kind:?}"))
}

fn strs(items: &[SmolStr]) -> Vec<&str> {
    items.iter().map(SmolStr::as_str).collect()
}

fn simple_type_ref(name: &str) -> TypeRef {
    TypeRef::named([], Name::new(name))
}

fn dummy_annotation(name: &str) -> Annotation {
    Annotation {
        name: Name::new(name),
        qualifier: None,
        arguments: Box::default(),
        use_site: None,
    }
}

#[test]
fn enclosing_class_path_java_nesting_local_anonymous_and_compact_unit() {
    let source = "\
import java.util.List;
class Outer extends TopBase {
    int outerField;
    class Middle {
        class Inner extends InnerBase { int innerField; }
    }
    void method() {
        class Local { int localField; }
        Runnable anon = new Runnable() {
            @Override public void run() { int inAnon = 1; }
        };
    }
    interface Iface {
        record Rec(int comp) { int recField; }
    }
}
";
    let (db, sf) = single_java_sealed(source);
    let fid = sf.file_id(db.db());
    let root = full_root(db.db(), sf);

    let cases: &[(&str, &str, &[&str])] = &[
        ("import java.util.List;", "List", &[]),
        ("extends TopBase", "TopBase", &[]),
        ("int outerField;", "outerField", &["Outer"]),
        ("extends InnerBase", "InnerBase", &["Outer", "Middle"]),
        (
            "int innerField;",
            "innerField",
            &["Outer", "Middle", "Inner"],
        ),
        ("int localField;", "localField", &["Outer", "Local"]),
        ("int inAnon = 1;", "inAnon", &["Outer"]),
        ("int recField;", "recField", &["Outer", "Iface", "Rec"]),
    ];
    for &(ctx, tok, expected) in cases {
        let path = enclosing_class_path(db.db(), fid, &node_at_in(&root, source, ctx, tok));
        assert_eq!(strs(&path), expected, "{ctx}");
    }

    // Java compact source file: implicit class name comes from file stem (fallback "Main").
    let compact_src = "void main() { int topLocal = 1; }\nclass Helper { int helperField; }\n";
    let mut c_db = TestDb::new();
    let (hello_sf, hello_id) = c_db.add_file_at("src/Hello.java", compact_src, Language::Java);
    let (empty_sf, empty_id) = c_db.add_file_at("", compact_src, Language::Java);
    c_db.seal_workspace();

    let hello_root = full_root(c_db.db(), hello_sf);
    let hello_local = node_at_in(&hello_root, compact_src, "int topLocal = 1;", "topLocal");
    let hello_helper = node_at_in(&hello_root, compact_src, "int helperField;", "helperField");
    assert_eq!(
        strs(&enclosing_class_path(c_db.db(), hello_id, &hello_local)),
        vec!["Hello"]
    );
    assert_eq!(
        strs(&enclosing_class_path(c_db.db(), hello_id, &hello_helper)),
        vec!["Hello", "Helper"]
    );

    let empty_root = full_root(c_db.db(), empty_sf);
    let empty_local = node_at_in(&empty_root, compact_src, "int topLocal = 1;", "topLocal");
    assert_eq!(
        strs(&enclosing_class_path(c_db.db(), empty_id, &empty_local)),
        vec!["Main"]
    );
}

#[test]
fn enclosing_class_path_kotlin_nested_inner_objects_companions_and_backticks() {
    let source = "\
object TopSingleton { val topVal = 1 }
class `Outer Name` {
    class `Nested Name` : SuperBase(callArg) { val nestedVal = 1 }
    inner class Inner {
        companion object { val unnamedCompVal = 1 }
    }
    companion object Factory { val namedCompVal = 1 }
    object NestedObj { val objVal = 1 }
    fun build() {
        val lit = object : Any() { val litVal = 1 }
    }
}
";
    let (db, sf) = single_kotlin_sealed(source);
    let fid = sf.file_id(db.db());
    let root = full_root(db.db(), sf);

    let cases: &[(&str, &str, &[&str])] = &[
        ("val topVal = 1", "topVal", &["TopSingleton"]),
        (": SuperBase(callArg)", "SuperBase", &["Outer Name"]),
        ("(callArg)", "callArg", &["Outer Name", "Nested Name"]),
        (
            "val nestedVal = 1",
            "nestedVal",
            &["Outer Name", "Nested Name"],
        ),
        (
            "val unnamedCompVal = 1",
            "unnamedCompVal",
            &["Outer Name", "Inner", "Companion"],
        ),
        (
            "val namedCompVal = 1",
            "namedCompVal",
            &["Outer Name", "Factory"],
        ),
        ("val objVal = 1", "objVal", &["Outer Name", "NestedObj"]),
        ("val litVal = 1", "litVal", &["Outer Name"]),
    ];
    for &(ctx, tok, expected) in cases {
        let path = enclosing_class_path(db.db(), fid, &node_at_in(&root, source, ctx, tok));
        assert_eq!(strs(&path), expected, "{ctx}");
    }
}

#[test]
fn is_non_capturing_member_kotlin_and_java_declarations() {
    let kt_source = "\
class TopClass {
    class NestedClass
    interface NestedIface
    enum class NestedEnum { A }
    data class NestedData(val x: Int)
    inner class InnerClass
    public inner class PublicInner
    object NestedObj
    companion object
    fun memberFun() { class LocalClass }
    val memberVal = 1
}
class Holder { companion object NamedComp }
object TopObj
fun topFun() { class TopLocal }
";
    let (db_k, sf_k) = single_kotlin_sealed(kt_source);
    let root_k = full_root(db_k.db(), sf_k);

    for (kind, name, expected) in [
        (SyntaxKind::KT_CLASS_DECL, "NestedClass", true),
        (SyntaxKind::KT_CLASS_DECL, "NestedIface", true),
        (SyntaxKind::KT_CLASS_DECL, "NestedEnum", true),
        (SyntaxKind::KT_CLASS_DECL, "NestedData", true),
        (SyntaxKind::KT_OBJECT_DECL, "NestedObj", true),
        (SyntaxKind::KT_OBJECT_DECL, "Companion", true),
        (SyntaxKind::KT_OBJECT_DECL, "NamedComp", true),
        (SyntaxKind::KT_CLASS_DECL, "TopClass", false),
        (SyntaxKind::KT_CLASS_DECL, "InnerClass", false),
        (SyntaxKind::KT_CLASS_DECL, "PublicInner", false),
        (SyntaxKind::KT_CLASS_DECL, "LocalClass", false),
        (SyntaxKind::KT_CLASS_DECL, "TopLocal", false),
        (SyntaxKind::KT_OBJECT_DECL, "TopObj", false),
    ] {
        assert_eq!(
            is_non_capturing_member(&named_decl(&root_k, kind, name)),
            expected,
            "{name}"
        );
    }
    assert!(!is_non_capturing_member(&first_descendant(
        &root_k,
        SyntaxKind::KT_FUN_DECL
    )));
    assert!(!is_non_capturing_member(&first_descendant(
        &root_k,
        SyntaxKind::KT_PROPERTY_DECL
    )));

    // Java declarations always return false (JLS 6.3 keeps outer Java type params in scope).
    let java_source = "\
class Outer {
    static class StaticNested {}
    class NonStaticInner {}
    interface NestedIface {}
    enum NestedEnum { A }
    record NestedRecord(int x) {}
    @interface NestedAnno {}
    static void staticMethod() {}
    void instanceMethod() {}
    static int STATIC_FIELD = 1;
    int instanceField = 2;
    static {}
}
";
    let (db_j, sf_j) = single_java_sealed(java_source);
    let root_j = full_root(db_j.db(), sf_j);
    for kind in [
        SyntaxKind::CLASS_DECL,
        SyntaxKind::INTERFACE_DECL,
        SyntaxKind::ENUM_DECL,
        SyntaxKind::RECORD_DECL,
        SyntaxKind::ANNOTATION_DECL,
        SyntaxKind::METHOD_DECL,
        SyntaxKind::FIELD_DECL,
        SyntaxKind::INITIALIZER_BLOCK,
    ] {
        let mut count = 0usize;
        for node in root_j.descendants().filter(|n| n.kind() == kind) {
            count += 1;
            assert!(!is_non_capturing_member(&node), "Java {kind:?}");
        }
        assert!(count > 0, "fixture has {kind:?}");
    }
}

#[test]
fn own_type_param_names_kotlin_declarations_backticks_and_non_generic() {
    let kt_source = "\
class Box<A, B : Number, out C, in D>
interface Repo<K, V>
fun <reified T, R> convert(x: T): R = TODO()
val <E> List<E>.head: E get() = this[0]
typealias Mapper<In, Out> = (In) -> Out
class Esc<`First Param`, `in`>
class PlainClass
object PlainObj
fun plainFun() {}
val plainVal = 1
typealias PlainAlias = Int
";
    let (db_k, sf_k) = single_kotlin_sealed(kt_source);
    let root_k = full_root(db_k.db(), sf_k);

    for (name, expected) in [
        ("Box", &["A", "B", "C", "D"][..]),
        ("Repo", &["K", "V"][..]),
        ("Esc", &["First Param", "in"][..]),
        ("PlainClass", &[][..]),
    ] {
        let got: Vec<SmolStr> =
            own_type_param_names(&named_decl(&root_k, SyntaxKind::KT_CLASS_DECL, name)).collect();
        assert_eq!(strs(&got), expected, "{name}");
    }
    assert_eq!(
        own_type_param_names(&named_decl(&root_k, SyntaxKind::KT_OBJECT_DECL, "PlainObj")).count(),
        0
    );

    for (ctx, tok, kind, expected) in [
        (
            "fun <reified T, R> convert",
            "convert",
            SyntaxKind::KT_FUN_DECL,
            &["T", "R"][..],
        ),
        (
            "List<E>.head",
            "head",
            SyntaxKind::KT_PROPERTY_DECL,
            &["E"][..],
        ),
        (
            "typealias Mapper<In, Out>",
            "Mapper",
            SyntaxKind::KT_TYPEALIAS_DECL,
            &["In", "Out"][..],
        ),
        (
            "fun plainFun()",
            "plainFun",
            SyntaxKind::KT_FUN_DECL,
            &[][..],
        ),
        (
            "val plainVal = 1",
            "plainVal",
            SyntaxKind::KT_PROPERTY_DECL,
            &[][..],
        ),
        (
            "typealias PlainAlias",
            "PlainAlias",
            SyntaxKind::KT_TYPEALIAS_DECL,
            &[][..],
        ),
    ] {
        let decl = ancestor_of_kind(&node_at_in(&root_k, kt_source, ctx, tok), kind);
        let got: Vec<SmolStr> = own_type_param_names(&decl).collect();
        assert_eq!(strs(&got), expected, "{tok}");
    }

    let (db_j, sf_j) = single_java_sealed("class JBox<T> { <U> void m() {} }");
    let root_j = full_root(db_j.db(), sf_j);
    assert_eq!(
        own_type_param_names(&first_descendant(&root_j, SyntaxKind::CLASS_DECL)).count(),
        0
    );
    assert_eq!(
        own_type_param_names(&first_descendant(&root_j, SyntaxKind::METHOD_DECL)).count(),
        0
    );
}

#[test]
fn type_param_owners_kotlin_respects_non_capturing_boundaries_and_via_child() {
    let source = "\
class Outer<T> {
    class Nested<U> { fun <V> nestedFun() { val inNested = 1 } }
    inner class Inner<U> { fun <V> innerFun() { val inInner = 1 } }
    object NestedObj { val inObj = 1 }
    companion object { val inComp = 1 }
    fun <F> outerFun() { class Local<L> { val inLocal = 1 } }
    typealias NestedAlias<A> = List<A>
}
";
    let (db, sf) = single_kotlin_sealed(source);
    let root = full_root(db.db(), sf);

    let outer = named_decl(&root, SyntaxKind::KT_CLASS_DECL, "Outer");
    let nested = named_decl(&root, SyntaxKind::KT_CLASS_DECL, "Nested");
    let inner = named_decl(&root, SyntaxKind::KT_CLASS_DECL, "Inner");
    let nested_obj = named_decl(&root, SyntaxKind::KT_OBJECT_DECL, "NestedObj");
    let companion = named_decl(&root, SyntaxKind::KT_OBJECT_DECL, "Companion");
    let local = named_decl(&root, SyntaxKind::KT_CLASS_DECL, "Local");

    let owners_at =
        |ctx, tok| type_param_owners(&node_at_in(&root, source, ctx, tok)).collect::<Vec<_>>();

    let nested_owners = owners_at("val inNested = 1", "1");
    assert_eq!(
        nested_owners
            .iter()
            .map(|(d, _)| d.kind())
            .collect::<Vec<_>>(),
        vec![
            SyntaxKind::KT_PROPERTY_DECL,
            SyntaxKind::KT_FUN_DECL,
            SyntaxKind::KT_CLASS_DECL
        ]
    );
    assert_eq!(nested_owners[2].0, nested);
    assert_eq!(
        nested_owners[2].1.as_ref().map(SyntaxNode::kind),
        Some(SyntaxKind::KT_CLASS_BODY)
    );
    assert!(!nested_owners.iter().any(|(d, _)| d == &outer));

    let inner_owners = owners_at("val inInner = 1", "1");
    assert!(inner_owners.iter().any(|(d, _)| d == &inner));
    assert!(inner_owners.iter().any(|(d, _)| d == &outer));

    assert_eq!(owners_at("val inObj = 1", "1")[1].0, nested_obj);
    assert_eq!(owners_at("val inObj = 1", "1").len(), 2);
    assert_eq!(owners_at("val inComp = 1", "1")[1].0, companion);
    assert_eq!(owners_at("val inComp = 1", "1").len(), 2);

    let local_owners = owners_at("val inLocal = 1", "1");
    assert_eq!(
        local_owners
            .iter()
            .map(|(d, _)| d.kind())
            .collect::<Vec<_>>(),
        vec![
            SyntaxKind::KT_PROPERTY_DECL,
            SyntaxKind::KT_CLASS_DECL,
            SyntaxKind::KT_FUN_DECL,
            SyntaxKind::KT_CLASS_DECL,
        ]
    );
    assert_eq!(local_owners[1].0, local);
    assert_eq!(local_owners[3].0, outer);

    assert_eq!(
        type_param_owners(&outer).collect::<Vec<_>>(),
        vec![(outer.clone(), None)]
    );
    let alias_owners = owners_at("List<A>", "A");
    assert_eq!(
        alias_owners
            .iter()
            .map(|(d, _)| d.kind())
            .collect::<Vec<_>>(),
        vec![SyntaxKind::KT_TYPEALIAS_DECL, SyntaxKind::KT_CLASS_DECL]
    );
    assert_eq!(alias_owners[1].0, outer);
}

#[test]
fn type_param_owners_java_walks_enclosing_owners_and_increments_counter() {
    let source = "\
class Outer<T> {
    static class StaticNested<U> {
        <V> void work() { class Local<W> { int marker; } }
        <C> StaticNested(C c) { int inCtor = 1; }
    }
    interface NestedIface<I> {
        record NestedRec<R>(R comp) { int inRec; }
    }
}
";
    let (db, sf) = single_java_sealed(source);
    let root = full_root(db.db(), sf);

    let before = TYPE_PARAM_OWNERS.get();
    let owners: Vec<_> =
        type_param_owners(&node_at_in(&root, source, "int marker;", "marker")).collect();
    let after = TYPE_PARAM_OWNERS.get();

    let names: Vec<_> = owners.iter().map(|(d, _)| decl_simple_name(d)).collect();
    assert_eq!(
        names.iter().map(|n| n.as_deref()).collect::<Vec<_>>(),
        vec![
            Some("Local"),
            Some("work"),
            Some("StaticNested"),
            Some("Outer")
        ]
    );
    assert_eq!(
        owners[0].1.as_ref().map(SyntaxNode::kind),
        Some(SyntaxKind::CLASS_BODY)
    );
    assert_eq!(
        owners[1].1.as_ref().map(SyntaxNode::kind),
        Some(SyntaxKind::BLOCK)
    );
    assert!(
        after >= before + 4,
        "counter incremented ({before} -> {after})"
    );

    let kinds_at = |ctx, tok| {
        type_param_owners(&node_at_in(&root, source, ctx, tok))
            .map(|(d, _)| d.kind())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        kinds_at("int inCtor = 1;", "inCtor"),
        vec![
            SyntaxKind::CONSTRUCTOR_DECL,
            SyntaxKind::CLASS_DECL,
            SyntaxKind::CLASS_DECL
        ]
    );
    assert_eq!(
        kinds_at("int inRec;", "inRec"),
        vec![
            SyntaxKind::RECORD_DECL,
            SyntaxKind::INTERFACE_DECL,
            SyntaxKind::CLASS_DECL
        ]
    );
}

#[test]
fn type_param_names_in_scope_kotlin_visibility_boundaries_modifiers_and_shadowing() {
    let source = "\
@OuterAnn
class Outer<T, X> {
    @InnerAnn
    inner class Inner<T, U> {
        fun <T, V> work() { val here = 1 }
    }
    class Nested<U> { val inNested = 1 }
    companion object { fun <M> make() { val inComp = 1 } }
    object NestedObj { val inObj = 1 }
    fun host() { class Local<L> { val inLocal = 1 } }
}
";
    let (db, sf) = single_kotlin_sealed(source);
    let root = full_root(db.db(), sf);

    let cases: &[(&str, &str, &[&str])] = &[
        ("val here = 1", "here", &["T", "V", "T", "U", "T", "X"]),
        ("val inNested = 1", "inNested", &["U"]),
        ("val inComp = 1", "inComp", &["M"]),
        ("val inObj = 1", "inObj", &[]),
        ("val inLocal = 1", "inLocal", &["L", "T", "X"]),
        ("@OuterAnn", "OuterAnn", &[]),
        ("@InnerAnn", "InnerAnn", &["T", "X"]),
    ];
    for &(ctx, tok, expected) in cases {
        let names: Vec<SmolStr> =
            type_param_names_in_scope(&node_at_in(&root, source, ctx, tok)).collect();
        assert_eq!(strs(&names), expected, "{ctx}");
    }
}

#[test]
fn type_parameter_in_scope_java_classes_methods_constructors_records_and_modifiers() {
    let source = "\
@OuterAnn
sealed class Outer<T, U extends T> extends Base<T> implements Iface<U> permits Child {
    @MethodAnn
    <M> M work(T a) throws Err {
        class Local<L> { L localField; }
        Runnable r = new Runnable() { public void run() { int inAnon = 1; } };
        return null;
    }
    @CtorAnn
    <C> Outer(C c, T t) { int inCtor = 1; }
    static class StaticNested<S> { S sField; }
    static void staticMethod() { int inStatic = 1; }
    <T> void shadow() { T shadowed = null; }
}
@RecAnn
record Pair<A, B>(A first, B second) { int bodyVal() { return 0; } }
";
    let (db, sf) = single_java_sealed(source);
    let root = full_root(db.db(), sf);

    let cases: &[(&str, &str, &[&str], &[&str])] = &[
        ("@OuterAnn", "OuterAnn", &[], &["T", "U"]),
        ("U extends T", "T", &["T", "U"], &["Missing"]),
        ("extends Base<T>", "T", &["T", "U"], &["M"]),
        ("implements Iface<U>", "U", &["T", "U"], &["M"]),
        ("permits Child", "Child", &["T", "U"], &["M"]),
        ("@MethodAnn", "MethodAnn", &["T", "U"], &["M"]),
        ("<M> M work", "work", &["M", "T", "U"], &["L"]),
        ("L localField;", "localField", &["L", "M", "T", "U"], &["C"]),
        ("int inAnon = 1;", "inAnon", &["M", "T", "U"], &["L"]),
        ("@CtorAnn", "CtorAnn", &["T", "U"], &["C"]),
        ("int inCtor = 1;", "inCtor", &["C", "T", "U"], &["M"]),
        // JLS 6.3: outer Java type params stay in scope inside static nested classes/methods.
        ("S sField;", "sField", &["S", "T", "U"], &["M"]),
        ("int inStatic = 1;", "inStatic", &["T", "U"], &["S"]),
        ("T shadowed = null;", "shadowed", &["T", "U"], &["M"]),
        ("@RecAnn", "RecAnn", &[], &["A", "B"]),
        ("(A first", "first", &["A", "B"], &["T"]),
        ("int bodyVal()", "bodyVal", &["A", "B"], &["T"]),
    ];
    for &(ctx, tok, visible, hidden) in cases {
        let node = node_at_in(&root, source, ctx, tok);
        for &name in visible {
            assert!(
                type_parameter_in_scope(&node, name),
                "{name} visible at {ctx}"
            );
        }
        for &name in hidden {
            assert!(
                !type_parameter_in_scope(&node, name),
                "{name} hidden at {ctx}"
            );
        }
    }

    let kt = "class KtBox<T>(val x: T)";
    let (db_k, sf_k) = single_kotlin_sealed(kt);
    let root_k = full_root(db_k.db(), sf_k);
    let kt_node = token_at_offset(&root_k, offset_of(kt, "x"))
        .parent()
        .expect("kt parent");
    assert!(!type_parameter_in_scope(&kt_node, "T"));
}

#[test]
fn type_parameter_declaration_finds_exact_java_type_param_nodes() {
    let source = "\
class Box<A, B extends Comparable<A> & Runnable, C> {
    <B extends Number> void shadow(B b) {}
    <K> Box(K k) {}
    void plain() {}
}
interface Iface<I> {}
record Rec<R>(R value) {}
class NonGeneric {}
";
    let (db, sf) = single_java_sealed(source);
    let root = full_root(db.db(), sf);

    let box_decl = named_decl(&root, SyntaxKind::CLASS_DECL, "Box");
    let tp_a = type_parameter_declaration(&box_decl, "A").expect("A");
    let tp_b = type_parameter_declaration(&box_decl, "B").expect("B");
    let tp_c = type_parameter_declaration(&box_decl, "C").expect("C");

    assert_eq!(tp_a.kind(), SyntaxKind::TYPE_PARAM);
    assert_eq!(decl_simple_name(&tp_a).as_deref(), Some("A"));
    assert_eq!(tp_b.kind(), SyntaxKind::TYPE_PARAM);
    assert_eq!(decl_simple_name(&tp_b).as_deref(), Some("B"));
    assert!(tp_b.text().to_string().contains("Comparable<A> & Runnable"));
    assert_eq!(decl_simple_name(&tp_c).as_deref(), Some("C"));
    assert_eq!(type_parameter_declaration(&box_decl, "Missing"), None);

    // Shadowed method type parameter returns its own distinct TYPE_PARAM node.
    let shadow_m = ancestor_of_kind(
        &node_at_in(&root, source, "void shadow(B b)", "shadow"),
        SyntaxKind::METHOD_DECL,
    );
    let method_tp_b = type_parameter_declaration(&shadow_m, "B").expect("method B");
    assert_eq!(method_tp_b.kind(), SyntaxKind::TYPE_PARAM);
    assert_ne!(method_tp_b.text_range(), tp_b.text_range());
    assert!(method_tp_b.text().to_string().contains("extends Number"));
    assert_eq!(type_parameter_declaration(&shadow_m, "A"), None);

    for (decl, name, want) in [
        (
            first_descendant(&root, SyntaxKind::CONSTRUCTOR_DECL),
            "K",
            Some("K"),
        ),
        (
            named_decl(&root, SyntaxKind::INTERFACE_DECL, "Iface"),
            "I",
            Some("I"),
        ),
        (
            named_decl(&root, SyntaxKind::RECORD_DECL, "Rec"),
            "R",
            Some("R"),
        ),
        (
            named_decl(&root, SyntaxKind::CLASS_DECL, "NonGeneric"),
            "T",
            None,
        ),
    ] {
        let found = type_parameter_declaration(&decl, name).and_then(|n| decl_simple_name(&n));
        assert_eq!(found.as_deref(), want, "{name}");
    }
    let plain_m = ancestor_of_kind(
        &node_at_in(&root, source, "void plain()", "plain"),
        SyntaxKind::METHOD_DECL,
    );
    assert_eq!(type_parameter_declaration(&plain_m, "A"), None);

    let (db_k, sf_k) = single_kotlin_sealed("class KtBox<T> { fun <U> f() {} }");
    let root_k = full_root(db_k.db(), sf_k);
    assert_eq!(
        type_parameter_declaration(&first_descendant(&root_k, SyntaxKind::KT_CLASS_DECL), "T"),
        None
    );
    assert_eq!(
        type_parameter_declaration(&first_descendant(&root_k, SyntaxKind::KT_FUN_DECL), "U"),
        None
    );
}

#[test]
fn kotlin_type_parameter_at_resolves_across_kotlin_contexts() {
    let source = "\
@BoxAnn
class Box<T, `Esc Param`>(val primaryProp: T) : Base<T>() where T : Comparable<T> {
    fun <F> F.extFun(arg: F): T = TODO()
    fun <T> shadowFun(p: T): T = p
    class Nested<N> { val nestedVal: N = TODO() }
    inner class Inner<I> { val innerVal: T = TODO() }
    companion object { val compVal = 1 }
}
val <P> List<P>.extProp: P?
    get() = null
typealias Wrap<W> = List<W>
";
    let (db, sf) = single_kotlin_sealed(source);
    let root = full_root(db.db(), sf);

    let cases: &[(&str, &str, &[&str], &[&str])] = &[
        ("@BoxAnn", "BoxAnn", &[], &["T", "Esc Param"]),
        (": Base<T>()", "T", &["T", "Esc Param"], &["String", "F"]),
        (
            "where T : Comparable<T>",
            "Comparable",
            &["T", "Esc Param"],
            &["String"],
        ),
        ("val primaryProp: T", "T", &["T", "Esc Param"], &["String"]),
        ("F.extFun", "F", &["F", "T", "Esc Param"], &["String"]),
        ("arg: F", "F", &["F", "T"], &["N"]),
        ("): T = TODO()", "T", &["F", "T"], &["N"]),
        ("shadowFun(p: T)", "T", &["T"], &["F"]),
        ("val nestedVal: N", "N", &["N"], &["T", "Esc Param"]),
        ("val innerVal: T", "T", &["I", "T", "Esc Param"], &["N"]),
        ("val compVal = 1", "compVal", &[], &["T", "Esc Param"]),
        ("List<P>.extProp", "P", &["P"], &["T"]),
        (".extProp: P?", "P", &["P"], &["T"]),
        ("get() = null", "null", &["P"], &["T"]),
        ("List<W>", "W", &["W"], &["T"]),
    ];
    for &(ctx, tok, visible, hidden) in cases {
        let node = node_at_in(&root, source, ctx, tok);
        for &name in visible {
            assert!(
                kotlin_type_parameter_at(&node, &simple_type_ref(name)),
                "{name} at {ctx}"
            );
        }
        for &name in hidden {
            assert!(
                !kotlin_type_parameter_at(&node, &simple_type_ref(name)),
                "!{name} at {ctx}"
            );
        }
    }
}

#[test]
fn kotlin_type_parameter_at_unwraps_wrappers_and_rejects_non_type_params() {
    let source = "class Box<T> { val x: T = TODO() }\n";
    let (db, sf) = single_kotlin_sealed(source);
    let root = full_root(db.db(), sf);
    let site = node_at_in(&root, source, "val x: T", "T");

    let plain_t = simple_type_ref("T");
    let wrap_ann = |label: &str, inner: TypeRef| TypeRef::Annotated {
        annotations: Box::from([dummy_annotation(label)]),
        outward: 0,
        inner: Box::new(inner),
    };
    let nullable_t = TypeRef::Named {
        qualifier: Box::default(),
        name: Name::new("T"),
        type_args: Box::default(),
        qualifier_args: Box::default(),
        nullable: Nullability::Nullable,
    };
    let dnn_t = TypeRef::DefinitelyNonNull(Box::new(plain_t.clone()));
    let ann_t = wrap_ann("A", plain_t.clone());
    let nested_wrapped = wrap_ann(
        "OuterAnn",
        TypeRef::DefinitelyNonNull(Box::new(wrap_ann(
            "InnerAnn",
            TypeRef::DefinitelyNonNull(Box::new(plain_t.clone())),
        ))),
    );
    for tr in [&plain_t, &nullable_t, &dnn_t, &ann_t, &nested_wrapped] {
        assert!(kotlin_type_parameter_at(&site, tr), "{tr:?} must match T");
    }

    let rejected = [
        TypeRef::named([Name::new("Box")], Name::new("T")),
        TypeRef::named([Name::new("a"), Name::new("b")], Name::new("T")),
        simple_type_ref("String"),
        TypeRef::Primitive(PrimitiveType::Int),
        TypeRef::Array {
            element: Box::new(plain_t.clone()),
            nullable: Nullability::NotNull,
        },
        TypeRef::Function {
            context: Box::default(),
            receiver: None,
            params: Box::from([plain_t.clone()]),
            ret: Box::new(plain_t.clone()),
            suspend: false,
            nullable: Nullability::NotNull,
        },
        TypeRef::Wildcard { bound: None },
        TypeRef::Intersection(Box::from([plain_t])),
        TypeRef::TypeVariable {
            name: Name::new("T"),
            nullable: Nullability::NotNull,
        },
        TypeRef::Error,
    ];
    for tr in &rejected {
        assert!(
            !kotlin_type_parameter_at(&site, tr),
            "{tr:?} must not match"
        );
    }
}
