// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for [`apply_attribution`], [`owner_of`], and [`waiting_arguments`].

use vlie_hir_queries::Expr;
use vlie_inference_candidate_mapping::java_argument_mapping::{
    Arguments, apply_attribution, owner_of, waiting_arguments,
};
use vlie_inference_context::state::{
    BranchResult, Joined, JoinedKind, JoinedLambda, JoinedReference, LambdaResult,
};
use vlie_inference_receiver_lookup::java_invocation_parts::{Added, Hop, placeholder};
use vlie_inference_type_attribution::java_postponed_arguments::Waiting;
use vlie_type_model::{Nullability, Type};

use super::{java_db, make_nested_call, make_solution};
use crate::common::{applied_ty, context_for, find_all_exprs_sorted, resolve_class};

#[test]
fn apply_attribution_outer_invocation_updates_pending_exact_joined_type_and_nothing() {
    let (db, sf) = java_db(
        "package p;\n\
         class C {\n\
             void m() {\n\
                 a(); b(); c();\n\
             }\n\
             void a() {} void b() {} void c() {}\n\
         }",
    );
    let ctx = context_for(db.db(), sf, 0, 0);
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "Integer"),
        &[],
        Nullability::Unknown,
    );
    let num_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "Number"),
        &[],
        Nullability::Unknown,
    );
    let err_ty = Type::new_error(db.db());
    let calls = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Call { .. }));
    assert_eq!(calls.len(), 3);

    let mut arguments = Arguments {
        formals: vec![str_ty, int_ty, num_ty],
        pairs: vec![(str_ty, err_ty), (int_ty, err_ty), (num_ty, err_ty)],
        exprs: calls.clone(),
        positions: vec![0, 1, 2],
        joined: vec![Joined {
            pair: 0,
            kind: JoinedKind::Lambda(JoinedLambda {
                params: None,
                results: vec![LambdaResult::Type(err_ty)],
            }),
        }],
        exact: vec![(0, str_ty)],
        pending: vec![(0, calls[0]), (1, calls[1]), (2, calls[2])],
    };

    // Added::Joined replaces any existing joined entry for the same pair and deduplicates exact.
    apply_attribution(
        &mut arguments,
        &[],
        0,
        calls[0],
        Added::Joined(JoinedKind::Lambda(JoinedLambda {
            params: Some(vec![str_ty]),
            results: vec![LambdaResult::Type(int_ty)],
        })),
        vec![(0, int_ty), (1, num_ty)],
    );
    assert_eq!(arguments.pending, vec![(1, calls[1]), (2, calls[2])]);
    assert_eq!(arguments.exact, vec![(0, str_ty), (1, num_ty)]);
    assert_eq!(arguments.joined.len(), 1);
    assert_eq!(arguments.joined[0].pair, 0);
    match &arguments.joined[0].kind {
        JoinedKind::Lambda(lam) => {
            assert_eq!(lam.params, Some(vec![str_ty]));
            assert_eq!(lam.results.len(), 1);
        }
        other => panic!("expected JoinedKind::Lambda, got {other:?}"),
    }

    // Added::Type writes `pairs[pair].1`.
    apply_attribution(
        &mut arguments,
        &[],
        1,
        calls[1],
        Added::Type(int_ty),
        vec![(2, int_ty)],
    );
    assert_eq!(arguments.pairs[1], (int_ty, int_ty));
    assert_eq!(arguments.pending, vec![(2, calls[2])]);
    assert_eq!(arguments.exact, vec![(0, str_ty), (1, num_ty), (2, int_ty)]);

    // Added::Nothing removes from pending and records fixed without touching pairs or joined.
    apply_attribution(
        &mut arguments,
        &[],
        2,
        calls[2],
        Added::Nothing,
        vec![(3, str_ty)],
    );
    assert!(arguments.pending.is_empty());
    assert_eq!(arguments.pairs[2], (num_ty, err_ty));
    assert_eq!(arguments.joined.len(), 1);
    assert_eq!(arguments.exact.len(), 4);

    // Out-of-bounds pair for Added::Type does not panic.
    apply_attribution(
        &mut arguments,
        &[],
        99,
        calls[0],
        Added::Type(str_ty),
        Vec::new(),
    );
    assert_eq!(arguments.pairs.len(), 3);
}

