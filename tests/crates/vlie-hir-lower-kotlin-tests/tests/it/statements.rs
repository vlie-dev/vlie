// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Statement driver, lexical scopes and branching constructs.

use crate::synthetic_lowering::lower_expression_body;
use vlie_hir_model::{BinaryOp, ConventionSiteKind, Expr, Literal, LiteralKind, Pat, Stmt};
use vlie_item_tree::TypeRef;
use vlie_syntax_kind::SyntaxKind;

use crate::synthetic_lowering::{syntax, with_ctx, with_expression, with_function};

#[test]
fn compound_assignments_preserve_target_value_and_operator() {
    for (operator, expected) in [
        ("+=", BinaryOp::Add),
        ("-=", BinaryOp::Sub),
        ("*=", BinaryOp::Mul),
        ("/=", BinaryOp::Div),
        ("%=", BinaryOp::Mod),
    ] {
        let node = syntax(
            &format!("fun f() {{ x {operator} 1 }}"),
            SyntaxKind::KT_ASSIGNMENT_STMT,
        );
        with_ctx(|ctx| {
            let root = lower_expression_body(ctx, &node);
            let Expr::CompoundAssign { target, value, op } = ctx.exprs[root] else {
                panic!("expected compound assignment");
            };
            assert_eq!(op, expected);
            assert!(matches!(&ctx.exprs[target], Expr::Path(p) if p.segments[0] == "x"));
            assert!(matches!(
                ctx.exprs[value],
                Expr::Literal(Literal {
                    kind: LiteralKind::Int(1)
                })
            ));
        });
    }
    let node = syntax("fun f() { x = 1 }", SyntaxKind::KT_ASSIGNMENT_STMT);
    with_ctx(|ctx| {
        let root = lower_expression_body(ctx, &node);
        assert!(matches!(ctx.exprs[root], Expr::Assign { .. }));
    });
}

#[test]
fn declaration_initializer_sees_previous_binding_and_tail_sees_new_binding() {
    with_function("fun f(x: Int) { val x = x; x }", false, |r, _| {
        let Pat::Bind {
            binding: parameter, ..
        } = r.body.pats[r.body.params[0]]
        else {
            panic!("parameter")
        };
        let Expr::Block {
            stmts,
            tail: Some(tail),
            ..
        } = &r.body.exprs[r.body.body_expr.unwrap()]
        else {
            panic!("function block")
        };
        let [stmt] = &**stmts else {
            panic!("one declaration")
        };
        let Stmt::Let {
            pat,
            initializer: Some(init),
            ..
        } = r.body.stmts[*stmt]
        else {
            panic!("local declaration")
        };
        let Pat::Bind { binding: local, .. } = r.body.pats[pat] else {
            panic!("local pattern")
        };
        assert_ne!(local, parameter);
        assert_eq!(r.scopes.local_named(init, "x"), Some(parameter));
        assert_eq!(r.scopes.local_named(*tail, "x"), Some(local));
    });
}

#[test]
fn local_declaration_scope_ends_with_the_lexical_block() {
    with_function(
        "fun f() { if (flag) { val hidden = 1; hidden }; hidden }",
        false,
        |r, _| {
            let Expr::Block {
                tail: Some(tail), ..
            } = r.body.exprs[r.body.body_expr.unwrap()]
            else {
                panic!("outer block")
            };
            assert!(matches!(&r.body.exprs[tail], Expr::Path(p) if p.segments[0] == "hidden"));
            assert_eq!(r.scopes.local_named(tail, "hidden"), None);
            let (inner, _) = r
                .body
                .exprs
                .iter()
                .find(|(id, expr)| {
                    *id != tail && matches!(expr, Expr::Path(p) if p.segments[0] == "hidden")
                })
                .expect("inner read");
            assert!(r.scopes.local_named(inner, "hidden").is_some());
        },
    );
}

