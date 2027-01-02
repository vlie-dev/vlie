// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use la_arena::{Arena, ArenaMap, Idx, RawIdx};
use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_hir_model::{
    AnnotationRef, Binding, BindingId, Body, BodySourceMap, CstPtr, Expr, ExprId, ExprSet,
    FunctionSignature, JavaSites, PatId, StmtId, validate_body,
};
use vlie_item_tree::TypeRef;
use vlie_parse_queries::{AstNode, ParseMode, parse_java};
use vlie_salsa::{DeclOrigin, FqName, TypeId, VlieDatabase};
use vlie_syntax_kind::SyntaxKind;

#[test]
fn cst_ptr_to_node_returns_none_for_out_of_range_root() {
    let root = parse_java("class A { int x = 1; }", ParseMode::Full)
        .tree()
        .syntax()
        .clone();
    let field = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::FIELD_DECL)
        .expect("field node");
    // Pointer starting before `field`'s offset must return None, not panic.
    let before = CstPtr::new(
        TextRange::new(TextSize::from(0), TextSize::from(5)),
        SyntaxKind::CLASS_DECL,
    );
    assert!(before.node_in_file(&field, TextSize::default()).is_none());
    // Pointer extending past the file root must return None, not panic.
    let past_end = CstPtr::new(
        TextRange::new(TextSize::from(100), TextSize::from(120)),
        SyntaxKind::CLASS_DECL,
    );
    assert!(past_end.node_in_file(&root, TextSize::default()).is_none());
    // Valid pointer inside `field` still resolves.
    let valid = CstPtr::new(field.text_range(), SyntaxKind::FIELD_DECL);
    assert_eq!(valid.node_in_file(&root, TextSize::default()), Some(field));
}

#[test]
fn validate_body_checks_nested_ids_and_side_tables() {
    let db = VlieDatabase::new();
    let dangling_expr: ExprId<'_> = Idx::from_raw(RawIdx::from_u32(99));
    let dangling_pat: PatId<'_> = Idx::from_raw(RawIdx::from_u32(99));
    let dangling_context_pat: PatId<'_> = Idx::from_raw(RawIdx::from_u32(98));
    let context_type = TypeRef::named(Vec::new(), vlie_item_tree::Name::new("Context"));
    let dangling_stmt: StmtId<'_> = Idx::from_raw(RawIdx::from_u32(99));
    let dangling_binding: BindingId<'_> = Idx::from_raw(RawIdx::from_u32(99));

    let mut exprs: Arena<Expr<'_>> = Arena::default();
    let e0 = exprs.alloc(Expr::Missing);
    let anon_ty = TypeId::new(&db, DeclOrigin::Error, FqName::empty());
    let e_anon = exprs.alloc(Expr::NewAnonymous {
        base_type: TypeRef::named(Vec::new(), vlie_item_tree::Name::new("A")),
        args: Box::new([]),
        type_args: Box::new([]),
        anonymous_type_id: anon_ty,
        outer: Some(dangling_expr),
    });
    let e_lambda = exprs.alloc(Expr::Lambda {
        params: Box::new([]),
        param_types: Box::new([]),
        return_type: None,
        body: e0,
        label: None,
        signature: Some(Box::new(FunctionSignature {
            receiver_type: None,
            context_params: Box::new([(dangling_context_pat, context_type.clone())]),
            type_params: Box::new([]),
            param_defaults: Box::new([(dangling_pat, dangling_expr)]),
            vararg: Some(dangling_pat),
        })),
    });
    let e_annotated = exprs.alloc(Expr::Annotated {
        expr: e0,
        annotations: Box::new([AnnotationRef {
            name: SmolStr::new_inline("A"),
            qualifier: None,
            arguments: Box::new([dangling_expr]),
        }]),
    });

    let mut bindings: Arena<Binding<'_>> = Arena::default();
    let b0 = bindings.alloc(Binding {
        name: SmolStr::new_inline("x"),
        is_mutable: false,
        annotations: Box::new([AnnotationRef {
            name: SmolStr::new_inline("A"),
            qualifier: None,
            arguments: Box::new([dangling_expr]),
        }]),
    });

    let mut local_declarations = ArenaMap::default();
    local_declarations.insert(b0, dangling_stmt);
    local_declarations.insert(dangling_binding, dangling_stmt);

    let body = Body {
        exprs,
        bindings,
        body_expr: Some(e0),
        context_params: Box::new([(dangling_context_pat, context_type)]),
        for_update_exprs: ExprSet::from(vec![dangling_expr]),
        loop_condition_tests: ExprSet::from(vec![dangling_expr]),
        statement_exprs: ExprSet::from(vec![dangling_expr]),
        local_declarations,
        ..Body::default()
    };
    let mut violations = validate_body(&body);
    violations.sort();

    let mut expected = vec![
        format!("context_params[0]: PatId {dangling_context_pat:?} out of range (len=0)"),
        format!("expr[{e_lambda:?}]: PatId {dangling_context_pat:?} out of range (len=0)"),
        format!("for_update_exprs[0]: ExprId {dangling_expr:?} out of range (len=4)"),
        format!("loop_condition_tests[0]: ExprId {dangling_expr:?} out of range (len=4)"),
        format!("statement_exprs[0]: ExprId {dangling_expr:?} out of range (len=4)"),
        format!("local_declarations[{b0:?}]: StmtId {dangling_stmt:?} out of range (len=0)"),
        format!(
            "local_declarations[{dangling_binding:?}]: BindingId {dangling_binding:?} out of range (len=1)"
        ),
        format!(
            "local_declarations[{dangling_binding:?}]: StmtId {dangling_stmt:?} out of range (len=0)"
        ),
        format!("expr[{e_anon:?}]: ExprId {dangling_expr:?} out of range (len=4)"),
        format!("expr[{e_lambda:?}]: PatId {dangling_pat:?} out of range (len=0)"),
        format!("expr[{e_lambda:?}]: ExprId {dangling_expr:?} out of range (len=4)"),
        format!("expr[{e_lambda:?}]: PatId {dangling_pat:?} out of range (len=0)"),
        format!("expr[{e_annotated:?}]: ExprId {dangling_expr:?} out of range (len=4)"),
        format!("binding[{b0:?}]: ExprId {dangling_expr:?} out of range (len=4)"),
    ];
    expected.sort();
    assert_eq!(violations, expected);
}

