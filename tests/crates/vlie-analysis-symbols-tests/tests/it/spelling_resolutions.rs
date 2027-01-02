// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_analysis_symbols::spelling` resolution helpers:
//! `naming_expr`, `expression_alias`, `resolutions`, `raw_resolutions`,
//! `declared`, `operator_resolutions`, `convention_resolutions`, and
//! `declared_in_kotlin`.

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_analysis_symbols::navigation::{declared_here, def_name, file_bodies, view_of};
use vlie_analysis_symbols::spelling::{
    convention_resolutions, declared, declared_in_kotlin, expression_alias, naming_expr,
    operator_resolutions, raw_resolutions, resolutions,
};
use vlie_declaration_index::{ClassViewKey, resolve_type_id, source_facade};
use vlie_hir_queries::{
    BodyOwner, BodyWithSourceMap, ConventionSiteKind, CstPtr, DefKind, Expr, ExprId, FunctionLoc,
    body_base_offset, function_body,
};
use vlie_inference_bodies::inference;
use vlie_parse_queries::positioning::significant_range;
use vlie_salsa::{DeclOrigin, FqName, Language, SourceFile, TestDb, TypeId};
use vlie_syntax_kind::SyntaxKind;

use crate::support::{
    db_with_fixture_jars, full_root, nth_offset, offset_of, single_java_sealed,
    single_kotlin_sealed, token_at_needle, token_at_offset,
};

struct FoundExpr<'db> {
    func: FunctionLoc<'db>,
    bwsm: Arc<BodyWithSourceMap<'db>>,
    base: TextSize,
    ptr: CstPtr,
    expr: ExprId<'db>,
}

fn find_expr<'db>(
    db: &'db TestDb,
    file: SourceFile,
    src: &str,
    needle: &str,
    kind: SyntaxKind,
) -> FoundExpr<'db> {
    find_nth_expr(db, file, src, needle, 0, kind)
}

fn find_nth_expr<'db>(
    db: &'db TestDb,
    file: SourceFile,
    src: &str,
    needle: &str,
    n: usize,
    kind: SyntaxKind,
) -> FoundExpr<'db> {
    let wanted = TextRange::at(
        nth_offset(src, needle, n),
        TextSize::from(needle.len() as u32),
    );
    let root = full_root(db.db(), file);
    for func in file_bodies(db.db(), file) {
        let bwsm = function_body(db.db(), func);
        let base = body_base_offset(db.db(), func);
        let found = bwsm
            .source_map
            .expr_sources()
            .find(|(ptr, _)| {
                ptr.kind() == kind && significant_range(&root, ptr.file_range(base)) == wanted
            })
            .map(|(ptr, &expr)| (ptr.clone(), expr));
        if let Some((ptr, expr)) = found {
            return FoundExpr {
                func,
                bwsm,
                base,
                ptr,
                expr,
            };
        }
    }
    panic!("no {kind:?} matching {needle:?} (#{n}) in:\n{src}");
}

fn find_expr_at_start<'db>(
    db: &'db TestDb,
    file: SourceFile,
    start: TextSize,
    kind: SyntaxKind,
) -> FoundExpr<'db> {
    let root = full_root(db.db(), file);
    for func in file_bodies(db.db(), file) {
        let bwsm = function_body(db.db(), func);
        let base = body_base_offset(db.db(), func);
        let found = bwsm
            .source_map
            .expr_sources()
            .find(|(ptr, _)| {
                ptr.kind() == kind
                    && significant_range(&root, ptr.file_range(base)).start() == start
            })
            .map(|(ptr, &expr)| (ptr.clone(), expr));
        if let Some((ptr, expr)) = found {
            return FoundExpr {
                func,
                bwsm,
                base,
                ptr,
                expr,
            };
        }
    }
    panic!("no {kind:?} starting at {start:?}");
}

fn declared_at<'db>(db: &'db TestDb, file: SourceFile, src: &str, needle: &str) -> DefKind<'db> {
    let tok = token_at_needle(db.db(), file, src, needle);
    declared_here(db.db(), file, &tok)
        .unwrap_or_else(|| panic!("no declaration at {needle:?} in:\n{src}"))
}

fn names_of<'db>(db: &'db TestDb, view: ClassViewKey<'db>, defs: &[DefKind<'db>]) -> Vec<String> {
    defs.iter()
        .map(|d| {
            def_name(db.db(), view.declared(), d)
                .map(|s| s.to_string())
                .unwrap_or_else(|| "<unnamed>".to_string())
        })
        .collect()
}

// ── naming_expr ──────────────────────────────────────────────────────────────

