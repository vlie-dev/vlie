// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use la_arena::Arena;
use smol_str::SmolStr;

use vlie_hir_queries::*;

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
    map.make_relative(base);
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
fn body_empty() {
    let body: Body<'static> = Body::default();
    assert!(body.exprs.is_empty());
    assert!(body.params.is_empty());
}

#[test]
fn function_body_missing_file_returns_empty_arena() {
    // When the file does not exist in the database, the lowering returns an
    // empty fallback body rather than panicking.
    let db = new_db();
    let func = FunctionLoc::of_member(&db, FileId::new(1), ItemLoc::top_level(0), 0);
    let result = function_body(&db, func);
    // empty_body_with_source_map returns body_expr=None (CST not found — no body at all).
    assert!(
        result.body.body_expr.is_none(),
        "fallback body has no body_expr"
    );
    assert!(
        result.body.exprs.is_empty(),
        "fallback body has empty expr arena"
    );
    assert!(result.body.params.is_empty());
    let violations = validate_body(&result.body);
    assert!(
        violations.is_empty(),
        "fallback body must be arena-consistent"
    );
}

/// ADR-0774: DefId and InferenceResult stay compact so every memoized body
/// pays minimal resident memory across CLI, LSP, and daemon workloads.
#[test]
fn def_id_and_inference_result_sizes_stay_compact() {
    assert!(
        std::mem::size_of::<DefId<'static>>() <= 16,
        "DefId grew to {} bytes",
        std::mem::size_of::<DefId<'static>>()
    );
    assert!(
        std::mem::size_of::<InferenceResult<'static>>() <= 128,
        "InferenceResult grew to {} bytes",
        std::mem::size_of::<InferenceResult<'static>>()
    );
    let empty: InferenceResult<'static> = InferenceResult::empty();
    assert!(!empty.has_extras());
    assert!(empty.expr_types.is_empty());
    assert!(empty.call_resolutions.is_empty());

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
fn def_id_function() {
    let db = new_db();
    let owner = vlie_salsa::TypeId::new(
        &db,
        vlie_salsa::DeclOrigin::Error,
        vlie_salsa::FqName::empty(),
    );
    let member_id = MemberId::new(owner, 1);
    let kind = DefKind::Function(member_id);
    match &kind {
        DefKind::Function(mid) => {
            assert_eq!(mid.owner, owner);
            assert_eq!(mid.index, 1);
        }
        _ => panic!("expected Function variant"),
    }
}

#[test]
fn def_id_local() {
    let db = new_db();
    let func = FunctionLoc::of_member(&db, FileId::new(1), ItemLoc::top_level(0), 0);
    let binding_id: BindingId<'_> = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(5));
    let kind = DefKind::Local {
        body_owner: func,
        binding: binding_id,
    };
    match kind {
        DefKind::Local {
            body_owner,
            binding,
        } => {
            assert_eq!(body_owner.file(&db), FileId::new(1));
            assert_eq!(binding, binding_id);
        }
        _ => panic!("expected Local variant"),
    }
}

#[test]
fn def_id_type_param() {
    let db = new_db();
    let type_id = vlie_salsa::TypeId::new(
        &db,
        vlie_salsa::DeclOrigin::Error,
        vlie_salsa::FqName::empty(),
    );
    let kind = DefKind::TypeParam {
        owner: type_id,
        index: 2,
    };
    match kind {
        DefKind::TypeParam { owner, index } => {
            assert_eq!(index, 2);
            let _ = owner;
        }
        _ => panic!("expected TypeParam variant"),
    }
}

#[test]
fn binding_construction() {
    let binding: Binding<'static> = Binding {
        name: SmolStr::new_inline("myVar"),
        is_mutable: true,
        annotations: Box::new([]),
    };
    assert_eq!(binding.name.as_str(), "myVar");
    assert!(binding.is_mutable);
}

#[test]
fn label_construction() {
    let label = Label {
        name: SmolStr::new_inline("loopLabel"),
    };
    assert_eq!(label.name.as_str(), "loopLabel");
}

#[test]
fn match_arm_construction() {
    let arm: MatchArm<'static> = MatchArm {
        pat: la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(0)),
        guard: None,
        body: la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(1)),
        falls_through: false,
    };
    assert_eq!(
        arm.pat,
        la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(0))
    );
    assert!(arm.guard.is_none());
}

#[test]
fn catch_clause_construction() {
    let clause: CatchClause<'static> = CatchClause {
        binding: la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(3)),
        exception_types: Box::new([]),
        body: la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(7)),
    };
    assert_eq!(
        clause.binding,
        la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(3))
    );
}

#[test]
fn annotation_ref_construction() {
    let ann: AnnotationRef<'static> = AnnotationRef {
        name: SmolStr::new_inline("Override"),
        qualifier: None,
        arguments: Box::new([]),
    };
    assert_eq!(ann.name.as_str(), "Override");
    assert!(ann.qualifier.is_none());
}

#[test]
fn body_source_map_default() {
    let sm: BodySourceMap<'static> = BodySourceMap::default();
    assert!(sm.expr_map.is_empty());
    assert!(sm.diagnostics.is_empty());
}

#[test]
fn literal_kinds() {
    use LiteralKind::*;
    assert!(matches!(Literal { kind: Unit }.kind, Unit));
    assert!(matches!(Literal { kind: Bool(true) }.kind, Bool(true)));
    assert!(matches!(Literal { kind: Int(42) }.kind, Int(42)));
    assert!(matches!(Literal { kind: Long(42) }.kind, Long(42)));
    assert!(matches!(
        Literal {
            kind: Double(std::f64::consts::PI)
        }
        .kind,
        Double(_)
    ));
    assert!(matches!(
        Literal {
            kind: Float(std::f32::consts::PI)
        }
        .kind,
        Float(_)
    ));
    assert!(matches!(Literal { kind: Char(0x78) }.kind, Char(0x78)));
    assert!(matches!(Literal { kind: Null }.kind, Null));
}

#[test]
fn binary_ops() {
    use BinaryOp::*;
    assert!(matches!(Add, Add));
    assert!(matches!(Sub, Sub));
    assert!(matches!(Mul, Mul));
    assert!(matches!(Div, Div));
    assert!(matches!(Eq, Eq));
    assert!(matches!(Ne, Ne));
}

#[test]
fn unary_ops() {
    use UnaryOp::*;
    assert!(matches!(Neg, Neg));
    assert!(matches!(Not, Not));
    assert!(matches!(BitNot, BitNot));
}

#[test]
fn path_construction() {
    let path = Path {
        segments: Box::new([SmolStr::new_inline("foo"), SmolStr::new_inline("bar")]),
    };
    assert_eq!(path.segments.len(), 2);
    assert_eq!(path.segments[0].as_str(), "foo");
    assert_eq!(path.segments[1].as_str(), "bar");
}