#[test]
fn apply_attribution_nested_paths_and_invalid_paths_are_safe() {
    let (db, sf) = java_db(
        "package p;\n\
         class C {\n\
             void m() {\n\
                 a(); b(); c(); d();\n\
             }\n\
             void a() {} void b() {} void c() {} void d() {}\n\
         }",
    );
    let ctx = context_for(db.db(), sf, 0, 0);
    let owner = resolve_class(db.db(), "p", "C");
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "Integer"),
        &[],
        Nullability::Unknown,
    );
    let err_ty = Type::new_error(db.db());
    let calls = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Call { .. }));
    assert_eq!(calls.len(), 4);

    let leaf_call = make_nested_call(
        calls[2],
        owner,
        vec![vec![]],
        vec![(str_ty, err_ty)],
        Vec::new(),
        int_ty,
        vec![(0, calls[3])],
    );
    let middle_lambda = Joined {
        pair: 0,
        kind: JoinedKind::Lambda(JoinedLambda {
            params: None,
            results: vec![
                LambdaResult::Type(str_ty),
                LambdaResult::Call(Box::new(leaf_call)),
            ],
        }),
    };
    let outer_nested = make_nested_call(
        calls[0],
        owner,
        vec![vec![]],
        vec![(str_ty, err_ty), (int_ty, err_ty)],
        vec![middle_lambda],
        str_ty,
        vec![(1, calls[1])],
    );
    let mut arguments = Arguments {
        formals: vec![str_ty],
        pairs: vec![(str_ty, err_ty)],
        exprs: vec![calls[0]],
        positions: vec![0],
        joined: vec![Joined {
            pair: 0,
            kind: JoinedKind::Call(Box::new(outer_nested)),
        }],
        exact: Vec::new(),
        pending: Vec::new(),
    };

    // Invalid paths must be no-ops:
    // 1. Out-of-bounds joined index
    apply_attribution(
        &mut arguments,
        &[Hop {
            joined: 5,
            result: None,
        }],
        0,
        calls[1],
        Added::Type(str_ty),
        vec![(0, str_ty)],
    );
    // 2. result: Some(_) on a JoinedKind::Call
    apply_attribution(
        &mut arguments,
        &[Hop {
            joined: 0,
            result: Some(0),
        }],
        0,
        calls[1],
        Added::Type(str_ty),
        vec![(0, str_ty)],
    );
    // 3. result: None on a JoinedKind::Lambda
    apply_attribution(
        &mut arguments,
        &[
            Hop {
                joined: 0,
                result: None,
            },
            Hop {
                joined: 0,
                result: None,
            },
        ],
        0,
        calls[3],
        Added::Type(str_ty),
        vec![(0, str_ty)],
    );
    // 4. result pointing to LambdaResult::Type instead of Call
    apply_attribution(
        &mut arguments,
        &[
            Hop {
                joined: 0,
                result: None,
            },
            Hop {
                joined: 0,
                result: Some(0),
            },
        ],
        0,
        calls[3],
        Added::Type(str_ty),
        vec![(0, str_ty)],
    );

    // Nothing should have changed from the invalid paths.
    assert_eq!(waiting_arguments(&arguments).len(), 2);

    // Now apply to the 1-hop nested call's pending arg.
    apply_attribution(
        &mut arguments,
        &[Hop {
            joined: 0,
            result: None,
        }],
        1,
        calls[1],
        Added::Type(int_ty),
        vec![(0, str_ty)],
    );

    // Apply to the 2-hop (call -> lambda result[1] -> leaf_call) pending arg.
    apply_attribution(
        &mut arguments,
        &[
            Hop {
                joined: 0,
                result: None,
            },
            Hop {
                joined: 0,
                result: Some(1),
            },
        ],
        0,
        calls[3],
        Added::Joined(JoinedKind::MethodRef(JoinedReference::Signature {
            params: Box::new([str_ty]),
            ret: int_ty,
        })),
        vec![(0, int_ty)],
    );

    assert!(waiting_arguments(&arguments).is_empty());
    let JoinedKind::Call(outer) = &arguments.joined[0].kind else {
        panic!("expected outer Call");
    };
    assert_eq!(outer.pairs[1], (int_ty, int_ty));
    assert_eq!(outer.exact, vec![(0, str_ty)]);
    let JoinedKind::Lambda(lam) = &outer.joined[0].kind else {
        panic!("expected nested Lambda");
    };
    let LambdaResult::Call(leaf) = &lam.results[1] else {
        panic!("expected leaf Call");
    };
    assert_eq!(leaf.exact, vec![(0, int_ty)]);
    assert_eq!(leaf.joined.len(), 1);
    assert!(matches!(
        leaf.joined[0].kind,
        JoinedKind::MethodRef(JoinedReference::Signature { .. })
    ));
}