#[test]
fn lateinit_is_distinguished_from_ordinary_local_variables() {
    with_function(
        "fun f() { lateinit var delayed: String; var ordinary: String = \"\" }",
        false,
        |r, _| {
            let [delayed] = &*r.body.lateinit_locals else {
                panic!("expected one lateinit binding")
            };
            assert_eq!(r.body.bindings[*delayed].name.as_str(), "delayed");
            assert!(r.body.bindings[*delayed].is_mutable);
            assert!(r.body.bindings.iter().any(|(id, binding)| id != *delayed
                && binding.name == "ordinary"
                && binding.is_mutable));
        },
    );
}

#[test]
fn destructuring_evaluates_once_and_skips_untyped_underscore() {
    with_function(
        "fun f() { val (first, _, third) = make(); third }",
        false,
        |r, _| {
            let call_names: Vec<_> = r
                .body
                .exprs
                .iter()
                .filter_map(|(_, e)| {
                    if let Expr::Call { method_name, .. } = e {
                        Some(method_name.as_str())
                    } else {
                        None
                    }
                })
                .collect();
            assert_eq!(call_names, ["make", "component1", "component3"]);
            assert!(r.body.bindings.iter().any(|(_, b)| b.name == "first"));
            assert!(r.body.bindings.iter().any(|(_, b)| b.name == "third"));
            assert!(!r.body.bindings.iter().any(|(_, b)| b.name == "_"));
            let component_sites: Vec<_> = r
                .source_map
                .convention_sites()
                .iter()
                .filter(|s| s.kind == ConventionSiteKind::Unnamed)
                .collect();
            let [first, third] = component_sites.as_slice() else {
                panic!("two component sites")
            };
            assert!(
                matches!(&r.body.exprs[first.expr], Expr::Call { method_name, .. } if method_name == "component1")
            );
            assert!(
                matches!(&r.body.exprs[third.expr], Expr::Call { method_name, .. } if method_name == "component3")
            );
        },
    );
}

#[test]
fn while_loop_tests_condition_before_body_and_do_while_uses_step() {
    with_function(
        "fun f() { while (condition) { work() }; do { work() } while (condition) }",
        false,
        |r, _| {
            let loops: Vec<_> = r
                .body
                .exprs
                .iter()
                .filter_map(|(_, expr)| {
                    if let Expr::Loop { body, step, .. } = expr {
                        Some((*body, *step))
                    } else {
                        None
                    }
                })
                .collect();
            let [(while_body, None), (do_body, Some(step))] = loops.as_slice() else {
                panic!("expected two loop forms")
            };
            let Expr::Block { stmts, .. } = &r.body.exprs[*while_body] else {
                panic!("while body block")
            };
            assert!(!stmts.is_empty());
            let Stmt::Expr(first) = r.body.stmts[stmts[0]] else {
                panic!("expected condition test")
            };
            assert!(matches!(r.body.exprs[first], Expr::If { .. }));
            assert!(matches!(r.body.exprs[*do_body], Expr::Block { .. }));
            assert!(matches!(r.body.exprs[*step], Expr::If { .. }));
        },
    );
}

#[test]
fn for_loop_calls_iterator_has_next_and_next_once_each() {
    with_function(
        "fun f() { for (element: String in elements) { consume(element) } }",
        false,
        |r, _| {
            let calls: Vec<_> = r
                .body
                .exprs
                .iter()
                .filter_map(|(id, expr)| {
                    if let Expr::Call {
                        method_name,
                        receiver,
                        ..
                    } = expr
                    {
                        Some((id, method_name.as_str(), *receiver))
                    } else {
                        None
                    }
                })
                .collect();
            let [
                (_, "iterator", Some(iterable)),
                (_, "hasNext", Some(has_receiver)),
                (next, "next", Some(next_receiver)),
                (_, "consume", None),
            ] = calls.as_slice()
            else {
                panic!("unexpected for-loop calls: {calls:?}");
            };
            assert!(
                matches!(&r.body.exprs[*iterable], Expr::Path(p) if p.segments[0] == "elements")
            );
            let Expr::LocalRef(iterator) = r.body.exprs[*has_receiver] else {
                panic!("iterator read")
            };
            assert!(matches!(r.body.exprs[*next_receiver], Expr::LocalRef(id) if id == iterator));
            assert!(r.body.stmts.iter().any(|(_, stmt)| matches!(stmt, Stmt::Let { pat, type_ref: Some(TypeRef::Named { name, .. }), initializer: Some(value), .. }
            if *value == *next && name.as_str() == "String" && matches!(r.body.pats[*pat], Pat::Bind { binding, .. } if r.body.bindings[binding].name == "element"))));
        },
    );
}