#[test]
fn malformed_cyclic_arenas_terminate_without_panic() {
    let body = Body::default();
    let foreign_binding = Idx::from_raw(RawIdx::from_u32(42));
    assert!(!body.is_property(foreign_binding));

    // 3. Cyclic `Expr::Annotated` in `Body::unannotated`, plus out-of-bounds id.
    let mut ann_exprs: Arena<Expr<'_>> = Arena::default();
    let a0 = ann_exprs.alloc(Expr::Missing);
    let a1 = ann_exprs.alloc(Expr::Annotated {
        expr: a0,
        annotations: Box::new([]),
    });
    ann_exprs[a0] = Expr::Annotated {
        expr: a1,
        annotations: Box::new([]),
    };
    let ann_body = Body {
        exprs: ann_exprs,
        ..Body::default()
    };
    assert_eq!(ann_body.unannotated(a0), None);
    let dangling: ExprId<'_> = Idx::from_raw(RawIdx::from_u32(99));
    assert_eq!(ann_body.unannotated(dangling), None);

    // 4. Cyclic `Expr::FieldAccess` in `BodySourceMap::expr_diagnostic_range_in_body`
    // and `JavaSites::qualified_name`.
    let mut chain_exprs: Arena<Expr<'_>> = Arena::default();
    let f0 = chain_exprs.alloc(Expr::Missing);
    let f1 = chain_exprs.alloc(Expr::FieldAccess {
        receiver: f0,
        name: SmolStr::new_inline("b"),
    });
    chain_exprs[f0] = Expr::FieldAccess {
        receiver: f1,
        name: SmolStr::new_inline("a"),
    };
    let chain_body = Body {
        exprs: chain_exprs,
        ..Body::default()
    };
    let source_map = BodySourceMap::default();
    assert_eq!(
        source_map.expr_diagnostic_range_in_body(&chain_body, f0),
        TextRange::default()
    );
    let mut java_sites = JavaSites::default();
    java_sites.record_name_chain(f0);
    assert_eq!(java_sites.qualified_name(&chain_body, f0), None);
}