#[test]
fn validate_body_clean_body() {
    use vlie_test_mocks::TestDb;
    let mut db = TestDb::new();
    let (sf, file_id) = db.add_java("class Foo { int bar(int x) { return x + 1; } }");
    let item_tree = vlie_item_tree::queries::item_tree(&*db, sf);
    let tree = item_tree.as_ref();
    if let Some(vlie_item_tree::Item::Class(c)) = tree.items.first()
        && let Some(vlie_item_tree::MemberItem::Method(_)) = c.members.first()
    {
        let func = FunctionLoc::of_member(&*db, file_id, ItemLoc::top_level(0), 0);
        let result = function_body(&*db, func);
        let violations = validate_body(&result.body);
        assert!(
            violations.is_empty(),
            "clean body should have no violations: {violations:?}"
        );
    }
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

#[test]
fn java_field_body_is_its_own_declarators_initializer() {
    use vlie_test_mocks::TestDb;
    let (mut db, sf) = TestDb::single_java("class C { static final int A = 1, B = A + 1; int c; }");
    db.seal_workspace();
    let body = |member| {
        let func =
            FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), member);
        let bwsm = function_body(db.db(), func);
        bwsm.body.body_expr.map(|e| bwsm.body.exprs[e].clone())
    };
    assert!(matches!(
        body(0),
        Some(Expr::Literal(vlie_hir_queries::Literal {
            kind: vlie_hir_queries::LiteralKind::Int(1),
            ..
        }))
    ));
    assert!(matches!(body(1), Some(Expr::BinaryOp { .. })));
    assert!(body(2).is_none());
}

#[test]
fn java_literal_initializers_use_translated_unicode_escapes() {
    use vlie_test_mocks::TestDb;
    let (mut db, sf) = TestDb::single_java(
        r"class C { int a = 1\u0032; long b = 0x\u0065L; float c = 0x1p\u0032f; double d = 1\u002e5; boolean e = tr\u0075e; boolean f = fal\u0073e; }",
    );
    db.seal_workspace();
    for (member, expected) in [
        (0, LiteralKind::Int(12)),
        (1, LiteralKind::Long(14)),
        (2, LiteralKind::Float(4.0)),
        (3, LiteralKind::Double(1.5)),
        (4, LiteralKind::Bool(true)),
        (5, LiteralKind::Bool(false)),
    ] {
        let func =
            FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), member);
        let result = function_body(db.db(), func);
        let expr = result.body.body_expr.expect("field initializer");
        let Expr::Literal(literal) = &result.body.exprs[expr] else {
            panic!("literal initializer")
        };
        assert_eq!(literal.kind, expected);
    }
}

/// ADR-0766: each declaration whose annotations give values has a body of
/// them, one statement per value: an array's elements and a nested
/// annotation's values each one, a record's components in a body of their
/// own, and a field declaration's annotations in its first variable's body.
/// No body that reports diagnostics lists them.
#[test]
fn annotation_element_values_are_bodies_of_their_own() {
    use vlie_test_mocks::TestDb;
    let (mut db, sf) = TestDb::single_java(
        "package p;\n\
         @interface A { Class<?>[] x() default {}; int y() default 0; B b() default @B(1); }\n\
         @interface B { int value(); }\n\
         @A(x = {String.class, Integer.class}, b = @B(2))\n\
         record R(@A(y = 3) int a) {\n  @A(y = 4) int f, g;\n  \
         @A(y = 5) void m(@A(y = 6) int p) {}\n  @A void none() {}\n}",
    );
    db.seal_workspace();
    let bodies = file_annotation_bodies(db.db(), sf);
    let shape: Vec<(bool, Annotated, usize)> = bodies
        .iter()
        .map(|&func| {
            let bwsm = function_body(db.db(), func);
            let values = match bwsm.body.body_expr.map(|e| &bwsm.body.exprs[e]) {
                Some(Expr::Block { stmts, .. }) => stmts.len(),
                _ => 0,
            };
            (
                func.in_file_scope(db.db()),
                func.annotated(db.db()).unwrap(),
                values,
            )
        })
        .collect();
    assert_eq!(
        shape,
        [
            (false, Annotated::Member(1), 1),
            (false, Annotated::Member(2), 1),
            (true, Annotated::Member(2), 3),
            (false, Annotated::RecordComponents, 1),
            (false, Annotated::Member(0), 1),
            (false, Annotated::Member(1), 0),
            (false, Annotated::Member(2), 2),
        ]
    );
    let listed: Vec<FunctionLoc<'_>> = file_functions(db.db(), sf)
        .into_iter()
        .chain(file_field_initializers(db.db(), sf))
        .collect();
    assert!(bodies.iter().all(|b| !listed.contains(b)));
}

/// The annotation values `func` holds: those on what its body declares, or
/// the whole body of the annotations a class declared in a body has on its
/// parts that are no body of their own.
fn inner_annotation_values<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
) -> Vec<ExprId<'db>> {
    let body = &function_body(db, func).body;
    let own = func
        .inner_step(db)
        .is_some_and(|step| step.member == InnerMember::Annotations);
    if !own {
        return body.annotation_arguments().collect();
    }
    let Some(Expr::Block { stmts, .. }) = body.body_expr.map(|e| &body.exprs[e]) else {
        panic!("an annotation body is a block");
    };
    stmts
        .iter()
        .map(|&s| match body.stmts[s] {
            Stmt::Expr(e) => e,
            _ => panic!("a value is an expression"),
        })
        .collect()
}

/// REQ-6891: a Kotlin declaration's annotation body holds the values its
/// whole header gives, and one on what a body declares gives them to that
/// body.
#[test]
fn kotlin_annotation_values_are_in_a_body() {
    use vlie_test_mocks::TestDb;
    let (mut db, sf) = TestDb::single_kotlin(
        "@file:A(1)\n\
         package p\n\
         annotation class A(vararg val v: Int)\n\
         @A(2) class C<@A(3) T> @A(4) constructor(@A(5) val p: Int) : @A(6) Any() {\n  \
         @A(7) val q: @A(8) Int = 1\n    @A(9) get\n  \
         @[A(10) A(v = [11])] fun f(@A(12) x: List<@A(13) Int>) {\n    \
         @A(14) val l = 1\n    @A(15) fun g() {}\n    @A(16) class L { @A(17) fun h() {} }\n    \
         @A(18) l\n    class M(@A(22) val a: Int) { @A(23) val b = 0 }\n    \
         val o = object { @A(24) val c = 0 }\n  }\n  \
         enum class E { @A(19) X }\n}\n\
         @A(20) typealias L = Int\n@A(21) val t = 0\n@A fun none() {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let ints = |func: FunctionLoc<'_>, values: Vec<ExprId<'_>>| -> Vec<i64> {
        let body = &function_body(db, func).body;
        let mut pending = values;
        pending.reverse();
        let mut out = Vec::new();
        while let Some(value) = pending.pop() {
            match &body.exprs[value] {
                Expr::Literal(Literal {
                    kind: LiteralKind::Int(n),
                }) => out.push(*n),
                Expr::ArrayInit { elements, .. } => pending.extend(elements.iter().rev()),
                _ => panic!("a value is an integer"),
            }
        }
        out
    };
    let own: Vec<(bool, Annotated, Vec<i64>)> = file_annotation_bodies(db, sf)
        .into_iter()
        .map(|func| {
            let body = &function_body(db, func).body;
            let Some(Expr::Block { stmts, .. }) = body.body_expr.map(|e| &body.exprs[e]) else {
                panic!("an annotation body is a block");
            };
            let values = stmts
                .iter()
                .map(|&s| match body.stmts[s] {
                    Stmt::Expr(e) => e,
                    _ => panic!("a value is an expression"),
                })
                .collect();
            (
                func.in_file_scope(db),
                func.annotated(db).unwrap(),
                ints(func, values),
            )
        })
        .collect();
    assert_eq!(
        own.iter().map(|(_, _, v)| v.clone()).collect::<Vec<_>>(),
        [
            vec![1],
            vec![2, 3, 6],
            vec![4, 5],
            vec![7, 8, 9],
            vec![10, 11, 12, 13],
            vec![19],
            vec![20],
            vec![21],
        ],
        "{own:?}"
    );
    assert_eq!(own[0].1, Annotated::Package);
    let mut inside: Vec<i64> = file_functions(db, sf)
        .into_iter()
        .chain(file_field_initializers(db, sf))
        .flat_map(|func| ints(func, inner_annotation_values(db, func)))
        .collect();
    inside.sort_unstable();
    assert_eq!(inside, [14, 15, 16, 17, 18, 22, 23, 24]);
}