#[test]
fn naming_expr_unwraps_safe_calls_and_preserves_other_expressions() {
    let src = r#"
class Box { val size: Int = 1; fun grow(): Int = size }
fun demo(b: Box?, c: Box) {
    val a = b?.size; val d = b?.grow()
    val e = c.size; val f = c.grow(); val g = (c.size)
    var n = 1; n++; n = 2; val sum = n + 3
}
"#;
    let (db, file) = single_kotlin_sealed(src);

    let safe_prop = find_expr(&db, file, src, "b?.size", SyntaxKind::KT_SAFE_ACCESS_EXPR);
    let inner_prop = naming_expr(&safe_prop.bwsm.body, safe_prop.expr);
    assert_ne!(inner_prop, safe_prop.expr);
    assert!(matches!(
        safe_prop.bwsm.body.exprs[inner_prop],
        Expr::FieldAccess { .. }
    ));

    let safe_call = find_expr(&db, file, src, "b?.grow()", SyntaxKind::KT_CALL_EXPR);
    let inner_call = naming_expr(&safe_call.bwsm.body, safe_call.expr);
    assert_ne!(inner_call, safe_call.expr);
    assert!(matches!(
        safe_call.bwsm.body.exprs[inner_call],
        Expr::Call { .. }
    ));

    for (snippet, kind) in [
        ("c.size", SyntaxKind::KT_DOT_EXPR),
        ("c.grow()", SyntaxKind::KT_CALL_EXPR),
        ("n++", SyntaxKind::KT_POSTFIX_EXPR),
        ("n = 2", SyntaxKind::KT_ASSIGNMENT_STMT),
        ("n + 3", SyntaxKind::KT_BINARY_EXPR),
    ] {
        let found = find_expr(&db, file, src, snippet, kind);
        assert_eq!(
            naming_expr(&found.bwsm.body, found.expr),
            found.expr,
            "{snippet:?}"
        );
    }

    let paren = find_nth_expr(&db, file, src, "c.size", 1, SyntaxKind::KT_DOT_EXPR);
    assert_eq!(naming_expr(&paren.bwsm.body, paren.expr), paren.expr);
}

// ── expression_alias ─────────────────────────────────────────────────────────

