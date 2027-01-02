// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashSet;
use vlie_analysis_semantic_context::semantic::{
    SemanticContext, anonymous_class_at, anonymous_class_position, anonymous_classes,
    decl_simple_name,
};
use vlie_hir_queries::{Expr, function_body};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{SourceFile, TestDb};
use vlie_syntax_kind::SyntaxKind;

const JAVA_LANG_STUBS: &str = "package java.lang; public class Object {} public final class String {} public interface Runnable { void run(); }";

fn java_db_with_stubs(src: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    db.add_java(JAVA_LANG_STUBS);
    let (file, _) = db.add_java(src);
    db.seal_workspace();
    (db, file)
}

fn find_nodes(root: &SyntaxNode, kind: SyntaxKind) -> Vec<SyntaxNode> {
    root.descendants().filter(|n| n.kind() == kind).collect()
}

fn find_first(root: &SyntaxNode, kind: SyntaxKind) -> SyntaxNode {
    root.descendants()
        .find(|n| n.kind() == kind)
        .unwrap_or_else(|| panic!("expected node of kind {kind:?}"))
}

fn find_decl_named(root: &SyntaxNode, kind: SyntaxKind, name: &str) -> SyntaxNode {
    root.descendants()
        .find(|n| n.kind() == kind && decl_simple_name(n).is_some_and(|s| s.as_str() == name))
        .unwrap_or_else(|| panic!("expected {kind:?} named {name}"))
}

fn find_stmt_containing(root: &SyntaxNode, kind: SyntaxKind, needle: &str) -> SyntaxNode {
    root.descendants()
        .find(|n| n.kind() == kind && n.text().to_string().contains(needle))
        .unwrap_or_else(|| panic!("expected {kind:?} containing {needle:?}"))
}

fn slice_at(src: &str, range: TextRange) -> &str {
    let start: usize = range.start().into();
    let end: usize = range.end().into();
    &src[start..end]
}

#[test]
fn anonymous_creations_are_indexed_once_per_context() {
    let mut src = String::from(
        "enum E {\n    ONE {},\n    TWO {};\n    Object f = new Object() {};\n    void m() {\n",
    );
    for i in 0..64 {
        src.push_str(&format!("        Object o{i} = new Object() {{}};\n"));
    }
    src.push_str("    }\n}\n");
    let (db, file) = java_db_with_stubs(&src);
    let cx = SemanticContext::new(db.db(), file);
    let first = anonymous_classes(&cx);
    let second = anonymous_classes(&cx);
    assert!(std::ptr::eq(first.as_ptr(), second.as_ptr()));
    assert_eq!(first.len(), 67);
    let mut seen_ids = FxHashSet::default();
    let mut seen_ranges = FxHashSet::default();
    let mut enum_constant_count = 0usize;
    let mut new_expr_count = 0usize;
    for anonymous in first {
        assert!(seen_ids.insert(anonymous.class));
        assert!(seen_ranges.insert(anonymous.at));
        let found = anonymous_class_at(&cx, anonymous.at)
            .expect("indexed anonymous class must be found by its diagnostic range");
        assert!(std::ptr::eq(found, anonymous));
        match anonymous.declaration.kind() {
            SyntaxKind::ENUM_CONSTANT => {
                enum_constant_count += 1;
                let text = slice_at(&src, anonymous.at).trim();
                assert!(
                    text == "ONE" || text == "TWO",
                    "unexpected enum name: {text}"
                );
                assert_eq!(anonymous.base_name.as_str(), "E");
            }
            SyntaxKind::NEW_EXPR => {
                new_expr_count += 1;
                assert_eq!(slice_at(&src, anonymous.at), "{");
                assert_eq!(anonymous.base_name.as_str(), "Object");
                let expr = found
                    .creation
                    .expect("new Object() {} creation must record ExprId");
                let body = function_body(db.db(), found.declaring);
                assert!(matches!(
                    &body.body.exprs[expr],
                    Expr::NewAnonymous { anonymous_type_id, .. }
                        if *anonymous_type_id == found.class
                ));
            }
            other => panic!("unexpected anonymous declaration kind {other:?}"),
        }
        if let Some(expr) = found.creation {
            let body = function_body(db.db(), found.declaring);
            assert!(matches!(
                &body.body.exprs[expr],
                Expr::NewAnonymous { anonymous_type_id, .. }
                    if *anonymous_type_id == found.class
            ));
        }
    }
    assert_eq!(enum_constant_count, 2);
    assert_eq!(new_expr_count, 65);
}