#[test]
fn if_with_and_without_else_uses_optional_branch() {
    with_expression("if (flag) yes else no", |r, id| {
        let Expr::If {
            condition,
            then_branch,
            else_branch: Some(other),
        } = r.body.exprs[id]
        else {
            panic!("both branches")
        };
        for (expr, name) in [(condition, "flag"), (then_branch, "yes"), (other, "no")] {
            assert!(matches!(&r.body.exprs[expr], Expr::Path(p) if p.segments[0] == name));
        }
    });
    with_expression("if (flag) yes", |r, id| {
        assert!(matches!(
            r.body.exprs[id],
            Expr::If {
                else_branch: None,
                ..
            }
        ));
    });
}

#[test]
fn try_catches_keep_their_types_bindings_and_finally() {
    with_expression(
        "try { work() } catch (a: First) { recover(a) } catch (b: Second) { recover(b) } finally { cleanup() }",
        |r, root| {
            let Expr::Try {
                catches,
                finally: Some(finally),
                resource: None,
                ..
            } = &r.body.exprs[root]
            else {
                panic!("expected try");
            };
            let [first, second] = &**catches else {
                panic!("two catches")
            };
            for (catch, (binding_name, exception_name)) in
                [(first, ("a", "First")), (second, ("b", "Second"))]
            {
                assert_eq!(r.body.bindings[catch.binding].name.as_str(), binding_name);
                assert!(
                    matches!(&*catch.exception_types, [TypeRef::Named { name, .. }] if name.as_str() == exception_name)
                );
                let Expr::Block {
                    tail: Some(tail), ..
                } = r.body.exprs[catch.body]
                else {
                    panic!("catch block")
                };
                let Expr::Call { args, .. } = &r.body.exprs[tail] else {
                    panic!("catch body call")
                };
                assert_eq!(
                    r.scopes.local_named(args[0], binding_name),
                    Some(catch.binding)
                );
            }
            let Expr::Block {
                tail: Some(cleanup),
                ..
            } = r.body.exprs[*finally]
            else {
                panic!("finally block")
            };
            assert!(
                matches!(&r.body.exprs[cleanup], Expr::Call { method_name, .. } if method_name == "cleanup")
            );
        },
    );
}

#[test]
fn label_resolution_distinguishes_bound_and_unresolved_jumps() {
    with_function(
        "fun f() { outer@ while (true) { continue@outer; break@outer }; break@missing }",
        false,
        |r, _| {
            let label = r
                .body
                .labels
                .iter()
                .find_map(|(id, l)| (l.name == "outer").then_some(id))
                .expect("outer label");
            assert!(
                r.body
                    .exprs
                    .iter()
                    .any(|(_, e)| matches!(e, Expr::Loop { label: Some(id), .. } if *id == label))
            );
            assert!(
                r.body
                    .exprs
                    .iter()
                    .any(|(_, e)| matches!(e, Expr::Continue { label: Some(id) } if *id == label))
            );
            assert!(
                r.body
                    .exprs
                    .iter()
                    .any(|(_, e)| matches!(e, Expr::Break { label: Some(id), .. } if *id == label))
            );
            let (unresolved, _) = r
                .body
                .exprs
                .iter()
                .find(|(id, e)| {
                    matches!(e, Expr::Break { label: None, .. })
                        && r.source_map.unresolved_jump_labels.contains_key(id)
                })
                .expect("unresolved break");
            assert_eq!(
                r.source_map.unresolved_jump_labels[&unresolved].as_str(),
                "missing"
            );
        },
    );
}