#[test]
fn expression_alias_resolves_typealias_uses_and_rejects_non_aliases() {
    let lib_src = r#"
package lib
class Box { companion object { fun make(): Box = Box() } }
class Other
typealias LibBox = Box
"#;
    let use_src = r#"
package app
import lib.Box
import lib.Box as RawBox
import lib.LibBox
import lib.Other
typealias MyBox = Box
class Outer { typealias NestedBox = Box }
fun demo(other: Other) {
    val a = MyBox(); val b = MyBox.make(); val c = MyBox::class
    val d = Outer.NestedBox(); val e = LibBox()
    val f = Box(); val g = Box::class; val h = RawBox()
}
fun shadowed(MyBox: Int): Int = MyBox
"#;
    let mut db = TestDb::new();
    let (lib_file, _) = db.add_kotlin(lib_src);
    let (use_file, _) = db.add_kotlin(use_src);
    db.seal_workspace();

    let root = full_root(db.db(), use_file);
    let my_box_alias = declared_at(&db, use_file, use_src, "MyBox =");
    let nested_alias = declared_at(&db, use_file, use_src, "NestedBox =");
    let lib_alias = declared_at(&db, lib_file, lib_src, "LibBox =");
    let other_type = declared_at(&db, lib_file, lib_src, "Other");

    fn run_alias<'db>(
        db: &'db TestDb,
        use_file: SourceFile,
        root: &vlie_parse_queries::SyntaxNode,
        found: &FoundExpr<'db>,
        override_syms: Option<&[DefKind<'db>]>,
        with_node: bool,
    ) -> Option<(DefKind<'db>, vlie_parse_queries::SyntaxToken)> {
        let inf = inference(db.db(), found.func);
        let inferred = raw_resolutions(&found.bwsm.body, &inf, found.expr);
        let syms = override_syms.unwrap_or(&inferred);
        expression_alias(
            db.db(),
            use_file,
            found.func,
            &found.bwsm.body,
            syms,
            found.expr,
            || {
                with_node
                    .then(|| found.ptr.node_in_file(root, found.base))
                    .flatten()
            },
        )
    }

    let call_my = find_expr(&db, use_file, use_src, "MyBox()", SyntaxKind::KT_CALL_EXPR);
    let comp_recv = find_expr_at_start(
        &db,
        use_file,
        offset_of(use_src, "MyBox.make()"),
        SyntaxKind::KT_NAME_EXPR,
    );
    let cls_my = find_expr(
        &db,
        use_file,
        use_src,
        "MyBox::class",
        SyntaxKind::KT_CALLABLE_REF,
    );
    let call_nested = find_expr(
        &db,
        use_file,
        use_src,
        "Outer.NestedBox()",
        SyntaxKind::KT_CALL_EXPR,
    );
    let call_lib = find_expr(&db, use_file, use_src, "LibBox()", SyntaxKind::KT_CALL_EXPR);

    for (found, expected_sym, expected_tok) in [
        (&call_my, my_box_alias, "MyBox"),
        (&comp_recv, my_box_alias, "MyBox"),
        (&cls_my, my_box_alias, "MyBox"),
        (&call_nested, nested_alias, "NestedBox"),
        (&call_lib, lib_alias, "LibBox"),
    ] {
        let (sym, tok) = run_alias(&db, use_file, &root, found, None, true)
            .unwrap_or_else(|| panic!("expected expression_alias for {expected_tok:?}"));
        assert!(sym == expected_sym);
        assert_eq!(tok.text(), expected_tok);
    }

    // Mismatched class in `symbols` or missing syntax node returns `None`.
    assert!(run_alias(&db, use_file, &root, &call_my, Some(&[other_type]), true).is_none());
    assert!(run_alias(&db, use_file, &root, &call_my, None, false).is_none());

    // Direct class, import alias of a class, and shadowed local return `None`.
    for (needle, skip, kind) in [
        ("= Box()", 2u32, SyntaxKind::KT_CALL_EXPR),
        ("= Box::class", 2, SyntaxKind::KT_CALLABLE_REF),
        ("= RawBox()", 2, SyntaxKind::KT_CALL_EXPR),
    ] {
        let found = find_expr_at_start(
            &db,
            use_file,
            offset_of(use_src, needle) + TextSize::from(skip),
            kind,
        );
        assert!(
            run_alias(&db, use_file, &root, &found, None, true).is_none(),
            "expected None for {needle:?}"
        );
    }
    let shadow = find_expr_at_start(
        &db,
        use_file,
        offset_of(use_src, ": Int = MyBox") + TextSize::from(8),
        SyntaxKind::KT_NAME_EXPR,
    );
    assert!(run_alias(&db, use_file, &root, &shadow, None, true).is_none());

    // Java files always return `None`.
    let java_src = "class J { Object f() { return new J(); } }\n";
    let (jdb, jfile) = single_java_sealed(java_src);
    let jroot = full_root(jdb.db(), jfile);
    let jnew = find_expr(&jdb, jfile, java_src, "new J()", SyntaxKind::NEW_EXPR);
    let jinf = inference(jdb.db(), jnew.func);
    let jsyms = raw_resolutions(&jnew.bwsm.body, &jinf, jnew.expr);
    assert!(
        expression_alias(
            jdb.db(),
            jfile,
            jnew.func,
            &jnew.bwsm.body,
            &jsyms,
            jnew.expr,
            || { jnew.ptr.node_in_file(&jroot, jnew.base) }
        )
        .is_none()
    );
}

// ── resolutions & raw_resolutions ────────────────────────────────────────────

#[test]
fn resolutions_covers_java_calls_fields_constructors_locals_params_and_refs() {
    let src = r#"
class Outer { static class Inner { static int TAG = 1; } }
interface Action { void run(); }
class Box {
    int value;
    Box(int v) { this.value = v; }
    void compute() {}
    void demo(int param) {
        int local = param;
        Box created = new Box(local);
        int read = created.value;
        created.compute();
        Class<?> cls = Box.class;
        int tag = Outer.Inner.TAG;
        Action act = created::compute;
    }
}
"#;
    let (db, file) = single_java_sealed(src);
    let view = view_of(db.db(), file);
    let field_value = declared_at(&db, file, src, "value;");
    let method_compute = declared_at(&db, file, src, "compute()");
    let box_type = declared_at(&db, file, src, "Box {");
    let ctor_tok = token_at_offset(&full_root(db.db(), file), offset_of(src, "Box(int v)"));
    let box_ctor = declared_here(db.db(), file, &ctor_tok).expect("Box constructor");

    let check = |snippet: &str, n: usize, kind: SyntaxKind| -> Vec<DefKind<'_>> {
        let found = find_nth_expr(&db, file, src, snippet, n, kind);
        let inf = inference(db.db(), found.func);
        resolutions(db.db(), view, &found.bwsm.body, &inf, found.expr)
    };

    let param_res = check("param", 1, SyntaxKind::NAME_EXPR);
    assert!(matches!(param_res.as_slice(), [DefKind::Local { .. }]));
    assert_eq!(names_of(&db, view, &param_res), vec!["param"]);

    let local_res = check("local", 1, SyntaxKind::NAME_EXPR);
    assert!(matches!(local_res.as_slice(), [DefKind::Local { .. }]));
    assert_eq!(names_of(&db, view, &local_res), vec!["local"]);

    assert!(check("new Box(local)", 0, SyntaxKind::NEW_EXPR).contains(&box_ctor));
    assert!(check("created.value", 0, SyntaxKind::FIELD_ACCESS_EXPR).contains(&field_value));
    assert!(check("created.compute()", 0, SyntaxKind::CALL_EXPR).contains(&method_compute));
    assert!(check("Box.class", 0, SyntaxKind::CLASS_LITERAL_EXPR).contains(&box_type));
    assert!(check("created::compute", 0, SyntaxKind::METHOD_REF_EXPR).contains(&method_compute));

    let inner_res = check("Outer.Inner", 0, SyntaxKind::FIELD_ACCESS_EXPR);
    assert!(matches!(inner_res.as_slice(), [DefKind::Type(_)]));
    assert_eq!(names_of(&db, view, &inner_res), vec!["Inner"]);
}

