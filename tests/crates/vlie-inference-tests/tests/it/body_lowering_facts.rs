// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Integration tests for opt-in `body_lowering_facts` (#2527) and recorded
//! Java and Kotlin coercions (#2528).

use std::sync::Arc;

use parking_lot::Mutex;

use salsa::Setter;
use vlie_hir_queries::{DefKind, Expr, ExprId, Stmt, file_functions, function_body};
use vlie_inference_bodies::{
    Coercion, CoercionKind, TypePrinter, body_inference_with_facts, body_lowering_facts,
    fn_inferred_return_type, inference, type_diagnostics,
};
use vlie_salsa::{SourceFile, SourceText, TestDb};
use vlie_type_model::{PrimitiveType, TypeKind};

fn find_fn<'db>(
    db: &'db dyn vlie_salsa::Db,
    sf: SourceFile,
    name: &str,
) -> vlie_hir_queries::FunctionLoc<'db> {
    let tree = vlie_item_tree::queries::item_tree(db, sf);
    file_functions(db, sf)
        .into_iter()
        .find(|&f| {
            f.function_item(db, tree)
                .is_some_and(|item| item.name.as_str() == name)
        })
        .unwrap_or_else(|| panic!("function `{name}` not found"))
}

/// Create an isolated `TestDb` that records every `salsa::EventKind::WillExecute`
/// event for that database only (zero cross-test counter races).
fn db_with_query_log() -> (TestDb, Arc<Mutex<Vec<String>>>) {
    let log = Arc::new(Mutex::new(Vec::new()));
    let hook_log = Arc::clone(&log);
    let db = TestDb::with_event_hook(move |event| {
        if let salsa::EventKind::WillExecute { .. } = event.kind {
            hook_log.lock().push(format!("{event:?}"));
        }
    });
    (db, log)
}

fn take_executed(log: &Arc<Mutex<Vec<String>>>, query_name: &str) -> usize {
    log.lock()
        .iter()
        .filter(|entry| entry.contains(query_name))
        .count()
}

fn clear_log(log: &Arc<Mutex<Vec<String>>>) {
    log.lock().clear();
}

#[test]
fn java_fixed_targets_are_recorded_on_the_written_operands() {
    let mut db = TestDb::new();
    let (sf, _) = db.add_java(
        "class A { void run(boolean flag, boolean loop, boolean update, boolean guard, \
         int size, int offset, int unconstrained) { \
         if (flag) {} while (loop) {} for (; update;) {} assert guard; \
         int[] values = new int[size]; int x = values[offset]; int y = unconstrained + 1; } }",
    );
    db.seal_workspace();
    let func = find_fn(db.db(), sf, "run");
    let hir = function_body(db.db(), func);
    let facts = body_lowering_facts(db.db(), func);
    for (name, expected) in [
        ("flag", Some(PrimitiveType::Boolean)),
        ("loop", Some(PrimitiveType::Boolean)),
        ("update", Some(PrimitiveType::Boolean)),
        ("guard", Some(PrimitiveType::Boolean)),
        ("size", Some(PrimitiveType::Int)),
        ("offset", Some(PrimitiveType::Int)),
        ("unconstrained", None),
    ] {
        let expr = hir
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| match expr {
                Expr::Path(path) if path.segments.len() == 1 && path.segments[0] == name => {
                    Some(id)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("no expression for `{name}`"));
        let actual = facts
            .assignment_target(expr)
            .map(|ty| match ty.kind(db.db()) {
                TypeKind::Primitive(p) => *p,
                kind => panic!("expected a primitive target for `{name}`, got {kind:?}"),
            });
        assert_eq!(actual, expected, "target for `{name}`");
    }
}

#[test]
fn java_default_constructor_signatures_and_package_prefixes_are_retained() {
    let mut db = TestDb::new();
    db.add_java("package p.q; public class Made { public static int value() { return 1; } }");
    let (sf, _) = db.add_java(
        "interface Factory { p.q.Made create(); } class A { void run() { \
         p.q.Made made = new p.q.Made(); Factory factory = p.q.Made::new; \
         int x = p.q.Made.value(); } }",
    );
    db.seal_workspace();
    let func = find_fn(db.db(), sf, "run");
    let hir = function_body(db.db(), func);
    let facts = body_lowering_facts(db.db(), func);
    for name in ["made", "factory"] {
        let expr = local_init(db.db(), func, name);
        let signature = facts.intrinsic_signatures.get(expr).unwrap_or_else(|| {
            panic!("missing signature of implicit default constructor for `{name}`")
        });
        assert!(matches!(
            signature.kind(db.db()),
            TypeKind::Function { receiver: None, params, ret, .. }
                if params.is_empty() && matches!(ret.kind(db.db()), TypeKind::Unit)
        ));
    }
    let result = inference(db.db(), func);
    let mut packages: Vec<_> = hir
        .body
        .exprs
        .iter()
        .filter_map(|(id, _)| match result.path_resolutions.get(id)?.kind {
            DefKind::Package(name) => Some(name.text(db.db()).to_string()),
            _ => None,
        })
        .collect();
    packages.sort();
    assert_eq!(packages, ["p", "p.q"]);
}

/// Find the initializer `ExprId` of local `var_name` inside `func`.
fn local_init<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: vlie_hir_queries::FunctionLoc<'db>,
    var_name: &str,
) -> ExprId<'db> {
    let hir = function_body(db, func);
    for (_, stmt) in hir.body.stmts.iter() {
        if let Stmt::Let {
            pat,
            initializer: Some(init),
            ..
        } = stmt
            && let vlie_hir_queries::Pat::Bind { binding, .. } = &hir.body.pats[*pat]
            && hir.body.bindings[*binding].name.as_str() == var_name
        {
            return *init;
        }
    }
    panic!("local `{var_name}` with initializer not found")
}