/// REQ-6891: an annotation after a Java method's type parameters gives its
/// values to the method's annotation body, and one on a module declaration to
/// the body of the module's annotations.
#[test]
fn java_module_and_result_annotation_values_are_in_a_body() {
    use vlie_test_mocks::TestDb;
    let count = |source: &str| -> Vec<(bool, Annotated, usize)> {
        let (mut db, sf) = TestDb::single_java(source);
        db.seal_workspace();
        let db = db.db();
        file_annotation_bodies(db, sf)
            .into_iter()
            .map(|func| {
                let body = &function_body(db, func).body;
                let values = match body.body_expr.map(|e| &body.exprs[e]) {
                    Some(Expr::Block { stmts, .. }) => stmts.len(),
                    _ => 0,
                };
                (func.in_file_scope(db), func.annotated(db).unwrap(), values)
            })
            .collect()
    };
    assert_eq!(
        count("class C { @A(1) <T> @A(2) String[] m() { return null; } }"),
        [(false, Annotated::Member(0), 2)]
    );
    assert_eq!(
        count("@A(1) @A(2) module m {}"),
        [(true, Annotated::Member(0), 2)]
    );
    assert_eq!(count("@A module m {}"), []);
}

/// The annotations on what a Java body declares give their values to it,
/// and an inner class member's to the member's body.
#[test]
fn java_annotation_values_inside_a_body_are_in_that_body() {
    use vlie_test_mocks::TestDb;
    let (mut db, sf) = TestDb::single_java(
        "@interface A { int value(); }\n\
         class C { void f(java.util.List<String> xs) {\n  \
         @A(1) int a = 0, b;\n  @A(2) class L { @A(3) int g, h; @A(4) void m(@A(5) int p) {} }\n  \
         for (@A(6) String s : xs) {}\n  \
         try (@A(7) java.io.Closeable r = null) {} catch (@A(8) Exception e) {}\n  \
         java.util.function.IntUnaryOperator u = (@A(9) int p) -> p;\n  \
         record R(@A(10) int c) {}\n  enum E { @A(11) X { @A(12) void m() {} } }\n} }",
    );
    db.seal_workspace();
    let db = db.db();
    let mut inside: Vec<i64> = file_functions(db, sf)
        .into_iter()
        .chain(file_field_initializers(db, sf))
        .flat_map(|func| {
            let bwsm = function_body(db, func);
            let body = &bwsm.body;
            inner_annotation_values(db, func)
                .into_iter()
                .map(|value| match &body.exprs[value] {
                    Expr::Literal(Literal {
                        kind: LiteralKind::Int(n),
                    }) => *n,
                    _ => panic!("a value is an integer"),
                })
                .collect::<Vec<_>>()
        })
        .collect();
    inside.sort_unstable();
    assert_eq!(inside, (1..=12).collect::<Vec<_>>());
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
fn function_body_has_scope_root() {
    use vlie_item_tree::{Item, queries::item_tree};
    use vlie_test_mocks::TestDb;
    let (mut db, sf) = TestDb::single_java("class A { void m() { int x = 1; } }");
    db.seal_workspace();
    let tree = item_tree(db.db(), sf);
    let Item::Class(_cls) = &tree.items[0] else {
        panic!("expected class");
    };
    let func_loc = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0);
    let bwsm = function_body(db.db(), func_loc);
    // Root scope must be Function kind
    let root = bwsm.scopes.get(bwsm.scopes.root);
    assert_eq!(root.map(|scope| scope.kind), Some(ScopeKind::Function));
    // At least the root scope (Function) plus a Block scope for the method body
    assert!(bwsm.scopes.iter().count() >= 2);
}

/// Regression test for a gap found in review: every Java/Kotlin lowering path that
/// produces `Expr::Lambda` must push `ScopeKind::Lambda` around its params/body, so a
/// lambda parameter never leaks into the enclosing scope. Initially only Kotlin's
/// `{ ... -> ... }` literal form did this; Java lambdas, Kotlin anonymous `fun`
/// expressions, and Kotlin local function declarations did not.
#[test]
fn lambda_param_lands_in_lambda_scope_not_enclosing_scope() {
    use vlie_item_tree::queries::item_tree;
    use vlie_test_mocks::TestDb;

    fn assert_has_lambda_scope(db: &TestDb, sf: vlie_salsa::SourceFile, source_desc: &str) {
        let _ = item_tree(db.db(), sf);
        let func_loc =
            FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0);
        let bwsm = function_body(db.db(), func_loc);
        assert!(
            bwsm.scopes.iter().any(|(_, s)| s.kind == ScopeKind::Lambda),
            "{source_desc}: expected a Lambda scope, found kinds: {:?}",
            bwsm.scopes.iter().map(|(_, s)| s.kind).collect::<Vec<_>>()
        );
    }

    // Java lambda expression `x -> x + 1`.
    let (mut db, sf) = TestDb::single_java(
        "class A { java.util.function.Function<Integer,Integer> m() { return x -> x + 1; } }",
    );
    db.seal_workspace();
    assert_has_lambda_scope(&db, sf, "Java lambda");

    // Kotlin anonymous function expression `fun(x: Int) = x + 1`.
    let (mut db, sf) = TestDb::single_kotlin("fun m() = fun(x: Int) = x + 1");
    db.seal_workspace();
    assert_has_lambda_scope(&db, sf, "Kotlin anonymous fun");

    // Kotlin local function declaration `fun inner(x: Int) = x + 1`.
    let (mut db, sf) =
        TestDb::single_kotlin("fun m(): Int { fun inner(x: Int) = x + 1\nreturn inner(1) }");
    db.seal_workspace();
    assert_has_lambda_scope(&db, sf, "Kotlin local fun decl");
}

/// The `is_expression` of each `when` in `body`, a Kotlin function's body, in
/// source order.
fn kotlin_whens_used_as_expressions(body: &str) -> Vec<bool> {
    use vlie_test_mocks::TestDb;

    let (mut db, sf) = TestDb::single_kotlin(&format!("fun m(x: Int): Any? {{\n{body}\n}}"));
    db.seal_workspace();
    let function = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0);
    let bwsm = function_body(db.db(), function);
    let mut whens: Vec<_> = bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::Match { is_expression, .. } => {
                let ptr = bwsm.source_map.expr_source(id)?.as_ref()?;
                Some((ptr.start_in_body(), *is_expression))
            }
            _ => None,
        })
        .collect();
    whens.sort();
    whens.into_iter().map(|(_, used)| used).collect()
}