#[test]
fn resolutions_covers_kotlin_calls_properties_constructors_safe_calls_and_value_callees() {
    let src = r#"
class Box(val size: Int) { fun grow(): Int = size }
fun demo(param: Int, maybe: Box?) {
    val local = param
    val b = Box(local)
    val s1 = b.size; val s2 = maybe?.size
    val g1 = b.grow(); val g2 = maybe?.grow()
    val k = Box::class; val ref = Box::grow
    val fnVal: () -> Int = { 1 }; val out = fnVal()
}
"#;
    let (db, file) = single_kotlin_sealed(src);
    let view = view_of(db.db(), file);
    let prop_size = declared_at(&db, file, src, "size: Int");
    let fn_grow = declared_at(&db, file, src, "grow(): Int");
    let box_type = declared_at(&db, file, src, "Box(val");

    let check = |snippet: &str, n: usize, kind: SyntaxKind| -> Vec<DefKind<'_>> {
        let found = find_nth_expr(&db, file, src, snippet, n, kind);
        let inf = inference(db.db(), found.func);
        resolutions(db.db(), view, &found.bwsm.body, &inf, found.expr)
    };

    assert_eq!(
        names_of(&db, view, &check("param", 1, SyntaxKind::KT_NAME_EXPR)),
        vec!["param"]
    );
    assert_eq!(
        names_of(&db, view, &check("local", 1, SyntaxKind::KT_NAME_EXPR)),
        vec!["local"]
    );
    assert!(
        check("Box(local)", 0, SyntaxKind::KT_CALL_EXPR)
            .iter()
            .any(|d| matches!(d, DefKind::Constructor(_)))
    );
    assert!(check("b.size", 0, SyntaxKind::KT_DOT_EXPR).contains(&prop_size));
    assert!(check("maybe?.size", 0, SyntaxKind::KT_SAFE_ACCESS_EXPR).contains(&prop_size));
    assert!(check("b.grow()", 0, SyntaxKind::KT_CALL_EXPR).contains(&fn_grow));
    assert!(check("maybe?.grow()", 0, SyntaxKind::KT_CALL_EXPR).contains(&fn_grow));
    assert!(check("Box::class", 0, SyntaxKind::KT_CALLABLE_REF).contains(&box_type));
    assert!(check("Box::grow", 0, SyntaxKind::KT_CALLABLE_REF).contains(&fn_grow));

    let val_call = check("fnVal()", 0, SyntaxKind::KT_CALL_EXPR);
    assert!(val_call.iter().any(|d| matches!(d, DefKind::Local { .. })));
    assert_eq!(names_of(&db, view, &val_call), vec!["fnVal"]);
}