#[test]
fn anonymous_class_position_covers_new_expr_enum_constant_and_non_anonymous_nodes() {
    let src = r#"
class Base { Base(int x) {} }
enum Color {
    /** doc */ RED { void paint() {} },
    GREEN(7) { void paint() {} },
    BLUE;
    Color() {} Color(int v) {}
}
class Sample {
    void m() {
        Base plain = new Base(1);
        Base anon = new Base(2) /* comment */ { int k = 1; };
        int lit = 42;
    }
}
"#;
    let (db, file) = java_db_with_stubs(src);
    let cx = SemanticContext::new(db.db(), file);
    let root = cx.cst_root();
    let new_exprs = find_nodes(&root, SyntaxKind::NEW_EXPR);
    assert_eq!(new_exprs.len(), 2);
    let plain = new_exprs
        .iter()
        .find(|n| n.text().to_string().contains("new Base(1)"))
        .expect("plain new expression");
    let anon = new_exprs
        .iter()
        .find(|n| n.text().to_string().contains("new Base(2)"))
        .expect("anonymous new expression");
    assert_eq!(anonymous_class_position(plain), None);
    let anon_pos = anonymous_class_position(anon).expect("anonymous new expr has L_BRACE range");
    assert_eq!(slice_at(src, anon_pos), "{");
    assert!(anon.text_range().contains_range(anon_pos));
    let enum_constants = find_nodes(&root, SyntaxKind::ENUM_CONSTANT);
    assert_eq!(enum_constants.len(), 3);
    for (constant, expected_name) in enum_constants.iter().zip(["RED", "GREEN", "BLUE"]) {
        let pos = anonymous_class_position(constant)
            .expect("enum constant position resolves to its NAME/IDENT");
        assert!(constant.text_range().contains_range(pos));
        let text = slice_at(src, pos);
        assert!(
            text.trim_end().ends_with(expected_name),
            "expected {expected_name} in {text:?}"
        );
    }
    assert_eq!(anonymous_class_position(&root), None);
    let class_decl = find_first(&root, SyntaxKind::CLASS_DECL);
    let class_brace =
        anonymous_class_position(&class_decl).expect("CLASS_DECL has CLASS_BODY L_BRACE");
    assert_eq!(slice_at(src, class_brace), "{");
    assert_eq!(
        anonymous_class_position(&find_first(&root, SyntaxKind::METHOD_DECL)),
        None
    );
    assert_eq!(
        anonymous_class_position(&find_first(&root, SyntaxKind::BLOCK)),
        None
    );
    assert_eq!(
        anonymous_class_position(&find_first(&root, SyntaxKind::LITERAL_EXPR)),
        None
    );
}

#[test]
fn anonymous_class_position_returns_none_for_malformed_new_and_missing_body() {
    let broken_src =
        "class Broken { void m() { Object a = new Foo(; Object b = new; Object c = new Bar() } }";
    let (db, file) = java_db_with_stubs(broken_src);
    let cx = SemanticContext::new(db.db(), file);
    let root = cx.cst_root();
    for node in find_nodes(&root, SyntaxKind::NEW_EXPR) {
        assert_eq!(
            anonymous_class_position(&node),
            None,
            "malformed new without CLASS_BODY must return None: {}",
            node.text()
        );
    }
    assert!(anonymous_classes(&cx).is_empty());
}

