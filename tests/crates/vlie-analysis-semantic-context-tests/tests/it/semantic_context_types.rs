// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use vlie_analysis_semantic_context::semantic::{
    SemanticContext, TypeNameAt, decl_simple_name, declared_erasure, is_class_header_part,
    type_name_at,
};
use vlie_core::Language;
use vlie_declaration_types::DeclKind;
use vlie_declarations_kotlin::ClassifierLookup;
use vlie_diagnostics::DiagnosticKind;
use vlie_item_tree::{Annotation, Name, PrimitiveType, TypeRef, java_type_ref, kotlin_type_ref};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{DiagnosticsConfig, SourceFile, TestDb};
use vlie_syntax_kind::SyntaxKind;

const JAVA_LANG_STUBS: &str = "package java.lang; public class Object {} public final class String {} public interface Runnable { void run(); }";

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

fn find_decl(root: &SyntaxNode, kind: SyntaxKind, name: &str) -> SyntaxNode {
    root.descendants()
        .find(|n| n.kind() == kind && decl_simple_name(n).is_some_and(|s| s.as_str() == name))
        .unwrap_or_else(|| panic!("expected {kind:?} named {name}"))
}

fn find_containing(root: &SyntaxNode, kind: SyntaxKind, needle: &str) -> SyntaxNode {
    root.descendants()
        .find(|n| n.kind() == kind && n.text().to_string().contains(needle))
        .unwrap_or_else(|| panic!("expected {kind:?} containing {needle:?}"))
}

fn find_kt_decl(root: &SyntaxNode, kind: SyntaxKind, name: &str) -> SyntaxNode {
    root.descendants()
        .find(|n| {
            n.kind() == kind
                && n.children()
                    .find(|c| c.kind() == SyntaxKind::KT_NAME)
                    .is_some_and(|id| id.text().to_string().trim() == name)
        })
        .unwrap_or_else(|| panic!("expected Kotlin {kind:?} named {name}"))
}

fn named(qualifier: &[&str], name: &str) -> TypeRef {
    let q: Vec<Name> = qualifier.iter().copied().map(Name::new).collect();
    TypeRef::named(q, Name::new(name))
}

#[test]
fn semantic_context_core_accessors_declares_and_check_enabled() {
    let other_src = "package p; public class Other {}";
    let main_src = "package p; import java.lang.String; public class Outer { public static class Inner extends Other { void run() {} } void top() {} }";
    let mut db = TestDb::new();
    db.add_java(JAVA_LANG_STUBS);
    let (other_file, other_id) = db.add_java(other_src);
    let (main_file, main_id) = db.add_java(main_src);
    let (kt_file, kt_id) = db.add_kotlin("package p\nclass KtOnly\n");
    db.seal_workspace();
    {
        let cx = SemanticContext::new(db.db(), main_file);
        assert!(cx.file() == main_file);
        assert_eq!(cx.language(), Language::Java);
        assert!(cx.declares(main_id));
        assert!(!cx.declares(other_id));
        assert!(!cx.declares(kt_id));
        assert_eq!(cx.cst_root().kind(), SyntaxKind::SOURCE_FILE);
        assert_eq!(cx.import_map().file, main_id);
        assert_eq!(
            cx.view(),
            vlie_declaration_index::ClassViewKey::of_file(cx.db(), main_id)
        );
        assert!(cx.functions().len() >= 2);
        let root = cx.cst_root();
        let imports = cx.import_map();
        assert_eq!(cx.class_at(&imports, &root), None);
        let outer = find_decl(&root, SyntaxKind::CLASS_DECL, "Outer");
        let inner = find_decl(&root, SyntaxKind::CLASS_DECL, "Inner");
        let run = find_decl(&root, SyntaxKind::METHOD_DECL, "run");
        let super_clause = inner
            .children()
            .find(|c| c.kind() == SyntaxKind::SUPER_CLASS)
            .expect("SUPER_CLASS");
        let outer_tid = cx.class_at(&imports, &outer).expect("Outer TypeId");
        let inner_tid = cx.class_at(&imports, &inner).expect("Inner TypeId");
        assert_eq!(outer_tid.fqn(cx.db()).display(), "p.Outer");
        assert_eq!(inner_tid.fqn(cx.db()).display(), "p.Outer.Inner");
        assert_eq!(cx.class_at(&imports, &run), Some(inner_tid));
        assert_eq!(cx.class_at(&imports, &super_clause), Some(outer_tid));
        assert_eq!(cx.type_decl(outer_tid).kind(cx.db()), DeclKind::Class);
        assert!(cx.check_enabled(DiagnosticKind::UnusedImport));
        assert!(cx.check_enabled(DiagnosticKind::TypeMismatch));
    }
    let cfg = DiagnosticsConfig::builder(
        BTreeSet::from([DiagnosticKind::UnusedImport.code().to_string()]),
        BTreeSet::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        true,
        None,
        None,
    )
    .new(db.db());
    db.db_mut().set_diagnostics_config(cfg);
    let cx_disabled = SemanticContext::new(db.db(), main_file);
    assert!(!cx_disabled.check_enabled(DiagnosticKind::UnusedImport));
    assert!(cx_disabled.check_enabled(DiagnosticKind::TypeMismatch));
    let cx_other = SemanticContext::new(db.db(), other_file);
    assert!(cx_other.declares(other_id));
    assert!(!cx_other.declares(main_id));
    let cx_kt = SemanticContext::new(db.db(), kt_file);
    assert_eq!(cx_kt.language(), Language::Kotlin);
    assert_eq!(cx_kt.cst_root().kind(), SyntaxKind::KT_SOURCE_FILE);
}