#[test]
fn resolutions_of_kotlin_updates_on_java_synthetic_property_return_both_getter_and_setter() {
    let java_src = r#"
public class Counter {
    private int count;
    public int getCount() { return count; }
    public void setCount(int v) { count = v; }
}
"#;
    let kt_src = r#"
fun bump(c: Counter) {
    val r = c.count; c.count = 1
    c.count++; ++c.count; c.count--; --c.count; c.count += 5
}
"#;
    let mut db = TestDb::new();
    let (java_file, _) = db.add_java(java_src);
    let (kt_file, _) = db.add_kotlin(kt_src);
    db.seal_workspace();

    let view = view_of(db.db(), kt_file);
    let getter = declared_at(&db, java_file, java_src, "getCount");
    let setter = declared_at(&db, java_file, java_src, "setCount");

    let read_expr = find_nth_expr(&db, kt_file, kt_src, "c.count", 0, SyntaxKind::KT_DOT_EXPR);
    let inf = inference(db.db(), read_expr.func);
    let read_res = resolutions(db.db(), view, &read_expr.bwsm.body, &inf, read_expr.expr);
    assert_eq!(read_res.len(), 1);
    assert!(read_res[0] == getter);

    let write_expr = find_nth_expr(&db, kt_file, kt_src, "c.count", 1, SyntaxKind::KT_DOT_EXPR);
    let write_res = resolutions(db.db(), view, &write_expr.bwsm.body, &inf, write_expr.expr);
    assert_eq!(write_res.len(), 1);
    assert!(write_res[0] == setter);

    // Post-inc, pre-inc, post-dec, pre-dec, and compound assign all resolve to [getter, setter].
    for occurrence in 2..=6 {
        let target = find_nth_expr(
            &db,
            kt_file,
            kt_src,
            "c.count",
            occurrence,
            SyntaxKind::KT_DOT_EXPR,
        );
        let res = resolutions(db.db(), view, &target.bwsm.body, &inf, target.expr);
        assert_eq!(
            res.len(),
            2,
            "occurrence #{occurrence}: {:?}",
            names_of(&db, view, &res)
        );
        assert!(res[0] == getter && res[1] == setter);
    }
}

// ── declared: JVM projections and class_property ─────────────────────────────

#[test]
fn declared_and_resolutions_normalize_jvm_projected_kotlin_members_from_java() {
    let kt_src = "class Holder { var count: Int = 0 }\nobject Singleton { fun ping() {} }\n";
    let java_src = r#"
class Caller {
    int read(Holder h) {
        h.setCount(1);
        Singleton s = Singleton.INSTANCE;
        return h.getCount();
    }
}
"#;
    let mut db = TestDb::new();
    let (kt_file, _) = db.add_kotlin(kt_src);
    let (java_file, _) = db.add_java(java_src);
    db.seal_workspace();

    let jview = view_of(db.db(), java_file);
    let kt_count = declared_at(&db, kt_file, kt_src, "count: Int");
    let kt_singleton = declared_at(&db, kt_file, kt_src, "Singleton");

    let get_call = find_expr(
        &db,
        java_file,
        java_src,
        "h.getCount()",
        SyntaxKind::CALL_EXPR,
    );
    let inf = inference(db.db(), get_call.func);
    let raw_get = raw_resolutions(&get_call.bwsm.body, &inf, get_call.expr);
    assert!(matches!(raw_get.as_slice(), [DefKind::Function(_)]));
    assert!(declared(db.db(), jview, &raw_get[0]) == kt_count);
    assert!(
        resolutions(db.db(), jview, &get_call.bwsm.body, &inf, get_call.expr).contains(&kt_count)
    );

    let set_call = find_expr(
        &db,
        java_file,
        java_src,
        "h.setCount(1)",
        SyntaxKind::CALL_EXPR,
    );
    let raw_set = raw_resolutions(&set_call.bwsm.body, &inf, set_call.expr);
    assert!(matches!(raw_set.as_slice(), [DefKind::Function(_)]));
    assert!(declared(db.db(), jview, &raw_set[0]) == kt_count);

    let inst = find_expr(
        &db,
        java_file,
        java_src,
        "Singleton.INSTANCE",
        SyntaxKind::FIELD_ACCESS_EXPR,
    );
    let raw_inst = raw_resolutions(&inst.bwsm.body, &inf, inst.expr);
    assert!(matches!(raw_inst.as_slice(), [DefKind::Field(_)]));
    assert!(declared(db.db(), jview, &raw_inst[0]) == kt_singleton);
    assert!(resolutions(db.db(), jview, &inst.bwsm.body, &inf, inst.expr).contains(&kt_singleton));
}