#[test]
fn anonymous_class_fields_and_base_name_shapes() {
    let pkg_src = "package lib; public class Outer { public static class Base {} } public class Box<T> {} public @interface Tag {}";
    let main_src = r#"
import lib.Box;
import lib.Tag;
class Usage {
    void test() {
        Runnable a = new Runnable() { public void run() {} };
        lib.Outer.Base b = new lib.Outer.Base() {};
        Box<String> c = new Box<String>() {};
        Box<String> d = new Box<>() {};
        lib.Outer.Base e = new @Tag lib.Outer.Base() {};
        Object f = new UnresolvedBase() {};
    }
}
"#;
    let mut db = TestDb::new();
    db.add_java(JAVA_LANG_STUBS);
    db.add_java(pkg_src);
    let (file, _) = db.add_java(main_src);
    db.seal_workspace();
    let cx = SemanticContext::new(db.db(), file);
    let all = anonymous_classes(&cx);
    assert_eq!(all.len(), 6);
    let names: Vec<&str> = all.iter().map(|a| a.base_name.as_str()).collect();
    assert_eq!(
        names,
        vec!["Runnable", "Base", "Box", "Box", "Base", "UnresolvedBase"]
    );
    let mut ids = FxHashSet::default();
    for entry in all {
        assert!(ids.insert(entry.class));
        assert_eq!(entry.declaration.kind(), SyntaxKind::NEW_EXPR);
        assert_eq!(slice_at(main_src, entry.at), "{");
        assert_eq!(anonymous_class_position(&entry.declaration), Some(entry.at));
        let expr = entry.creation.expect("new expression must record ExprId");
        let body = function_body(db.db(), entry.declaring);
        assert!(matches!(
            &body.body.exprs[expr],
            Expr::NewAnonymous { anonymous_type_id, .. }
                if *anonymous_type_id == entry.class
        ));
    }
}

#[test]
fn anonymous_class_at_hits_and_misses_across_ranges() {
    let src = "class Lookup { Object a = new Object() { int x = 1; }; void m() { Object b = new Object() { int y = 2; }; } }";
    let (db, file) = java_db_with_stubs(src);
    let cx = SemanticContext::new(db.db(), file);
    let entries = anonymous_classes(&cx);
    assert_eq!(entries.len(), 2);
    for entry in entries {
        let hit = anonymous_class_at(&cx, entry.at).expect("exact range must hit");
        assert!(std::ptr::eq(hit, entry));
        assert!(anonymous_class_at(&cx, TextRange::empty(entry.at.start())).is_none());
        let shifted = TextRange::new(
            entry.at.start() + TextSize::from(1),
            entry.at.end() + TextSize::from(1),
        );
        assert!(anonymous_class_at(&cx, shifted).is_none());
        let widened = TextRange::new(entry.at.start(), entry.at.end() + TextSize::from(1));
        assert!(anonymous_class_at(&cx, widened).is_none());
        assert!(anonymous_class_at(&cx, entry.declaration.text_range()).is_none());
        let class_body = entry
            .declaration
            .children()
            .find(|c| c.kind() == SyntaxKind::CLASS_BODY)
            .expect("CLASS_BODY child");
        assert!(anonymous_class_at(&cx, class_body.text_range()).is_none());
    }
    assert!(
        anonymous_class_at(&cx, TextRange::new(TextSize::from(0), TextSize::from(1))).is_none()
    );
    assert!(
        anonymous_class_at(
            &cx,
            TextRange::new(TextSize::from(9999), TextSize::from(10000))
        )
        .is_none()
    );
}

