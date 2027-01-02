// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_lower_java::{
    lower_default_constructor, lower_enum_constant, lower_field_initializer, lower_on_java,
};
use vlie_hir_model::{
    BinaryOp, BodyWithSourceMap, Expr, ExprId, ForEachOp, IntroductionRule, Pat, ResourceClose,
    Stmt,
};
use vlie_item_tree::{PrimitiveType, TypeRef};
use vlie_syntax_kind::SyntaxKind;

use crate::common::{JavaCase, int_value, source_text};

fn path<'db>(body: &BodyWithSourceMap<'db>, name: &str) -> Vec<ExprId<'db>> {
    body.body
        .exprs
        .iter()
        .filter_map(|(id, expr)| {
            matches!(expr, Expr::Path(p) if p.segments.as_ref() == [name]).then_some(id)
        })
        .collect()
}

fn call<'db>(body: &BodyWithSourceMap<'db>, name: &str) -> ExprId<'db> {
    body.body
        .exprs
        .iter()
        .find_map(|(id, expr)| {
            matches!(expr, Expr::Call { method_name, .. } if method_name == name).then_some(id)
        })
        .expect("call")
}

#[test]
fn method_parameters_exclude_receiver_and_preserve_finality() {
    let case = JavaCase::new("class C { void f(C this, final int x, int y) {} }");
    let body = case.lower_method("f");
    let bindings: Vec<_> = body
        .body
        .params
        .iter()
        .map(|&pat| {
            let Pat::Bind { binding, .. } = body.body.pats[pat] else {
                panic!("parameter pattern");
            };
            let binding = &body.body.bindings[binding];
            (binding.name.as_str(), binding.is_mutable)
        })
        .collect();
    assert_eq!(bindings, [("x", false), ("y", true)]);
}

#[test]
fn declaration_without_body_does_not_allocate_an_expression() {
    let case = JavaCase::new("interface C { int f(int x); }");
    let body = case.lower_method("f");
    assert!(body.body.body_expr.is_none());
    assert!(body.body.exprs.is_empty());
    assert_eq!(body.body.params.len(), 1);
}

#[test]
fn compact_constructor_has_record_component_parameters() {
    let case = JavaCase::new("record R(int x, String y) { R { } }");
    let ctor = case
        .root()
        .descendants()
        .find(|n| n.kind() == SyntaxKind::CONSTRUCTOR_DECL)
        .unwrap();
    let body = case.lower_member(&ctor);
    let names: Vec<_> = body
        .body
        .params
        .iter()
        .map(|&pat| {
            let Pat::Bind { binding, .. } = body.body.pats[pat] else {
                panic!("component binding");
            };
            body.body.bindings[binding].name.as_str()
        })
        .collect();
    assert_eq!(names, ["x", "y"]);
}

#[test]
fn explicit_constructor_invocation_prevents_an_implicit_super_call() {
    for (text, expected) in [("", "super"), ("super(1);", "super"), ("this(1);", "this")] {
        let source = format!("class C {{ C() {{ {text} }} }}");
        let case = JavaCase::new(&source);
        let ctor = case
            .root()
            .descendants()
            .find(|n| n.kind() == SyntaxKind::CONSTRUCTOR_DECL)
            .unwrap();
        let body = case.lower_member(&ctor);
        let root = body.body.body_expr.unwrap();
        let Expr::Block { stmts, .. } = &body.body.exprs[root] else {
            panic!("constructor block");
        };
        assert_eq!(stmts.len(), 1);
        let Stmt::Expr(expr) = body.body.stmts[stmts[0]] else {
            panic!("constructor invocation");
        };
        let Expr::Call {
            method_name, args, ..
        } = &body.body.exprs[expr]
        else {
            panic!("constructor call");
        };
        assert_eq!(method_name, expected);
        if text.is_empty() {
            assert!(args.is_empty());
            assert_eq!(
                source_text(&source, body.source_map.report_sites[&expr].range),
                "{"
            );
        } else {
            assert_eq!(int_value(&body, args[0]), 1);
        }
    }
}

