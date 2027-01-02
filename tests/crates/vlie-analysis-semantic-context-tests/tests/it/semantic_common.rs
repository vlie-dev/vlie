// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_semantic_context::semantic::common::{
    MAX_SUPERTYPE_NODES, class_item_of, declaration_place, declared_class, erasure_key, ident_text,
    implied_permits_of, is_interface, is_kotlin_local, last_ident, named_ref, resolve_in_owner,
    significant_text, source_text,
};
use vlie_analysis_semantic_context::semantic::{SemanticContext, decl_simple_name};
use vlie_core::Language;
use vlie_item_tree::{Annotation, ClassKind, Name, PrimitiveType, TypeRef};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{SourceFile, TestDb};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::Nullability;

const JAVA_LANG_STUBS: &str =
    "package java.lang; public class Object {} public final class String {}";

fn java_db(src: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    db.add_java(JAVA_LANG_STUBS);
    let (file, _) = db.add_java(src);
    db.seal_workspace();
    (db, file)
}

fn kotlin_db(src: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(src);
    db.seal_workspace();
    (db, file)
}

fn find_java_decl(root: &SyntaxNode, kind: SyntaxKind, name: &str) -> SyntaxNode {
    root.descendants()
        .find(|n| n.kind() == kind && decl_simple_name(n).is_some_and(|s| s == name))
        .unwrap_or_else(|| panic!("expected Java {kind:?} named {name}"))
}

fn find_kt_decl(root: &SyntaxNode, kind: SyntaxKind, name: &str) -> SyntaxNode {
    root.descendants()
        .find(|n| {
            n.kind() == kind
                && n.children()
                    .find(|c| c.kind() == SyntaxKind::KT_NAME)
                    .is_some_and(|id| {
                        vlie_parse_queries::identifier_name(id.text().to_string().trim()) == name
                    })
        })
        .unwrap_or_else(|| panic!("expected Kotlin {kind:?} named {name}"))
}

fn find_containing(root: &SyntaxNode, kind: SyntaxKind, needle: &str) -> SyntaxNode {
    root.descendants()
        .find(|n| n.kind() == kind && n.text().to_string().contains(needle))
        .unwrap_or_else(|| panic!("expected {kind:?} containing {needle:?}"))
}

fn permit_paths(permits: &[TypeRef]) -> Vec<String> {
    permits
        .iter()
        .map(|ty| match ty.unannotated() {
            TypeRef::Named {
                qualifier, name, ..
            } => {
                let mut parts: Vec<&str> = qualifier.iter().map(Name::as_str).collect();
                parts.push(name.as_str());
                parts.join(".")
            }
            other => format!("{other:?}"),
        })
        .collect()
}

#[test]
fn max_supertype_nodes_named_ref_and_text_reexports() {
    assert_eq!(MAX_SUPERTYPE_NODES, 4096);
    assert_eq!(
        named_ref("Widget"),
        TypeRef::Named {
            qualifier: Box::new([]),
            name: Name::new("Widget"),
            type_args: Box::new([]),
            qualifier_args: Box::new([]),
            nullable: Nullability::Unknown,
        }
    );
    let (db, file) = java_db("class TextTest { /** doc */  Outer . /* inline */ Inner  field; }");
    let root = SemanticContext::new(db.db(), file).cst_root();
    let class_ty = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::CLASS_TYPE)
        .expect("CLASS_TYPE");
    assert_eq!(source_text(&class_ty), "Outer.Inner");
    assert_eq!(significant_text(&class_ty), "Outer . /* inline */ Inner");
    let (empty_db, empty_file) = java_db("/* only comment */");
    let empty_root = SemanticContext::new(empty_db.db(), empty_file).cst_root();
    assert_eq!(source_text(&empty_root), "");
    assert_eq!(significant_text(&empty_root), "");
}

#[test]
fn ident_text_handles_name_name_ref_name_expr_trivia_and_missing_ident() {
    let src = "class Generic<X, /** c */ Y> { /* ref */ Foo f; void m(int value) { int copy = /* lead */ value; int lit = 123; ; } }";
    let (db, file) = java_db(src);
    let root = SemanticContext::new(db.db(), file).cst_root();
    let type_params: Vec<SyntaxNode> = root
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::TYPE_PARAM)
        .collect();
    assert_eq!(type_params.len(), 2);
    let second_name = type_params[1]
        .children()
        .find(|c| c.kind() == SyntaxKind::NAME)
        .expect("second NAME");
    assert!(second_name.text().to_string().contains("/** c */"));
    assert_eq!(ident_text(&second_name).as_deref(), Some("Y"));
    let name_ref = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::NAME_REF && n.text().to_string().contains("Foo"))
        .expect("Foo NAME_REF");
    assert_eq!(ident_text(&name_ref).as_deref(), Some("Foo"));
    let name_expr = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::NAME_EXPR && n.text().to_string().contains("value"))
        .expect("value NAME_EXPR");
    assert_eq!(ident_text(&name_expr).as_deref(), Some("value"));
    for kind in [
        SyntaxKind::LITERAL_EXPR,
        SyntaxKind::PRIMITIVE_TYPE,
        SyntaxKind::EMPTY_STMT,
        SyntaxKind::BLOCK,
    ] {
        let node = root.descendants().find(|n| n.kind() == kind).expect("node");
        assert_eq!(ident_text(&node), None, "expected None for {kind:?}");
    }
}

