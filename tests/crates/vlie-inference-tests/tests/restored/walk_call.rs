// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-inference-bodies/src/walk/call.rs`.

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::FunctionLoc;
use vlie_salsa::TestDb;

fn body_diagnostics(
    db: &dyn vlie_salsa::Db,
    sf: vlie_salsa::SourceFile,
    top_level: u32,
    member_index: u32,
) -> Vec<vlie_diagnostics::Diagnostic> {
    let func = FunctionLoc::of_member(
        db,
        sf.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(top_level),
        member_index,
    );
    crate::infer_compat::inference_cyclic(db, func)
        .diagnostics
        .to_vec()
}

#[test]
fn kotlin_fun_interface_sam_constructor_wrong_arity_emits_diagnostic() {
    let (mut db, sf) = TestDb::single_kotlin(
        "fun interface Action { fun run() }\n\
             fun zero() { Action() }\n\
             fun two() { Action({}, {}) }",
    );
    db.seal_workspace();
    let zero_diags = body_diagnostics(db.db(), sf, 1, 0);
    assert!(
        zero_diags
            .iter()
            .any(|d| d.kind == DiagnosticKind::KInvalidArgumentCount),
        "0-arg fun interface SAM constructor must emit K11002, got {zero_diags:?}"
    );
    let two_diags = body_diagnostics(db.db(), sf, 2, 0);
    assert!(
        two_diags
            .iter()
            .any(|d| d.kind == DiagnosticKind::KInvalidArgumentCount),
        "2-arg fun interface SAM constructor must emit K11002, got {two_diags:?}"
    );
}

#[test]
fn nested_diamonds_on_sibling_nested_classes_do_not_collide_ctor_owner() {
    let (mut db, sf) = TestDb::single_java(
        "class Outer {\n\
                 static class A<T> { A(T t) {} }\n\
                 static class B<U> { B(U u) {} }\n\
             }\n\
             class Use {\n\
                 Outer.A<Outer.B<String>> f(String s) {\n\
                     return new Outer.A<>(new Outer.B<>(s));\n\
                 }\n\
             }",
    );
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public final class String extends Object {}");
    db.seal_workspace();
    let diags = body_diagnostics(db.db(), sf, 1, 0);
    assert!(
        diags.is_empty(),
        "nested sibling diamonds must not collide on synthetic ctor_owner, got {diags:?}"
    );
}

#[test]
fn explicit_this_receiver_inline_self_recursion_reports_recursion_in_inline() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class C {\n\
                 inline fun f() { this.f() }\n\
             }",
    );
    db.seal_workspace();
    let diags = body_diagnostics(db.db(), sf, 0, 0);
    assert!(
        diags
            .iter()
            .any(|d| d.kind == DiagnosticKind::KRecursionInInline),
        "explicit `this.f()` in inline fun must report recursion in inline, got {diags:?}"
    );
}

#[test]
fn kotlin_explicit_type_arg_finalizes_nested_generic_branch_arg() {
    let (mut db, sf) = TestDb::single_kotlin(
        "interface MyList<out T>\n\
             class Item\n\
             class Ops {\n\
                 fun <E> emptyList(): MyList<E> = emptyList()\n\
             }\n\
             fun <T> take(x: T) {}\n\
             fun f(c: Boolean, ops: Ops) {\n\
                 take<MyList<Item>>(if (c) ops.emptyList() else ops.emptyList())\n\
             }",
    );
    db.seal_workspace();
    let diags = body_diagnostics(db.db(), sf, 4, 0);
    assert!(
        diags.is_empty(),
        "explicit type arg must finalize nested generic branch args without K10003, got {diags:?}"
    );
}