/// A `when` is an expression where its value is used, which the last statement
/// of a lambda or of a branch of a used expression is too.
#[test]
fn a_kotlin_when_is_an_expression_where_its_value_is_used() {
    let when = "when (x) { else -> 1 }";
    for (body, used) in [
        (format!("val y = {when}"), true),
        (format!("return {when}"), true),
        (format!("run {{ {when} }}"), true),
        (format!("val y = if (x > 0) {{ {when} }} else 2"), true),
        (format!("if ({when} > 0) return 1"), true),
        (format!("for (i in {when}) return 1"), true),
        (format!("{when}\nreturn 1"), false),
        (when.to_string(), false),
        (format!("run {{ {when}\n1 }}"), false),
        (format!("if (x > 0) {{ {when} }}\nreturn 1"), false),
        (format!("while (true) {when}"), false),
        (format!("do {{ {when} }} while (x > 0)"), false),
        (format!("try {{ return 1 }} finally {{ {when} }}"), false),
    ] {
        assert_eq!(kotlin_whens_used_as_expressions(&body), [used], "{body}");
    }
}

/// Regression test: a Java lambda's `Expr::Lambda::param_types` used to be
/// unconditionally empty regardless of how many parameters the lambda
/// declared — `schedule_lambda`'s `all_explicit` check
/// (`param_types.iter().all(|pt| pt.is_some())`) is vacuously true on an
/// empty slice, so every implicit-typed Java lambda parameter (`c -> ...`,
/// the overwhelming majority of real lambdas) silently took the
/// all-types-known path with zero parameters actually bound, instead of
/// inferring its type from the surrounding expected functional-interface
/// type. `param_types` must have one entry per parameter — `None` for an
/// implicit-typed one, `Some` for an explicit one like `(Integer x) -> ...`.
#[test]
fn java_lambda_param_types_has_one_entry_per_parameter() {
    use vlie_item_tree::queries::item_tree;
    use vlie_test_mocks::TestDb;

    fn lambda_param_types(
        db: &vlie_salsa::VlieDatabase,
        sf: vlie_salsa::SourceFile,
    ) -> Box<[Option<vlie_item_tree::TypeRef>]> {
        let _ = item_tree(db, sf);
        let func_loc = FunctionLoc::of_member(db, sf.file_id(db), ItemLoc::top_level(0), 0);
        let bwsm = function_body(db, func_loc);
        for (_, expr) in bwsm.body.exprs.iter() {
            if let Expr::Lambda { param_types, .. } = expr {
                return param_types.clone();
            }
        }
        panic!("no lambda found in body");
    }

    // Implicit-typed single param: one `None` entry, not zero entries.
    let (mut db, sf) = TestDb::single_java(
        "class A { java.util.function.Function<Integer,Integer> m() { return x -> x + 1; } }",
    );
    db.seal_workspace();
    let param_types = lambda_param_types(db.db(), sf);
    assert_eq!(
        param_types.len(),
        1,
        "one implicit param, got {param_types:?}"
    );
    assert!(param_types[0].is_none());

    // Explicit-typed single param: the real declared type is captured.
    let (mut db, sf) = TestDb::single_java(
        "class A { java.util.function.Function<Integer,Integer> m() { return (Integer x) -> x + 1; } }",
    );
    db.seal_workspace();
    let param_types = lambda_param_types(db.db(), sf);
    assert_eq!(
        param_types.len(),
        1,
        "one explicit param, got {param_types:?}"
    );
    assert!(param_types[0].is_some());
}

#[test]
fn class_init_body_lowers_properties_and_init_blocks() {
    // A primary-ctor param, two properties (one initialized, one assigned in an
    // init block), and an init block. The init body should carry the ctor param
    // as a param and lower the properties + init-block statements into one block.
    let (mut db, sf) = vlie_test_mocks::TestDb::single_kotlin(
        "class C(val a: Int) {\n  val b: Int = a\n  var c: Int\n  init { c = a }\n}",
    );
    db.seal_workspace();
    let func = FunctionLoc::class_init(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0));
    let result = function_body(db.db(), func);
    let body = &result.body;

    // Primary-constructor parameter `a` is a param binding.
    assert_eq!(body.params.len(), 1, "one primary-constructor parameter");

    // Property bindings `b` and `c` exist.
    let names: Vec<&str> = body.bindings.iter().map(|(_, b)| b.name.as_str()).collect();
    assert!(names.contains(&"a"), "ctor param `a` bound: {names:?}");
    assert!(names.contains(&"b"), "property `b` bound: {names:?}");
    assert!(names.contains(&"c"), "property `c` bound: {names:?}");

    // The body is a single block with at least three statements: two property
    // `let`s and the init-block assignment.
    let body_expr = body.body_expr.expect("init body present");
    let Expr::Block { stmts, .. } = &body.exprs[body_expr] else {
        panic!("init body must be a block");
    };
    assert!(
        stmts.len() >= 3,
        "block has property lets + init statement, got {}",
        stmts.len()
    );
    let arena_ok = validate_body(body);
    assert!(
        arena_ok.is_empty(),
        "init body arena-consistent: {arena_ok:?}"
    );
}

/// An `init` block is a block of its own in the class's initialization body
/// and records its `{`, which a report on the block's value names.
/// The properties a class initializes are found by name and by binding
/// whatever order they are declared in, and a local isn't one of them.
#[test]
fn class_init_properties_are_found_by_name() {
    let (mut db, sf) = vlie_test_mocks::TestDb::single_kotlin(
        "class C {\n    val m = 1\n    val z = 2\n    val a = 3\n    \
         init { val local = m }\n}\n",
    );
    db.seal_workspace();
    let func = FunctionLoc::class_init(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0));
    let lowered = function_body(db.db(), func);
    let body = &lowered.body;
    assert_eq!(body.properties.len(), 3);
    for name in ["a", "m", "z"] {
        let binding = body.property_named(name).expect(name);
        assert_eq!(body.bindings[binding].name, name);
        assert!(body.is_property(binding), "{name}");
    }
    for name in ["", "b", "local", "zz"] {
        assert_eq!(body.property_named(name), None, "{name}");
    }
    let (local, _) = body
        .bindings
        .iter()
        .find(|(_, binding)| binding.name == "local")
        .unwrap();
    assert!(!body.is_property(local));
}

#[test]
fn class_init_body_keeps_each_init_block_a_block() {
    let text = "class C {\n  init { 1 }\n  init { 2 }\n}";
    let (mut db, sf) = vlie_test_mocks::TestDb::single_kotlin(text);
    db.seal_workspace();
    let func = FunctionLoc::class_init(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0));
    let result = function_body(db.db(), func);
    let Some(Expr::Block { stmts, tail, .. }) =
        result.body.body_expr.map(|e| &result.body.exprs[e])
    else {
        panic!("a block");
    };
    assert!(tail.is_none());
    let braces: Vec<usize> = stmts
        .iter()
        .map(|stmt| {
            let Stmt::Expr(block) = &result.body.stmts[*stmt] else {
                panic!("an expression statement");
            };
            assert!(matches!(result.body.exprs[*block], Expr::Block { .. }));
            (*result
                .source_map
                .block_brace_in_body(block)
                .expect("the block brace")
                + body_base_offset(db.db(), func))
            .into()
        })
        .collect();
    let expected: Vec<usize> = text
        .match_indices("init {")
        .map(|(at, _)| at + "init ".len())
        .collect();
    assert_eq!(braces, expected);
}