#[test]
fn last_ident_handles_simple_qualified_kotlin_backtick_and_non_ident_nodes() {
    let (db, file) = java_db(
        "class LastIdentJava { Simple a; pkg.sub.Qualified b; pkg.Outer<Arg>.Inner c; int d; }",
    );
    let root = SemanticContext::new(db.db(), file).cst_root();
    let field_ty = |needle: &str| {
        find_containing(&root, SyntaxKind::FIELD_DECL, needle)
            .children()
            .find(|c| {
                matches!(
                    c.kind(),
                    SyntaxKind::CLASS_TYPE | SyntaxKind::PRIMITIVE_TYPE
                )
            })
            .expect("field type node")
    };
    assert_eq!(last_ident(&field_ty("Simple a")).as_deref(), Some("Simple"));
    assert_eq!(
        last_ident(&field_ty("Qualified b")).as_deref(),
        Some("Qualified")
    );
    assert_eq!(last_ident(&field_ty("Inner c")).as_deref(), Some("Inner"));
    assert_eq!(last_ident(&field_ty("int d")), None);
    let (kt_db, kt_file) =
        kotlin_db("class `my special class`\nval x: pkg.`weird type` = TODO()\nval n = 42\n");
    let kt_root = SemanticContext::new(kt_db.db(), kt_file).cst_root();
    let escaped_cls = kt_root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::KT_CLASS_DECL)
        .expect("escaped class");
    assert_eq!(
        last_ident(&escaped_cls).as_deref(),
        Some("my special class")
    );
    let escaped_ty = kt_root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::KT_USER_TYPE && n.text().to_string().contains("weird"))
        .expect("escaped user type");
    assert_eq!(last_ident(&escaped_ty).as_deref(), Some("weird type"));
    let kt_lit = kt_root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::KT_LITERAL_EXPR)
        .expect("KT_LITERAL_EXPR");
    assert_eq!(last_ident(&kt_lit), None);
}

#[test]
fn is_kotlin_local_covers_all_body_enclosures_and_non_local_declarations() {
    let src = r#"
open class TopClass {
    class NestedMember
    inner class InnerMember
    companion object CompanionMember { class InsideCompanion }
    val topObjLit = object : TopClass() { class InsideObjLit }
    init { class InInitBlock }
    constructor(x: Int) { class InSecondaryCtor }
    val propWithGetter: Int get() { class InGetter; return 1 }
    var propWithSetter: Int = 0 set(v) { class InSetter }
    fun memberFun() {
        class InFun
        val lam = { class InLambda }
        val anonFn = fun() { class InAnonFun }
    }
}
object TopObject
"#;
    let (db, file) = kotlin_db(src);
    let root = SemanticContext::new(db.db(), file).cst_root();
    for (name, kind) in [
        ("TopClass", SyntaxKind::KT_CLASS_DECL),
        ("NestedMember", SyntaxKind::KT_CLASS_DECL),
        ("InnerMember", SyntaxKind::KT_CLASS_DECL),
        ("CompanionMember", SyntaxKind::KT_OBJECT_DECL),
        ("InsideCompanion", SyntaxKind::KT_CLASS_DECL),
        ("TopObject", SyntaxKind::KT_OBJECT_DECL),
    ] {
        assert!(
            !is_kotlin_local(&find_kt_decl(&root, kind, name)),
            "{name} must not be local"
        );
    }
    let obj_lit = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::KT_OBJECT_LITERAL)
        .expect("KT_OBJECT_LITERAL");
    assert!(is_kotlin_local(&obj_lit));
    for name in [
        "InsideObjLit",
        "InInitBlock",
        "InSecondaryCtor",
        "InGetter",
        "InSetter",
        "InFun",
        "InLambda",
        "InAnonFun",
    ] {
        assert!(
            is_kotlin_local(&find_kt_decl(&root, SyntaxKind::KT_CLASS_DECL, name)),
            "{name} must be local"
        );
    }
}