#[test]
fn kotlin_callback_context_prefers_applicable_constructor_before_recovery() {
    use vlie_hir_queries::Expr;
    use vlie_inference_bodies::worklist_walk::WorklistWalk;
    use vlie_inference_call_completion::invocation_and_lambda_attribution::call_candidates;
    use vlie_inference_context::state::CallCandidates;
    use vlie_inference_receiver_lookup::convention_receiver_context::body_context;
    use vlie_type_model::TypeKind;
    let (mut fixture, source) = TestDb::single_kotlin(
        "class Select(val callback: Int.() -> Int)
         fun Select(callback: (Int, Int) -> Int): Int = 0
         fun only(callback: Int.() -> Int): Int = 0
         fun caller() { Select { -> this }; Select { a, b -> a + b }; only { x: Int -> x } }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let func = vlie_hir_queries::file_functions(db, source).into_iter().find(|&func| {
        vlie_hir_queries::function_body(db, func).body.exprs.iter().any(|(_, expr)| matches!(expr, Expr::Call {method_name, ..} if method_name == "Select"))
    }).expect("caller body");
    let ctx = body_context(db, func).unwrap();
    let mut calls: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Call {
                method_name, args, ..
            } if method_name == "Select" || method_name == "only" => Some((id, method_name, args)),
            _ => None,
        })
        .collect();
    calls.sort_by_key(|(id, _, _)| ctx.expr_position(*id));
    assert_eq!(calls.len(), 3);
    for (index, (id, name, args)) in calls.into_iter().enumerate() {
        let CallCandidates::Functions(candidates) =
            call_candidates::<WorklistWalk>(&ctx, id, None, name, args, &[None])
        else {
            panic!("function or constructor candidate")
        };
        assert_eq!(candidates.len(), 1);
        let TypeKind::Function {
            receiver, params, ..
        } = candidates[0].params[0].kind(db)
        else {
            panic!("functional parameter")
        };
        assert_eq!(receiver.is_some(), index != 1);
        assert_eq!(params.len(), if index == 1 { 2 } else { 0 });
    }
}

#[test]
fn java_poly_callback_recovery_reports_descriptor_congruence() {
    let (mut fixture, source) = TestDb::single_java(
        "interface Action { void apply(int x); }
         interface Reader { int apply(int x); }
         class C {
             static void run(Action a) {}
             static void read(Reader r) {}
             void check(boolean b, int n) {
                 run(b ? x -> { if(b) return; return x; } : x -> {});
                 run(switch(n) { case 0 -> x -> { if(b) return; return x; }; default -> x -> {}; });
                 read(b ? (int x) -> { if(b) return; return x; } : x -> x);
                 read(switch(n) { case 0 -> (int x) -> { if(b) return; return x; }; default -> x -> x; });
                 generic(b ? x -> { if(b) return; return x; } : x -> {}, 1);
                 genericRead(b ? x -> { if(b) return; return x; } : x -> x, 1);
             }
             static <T> void generic(Action a, T t) {}
             static <T> void genericRead(Reader r, T t) {}
         }",
    );
    fixture.seal_workspace();
    let diags = body_diagnostics(fixture.db(), source, 2, 2);
    for kind in [
        DiagnosticKind::LambdaReturnsValueForVoid,
        DiagnosticKind::LambdaMissingReturnValue,
        DiagnosticKind::LambdaBodyNeitherValueNorVoidCompatible,
    ] {
        assert_eq!(
            diags.iter().filter(|d| d.kind == kind).count(),
            3,
            "{kind:?}: {diags:?}"
        );
    }
}

#[test]
fn kotlin_extension_lambda_values_and_branch_arguments_keep_explicit_receiver_parameter() {
    let (mut fixture, source) = TestDb::single_kotlin(
        "fun take(f: Int.() -> Int) {}
         fun check(b: Boolean) {
             val direct: Int.() -> Int = { n -> n }
             val branch: Int.() -> Int = if (b) { { n -> n } } else { { this } }
             take(if (b) { { n -> n } } else { { this } })
             take { n: Int -> n }
         }",
    );
    fixture.seal_workspace();
    let diags = body_diagnostics(fixture.db(), source, 1, 0);
    assert_eq!(
        diags.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [DiagnosticKind::KInapplicableCandidate],
        "{diags:?}",
    );
}

#[test]
fn kotlin_empty_callback_parameter_list_reports_arity_and_body_errors() {
    let (mut fixture, source) = TestDb::single_kotlin(
        "fun take(f: (Int) -> Int) {}
         fun check() { take { -> it } }",
    );
    fixture.seal_workspace();
    let diags = body_diagnostics(fixture.db(), source, 1, 0);
    assert_eq!(diags.len(), 2, "{diags:?}");
    assert!(
        diags
            .iter()
            .any(|d| d.kind == DiagnosticKind::KInapplicableCandidate)
    );
    assert!(
        diags
            .iter()
            .any(|d| d.kind == DiagnosticKind::KUnresolvedReference)
    );
}