/// Each accessor with a body is a body of its own, at any depth, and a
/// declaration's default values are part of the declaration's own body, each
/// beside the parameter it belongs to.
#[test]
fn kotlin_default_values_and_accessors_are_lowered() {
    let (mut db, sf) = vlie_test_mocks::TestDb::single_kotlin(
        "fun f(p: Int = 1, q: Int = p, r: Int) {}\nfun none(p: Int) {}\n\
         class C {\n  constructor(b: Int, c: Int = b)\n  \
         class N { var x: Int\n    get() = 3\n    set(v) { v } }\n}\n",
    );
    db.seal_workspace();
    let mut accessors = Vec::new();
    let mut defaults = Vec::new();
    for func in file_functions(db.db(), sf) {
        let body = &function_body(db.db(), func).body;
        assert!(validate_body(body).is_empty());
        let named = |pat: PatId<'_>| match &body.pats[pat] {
            Pat::Bind { binding, .. } => body.bindings[*binding].name.clone(),
            _ => SmolStr::default(),
        };
        if let BodyOwner::Accessor { setter, .. } = func.owner(db.db()) {
            let params: Vec<SmolStr> = body.params.iter().map(|&pat| named(pat)).collect();
            accessors.push((setter, params));
        }
        defaults.extend(body.param_defaults.iter().map(|&(pat, _)| named(pat)));
    }
    assert_eq!(accessors, [(false, vec![]), (true, vec!["v".into()])]);
    assert_eq!(defaults, ["p", "q", "c"]);
}

/// An accessor's own names are in scope in that accessor alone: the getter
/// of a property whose setter's parameter is `value` reads another `value`.
#[test]
fn a_setter_parameter_is_out_of_scope_in_the_getter() {
    let (mut db, sf) = vlie_test_mocks::TestDb::single_kotlin(
        "class C { var x: Int\n  get() = value\n  set(value) { value } }",
    );
    db.seal_workspace();
    let bound: Vec<bool> = file_functions(db.db(), sf)
        .into_iter()
        .flat_map(|accessor| {
            let body = function_body(db.db(), accessor);
            body.body
                .exprs
                .iter()
                .filter(|(_, expr)| matches!(expr, Expr::Path(_)))
                .map(|(id, _)| {
                    let scope = body.scopes.expr_scopes[&id];
                    body.scopes.bindings_named(scope, "value").next().is_some()
                })
                .collect::<Vec<bool>>()
        })
        .collect();
    assert_eq!(bound, [false, true]);
}

/// `is T`, `!is T`, `in c` and `!in c` conditions of a `when` keep their
/// negation, and an `in` condition tests the subject.
#[test]
fn when_conditions_keep_their_negation_and_subject() {
    let (mut db, sf) = vlie_test_mocks::TestDb::single_kotlin(
        "fun f(x: Any, c: List<Any>) = when (x) { is Int -> 1\n !is Long -> 2\n \
         in c -> 3\n !in c -> 4\n else -> 5 }",
    );
    db.seal_workspace();
    let func = file_functions(db.db(), sf)[0];
    let result = function_body(db.db(), func);
    let body = &result.body;
    let (scrutinee, arms) = body
        .exprs
        .iter()
        .find_map(|(_, expr)| match expr {
            Expr::Match {
                scrutinee, arms, ..
            } => Some((*scrutinee, arms)),
            _ => None,
        })
        .expect("a match");
    let conditions: Vec<Option<(bool, bool)>> = arms
        .iter()
        .map(|arm| match &body.pats[arm.pat] {
            Pat::TypeTest { negated, .. } => Some((false, *negated)),
            Pat::Literal(condition) => match &body.exprs[*condition] {
                Expr::WhenIn {
                    subject, negated, ..
                } => {
                    assert_eq!(*subject, scrutinee);
                    Some((true, *negated))
                }
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(
        conditions,
        [
            Some((false, false)),
            Some((false, true)),
            Some((true, false)),
            Some((true, true)),
            None
        ]
    );
}

/// `+a` calls `unaryPlus`, so it stays an operator, and a function written
/// in a body keeps the return type it declares.
#[test]
fn kotlin_unary_plus_and_local_return_types_are_kept() {
    let (mut db, sf) = vlie_test_mocks::TestDb::single_kotlin(
        "fun f(a: Int) {\n  +a\n  fun g(): Int = 1\n  fun h() = 1\n  val k = fun(): Long { return 1 }\n}",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0);
    let body = &function_body(db.db(), func).body;
    assert!(body.exprs.iter().any(|(_, e)| matches!(
        e,
        Expr::UnaryOp {
            op: UnaryOp::Plus,
            ..
        }
    )));
    let stated: Vec<bool> = body
        .exprs
        .iter()
        .filter_map(|(_, e)| match e {
            Expr::Lambda { return_type, .. } => Some(return_type.is_some()),
            _ => None,
        })
        .collect();
    assert_eq!(stated, [true, false, true]);
}

#[test]
fn class_init_body_empty_class_has_empty_block() {
    let (mut db, sf) = vlie_test_mocks::TestDb::single_kotlin("class C");
    db.seal_workspace();
    let func = FunctionLoc::class_init(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0));
    let result = function_body(db.db(), func);
    // No class body → no body_expr (fallback), and no params.
    assert!(result.body.params.is_empty());
}

/// A class's initialization body and its first member's body are two
/// addresses and two bodies, so a scope of one never indexes the other's
/// scope tree (REQ-9107).
#[test]
fn class_init_and_first_member_are_distinct_bodies() {
    let (mut db, sf) = vlie_test_mocks::TestDb::single_kotlin(
        "class C(a: Int) {\n  fun m() { val z = 1 }\n  val b: Int = a\n}",
    );
    db.seal_workspace();
    let file = sf.file_id(db.db());
    let tree = vlie_item_tree::queries::item_tree(db.db(), sf);
    let Some(vlie_item_tree::Item::Class(class)) = tree.items.first() else {
        panic!("one class");
    };
    let method = class
        .members
        .iter()
        .position(|m| matches!(m, vlie_item_tree::MemberItem::Method(f) if f.name.as_str() == "m"))
        .expect("method `m`");
    let init = FunctionLoc::class_init(db.db(), file, ItemLoc::top_level(0));
    let member = FunctionLoc::of_member(db.db(), file, ItemLoc::top_level(0), method as u32);
    assert_ne!(init, member);
    assert_eq!(init.owner(db.db()), BodyOwner::ClassInit);
    assert_eq!(init.member(db.db()), None);
    let names = |func| -> Vec<SmolStr> {
        function_body(db.db(), func)
            .body
            .bindings
            .iter()
            .map(|(_, b)| b.name.clone())
            .collect()
    };
    assert_eq!(names(init), ["a", "b"]);
    assert_eq!(names(member), ["z"]);
}

/// The text `range` covers in `source`.
fn text_at(source: &str, range: text_size::TextRange) -> &str {
    &source[usize::from(range.start())..usize::from(range.end())]
}

/// ADR-0862: lowering records the Java syntax inference reports at, so the
/// walk never reads the tree.
#[test]
fn java_sites_record_selections_creations_and_catch_alternatives() {
    let source = "class A { void m(Object o) { o . toString(); \
                  try { } catch (IllegalStateException | IllegalArgumentException e) { } \
                  new Object() { }; } }";
    let (mut db, sf) = vlie_test_mocks::TestDb::single_java(source);
    db.seal_workspace();
    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0);
    let bwsm = function_body(db.db(), func);
    let body_sites = body_sites(db.db(), func);
    let sites = body_sites.java();

    let (call, _) = bwsm
        .body
        .exprs
        .iter()
        .find(|(_, e)| matches!(e, Expr::Call { method_name, .. } if method_name == "toString"))
        .expect("the call of toString");
    let base = body_base_offset(db.db(), func);
    let selection = sites
        .member_selection_at(&call, base)
        .expect("the member selection");
    assert_eq!(text_at(source, selection), ". toString");

    let (creation, _) = bwsm
        .body
        .exprs
        .iter()
        .find(|(_, e)| matches!(e, Expr::NewAnonymous { .. }))
        .expect("the anonymous creation");
    let site = sites.creation(&creation).expect("the creation site");
    assert_eq!(
        text_at(source, site.new_keyword_in_body().expect("new") + base),
        "new"
    );
    assert_eq!(
        text_at(source, site.class_body_brace_in_body().expect("{") + base),
        "{"
    );

    let catch = bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, _)| sites.catch_clause(&id))
        .expect("the catch clause");
    let alternatives: Vec<&str> = catch
        .alternatives_in_body()
        .iter()
        .map(|r| text_at(source, *r + base).trim())
        .collect();
    assert_eq!(
        alternatives,
        ["IllegalStateException", "IllegalArgumentException"]
    );
    assert!(catch.header_in_body().is_some());
}