#[test]
fn lexical_type_declaration_resolves_local_members_chains_and_anonymous_members() {
    let src = r#"
class Shadow {}
class Base { static class Inherited {} }
class Host {
    void m() {
        int beforeLocal = 0;
        class Local { class Inner { class Deep {} } }
        class Shadow {}
        int afterLocal = 1;
        Base anon = new Base() {
            class AnonMember { class AnonDeep {} }
            int inAnon = 2;
        };
    }
}
"#;
    let (db, file) = java_db(src);
    let cx = SemanticContext::new(db.db(), file);
    let root = cx.cst_root();
    let before = find_containing(&root, SyntaxKind::LOCAL_VAR_DECL, "beforeLocal");
    let after = find_containing(&root, SyntaxKind::LOCAL_VAR_DECL, "afterLocal");
    let in_anon = find_containing(&root, SyntaxKind::FIELD_DECL, "inAnon");
    let local_decl = find_decl(&root, SyntaxKind::CLASS_DECL, "Local");
    let inner_decl = find_decl(&root, SyntaxKind::CLASS_DECL, "Inner");
    let deep_decl = find_decl(&root, SyntaxKind::CLASS_DECL, "Deep");
    let anon_member = find_decl(&root, SyntaxKind::CLASS_DECL, "AnonMember");
    let anon_deep = find_decl(&root, SyntaxKind::CLASS_DECL, "AnonDeep");
    let local_shadow = root
        .descendants()
        .filter(|n| {
            n.kind() == SyntaxKind::CLASS_DECL && decl_simple_name(n).is_some_and(|s| s == "Shadow")
        })
        .nth(1)
        .expect("local Shadow class");
    assert_eq!(
        cx.lexical_type_declaration(&before, &named(&[], "Local")),
        None
    );
    assert_eq!(
        cx.lexical_type_declaration(&before, &named(&[], "Shadow")),
        None
    );
    assert_eq!(
        cx.lexical_type_declaration(&after, &named(&[], "Local")),
        Some(local_decl.clone())
    );
    assert_eq!(
        cx.lexical_type_declaration(&after, &named(&["Local"], "Inner")),
        Some(inner_decl)
    );
    assert_eq!(
        cx.lexical_type_declaration(&after, &named(&["Local", "Inner"], "Deep")),
        Some(deep_decl)
    );
    assert_eq!(
        cx.lexical_type_declaration(&after, &named(&["Local", "Missing"], "Deep")),
        None
    );
    assert_eq!(
        cx.lexical_type_declaration(&after, &named(&[], "Shadow")),
        Some(local_shadow)
    );
    assert_eq!(
        cx.lexical_type_declaration(&after, &named(&[], "Base")),
        None
    );
    let annotated_local = TypeRef::Annotated {
        annotations: Box::new([Annotation {
            name: Name::new("Tag"),
            qualifier: None,
            arguments: Box::new([]),
            use_site: None,
        }]),
        outward: 0,
        inner: Box::new(named(&[], "Local")),
    };
    assert_eq!(
        cx.lexical_type_declaration(&after, &annotated_local),
        Some(local_decl)
    );
    assert_eq!(
        cx.lexical_type_declaration(&in_anon, &named(&[], "AnonMember")),
        Some(anon_member)
    );
    assert_eq!(
        cx.lexical_type_declaration(&in_anon, &named(&["AnonMember"], "AnonDeep")),
        Some(anon_deep)
    );
    assert_eq!(
        cx.lexical_type_declaration(&in_anon, &named(&[], "Inherited")),
        None
    );
    let resolved_inherited = cx
        .resolve_type_ref_at(&in_anon, &named(&[], "Inherited"))
        .expect("anonymous class inherits Base.Inherited");
    assert_eq!(resolved_inherited.fqn(cx.db()).display(), "Base.Inherited");
    assert_eq!(
        cx.lexical_type_declaration(&after, &TypeRef::Primitive(PrimitiveType::Int)),
        None
    );
    assert_eq!(
        cx.lexical_type_declaration(&after, &TypeRef::Wildcard { bound: None }),
        None
    );
    assert_eq!(cx.lexical_type_declaration(&after, &TypeRef::Error), None);
}