#[test]
fn declared_class_java_top_level_nested_namesake_and_body_local() {
    let src = r#"
package jdecl;
class Base { static class Same {} }
class Same extends Base { static class Same {} }
class Outer {
    interface Mid { record Leaf(int x) {} }
    enum Choice { ONE; static class InsideEnum {} }
    @interface Meta {}
    void method() { class Same {} class UniqueLocal {} }
}
"#;
    let (db, file) = java_db(src);
    let cx = SemanticContext::new(db.db(), file);
    let root = cx.cst_root();
    let base_tid =
        declared_class(&cx, &find_java_decl(&root, SyntaxKind::CLASS_DECL, "Base")).expect("Base");
    assert_eq!(base_tid.fqn(cx.db()).display(), "jdecl.Base");
    let same_classes: Vec<SyntaxNode> = root
        .descendants()
        .filter(|n| {
            n.kind() == SyntaxKind::CLASS_DECL && decl_simple_name(n).as_deref() == Some("Same")
        })
        .collect();
    assert_eq!(same_classes.len(), 4);
    let base_same = declared_class(&cx, &same_classes[0]).expect("Base.Same");
    let top_same = declared_class(&cx, &same_classes[1]).expect("top Same");
    let nested_same = declared_class(&cx, &same_classes[2]).expect("Same.Same");
    let local_same = declared_class(&cx, &same_classes[3]).expect("local Same");
    assert_eq!(base_same.fqn(cx.db()).display(), "jdecl.Base.Same");
    assert_eq!(top_same.fqn(cx.db()).display(), "jdecl.Same");
    assert_eq!(nested_same.fqn(cx.db()).display(), "jdecl.Same.Same");
    assert_ne!(local_same, top_same);
    assert_ne!(local_same, base_same);
    assert_ne!(local_same, nested_same);
    let unique_local = declared_class(
        &cx,
        &find_java_decl(&root, SyntaxKind::CLASS_DECL, "UniqueLocal"),
    )
    .expect("UniqueLocal");
    assert_ne!(unique_local, local_same);
    for (name, kind, expected) in [
        ("Mid", SyntaxKind::INTERFACE_DECL, "jdecl.Outer.Mid"),
        ("Leaf", SyntaxKind::RECORD_DECL, "jdecl.Outer.Mid.Leaf"),
        ("Choice", SyntaxKind::ENUM_DECL, "jdecl.Outer.Choice"),
        (
            "InsideEnum",
            SyntaxKind::CLASS_DECL,
            "jdecl.Outer.Choice.InsideEnum",
        ),
        ("Meta", SyntaxKind::ANNOTATION_DECL, "jdecl.Outer.Meta"),
    ] {
        let tid = declared_class(&cx, &find_java_decl(&root, kind, name)).expect(name);
        assert_eq!(tid.fqn(cx.db()).display(), expected);
    }
    let method = find_java_decl(&root, SyntaxKind::METHOD_DECL, "method");
    let block = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::BLOCK)
        .expect("BLOCK");
    assert_eq!(declared_class(&cx, &method), None);
    assert_eq!(declared_class(&cx, &block), None);
    assert_eq!(declared_class(&cx, &root), None);
}

#[test]
fn declared_class_kotlin_top_level_nested_companions_and_non_types() {
    let src = r#"
package kdecl
class Outer {
    class Mid { class Inner }
    companion object { class InUnnamedCompanion }
}
class WithNamedCompanion {
    companion object Factory { class InNamedCompanion }
}
interface KtIface
object Singleton
enum class KtEnum { A }
annotation class KtAnn
typealias KtAlias = Outer
fun topFun() {
    class LocalInFun {
        fun inner() { class NestedLocal }
    }
    val anon = object {}
    val x = 1
}
"#;
    let (db, file) = kotlin_db(src);
    let cx = SemanticContext::new(db.db(), file);
    let root = cx.cst_root();
    for (name, kind, fqn) in [
        ("Outer", SyntaxKind::KT_CLASS_DECL, "kdecl.Outer"),
        ("Mid", SyntaxKind::KT_CLASS_DECL, "kdecl.Outer.Mid"),
        ("Inner", SyntaxKind::KT_CLASS_DECL, "kdecl.Outer.Mid.Inner"),
        (
            "InUnnamedCompanion",
            SyntaxKind::KT_CLASS_DECL,
            "kdecl.Outer.Companion.InUnnamedCompanion",
        ),
        (
            "Factory",
            SyntaxKind::KT_OBJECT_DECL,
            "kdecl.WithNamedCompanion.Factory",
        ),
        (
            "InNamedCompanion",
            SyntaxKind::KT_CLASS_DECL,
            "kdecl.WithNamedCompanion.Factory.InNamedCompanion",
        ),
        ("KtIface", SyntaxKind::KT_CLASS_DECL, "kdecl.KtIface"),
        ("Singleton", SyntaxKind::KT_OBJECT_DECL, "kdecl.Singleton"),
        ("KtEnum", SyntaxKind::KT_CLASS_DECL, "kdecl.KtEnum"),
        ("KtAnn", SyntaxKind::KT_CLASS_DECL, "kdecl.KtAnn"),
    ] {
        let tid = declared_class(&cx, &find_kt_decl(&root, kind, name))
            .unwrap_or_else(|| panic!("expected declared_class for {name}"));
        assert_eq!(tid.fqn(cx.db()).display(), fqn);
    }
    let unnamed_companion = root
        .descendants()
        .find(|n| {
            n.kind() == SyntaxKind::KT_OBJECT_DECL
                && n.children().all(|c| c.kind() != SyntaxKind::KT_NAME)
        })
        .expect("unnamed companion object");
    assert_eq!(
        declared_class(&cx, &unnamed_companion)
            .expect("unnamed companion")
            .fqn(cx.db())
            .display(),
        "kdecl.Outer.Companion"
    );
    let local_in_fun = find_kt_decl(&root, SyntaxKind::KT_CLASS_DECL, "LocalInFun");
    assert!(is_kotlin_local(&local_in_fun));
    let local_tid = declared_class(&cx, &local_in_fun).expect("LocalInFun declared_class");
    assert!(matches!(
        local_tid.origin(cx.db()),
        vlie_salsa::DeclOrigin::Local { .. }
    ));
    assert_eq!(
        local_tid.fqn(cx.db()).class_path.last().map(|s| s.as_str()),
        Some("LocalInFun")
    );
    let nested_local = find_kt_decl(&root, SyntaxKind::KT_CLASS_DECL, "NestedLocal");
    assert!(is_kotlin_local(&nested_local));
    let nested_tid = declared_class(&cx, &nested_local).expect("NestedLocal declared_class");
    assert!(matches!(
        nested_tid.origin(cx.db()),
        vlie_salsa::DeclOrigin::Local { .. }
    ));
    assert_eq!(
        nested_tid
            .fqn(cx.db())
            .class_path
            .last()
            .map(|s| s.as_str()),
        Some("NestedLocal")
    );
    assert_ne!(local_tid, nested_tid);
    let obj_literal = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::KT_OBJECT_LITERAL)
        .expect("KT_OBJECT_LITERAL");
    assert!(is_kotlin_local(&obj_literal));
    assert_eq!(declared_class(&cx, &obj_literal), None);
    assert_eq!(
        declared_class(&cx, &find_kt_decl(&root, SyntaxKind::KT_FUN_DECL, "topFun")),
        None
    );
    assert_eq!(
        declared_class(
            &cx,
            &find_kt_decl(&root, SyntaxKind::KT_TYPEALIAS_DECL, "KtAlias")
        ),
        None
    );
    let prop = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::KT_PROPERTY_DECL)
        .expect("KT_PROPERTY_DECL");
    assert_eq!(declared_class(&cx, &prop), None);
    assert_eq!(declared_class(&cx, &root), None);
}