/// A creation's constructor type arguments, written after the `new`, are
/// lowered on a plain creation and an anonymous class's alike, and the
/// created class's own type arguments aren't among them.
#[test]
fn java_creations_lower_their_constructor_type_arguments() {
    let source = "class A { void m() { new <String>B<Integer>(\"x\"); \
                  new <Long>B<Integer>(1L) { }; new B<Integer>(2); } }";
    let (mut db, sf) = vlie_test_mocks::TestDb::single_java(source);
    db.seal_workspace();
    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0);
    let bwsm = function_body(db.db(), func);
    let named = |type_args: &[vlie_item_tree::TypeRef]| -> Vec<String> {
        type_args
            .iter()
            .map(|t| match t {
                vlie_item_tree::TypeRef::Named { name, .. } => name.as_str().to_owned(),
                other => format!("{other:?}"),
            })
            .collect()
    };
    let written: Vec<Vec<String>> = bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(_, e)| match e {
            Expr::New { type_args, .. } | Expr::NewAnonymous { type_args, .. } => {
                Some(named(type_args))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        written,
        [vec!["String".to_owned()], vec!["Long".to_owned()], vec![]]
    );
}

/// ADR-0862: lowering records where a Kotlin simple name stands, so the
/// walk classifies it without the tree.
#[test]
fn kotlin_sites_record_qualifiers_and_implicit_it() {
    let source = "fun f(xs: List<Int>) { xs.map { it + 1 } }";
    let (mut db, sf) = vlie_test_mocks::TestDb::single_kotlin(source);
    db.seal_workspace();
    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0);
    let bwsm = function_body(db.db(), func);
    let body_sites = body_sites(db.db(), func);
    let sites = body_sites.kotlin();
    let path_named = |name: &str| {
        bwsm.body
            .exprs
            .iter()
            .find(
                |(_, e)| matches!(e, Expr::Path(p) if p.segments.last().is_some_and(|s| s == name)),
            )
            .map(|(id, _)| id)
            .unwrap_or_else(|| panic!("a path named {name}"))
    };
    let xs = path_named("xs");
    let it = path_named("it");
    assert!(sites.is_qualifier_name(&xs));
    assert!(!sites.is_qualifier_name(&it));
    assert!(sites.implicit_it(&it).is_some());
    let names: Vec<&str> = sites
        .dotted_names_in_body(&xs)
        .expect("the dotted names of xs")
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(names, ["xs", "map"]);
}

/// `x.it(..)` calls the implicit parameter on a receiver, as `it(..)` calls it
/// without one. In a lambda that declares its parameters neither does.
#[test]
fn a_call_of_it_on_a_receiver_records_the_implicit_parameter() {
    for (source, recorded) in [
        ("fun f(xs: List<Int.() -> Int>) { xs.map { 1.it() } }", true),
        ("fun f(xs: List<Int.() -> Int>) { xs.map { it() } }", true),
        (
            "fun f(xs: List<Int.() -> Int>) { xs.map { x -> 1.it() } }",
            false,
        ),
    ] {
        let (mut db, sf) = vlie_test_mocks::TestDb::single_kotlin(source);
        db.seal_workspace();
        let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0);
        let bwsm = function_body(db.db(), func);
        let call = bwsm.body.exprs.iter().find_map(|(id, e)| match e {
            Expr::Call { method_name, .. } if method_name == "it" => Some(id),
            _ => None,
        });
        let call = call.expect("a call of `it`");
        let sites = body_sites(db.db(), func);
        let found = sites.kotlin.implicit_it.contains_key(&call);
        assert_eq!(found, recorded, "{source}");
    }
}

/// Each `it` of a lambda with no parameter list is its implicit parameter,
/// the second as the first though the lambda is read once, and an `it` of a
/// lambda that declares parameters isn't.
#[test]
fn kotlin_sites_record_every_implicit_it_of_a_lambda() {
    let source = "fun f(xs: List<Int>) { xs.map { it + it }; xs.map { x -> it } }";
    let (mut db, sf) = vlie_test_mocks::TestDb::single_kotlin(source);
    db.seal_workspace();
    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0);
    let bwsm = function_body(db.db(), func);
    let sites = body_sites(db.db(), func);
    let its: Vec<bool> = bwsm
        .body
        .exprs
        .iter()
        .filter(|(_, e)| matches!(e, Expr::Path(p) if p.segments.last().is_some_and(|s| s == "it")))
        .map(|(id, _)| sites.kotlin().implicit_it(&id).is_some())
        .collect();
    assert_eq!(its, [true, true, false]);
}

