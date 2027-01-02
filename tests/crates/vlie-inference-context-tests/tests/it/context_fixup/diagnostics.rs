// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What only the end of the walk can report, and the order of all reports.

use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::TypeName;
use vlie_inference_constraints::{Bound, BoundSource};
use vlie_inference_context::InferenceContext;
use vlie_inference_context::context::{PendingLocalSmartcast, UnstableSmartcast};
use vlie_inference_context::refinements::LocalRead;
use vlie_type_model::{InferTy, Type};

use super::{argument, box_class, int, java, kotlin, local, report};
use crate::support::{at, call_of, class_id, context, finished, open_variable};

const UNDECIDED: DiagnosticKind = DiagnosticKind::KNoInformationForTypeParameter;

const SOURCE: &str = "fun f() { first(); second() }
class Box<T>";

fn names(reports: &[Diagnostic]) -> Vec<String> {
    reports.iter().map(|report| report.args.join(" ")).collect()
}

/// Ask that the type parameters of the call of `name` be decided, each by its
/// index and name.
fn ask(ctx: &mut InferenceContext<'_>, name: &str, parameters: &[(usize, &str)]) {
    let call = call_of(ctx, name);
    let parameters = parameters
        .iter()
        .map(|(index, name)| (*index, smol_str::SmolStr::new(name)))
        .collect();
    ctx.kotlin_nested_no_information.insert(call, parameters);
}

fn give<'db>(ctx: &mut InferenceContext<'db>, name: &str, arguments: Vec<Type<'db>>) {
    let call = call_of(ctx, name);
    let owner = box_class(ctx);
    ctx.in_progress
        .method_type_args
        .insert(call, (owner, arguments));
}

/// A nested call may leave a type parameter to the call around it. One that
/// neither decided has no type.
#[test]
fn a_type_parameter_that_nothing_decided_is_reported() {
    let (db, file) = kotlin(SOURCE);
    let error = Type::new_error(&*db);
    for (name, arguments, decided) in [
        ("no arguments", None, false),
        ("too few arguments", Some(vec![int(&*db)]), false),
        ("an error", Some(vec![int(&*db), error]), false),
        ("a type", Some(vec![error, int(&*db)]), true),
    ] {
        let mut ctx = context(&*db, file, 0);
        ask(&mut ctx, "first", &[(1, "K")]);
        if let Some(arguments) = arguments {
            give(&mut ctx, "first", arguments);
        }
        let range = ctx.expr_range(call_of(&ctx, "first"));
        let result = finished(ctx);
        let expected = Diagnostic::with_args(UNDECIDED, range, [smol_str::SmolStr::new("K")]);
        let expected: &[Diagnostic] = if decided { &[] } else { &[expected] };
        assert_eq!(result.diagnostics[..], *expected, "{name}");
    }
}

/// The argument of a call that gave its variables to the call around it is
/// one of those variables until that call is complete. The variable of a call
/// that did not is a caller's, which decides it.
#[test]
fn a_variable_is_decided_by_the_call_that_owns_it() {
    let (db, file) = kotlin(SOURCE);
    for (committed, completed, decided) in [
        (true, false, false),
        (true, true, true),
        (false, false, true),
    ] {
        let mut ctx = context(&*db, file, 0);
        let call = call_of(&ctx, "first");
        ask(&mut ctx, "first", &[(0, "K")]);
        let variable = open_variable(&ctx, call);
        give(&mut ctx, "first", vec![variable]);
        let id = ctx.pcla.variable(call, 0);
        if committed {
            ctx.pcla.commit_candidate(&*db, call, &[], 1, &[]);
        }
        if completed {
            let bound = Bound::equal(int(&*db), BoundSource::Receiver);
            assert!(ctx.pcla.record(&*db, id, bound, call));
            ctx.pcla.complete(&[(id, int(&*db))]);
        }
        let reports = names(&finished(ctx).diagnostics);
        let expected: &[&str] = if decided { &[] } else { &["K"] };
        assert_eq!(
            reports, expected,
            "committed {committed}, completed {completed}"
        );
    }
}

/// A variable of the completion has an index below 256. A parameter after
/// those isn't taken for the one its index would wrap to.
#[test]
fn a_parameter_without_a_variable_is_decided_by_its_argument_alone() {
    let (db, file) = kotlin(SOURCE);
    for (index, reported) in [(0, false), (256, true)] {
        let mut ctx = context(&*db, file, 0);
        let call = call_of(&ctx, "first");
        ask(&mut ctx, "first", &[(index, "K")]);
        ctx.pcla.commit_candidate(&*db, call, &[], 1, &[]);
        ctx.pcla
            .complete(&[(ctx.pcla.variable(call, 0), int(&*db))]);
        assert_eq!(
            !finished(ctx).diagnostics.is_empty(),
            reported,
            "index {index}"
        );
    }
}

