// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_analysis_symbols::navigation::declarations`.

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashSet;
use vlie_declaration_index::SourceView;
use vlie_declaration_types::SourceLocation;
use vlie_hir_queries::{BodyOwner, DefKind, FunctionLoc, MemberId};
use vlie_item_tree::FileAstId;
use vlie_salsa::{DeclOrigin, Language, TestDb};
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_symbols::navigation::{
    NavTarget, declaration_named, declaration_node_at, declaration_spans, declared_at,
    declared_here, def_name, field_declarator, file_bodies, file_package, header_name,
    is_type_declaration, names, same_name, source_type, symbol_view, type_decl, type_name, view_of,
};

use crate::support::{
    full_root, nth_offset, offset_of, single_java_sealed, single_kotlin_sealed, token_at_needle,
    token_at_offset, token_with_text,
};

/// The word `context` and the names of the parameters after it name no
/// declaration.
#[test]
fn a_declaration_with_context_parameters_has_its_own_name() {
    let text = "class C {\ncontext(a: String) fun put() {}\n\
                    context(a: String) val size: Int get() = 1 }";
    let (db, file) = vlie_salsa::TestDb::single_kotlin(text);
    let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
    let names: Vec<_> = root
        .descendants()
        .filter(|node| {
            matches!(
                node.kind(),
                SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_PROPERTY_DECL
            )
        })
        .filter_map(|node| Some(header_name(&node)?.text().to_owned()))
        .collect();
    assert_eq!(names, ["put", "size"]);
}

#[test]
fn declaration_node_at_returns_none_for_out_of_bounds_range() {
    let (db, file) = vlie_salsa::TestDb::single_java("class A {}");
    let root = vlie_parse_queries::queries::diet_cst(db.db(), file).cst();
    let past_end = TextRange::new(rowan::TextSize::from(50), rowan::TextSize::from(60));
    assert!(declaration_node_at(&root, (past_end, SyntaxKind::CLASS_DECL)).is_none());
}

#[test]
fn nav_target_supports_equality_hashing_and_cloning() {
    let a = NavTarget {
        file: vlie_core::FileId::new(1),
        full_range: TextRange::new(TextSize::from(0), TextSize::from(20)),
        focus_range: TextRange::new(TextSize::from(6), TextSize::from(10)),
    };
    let b = a.clone();
    let c = NavTarget {
        focus_range: TextRange::new(TextSize::from(6), TextSize::from(11)),
        ..a
    };
    assert_eq!(a, b);
    assert_ne!(a, c);
    let mut set = FxHashSet::default();
    set.insert(a);
    set.insert(b);
    set.insert(c);
    assert_eq!(set.len(), 2);
}

#[test]
fn names_and_same_name_normalize_kotlin_backticks() {
    let source = "class `when` { fun `foo`() {} fun foo() {} fun bar() {} }\n";
    let (db, file) = single_kotlin_sealed(source);
    let root = full_root(db.db(), file);

    let when_tok = token_with_text(&root, "`when`");
    let backtick_foo = token_with_text(&root, "`foo`");
    let plain_foo = token_with_text(&root, "foo");
    let bar_tok = token_with_text(&root, "bar");

    assert!(names(&when_tok, "when"));
    assert!(!names(&when_tok, "`when`"));
    assert!(names(&backtick_foo, "foo"));
    assert!(names(&plain_foo, "foo"));
    assert!(!names(&plain_foo, "bar"));

    assert!(same_name(&backtick_foo, &plain_foo));
    assert!(same_name(&plain_foo, &backtick_foo));
    assert!(same_name(&when_tok, &when_tok));
    assert!(!same_name(&backtick_foo, &bar_tok));
}