#[test]
fn local_type_scopes_and_block_ordering_follow_jls_6_3() {
    let src = r#"
class Ordering {
    void m() {
        int s0 = 0;
        class LClass {}
        int s1 = 1;
        interface LIface {}
        enum LEnum { A }
        record LRec(int x) {}
        @interface LAnn {}
        int s2 = 2;
        {
            int innerBefore = 3;
            interface LClass {}
            int innerAfter = 4;
        }
        int afterNested = 5;
        Object anon = new Object() {
            int beforeAnonDecl = 6;
            class AnonNested {}
        };
    }
}
"#;
    let (db, file) = java_db(src);
    let cx = SemanticContext::new(db.db(), file);
    let root = cx.cst_root();
    let method = find_decl(&root, SyntaxKind::METHOD_DECL, "m");
    let outer_block = method
        .children()
        .find(|c| c.kind() == SyntaxKind::BLOCK)
        .expect("method block");
    let inner_block = outer_block
        .children()
        .find(|c| c.kind() == SyntaxKind::BLOCK)
        .expect("nested block");
    let s0 = find_containing(&root, SyntaxKind::LOCAL_VAR_DECL, "s0");
    let s1 = find_containing(&root, SyntaxKind::LOCAL_VAR_DECL, "s1");
    let s2 = find_containing(&root, SyntaxKind::LOCAL_VAR_DECL, "s2");
    let l_class = outer_block
        .children()
        .find(|c| c.kind() == SyntaxKind::CLASS_DECL)
        .expect("local class");
    let l_iface = find_decl(&root, SyntaxKind::INTERFACE_DECL, "LIface");
    let l_enum = find_decl(&root, SyntaxKind::ENUM_DECL, "LEnum");
    let l_rec = find_decl(&root, SyntaxKind::RECORD_DECL, "LRec");
    let l_ann = find_decl(&root, SyntaxKind::ANNOTATION_DECL, "LAnn");
    let inner_before = find_containing(&root, SyntaxKind::LOCAL_VAR_DECL, "innerBefore");
    let inner_after = find_containing(&root, SyntaxKind::LOCAL_VAR_DECL, "innerAfter");
    let after_nested = find_containing(&root, SyntaxKind::LOCAL_VAR_DECL, "afterNested");
    let before_anon_decl = find_containing(&root, SyntaxKind::FIELD_DECL, "beforeAnonDecl");
    assert!(!cx.block_declares_type_before(&outer_block, "LClass", &s0));
    assert_eq!(cx.block_type_through(&outer_block, "LClass", &s0), None);
    assert!(!cx.local_type_in_scope(&s0, "LClass"));
    assert!(!cx.block_declares_type_before(&outer_block, "LClass", &l_class));
    assert_eq!(
        cx.block_type_through(&outer_block, "LClass", &l_class),
        Some(SyntaxKind::CLASS_DECL)
    );
    assert!(cx.local_type_in_scope(&l_class, "LClass"));
    assert!(cx.block_declares_type_before(&outer_block, "LClass", &s1));
    assert_eq!(
        cx.block_type_through(&outer_block, "LClass", &s1),
        Some(SyntaxKind::CLASS_DECL)
    );
    assert!(cx.local_type_in_scope(&s1, "LClass"));
    assert!(!cx.block_declares_type_before(&outer_block, "LIface", &s1));
    assert_eq!(
        cx.block_type_through(&outer_block, "LIface", &l_iface),
        Some(SyntaxKind::INTERFACE_DECL)
    );
    assert_eq!(
        cx.block_type_through(&outer_block, "LEnum", &l_enum),
        Some(SyntaxKind::ENUM_DECL)
    );
    assert_eq!(
        cx.block_type_through(&outer_block, "LRec", &l_rec),
        Some(SyntaxKind::RECORD_DECL)
    );
    assert_eq!(
        cx.block_type_through(&outer_block, "LAnn", &l_ann),
        Some(SyntaxKind::ANNOTATION_DECL)
    );
    assert!(cx.block_declares_type_before(&outer_block, "LAnn", &s2));
    assert!(!cx.local_type_in_scope(&s2, "LAnn"));
    assert!(cx.local_type_in_scope(&s2, "LIface"));
    assert!(cx.local_type_in_scope(&s2, "LEnum"));
    assert!(cx.local_type_in_scope(&s2, "LRec"));
    assert!(cx.local_type_in_scope(&inner_before, "LClass"));
    assert_eq!(
        cx.block_type_through(&inner_block, "LClass", &inner_before),
        None
    );
    assert_eq!(
        cx.block_type_through(&inner_block, "LClass", &inner_after),
        Some(SyntaxKind::INTERFACE_DECL)
    );
    assert!(cx.block_declares_type_before(&inner_block, "LClass", &inner_after));
    assert_eq!(
        cx.block_type_through(&outer_block, "LClass", &after_nested),
        Some(SyntaxKind::CLASS_DECL)
    );
    assert!(cx.local_type_in_scope(&before_anon_decl, "AnonNested"));
    assert!(!cx.local_type_in_scope(&after_nested, "AnonNested"));
}