#[test]
fn when_alternatives_and_membership_share_one_subject() {
    with_expression(
        "when (subject) { 1, 2 -> a; in values -> b; !is String -> c; else -> d }",
        |r, root| {
            let Expr::Match {
                scrutinee,
                arms,
                is_expression: true,
            } = &r.body.exprs[root]
            else {
                panic!("expression match")
            };
            let [first, second, third, fourth] = &**arms else {
                panic!("expected four arms")
            };
            let Pat::Or(alternatives) = &r.body.pats[first.pat] else {
                panic!("expected two alternatives")
            };
            assert_eq!(alternatives.len(), 2);
            let Pat::Literal(membership) = r.body.pats[second.pat] else {
                panic!("membership pattern")
            };
            assert!(
                matches!(r.body.exprs[membership], Expr::WhenIn { subject, negated: false, .. } if subject == *scrutinee)
            );
            assert!(
                matches!(&r.body.pats[third.pat], Pat::TypeTest { negated: true, type_ref: TypeRef::Named { name, .. }, binding: None } if name.as_str() == "String")
            );
            assert_eq!(r.body.pats[fourth.pat], Pat::Wild);
            assert!(arms.iter().all(|arm| !arm.falls_through));
        },
    );
}

#[test]
fn subjectless_when_uses_synthetic_true_and_statement_position() {
    with_function(
        "fun f() { when { flag -> work(); else -> other() }; done() }",
        false,
        |r, _| {
            let (_, expression) = r
                .body
                .exprs
                .iter()
                .find(|(_, e)| matches!(e, Expr::Match { .. }))
                .expect("match");
            let Expr::Match {
                scrutinee,
                is_expression: false,
                ..
            } = expression
            else {
                panic!("expected statement match")
            };
            assert!(matches!(
                r.body.exprs[*scrutinee],
                Expr::Literal(Literal {
                    kind: LiteralKind::Bool(true)
                })
            ));
            assert!(
                r.source_map
                    .expr_source(*scrutinee)
                    .is_some_and(Option::is_none)
            );
        },
    );
}

#[test]
fn when_subject_declaration_publishes_binding_only_in_branches() {
    with_function(
        "fun f() { when (val temp = make()) { else -> temp }; temp }",
        false,
        |r, _| {
            let (_, expr) = r
                .body
                .exprs
                .iter()
                .find(|(_, e)| matches!(e, Expr::Match { .. }))
                .expect("match");
            let Expr::Match {
                scrutinee, arms, ..
            } = expr
            else {
                panic!("match")
            };
            let Expr::LocalRef(binding) = r.body.exprs[*scrutinee] else {
                panic!("local subject")
            };
            assert_eq!(r.body.bindings[binding].name.as_str(), "temp");
            assert_eq!(r.scopes.local_named(arms[0].body, "temp"), Some(binding));
            let Expr::Block {
                tail: Some(outside),
                ..
            } = r.body.exprs[r.body.body_expr.unwrap()]
            else {
                panic!("outer block")
            };
            assert_eq!(r.scopes.local_named(outside, "temp"), None);
        },
    );
}

#[test]
fn when_guard_remains_separate_from_type_and_body() {
    with_expression(
        "when (subject) { is String if guard -> value; else -> other }",
        |r, root| {
            let Expr::Match { arms, .. } = &r.body.exprs[root] else {
                panic!("expected match")
            };
            let [guarded, rest] = &**arms else {
                panic!("expected two arms")
            };
            assert!(matches!(
                &r.body.pats[guarded.pat],
                Pat::TypeTest { negated: false, .. }
            ));
            let guard = guarded.guard.expect("guard");
            assert!(matches!(&r.body.exprs[guard], Expr::Path(p) if p.segments[0] == "guard"));
            assert!(
                matches!(&r.body.exprs[guarded.body], Expr::Path(p) if p.segments[0] == "value")
            );
            assert!(rest.guard.is_none());
        },
    );
}