#[test]
fn anonymous_classes_across_all_java_body_containers() {
    let src = r#"
class Base {}
class AllContainers {
    Base instanceField = new Base() { int f = 1; };
    static Base staticField = new Base() { int sf = 2; };
    { Base inInstanceInit = new Base() { int ii = 3; }; }
    static { Base inStaticInit = new Base() { int si = 4; }; }
    AllContainers() { Base inCtor = new Base() { int c = 5; }; }
    void method() {
        Base inMethod = new Base() { int m = 6; };
        Runnable r = () -> { Base inLambda = new Base() { int l = 7; }; };
        class LocalHolder {
            void localMethod() { Base inLocalMethod = new Base() { int lm = 8; }; }
        }
    }
}
"#;
    let (db, file) = java_db_with_stubs(src);
    let cx = SemanticContext::new(db.db(), file);
    let entries = anonymous_classes(&cx);
    assert_eq!(entries.len(), 8);
    let mut distinct_classes = FxHashSet::default();
    let mut distinct_positions = FxHashSet::default();
    let mut distinct_bodies = FxHashSet::default();
    for entry in entries {
        assert_eq!(entry.base_name.as_str(), "Base");
        assert!(distinct_classes.insert(entry.class));
        assert!(distinct_positions.insert(entry.at));
        distinct_bodies.insert(entry.declaring);
        let looked_up = anonymous_class_at(&cx, entry.at).expect("lookup by brace");
        assert!(std::ptr::eq(looked_up, entry));
        let expr = entry
            .creation
            .expect("new Base() {} records creation ExprId");
        let body = function_body(db.db(), entry.declaring);
        assert!(matches!(
            &body.body.exprs[expr],
            Expr::NewAnonymous { anonymous_type_id, .. }
                if *anonymous_type_id == entry.class
        ));
    }
    assert!(distinct_bodies.len() >= 7);
    for marker in [
        "int f = 1",
        "int sf = 2",
        "int ii = 3",
        "int si = 4",
        "int c = 5",
        "int m = 6",
        "int l = 7",
        "int lm = 8",
    ] {
        assert!(
            entries
                .iter()
                .any(|e| e.declaration.text().to_string().contains(marker)),
            "missing anonymous class containing {marker}"
        );
    }
}

#[test]
fn nested_anonymous_classes_inside_anonymous_local_and_expression_positions() {
    let src = r#"
class LayerA {} class LayerB {} class LayerC {} class LayerD {}
class DeepNesting {
    void accept(Object x) {}
    Object build(boolean flag) {
        LayerA outer = new LayerA() {
            LayerB fieldInAnon = new LayerB() {
                void step() {
                    LayerC deep = new LayerC() { int leaf = 99; };
                }
            };
        };
        class LocalWithField { LayerD fieldInLocal = new LayerD() {}; }
        Object[] arr = { new Object() { int inArr = 1; } };
        accept(flag ? new Object() { int inThen = 2; } : new Object() { int inElse = 3; });
        return new Runnable() { public void run() {} };
    }
}
"#;
    let (db, file) = java_db_with_stubs(src);
    let cx = SemanticContext::new(db.db(), file);
    let entries = anonymous_classes(&cx);
    assert_eq!(entries.len(), 8);
    let a = entries
        .iter()
        .find(|e| e.base_name == "LayerA")
        .expect("LayerA");
    let b = entries
        .iter()
        .find(|e| e.base_name == "LayerB")
        .expect("LayerB");
    let c = entries
        .iter()
        .find(|e| e.base_name == "LayerC")
        .expect("LayerC");
    let d = entries
        .iter()
        .find(|e| e.base_name == "LayerD")
        .expect("LayerD");
    assert!(
        a.declaration
            .text_range()
            .contains_range(b.declaration.text_range())
    );
    assert!(
        b.declaration
            .text_range()
            .contains_range(c.declaration.text_range())
    );
    assert!(
        !a.declaration
            .text_range()
            .contains_range(d.declaration.text_range())
    );
    assert_ne!(a.declaring, b.declaring);
    assert_ne!(b.declaring, c.declaring);
    let mut tids = FxHashSet::default();
    for entry in entries {
        assert!(tids.insert(entry.class));
        assert!(std::ptr::eq(
            anonymous_class_at(&cx, entry.at).expect("lookup nested anonymous"),
            entry
        ));
    }
    assert_eq!(
        entries.iter().filter(|e| e.base_name == "Object").count(),
        3
    );
    assert_eq!(
        entries.iter().filter(|e| e.base_name == "Runnable").count(),
        1
    );
}