#[test]
fn is_interface_distinguishes_all_java_and_kotlin_declaration_kinds() {
    let java_src = r#"
package kinds;
public class PlainClass {}
public abstract class AbsClass {}
public interface PlainIface {}
public enum PlainEnum { A }
public record PlainRecord(int x) {}
public @interface PlainAnn {}
"#;
    let (jdb, jfile) = java_db(java_src);
    let jcx = SemanticContext::new(jdb.db(), jfile);
    let jroot = jcx.cst_root();
    for (name, kind, expected) in [
        ("PlainClass", SyntaxKind::CLASS_DECL, false),
        ("AbsClass", SyntaxKind::CLASS_DECL, false),
        ("PlainIface", SyntaxKind::INTERFACE_DECL, true),
        ("PlainEnum", SyntaxKind::ENUM_DECL, false),
        ("PlainRecord", SyntaxKind::RECORD_DECL, false),
        ("PlainAnn", SyntaxKind::ANNOTATION_DECL, true),
    ] {
        let tid = declared_class(&jcx, &find_java_decl(&jroot, kind, name)).expect(name);
        assert_eq!(is_interface(&jcx, tid), expected, "Java {name}");
    }
    let kt_src = r#"
package ktkinds
class KtClass { companion object Comp }
abstract class KtAbsClass
data class KtData(val a: Int)
interface KtIface
fun interface KtFunIface { fun invoke() }
enum class KtEnum { A }
object KtObj
annotation class KtAnn
"#;
    let (kdb, kfile) = kotlin_db(kt_src);
    let kcx = SemanticContext::new(kdb.db(), kfile);
    let kroot = kcx.cst_root();
    for (name, kind, expected) in [
        ("KtClass", SyntaxKind::KT_CLASS_DECL, false),
        ("KtAbsClass", SyntaxKind::KT_CLASS_DECL, false),
        ("KtData", SyntaxKind::KT_CLASS_DECL, false),
        ("KtIface", SyntaxKind::KT_CLASS_DECL, true),
        ("KtFunIface", SyntaxKind::KT_CLASS_DECL, true),
        ("KtEnum", SyntaxKind::KT_CLASS_DECL, false),
        ("KtObj", SyntaxKind::KT_OBJECT_DECL, false),
        ("Comp", SyntaxKind::KT_OBJECT_DECL, false),
        ("KtAnn", SyntaxKind::KT_CLASS_DECL, true),
    ] {
        let tid = declared_class(&kcx, &find_kt_decl(&kroot, kind, name)).expect(name);
        assert_eq!(is_interface(&kcx, tid), expected, "Kotlin {name}");
    }
}