#[test]
fn is_type_declaration_matches_exact_set_of_java_and_kotlin_type_kinds() {
    for kind in [
        SyntaxKind::CLASS_DECL,
        SyntaxKind::INTERFACE_DECL,
        SyntaxKind::ENUM_DECL,
        SyntaxKind::RECORD_DECL,
        SyntaxKind::ANNOTATION_DECL,
        SyntaxKind::KT_CLASS_DECL,
        SyntaxKind::KT_OBJECT_DECL,
    ] {
        assert!(is_type_declaration(kind), "{kind:?} should be a type decl");
    }
    for kind in [
        SyntaxKind::METHOD_DECL,
        SyntaxKind::CONSTRUCTOR_DECL,
        SyntaxKind::FIELD_DECL,
        SyntaxKind::DECLARATOR,
        SyntaxKind::KT_FUN_DECL,
        SyntaxKind::KT_PROPERTY_DECL,
        SyntaxKind::KT_TYPEALIAS_DECL,
        SyntaxKind::KT_PRIMARY_CONSTRUCTOR,
        SyntaxKind::KT_SECONDARY_CONSTRUCTOR,
        SyntaxKind::IDENT,
        SyntaxKind::CLASS_TYPE,
        SyntaxKind::KT_USER_TYPE,
    ] {
        assert!(
            !is_type_declaration(kind),
            "{kind:?} should not be type decl"
        );
    }
}

#[test]
fn file_package_handles_default_dotted_backticked_and_incremental_edits() {
    let (db_empty, f_empty) = single_java_sealed("class NoPkg {}");
    assert_eq!(file_package(db_empty.db(), f_empty).as_str(), "");

    let (db_java, f_java) = single_java_sealed("package com.example.app;\nclass A {}");
    assert_eq!(
        file_package(db_java.db(), f_java).as_str(),
        "com.example.app"
    );

    let (mut db_kt, f_kt) = single_kotlin_sealed("package com.`in`.util\nclass K");
    assert_eq!(file_package(db_kt.db(), f_kt).as_str(), "com.in.util");

    db_kt.set_file_text(f_kt, "package org.demo\nclass K");
    assert_eq!(file_package(db_kt.db(), f_kt).as_str(), "org.demo");

    db_kt.set_file_text(f_kt, "class K");
    assert_eq!(file_package(db_kt.db(), f_kt).as_str(), "");
}

#[test]
fn file_bodies_collects_java_kotlin_and_kotlin_script_bodies() {
    let java_src = "\
@interface Tag { int value(); }
@Tag(1)
class Demo {
    int f = 10;
    static { int s = 1; }
    { int i = 2; }
    Demo() {}
    void m() {}
}
record Pair(int x) { Pair { int z = x; } }
";
    let (db_j, f_j) = single_java_sealed(java_src);
    let java_bodies = file_bodies(db_j.db(), f_j);
    assert!(java_bodies.len() >= 6);
    assert!(
        java_bodies
            .iter()
            .all(|l| l.owner(db_j.db()) != BodyOwner::Script)
    );
    assert!(
        java_bodies
            .iter()
            .any(|l| matches!(l.owner(db_j.db()), BodyOwner::Annotations(_)))
    );

    let kt_src = "\
annotation class KTag(val v: Int)
@KTag(1)
class KDemo(val a: Int) {
    val p: Int = a + 1
        get() = field
    init { val t = a }
    constructor() : this(0)
    fun work() = p
}
fun topFun() = 42
val topVal = 7
";
    let (db_k, f_k) = single_kotlin_sealed(kt_src);
    let kt_bodies = file_bodies(db_k.db(), f_k);
    assert!(
        kt_bodies
            .iter()
            .any(|l| l.owner(db_k.db()) == BodyOwner::ClassInit)
    );
    assert!(
        kt_bodies
            .iter()
            .all(|l| l.owner(db_k.db()) != BodyOwner::Script)
    );
    assert!(kt_bodies.len() >= 5);

    let kts_src = "val scriptVal = 1\nfun scriptFun() = scriptVal\nval sum = scriptFun() + 2\n";
    let mut db_s = TestDb::new();
    let (f_s, fid_s) = db_s.add_file_lang(kts_src, Language::KotlinScript);
    db_s.seal_workspace();
    assert!(file_bodies(db_s.db(), f_s).contains(&FunctionLoc::script(db_s.db(), fid_s)));
}