#[test]
fn default_constructor_reports_super_at_the_class_keyword() {
    let source = "class C {}";
    let case = JavaCase::new(source);
    let class = case
        .root()
        .descendants()
        .find(|n| n.kind() == SyntaxKind::CLASS_DECL)
        .unwrap();
    let mut ctx = case.ctx();
    let root = lower_default_constructor(&mut ctx, &class).unwrap();
    let body = ctx.finish(Box::new([]), Some(root));
    let super_call = call(&body, "super");
    assert_eq!(
        source_text(source, body.source_map.report_sites[&super_call].range),
        "class"
    );
    let mut ctx = case.ctx();
    assert!(lower_default_constructor(&mut ctx, &case.root()).is_none());
}

#[test]
fn declaration_initializers_are_selected_by_declarator_name() {
    let case = JavaCase::new("class C { int a = 1, b = 2, c; }");
    let field = case
        .root()
        .descendants()
        .find(|n| n.kind() == SyntaxKind::FIELD_DECL)
        .unwrap();
    for (name, expected) in [("a", Some(1)), ("b", Some(2)), ("c", None), ("other", None)] {
        let mut ctx = case.ctx();
        let value = lower_field_initializer(&mut ctx, &field, name);
        let body = ctx.finish(Box::new([]), value);
        assert_eq!(value.map(|id| int_value(&body, id)), expected);
    }
}

#[test]
fn enum_constants_lower_as_creations_with_their_own_arguments() {
    let source = "enum E { ONE(1), TWO(2) { void m() {} }, THREE; }";
    let case = JavaCase::new(source);
    let nodes: Vec<_> = case
        .root()
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::ENUM_CONSTANT)
        .collect();
    assert_eq!(nodes.len(), 3);
    for (index, node) in nodes.iter().enumerate() {
        let mut ctx = case.ctx();
        let root = lower_enum_constant(&mut ctx, node, "E");
        let body = ctx.finish(Box::new([]), Some(root));
        let (ty, args) = match &body.body.exprs[root] {
            Expr::NewAnonymous {
                base_type, args, ..
            } if index == 1 => {
                assert_eq!(body.body.anonymous_classes[0].methods[0].name, "m");
                assert!(body.body.anonymous_classes[0].is_enum_constant_body());
                (base_type, args)
            }
            Expr::New { type_ref, args, .. } if index != 1 => (type_ref, args),
            _ => panic!("expected enum creation"),
        };
        assert!(matches!(ty, TypeRef::Named { name, .. } if name.as_str() == "E"));
        if index < 2 {
            assert_eq!(
                args.iter()
                    .map(|&arg| int_value(&body, arg))
                    .collect::<Vec<_>>(),
                [index as i64 + 1]
            );
        } else {
            assert!(args.is_empty());
            let ptr = body.source_map.expr_map_back[root].as_ref().unwrap();
            assert_eq!(source_text(source, ptr.range).trim(), "THREE");
        }
    }
}

#[test]
fn local_declarators_keep_dimensions_and_initializer() {
    let case = JavaCase::new("class C { void f() { int a[] = null, b = 2; } }");
    let body = case.lower_method("f");
    let declarations: Vec<_> = body
        .body
        .stmts
        .iter()
        .filter_map(|(_, stmt)| {
            if let Stmt::Let {
                pat,
                type_ref: Some(ty),
                initializer: Some(init),
                ..
            } = stmt
            {
                let Pat::Bind { binding, .. } = body.body.pats[*pat] else {
                    panic!("declarator binding");
                };
                Some((body.body.bindings[binding].name.as_str(), ty, *init))
            } else {
                None
            }
        })
        .collect();
    let [("a", a, _), ("b", b, b_init)] = declarations.as_slice() else {
        panic!("two declarators");
    };
    assert!(
        matches!(a, TypeRef::Array { element, .. } if **element == TypeRef::Primitive(PrimitiveType::Int))
    );
    assert_eq!(**b, TypeRef::Primitive(PrimitiveType::Int));
    assert_eq!(int_value(&body, *b_init), 2);
}

#[test]
fn short_circuit_pattern_scopes_are_open_only_on_the_correct_operand() {
    for (condition, visible) in [
        ("o instanceof String s && test(s)", true),
        ("o instanceof String s || test(s)", false),
        ("!(o instanceof String s) || test(s)", true),
        ("!(o instanceof String s) && test(s)", false),
    ] {
        let case = JavaCase::new(&format!(
            "class C {{ void f(Object o) {{ if ({condition}) {{}} }} }}"
        ));
        let body = case.lower_method("f");
        let uses = path(&body, "s");
        let [use_id] = uses.as_slice() else {
            panic!("one use of pattern variable");
        };
        assert_eq!(
            body.scopes.local_named(*use_id, "s").is_some(),
            visible,
            "{condition}"
        );
    }
}