#[test]
fn overflowing_literal_side_table_rejects_foreign_expression_ids() {
    let mut body = Body::default();
    let literal = body.exprs.alloc(Expr::Literal(vlie_hir_model::Literal {
        kind: vlie_hir_model::LiteralKind::Long(i64::MAX),
    }));
    body.overflowing_literals = ExprSet::from(vec![literal]);
    assert!(validate_body(&body).is_empty());
    let foreign = Idx::from_raw(RawIdx::from_u32(99));
    body.overflowing_literals = ExprSet::from(vec![literal, foreign]);
    assert_eq!(
        validate_body(&body),
        [format!(
            "overflowing_literals[1]: ExprId {foreign:?} out of range (len=1)"
        )]
    );
}

#[test]
fn validator_rejects_dangling_optional_expression_and_label_edges() {
    use vlie_hir_model::{BinaryOp, ForEachOp, LabelId, MatchArm, UnaryOp};
    let bad: ExprId<'_> = Idx::from_raw(RawIdx::from_u32(99));
    let pat: PatId<'_> = Idx::from_raw(RawIdx::from_u32(99));
    let stmt: StmtId<'_> = Idx::from_raw(RawIdx::from_u32(99));
    let binding: BindingId<'_> = Idx::from_raw(RawIdx::from_u32(99));
    let label: LabelId = Idx::from_raw(RawIdx::from_u32(99));
    let ty = TypeRef::named(Vec::new(), vlie_item_tree::Name::new("T"));
    // Each input has one expression and no other arena entries. The exact
    // count detects an omitted check even when several edges share an id.
    let cases = [
        (Expr::LocalRef(binding), 1),
        (
            Expr::Call {
                receiver: Some(bad),
                outer: Some(bad),
                method_name: "m".into(),
                args: Box::new([bad, bad]),
                arg_names: Box::new([]),
                type_args: Box::new([]),
            },
            4,
        ),
        (
            Expr::FieldAccess {
                receiver: bad,
                name: "x".into(),
            },
            1,
        ),
        (
            Expr::Index {
                base: bad,
                index: bad,
            },
            2,
        ),
        (
            Expr::MethodRef {
                receiver: Some(bad),
                type_ref: None,
                method_name: "m".into(),
                type_args: Box::new([]),
            },
            1,
        ),
        (
            Expr::BinaryOp {
                lhs: bad,
                rhs: bad,
                op: BinaryOp::Add,
            },
            2,
        ),
        (
            Expr::UnaryOp {
                expr: bad,
                op: UnaryOp::Neg,
            },
            1,
        ),
        (
            Expr::TypeCheck {
                expr: bad,
                target_type: ty.clone(),
                negated: false,
                binding: Some(binding),
                pattern: Some(pat),
            },
            3,
        ),
        (
            Expr::If {
                condition: bad,
                then_branch: bad,
                else_branch: Some(bad),
            },
            3,
        ),
        (
            Expr::Loop {
                body: bad,
                step: Some(bad),
                label: Some(label),
            },
            3,
        ),
        (
            Expr::Break {
                value: Some(bad),
                label: Some(label),
            },
            2,
        ),
        (Expr::Continue { label: Some(label) }, 1),
        (
            Expr::Return {
                value: None,
                target: Some(label),
            },
            1,
        ),
        (
            Expr::Return {
                value: Some(bad),
                target: Some(label),
            },
            2,
        ),
        (
            Expr::Block {
                stmts: Box::new([stmt]),
                tail: Some(bad),
                label: Some(label),
            },
            3,
        ),
        (
            Expr::Match {
                scrutinee: bad,
                arms: Box::new([MatchArm {
                    pat,
                    guard: Some(bad),
                    body: bad,
                    falls_through: false,
                }]),
                is_expression: true,
            },
            4,
        ),
        (
            Expr::New {
                type_ref: ty.clone(),
                args: Box::new([bad]),
                type_args: Box::new([]),
                outer: Some(bad),
                diamond: false,
            },
            2,
        ),
        (
            Expr::ArrayNew {
                element_type: ty.clone(),
                dimensions: Box::new([bad]),
                initializer: Some(bad),
            },
            2,
        ),
        (
            Expr::ArrayInit {
                element_type: Some(ty),
                elements: Box::new([bad]),
            },
            1,
        ),
        (
            Expr::WhenIn {
                subject: bad,
                container: bad,
                negated: false,
            },
            2,
        ),
        (
            Expr::Lambda {
                params: Box::new([pat]),
                param_types: Box::new([None]),
                return_type: None,
                body: bad,
                label: Some(label),
                signature: None,
            },
            3,
        ),
        (
            Expr::Assert {
                condition: bad,
                message: Some(bad),
            },
            2,
        ),
        (
            Expr::ForEach {
                source: bad,
                op: ForEachOp::Start,
            },
            1,
        ),
        (
            Expr::Try {
                body: bad,
                catches: Box::new([vlie_hir_model::CatchClause {
                    binding,
                    exception_types: Box::new([]),
                    body: bad,
                }]),
                finally: Some(bad),
                resource: Some(binding),
            },
            5,
        ),
        (Expr::ClassRef(vlie_hir_model::ClassRefTarget::Expr(bad)), 1),
    ];
    for (number, (expr, count)) in cases.into_iter().enumerate() {
        let mut body = Body::default();
        let root = body.exprs.alloc(expr);
        body.body_expr = Some(root);
        let errors = validate_body(&body);
        assert_eq!(errors.len(), count, "case {number}: {errors:?}");
        assert!(
            errors
                .iter()
                .all(|err| err.starts_with(&format!("expr[{root:?}]"))
                    && err.contains("out of range"))
        );
    }
}