#[test]
fn anonymous_classes_on_empty_plain_java_and_kotlin_files() {
    let (db_empty, file_empty) = java_db_with_stubs("");
    assert!(anonymous_classes(&SemanticContext::new(db_empty.db(), file_empty)).is_empty());
    let plain_java = "enum PlainEnum { A, B, C; } class Plain { Object f = new Object(); void m() { Object x = new Object(); Plain p = new Plain(); } }";
    let (db_plain, file_plain) = java_db_with_stubs(plain_java);
    assert!(anonymous_classes(&SemanticContext::new(db_plain.db(), file_plain)).is_empty());
    let kt_src = r#"
open class Base
enum class KtEnum { ONE { fun run() {} }, TWO; }
class KtSample {
    val obj = object : Base() { fun hello() = 1 }
    fun f() { val inner = object : Base() {} }
}
"#;
    let mut db_kt = TestDb::new();
    let (kt_file, _) = db_kt.add_kotlin(kt_src);
    let (kt_empty_file, _) = db_kt.add_kotlin("");
    db_kt.seal_workspace();
    assert!(anonymous_classes(&SemanticContext::new(db_kt.db(), kt_file)).is_empty());
    assert!(anonymous_classes(&SemanticContext::new(db_kt.db(), kt_empty_file)).is_empty());
}

#[test]
fn anonymous_classes_and_body_sites_update_after_incremental_text_edit() {
    let initial = r#"
class EditCase {
    void m() {
        class FirstLocal {}
        int x = 1;
        Object first = new Object() { int a = 1; };
    }
}
"#;
    let updated = r#"
class EditCase {
    Object fieldAnon = new Object() { int b = 2; };
    void m() {
        class RenamedLocal {}
        class SecondLocal {}
        int y = 2;
        Runnable r = new Runnable() { public void run() {} };
        Object second = new Object() { int c = 3; };
    }
}
"#;
    let (mut db, file) = java_db_with_stubs(initial);
    let (old_at, old_local_range) = {
        let cx = SemanticContext::new(db.db(), file);
        let list = anonymous_classes(&cx);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].base_name.as_str(), "Object");
        let root = cx.cst_root();
        let local = find_decl_named(&root, SyntaxKind::CLASS_DECL, "FirstLocal");
        assert!(
            cx.body_sites()
                .classes
                .contains_key(&(local.text_range(), local.kind()))
        );
        (list[0].at, local.text_range())
    };
    db.set_file_text(file, updated);
    let cx2 = SemanticContext::new(db.db(), file);
    let list2 = anonymous_classes(&cx2);
    assert_eq!(list2.len(), 3);
    assert!(anonymous_class_at(&cx2, old_at).is_none());
    let mut base_names: Vec<&str> = list2.iter().map(|e| e.base_name.as_str()).collect();
    base_names.sort_unstable();
    assert_eq!(base_names, vec!["Object", "Object", "Runnable"]);
    for entry in list2 {
        assert!(std::ptr::eq(
            anonymous_class_at(&cx2, entry.at).expect("updated entry"),
            entry
        ));
    }
    let root2 = cx2.cst_root();
    let sites2 = cx2.body_sites();
    assert!(
        !sites2
            .classes
            .contains_key(&(old_local_range, SyntaxKind::CLASS_DECL))
    );
    let renamed = find_decl_named(&root2, SyntaxKind::CLASS_DECL, "RenamedLocal");
    let second_local = find_decl_named(&root2, SyntaxKind::CLASS_DECL, "SecondLocal");
    assert!(
        sites2
            .classes
            .contains_key(&(renamed.text_range(), renamed.kind()))
    );
    assert!(
        sites2
            .classes
            .contains_key(&(second_local.text_range(), second_local.kind()))
    );
    let stmt_y = find_stmt_containing(&root2, SyntaxKind::DECLARATOR, "y = 2");
    assert!(
        sites2
            .statements
            .contains_key(&(stmt_y.text_range(), stmt_y.kind()))
    );
}