#[test]
fn owner_of_resolves_outer_nested_lambda_hop_and_fallbacks() {
    let (db, sf) = java_db(
        "package p;\n\
         class C {\n\
             void m() {\n\
                 a(); b(); c();\n\
             }\n\
             void a() {} void b() {} void c() {}\n\
         }",
    );
    let ctx = context_for(db.db(), sf, 0, 0);
    let outer_owner = resolve_class(db.db(), "p", "C");
    let nested_owner = resolve_class(db.db(), "java.util", "List");
    let deep_owner = resolve_class(db.db(), "java.util", "Map");
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "Integer"),
        &[],
        Nullability::Unknown,
    );
    let obj_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "Object"),
        &[],
        Nullability::Unknown,
    );
    let err_ty = Type::new_error(db.db());
    let calls = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Call { .. }));

    let deep_call = make_nested_call(
        calls[2],
        deep_owner,
        vec![vec![], vec![]],
        vec![(int_ty, err_ty)],
        Vec::new(),
        obj_ty,
        Vec::new(),
    );
    let nested_call = make_nested_call(
        calls[1],
        nested_owner,
        vec![vec![]],
        vec![(str_ty, err_ty)],
        vec![Joined {
            pair: 0,
            kind: JoinedKind::Lambda(JoinedLambda {
                params: None,
                results: vec![LambdaResult::Call(Box::new(deep_call))],
            }),
        }],
        int_ty,
        Vec::new(),
    );
    // Intentionally have 1 formal and 2 pairs on outer to test fallback from `formals` -> `pairs` -> `Error`.
    let arguments = Arguments {
        formals: vec![str_ty],
        pairs: vec![(str_ty, err_ty), (int_ty, err_ty)],
        exprs: vec![calls[0], calls[1]],
        positions: vec![0, 1],
        joined: vec![Joined {
            pair: 0,
            kind: JoinedKind::Call(Box::new(nested_call)),
        }],
        exact: Vec::new(),
        pending: Vec::new(),
    };
    let sol = make_solution(
        vec![Some(str_ty), None],
        vec![Some(str_ty), Some(obj_ty)],
        vec![(calls[1], vec![Some(int_ty)])],
    );

    // 1. Empty path, pair in `formals`.
    let w0 = Waiting {
        path: Vec::new(),
        pair: 0,
        arg: calls[0],
    };
    let o0 = owner_of(db.db(), &arguments, &w0, outer_owner, 2, &sol);
    assert_eq!(o0.call, None);
    assert_eq!(o0.owner, outer_owner);
    assert_eq!(o0.count, 2);
    assert_eq!(o0.formal, str_ty);
    assert_eq!(o0.solved, vec![Some(str_ty), None]);
    assert_eq!(o0.resolved, vec![Some(str_ty), Some(obj_ty)]);

    // 2. Empty path, pair past `formals` falls back to `pairs[1].0`.
    let w1 = Waiting {
        path: Vec::new(),
        pair: 1,
        arg: calls[1],
    };
    let o1 = owner_of(db.db(), &arguments, &w1, outer_owner, 2, &sol);
    assert_eq!(o1.formal, int_ty);

    // 3. Empty path, pair past both `formals` and `pairs` falls back to `Error`.
    let w2 = Waiting {
        path: Vec::new(),
        pair: 5,
        arg: calls[0],
    };
    let o2 = owner_of(db.db(), &arguments, &w2, outer_owner, 2, &sol);
    assert_eq!(o2.formal, err_ty);

    // 4. Direct nested call hop: pair 0 reads `c.pairs[0].0`, `sol.nested` hit.
    let w_nested = Waiting {
        path: vec![Hop {
            joined: 0,
            result: None,
        }],
        pair: 0,
        arg: calls[1],
    };
    let o_nested = owner_of(db.db(), &arguments, &w_nested, outer_owner, 2, &sol);
    assert_eq!(o_nested.call, Some(calls[1]));
    assert_eq!(o_nested.owner, nested_owner);
    assert_eq!(o_nested.count, 1);
    assert_eq!(o_nested.formal, str_ty);
    assert_eq!(o_nested.solved, vec![Some(int_ty)]);
    assert_eq!(o_nested.resolved, vec![Some(int_ty)]);

    // 5. Nested call with pair out of bounds falls back to `c.ret`.
    let w_nested_oob = Waiting {
        path: vec![Hop {
            joined: 0,
            result: None,
        }],
        pair: 4,
        arg: calls[1],
    };
    let o_nested_oob = owner_of(db.db(), &arguments, &w_nested_oob, outer_owner, 2, &sol);
    assert_eq!(o_nested_oob.formal, int_ty);

    // 6. Deep hop through lambda result: `calls[2]` absent from `sol.nested` -> empty solved/resolved.
    let w_deep = Waiting {
        path: vec![
            Hop {
                joined: 0,
                result: None,
            },
            Hop {
                joined: 0,
                result: Some(0),
            },
        ],
        pair: 0,
        arg: calls[2],
    };
    let o_deep = owner_of(db.db(), &arguments, &w_deep, outer_owner, 2, &sol);
    assert_eq!(o_deep.call, Some(calls[2]));
    assert_eq!(o_deep.owner, deep_owner);
    assert_eq!(o_deep.count, 2);
    assert_eq!(o_deep.formal, int_ty);
    assert!(o_deep.solved.is_empty());
    assert!(o_deep.resolved.is_empty());

    // 7. Unresolvable non-empty path falls back to outer owner.
    let w_bad = Waiting {
        path: vec![Hop {
            joined: 9,
            result: None,
        }],
        pair: 0,
        arg: calls[0],
    };
    let o_bad = owner_of(db.db(), &arguments, &w_bad, outer_owner, 2, &sol);
    assert_eq!(o_bad.call, None);
    assert_eq!(o_bad.owner, outer_owner);
    assert_eq!(o_bad.formal, str_ty);
}