#[test]
fn destructuring_without_value_keeps_leaves_without_initializers() {
    with_function("fun f() { val (first, second) }", false, |r, _| {
        let Expr::Block {
            stmts, tail: None, ..
        } = &r.body.exprs[r.body.body_expr.unwrap()]
        else {
            panic!("expected block")
        };
        let [first, second] = &**stmts else {
            panic!("expected two declarations")
        };
        for (stmt, name) in [(*first, "first"), (*second, "second")] {
            let Stmt::Let {
                pat,
                initializer: None,
                ..
            } = r.body.stmts[stmt]
            else {
                panic!("expected uninitialized component")
            };
            let Pat::Bind { binding, .. } = r.body.pats[pat] else {
                panic!("expected component pattern")
            };
            assert_eq!(r.body.bindings[binding].name.as_str(), name);
        }
        assert!(
            !r.body
                .exprs
                .iter()
                .any(|(_, expr)| matches!(expr, Expr::Call { .. }))
        );
    });
}

#[test]
fn do_while_condition_sees_body_local_declarations() {
    with_function(
        "fun f() { do { val local = true } while (local); local }",
        false,
        |r, _| {
            let Expr::Block {
                tail: Some(outside),
                ..
            } = r.body.exprs[r.body.body_expr.unwrap()]
            else {
                panic!("expected function block")
            };
            let (inside, _) = r
                .body
                .exprs
                .iter()
                .find(|(id, expr)| {
                    *id != outside && matches!(expr, Expr::Path(p) if p.segments[0] == "local")
                })
                .expect("condition");
            assert!(r.scopes.local_named(inside, "local").is_some());
            assert_eq!(r.scopes.local_named(outside, "local"), None);
        },
    );
}

#[test]
fn missing_control_body_is_synthetic_empty_block() {
    let node = syntax("fun f() { while (flag); }", SyntaxKind::KT_WHILE_STMT);
    with_ctx(|ctx| {
        let root = lower_expression_body(ctx, &node);
        let Expr::Loop { body, .. } = ctx.exprs[root] else {
            panic!("expected loop")
        };
        let Expr::Block { stmts, .. } = &ctx.exprs[body] else {
            panic!("expected loop block")
        };
        let [_, body] = &**stmts else {
            panic!("expected condition and body")
        };
        let Stmt::Expr(empty) = ctx.stmts[*body] else {
            panic!("expected body expression")
        };
        assert!(
            matches!(&ctx.exprs[empty], Expr::Block { stmts, tail: None, .. } if stmts.is_empty())
        );
        assert!(
            ctx.source_map
                .expr_source(empty)
                .is_some_and(Option::is_none)
        );
    });
}

#[test]
fn when_loop_condition_uses_value_but_loop_body_does_not() {
    for source in [
        "fun f() { while (when { else -> flag }) when { else -> work() } }",
        "fun f() { if (when { else -> flag }) when { else -> work() } }",
        "fun f() { do when { else -> work() } while (when { else -> flag }) }",
    ] {
        with_function(source, false, |r, _| {
            let matches: Vec<_> = r
                .body
                .exprs
                .iter()
                .filter_map(|(_, expr)| {
                    let Expr::Match {
                        arms,
                        is_expression,
                        ..
                    } = expr
                    else {
                        return None;
                    };
                    let [arm] = &**arms else {
                        panic!("expected else branch")
                    };
                    let label = match &r.body.exprs[arm.body] {
                        Expr::Path(path) if path.segments[0] == "flag" => "condition",
                        Expr::Call { method_name, .. } if method_name == "work" => "body",
                        _ => panic!("unexpected branch body"),
                    };
                    Some((label, *is_expression))
                })
                .collect();
            assert_eq!(matches.len(), 2);
            assert!(matches.contains(&("condition", true)));
            assert!(matches.contains(&("body", false)));
        });
    }
}