/// Find the first `Expr::Call` with matching `method_name` inside `func`.
fn call_expr<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: vlie_hir_queries::FunctionLoc<'db>,
    method_name: &str,
) -> ExprId<'db> {
    let hir = function_body(db, func);
    hir.body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Call {
                method_name: name, ..
            } if name.as_str() == method_name => Some(id),
            _ => None,
        })
        .unwrap_or_else(|| panic!("call `{method_name}` not found"))
}

/// Find the `arg_index`-th argument `ExprId` of the first call to `method_name`.
fn call_arg<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: vlie_hir_queries::FunctionLoc<'db>,
    method_name: &str,
    arg_index: usize,
) -> ExprId<'db> {
    let hir = function_body(db, func);
    let call = call_expr(db, func, method_name);
    match &hir.body.exprs[call] {
        Expr::Call { args, .. } => args[arg_index],
        _ => unreachable!(),
    }
}

fn display_coercions<'db>(
    db: &'db dyn vlie_salsa::Db,
    kotlin: bool,
    coercions: impl IntoIterator<Item = Coercion<'db>>,
) -> Vec<(CoercionKind, String, String)> {
    let printer = TypePrinter::new(db).with_kotlin_style(kotlin);
    coercions
        .into_iter()
        .map(|c| {
            (
                c.kind,
                printer.display_type(c.from),
                printer.display_type(c.to),
            )
        })
        .collect()
}

#[test]
fn batch_check_never_executes_body_lowering_facts() {
    let (mut db, log) = db_with_query_log();
    let (java_sf, _) = db.add_java(
        r#"
        class A {
            long widen(int x) {
                long y = x;
                return y;
            }
        }
        "#,
    );
    let (kt_sf, _) = db.add_kotlin(
        r#"
        fun runNow(block: () -> Unit) { block() }
        fun omitted() = 42
        fun capture() {
            var count = 0
            runNow { count = 1 }
        }
        "#,
    );
    db.seal_workspace();

    let _ = type_diagnostics(db.db(), java_sf);
    let _ = type_diagnostics(db.db(), kt_sf);
    let _ = inference(db.db(), find_fn(db.db(), java_sf, "widen"));
    let _ = fn_inferred_return_type(db.db(), find_fn(db.db(), kt_sf, "omitted"));
    let _ = inference(db.db(), find_fn(db.db(), kt_sf, "capture"));

    assert_eq!(
        take_executed(&log, "body_inference_with_facts"),
        0,
        "default batch check must never execute body_inference_with_facts"
    );
}