#[test]
fn declared_maps_kotlin_class_init_property_and_java_record_component_locals() {
    let kt_src = "class Box(val size: Int, raw: Int) { val doubled: Int = size + raw }\n";
    let (kdb, kfile) = single_kotlin_sealed(kt_src);
    let kview = view_of(kdb.db(), kfile);
    let prop_size = declared_at(&kdb, kfile, kt_src, "size: Int");

    let size_read = find_nth_expr(&kdb, kfile, kt_src, "size", 1, SyntaxKind::KT_NAME_EXPR);
    let kinf = inference(kdb.db(), size_read.func);
    let raw_size = raw_resolutions(&size_read.bwsm.body, &kinf, size_read.expr);
    assert!(matches!(raw_size.as_slice(), [DefKind::Local { .. }]));
    assert!(declared(kdb.db(), kview, &raw_size[0]) == prop_size);
    assert!(
        resolutions(kdb.db(), kview, &size_read.bwsm.body, &kinf, size_read.expr)
            .contains(&prop_size)
    );

    let raw_read = find_nth_expr(&kdb, kfile, kt_src, "raw", 1, SyntaxKind::KT_NAME_EXPR);
    let raw_param = raw_resolutions(&raw_read.bwsm.body, &kinf, raw_read.expr);
    assert!(matches!(
        declared(kdb.db(), kview, &raw_param[0]),
        DefKind::Local { .. }
    ));

    let java_src = "record Point(int x) { Point { int y = x; } }\n";
    let (jdb, jfile) = single_java_sealed(java_src);
    let jview = view_of(jdb.db(), jfile);
    let comp_field = declared_at(&jdb, jfile, java_src, "x)");

    let x_read = find_nth_expr(&jdb, jfile, java_src, "x", 1, SyntaxKind::NAME_EXPR);
    let jinf = inference(jdb.db(), x_read.func);
    let raw_x = raw_resolutions(&x_read.bwsm.body, &jinf, x_read.expr);
    assert!(matches!(raw_x.as_slice(), [DefKind::Local { .. }]));
    assert!(declared(jdb.db(), jview, &raw_x[0]) == comp_field);
}

// ── operator_resolutions & convention_resolutions ────────────────────────────

#[test]
fn resolutions_and_operator_resolutions_cover_kotlin_operators() {
    let src = r#"
class Vec {
    operator fun plus(o: Vec): Vec = this; operator fun minus(o: Vec): Vec = this
    operator fun times(o: Vec): Vec = this; operator fun div(o: Vec): Vec = this
    operator fun rem(o: Vec): Vec = this
    operator fun unaryPlus(): Vec = this; operator fun unaryMinus(): Vec = this
    operator fun not(): Vec = this
    operator fun get(i: Int): Int = i; operator fun set(i: Int, v: Int) {}
    operator fun contains(i: Int): Boolean = true
    operator fun rangeTo(o: Vec): Vec = this; operator fun rangeUntil(o: Vec): Vec = this
    operator fun compareTo(o: Vec): Int = 0
    operator fun inc(): Vec = this; operator fun dec(): Vec = this
    operator fun plusAssign(o: Vec) {}; operator fun minusAssign(o: Vec) {}
    operator fun invoke(x: Int): Int = x
    override fun equals(other: Any?): Boolean = true
}
class ValVec { operator fun plus(o: ValVec): ValVec = this }
fun demo(a: Vec, b: Vec) {
    var x = a
    val v1 = a + b; val v2 = a - b; val v3 = a * b; val v4 = a / b; val v5 = a % b
    val u1 = +a; val u2 = -a; val u3 = !a; val idx = a[0]
    val c1 = 0 in a; val c2 = 0 !in a; val r1 = a..b; val r2 = a..<b
    val eq = a == b; val eqCall = a.equals(b)
    val lt = a < b; val le = a <= b; val gt = a > b; val ge = a >= b
    x++; ++x; x--; --x; b[0] = 1; a += b; a -= b
    var vv = ValVec(); vv += ValVec()
    val inv = a(42)
}
"#;
    let (db, file) = single_kotlin_sealed(src);
    let view = view_of(db.db(), file);

    for (snippet, kind, expected) in [
        ("a + b", SyntaxKind::KT_BINARY_EXPR, "plus"),
        ("a - b", SyntaxKind::KT_BINARY_EXPR, "minus"),
        ("a * b", SyntaxKind::KT_BINARY_EXPR, "times"),
        ("a / b", SyntaxKind::KT_BINARY_EXPR, "div"),
        ("a % b", SyntaxKind::KT_BINARY_EXPR, "rem"),
        ("+a", SyntaxKind::KT_UNARY_EXPR, "unaryPlus"),
        ("-a", SyntaxKind::KT_UNARY_EXPR, "unaryMinus"),
        ("!a", SyntaxKind::KT_UNARY_EXPR, "not"),
        ("a[0]", SyntaxKind::KT_INDEX_EXPR, "get"),
        ("0 in a", SyntaxKind::KT_IN_EXPR, "contains"),
        ("0 !in a", SyntaxKind::KT_IN_EXPR, "contains"),
        ("a..b", SyntaxKind::KT_RANGE_EXPR, "rangeTo"),
        ("a..<b", SyntaxKind::KT_RANGE_EXPR, "rangeUntil"),
        ("a.equals(b)", SyntaxKind::KT_CALL_EXPR, "equals"),
    ] {
        let found = find_expr(&db, file, src, snippet, kind);
        let inf = inference(db.db(), found.func);
        let res = resolutions(db.db(), view, &found.bwsm.body, &inf, found.expr);
        assert_eq!(names_of(&db, view, &res), vec![expected], "{snippet:?}");
    }

    let eq_expr = find_expr(&db, file, src, "a == b", SyntaxKind::KT_BINARY_EXPR);
    let eq_inf = inference(db.db(), eq_expr.func);
    assert!(
        operator_resolutions(db.db(), view, &eq_inf, eq_expr.expr)
            .next()
            .is_none()
    );

    for (snippet, kind, expected) in [
        ("a < b", SyntaxKind::KT_BINARY_EXPR, "compareTo"),
        ("a <= b", SyntaxKind::KT_BINARY_EXPR, "compareTo"),
        ("a > b", SyntaxKind::KT_BINARY_EXPR, "compareTo"),
        ("a >= b", SyntaxKind::KT_BINARY_EXPR, "compareTo"),
        ("x++", SyntaxKind::KT_POSTFIX_EXPR, "inc"),
        ("++x", SyntaxKind::KT_UNARY_EXPR, "inc"),
        ("x--", SyntaxKind::KT_POSTFIX_EXPR, "dec"),
        ("--x", SyntaxKind::KT_UNARY_EXPR, "dec"),
        ("b[0]", SyntaxKind::KT_INDEX_EXPR, "set"),
        ("a += b", SyntaxKind::KT_ASSIGNMENT_STMT, "plusAssign"),
        ("a -= b", SyntaxKind::KT_ASSIGNMENT_STMT, "minusAssign"),
        ("vv += ValVec()", SyntaxKind::KT_ASSIGNMENT_STMT, "plus"),
        ("a(42)", SyntaxKind::KT_CALL_EXPR, "invoke"),
    ] {
        let found = find_expr(&db, file, src, snippet, kind);
        let inf = inference(db.db(), found.func);
        let ops: Vec<_> = operator_resolutions(db.db(), view, &inf, found.expr).collect();
        assert_eq!(names_of(&db, view, &ops), vec![expected], "op {snippet:?}");
    }
}

