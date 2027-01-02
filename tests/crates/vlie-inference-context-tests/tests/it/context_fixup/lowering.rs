// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the extraction of lowering facts reads of the finished walk.

use vlie_hir_queries::{ExprId, MemberId};
use vlie_inference_context::InferenceContext;
use vlie_inference_context::context::{
    CallableRefMeta, Invocation, KotlinInvocationFact, LambdaReceiver, ValidConversion,
};
use vlie_inference_context::state::{BodyLoweringFacts, LoweringFactsInput};
use vlie_type_model::{InferTy, Type, TypeArg};
use vlie_type_relations::functional::SamRule;

use super::{argument, boolean, boxed, int, java, kotlin, local, solve};
use crate::support::{at, call_of, class_id, context, finished, open_variable};

const SOURCE: &str = "fun f() { var x = 1; open(); val g = { x = 2 }; use(x); first(); second() }
class Box<T> { fun function() {} }";

/// Finish `ctx` with lowering facts, from an input that `read` looks at.
fn read_input<'db>(
    mut ctx: InferenceContext<'db>,
    discarded: Vec<ExprId<'db>>,
    read: impl FnOnce(LoweringFactsInput<'_, 'db>),
) {
    ctx.record_lowering_facts = true;
    let mut facts = BodyLoweringFacts::empty();
    // An entry that the extraction alone makes, which the caller gets back.
    let mark = ctx.bwsm.body.exprs.iter().next().expect("an expression").0;
    facts.argument_targets = Box::new([(mark, int(ctx.db))]);
    let expected = facts.clone();
    let (_, found) = ctx.fixup_with_lowering_facts(
        Vec::new(),
        |_, _| discarded,
        |input| {
            read(input);
            facts
        },
    );
    assert!(found.expect("the lowering facts") == expected);
}

/// Checking a body needs no lowering facts. They are extracted only for a
/// caller that asks, and never published as part of the result.
#[test]
fn lowering_facts_are_extracted_on_request_alone() {
    let (db, file) = kotlin(SOURCE);
    for asked in [false, true] {
        let mut ctx = context(&*db, file, 0);
        ctx.record_lowering_facts = asked;
        let mut extracted = false;
        let (result, facts) = ctx.fixup_with_lowering_facts(
            Vec::new(),
            |_, _| Vec::new(),
            |_| {
                extracted = true;
                BodyLoweringFacts::empty()
            },
        );
        assert_eq!((extracted, facts.is_some()), (asked, asked));
        assert!(result == finished(context(&*db, file, 0)));
    }
}

/// The extraction reads the published types, the solutions behind them and the
/// declarations that naming the members has read.
#[test]
fn the_extraction_reads_what_the_result_has() {
    let (db, file) = kotlin(SOURCE);
    let class = class_id(&*db, file, "Box");
    let mut ctx = context(&*db, file, 0);
    let (open, first) = (call_of(&ctx, "open"), call_of(&ctx, "first"));
    solve(&mut ctx, open, int(&*db));
    let variable = ctx.pcla.variable(open, 0);
    let recorded = boxed(&ctx, TypeArg::Invariant(open_variable(&ctx, open)));
    ctx.in_progress
        .record_expr(first, InferTy::Resolved(recorded));
    ctx.in_progress
        .call_resolutions
        .insert(first, Some((class, 0)));
    let published = boxed(&ctx, TypeArg::Invariant(int(&*db)));
    let (view, body) = (ctx.view, ctx.bwsm.clone());
    read_input(ctx, vec![open], |input| {
        assert_eq!(input.file, file.file_id(&*db));
        assert!(input.view == view && std::ptr::eq(input.body, &raw const body.body));
        assert_eq!(input.expr_types.len(), body.body.exprs.len());
        assert_eq!(
            input.expr_types[first.into_raw().into_u32() as usize],
            Some(published)
        );
        assert_eq!(input.solved_postponed.get(&variable), Some(&int(&*db)));
        assert_eq!(input.solved_postponed.len(), 1);
        let arguments = input.method_type_args.get(open).expect("the arguments");
        assert_eq!(arguments.args[..], [int(&*db)]);
        assert!(input.members.contains_key(&class));
        assert_eq!(input.discarded_lambda_values, [open]);
    });
}

/// The conversion rule is that of the language the body is written in.
#[test]
fn the_extraction_converts_lambdas_as_the_body_does() {
    let (db, file) = kotlin(SOURCE);
    read_input(context(&*db, file, 0), vec![], |input| {
        assert!(matches!(
            input.sam_rule,
            SamRule::Kotlin | SamRule::KotlinUnsealed
        ));
    });
    let (db, file) = java("class A { void f() {} }");
    read_input(context(&*db, file, 0), vec![], |input| {
        assert_eq!(input.sam_rule, SamRule::Java);
    });
}

/// A smart cast that the end of the walk took back isn't one that lowering
/// casts for, and a write of a captured local has the type it was given.
#[test]
fn the_extraction_reads_the_settled_walk() {
    let (db, file) = kotlin(SOURCE);
    let mut ctx = context(&*db, file, 0);
    let write = at(&ctx, "x = 2");
    ctx.record_assignment_value(write, Some(InferTy::Resolved(int(&*db))));
    let read = argument(&ctx, "use");
    ctx.smart_casts.insert(read);
    let (body, binding) = (ctx.func, local(&*db, ctx.func, "x"));
    read_input(ctx, vec![], |input| {
        assert!(input.smart_casts.contains(&read));
        let [captured] = &input.captured_mutable_locals[..] else {
            panic!("one captured local");
        };
        assert_eq!(captured.binding, binding);
        let writes: Vec<_> = captured
            .writes
            .iter()
            .map(|write| (write.body, write.expr, write.value_type))
            .collect();
        assert_eq!(writes, [(body, write, Some(int(&*db)))]);
    });
}