#[test]
fn opted_in_file_infers_once_across_java_kotlin_omitted_returns_and_captures() {
    let run_order = |diagnostics_first: bool| {
        let (mut db, log) = db_with_query_log();
        let (java_sf, _) = db.add_java(
            r#"
            class A {
                long widen(int x) {
                    long y = x;
                    return y;
                }
            }
            "#,
        );
        let (kt_sf, _) = db.add_kotlin(
            r#"
            fun runNow(block: () -> Unit) { block() }
            fun explicit(x: Int): Any {
                val a: Any = x
                return a
            }
            fun omitted() = 1
            fun capture() {
                var count = 0
                runNow { count = 1 }
            }
            "#,
        );
        java_sf.set_collect_lowering_facts(db.db_mut()).to(true);
        kt_sf.set_collect_lowering_facts(db.db_mut()).to(true);
        db.seal_workspace();

        let widen = find_fn(db.db(), java_sf, "widen");
        let explicit = find_fn(db.db(), kt_sf, "explicit");
        let omitted = find_fn(db.db(), kt_sf, "omitted");
        let capture = find_fn(db.db(), kt_sf, "capture");

        clear_log(&log);
        if diagnostics_first {
            let _ = type_diagnostics(db.db(), java_sf);
            let _ = type_diagnostics(db.db(), kt_sf);
            let before_facts = (
                take_executed(&log, "body_inference_with_facts"),
                take_executed(&log, "inference_cyclic_inner"),
                take_executed(&log, "inference_complete_inner"),
            );
            for func in [widen, explicit, omitted, capture] {
                let facts = body_lowering_facts(db.db(), func);
                assert!(
                    inference(db.db(), func) == body_inference_with_facts(db.db(), func).result
                );
                if func == widen || func == explicit {
                    assert!(!facts.assignment_targets.is_empty());
                }
                if func == capture {
                    assert!(!facts.captured_mutable_locals().is_empty());
                }
            }
            let after_facts = (
                take_executed(&log, "body_inference_with_facts"),
                take_executed(&log, "inference_cyclic_inner"),
                take_executed(&log, "inference_complete_inner"),
            );
            assert_eq!(
                after_facts, before_facts,
                "diagnostics-first: requesting body_lowering_facts after type_diagnostics must not re-infer any body"
            );
            assert_eq!(
                take_executed(&log, "inference_acyclic"),
                0,
                "opted-in files must not run inference_acyclic"
            );
        } else {
            for func in file_functions(db.db(), java_sf)
                .into_iter()
                .chain(file_functions(db.db(), kt_sf))
            {
                let _ = body_lowering_facts(db.db(), func);
            }
            let before_diags = (
                take_executed(&log, "body_inference_with_facts"),
                take_executed(&log, "inference_cyclic_inner"),
                take_executed(&log, "inference_complete_inner"),
            );
            let _ = type_diagnostics(db.db(), java_sf);
            let _ = type_diagnostics(db.db(), kt_sf);
            let after_diags = (
                take_executed(&log, "body_inference_with_facts"),
                take_executed(&log, "inference_cyclic_inner"),
                take_executed(&log, "inference_complete_inner"),
            );
            assert_eq!(
                after_diags, before_diags,
                "facts-first: running type_diagnostics after body_lowering_facts must not re-infer any body"
            );
            assert_eq!(
                take_executed(&log, "inference_acyclic"),
                0,
                "opted-in files must not run inference_acyclic"
            );
        }
    };

    run_order(true);
    run_order(false);
}

#[test]
fn java_lowering_facts_keep_exact_invocations_targets_and_reference_sites() {
    let mut db = TestDb::new();
    db.add_java(
        "package java.lang; public final class String { public int length() { return 0; } }",
    );
    db.add_java("package java.lang; public final class Integer {}");
    let (sf, _) = db.add_java(
        r#"
        interface Fn<A, R> {
            R apply(A a);
        }
        class Box<T> {
            static <E> E id(E e) { return e; }
            void variadic(int first, String... rest) {}
            int len(String s) { return s.length(); }
            void demo(Box<String> b) {
                String s = Box.id("hi");
                variadic(1, "a", "b");
                Fn<String, Integer> lam = x -> x.length();
                Fn<String, Integer> boundRef = b::len;
                Fn<String, Integer> unboundRef = String::length;
            }
        }
        "#,
    );
    db.seal_workspace();

    let func = find_fn(db.db(), sf, "demo");
    let facts = body_lowering_facts(db.db(), func);
    let printer = TypePrinter::new(db.db()).with_kotlin_style(false);

    let var_call = call_expr(db.db(), func, "variadic");
    let inv = facts
        .invocation(var_call)
        .expect("variadic call must record LoweringInvocation");
    assert!(matches!(inv.member.kind, DefKind::Function(_)));
    assert_eq!(
        inv.vararg_element.map(|t| printer.display_type(t)),
        Some("String".to_string())
    );

    let id_call = call_expr(db.db(), func, "id");
    let mta = facts
        .method_type_args(id_call)
        .expect("Box.id must record solved method_type_args");
    assert_eq!(mta.args.len(), 1);
    assert_eq!(printer.display_type(mta.args[0]), "String");

    let s_init = local_init(db.db(), func, "s");
    assert_eq!(
        facts
            .assignment_target(s_init)
            .map(|t| printer.display_type(t)),
        Some("String".to_string())
    );

    let lam_init = local_init(db.db(), func, "lam");
    assert_eq!(
        facts
            .functional_target(lam_init)
            .map(|t| printer.display_type(t)),
        Some("Fn<String, Integer>".to_string())
    );
    assert_eq!(
        facts
            .lambda_target(lam_init)
            .map(|t| printer.display_type(t)),
        Some("Integer".to_string())
    );

    let bound_ref = local_init(db.db(), func, "boundRef");
    let bound_site = facts
        .reference_site(bound_ref)
        .expect("b::len must keep reference_site");
    assert!(bound_site.bound);
    assert_eq!(bound_site.name.as_str(), "len");
    assert_eq!(
        bound_site.qualifier_type.map(|t| printer.display_type(t)),
        Some("Box<String>".to_string())
    );

    let unbound_ref = local_init(db.db(), func, "unboundRef");
    let unbound_site = facts
        .reference_site(unbound_ref)
        .expect("String::length must keep reference_site");
    assert!(!unbound_site.bound);
    assert_eq!(unbound_site.name.as_str(), "length");
    assert_eq!(
        unbound_site.qualifier_type.map(|t| printer.display_type(t)),
        Some("String".to_string())
    );
}