#[test]
fn convention_resolutions_covers_delegates_value_calls_for_loops_and_destructuring() {
    let src = r#"
class Delegate {
    operator fun getValue(thisRef: Any?, prop: Any?): Int = 0
    operator fun setValue(thisRef: Any?, prop: Any?, value: Int) {}
}
class Provider { operator fun provideDelegate(thisRef: Any?, prop: Any?): Delegate = Delegate() }
class DelegateFactory { operator fun invoke(): Delegate = Delegate() }
class MyIter { operator fun hasNext(): Boolean = false; operator fun next(): Int = 0 }
class MyIterable { operator fun iterator(): MyIter = MyIter() }
class PairBox { operator fun component1(): Int = 1; operator fun component2(): Int = 2 }
fun demo(factory: DelegateFactory, iterable: MyIterable, pair: PairBox) {
    val ro by Delegate(); var rw by Delegate()
    val provided by Provider(); val fromFactory by factory()
    for (item in iterable) {}
    val (first, second) = pair
}
"#;
    let (db, file) = single_kotlin_sealed(src);
    let view = view_of(db.db(), file);

    let demo_func = file_bodies(db.db(), file)
        .into_iter()
        .find(|&f| {
            function_body(db.db(), f)
                .source_map
                .convention_sites()
                .iter()
                .any(|s| s.kind == ConventionSiteKind::Delegate)
        })
        .expect("demo body with delegate sites");
    let bwsm = function_body(db.db(), demo_func);
    let base = body_base_offset(db.db(), demo_func);
    let inf = inference(db.db(), demo_func);

    let mut delegate_results: Vec<Vec<String>> = Vec::new();
    let mut value_call_results: Vec<Vec<String>> = Vec::new();
    let mut unnamed_results: Vec<String> = Vec::new();

    for site in bwsm.source_map.convention_sites() {
        let mut names = names_of(
            &db,
            view,
            &convention_resolutions(db.db(), view, &inf, site),
        );
        names.sort();
        match site.kind {
            ConventionSiteKind::Delegate => delegate_results.push(names),
            ConventionSiteKind::ValueCall if !names.is_empty() => value_call_results.push(names),
            ConventionSiteKind::ValueCall => {}
            ConventionSiteKind::Unnamed => unnamed_results.extend(names),
        }
    }

    assert_eq!(
        delegate_results,
        vec![
            vec!["getValue"],
            vec!["getValue", "setValue"],
            vec!["getValue", "provideDelegate"],
            vec!["getValue"],
        ]
    );
    assert!(
        value_call_results
            .iter()
            .any(|names| names == &vec!["invoke"])
    );
    for expected in ["iterator", "hasNext", "next", "component1", "component2"] {
        assert!(
            unnamed_results.iter().any(|n| n == expected),
            "missing {expected:?}"
        );
    }

    let factory_by = offset_of(src, "by factory()");
    let delegate_site = bwsm
        .source_map
        .convention_sites()
        .iter()
        .find(|s| {
            s.kind == ConventionSiteKind::Delegate && s.file_range(base).start() == factory_by
        })
        .expect("by factory() delegate site");
    assert_eq!(
        names_of(
            &db,
            view,
            &convention_resolutions(db.db(), view, &inf, delegate_site)
        ),
        vec!["getValue"]
    );
}