fn java_invocation<'db>(member: MemberId<'db>, ty: Type<'db>) -> Invocation<'db> {
    Invocation {
        polymorphic_signature: true,
        member: (member.owner, member.index),
        vararg_element: Some(ty),
        method_type_params: None,
        signature_parameters: None,
        signature_result: None,
        unchecked_args: Vec::new(),
        unchecked_bound: false,
    }
}

fn kotlin_invocation<'db>(member: MemberId<'db>, ty: Type<'db>) -> KotlinInvocationFact<'db> {
    KotlinInvocationFact {
        member: (member.owner, member.index),
        is_constructor: false,
        vararg_element: None,
        signature_parameters: None,
        signature_result: Some(ty),
        extension_receiver: None,
        suspend: true,
        awaits_completion: false,
    }
}

/// Each table of the walk goes to the extraction's table of its name: no two
/// of the same type are mixed up.
#[test]
fn each_table_of_the_walk_reaches_the_extraction() {
    let (db, file) = kotlin(SOURCE);
    let member = MemberId::new(class_id(&*db, file, "Box"), 0);
    let mut ctx = context(&*db, file, 0);
    let (first, second) = (call_of(&ctx, "first"), call_of(&ctx, "second"));
    let (int, boolean) = (int(&*db), boolean(&*db));
    // A type for each table of plain types, which tells them apart.
    let nested = |depth: usize| {
        (0..depth).fold(int, |ty, _| {
            boxed(&context(&*db, file, 0), TypeArg::Invariant(ty))
        })
    };
    let java = java_invocation(member, int);
    ctx.in_progress.invocations.insert(first, java);
    let kotlin = kotlin_invocation(member, boolean);
    ctx.kotlin_invocations.insert(second, kotlin);
    ctx.intrinsic_signatures.insert(first, nested(1));
    ctx.polymorphic_cast_targets.insert(first, nested(2));
    ctx.in_progress.assignment_targets.insert(first, nested(3));
    ctx.functional_targets.insert(first, nested(4));
    ctx.lambda_targets.insert(first, nested(5));
    ctx.operator_targets.insert(first, nested(6));
    ctx.in_progress
        .contextual_integer_types
        .insert(first, nested(7));
    ctx.in_progress
        .raw_method_ref_qualifiers
        .insert(second, true);
    ctx.sam_conversions.insert(first, (int, boolean));
    ctx.smart_cast_declared_types.insert(second, (boolean, int));
    ctx.call_arg_targets.insert(first, vec![(second, boolean)]);
    let conversion = ValidConversion {
        target: boolean,
        constant_narrowing: true,
    };
    ctx.valid_conversions.insert(first, conversion);
    let reference = CallableRefMeta {
        property_mutable: Some(true),
        adapted: false,
        accepts_nullable_receiver: false,
    };
    ctx.kotlin_callable_refs.insert(second, reference);
    let name = smol_str::SmolStr::new("name");
    ctx.kotlin_reference_sites
        .insert(first, (Some(int), true, name.clone()));
    ctx.implicit_lambda_labels.insert(second, name.clone());
    let lambda = at(&ctx, "{ x = 2 }");
    let scope = ctx.bwsm.scopes.scope_of(at(&ctx, "x = 2"));
    let receiver = LambdaReceiver { lambda, ty: int };
    ctx.lambda_receiver_scopes.insert(scope, receiver);
    read_input(ctx, vec![], |input| {
        let java = &input.java_invocations[&first];
        assert_eq!(
            (java.member, java.vararg_element),
            ((member.owner, 0), Some(int))
        );
        let kotlin = &input.kotlin_invocations[&second];
        assert_eq!(
            (kotlin.member, kotlin.signature_result),
            ((member.owner, 0), Some(boolean))
        );
        let types = [
            &input.intrinsic_signatures,
            input.polymorphic_cast_targets,
            &input.assignment_targets,
            &input.functional_targets,
            &input.lambda_targets,
            &input.operator_targets,
            input.contextual_integer_types,
        ];
        for (depth, table) in (1..).zip(types) {
            assert_eq!(table.len(), 1, "table {depth}");
            assert_eq!(table.get(&first), Some(&nested(depth)), "table {depth}");
        }
        assert_eq!(input.raw_method_ref_qualifiers.get(&second), Some(&true));
        assert_eq!(input.sam_conversions[&first], (int, boolean));
        assert_eq!(input.smart_cast_declared_types[&second], (boolean, int));
        assert_eq!(input.call_arg_targets[&first], [(second, boolean)]);
        let conversion = input.valid_conversions[&first];
        assert!(conversion.target == boolean && conversion.constant_narrowing);
        assert_eq!(input.kotlin_callable_refs[&second], reference);
        assert_eq!(
            input.kotlin_reference_sites[&first],
            (Some(int), true, name.clone())
        );
        assert_eq!(input.implicit_lambda_labels[&second], name);
        let receiver = input.lambda_receiver_scopes[&scope];
        assert_eq!((receiver.lambda, receiver.ty), (lambda, int));
        assert!(input.reference_sites.is_empty());
    });
}