#[test]
fn pattern_variables_after_an_abrupt_branch_keep_conditional_scope_rule() {
    let case = JavaCase::new(
        "class C { void f(Object o) { if (!(o instanceof String s)) return; test(s); } }",
    );
    let body = case.lower_method("f");
    let use_id = path(&body, "s")[0];
    let binding = body
        .scopes
        .local_named(use_id, "s")
        .expect("introduced pattern binding");
    let introduction = body
        .scopes
        .iter()
        .find_map(|(_, scope)| {
            scope
                .bindings
                .contains(&binding)
                .then_some(scope.introduced_by.as_ref())
                .flatten()
        })
        .expect("conditional introduction");
    let IntroductionRule::If {
        abrupt,
        normal: None,
    } = introduction.rule
    else {
        panic!("if introduction rule");
    };
    assert!(matches!(
        body.body.exprs[abrupt],
        Expr::Return { value: None, .. }
    ));
}

#[test]
fn duplicate_pattern_names_on_or_record_one_conflict_at_the_operator() {
    let source = "class C { boolean f(Object x, Object y) { return x instanceof String s || y instanceof String s; } }";
    let case = JavaCase::new(source);
    let body = case.lower_method("f");
    let [(range, name)] = body.source_map.conflicting_pattern_variables.as_slice() else {
        panic!("one conflict");
    };
    assert_eq!(name, "s");
    assert_eq!(source_text(source, *range), "||");
}

#[test]
fn for_update_is_a_separate_step_and_continue_keeps_its_label() {
    let case = JavaCase::new(
        "class C { void f() { outer: for (int i = 0; i < 10; i++, tick()) { continue outer; } } }",
    );
    let body = case.lower_method("f");
    let (_, step, label) = body
        .body
        .exprs
        .iter()
        .find_map(|(_, expr)| match expr {
            Expr::Loop {
                body,
                step: Some(step),
                label: Some(label),
            } => Some((*body, *step, *label)),
            _ => None,
        })
        .expect("labeled for loop");
    assert_eq!(body.body.labels[label].name, "outer");
    let Expr::Block { stmts, .. } = &body.body.exprs[step] else {
        panic!("for update block");
    };
    let [first, second] = stmts.as_ref() else {
        panic!("two updates");
    };
    let Stmt::Expr(first) = body.body.stmts[*first] else {
        panic!("first update");
    };
    let Stmt::Expr(second) = body.body.stmts[*second] else {
        panic!("second update");
    };
    assert!(matches!(body.body.exprs[first], Expr::PostIncrement { .. }));
    assert_eq!(second, call(&body, "tick"));
    assert!(body.body.for_update_exprs.contains(&first));
    assert!(body.body.for_update_exprs.contains(&second));
    assert!(
        body.body
            .exprs
            .iter()
            .any(|(_, expr)| matches!(expr, Expr::Continue { label: Some(l) } if *l == label))
    );
}