/// The calls in the order of the body, the parameters in that of their
/// declaration.
#[test]
fn undecided_parameters_are_reported_in_order() {
    let (db, file) = kotlin(SOURCE);
    for order in [["first", "second"], ["second", "first"]] {
        let mut ctx = context(&*db, file, 0);
        for name in order {
            let [key, value] = ["K", "V"].map(|parameter| format!("{name}.{parameter}"));
            ask(&mut ctx, name, &[(0, &key), (1, &value)]);
        }
        let expected = ["first.K", "first.V", "second.K", "second.V"];
        assert_eq!(names(&finished(ctx).diagnostics), expected, "{order:?}");
    }
}

/// javac's `Attr.visitParens` takes a value only. A name that stands for a
/// class is reported with its parentheses. A value and a class literal aren't.
#[test]
fn a_type_in_parentheses_is_reported_at_the_parentheses() {
    let source = "class A { void f(A a) { use((B).f(), (a).f(), (A).f(), (A.class).g()); } }
class B {}";
    let (db, file) = java(source);
    let mut ctx = context(&*db, file, 0);
    let base = vlie_hir_queries::body_base_offset(&*db, ctx.func);
    let class = class_id(&*db, file, "A");
    for name in ["A", "B"] {
        let name = at(&ctx, name);
        ctx.in_progress.record_type_name(name, class);
    }
    let literal = at(&ctx, "A.class");
    ctx.in_progress
        .type_names
        .insert(literal, TypeName::ClassLiteral(class));
    let result = finished(ctx);
    let reported: Vec<_> = result
        .diagnostics
        .iter()
        .map(|report| {
            assert_eq!(report.kind, DiagnosticKind::JIllegalParenthesizedExpression);
            source[report.range + base].trim()
        })
        .collect();
    assert_eq!(reported, ["(B)", "(A)"]);
}

/// The walk's own reports stand first. Those of its end follow: the undecided
/// type parameters, the broken smart casts of locals, and the reports no reader
/// of an unstable value settled, in the order of their reads.
#[test]
fn the_reports_of_the_end_follow_those_of_the_walk() {
    let source = "fun f() { var x: Any? = 1; first(); run { x = 2 }; use(x); last(x) }";
    for reversed in [false, true] {
        let (db, file) = kotlin(source);
        let mut ctx = context(&*db, file, 0);
        ctx.in_progress.diagnostics.extend([report(900), report(1)]);
        ask(&mut ctx, "first", &[(0, "K")]);
        let expr = argument(&ctx, "use");
        let cast = PendingLocalSmartcast {
            read_expr: expr,
            owner: ctx.func,
            binding: local(&*db, ctx.func, "x"),
            read: LocalRead {
                body: ctx.func,
                expr,
                scope: ctx.bwsm.scopes.scope_of(expr),
                at: ctx.expr_range(expr).start(),
                narrowed: None,
            },
            kind: DiagnosticKind::KCapturedVariableSmartcastImpossible,
            declared: int(&*db),
            narrowed: int(&*db),
            recorded_smart_cast: false,
            suppress_diagnostic: false,
        };
        ctx.in_progress.pending_local_smartcasts.insert(expr, cast);
        let mut unsettled = vec![(argument(&ctx, "use"), 500), (argument(&ctx, "last"), 20)];
        if reversed {
            unsettled.reverse();
        }
        for (read, at) in unsettled {
            let cast = UnstableSmartcast {
                declared: int(&*db),
                report: report(at),
            };
            ctx.in_progress.unstable_smartcasts.insert(read, cast);
        }
        let (first, read) = (ctx.expr_range(call_of(&ctx, "first")), ctx.expr_range(expr));
        let ranges: Vec<_> = finished(ctx)
            .diagnostics
            .iter()
            .map(|report| report.range.start())
            .collect();
        let at = rowan::TextSize::from;
        let expected = [at(900), at(1), first.start(), read.start(), at(500), at(20)];
        assert_eq!(ranges, expected, "reversed: {reversed}");
    }
}

/// A Java name in parentheses is reported after the walk's own reports.
#[test]
fn a_parenthesized_type_is_reported_after_the_walk() {
    let (db, file) = java("class A { void f() { (A).f(); } }");
    let mut ctx = context(&*db, file, 0);
    let name = at(&ctx, "A");
    ctx.in_progress
        .record_type_name(name, class_id(&*db, file, "A"));
    ctx.in_progress.diagnostics.push(report(900));
    ctx.in_progress
        .record_expr(name, InferTy::Resolved(int(&*db)));
    let kinds: Vec<_> = finished(ctx)
        .diagnostics
        .iter()
        .map(|report| report.kind)
        .collect();
    let parenthesized = DiagnosticKind::JIllegalParenthesizedExpression;
    assert_eq!(
        kinds,
        [
            DiagnosticKind::KMutablePropertySmartcastImpossible,
            parenthesized
        ]
    );
}