#[test]
fn kotlin_type_alias_and_classifier_lookup_scoping_and_shadowing() {
    let src = r#"
package kt.demo
class Target
class Box<A>
open class SuperBase
typealias TopAlias<T> = Box<T>
typealias SimpleAlias = Target
class Host {
    typealias MemberAlias = Target
    val useMember: MemberAlias = Target()
    val useTop: TopAlias<Target> = Box()
    val useClass: Target = Target()
    val useMissing: DoesNotExist = TODO()
}
class GenericOwner<SimpleAlias> {
    val shadowed: SimpleAlias? = null
    class NonInner { val visibleAgain: SimpleAlias = Target() }
    inner class CapturingInner { val stillShadowed: SimpleAlias? = null }
}
fun <SimpleAlias> genericFun(p: SimpleAlias) {}
class Sub : SuperBase() {
    class SuperBase
    val inBody: SuperBase = SuperBase()
}
"#;
    let (db, file) = kotlin_db(src);
    let cx = SemanticContext::new(db.db(), file);
    let root = cx.cst_root();
    let use_member = find_kt_decl(&root, SyntaxKind::KT_PROPERTY_DECL, "useMember");
    let use_top = find_kt_decl(&root, SyntaxKind::KT_PROPERTY_DECL, "useTop");
    let use_class = find_kt_decl(&root, SyntaxKind::KT_PROPERTY_DECL, "useClass");
    let use_missing = find_kt_decl(&root, SyntaxKind::KT_PROPERTY_DECL, "useMissing");
    let shadowed = find_kt_decl(&root, SyntaxKind::KT_PROPERTY_DECL, "shadowed");
    let visible_again = find_kt_decl(&root, SyntaxKind::KT_PROPERTY_DECL, "visibleAgain");
    let still_shadowed = find_kt_decl(&root, SyntaxKind::KT_PROPERTY_DECL, "stillShadowed");
    let generic_fun = find_kt_decl(&root, SyntaxKind::KT_FUN_DECL, "genericFun");
    let sub_decl = find_kt_decl(&root, SyntaxKind::KT_CLASS_DECL, "Sub");
    let in_body = find_kt_decl(&root, SyntaxKind::KT_PROPERTY_DECL, "inBody");
    let top_decl = cx
        .type_alias_at(&use_top, &named(&[], "TopAlias"))
        .expect("TopAlias decl");
    assert_eq!(top_decl.type_params.len(), 1);
    assert_eq!(top_decl.type_params[0].as_str(), "T");
    let top_loc = cx
        .type_alias_loc_at(&use_top, &named(&[], "TopAlias"))
        .expect("TopAlias loc");
    assert_eq!(
        cx.classifier_at(&use_top, &named(&[], "TopAlias")),
        Some(ClassifierLookup::Alias(top_loc))
    );
    let member_decl = cx
        .type_alias_at(&use_member, &named(&[], "MemberAlias"))
        .expect("MemberAlias decl");
    assert!(member_decl.type_params.is_empty());
    let member_loc = cx
        .type_alias_loc_at(&use_member, &named(&[], "MemberAlias"))
        .expect("MemberAlias loc");
    assert_eq!(
        cx.classifier_at(&use_member, &named(&[], "MemberAlias")),
        Some(ClassifierLookup::Alias(member_loc))
    );
    assert_eq!(
        cx.type_alias_loc_at(&use_class, &named(&[], "Target")),
        None
    );
    let target_tid = cx
        .classifier_at(&use_class, &named(&[], "Target"))
        .and_then(ClassifierLookup::as_class)
        .expect("Target resolves to Class");
    assert_eq!(target_tid.fqn(cx.db()).display(), "kt.demo.Target");
    assert_eq!(
        cx.classifier_at(&use_missing, &named(&[], "DoesNotExist")),
        Some(ClassifierLookup::Unresolved)
    );
    assert_eq!(
        cx.type_alias_loc_at(&shadowed, &named(&[], "SimpleAlias")),
        None
    );
    assert_eq!(
        cx.type_alias_at(&shadowed, &named(&[], "SimpleAlias")),
        None
    );
    assert_eq!(
        cx.classifier_at(&shadowed, &named(&[], "SimpleAlias")),
        None
    );
    assert_eq!(
        cx.type_alias_loc_at(&still_shadowed, &named(&[], "SimpleAlias")),
        None
    );
    assert!(
        cx.type_alias_loc_at(&visible_again, &named(&[], "SimpleAlias"))
            .is_some()
    );
    assert_eq!(
        cx.type_alias_loc_at(&generic_fun, &named(&[], "SimpleAlias")),
        None
    );
    let super_type_node = sub_decl
        .descendants()
        .find(|n| {
            n.kind() == SyntaxKind::KT_USER_TYPE && n.text().to_string().trim() == "SuperBase"
        })
        .expect("SuperBase in Sub header");
    let header_ref = kotlin_type_ref(&super_type_node);
    let header_cls = cx
        .classifier_at(&super_type_node, &header_ref)
        .and_then(ClassifierLookup::as_class)
        .expect("header SuperBase resolves");
    assert_eq!(header_cls.fqn(cx.db()).display(), "kt.demo.SuperBase");
    let body_cls = cx
        .classifier_at(&in_body, &named(&[], "SuperBase"))
        .and_then(ClassifierLookup::as_class)
        .expect("body SuperBase resolves");
    assert_eq!(body_cls.fqn(cx.db()).display(), "kt.demo.Sub.SuperBase");
    assert_eq!(cx.classifier_at(&use_class, &TypeRef::Error), None);
    assert_eq!(
        cx.classifier_at(&use_class, &TypeRef::Wildcard { bound: None }),
        None
    );
}