#[test]
fn kotlin_lowering_facts_keep_constructors_receivers_captures_varargs_and_refs() {
    let mut db = TestDb::new();
    let (sf, _) = db.add_kotlin(
        r#"
        class Builder {
            fun put(s: String) {}
        }
        class Bag(vararg items: String)
        class Box {
            fun len(s: String): Int = s.length
        }
        fun build(block: Builder.() -> Unit) {}
        fun <T> identity(x: T): T = x
        fun collect(vararg items: String) {}
        fun helper(x: Int): Int = x
        fun runNow(block: () -> Unit) { block() }
        fun demo(box: Box, fnVal: (Any) -> Unit, i: Int) {
            var count = 0
            runNow { count = 1 }
            build { put("ok") }
            val a: String = identity("hello")
            collect("a", "b")
            val bag = Bag("x", "y")
            fnVal(i)
            val unqual: (Int) -> Int = ::helper
            val unbound: (Box, String) -> Int = Box::len
            val bound: (String) -> Int = box::len
            val anyLambda: Any = { 1 }
        }
        "#,
    );
    db.seal_workspace();

    let func = find_fn(db.db(), sf, "demo");
    let facts = body_lowering_facts(db.db(), func);
    let printer = TypePrinter::new(db.db()).with_kotlin_style(true);

    // Extension lambda receiver scope: exact type and effective label.
    assert_eq!(facts.lambda_receiver_scopes.iter().count(), 1);
    let (_, recv) = facts.lambda_receiver_scopes.iter().next().unwrap();
    assert_eq!(printer.display_type(recv.ty), "Builder");
    assert_eq!(recv.label.as_deref(), Some("build"));

    // Captured mutable local: exact write type and owning body.
    assert_eq!(facts.captured_mutable_locals().len(), 1);
    let cap = &facts.captured_mutable_locals()[0];
    assert_eq!(cap.writes.len(), 1);
    assert_eq!(cap.writes[0].body, func);
    assert_eq!(
        cap.writes[0].value_type.map(|t| printer.display_type(t)),
        Some("Int".to_string())
    );

    // Generic Kotlin call.
    let id_call = call_expr(db.db(), func, "identity");
    let mta = facts
        .method_type_args(id_call)
        .expect("identity must keep method_type_args");
    assert_eq!(printer.display_type(mta.args[0]), "String");

    // Vararg function call.
    let collect_call = call_expr(db.db(), func, "collect");
    let collect_inv = facts
        .invocation(collect_call)
        .expect("collect must keep invocation");
    assert!(matches!(collect_inv.member.kind, DefKind::Function(_)));
    assert_eq!(
        collect_inv.vararg_element.map(|t| printer.display_type(t)),
        Some("String".to_string())
    );

    // Vararg constructor call `Bag("x", "y")`.
    let bag_call = local_init(db.db(), func, "bag");
    let bag_inv = facts
        .invocation(bag_call)
        .expect("Bag(\"x\", \"y\") constructor must record LoweringInvocation");
    assert!(
        matches!(bag_inv.member.kind, DefKind::Constructor(_)),
        "expected Constructor DefKind for Bag(\"x\", \"y\")"
    );
    assert_eq!(
        bag_inv.vararg_element.map(|t| printer.display_type(t)),
        Some("String".to_string())
    );

    // Value/local function call `fnVal(i)` records Boxing coercion on `i`.
    let fn_arg = call_arg(db.db(), func, "fnVal", 0);
    assert_eq!(
        display_coercions(db.db(), true, facts.coercions_of(fn_arg)),
        vec![(CoercionKind::Boxing, "Int".to_string(), "Any".to_string())]
    );

    // Unqualified, unbound, and bound Kotlin callable references.
    let unqual = local_init(db.db(), func, "unqual");
    let unqual_site = facts
        .reference_site(unqual)
        .expect("::helper must record reference_site");
    assert!(!unqual_site.bound);
    assert_eq!(unqual_site.qualifier_type, None);
    assert_eq!(unqual_site.name.as_str(), "helper");

    let unbound = local_init(db.db(), func, "unbound");
    let unbound_site = facts
        .reference_site(unbound)
        .expect("Box::len must record reference_site");
    assert!(!unbound_site.bound);
    assert_eq!(
        unbound_site.qualifier_type.map(|t| printer.display_type(t)),
        Some("Box".to_string())
    );
    assert_eq!(unbound_site.name.as_str(), "len");

    let bound = local_init(db.db(), func, "bound");
    let bound_site = facts
        .reference_site(bound)
        .expect("box::len must record reference_site");
    assert!(bound_site.bound);
    assert_eq!(
        bound_site.qualifier_type.map(|t| printer.display_type(t)),
        Some("Box".to_string())
    );
    assert_eq!(bound_site.name.as_str(), "len");

    // Non-SAM `Any` target must NOT appear in functional_targets or SamConversion.
    let any_lambda = local_init(db.db(), func, "anyLambda");
    assert_eq!(
        facts.functional_target(any_lambda),
        None,
        "Any is not a functional/SAM interface"
    );
    assert!(
        facts.coercions_of(any_lambda).next().is_none(),
        "val anyLambda: Any = {{ 1 }} must not emit SamConversion"
    );
}