#[test]
fn class_item_of_navigates_top_level_deeply_nested_cross_file_and_kotlin_items() {
    let java_a = "package items; public class Outer { public static class Mid { public interface Deep { void ping(); int pong(); } } }";
    let java_b = "package items; public class Reader {}";
    let kt_src = "package kitems\nclass Host { class Child { fun f() {} } companion object { val k = 1 } }\n";
    let mut db = TestDb::new();
    db.add_java(JAVA_LANG_STUBS);
    let (file_a, _) = db.add_java(java_a);
    let (file_b, _) = db.add_java(java_b);
    let (file_kt, _) = db.add_kotlin(kt_src);
    db.seal_workspace();
    let cx_a = SemanticContext::new(db.db(), file_a);
    let cx_b = SemanticContext::new(db.db(), file_b);
    let root_a = cx_a.cst_root();
    let outer_tid = declared_class(
        &cx_a,
        &find_java_decl(&root_a, SyntaxKind::CLASS_DECL, "Outer"),
    )
    .expect("Outer");
    let mid_tid = declared_class(
        &cx_a,
        &find_java_decl(&root_a, SyntaxKind::CLASS_DECL, "Mid"),
    )
    .expect("Mid");
    let deep_tid = declared_class(
        &cx_a,
        &find_java_decl(&root_a, SyntaxKind::INTERFACE_DECL, "Deep"),
    )
    .expect("Deep");
    let outer_item = class_item_of(&cx_a, outer_tid).expect("Outer ClassItem");
    let mid_item = class_item_of(&cx_a, mid_tid).expect("Mid ClassItem");
    let deep_item = class_item_of(&cx_b, deep_tid).expect("cross-file Deep ClassItem");
    assert_eq!(outer_item.name.as_ref().map(Name::as_str), Some("Outer"));
    assert_eq!(outer_item.kind, ClassKind::Class);
    assert_eq!(mid_item.name.as_ref().map(Name::as_str), Some("Mid"));
    assert_eq!(mid_item.kind, ClassKind::Class);
    assert_eq!(deep_item.name.as_ref().map(Name::as_str), Some("Deep"));
    assert_eq!(deep_item.kind, ClassKind::Interface);
    assert_eq!(deep_item.members.len(), 2);
    assert_ne!(outer_item.ast_id, mid_item.ast_id);
    assert_ne!(mid_item.ast_id, deep_item.ast_id);
    let cx_kt = SemanticContext::new(db.db(), file_kt);
    let root_kt = cx_kt.cst_root();
    let child_tid = declared_class(
        &cx_kt,
        &find_kt_decl(&root_kt, SyntaxKind::KT_CLASS_DECL, "Child"),
    )
    .expect("Child");
    let child_item = class_item_of(&cx_kt, child_tid).expect("Kotlin Child ClassItem");
    assert_eq!(child_item.name.as_ref().map(Name::as_str), Some("Child"));
    assert_eq!(child_item.kind, ClassKind::Class);
    let unnamed_comp = root_kt
        .descendants()
        .find(|n| {
            n.kind() == SyntaxKind::KT_OBJECT_DECL
                && n.children().all(|c| c.kind() != SyntaxKind::KT_NAME)
        })
        .expect("companion object");
    let comp_tid = declared_class(&cx_kt, &unnamed_comp).expect("Companion TypeId");
    let comp_item = class_item_of(&cx_kt, comp_tid).expect("Companion ClassItem");
    assert_eq!(comp_item.name.as_ref().map(Name::as_str), Some("Companion"));
}

#[test]
fn implied_permits_of_covers_sealed_explicit_non_sealed_nested_and_cross_file() {
    let file_one_src = r#"
package shapes;
public sealed interface Shape {}
final class Circle implements Shape {}
final class Rect implements Shape {}
class Container {
    static final class NestedTri implements Shape {}
    sealed interface InnerSealed {}
    static final class InnerSub implements InnerSealed {}
}
class Unrelated {}
public sealed class ExplicitBase permits OnlyA {}
final class OnlyA extends ExplicitBase {}
final class ExtraB extends ExplicitBase {}
public class OpenBase {}
class OpenSub extends OpenBase {}
public final class Leaf {}
"#;
    let file_two_src = "package shapes; final class OtherFileSub extends OpenBase {}";
    let mut db = TestDb::new();
    db.add_java(JAVA_LANG_STUBS);
    let (file_one, _) = db.add_java(file_one_src);
    let (_file_two, _) = db.add_java(file_two_src);
    db.seal_workspace();
    let cx = SemanticContext::new(db.db(), file_one);
    let root = cx.cst_root();
    let tid_of = |kind: SyntaxKind, name: &str| {
        declared_class(&cx, &find_java_decl(&root, kind, name)).expect(name)
    };
    assert_eq!(
        permit_paths(&implied_permits_of(
            &cx,
            tid_of(SyntaxKind::INTERFACE_DECL, "Shape")
        )),
        vec!["Circle", "Rect", "Container.NestedTri"]
    );
    assert_eq!(
        permit_paths(&implied_permits_of(
            &cx,
            tid_of(SyntaxKind::INTERFACE_DECL, "InnerSealed")
        )),
        vec!["Container.InnerSub"]
    );
    assert_eq!(
        permit_paths(&implied_permits_of(
            &cx,
            tid_of(SyntaxKind::CLASS_DECL, "ExplicitBase")
        )),
        vec!["OnlyA", "ExtraB"]
    );
    assert_eq!(
        permit_paths(&implied_permits_of(
            &cx,
            tid_of(SyntaxKind::CLASS_DECL, "OpenBase")
        )),
        vec!["OpenSub"]
    );
    assert!(implied_permits_of(&cx, tid_of(SyntaxKind::CLASS_DECL, "Leaf")).is_empty());
}