#[test]
fn validator_checks_pattern_and_statement_references_in_separate_arenas() {
    use vlie_hir_model::{Pat, Stmt};
    let mut body = Body::default();
    let bad_expr = Idx::from_raw(RawIdx::from_u32(99));
    let bad_pat = Idx::from_raw(RawIdx::from_u32(99));
    let bad_binding = Idx::from_raw(RawIdx::from_u32(99));
    let bad_type = TypeRef::named(Vec::new(), vlie_item_tree::Name::new("T"));
    let bind = body.pats.alloc(Pat::Bind {
        binding: bad_binding,
        subpat: Some(bad_pat),
    });
    let literal = body.pats.alloc(Pat::Literal(bad_expr));
    let type_test = body.pats.alloc(Pat::TypeTest {
        type_ref: bad_type,
        binding: Some(bad_binding),
        negated: false,
    });
    let destructure = body.pats.alloc(Pat::Destructure {
        type_ref: None,
        fields: Box::new([bad_pat]),
    });
    let or = body.pats.alloc(Pat::Or(Box::new([bad_pat])));
    let let_stmt = body.stmts.alloc(Stmt::Let {
        pat: bad_pat,
        type_ref: None,
        initializer: Some(bad_expr),
        delegate: Some(bad_expr),
        is_mutable: false,
    });
    let expr_stmt = body.stmts.alloc(Stmt::Expr(bad_expr));
    assert_eq!(
        validate_body(&body),
        [
            format!("stmt[{let_stmt:?}]: PatId {bad_pat:?} out of range (len=5)"),
            format!("stmt[{let_stmt:?}]: ExprId {bad_expr:?} out of range (len=0)"),
            format!("stmt[{let_stmt:?}]: ExprId {bad_expr:?} out of range (len=0)"),
            format!("stmt[{expr_stmt:?}]: ExprId {bad_expr:?} out of range (len=0)"),
            format!("pat[{bind:?}]: BindingId {bad_binding:?} out of range (len=0)"),
            format!("pat[{bind:?}]: PatId {bad_pat:?} out of range (len=5)"),
            format!("pat[{literal:?}]: ExprId {bad_expr:?} out of range (len=0)"),
            format!("pat[{type_test:?}]: BindingId {bad_binding:?} out of range (len=0)"),
            format!("pat[{destructure:?}]: PatId {bad_pat:?} out of range (len=5)"),
            format!("pat[{or:?}]: PatId {bad_pat:?} out of range (len=5)"),
        ]
    );
}

#[test]
fn cst_pointer_with_out_of_file_base_and_range_does_not_overflow() {
    let root = parse_java("class A {}", ParseMode::Full)
        .tree()
        .syntax()
        .clone();
    let pointer = CstPtr::new(TextRange::new(1.into(), 2.into()), SyntaxKind::CLASS_DECL);
    assert_eq!(pointer.node_in_file(&root, TextSize::from(u32::MAX)), None);
}