#[test]
fn body_sites_indexes_local_classes_across_containers_and_nesting() {
    let src = r#"
class TopLevel {
    static class MemberNested {}
    Runnable fieldHolder = () -> { class LocalInFieldLambda {} };
    { class LocalInInstanceInit {} }
    static { class LocalInStaticInit {} }
    TopLevel() { class LocalInCtor {} }
    void work(boolean flag) {
        class LocalInMethod {
            void inner() { class LocalInsideLocal {} }
        }
        if (flag) { class LocalInIfBlock {} }
        for (int i = 0; i < 1; i++) { class LocalInForBlock {} }
        try { class LocalInTryBlock {} } finally { class LocalInFinallyBlock {} }
        interface LocalIface {}
        enum LocalEnum { A }
        record LocalRecord(int v) {}
    }
}
"#;
    let (db, file) = java_db_with_stubs(src);
    let cx = SemanticContext::new(db.db(), file);
    let sites_first = cx.body_sites();
    let sites_second = cx.body_sites();
    assert!(std::ptr::eq(sites_first, sites_second));
    let root = cx.cst_root();
    let top = find_decl_named(&root, SyntaxKind::CLASS_DECL, "TopLevel");
    let member = find_decl_named(&root, SyntaxKind::CLASS_DECL, "MemberNested");
    assert!(
        !sites_first
            .classes
            .contains_key(&(top.text_range(), top.kind()))
    );
    assert!(
        !sites_first
            .classes
            .contains_key(&(member.text_range(), member.kind()))
    );
    let local_classes = [
        ("LocalInFieldLambda", SyntaxKind::CLASS_DECL),
        ("LocalInInstanceInit", SyntaxKind::CLASS_DECL),
        ("LocalInStaticInit", SyntaxKind::CLASS_DECL),
        ("LocalInCtor", SyntaxKind::CLASS_DECL),
        ("LocalInMethod", SyntaxKind::CLASS_DECL),
        ("LocalInsideLocal", SyntaxKind::CLASS_DECL),
        ("LocalInIfBlock", SyntaxKind::CLASS_DECL),
        ("LocalInForBlock", SyntaxKind::CLASS_DECL),
        ("LocalInTryBlock", SyntaxKind::CLASS_DECL),
        ("LocalInFinallyBlock", SyntaxKind::CLASS_DECL),
        ("LocalIface", SyntaxKind::INTERFACE_DECL),
        ("LocalEnum", SyntaxKind::ENUM_DECL),
        ("LocalRecord", SyntaxKind::RECORD_DECL),
    ];
    let mut seen_tids = FxHashSet::default();
    for (name, kind) in local_classes {
        let decl = find_decl_named(&root, kind, name);
        let tid = sites_first
            .classes
            .get(&(decl.text_range(), decl.kind()))
            .copied()
            .unwrap_or_else(|| panic!("expected body_sites.classes entry for {name}"));
        assert!(seen_tids.insert(tid), "expected distinct TypeId for {name}");
    }
    assert_eq!(sites_first.classes.len(), local_classes.len());
}