#[test]
fn declaration_spans_and_declaration_node_at_roundtrip_and_reject_mismatches() {
    let source = "\
class Outer {
    interface Api { void ping(); }
    enum Color { RED, BLUE }
    record Point(int x, int y) {}
    @interface Tag { String value(); }
    int a = 1, b = 2;
    Outer() {}
    void run() {}
}
";
    let (mut db, file) = single_java_sealed(source);
    let spans = declaration_spans(db.db(), file);
    assert!(!spans.is_empty());

    let diet_root = vlie_parse_queries::queries::diet_cst(db.db(), file).cst();
    for &span in spans.iter() {
        let node = declaration_node_at(&diet_root, span)
            .unwrap_or_else(|| panic!("expected declaration node for {span:?}"));
        assert_eq!(node.text_range(), span.0);
        assert_eq!(node.kind(), span.1);
    }

    let (class_range, _) = spans
        .iter()
        .copied()
        .find(|(_, k)| *k == SyntaxKind::CLASS_DECL)
        .expect("CLASS_DECL span");
    assert!(declaration_node_at(&diet_root, (class_range, SyntaxKind::METHOD_DECL)).is_none());

    let outer_start = offset_of(source, "Outer");
    let outer_range = TextRange::new(
        outer_start,
        outer_start + TextSize::try_from("Outer".len()).expect("len"),
    );
    assert!(declaration_node_at(&diet_root, (outer_range, SyntaxKind::CLASS_DECL)).is_none());

    db.set_file_text(file, "class OnlyOne { int z; }");
    assert!(declaration_spans(db.db(), file).len() < spans.len());
}

#[test]
fn field_declarator_maps_multi_variable_java_fields_and_rejects_invalid_inputs() {
    let source = "class Holder {\n    int alpha = 1, beta = 2, gamma = 3;\n    void m() {}\n}\n";
    let (db, file) = single_java_sealed(source);
    let db = db.db();

    let spans = declaration_spans(db, file);
    let diet_root = vlie_parse_queries::queries::diet_cst(db, file).cst();

    let field_indices: Vec<usize> = spans
        .iter()
        .enumerate()
        .filter_map(|(i, (_, k))| (*k == SyntaxKind::FIELD_DECL).then_some(i))
        .collect();
    assert_eq!(field_indices.len(), 3);
    assert_eq!(field_indices[1], field_indices[0] + 1);
    assert_eq!(field_indices[2], field_indices[0] + 2);

    let field_node = declaration_node_at(&diet_root, spans[field_indices[0]]).expect("FIELD_DECL");
    let resolved_names: Vec<String> = field_indices
        .iter()
        .map(|&idx| {
            let decl = field_declarator(&field_node, &spans, idx).expect("declarator");
            assert_eq!(decl.kind(), SyntaxKind::DECLARATOR);
            header_name(&decl)
                .expect("declarator name")
                .text()
                .to_owned()
        })
        .collect();
    assert_eq!(resolved_names, ["alpha", "beta", "gamma"]);
    assert!(field_declarator(&field_node, &spans, spans.len()).is_none());

    let method_idx = spans
        .iter()
        .position(|(_, k)| *k == SyntaxKind::METHOD_DECL)
        .expect("METHOD_DECL");
    let method_node = declaration_node_at(&diet_root, spans[method_idx]).expect("method node");
    assert!(field_declarator(&method_node, &spans, method_idx).is_none());
}