/// A name `it` and a call `it()` belong to the innermost lambda around them
/// that is written without a parameter list, past one that has a list, and
/// such a lambda links to the next one around it.
#[test]
fn kotlin_sites_link_each_it_to_its_innermost_parameterless_lambda() {
    let source = "fun f() { a { b { it }; c { x -> it }; d { -> it() }; it }; it }";
    let (mut db, sf) = vlie_test_mocks::TestDb::single_kotlin(source);
    db.seal_workspace();
    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0);
    let bwsm = function_body(db.db(), func);
    let body_sites = body_sites(db.db(), func);
    let sites = body_sites.kotlin();
    let lambda_of = |call: &str| {
        let argument = bwsm.body.exprs.iter().find_map(|(_, e)| match e {
            Expr::Call {
                method_name, args, ..
            } if method_name == call => args.first().copied(),
            _ => None,
        });
        argument.unwrap_or_else(|| panic!("a call {call} with a lambda"))
    };
    let (a, b) = (lambda_of("a"), lambda_of("b"));
    let mut links: Vec<_> = bwsm
        .body
        .exprs
        .iter()
        .filter(|(_, e)| match e {
            Expr::Path(p) => p.segments.last().is_some_and(|s| s == "it"),
            Expr::Call { method_name, .. } => method_name == "it",
            _ => false,
        })
        .map(|(id, _)| {
            let start = bwsm.source_map.expr_range_in_body(id).start();
            (start, sites.implicit_it(&id).copied())
        })
        .collect();
    links.sort_by_key(|(start, _)| *start);
    let links: Vec<_> = links.into_iter().map(|(_, link)| link).collect();
    let own = |lambda| Some(ParameterlessLambda::Own(lambda));
    assert_eq!(links, [own(b), own(a), own(a), own(a), None]);
    assert_eq!(sites.implicit_parameter_lambdas.len(), 2);
    assert_eq!(sites.implicit_parameter_lambdas[&b], own(a));
    assert_eq!(sites.implicit_parameter_lambdas[&a], None);
}

/// The body of an anonymous object's member names the implicit parameter of
/// a lambda around the object as one of an enclosing body.
#[test]
fn kotlin_sites_link_an_it_of_a_nested_body_to_the_enclosing_one() {
    let source =
        "fun f() { a { object { fun g() { it } }; class L; b { x -> class M } }; class N }";
    let (mut db, sf) = vlie_test_mocks::TestDb::single_kotlin(source);
    db.seal_workspace();
    let outer = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0);
    let member = outer.child(
        db.db(),
        InnerStep {
            class: InnerClass::Anonymous(0),
            member: InnerMember::Method(0),
        },
    );
    let member_sites = body_sites(db.db(), member);
    let sites = member_sites.kotlin();
    let links: Vec<_> = sites.implicit_it.values().copied().collect();
    assert_eq!(links, [ParameterlessLambda::Enclosing]);

    // The declaring body says which lambda that is, for each of its classes.
    let body = function_body(db.db(), outer);
    let lambda = body.body.exprs.iter().find_map(|(_, e)| match e {
        Expr::Call {
            method_name, args, ..
        } if method_name == "a" => args.first().copied(),
        _ => None,
    });
    let around = Some(ParameterlessLambda::Own(lambda.expect("the lambda of a")));
    let outer_sites = body_sites(db.db(), outer);
    let around_class = |class| outer_sites.kotlin().class_lambda(&class).copied();
    assert_eq!(around_class(InnerClass::Anonymous(0)), around);
    assert_eq!(around_class(InnerClass::Local(0)), around);
    assert_eq!(around_class(InnerClass::Local(1)), around);
    assert_eq!(around_class(InnerClass::Local(2)), None);
}

/// Only a lambda literal written without a parameter list may take the
/// implicit parameter: an explicit empty list, a written parameter and an
/// anonymous `fun` don't.
#[test]
fn kotlin_sites_record_lambdas_without_a_parameter_list() {
    let source = "fun f() { val a = { true }; val b = { -> true }; val c = { x: Int -> x }; val d = fun() = 1 }";
    let (mut db, sf) = vlie_test_mocks::TestDb::single_kotlin(source);
    db.seal_workspace();
    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0);
    let bwsm = function_body(db.db(), func);
    let sites = body_sites(db.db(), func);
    let lambdas: Vec<bool> = bwsm
        .body
        .exprs
        .iter()
        .filter(|(_, e)| matches!(e, Expr::Lambda { .. }))
        .map(|(id, _)| sites.kotlin().is_parameterless_lambda(id))
        .collect();
    assert_eq!(lambdas, [true, false, false, false]);
}

/// A Kotlin class's initialization body carries its sites too, because
/// inference walks a property's delegate over it: a qualified delegate
/// receiver is classified from them.
#[test]
fn kotlin_class_init_body_records_sites_of_a_qualified_delegate() {
    let source = "class C { val x: String by a.Factory.create() }";
    let (mut db, sf) = vlie_test_mocks::TestDb::single_kotlin(source);
    db.seal_workspace();
    let func = FunctionLoc::class_init(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0));
    let bwsm = function_body(db.db(), func);
    let body_sites = body_sites(db.db(), func);
    let sites = body_sites.kotlin();
    let (a, _) = bwsm
        .body
        .exprs
        .iter()
        .find(|(_, e)| matches!(e, Expr::Path(p) if p.segments.last().is_some_and(|s| s == "a")))
        .expect("the delegate's receiver `a`");
    assert!(sites.is_qualifier_name(&a));
    let names: Vec<&str> = sites
        .dotted_names_in_body(&a)
        .expect("the dotted names of a")
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(names, ["a", "Factory", "create"]);
}

/// A Java field access records the names it spells only when every
/// receiver under it is a name, each access building on its receiver's.
#[test]
fn java_qualified_names_cover_pure_name_chains_only() {
    let source = "class A { Object m() { java.util.UUID.randomUUID(); return f().g.h; } \
                  Object f() { return null; } }";
    let (mut db, sf) = vlie_test_mocks::TestDb::single_java(source);
    db.seal_workspace();
    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0);
    let bwsm = function_body(db.db(), func);
    let body_sites = body_sites(db.db(), func);
    let sites = body_sites.java();
    let access = |name: &str| {
        bwsm.body
            .exprs
            .iter()
            .find(|(_, e)| matches!(e, Expr::FieldAccess { name: n, .. } if n == name))
            .map(|(id, _)| id)
            .unwrap_or_else(|| panic!("the access of {name}"))
    };
    let spelled =
        |name: &str| -> Option<Vec<SmolStr>> { sites.qualified_name(&bwsm.body, access(name)) };
    assert_eq!(spelled("util"), Some(vec!["java".into(), "util".into()]));
    assert_eq!(
        spelled("UUID"),
        Some(vec!["java".into(), "util".into(), "UUID".into()])
    );
    assert_eq!(
        spelled("g"),
        None,
        "an access through a call spells no name"
    );
    assert_eq!(spelled("h"), None, "nor does one above it");
}