#[test]
fn declaration_place_reports_exact_paths_and_strictly_increasing_ordinals() {
    let mut db = TestDb::new();
    db.add_java(JAVA_LANG_STUBS);
    let (file_a, _) = db.add_file_at(
        "modA/p/First.java",
        "package p; class One { static class OneNested {} } interface Two {} enum Three { X }",
        Language::Java,
    );
    let (file_b, _) = db.add_file_at(
        "modB/q/Second.java",
        "package q; class Alpha {} class Beta {}",
        Language::Java,
    );
    let (file_kt, _) = db.add_file_at(
        "modK/k/Items.kt",
        "package k\nclass KFirst { class KNested }\nobject KObj\n",
        Language::Kotlin,
    );
    db.seal_workspace();
    let cx_a = SemanticContext::new(db.db(), file_a);
    let root_a = cx_a.cst_root();
    let places_a: Vec<(String, u32)> = [
        ("One", SyntaxKind::CLASS_DECL),
        ("OneNested", SyntaxKind::CLASS_DECL),
        ("Two", SyntaxKind::INTERFACE_DECL),
        ("Three", SyntaxKind::ENUM_DECL),
    ]
    .into_iter()
    .map(|(name, kind)| {
        let tid = declared_class(&cx_a, &find_java_decl(&root_a, kind, name)).expect(name);
        declaration_place(&cx_a, tid).expect("source declaration place")
    })
    .collect();
    assert!(places_a.iter().all(|(p, _)| p == "modA/p/First.java"));
    for pair in places_a.windows(2) {
        assert!(
            pair[0].1 < pair[1].1,
            "expected strictly increasing ordinals: {pair:?}"
        );
    }
    let cx_b = SemanticContext::new(db.db(), file_b);
    let root_b = cx_b.cst_root();
    let alpha_tid = declared_class(
        &cx_b,
        &find_java_decl(&root_b, SyntaxKind::CLASS_DECL, "Alpha"),
    )
    .expect("Alpha");
    let beta_tid = declared_class(
        &cx_b,
        &find_java_decl(&root_b, SyntaxKind::CLASS_DECL, "Beta"),
    )
    .expect("Beta");
    let (alpha_path, alpha_ord) = declaration_place(&cx_a, alpha_tid).expect("cross-file Alpha");
    let (beta_path, beta_ord) = declaration_place(&cx_a, beta_tid).expect("cross-file Beta");
    assert_eq!(alpha_path, "modB/q/Second.java");
    assert_eq!(beta_path, "modB/q/Second.java");
    assert!(alpha_ord < beta_ord);
    let cx_kt = SemanticContext::new(db.db(), file_kt);
    let root_kt = cx_kt.cst_root();
    let k_places: Vec<(String, u32)> = [
        ("KFirst", SyntaxKind::KT_CLASS_DECL),
        ("KNested", SyntaxKind::KT_CLASS_DECL),
        ("KObj", SyntaxKind::KT_OBJECT_DECL),
    ]
    .into_iter()
    .map(|(name, kind)| {
        let tid = declared_class(&cx_kt, &find_kt_decl(&root_kt, kind, name)).expect(name);
        declaration_place(&cx_kt, tid).expect("Kotlin declaration place")
    })
    .collect();
    assert!(k_places.iter().all(|(p, _)| p == "modK/k/Items.kt"));
    assert!(k_places[0].1 < k_places[1].1);
    assert!(k_places[1].1 < k_places[2].1);
}