#[test]
fn resolve_type_ref_at_covers_java_lexical_inherited_header_bounds_and_kotlin() {
    let other_src = "package ext; public class Target {}";
    let java_src = r#"
package app;
import ext.Target;
public class Base { public static class Member { public static class Deep {} } }
public class Outer<T extends Base> {
    public static class String {}
    public static class Target {}
    String shadowedLang;
    Target shadowedImport;
    T typeVarField;
    T.Member boundMember;
    T.Member.Deep boundDeep;
    class Sub extends Base { Member inheritedMember; }
    class HeaderSelf extends Target {
        public static class Target {}
        Target ownTarget;
    }
    <M extends Base> void genericMethod(M param, M.Member mMember) {
        class Target {}
        int afterLocalTarget = 0;
        Base anon = new Base() {
            Member anonInherited;
            Member.Deep anonInheritedDeep;
        };
    }
}
"#;
    let mut db = TestDb::new();
    db.add_java(JAVA_LANG_STUBS);
    db.add_java(other_src);
    let (java_file, _) = db.add_java(java_src);
    let (kt_file, _) = db
        .add_kotlin("package kt.app\nclass Widget\nclass Box<K> { fun use(a: K, b: Widget) {} }\n");
    db.seal_workspace();
    let cx = SemanticContext::new(db.db(), java_file);
    let root = cx.cst_root();
    let field = |needle: &str| find_containing(&root, SyntaxKind::FIELD_DECL, needle);
    let resolve_fqn = |node: &SyntaxNode, ty: &TypeRef| {
        cx.resolve_type_ref_at(node, ty)
            .map(|tid| tid.fqn(cx.db()).display())
    };
    assert_eq!(
        resolve_fqn(&field("shadowedLang"), &named(&[], "String")).as_deref(),
        Some("app.Outer.String")
    );
    assert_eq!(
        resolve_fqn(&field("shadowedImport"), &named(&[], "Target")).as_deref(),
        Some("app.Outer.Target")
    );
    assert_eq!(resolve_fqn(&field("typeVarField"), &named(&[], "T")), None);
    assert_eq!(
        resolve_fqn(&field("boundMember"), &named(&["T"], "Member")).as_deref(),
        Some("app.Base.Member")
    );
    assert_eq!(
        resolve_fqn(&field("boundDeep"), &named(&["T", "Member"], "Deep")).as_deref(),
        Some("app.Base.Member.Deep")
    );
    assert_eq!(
        resolve_fqn(&field("inheritedMember"), &named(&[], "Member")).as_deref(),
        Some("app.Base.Member")
    );
    let header_self = find_decl(&root, SyntaxKind::CLASS_DECL, "HeaderSelf");
    let header_super_ty = header_self
        .children()
        .find(|c| c.kind() == SyntaxKind::SUPER_CLASS)
        .and_then(|s| s.children().find(|c| c.kind() == SyntaxKind::CLASS_TYPE))
        .expect("HeaderSelf super CLASS_TYPE");
    assert_eq!(
        resolve_fqn(&header_super_ty, &java_type_ref(&header_super_ty)).as_deref(),
        Some("app.Outer.Target")
    );
    assert_eq!(
        resolve_fqn(&field("ownTarget"), &named(&[], "Target")).as_deref(),
        Some("app.Outer.HeaderSelf.Target")
    );
    let generic_method = find_decl(&root, SyntaxKind::METHOD_DECL, "genericMethod");
    let generic_method_body = generic_method
        .children()
        .find(|c| c.kind() == SyntaxKind::BLOCK)
        .expect("genericMethod BLOCK");
    assert_eq!(resolve_fqn(&generic_method_body, &named(&[], "M")), None);
    assert_eq!(
        resolve_fqn(&generic_method_body, &named(&["M"], "Member")).as_deref(),
        Some("app.Base.Member")
    );
    let after_local = find_containing(&root, SyntaxKind::LOCAL_VAR_DECL, "afterLocalTarget");
    assert_eq!(resolve_fqn(&after_local, &named(&[], "Target")), None);
    let anon_inherited = field("anonInherited");
    assert_eq!(
        resolve_fqn(&anon_inherited, &named(&[], "Member")).as_deref(),
        Some("app.Base.Member")
    );
    assert_eq!(
        resolve_fqn(&anon_inherited, &named(&["Member"], "Deep")).as_deref(),
        Some("app.Base.Member.Deep")
    );
    let cx_kt = SemanticContext::new(db.db(), kt_file);
    let kt_fn = find_kt_decl(&cx_kt.cst_root(), SyntaxKind::KT_FUN_DECL, "use");
    assert_eq!(cx_kt.resolve_type_ref_at(&kt_fn, &named(&[], "K")), None);
    let dnn_k = TypeRef::DefinitelyNonNull(Box::new(named(&[], "K")));
    assert_eq!(cx_kt.resolve_type_ref_at(&kt_fn, &dnn_k), None);
    assert_eq!(
        cx_kt
            .resolve_type_ref_at(&kt_fn, &named(&[], "Widget"))
            .map(|tid| tid.fqn(cx_kt.db()).display())
            .as_deref(),
        Some("kt.app.Widget")
    );
}