#[test]
fn waiting_arguments_collects_outer_nested_and_lambda_nested_in_order() {
    let (db, sf) = java_db(
        "package p;\n\
         class C {\n\
             void m() {\n\
                 a(); b(); c(); d(); e();\n\
             }\n\
             void a() {} void b() {} void c() {} void d() {} void e() {}\n\
         }",
    );
    let ctx = context_for(db.db(), sf, 0, 0);
    let owner = resolve_class(db.db(), "p", "C");
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let calls = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Call { .. }));
    assert_eq!(calls.len(), 5);

    // Empty arguments yield empty waiting list.
    let empty = Arguments {
        formals: Vec::new(),
        pairs: Vec::new(),
        exprs: Vec::new(),
        positions: Vec::new(),
        joined: Vec::new(),
        exact: Vec::new(),
        pending: Vec::new(),
    };
    assert!(waiting_arguments(&empty).is_empty());

    let t0 = placeholder(db.db(), owner, 0);
    let innermost = make_nested_call(
        calls[3],
        owner,
        vec![vec![]],
        vec![(t0, str_ty)],
        Vec::new(),
        t0,
        vec![(0, calls[4])],
    );
    let mid_call = make_nested_call(
        calls[1],
        owner,
        vec![vec![]],
        vec![(t0, str_ty)],
        vec![Joined {
            pair: 0,
            kind: JoinedKind::Lambda(JoinedLambda {
                params: None,
                results: vec![
                    LambdaResult::Type(str_ty),
                    LambdaResult::Call(Box::new(innermost)),
                ],
            }),
        }],
        t0,
        vec![(0, calls[2])],
    );
    let arguments = Arguments {
        formals: vec![str_ty],
        pairs: vec![(str_ty, str_ty)],
        exprs: vec![calls[0]],
        positions: vec![0],
        joined: vec![
            Joined {
                pair: 0,
                kind: JoinedKind::MethodRef(JoinedReference::Signature {
                    params: Box::new([]),
                    ret: str_ty,
                }),
            },
            Joined {
                pair: 1,
                kind: JoinedKind::Branches(vec![BranchResult {
                    value: LambdaResult::Type(str_ty),
                    nullable_target: false,
                }]),
            },
            Joined {
                pair: 2,
                kind: JoinedKind::Call(Box::new(mid_call)),
            },
        ],
        exact: Vec::new(),
        pending: vec![(0, calls[0])],
    };

    let waiting = waiting_arguments(&arguments);
    assert_eq!(waiting.len(), 3);

    // 1. Direct outer pending entry.
    assert!(waiting[0].path.is_empty());
    assert_eq!(waiting[0].pair, 0);
    assert_eq!(waiting[0].arg, calls[0]);

    // 2. Pending entry in `mid_call` at joined index 2.
    assert_eq!(waiting[1].path.len(), 1);
    assert_eq!(waiting[1].path[0].joined, 2);
    assert_eq!(waiting[1].path[0].result, None);
    assert_eq!(waiting[1].pair, 0);
    assert_eq!(waiting[1].arg, calls[2]);

    // 3. Pending entry in `innermost` inside `mid_call`'s lambda result[1].
    assert_eq!(waiting[2].path.len(), 2);
    assert_eq!(waiting[2].path[0].joined, 2);
    assert_eq!(waiting[2].path[0].result, None);
    assert_eq!(waiting[2].path[1].joined, 0);
    assert_eq!(waiting[2].path[1].result, Some(1));
    assert_eq!(waiting[2].pair, 0);
    assert_eq!(waiting[2].arg, calls[4]);
}