#[test]
fn java_coercions_exact_per_expression_operators_and_negatives() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public final class Integer {}");
    db.add_java("package java.lang; public final class Boolean {}");
    db.add_java("package java.lang; public final class String {}");
    db.add_java("package java.util; public interface List<E> {}");
    let (sf, _) = db.add_java(
        r#"
        import java.util.List;
        interface IntOp {
            int apply(int x);
        }
        class Coerce {
            void takeDouble(double d) {}
            void takeList(List<String> xs) {}
            void demo(
                int i,
                byte b1,
                byte b2,
                Integer boxedA,
                Integer boxedB,
                Boolean boxedBool,
                List raw
            ) {
                long wide = i;
                byte narrow = 1;
                byte badNarrow = i;
                String badBox = 1;
                Integer box = i;
                int unbox = boxedA;
                long unboxWiden = boxedA;
                takeDouble(i);
                IntOp sam = x -> x + 1;
                List<String> unchecked = raw;
                takeList(raw);
                boolean refEq = boxedA == boxedB;
                boolean mixEq = boxedA == i;
                long promo = i + wide;
                int xorPromo = b1 ^ b2;
                int shiftPromo = b1 << b2;
                int unaryPromo = -b1;
                boolean boolUnbox = !boxedBool;
            }
        }
        "#,
    );
    db.seal_workspace();

    let func = find_fn(db.db(), sf, "demo");
    let hir = function_body(db.db(), func);
    let facts = body_lowering_facts(db.db(), func);
    let at = |e| display_coercions(db.db(), false, facts.coercions_of(e));

    // Exact per-expression positive coercions.
    assert_eq!(
        at(local_init(db.db(), func, "wide")),
        vec![(CoercionKind::PrimitiveWidening, "int".into(), "long".into())]
    );
    assert_eq!(
        at(local_init(db.db(), func, "narrow")),
        vec![(
            CoercionKind::PrimitiveNarrowing,
            "int".into(),
            "byte".into()
        )]
    );
    assert_eq!(
        at(local_init(db.db(), func, "box")),
        vec![(CoercionKind::Boxing, "int".into(), "Integer".into())]
    );
    assert_eq!(
        at(local_init(db.db(), func, "unbox")),
        vec![(CoercionKind::Unboxing, "Integer".into(), "int".into())]
    );
    assert_eq!(
        at(local_init(db.db(), func, "unboxWiden")),
        vec![
            (CoercionKind::PrimitiveWidening, "int".into(), "long".into()),
            (CoercionKind::Unboxing, "Integer".into(), "int".into()),
        ]
    );
    assert_eq!(
        at(call_arg(db.db(), func, "takeDouble", 0)),
        vec![(
            CoercionKind::PrimitiveWidening,
            "int".into(),
            "double".into()
        )]
    );

    // SAM conversion carries pre-conversion function type, not IntOp -> IntOp.
    let sam_coercions: Vec<_> = facts
        .coercions_of(local_init(db.db(), func, "sam"))
        .collect();
    assert_eq!(sam_coercions.len(), 1);
    assert_eq!(sam_coercions[0].kind, CoercionKind::SamConversion);
    assert!(
        matches!(
            sam_coercions[0].from.kind(db.db()),
            TypeKind::Function { params, ret, .. }
                if params.len() == 1
                    && matches!(params[0].kind(db.db()), TypeKind::Primitive(PrimitiveType::Int))
                    && matches!(ret.kind(db.db()), TypeKind::Primitive(PrimitiveType::Int))
        ),
        "expected pre-conversion (int) -> int function type, got {:?}",
        sam_coercions[0].from
    );
    assert_eq!(
        TypePrinter::new(db.db())
            .with_kotlin_style(false)
            .display_type(sam_coercions[0].to),
        "IntOp"
    );

    assert_eq!(
        at(local_init(db.db(), func, "unchecked")),
        vec![(
            CoercionKind::UncheckedErasure,
            "List".into(),
            "List<String>".into()
        )]
    );
    assert_eq!(
        at(call_arg(db.db(), func, "takeList", 0)),
        vec![(
            CoercionKind::UncheckedErasure,
            "List".into(),
            "List<String>".into()
        )]
    );

    // Negative cases: invalid assignments must NOT invent coercions.
    assert!(
        at(local_init(db.db(), func, "badNarrow")).is_empty(),
        "invalid `byte badNarrow = i` must not invent PrimitiveNarrowing"
    );
    assert!(
        at(local_init(db.db(), func, "badBox")).is_empty(),
        "invalid `String badBox = 1` must not invent Boxing"
    );

    // Operator cases: reference equality has NO unboxing; mixed equality, +, ^, <<, unary -, ! do.
    let bin_operands = |var: &str| match hir.body.exprs[local_init(db.db(), func, var)] {
        Expr::BinaryOp { lhs, rhs, .. } => (lhs, rhs),
        _ => panic!("expected BinaryOp for `{var}`"),
    };
    let (ref_lhs, ref_rhs) = bin_operands("refEq");
    assert!(
        at(ref_lhs).is_empty() && at(ref_rhs).is_empty(),
        "Integer == Integer is reference equality and must not unbox"
    );
    let (mix_lhs, mix_rhs) = bin_operands("mixEq");
    assert_eq!(
        at(mix_lhs),
        vec![(CoercionKind::Unboxing, "Integer".into(), "int".into())]
    );
    assert!(at(mix_rhs).is_empty());

    let (promo_lhs, promo_rhs) = bin_operands("promo");
    assert_eq!(
        at(promo_lhs),
        vec![(CoercionKind::PrimitiveWidening, "int".into(), "long".into())]
    );
    assert!(at(promo_rhs).is_empty());

    let (xor_lhs, xor_rhs) = bin_operands("xorPromo");
    assert_eq!(
        at(xor_lhs),
        vec![(CoercionKind::PrimitiveWidening, "byte".into(), "int".into())]
    );
    assert_eq!(
        at(xor_rhs),
        vec![(CoercionKind::PrimitiveWidening, "byte".into(), "int".into())]
    );

    let (sh_lhs, sh_rhs) = bin_operands("shiftPromo");
    assert_eq!(
        at(sh_lhs),
        vec![(CoercionKind::PrimitiveWidening, "byte".into(), "int".into())]
    );
    assert_eq!(
        at(sh_rhs),
        vec![(CoercionKind::PrimitiveWidening, "byte".into(), "int".into())]
    );

    let unary_operand = |var: &str| match hir.body.exprs[local_init(db.db(), func, var)] {
        Expr::UnaryOp { expr, .. } => expr,
        _ => panic!("expected UnaryOp for `{var}`"),
    };
    assert_eq!(
        at(unary_operand("unaryPromo")),
        vec![(CoercionKind::PrimitiveWidening, "byte".into(), "int".into())]
    );
    assert_eq!(
        at(unary_operand("boolUnbox")),
        vec![(CoercionKind::Unboxing, "Boolean".into(), "boolean".into())]
    );
}