#[test]
fn is_class_header_part_exact_classification() {
    for kind in [
        SyntaxKind::MODIFIER_LIST,
        SyntaxKind::KT_MODIFIER_LIST,
        SyntaxKind::TYPE_PARAM_LIST,
        SyntaxKind::SUPER_CLASS,
        SyntaxKind::EXTENDS_LIST,
        SyntaxKind::IMPLEMENTS_LIST,
        SyntaxKind::PERMITS_LIST,
    ] {
        assert!(
            is_class_header_part(kind),
            "{kind:?} must be a class header part"
        );
    }
    for kind in [
        SyntaxKind::CLASS_BODY,
        SyntaxKind::ENUM_BODY,
        SyntaxKind::KT_CLASS_BODY,
        SyntaxKind::KT_SUPER_TYPE_LIST,
        SyntaxKind::NAME,
        SyntaxKind::METHOD_DECL,
        SyntaxKind::FIELD_DECL,
        SyntaxKind::BLOCK,
        SyntaxKind::PARAM_LIST,
        SyntaxKind::THROWS_LIST,
        SyntaxKind::SOURCE_FILE,
    ] {
        assert!(
            !is_class_header_part(kind),
            "{kind:?} must not be a class header part"
        );
    }
}

#[test]
fn type_name_at_and_names_type_variable_shadowing_matrix() {
    let src = r#"
@interface Ann {}
class Base<X> {}
class SuperWithT { static class T {} }
@Ann
class Outer<T extends Base<Object>> {
    T fieldT;
    <K extends Base<Object>> Outer(K k) { K ctorUse = k; }
    @Ann
    <M extends Base<Object>> void genericMethod(M m) {
        M beforeLocal = m;
        class T {}
        int afterLocal = 1;
        class LocalSub extends T {}
        class LocalInherits extends SuperWithT { int inLocalInherits = 2; }
        SuperWithT anonInherits = new SuperWithT() { int inAnonInherits = 3; };
        Object anonDeclares = new Object() { class T {} int inAnonDeclares = 4; };
    }
    class MemberShadows { static class T {} int inMemberShadows = 5; }
    class SubHeaderTest extends Base<T> { static class T {} int inSubBody = 6; }
}
"#;
    let (db, file) = java_db(src);
    let cx = SemanticContext::new(db.db(), file);
    let root = cx.cst_root();
    let imports = cx.import_map();
    let outer = find_decl(&root, SyntaxKind::CLASS_DECL, "Outer");
    let outer_ann = outer
        .children()
        .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .expect("Outer MODIFIER_LIST");
    let field_t = find_containing(&root, SyntaxKind::FIELD_DECL, "fieldT");
    let ctor_use = find_containing(&root, SyntaxKind::LOCAL_VAR_DECL, "ctorUse");
    let generic_method = find_decl(&root, SyntaxKind::METHOD_DECL, "genericMethod");
    let method_mods = generic_method
        .children()
        .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .expect("method MODIFIER_LIST");
    let before_local = find_containing(&root, SyntaxKind::LOCAL_VAR_DECL, "beforeLocal");
    let after_local = find_containing(&root, SyntaxKind::LOCAL_VAR_DECL, "afterLocal");
    let local_sub = find_decl(&root, SyntaxKind::CLASS_DECL, "LocalSub");
    let local_sub_super = local_sub
        .children()
        .find(|c| c.kind() == SyntaxKind::SUPER_CLASS)
        .expect("LocalSub SUPER_CLASS");
    let in_local_inherits = find_containing(&root, SyntaxKind::FIELD_DECL, "inLocalInherits");
    let in_anon_inherits = find_containing(&root, SyntaxKind::FIELD_DECL, "inAnonInherits");
    let in_anon_declares = find_containing(&root, SyntaxKind::FIELD_DECL, "inAnonDeclares");
    let in_member_shadows = find_containing(&root, SyntaxKind::FIELD_DECL, "inMemberShadows");
    let sub_header = find_decl(&root, SyntaxKind::CLASS_DECL, "SubHeaderTest");
    let sub_super = sub_header
        .children()
        .find(|c| c.kind() == SyntaxKind::SUPER_CLASS)
        .expect("SubHeaderTest SUPER_CLASS");
    let in_sub_body = find_containing(&root, SyntaxKind::FIELD_DECL, "inSubBody");
    assert!(!cx.names_type_variable(&outer_ann, "T"));
    assert!(matches!(
        type_name_at(cx.db(), &imports, &outer_ann, "T"),
        TypeNameAt::Other
    ));
    assert!(cx.names_type_variable(&field_t, "T"));
    match type_name_at(cx.db(), &imports, &field_t, "T") {
        TypeNameAt::TypeVar(var) => {
            assert_eq!(var.declaration.kind(), SyntaxKind::TYPE_PARAM);
            assert_eq!(var.bounds.len(), 1);
            assert_eq!(var.class_path.len(), 1);
            assert_eq!(var.class_path[0].as_str(), "Outer");
            assert!(var.method_params.is_empty());
        }
        _ => panic!("expected TypeNameAt::TypeVar for fieldT"),
    }
    assert!(cx.names_type_variable(&ctor_use, "K"));
    match type_name_at(cx.db(), &imports, &ctor_use, "K") {
        TypeNameAt::TypeVar(var) => {
            assert_eq!(var.method_params.len(), 1);
            assert_eq!(var.method_params[0].name.as_str(), "K");
            assert_eq!(var.bounds.len(), 1);
        }
        _ => panic!("expected TypeNameAt::TypeVar for constructor K"),
    }
    assert!(!cx.names_type_variable(&method_mods, "M"));
    assert!(cx.names_type_variable(&method_mods, "T"));
    assert!(cx.names_type_variable(&before_local, "M"));
    assert!(cx.names_type_variable(&before_local, "T"));
    assert!(!cx.names_type_variable(&after_local, "T"));
    assert!(matches!(
        type_name_at(cx.db(), &imports, &after_local, "T"),
        TypeNameAt::LocalType
    ));
    assert!(matches!(
        type_name_at(cx.db(), &imports, &local_sub_super, "T"),
        TypeNameAt::LocalType
    ));
    assert!(matches!(
        type_name_at(cx.db(), &imports, &in_local_inherits, "T"),
        TypeNameAt::Other
    ));
    assert!(matches!(
        type_name_at(cx.db(), &imports, &in_anon_inherits, "T"),
        TypeNameAt::Other
    ));
    assert!(matches!(
        type_name_at(cx.db(), &imports, &in_anon_declares, "T"),
        TypeNameAt::Other
    ));
    assert!(matches!(
        type_name_at(cx.db(), &imports, &in_member_shadows, "T"),
        TypeNameAt::Other
    ));
    assert!(cx.names_type_variable(&sub_super, "T"));
    assert!(!cx.names_type_variable(&in_sub_body, "T"));
    assert!(matches!(
        type_name_at(cx.db(), &imports, &in_sub_body, "T"),
        TypeNameAt::Other
    ));
}