#[test]
fn header_name_extracts_declared_names_across_java_and_kotlin_constructs() {
    let java_src = "\
class Outer {
    interface Api {}
    enum Color { RED }
    record Point(int x, String label) {}
    @interface Tag { String value(); }
    @Deprecated
    <T> String pick(T item) { return null; }
    Outer(int seed) {}
    int first = 1, second = 2;
}
";
    let (db_j, f_j) = single_java_sealed(java_src);
    let root_j = full_root(db_j.db(), f_j);
    let first_name = |root: &vlie_parse_queries::SyntaxNode, kind: SyntaxKind| {
        let node = root.descendants().find(|n| n.kind() == kind).expect("node");
        header_name(&node).map(|t| t.text().to_owned())
    };
    for (kind, expected) in [
        (SyntaxKind::CLASS_DECL, "Outer"),
        (SyntaxKind::INTERFACE_DECL, "Api"),
        (SyntaxKind::ENUM_DECL, "Color"),
        (SyntaxKind::RECORD_DECL, "Point"),
        (SyntaxKind::ANNOTATION_DECL, "Tag"),
        (SyntaxKind::METHOD_DECL, "value"),
        (SyntaxKind::CONSTRUCTOR_DECL, "Outer"),
        (SyntaxKind::RECORD_COMPONENT, "x"),
    ] {
        assert_eq!(
            first_name(&root_j, kind).as_deref(),
            Some(expected),
            "{kind:?}"
        );
    }
    let pick_node = root_j
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::METHOD_DECL)
        .nth(1)
        .expect("pick method");
    assert_eq!(
        header_name(&pick_node)
            .map(|t| t.text().to_owned())
            .as_deref(),
        Some("pick")
    );
    let declarator_names: Vec<String> = root_j
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::DECLARATOR)
        .filter_map(|n| Some(header_name(&n)?.text().to_owned()))
        .collect();
    assert_eq!(declarator_names, ["first", "second"]);

    let kt_src = "\
class Implicit(val prop: Int) {
    companion object { }
    fun <T> String.ext(v: T) {}
    val <T> String.extProp: Int get() = 1
    fun `when`() {}
    constructor() : this(0)
}
class Explicit constructor(var mutable: Int) {
    companion object Named { }
}
object Solo
typealias Alias = Implicit
";
    let (db_k, f_k) = single_kotlin_sealed(kt_src);
    let root_k = full_root(db_k.db(), f_k);

    let names_of_kind = |kind: SyntaxKind| -> Vec<Option<String>> {
        root_k
            .descendants()
            .filter(|n| n.kind() == kind)
            .map(|n| header_name(&n).map(|t| t.text().to_owned()))
            .collect()
    };
    assert_eq!(
        names_of_kind(SyntaxKind::KT_FUN_DECL),
        [Some("ext".to_owned()), Some("`when`".to_owned())]
    );
    assert_eq!(
        names_of_kind(SyntaxKind::KT_PROPERTY_DECL),
        [Some("extProp".to_owned())]
    );
    assert_eq!(
        names_of_kind(SyntaxKind::KT_OBJECT_DECL),
        [None, Some("Named".to_owned()), Some("Solo".to_owned())]
    );
    assert_eq!(
        names_of_kind(SyntaxKind::KT_PRIMARY_CONSTRUCTOR),
        [None, Some("constructor".to_owned())]
    );
    assert_eq!(
        first_name(&root_k, SyntaxKind::KT_SECONDARY_CONSTRUCTOR).as_deref(),
        Some("constructor")
    );
    assert_eq!(
        first_name(&root_k, SyntaxKind::KT_TYPEALIAS_DECL).as_deref(),
        Some("Alias")
    );
    assert_eq!(
        first_name(&root_k, SyntaxKind::KT_CLASS_PARAM).as_deref(),
        Some("prop")
    );
}