#[test]
fn body_sites_statements_maps_statements_to_function_loc_and_scope_idx() {
    let src = r#"
class StmtMap {
    int fieldVal = 1;
    StmtMap(int init) { int ctorLocal = init; }
    int compute(boolean cond) {
        int outerVar = 1;
        if (cond) {
            int thenVar = 2;
            outerVar = thenVar;
        } else {
            int elseVar = 3;
            outerVar = elseVar;
        }
        for (int i = 0; i < 3; i++) { outerVar = outerVar + i; }
        while (outerVar > 10) { outerVar = outerVar - 1; }
        try {
            int tryVar = 4;
            outerVar = tryVar;
        } catch (Object ex) {
            int catchVar = 5;
            outerVar = catchVar;
        }
        class LocalHelper {
            int helperMethod() {
                int helperVar = 6;
                return helperVar;
            }
        }
        return outerVar;
    }
    void sibling() { int siblingVar = 9; }
}
"#;
    let (db, file) = java_db_with_stubs(src);
    let cx = SemanticContext::new(db.db(), file);
    let sites = cx.body_sites();
    let root = cx.cst_root();
    assert!(!sites.statements.is_empty());
    let cls = find_decl_named(&root, SyntaxKind::CLASS_DECL, "StmtMap");
    let method = find_decl_named(&root, SyntaxKind::METHOD_DECL, "compute");
    let field = find_first(&root, SyntaxKind::FIELD_DECL);
    assert!(
        !sites
            .statements
            .contains_key(&(cls.text_range(), cls.kind()))
    );
    assert!(
        !sites
            .statements
            .contains_key(&(method.text_range(), method.kind()))
    );
    assert!(
        !sites
            .statements
            .contains_key(&(field.text_range(), field.kind()))
    );
    let lookup = |kind: SyntaxKind, needle: &str| {
        let node = find_stmt_containing(&root, kind, needle);
        sites
            .statements
            .get(&(node.text_range(), node.kind()))
            .copied()
            .unwrap_or_else(|| panic!("missing statement site for {kind:?}: {needle}"))
    };
    let (ctor_fn, ctor_scope) = lookup(SyntaxKind::DECLARATOR, "ctorLocal");
    let (compute_fn, outer_scope) = lookup(SyntaxKind::DECLARATOR, "outerVar");
    let (then_fn, then_scope) = lookup(SyntaxKind::DECLARATOR, "thenVar");
    let (else_fn, else_scope) = lookup(SyntaxKind::DECLARATOR, "elseVar");
    let (try_fn, try_scope) = lookup(SyntaxKind::DECLARATOR, "tryVar");
    let (catch_fn, catch_scope) = lookup(SyntaxKind::DECLARATOR, "catchVar");
    let (helper_fn, helper_scope) = lookup(SyntaxKind::DECLARATOR, "helperVar");
    let (sibling_fn, sibling_scope) = lookup(SyntaxKind::DECLARATOR, "siblingVar");
    let (ret_outer_fn, ret_outer_scope) = lookup(SyntaxKind::RETURN_STMT, "return outerVar");
    let (ret_helper_fn, ret_helper_scope) = lookup(SyntaxKind::RETURN_STMT, "return helperVar");
    let (if_fn, if_scope) = lookup(SyntaxKind::IF_STMT, "if (cond)");
    let (for_fn, for_scope) = lookup(SyntaxKind::FOR_STMT, "for (int i");
    let (while_fn, while_scope) = lookup(SyntaxKind::WHILE_STMT, "while (outerVar");
    let (try_stmt_fn, try_stmt_scope) = lookup(SyntaxKind::TRY_STMT, "try {");
    assert_ne!(ctor_fn, compute_fn);
    assert_ne!(compute_fn, sibling_fn);
    assert_ne!(compute_fn, helper_fn);
    assert_ne!(ctor_fn, sibling_fn);
    for func in [
        then_fn,
        else_fn,
        try_fn,
        catch_fn,
        ret_outer_fn,
        if_fn,
        for_fn,
        while_fn,
        try_stmt_fn,
    ] {
        assert_eq!(func, compute_fn);
    }
    assert_eq!(ret_helper_fn, helper_fn);
    for scope in [
        ret_outer_scope,
        if_scope,
        for_scope,
        while_scope,
        try_stmt_scope,
    ] {
        assert_eq!(scope, outer_scope);
    }
    assert_eq!(ret_helper_scope, helper_scope);
    assert_ne!(then_scope, outer_scope);
    assert_ne!(else_scope, outer_scope);
    assert_ne!(then_scope, else_scope);
    assert_ne!(try_scope, outer_scope);
    assert_ne!(catch_scope, try_scope);
    let compute_body = function_body(db.db(), compute_fn);
    assert!(compute_body.scopes.encloses(outer_scope, then_scope));
    assert!(compute_body.scopes.encloses(outer_scope, else_scope));
    assert!(compute_body.scopes.encloses(outer_scope, try_scope));
    assert!(compute_body.scopes.encloses(outer_scope, catch_scope));
    assert!(!compute_body.scopes.encloses(then_scope, else_scope));
    for (func, scope) in [
        (ctor_fn, ctor_scope),
        (sibling_fn, sibling_scope),
        (helper_fn, helper_scope),
    ] {
        let body = function_body(db.db(), func);
        assert!(body.scopes.encloses(body.scopes.root, scope));
    }
}