#[test]
fn resolve_in_owner_and_erasure_key_honor_owner_imports_and_type_shapes() {
    let mut db = TestDb::new();
    db.add_java(JAVA_LANG_STUBS);
    let (target_file, _) = db.add_java("package pkg.a; public class Target {}");
    let (owner_file, _) = db.add_java(
        "package pkg.b; import pkg.a.Target; public class Owner { public static class Local {} }",
    );
    let (caller_file, _) = db.add_java("package pkg.c; import pkg.b.Owner; public class Caller {}");
    db.seal_workspace();
    let cx_target = SemanticContext::new(db.db(), target_file);
    let cx_owner = SemanticContext::new(db.db(), owner_file);
    let cx_caller = SemanticContext::new(db.db(), caller_file);
    let target_tid = declared_class(
        &cx_target,
        &find_java_decl(&cx_target.cst_root(), SyntaxKind::CLASS_DECL, "Target"),
    )
    .expect("Target");
    let owner_tid = declared_class(
        &cx_owner,
        &find_java_decl(&cx_owner.cst_root(), SyntaxKind::CLASS_DECL, "Owner"),
    )
    .expect("Owner");
    let local_tid = declared_class(
        &cx_owner,
        &find_java_decl(&cx_owner.cst_root(), SyntaxKind::CLASS_DECL, "Local"),
    )
    .expect("Local");
    let caller_tid = declared_class(
        &cx_caller,
        &find_java_decl(&cx_caller.cst_root(), SyntaxKind::CLASS_DECL, "Caller"),
    )
    .expect("Caller");
    assert_eq!(
        resolve_in_owner(&cx_caller, owner_tid, &named_ref("Target")),
        Some(target_tid)
    );
    assert_eq!(
        resolve_in_owner(&cx_caller, owner_tid, &named_ref("Local")),
        Some(local_tid)
    );
    assert_eq!(
        resolve_in_owner(&cx_caller, caller_tid, &named_ref("Target")),
        None
    );
    assert_eq!(
        resolve_in_owner(&cx_caller, caller_tid, &named_ref("Owner")),
        Some(owner_tid)
    );
    let expected_target_key = format!("n:{:?}", target_tid.fqn(cx_caller.db()));
    let expected_local_key = format!("n:{:?}", local_tid.fqn(cx_caller.db()));
    assert_eq!(
        erasure_key(&cx_caller, &named_ref("Target"), owner_tid).as_deref(),
        Some(expected_target_key.as_str())
    );
    assert_eq!(
        erasure_key(&cx_caller, &named_ref("Local"), owner_tid).as_deref(),
        Some(expected_local_key.as_str())
    );
    assert_eq!(
        erasure_key(&cx_caller, &named_ref("Target"), caller_tid),
        None
    );
    for (prim, expected) in [
        (PrimitiveType::Boolean, "p:Boolean"),
        (PrimitiveType::Byte, "p:Byte"),
        (PrimitiveType::Short, "p:Short"),
        (PrimitiveType::Int, "p:Int"),
        (PrimitiveType::Long, "p:Long"),
        (PrimitiveType::Float, "p:Float"),
        (PrimitiveType::Double, "p:Double"),
        (PrimitiveType::Char, "p:Char"),
        (PrimitiveType::Void, "p:Void"),
    ] {
        assert_eq!(
            erasure_key(&cx_caller, &TypeRef::Primitive(prim), owner_tid).as_deref(),
            Some(expected)
        );
    }
    let int_arr_1d = TypeRef::Array {
        element: Box::new(TypeRef::Primitive(PrimitiveType::Int)),
        nullable: Nullability::Unknown,
    };
    let int_arr_2d = TypeRef::Array {
        element: Box::new(int_arr_1d.clone()),
        nullable: Nullability::Unknown,
    };
    assert_eq!(
        erasure_key(&cx_caller, &int_arr_1d, owner_tid).as_deref(),
        Some("[p:Int]")
    );
    assert_eq!(
        erasure_key(&cx_caller, &int_arr_2d, owner_tid).as_deref(),
        Some("[[p:Int]]")
    );
    let target_arr = TypeRef::Array {
        element: Box::new(named_ref("Target")),
        nullable: Nullability::Unknown,
    };
    let target_arr_2d = TypeRef::Array {
        element: Box::new(target_arr.clone()),
        nullable: Nullability::Unknown,
    };
    assert_eq!(
        erasure_key(&cx_caller, &target_arr, owner_tid).as_deref(),
        Some(format!("[{expected_target_key}]").as_str())
    );
    assert_eq!(
        erasure_key(&cx_caller, &target_arr_2d, owner_tid).as_deref(),
        Some(format!("[[{expected_target_key}]]").as_str())
    );
    assert_eq!(erasure_key(&cx_caller, &target_arr, caller_tid), None);
    let ann = Annotation {
        name: Name::new("Tag"),
        qualifier: None,
        arguments: Box::new([]),
        use_site: None,
    };
    let annotated_target = TypeRef::Annotated {
        annotations: Box::new([ann.clone()]),
        outward: 0,
        inner: Box::new(named_ref("Target")),
    };
    let annotated_arr = TypeRef::Annotated {
        annotations: Box::new([ann]),
        outward: 0,
        inner: Box::new(TypeRef::Array {
            element: Box::new(annotated_target.clone()),
            nullable: Nullability::Unknown,
        }),
    };
    assert_eq!(
        erasure_key(&cx_caller, &annotated_target, owner_tid).as_deref(),
        Some(expected_target_key.as_str())
    );
    assert_eq!(
        erasure_key(&cx_caller, &annotated_arr, owner_tid).as_deref(),
        Some(format!("[{expected_target_key}]").as_str())
    );
    assert_eq!(
        erasure_key(&cx_caller, &named_ref("NoSuchType"), owner_tid),
        None
    );
    assert_eq!(
        erasure_key(&cx_caller, &TypeRef::Wildcard { bound: None }, owner_tid),
        None
    );
    assert_eq!(erasure_key(&cx_caller, &TypeRef::Error, owner_tid), None);
    assert_eq!(
        erasure_key(
            &cx_caller,
            &TypeRef::TypeVariable {
                name: Name::new("T"),
                nullable: Nullability::Unknown
            },
            owner_tid
        ),
        None
    );
    assert_eq!(
        erasure_key(
            &cx_caller,
            &TypeRef::Intersection(Box::new([named_ref("Target"), named_ref("Owner")])),
            owner_tid
        ),
        None
    );
}