#[test]
fn kotlin_coercions_exact_per_expression_generics_returns_and_negatives() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public final class String {}");
    db.add_java("package java.lang; public final class Integer {}");
    db.add_java(
        r#"
        public class JavaSource {
            public static String platformString() { return "hi"; }
            public static Integer platformInt() { return null; }
        }
        "#,
    );
    let (sf, _) = db.add_kotlin(
        r#"
        fun interface Checker {
            fun check(x: Int): Boolean
        }
        fun takeChecker(c: Checker) {}
        fun takeSuspend(block: suspend () -> Unit) {}
        fun <T> consume(t: T) {}
        fun doUnit() {}
        fun exprReturn(): String = JavaSource.platformString()
        fun demo(x: Any, i: Int) {
            val samCtor: Checker = Checker { n -> n > 0 }
            takeChecker { n -> n > 0 }
            val anyFn: Any = { 1 }
            val boxed: Any = i
            val unboxed: Int = JavaSource.platformInt()
            val badPlatform: Int = JavaSource.platformString()
            val badBox: String = 1
            val wide: Long = 1
            val nonNull: String = JavaSource.platformString()
            consume<String>(JavaSource.platformString())
            if (x is String) {
                val len = x.length
            }
            val plain: () -> Unit = {}
            takeSuspend(plain)
            val discardFn: () -> Unit = { 42 }
            val emptyFn: () -> Unit = {}
            val unitBodyFn: () -> Unit = { doUnit() }
        }
        "#,
    );
    db.seal_workspace();

    // Expression-bodied Kotlin return conversion.
    let expr_ret_fn = find_fn(db.db(), sf, "exprReturn");
    let expr_ret_body = function_body(db.db(), expr_ret_fn).body.body_expr.unwrap();
    let expr_ret_facts = body_lowering_facts(db.db(), expr_ret_fn);
    assert_eq!(
        display_coercions(db.db(), true, expr_ret_facts.coercions_of(expr_ret_body)),
        vec![(CoercionKind::NullCheck, "String!".into(), "String".into())]
    );

    let func = find_fn(db.db(), sf, "demo");
    let hir = function_body(db.db(), func);
    let facts = body_lowering_facts(db.db(), func);
    let at = |e| display_coercions(db.db(), true, facts.coercions_of(e));

    // SAM constructor argument and SAM parameter argument.
    let Expr::Call { args, .. } = &hir.body.exprs[local_init(db.db(), func, "samCtor")] else {
        panic!("expected Checker SAM constructor call");
    };
    let sam_ctor_arg = args[0];
    assert_eq!(
        at(sam_ctor_arg),
        vec![(
            CoercionKind::SamConversion,
            "(Int) -> Boolean".into(),
            "Checker".into()
        )]
    );
    let take_checker_arg = call_arg(db.db(), func, "takeChecker", 0);
    assert_eq!(
        at(take_checker_arg),
        vec![(
            CoercionKind::SamConversion,
            "(Int) -> Boolean".into(),
            "Checker".into()
        )]
    );
    assert!(
        at(local_init(db.db(), func, "anyFn")).is_empty(),
        "val anyFn: Any = {{ 1 }} must not record SamConversion"
    );

    // Boxing, unboxing + null-check, contextual integer adaptation, null-check.
    assert_eq!(
        at(local_init(db.db(), func, "boxed")),
        vec![(CoercionKind::Boxing, "Int".into(), "Any".into())]
    );
    assert_eq!(
        at(local_init(db.db(), func, "unboxed")),
        vec![
            (CoercionKind::Unboxing, "Int!".into(), "Int".into()),
            (CoercionKind::NullCheck, "Int!".into(), "Int".into()),
        ]
    );
    assert_eq!(
        at(local_init(db.db(), func, "wide")),
        vec![(
            CoercionKind::PrimitiveNarrowing,
            "Int".into(),
            "Long".into()
        )]
    );
    assert_eq!(
        at(local_init(db.db(), func, "nonNull")),
        vec![(CoercionKind::NullCheck, "String!".into(), "String".into())]
    );

    // Generic Kotlin call with substituted parameter type `String`.
    assert_eq!(
        at(call_arg(db.db(), func, "consume", 0)),
        vec![(CoercionKind::NullCheck, "String!".into(), "String".into())]
    );

    // Negative cases: invalid assignments must NOT invent coercions.
    assert!(
        at(local_init(db.db(), func, "badPlatform")).is_empty(),
        "invalid `val badPlatform: Int = platformString()` must not invent NullCheck"
    );
    assert!(
        at(local_init(db.db(), func, "badBox")).is_empty(),
        "invalid `val badBox: String = 1` must not invent Boxing"
    );

    // Smart cast on `x` inside `x.length`.
    let Expr::FieldAccess {
        receiver: smart_cast_receiver,
        ..
    } = hir.body.exprs[local_init(db.db(), func, "len")]
    else {
        panic!("expected FieldAccess for `x.length`");
    };
    assert_eq!(
        at(smart_cast_receiver),
        vec![(CoercionKind::SmartCast, "Any".into(), "String".into())]
    );

    // Suspend conversion.
    assert_eq!(
        at(call_arg(db.db(), func, "takeSuspend", 0)),
        vec![(
            CoercionKind::SuspendConversion,
            "() -> Unit".into(),
            "suspend () -> Unit".into()
        )]
    );

    // UnitCoercion: recorded on the discarded tail expression `42`, NEVER on
    // the lambda expression itself, empty `{}`, or already-`Unit` `{ doUnit() }`.
    let discard_lambda = local_init(db.db(), func, "discardFn");
    assert!(
        at(discard_lambda).is_empty(),
        "UnitCoercion must be on the discarded tail expression, not the lambda"
    );
    let Expr::Lambda { body, .. } = hir.body.exprs[discard_lambda] else {
        panic!("expected lambda");
    };
    let discard_tail = match hir.body.exprs[body] {
        Expr::Block { tail: Some(t), .. } => t,
        _ => body,
    };
    assert_eq!(
        at(discard_tail),
        vec![(CoercionKind::UnitCoercion, "Int".into(), "Unit".into())]
    );

    let unit_coercions: Vec<_> = facts
        .coercions()
        .iter()
        .filter(|(_, c)| c.kind == CoercionKind::UnitCoercion)
        .collect();
    assert_eq!(
        unit_coercions.len(),
        1,
        "empty {{}} and already-Unit {{ doUnit() }} must not emit UnitCoercion; got {unit_coercions:?}"
    );
}