#[test]
fn type_name_and_source_type_handle_nesting_companions_and_backticks() {
    let java_src = "package a.b;\nclass Outer { interface Inner { enum Deep { X } } }\n";
    let (db_j, f_j) = single_java_sealed(java_src);
    let root_j = full_root(db_j.db(), f_j);

    let deep = root_j
        .descendants()
        .find(|n| n.kind() == SyntaxKind::ENUM_DECL)
        .expect("Deep enum");
    assert_eq!(type_name(&deep).as_deref(), Some("Deep"));
    let deep_tid = source_type(db_j.db(), f_j, &deep).expect("Deep TypeId");
    assert_eq!(deep_tid.fqn(db_j.db()).display(), "a.b.Outer.Inner.Deep");
    assert_eq!(
        deep_tid.origin(db_j.db()),
        DeclOrigin::Source(f_j.file_id(db_j.db()))
    );

    let body = root_j
        .descendants()
        .find(|n| n.kind() == SyntaxKind::CLASS_BODY)
        .expect("CLASS_BODY");
    assert_eq!(type_name(&body), None);

    let kt_src = "\
package k.`in`
class `Outer` {
    companion object { class Inner }
    class Other { companion object Factory }
}
";
    let (db_k, f_k) = single_kotlin_sealed(kt_src);
    let root_k = full_root(db_k.db(), f_k);

    let objects: Vec<_> = root_k
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::KT_OBJECT_DECL)
        .collect();
    assert_eq!(objects.len(), 2);
    assert_eq!(type_name(&objects[0]).as_deref(), Some("Companion"));
    assert_eq!(type_name(&objects[1]).as_deref(), Some("Factory"));

    let inner = root_k
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::KT_CLASS_DECL)
        .find(|n| type_name(n).as_deref() == Some("Inner"))
        .expect("Inner class");
    assert_eq!(
        source_type(db_k.db(), f_k, &inner)
            .expect("Inner")
            .fqn(db_k.db())
            .display(),
        "k.in.Outer.Companion.Inner"
    );
    assert_eq!(
        source_type(db_k.db(), f_k, &objects[1])
            .expect("Factory")
            .fqn(db_k.db())
            .display(),
        "k.in.Outer.Other.Factory"
    );
}

#[test]
fn declaration_named_declared_here_and_declared_at_cover_java_declarations() {
    let source = "\
package p;
class Box {
    int first = 1, second = 2;
    Box(int seed) {}
    int compute(int arg) { int local = arg; return local; }
    enum Color { RED }
    record Point(int x, int y) {}
    @interface Tag { String key(); }
}
";
    let (db, file) = single_java_sealed(source);
    let db = db.db();

    let (loc_first, node_first) =
        declaration_named(db, file, &token_at_needle(db, file, source, "first")).expect("first");
    let (loc_second, node_second) =
        declaration_named(db, file, &token_at_needle(db, file, source, "second")).expect("second");
    assert_eq!(node_first.kind(), SyntaxKind::FIELD_DECL);
    assert_eq!(node_first.text_range(), node_second.text_range());
    assert_eq!(loc_second.ast_id.0, loc_first.ast_id.0 + 1);

    let sym_first =
        declared_here(db, file, &token_at_needle(db, file, source, "first")).expect("1st");
    let sym_second =
        declared_here(db, file, &token_at_needle(db, file, source, "second")).expect("2nd");
    assert!(matches!(sym_first, DefKind::Field(_)));
    assert!(matches!(sym_second, DefKind::Field(_)));
    assert!(sym_first != sym_second);
    assert!(declared_at(db, file, &loc_first, &node_first) == Some(sym_first));
    assert!(declared_at(db, file, &loc_second, &node_second) == Some(sym_second));

    let bogus = SourceLocation {
        file: loc_first.file,
        ast_id: FileAstId(9999),
    };
    assert!(declared_at(db, file, &bogus, &node_first).is_none());

    let root = full_root(db, file);
    let ctor_tok = token_at_offset(&root, nth_offset(source, "Box", 1));
    assert!(matches!(
        declared_here(db, file, &token_at_needle(db, file, source, "Box")),
        Some(DefKind::Type(_))
    ));
    assert!(matches!(
        declared_here(db, file, &ctor_tok),
        Some(DefKind::Constructor(_))
    ));
    assert!(matches!(
        declared_here(db, file, &token_at_needle(db, file, source, "compute")),
        Some(DefKind::Function(_))
    ));
    assert!(matches!(
        declared_here(db, file, &token_at_needle(db, file, source, "RED")),
        Some(DefKind::Field(_))
    ));
    assert!(matches!(
        declared_here(db, file, &token_at_needle(db, file, source, "x,")),
        Some(DefKind::Field(_))
    ));
    assert!(matches!(
        declared_here(db, file, &token_at_needle(db, file, source, "key")),
        Some(DefKind::Function(_))
    ));

    assert!(declaration_named(db, file, &token_at_needle(db, file, source, "arg")).is_none());
    assert!(declared_here(db, file, &token_at_needle(db, file, source, "local")).is_none());
    assert!(declaration_named(db, file, &token_at_needle(db, file, source, "String")).is_none());
}