#[test]
fn resolve_in_owner_handles_inherited_members_kotlin_and_incremental_edits() {
    let mut db = TestDb::new();
    db.add_java(JAVA_LANG_STUBS);
    let (base_file, _) =
        db.add_java("package p1; public class Super { public static class Inherited {} }");
    let (sub_file, _) =
        db.add_java("package p2; import p1.Super; public class Sub extends Super {}");
    let (other_file, _) = db.add_java("package p3; public class Bystander {}");
    let (kt_a, _) = db.add_kotlin("package k1\nclass Exported\n");
    let (kt_b, _) =
        db.add_kotlin("package k2\nimport k1.Exported\nclass KtOwner { class KtNested }\n");
    let (kt_c, _) = db.add_kotlin("package k3\nclass KtCaller\n");
    db.seal_workspace();
    let cx_base = SemanticContext::new(db.db(), base_file);
    let cx_sub = SemanticContext::new(db.db(), sub_file);
    let cx_other = SemanticContext::new(db.db(), other_file);
    let inherited_tid = declared_class(
        &cx_base,
        &find_java_decl(&cx_base.cst_root(), SyntaxKind::CLASS_DECL, "Inherited"),
    )
    .expect("Inherited");
    let sub_tid = declared_class(
        &cx_sub,
        &find_java_decl(&cx_sub.cst_root(), SyntaxKind::CLASS_DECL, "Sub"),
    )
    .expect("Sub");
    let bystander_tid = declared_class(
        &cx_other,
        &find_java_decl(&cx_other.cst_root(), SyntaxKind::CLASS_DECL, "Bystander"),
    )
    .expect("Bystander");
    assert_eq!(
        resolve_in_owner(&cx_other, sub_tid, &named_ref("Inherited")),
        Some(inherited_tid)
    );
    assert_eq!(
        resolve_in_owner(&cx_other, bystander_tid, &named_ref("Inherited")),
        None
    );
    let expected_inherited_key = format!("n:{:?}", inherited_tid.fqn(cx_other.db()));
    assert_eq!(
        erasure_key(&cx_other, &named_ref("Inherited"), sub_tid).as_deref(),
        Some(expected_inherited_key.as_str())
    );
    assert_eq!(
        erasure_key(&cx_other, &named_ref("Inherited"), bystander_tid),
        None
    );
    let cx_kt_a = SemanticContext::new(db.db(), kt_a);
    let cx_kt_b = SemanticContext::new(db.db(), kt_b);
    let cx_kt_c = SemanticContext::new(db.db(), kt_c);
    let exported_tid = declared_class(
        &cx_kt_a,
        &find_kt_decl(&cx_kt_a.cst_root(), SyntaxKind::KT_CLASS_DECL, "Exported"),
    )
    .expect("Exported");
    let kt_owner_tid = declared_class(
        &cx_kt_b,
        &find_kt_decl(&cx_kt_b.cst_root(), SyntaxKind::KT_CLASS_DECL, "KtOwner"),
    )
    .expect("KtOwner");
    let kt_nested_tid = declared_class(
        &cx_kt_b,
        &find_kt_decl(&cx_kt_b.cst_root(), SyntaxKind::KT_CLASS_DECL, "KtNested"),
    )
    .expect("KtNested");
    let kt_caller_tid = declared_class(
        &cx_kt_c,
        &find_kt_decl(&cx_kt_c.cst_root(), SyntaxKind::KT_CLASS_DECL, "KtCaller"),
    )
    .expect("KtCaller");
    assert_eq!(
        resolve_in_owner(&cx_kt_c, kt_owner_tid, &named_ref("Exported")),
        Some(exported_tid)
    );
    assert_eq!(
        resolve_in_owner(&cx_kt_c, kt_owner_tid, &named_ref("KtNested")),
        Some(kt_nested_tid)
    );
    assert_eq!(
        resolve_in_owner(&cx_kt_c, kt_caller_tid, &named_ref("Exported")),
        None
    );
    db.set_file_text(sub_file, "package p2; public class Sub {}");
    let cx_other_after = SemanticContext::new(db.db(), other_file);
    let cx_sub_after = SemanticContext::new(db.db(), sub_file);
    let sub_after_tid = declared_class(
        &cx_sub_after,
        &find_java_decl(&cx_sub_after.cst_root(), SyntaxKind::CLASS_DECL, "Sub"),
    )
    .expect("Sub after edit");
    assert_eq!(
        resolve_in_owner(&cx_other_after, sub_after_tid, &named_ref("Inherited")),
        None
    );
    assert_eq!(
        erasure_key(&cx_other_after, &named_ref("Inherited"), sub_after_tid),
        None
    );
}
