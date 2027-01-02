// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use la_arena::Arena;

use vlie_hir_model::*;

fn new_db() -> vlie_salsa::VlieDatabase {
    vlie_salsa::VlieDatabase::new()
}

#[test]
fn expr_set_finds_members_lowered_in_any_order() {
    let id =
        |raw: u32| -> ExprId<'static> { la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(raw)) };
    let set = ExprSet::from(vec![id(40), id(3), id(17), id(3), id(9000)]);
    for member in [3, 17, 40, 9000] {
        assert!(set.contains(&id(member)), "{member} is a member");
    }
    for other in [0, 4, 18, 41, 8999, 9001] {
        assert!(!set.contains(&id(other)), "{other} is not a member");
    }
    assert!(!ExprSet::default().contains(&id(0)));
}

/// REQ-2602: all primary diagnostic positions move with the body's
/// declaration, while a related location retains its own file anchor.
#[test]
fn body_diagnostic_projection_preserves_related_location() {
    use rowan::{TextRange, TextSize};
    use vlie_diagnostics::{Diagnostic, DiagnosticKind, TextReplacement};

    let base = TextSize::from(100);
    let range = TextRange::new(103.into(), 108.into());
    let related_range = TextRange::new(12.into(), 16.into());
    let original = Diagnostic::new(DiagnosticKind::TypeMismatch, range)
        .with_reported_at(105.into())
        .with_suppression_at(101.into())
        .with_checked_at(109.into())
        .with_replacement(TextReplacement {
            range,
            text: "42".into(),
            title: "Replace initializer".into(),
            names: Box::new([]),
        })
        .with_related(FileId::new(2), related_range, "Related declaration");
    let mut map = BodySourceMap::default();
    map.diagnostics.push(original.clone());
    let mut body = BodyWithSourceMap {
        body: Body::default(),
        source_map: map,
        scopes: BodyScopes::empty(),
    };
    body.make_relative(base);
    let map = &body.source_map;
    let relative = &map.diagnostics()[0];
    assert_eq!(relative.range, range - base);
    assert_eq!(relative.reported_at(), TextSize::from(5));
    assert_eq!(relative.suppression_offset(), TextSize::from(1));
    assert_eq!(relative.checked_at(), Some(TextSize::from(9)));
    assert_eq!(relative.replacement().unwrap().range, range - base);
    assert_eq!(relative.related(), original.related());
    assert_eq!(map.diagnostics_at(base).next(), Some(original.clone()));

    let shift = TextSize::from(20);
    let moved = map.diagnostics_at(base + shift).next().unwrap();
    assert_eq!(moved.range, range + shift);
    assert_eq!(moved.reported_at(), original.reported_at() + shift);
    assert_eq!(
        moved.suppression_offset(),
        original.suppression_offset() + shift
    );
    assert_eq!(
        moved.checked_at(),
        original.checked_at().map(|at| at + shift)
    );
    assert_eq!(moved.replacement().unwrap().range, range + shift);
    assert_eq!(moved.related(), original.related());
}

#[test]
fn def_id_stays_compact() {
    assert!(
        std::mem::size_of::<DefId<'static>>() <= 16,
        "DefId grew to {} bytes",
        std::mem::size_of::<DefId<'static>>()
    );
}

#[test]
fn sparse_map_retains_latest_value_for_duplicate_key() {
    let high: ExprId<'static> = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(500));
    let low: ExprId<'static> = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(3));
    let map = SparseMap::from_entries(vec![(high, 20u32), (low, 10u32), (high, 30u32)]);
    assert_eq!(map.len(), 2);
    assert_eq!(map.get(low), Some(&10));
    assert_eq!(map.get(high), Some(&30));
    let missing: ExprId<'static> = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(42));
    assert_eq!(map.get(missing), None);
}