// ── declared_in_kotlin ───────────────────────────────────────────────────────

#[test]
fn declared_in_kotlin_distinguishes_kotlin_and_java_across_source_local_anon_and_bytecode() {
    let kt_src = "package kpkg\nclass KtClass\nfun topLevel() {}\n";
    let java_src = "package jpkg;\npublic class JavaClass {}\n";
    let script_src = "class ScriptClass\n";

    let (mut db, kt_file) = db_with_fixture_jars(kt_src, true);
    let (java_file, _) = db.add_java(java_src);
    let (script_file, _) = db.add_file_lang(script_src, Language::KotlinScript);
    db.seal_workspace();

    let kt_tid = resolve_type_id(db.db(), "kpkg", "KtClass").expect("kpkg.KtClass");
    let java_tid = resolve_type_id(db.db(), "jpkg", "JavaClass").expect("jpkg.JavaClass");
    let script_tid = TypeId::new(
        db.db(),
        DeclOrigin::Source(script_file.file_id(db.db())),
        FqName::from_segments("", &["ScriptClass"]),
    );
    let facade_tid = source_facade(db.db(), kt_file).expect("Kotlin file facade");

    assert!(declared_in_kotlin(db.db(), kt_tid));
    assert!(declared_in_kotlin(db.db(), script_tid));
    assert!(declared_in_kotlin(db.db(), facade_tid));
    assert!(!declared_in_kotlin(db.db(), java_tid));

    let make_local = |file: SourceFile, pkg: &str, name: &str| {
        TypeId::new(
            db.db(),
            DeclOrigin::Local {
                file: file.file_id(db.db()),
                top_level: Some(0),
                nesting: Box::new([]),
                owner: BodyOwner::Member(0),
                inner: Box::new([]),
                local_index: 0,
            },
            FqName::from_segments(pkg, &[name]),
        )
    };
    let make_anon = |file: SourceFile| {
        TypeId::new(
            db.db(),
            DeclOrigin::Anonymous {
                file: file.file_id(db.db()),
                top_level: Some(0),
                nesting: Box::new([]),
                owner: BodyOwner::Member(0),
                inner: Box::new([]),
                anon_index: 0,
            },
            FqName::empty(),
        )
    };
    assert!(declared_in_kotlin(
        db.db(),
        make_local(kt_file, "kpkg", "KtLocal")
    ));
    assert!(declared_in_kotlin(db.db(), make_anon(kt_file)));
    assert!(!declared_in_kotlin(
        db.db(),
        make_local(java_file, "jpkg", "JavaLocal")
    ));
    assert!(!declared_in_kotlin(db.db(), make_anon(java_file)));

    for kt_bin in ["DataPoint", "KotlinDog", "KotlinSwimmer"] {
        let tid = resolve_type_id(db.db(), "com.example", kt_bin).expect("kotlin bytecode class");
        assert!(
            declared_in_kotlin(db.db(), tid),
            "expected Kotlin bytecode {kt_bin}"
        );
    }
    for java_bin in ["Dog", "Animal", "Box"] {
        let tid = resolve_type_id(db.db(), "com.example", java_bin).expect("java bytecode class");
        assert!(
            !declared_in_kotlin(db.db(), tid),
            "expected Java bytecode {java_bin}"
        );
    }

    let err_tid = TypeId::new(
        db.db(),
        DeclOrigin::Error,
        FqName::new(SmolStr::new("missing"), Box::new([SmolStr::new("Ghost")])),
    );
    assert!(!declared_in_kotlin(db.db(), err_tid));
}