#[test]
fn body_sites_handles_empty_file_and_kotlin_file_gracefully() {
    let (db_empty, file_empty) = java_db_with_stubs("");
    let cx_empty = SemanticContext::new(db_empty.db(), file_empty);
    assert!(cx_empty.body_sites().classes.is_empty());
    assert!(cx_empty.body_sites().statements.is_empty());
    let mut db_kt = TestDb::new();
    let (kt_file, _) = db_kt.add_kotlin("fun f() { class Local; val x = 1 }");
    db_kt.seal_workspace();
    let cx_kt = SemanticContext::new(db_kt.db(), kt_file);
    assert_eq!(cx_kt.cst_root().kind(), SyntaxKind::KT_SOURCE_FILE);
    assert_eq!(cx_kt.body_sites().classes.len(), 1);
    let (kt_plain_file, _) = db_kt.add_kotlin("fun g() { val y = 2 }");
    let cx_kt_plain = SemanticContext::new(db_kt.db(), kt_plain_file);
    assert!(cx_kt_plain.body_sites().classes.is_empty());
}

#[test]
fn anonymous_enum_constants_with_mixed_bodies_and_nested_anonymous_inside_enum() {
    let src = r#"
enum Op {
    ADD {
        Object helper = new Object() { int id = 1; };
        int apply(int a, int b) {
            Runnable r = new Runnable() { public void run() {} };
            return a + b;
        }
    },
    NOP,
    SUB { int apply(int a, int b) { return a - b; } };
    int apply(int a, int b) { return 0; }
}
"#;
    let (db, file) = java_db_with_stubs(src);
    let cx = SemanticContext::new(db.db(), file);
    let entries = anonymous_classes(&cx);
    assert_eq!(entries.len(), 4);
    let enum_entries: Vec<_> = entries
        .iter()
        .filter(|e| e.declaration.kind() == SyntaxKind::ENUM_CONSTANT)
        .collect();
    let new_entries: Vec<_> = entries
        .iter()
        .filter(|e| e.declaration.kind() == SyntaxKind::NEW_EXPR)
        .collect();
    assert_eq!(enum_entries.len(), 2);
    assert_eq!(new_entries.len(), 2);
    let enum_names: FxHashSet<&str> = enum_entries
        .iter()
        .map(|e| slice_at(src, e.at).trim())
        .collect();
    assert!(enum_names.contains("ADD"));
    assert!(enum_names.contains("SUB"));
    assert!(!enum_names.contains("NOP"));
    let new_bases: FxHashSet<&str> = new_entries.iter().map(|e| e.base_name.as_str()).collect();
    assert!(new_bases.contains("Object"));
    assert!(new_bases.contains("Runnable"));
    let mut tids = FxHashSet::default();
    for entry in entries {
        assert!(tids.insert(entry.class));
        assert!(std::ptr::eq(
            anonymous_class_at(&cx, entry.at).expect("enum or nested anon lookup"),
            entry
        ));
    }
}