#[test]
fn validate_body_clean_body() {
    let mut body = Body::default();
    let x = body.bindings.alloc(Binding {
        name: "x".into(),
        is_mutable: false,
        annotations: Box::new([]),
    });
    let param = body.pats.alloc(Pat::Bind {
        binding: x,
        subpat: None,
    });
    body.params = Box::new([param]);
    let value = body.exprs.alloc(Expr::LocalRef(x));
    let one = body.exprs.alloc(Expr::Literal(Literal {
        kind: LiteralKind::Int(1),
    }));
    let sum = body.exprs.alloc(Expr::BinaryOp {
        lhs: value,
        rhs: one,
        op: BinaryOp::Add,
    });
    let ret = body.exprs.alloc(Expr::Return {
        value: Some(sum),
        target: None,
    });
    let stmt = body.stmts.alloc(Stmt::Expr(ret));
    body.body_expr = Some(body.exprs.alloc(Expr::Block {
        stmts: Box::new([stmt]),
        tail: None,
        label: None,
    }));
    let violations = validate_body(&body);
    assert!(
        violations.is_empty(),
        "clean body should have no violations: {violations:?}"
    );
}

#[test]
fn validate_body_detects_dangling_expr_id() {
    // Construct a body with a StmtId pointing to an ExprId that's out of range.
    let mut exprs: Arena<Expr<'static>> = Arena::default();
    let e0 = exprs.alloc(Expr::Missing);
    let pats: Arena<Pat<'static>> = Arena::default();
    let mut stmts: Arena<Stmt<'static>> = Arena::default();
    // Stmt points at ExprId index 99 — well beyond exprs.len() == 1
    let dangling: ExprId<'static> = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(99));
    stmts.alloc(Stmt::Expr(dangling));
    let body = Body {
        exprs,
        pats,
        stmts,
        body_expr: Some(e0),
        ..Body::default()
    };
    let violations = validate_body(&body);
    assert!(
        !violations.is_empty(),
        "dangling ExprId in stmt should be detected"
    );
    assert!(violations[0].contains("ExprId"), "should mention ExprId");
}

#[test]
fn validate_body_detects_safe_call_with_wrong_target() {
    let mut exprs: Arena<Expr<'static>> = Arena::default();
    let receiver = exprs.alloc(Expr::Missing);
    let call = exprs.alloc(Expr::Missing);
    let safe = exprs.alloc(Expr::SafeCall { receiver, call });
    let body = Body {
        exprs,
        body_expr: Some(safe),
        ..Body::default()
    };
    let violations = validate_body(&body);
    assert_eq!(violations.len(), 1, "{violations:?}");
    assert!(violations[0].contains("SafeCall"), "{violations:?}");
}

#[test]
fn validate_body_detects_safe_call_whose_selector_reads_another_receiver() {
    let mut exprs: Arena<Expr<'static>> = Arena::default();
    let receiver = exprs.alloc(Expr::Missing);
    let other = exprs.alloc(Expr::Missing);
    let call = exprs.alloc(Expr::FieldAccess {
        receiver: other,
        name: "p".into(),
    });
    let safe = exprs.alloc(Expr::SafeCall { receiver, call });
    let body = Body {
        exprs,
        body_expr: Some(safe),
        ..Body::default()
    };
    let violations = validate_body(&body);
    assert_eq!(violations.len(), 1, "{violations:?}");
    assert!(
        violations[0].contains("must be Call or FieldAccess on its receiver"),
        "{violations:?}"
    );
}

/// The violations of a body holding the safe call of `x?.(f)()`, whose
/// selector is a call `name` on `f` with the first argument `argument` gives
/// for `x` and `f`.
fn value_invocation_violations(
    name: &str,
    argument: impl FnOnce(ExprId<'static>, ExprId<'static>) -> Expr<'static>,
) -> Vec<String> {
    let mut exprs: Arena<Expr<'static>> = Arena::default();
    let receiver = exprs.alloc(Expr::Missing);
    let function = exprs.alloc(Expr::Missing);
    let passed = exprs.alloc(argument(receiver, function));
    let call = exprs.alloc(Expr::Call {
        receiver: Some(function),
        method_name: name.into(),
        args: Box::new([passed]),
        arg_names: Box::new([None]),
        type_args: Box::new([]),
        outer: None,
    });
    let safe = exprs.alloc(Expr::SafeCall { receiver, call });
    validate_body(&Body {
        exprs,
        body_expr: Some(safe),
        ..Body::default()
    })
}