#[test]
fn java_annotated_class_literals_names_method_refs_and_recovery_lower_cleanly() {
    use vlie_item_tree::PrimitiveType;
    use vlie_syntax_kind::SyntaxKind;
    use vlie_test_mocks::TestDb;

    let valid = "@interface A {}\n\
        class C {\n\
            static int f;\n\
            void m() {\n\
                Class<?> a = int @A [].class;\n\
                Class<?> b = C @A [].class;\n\
                int x = @A C.f;\n\
                Object r = int::new;\n\
            }\n\
        }\n";
    let (mut db, sf) = TestDb::single_java(valid);
    db.seal_workspace();
    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(1), 1);
    let bwsm = function_body(db.db(), func);
    assert!(
        !bwsm
            .body
            .exprs
            .iter()
            .any(|(_, e)| matches!(e, Expr::Missing)),
        "annotated array class literals, annotated qualified names, and int::new must not produce Expr::Missing"
    );
    let has_prim_array_lit = bwsm.body.exprs.iter().any(|(_, e)| {
        matches!(
            e,
            Expr::ClassLiteral(TypeRef::Annotated { annotations, inner, .. })
                if annotations[0].name.as_str() == "A"
                    && matches!(&**inner, TypeRef::Array { element, .. }
                        if matches!(element.as_ref(), TypeRef::Primitive(PrimitiveType::Int)))
        )
    });
    assert!(
        has_prim_array_lit,
        "expected int @A [].class as ClassLiteral(int[])"
    );
    let has_class_array_lit = bwsm.body.exprs.iter().any(|(_, e)| {
        matches!(
            e,
            Expr::ClassLiteral(TypeRef::Annotated { annotations, inner, .. })
                if annotations[0].name.as_str() == "A"
                    && matches!(&**inner, TypeRef::Array { element, .. }
                        if matches!(element.as_ref(), TypeRef::Named { name, .. } if name.as_str() == "C"))
        )
    });
    assert!(
        has_class_array_lit,
        "expected C @A [].class as ClassLiteral(C[])"
    );
    let (field, receiver) = bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::FieldAccess { receiver, name } if name == "f" => Some((id, *receiver)),
            _ => None,
        })
        .expect("expected @A C.f as FieldAccess(C, f)");
    assert!(matches!(&bwsm.body.exprs[receiver], Expr::Path(p) if p.segments.as_ref() == ["C"]));
    for (id, kind) in [
        (receiver, SyntaxKind::NAME_REF),
        (field, SyntaxKind::NAME_EXPR),
    ] {
        let ptr = bwsm.source_map.expr_source(id).unwrap().as_ref().unwrap();
        assert_eq!(bwsm.source_map.expr_for_source(ptr), Some(&id));
        assert_eq!(ptr.kind(), kind);
    }
    let has_prim_ctor_ref = bwsm.body.exprs.iter().any(|(_, e)| {
        matches!(
            e,
            Expr::MethodRef {
                receiver: None,
                type_ref: Some(TypeRef::Primitive(PrimitiveType::Int)),
                method_name,
                ..
            } if method_name == "new"
        )
    });
    assert!(
        has_prim_ctor_ref,
        "expected int::new as MethodRef(int, new)"
    );

    // Malformed primitive in value position (`Object c = int;`) must bind
    // Expr::Missing to a real SyntaxKind::ERROR node (REQ-2606).
    let invalid = "class Bad { void m(int e) { Object c = int; switch (e) { case any; } } }";
    let (mut db, sf) = TestDb::single_java(invalid);
    db.seal_workspace();
    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0);
    let bwsm = function_body(db.db(), func);
    let mut saw_missing = false;
    for (expr_id, expr) in bwsm.body.exprs.iter() {
        if matches!(expr, Expr::Missing) {
            saw_missing = true;
            let ptr = bwsm
                .source_map
                .expr_source(expr_id)
                .and_then(|p| p.as_ref())
                .expect("Expr::Missing must have a source map pointer");
            assert_eq!(
                ptr.kind(),
                SyntaxKind::ERROR,
                "Expr::Missing must map to SyntaxKind::ERROR, got {:?}",
                ptr.kind()
            );
        }
    }
    assert!(saw_missing, "expected Expr::Missing for `Object c = int;`");
}

#[test]
fn script_statement_body_maps_expressions_without_relowering_declarations() {
    let mut db = vlie_test_mocks::TestDb::new();
    let (file, id) = db.add_file_lang(
        "consume(12 + 30)\nfun consume(n: Int) {}",
        vlie_core::Language::KotlinScript,
    );
    db.seal_workspace();
    let func = FunctionLoc::script(db.db(), id);
    let lowered = function_body(db.db(), func);
    assert!(
        lowered
            .source_map
            .expr_sources()
            .any(|(ptr, _)| ptr.kind() == vlie_syntax_kind::SyntaxKind::KT_BINARY_EXPR)
    );
    assert_eq!(file_functions(db.db(), file).len(), 1);
}

/// The expression body of a member of a class declared in a body has no
/// block of its own, so a `when` subject in it records none: the blocks and
/// lambdas around the class belong to other bodies.
#[test]
fn kotlin_sites_record_no_outer_block_for_a_when_subject_in_an_expression_body() {
    let member = "fun r(v: Int) = when (val x = v) { 1 -> x else -> 0 }";
    for (source, class) in [
        (
            format!("fun f() {{ val o = object {{ {member} }} }}"),
            InnerClass::Anonymous(0),
        ),
        (
            format!("fun f() {{ class L {{ {member} }} }}"),
            InnerClass::Local(0),
        ),
        (
            format!("fun f() {{ a {{ object {{ {member} }} }} }}"),
            InnerClass::Anonymous(0),
        ),
    ] {
        let (mut db, sf) = vlie_test_mocks::TestDb::single_kotlin(&source);
        db.seal_workspace();
        let outer = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0);
        let func = outer.child(
            db.db(),
            InnerStep {
                class,
                member: InnerMember::Method(0),
            },
        );
        let bwsm = function_body(db.db(), func);
        let (subject, _) = bwsm
            .body
            .bindings
            .iter()
            .find(|(_, binding)| binding.name == "x")
            .expect("the subject of the `when`");
        let sites = body_sites(db.db(), func);
        assert_eq!(
            sites.kotlin().local_declaration_block_in_body(subject),
            None,
            "{source}"
        );
    }
}

/// The sites of a body are relative to it, so text added before it leaves
/// them equal.
#[test]
fn kotlin_sites_of_an_expression_body_ignore_text_before_the_body() {
    let member = "object { fun r(v: Int) = when (val x = v) { 1 -> x else -> 0 } }";
    let shorter = format!("fun f() {{ val o = {member} }}");
    let longer = format!("// a comment\nfun f() {{ val before = 1\n    val o = {member} }}");
    let lower = |source: &str| {
        let (mut db, sf) = vlie_test_mocks::TestDb::single_kotlin(source);
        db.seal_workspace();
        let outer = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0);
        let func = outer.child(
            db.db(),
            InnerStep {
                class: InnerClass::Anonymous(0),
                member: InnerMember::Method(0),
            },
        );
        format!("{:?}", body_sites(db.db(), func).kotlin())
    };
    assert_eq!(lower(&shorter), lower(&longer));
}

#[test]
fn with_match_flow_clears_existing_tables_when_empty() {
    let expr: ExprId<'static> = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(0));
    let populated = InferenceResult::empty().with_match_flow(
        vec![(expr, vlie_hir_queries::flow::WhenCoverage::Exhaustive)],
        vec![expr],
    );
    assert_eq!(
        populated.when_coverage(),
        &[(expr, vlie_hir_queries::flow::WhenCoverage::Exhaustive)]
    );
    assert_eq!(populated.java_exhaustive_switches(), &[expr]);

    let cleared = populated.with_match_flow(Vec::new(), Vec::new());
    assert!(cleared.when_coverage().is_empty());
    assert!(cleared.java_exhaustive_switches().is_empty());
}