#[test]
fn while_and_do_while_have_distinct_continue_paths() {
    let case = JavaCase::new(
        "class C { void f() { while (check()) { continue; } do { continue; } while (again()); } }",
    );
    let body = case.lower_method("f");
    let steps: Vec<_> = body
        .body
        .exprs
        .iter()
        .filter_map(|(_, expr)| {
            if let Expr::Loop { step, .. } = expr {
                Some(*step)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(steps.len(), 2);
    assert!(steps[0].is_none());
    let step = steps[1].expect("do-while tests condition in its step");
    assert!(
        matches!(&body.body.exprs[step], Expr::If { condition, .. } if matches!(body.body.exprs[*condition], Expr::UnaryOp { expr, op: vlie_hir_model::UnaryOp::Not } if expr == call(&body, "again")))
    );
}

#[test]
fn enhanced_for_evaluates_source_once_and_keeps_operations_distinct() {
    let case = JavaCase::new("class C { void f() { for (final int n : source()) { use(n); } } }");
    let body = case.lower_method("f");
    let source = call(&body, "source");
    let ops: Vec<_> = body
        .body
        .exprs
        .iter()
        .filter_map(|(_, expr)| {
            if let Expr::ForEach { source, op } = expr {
                Some((*source, *op))
            } else {
                None
            }
        })
        .collect();
    assert_eq!(ops.len(), 3);
    assert_eq!(ops[0], (source, ForEachOp::Start));
    assert_eq!(ops[1].1, ForEachOp::HasNext);
    assert_eq!(ops[2], (ops[1].0, ForEachOp::Next));
    let binding = body.scopes.local_named(path(&body, "n")[0], "n").unwrap();
    assert!(!body.body.bindings[binding].is_mutable);
}

#[test]
fn assert_and_synchronized_keep_condition_message_and_lock_separate() {
    let case = JavaCase::new(
        "class C { void f() { assert check() : message(); synchronized (lock()) { inside(); } } }",
    );
    let body = case.lower_method("f");
    let check = call(&body, "check");
    let message = call(&body, "message");
    let lock = call(&body, "lock");
    assert!(body.body.exprs.iter().any(|(_, expr)| matches!(expr, Expr::Assert { condition, message: Some(m) } if *condition == check && *m == message)));
    assert!(body.body.exprs.iter().any(|(_, expr)| matches!(expr, Expr::Synchronized { lock: l, body: block } if *l == lock && matches!(body.body.exprs[*block], Expr::Block { .. }))));
}

#[test]
fn try_resources_close_independently_inside_the_written_finally() {
    let case = JavaCase::new(
        "class C { void f() { try (R first = open(); R second = open()) { use(); } finally { cleanup(); } } }",
    );
    let body = case.lower_method("f");
    let outer = body
        .body
        .exprs
        .iter()
        .find_map(|(_, expr)| match expr {
            Expr::Try {
                body,
                finally: Some(cleanup),
                resource: None,
                ..
            } => Some((*body, *cleanup)),
            _ => None,
        })
        .expect("written try/finally");
    assert!(matches!(&body.body.exprs[outer.1], Expr::Block { .. }));
    let mut cursor = outer.0;
    for name in ["first", "second"] {
        let Expr::Block { stmts, .. } = &body.body.exprs[cursor] else {
            panic!("resource declaration and guarded body");
        };
        let [decl, guarded] = stmts.as_ref() else {
            panic!("one declaration, one try");
        };
        let Stmt::Let { pat, .. } = body.body.stmts[*decl] else {
            panic!("resource declaration");
        };
        let Pat::Bind { binding, .. } = body.body.pats[pat] else {
            panic!("resource binding");
        };
        assert_eq!(body.body.bindings[binding].name, name);
        let Stmt::Expr(guarded) = body.body.stmts[*guarded] else {
            panic!("resource try");
        };
        let Expr::Try {
            body: inner,
            resource: Some(res),
            finally: Some(close),
            ..
        } = body.body.exprs[guarded]
        else {
            panic!("resource-specific cleanup");
        };
        assert_eq!(res, binding);
        let Expr::If {
            condition,
            else_branch: None,
            ..
        } = body.body.exprs[close]
        else {
            panic!("null guarded close");
        };
        assert!(matches!(
            body.body.exprs[condition],
            Expr::BinaryOp {
                op: BinaryOp::Ne,
                ..
            }
        ));
        assert!(
            body.source_map
                .resource_close_targets()
                .any(|r| matches!(r, ResourceClose::Declared(b) if *b == binding))
        );
        cursor = inner;
    }
}

#[test]
fn expression_resource_remembers_the_existing_value() {
    let case = JavaCase::new("class C { void f(R existing) { try (existing) { use(); } } }");
    let body = case.lower_method("f");
    let existing = path(&body, "existing")[0];
    let closes: Vec<_> = body.source_map.resource_close_targets().collect();
    assert_eq!(closes.len(), 1);
    assert!(matches!(closes[0], ResourceClose::Expression(id) if *id == existing));
}

#[test]
fn union_catch_is_immutable_and_single_catch_is_mutable() {
    let case = JavaCase::new(
        "class C { void f() { try { use(); } catch (A | B many) { use(many); } catch (C one) { use(one); } } }",
    );
    let body = case.lower_method("f");
    let catches = body
        .body
        .exprs
        .iter()
        .find_map(|(_, expr)| {
            if let Expr::Try { catches, .. } = expr {
                Some(catches)
            } else {
                None
            }
        })
        .unwrap();
    assert_eq!(catches.len(), 2);
    assert_eq!(catches[0].exception_types.len(), 2);
    assert_eq!(catches[1].exception_types.len(), 1);
    assert!(!body.body.bindings[catches[0].binding].is_mutable);
    assert!(body.body.bindings[catches[1].binding].is_mutable);
    assert_eq!(
        body.scopes.local_named(path(&body, "many")[0], "many"),
        Some(catches[0].binding)
    );
    assert_eq!(
        body.scopes.local_named(path(&body, "one")[0], "one"),
        Some(catches[1].binding)
    );
}

#[test]
fn colon_switch_groups_share_prior_declarations_without_duplicating_statements() {
    let case = JavaCase::new(
        "class C { void f(int n) { switch (n) { case 0: int x = 1; case 1: use(x); break; default: other(); } after(); } }",
    );
    let body = case.lower_method("f");
    let arms = body
        .body
        .exprs
        .iter()
        .find_map(|(_, expr)| match expr {
            Expr::Match {
                arms,
                is_expression: false,
                ..
            } => Some(arms),
            _ => None,
        })
        .unwrap();
    assert_eq!(arms.len(), 3);
    assert!(arms[0].falls_through);
    assert!(arms[1].falls_through);
    assert!(!arms[2].falls_through);
    let uses = path(&body, "x");
    let [x] = uses.as_slice() else {
        panic!("one use of x");
    };
    assert!(body.scopes.local_named(*x, "x").is_some());
    assert_eq!(body.scopes.local_named(call(&body, "after"), "x"), None);
    assert_eq!(
        body.body
            .exprs
            .iter()
            .filter(
                |(_, expr)| matches!(expr, Expr::Call { method_name, .. } if method_name == "use")
            )
            .count(),
        1
    );
    assert!(body.source_map.diagnostics.is_empty());
}

#[test]
fn arrow_switch_arms_do_not_fall_through_and_values_remain_expressions() {
    let case = JavaCase::new(
        "class C { int f(int n) { return switch (n) { case 0, 1 -> 2; default -> 3; }; } }",
    );
    let body = case.lower_method("f");
    let arms = body
        .body
        .exprs
        .iter()
        .find_map(|(_, expr)| match expr {
            Expr::Match {
                arms,
                is_expression: true,
                ..
            } => Some(arms),
            _ => None,
        })
        .unwrap();
    assert_eq!(arms.len(), 2);
    assert!(arms.iter().all(|arm| !arm.falls_through));
    let Pat::Or(ref alternatives) = body.body.pats[arms[0].pat] else {
        panic!("two labels");
    };
    assert_eq!(alternatives.len(), 2);
    assert!(matches!(body.body.pats[arms[1].pat], Pat::Wild));
    assert_eq!(int_value(&body, arms[0].body), 2);
    assert_eq!(int_value(&body, arms[1].body), 3);
}

#[test]
fn annotation_lowering_keeps_values_out_of_executable_body() {
    let case = JavaCase::new("class C { @A(12) void f() {} }");
    let method = case.method("f");
    let mut ctx = case.ctx();
    lower_on_java(&mut ctx, &method);
    let body = ctx.finish(Box::new([]), None);
    let [value] = body.body.annotation_values.as_ref() else {
        panic!("annotation value");
    };
    assert_eq!(int_value(&body, *value), 12);
    assert!(body.body.body_expr.is_none());
}

#[test]
fn ternary_duplicate_pattern_conflicts_are_unique_at_the_question_mark() {
    let source = "class C { boolean f(Object a, Object b, Object c, Object d, Object e) { return a instanceof String s ? b instanceof String s && c instanceof String t : d instanceof String s && e instanceof String t; } }";
    let case = JavaCase::new(source);
    let body = case.lower_method("f");
    let conflicts: Vec<_> = body
        .source_map
        .conflicting_pattern_variables
        .iter()
        .map(|(range, name)| (source_text(source, *range), name.as_str()))
        .collect();
    assert_eq!(conflicts, [("?", "s"), ("?", "t")]);
}