#[test]
fn member_type_is_ambiguous_distinguishes_conflict_diamond_and_shadowing() {
    let src = r#"
interface Root { interface Shared {} }
interface Left extends Root {}
interface Right extends Root {}
interface ConflictA { interface Dup {} }
interface ConflictB { interface Dup {} }
class Diamond implements Left, Right { int inDiamond = 1; }
class Ambiguous implements ConflictA, ConflictB { int inAmbiguous = 2; }
class ShadowedByMember implements ConflictA, ConflictB { static class Dup {} int inShadowed = 3; }
class ShadowedByTypeVar<Dup> implements ConflictA, ConflictB { int inTypeVar = 4; }
"#;
    let (db, file) = java_db(src);
    let cx = SemanticContext::new(db.db(), file);
    let root = cx.cst_root();
    let in_diamond = find_containing(&root, SyntaxKind::FIELD_DECL, "inDiamond");
    let in_ambiguous = find_containing(&root, SyntaxKind::FIELD_DECL, "inAmbiguous");
    let in_shadowed = find_containing(&root, SyntaxKind::FIELD_DECL, "inShadowed");
    let in_type_var = find_containing(&root, SyntaxKind::FIELD_DECL, "inTypeVar");
    assert!(!cx.member_type_is_ambiguous(&root, "Dup"));
    assert!(!cx.member_type_is_ambiguous(&in_diamond, "Shared"));
    assert!(cx.member_type_is_ambiguous(&in_ambiguous, "Dup"));
    assert!(!cx.member_type_is_ambiguous(&in_ambiguous, "NoSuchType"));
    assert!(!cx.member_type_is_ambiguous(&in_shadowed, "Dup"));
    assert!(!cx.member_type_is_ambiguous(&in_type_var, "Dup"));
}