#[test]
fn validate_body_accepts_only_an_invoke_that_passes_the_safe_receiver() {
    let valid = value_invocation_violations("invoke", |x, _| Expr::NotNullAssert(x));
    assert!(valid.is_empty(), "{valid:?}");

    for (case, violations) in [
        (
            "another name",
            value_invocation_violations("other", |x, _| Expr::NotNullAssert(x)),
        ),
        (
            "another value passed",
            value_invocation_violations("invoke", |_, f| Expr::NotNullAssert(f)),
        ),
        (
            "no assertion",
            value_invocation_violations("invoke", |_, _| Expr::Missing),
        ),
    ] {
        assert_eq!(violations.len(), 1, "{case}: {violations:?}");
        assert!(
            violations[0].contains("SafeCall target"),
            "{case}: {violations:?}"
        );
    }
}

#[test]
fn safe_selector_is_none_for_an_id_outside_the_arena() {
    let mut exprs: Arena<Expr<'static>> = Arena::default();
    let receiver = exprs.alloc(Expr::Missing);
    let body = Body {
        exprs,
        ..Body::default()
    };
    let dangling: ExprId<'static> = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(99));
    assert_eq!(body.safe_selector(receiver, dangling), None);
}

/// Each `BodyOwner` interns to a body whose owner, member, annotations and
/// scope read back as written, and the same address interns to one body.
#[test]
fn body_owner_reads_back_from_function_loc() {
    let db = new_db();
    let file = FileId::new(1);
    let class = ItemLoc::top_level(0);

    let member = FunctionLoc::of_member(&db, file, class.clone(), 3);
    assert_eq!(member.owner(&db), BodyOwner::Member(3));
    assert_eq!(member.member(&db), Some(3));
    assert_eq!(member.annotated(&db), None);
    assert!(!member.in_file_scope(&db));
    assert_eq!(
        member,
        FunctionLoc::new(&db, file, Some(class.clone()), BodyOwner::Member(3), None)
    );

    let default_constructor = FunctionLoc::new(
        &db,
        file,
        Some(class.clone()),
        BodyOwner::DefaultConstructor,
        None,
    );
    assert_eq!(default_constructor.member(&db), None);
    assert_eq!(default_constructor.annotated(&db), None);
    assert!(!default_constructor.in_file_scope(&db));
    assert_ne!(default_constructor, member);

    let annotated = [
        (Some(class.clone()), Annotated::Member(3)),
        (Some(class.clone()), Annotated::RecordComponents),
        (None, Annotated::Member(0)),
        (None, Annotated::Package),
    ];
    for (scope, what) in annotated {
        let body = FunctionLoc::annotations(&db, file, scope.clone(), what);
        assert_eq!(body.owner(&db), BodyOwner::Annotations(what));
        assert_eq!(body.member(&db), None);
        assert_eq!(body.annotated(&db), Some(what));
        assert_eq!(body.in_file_scope(&db), scope.is_none());
        assert_eq!(body.item_loc(&db), scope.as_ref());
        assert_eq!(body, FunctionLoc::annotations(&db, file, scope, what));
    }
    // Member 3's annotations are no body of member 3.
    assert_ne!(
        FunctionLoc::annotations(&db, file, Some(class), Annotated::Member(3)),
        member
    );
}

#[test]
fn safe_call_validation_reports_only_dangling_operands_when_their_shape_is_unknown() {
    let foreign = ExprId::from_raw(99u32.into());
    for (receiver_missing, call_missing) in [(true, false), (false, true), (true, true)] {
        let mut body = Body::default();
        let receiver = body.exprs.alloc(Expr::Missing);
        let call = body.exprs.alloc(Expr::Missing);
        let safe = body.exprs.alloc(Expr::SafeCall {
            receiver: if receiver_missing { foreign } else { receiver },
            call: if call_missing { foreign } else { call },
        });
        body.body_expr = Some(safe);
        let violations = validate_body(&body);
        assert_eq!(
            violations.len(),
            usize::from(receiver_missing) + usize::from(call_missing)
        );
        assert!(
            violations
                .iter()
                .all(|message| message.contains("out of range"))
        );
    }
}