#[test]
fn declared_here_covers_kotlin_types_members_facades_properties_and_aliases() {
    let source = "\
package k
class Host(val propParam: Int, plainParam: Int) {
    val memberProp: Int = 1
    fun memberFun() = memberProp
    companion object Named { fun create() = Host(1, 2) }
    typealias NestedAlias = Host
}
object Solo
typealias TopAlias = Host
fun topFun() = 1
val topProp = 2
";
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();

    assert!(matches!(
        declared_here(db, file, &token_at_needle(db, file, source, "Host")),
        Some(DefKind::Type(_))
    ));
    assert!(matches!(
        declared_here(db, file, &token_at_needle(db, file, source, "propParam")),
        Some(DefKind::Property(_))
    ));
    assert!(declared_here(db, file, &token_at_needle(db, file, source, "plainParam")).is_none());
    assert!(matches!(
        declared_here(db, file, &token_at_needle(db, file, source, "memberProp")),
        Some(DefKind::Property(_))
    ));
    assert!(matches!(
        declared_here(db, file, &token_at_needle(db, file, source, "memberFun")),
        Some(DefKind::Function(_))
    ));
    assert!(matches!(
        declared_here(db, file, &token_at_needle(db, file, source, "Named")),
        Some(DefKind::Type(_))
    ));
    assert!(matches!(
        declared_here(db, file, &token_at_needle(db, file, source, "create")),
        Some(DefKind::Function(_))
    ));
    assert!(matches!(
        declared_here(db, file, &token_at_needle(db, file, source, "NestedAlias")),
        Some(DefKind::TypeAlias(_))
    ));
    assert!(matches!(
        declared_here(db, file, &token_at_needle(db, file, source, "Solo")),
        Some(DefKind::Type(_))
    ));
    assert!(matches!(
        declared_here(db, file, &token_at_needle(db, file, source, "TopAlias")),
        Some(DefKind::TypeAlias(_))
    ));
    assert!(matches!(
        declared_here(db, file, &token_at_needle(db, file, source, "topFun")),
        Some(DefKind::Function(_))
    ));
    assert!(matches!(
        declared_here(db, file, &token_at_needle(db, file, source, "topProp")),
        Some(DefKind::Property(_))
    ));
}

#[test]
fn view_of_symbol_view_and_type_decl_distinguish_jvm_projection_from_declared_view() {
    let kt_src = "class Counter(var count: Int)\n";
    let java_src = "class Reader { int read(Counter c) { return c.getCount(); } }\n";

    let mut db = TestDb::new();
    let (kt_file, _) = db.add_kotlin(kt_src);
    let (java_file, _) = db.add_java(java_src);
    db.seal_workspace();
    let db = db.db();

    let java_view = view_of(db, java_file);
    let java_sym_view = symbol_view(db, java_file);
    assert_eq!(java_view.source_view(), SourceView::Jvm);
    assert_eq!(java_sym_view.source_view(), SourceView::Declared);
    assert_eq!(view_of(db, kt_file).source_view(), SourceView::Declared);
    assert_eq!(symbol_view(db, kt_file).source_view(), SourceView::Declared);

    let kt_root = full_root(db, kt_file);
    let kt_class = kt_root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::KT_CLASS_DECL)
        .expect("Counter");
    let counter_tid = source_type(db, kt_file, &kt_class).expect("Counter TypeId");

    let jvm_decl = type_decl(db, java_view, counter_tid);
    let jvm_members = jvm_decl.members(db);
    let jvm_names: Vec<&str> = jvm_members.iter().map(|m| m.name.as_str()).collect();
    assert!(jvm_names.contains(&"getCount") && jvm_names.contains(&"setCount"));

    let declared_decl = type_decl(db, java_sym_view, counter_tid);
    let declared_members = declared_decl.members(db);
    let declared_prop = declared_members
        .iter()
        .find(|m| m.name.as_str() == "count")
        .expect("declared count property");
    let prop_sym = DefKind::Property(MemberId::new(counter_tid, declared_prop.member_index));
    assert_eq!(
        def_name(db, java_sym_view, &prop_sym).as_deref(),
        Some("count")
    );
}