#[test]
fn retyped_generic_call_leaves_no_stale_invocation_or_argument_facts() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public final class String {}");
    db.add_java(
        r#"
        public class JavaSource {
            public static String platformString() { return "hi"; }
        }
        "#,
    );
    let (sf, _) = db.add_kotlin(
        r#"
        fun <T> id(x: T): T = x
        fun demo() {
            val s: String = id(JavaSource.platformString())
        }
        "#,
    );
    db.seal_workspace();

    let func = find_fn(db.db(), sf, "demo");
    let facts = body_lowering_facts(db.db(), func);
    let id_call = local_init(db.db(), func, "s");
    assert!(facts.invocation(id_call).is_some());
    let arg = call_arg(db.db(), func, "id", 0);
    // Retyped call against target `String` records a single clean NullCheck
    // (either at the call result or on the argument) with no stale entries.
    let all_null_checks: Vec<_> = facts
        .coercions()
        .iter()
        .filter(|(_, c)| c.kind == CoercionKind::NullCheck)
        .collect();
    assert_eq!(
        all_null_checks.len(),
        1,
        "expected exactly one NullCheck after retyping, got {all_null_checks:?}"
    );
    let (expr, coercion) = all_null_checks[0];
    assert!(*expr == id_call || *expr == arg);
    assert_eq!(
        display_coercions(db.db(), true, [*coercion]),
        vec![(CoercionKind::NullCheck, "String!".into(), "String".into())]
    );
}