#[test]
fn declared_erasure_covers_primitives_classes_arrays_varargs_bounds_and_cycles() {
    let main_src = r#"
package demo;
import java.lang.String;
@interface Tag {}
public class Base {}
public interface Extra {}
public class Outer { public static class Mid { public static class Inner {} } }
public record Rec(int count, String... labels) {}
public class ErasureCases<C extends Base & Extra> {
    ErasureCases() {}
    boolean mBool() { return false; }
    byte mByte() { return 0; }
    short mShort() { return 0; }
    int mInt() { return 0; }
    long mLong() { return 0L; }
    float mFloat() { return 0.0f; }
    double mDouble() { return 0.0; }
    char mChar() { return 'a'; }
    void mVoid() {}
    String mString() { return ""; }
    Outer.Mid.Inner mNested() { return null; }
    int[] mIntArr() { return null; }
    String[][] mStrGrid() { return null; }
    String @Tag [] mAnnArr() { return null; }
    int mTrailing()[] { return null; }
    String mTrailing2()[][] { return null; }
    void withParams(
        int pTrailing[],
        String... pVarargs,
        int[]... pArrVarargs,
        @Tag String pAnnotated,
        MissingType pMissing
    ) {
        String localStr = "";
    }
    <T> T mUnbounded(T... items) { return null; }
    <T extends Base & Extra> T mBounded() { return null; }
    <T extends Base, U extends T> U[] mChained() { return null; }
    C mClassVar() { return null; }
    <T extends T> T mSelfCycle() { return null; }
    <A extends B, B extends A> A mMutualCycle() { return null; }
}
"#;
    let (db, file) = java_db(main_src);
    let cx = SemanticContext::new(db.db(), file);
    let root = cx.cst_root();
    let method = |name: &str| find_decl(&root, SyntaxKind::METHOD_DECL, name);
    for (name, expected) in [
        ("mBool", "boolean"),
        ("mByte", "byte"),
        ("mShort", "short"),
        ("mInt", "int"),
        ("mLong", "long"),
        ("mFloat", "float"),
        ("mDouble", "double"),
        ("mChar", "char"),
        ("mString", "java.lang.String"),
        ("mNested", "demo.Outer$Mid$Inner"),
        ("mIntArr", "int[]"),
        ("mStrGrid", "java.lang.String[][]"),
        ("mAnnArr", "java.lang.String[]"),
        ("mTrailing", "int[]"),
        ("mTrailing2", "java.lang.String[][]"),
        ("mUnbounded", "java.lang.Object"),
        ("mBounded", "demo.Base"),
        ("mChained", "demo.Base[]"),
        ("mClassVar", "demo.Base"),
    ] {
        assert_eq!(
            declared_erasure(&cx, &method(name)).as_deref(),
            Some(expected),
            "method {name}"
        );
    }
    assert_eq!(declared_erasure(&cx, &method("mVoid")), None);
    let param = |needle: &str| find_containing(&root, SyntaxKind::PARAM, needle);
    assert_eq!(
        declared_erasure(&cx, &param("pTrailing")).as_deref(),
        Some("int[]")
    );
    assert_eq!(
        declared_erasure(&cx, &param("pVarargs")).as_deref(),
        Some("java.lang.String[]")
    );
    assert_eq!(
        declared_erasure(&cx, &param("pArrVarargs")).as_deref(),
        Some("int[][]")
    );
    assert_eq!(
        declared_erasure(&cx, &param("pAnnotated")).as_deref(),
        Some("java.lang.String")
    );
    assert_eq!(declared_erasure(&cx, &param("pMissing")), None);
    assert_eq!(
        declared_erasure(&cx, &param("items")).as_deref(),
        Some("java.lang.Object[]")
    );
    let local_str = find_containing(&root, SyntaxKind::LOCAL_VAR_DECL, "localStr");
    assert_eq!(
        declared_erasure(&cx, &local_str).as_deref(),
        Some("java.lang.String")
    );
    let rec_count = find_containing(&root, SyntaxKind::RECORD_COMPONENT, "count");
    let rec_labels = find_containing(&root, SyntaxKind::RECORD_COMPONENT, "labels");
    assert_eq!(declared_erasure(&cx, &rec_count).as_deref(), Some("int"));
    assert_eq!(
        declared_erasure(&cx, &rec_labels).as_deref(),
        Some("java.lang.String[]")
    );
    assert_eq!(declared_erasure(&cx, &method("mSelfCycle")), None);
    assert_eq!(declared_erasure(&cx, &method("mMutualCycle")), None);
    let ctor = find_containing(&root, SyntaxKind::CONSTRUCTOR_DECL, "ErasureCases");
    assert_eq!(declared_erasure(&cx, &ctor), None);
    assert_eq!(declared_erasure(&cx, &root), None);
    let (db_bare, bare_user) = java_db("class Bare {} class Use { Bare b() { return null; } }");
    let cx_bare = SemanticContext::new(db_bare.db(), bare_user);
    let bare_method = find_decl(&cx_bare.cst_root(), SyntaxKind::METHOD_DECL, "b");
    assert_eq!(
        declared_erasure(&cx_bare, &bare_method).as_deref(),
        Some("Bare")
    );
}