#[test]
fn typealias_in_block_records_unlowered_names_and_keeps_following_value() {
    with_function(
        "fun f() { @Tag(1) typealias Alias = Outer<Named>; 42 }",
        false,
        |r, _| {
            let Expr::Block {
                stmts,
                tail: Some(tail),
                ..
            } = &r.body.exprs[r.body.body_expr.unwrap()]
            else {
                panic!("expected block")
            };
            assert!(stmts.is_empty());
            assert!(matches!(
                r.body.exprs[*tail],
                Expr::Literal(Literal {
                    kind: LiteralKind::Int(42)
                })
            ));
            assert!(r.source_map.unlowered_capture_names.contains("Outer"));
            assert!(r.source_map.unlowered_capture_names.contains("Named"));
            let [annotation] = &*r.body.annotation_values else {
                panic!("expected typealias annotation value")
            };
            assert!(matches!(
                r.body.exprs[*annotation],
                Expr::Literal(Literal {
                    kind: LiteralKind::Int(1)
                })
            ));
        },
    );
}

#[test]
fn for_destructuring_uses_one_next_and_only_named_components() {
    with_function(
        "fun f() { for ((first, _, third) in source) consume(first, third); first }",
        false,
        |r, _| {
            let calls: Vec<_> = r
                .body
                .exprs
                .iter()
                .filter_map(|(id, e)| match e {
                    Expr::Call { method_name, .. } => Some((id, method_name.as_str())),
                    _ => None,
                })
                .collect();
            assert_eq!(
                calls.iter().map(|(_, method)| *method).collect::<Vec<_>>(),
                [
                    "iterator",
                    "hasNext",
                    "next",
                    "component1",
                    "component3",
                    "consume"
                ]
            );
            let next = calls[2].0;
            let value = r
                .body
                .stmts
                .iter()
                .find_map(|(_, stmt)| match stmt {
                    Stmt::Let {
                        pat,
                        initializer: Some(value),
                        ..
                    } if *value == next => match r.body.pats[*pat] {
                        Pat::Bind { binding, .. } => Some(binding),
                        _ => None,
                    },
                    _ => None,
                })
                .expect("destructured loop value");
            for (index, name) in [(3, "first"), (4, "third")] {
                let component = calls[index].0;
                assert!(
                    matches!(&r.body.exprs[component], Expr::Call { receiver: Some(receiver), .. } if matches!(r.body.exprs[*receiver], Expr::LocalRef(binding) if binding == value))
                );
                assert!(r.body.stmts.iter().any(|(_, stmt)| matches!(stmt, Stmt::Let { pat, initializer: Some(initializer), .. } if *initializer == component && matches!(r.body.pats[*pat], Pat::Bind { binding, .. } if r.body.bindings[binding].name == name))));
            }
            let Expr::Call { args, .. } = &r.body.exprs[calls[5].0] else {
                panic!("body call")
            };
            assert!(r.scopes.local_named(args[0], "first").is_some());
            assert!(r.scopes.local_named(args[1], "third").is_some());
            let Expr::Block {
                tail: Some(tail), ..
            } = r.body.exprs[r.body.body_expr.unwrap()]
            else {
                panic!("outer block")
            };
            assert_eq!(r.scopes.local_named(tail, "first"), None);
        },
    );
}

#[test]
fn when_in_lambda_try_and_catch_tail_is_used_as_value() {
    let source = "fun f() { val result = { when { else -> first() }; try { when { else -> tail() } } catch (e: Exception) { when { else -> caught() } } }; try { when { else -> statement() } } finally { when { else -> cleanup() } } }";
    with_function(source, false, |r, _| {
        let mut matches: Vec<_> = r
            .body
            .exprs
            .iter()
            .filter_map(|(_, expr)| {
                let Expr::Match {
                    arms,
                    is_expression,
                    ..
                } = expr
                else {
                    return None;
                };
                let [arm] = &**arms else {
                    panic!("expected else branch")
                };
                let Expr::Call { method_name, .. } = &r.body.exprs[arm.body] else {
                    panic!("expected branch call");
                };
                Some((method_name.as_str(), *is_expression))
            })
            .collect();
        matches.sort_unstable();
        assert_eq!(
            matches,
            [
                ("caught", true),
                ("cleanup", false),
                ("first", false),
                ("statement", false),
                ("tail", true),
            ]
        );
    });
}