#[test]
fn body_lowering_facts_recomputes_on_body_edit() {
    let mut db = TestDb::new();
    let (sf, _) = db.add_java(
        r#"
        class A {
            int f(int x) {
                int y = x;
                return y;
            }
        }
        "#,
    );
    sf.set_collect_lowering_facts(db.db_mut()).to(true);
    db.seal_workspace();

    let func = find_fn(db.db(), sf, "f");
    let before = body_lowering_facts(db.db(), func);
    assert!(
        before.coercions().is_empty(),
        "int-to-int assignment has no coercions"
    );

    let updated = r#"
        class A {
            long f(int x) {
                long y = x;
                return y;
            }
        }
        "#;
    sf.set_text(db.db_mut())
        .to(SourceText::Loaded(Arc::from(updated)));
    sf.set_content_hash(db.db_mut())
        .to(vlie_core::ContentHash::of(updated));
    let func_after = find_fn(db.db(), sf, "f");
    let after = body_lowering_facts(db.db(), func_after);
    assert_eq!(
        display_coercions(
            db.db(),
            false,
            after.coercions_of(local_init(db.db(), func_after, "y"))
        ),
        vec![(CoercionKind::PrimitiveWidening, "int".into(), "long".into())]
    );
}

#[test]
fn kotlin_ignored_destructuring_component_types_do_not_record_calls() {
    let mut db = TestDb::new();
    db.add_kotlin(
        r#"
        package lib
        class PairValue
        class IgnoredPart
        operator fun PairValue.component1(): Int = 1
        operator fun PairValue.component2(): IgnoredPart = IgnoredPart()
        "#,
    );
    let (sf, _) = db.add_kotlin(
        r#"
        package app
        import lib.PairValue
        import lib.component1
        import lib.component2
        fun use(value: PairValue, read: (PairValue) -> Int): Int = read(value)
        fun local(value: PairValue): Int {
            val (first, _, _) = value
            return first
        }
        fun lambda(value: PairValue): Int = use(value) { (first, _, _) -> first }
        "#,
    );
    db.seal_workspace();
    let printer = TypePrinter::new(db.db()).with_kotlin_style(true);
    for name in ["local", "lambda"] {
        let func = find_fn(db.db(), sf, name);
        let hir = function_body(db.db(), func);
        let facts = body_lowering_facts(db.db(), func);
        let sites = hir.source_map.ignored_component_sites();
        assert_eq!(sites.len(), 2, "ignored sites of {name}");
        assert_eq!(
            facts
                .ignored_component_types
                .get(sites[0].receiver)
                .map(|&ty| printer.display_type(ty)),
            Some("IgnoredPart".to_owned()),
            "ignored component2 type of {name}",
        );
        assert!(
            facts
                .ignored_component_types
                .get(sites[1].receiver)
                .is_none(),
            "missing component3 type of {name}"
        );
        assert!(hir.body.exprs.iter().all(|(_, expr)| !matches!(expr,
            Expr::Call { method_name, .. } if method_name == "component2" || method_name == "component3"
        )), "ignored component calls in {name}");
        assert!(
            sites
                .iter()
                .all(|site| facts.invocation(site.receiver).is_none()),
            "ignored component invocation facts in {name}"
        );
    }
}
