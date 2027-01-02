// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Call and function-literal lowering through the public expression API.

use vlie_hir_model::{
    ConventionSiteKind, Expr, HirNode, Literal, LiteralKind, Pat, WalkStep, validate_body,
    walk_body,
};
use vlie_item_tree::TypeRef;

use crate::synthetic_lowering::{with_expression, with_function};

#[test]
fn receiverless_call_preserves_type_arguments_and_named_arguments() {
    with_expression("f<Int>(1, other = 2)", |r, root| {
        let Expr::Call {
            receiver: None,
            outer: None,
            method_name,
            args,
            arg_names,
            type_args,
        } = &r.body.exprs[root]
        else {
            panic!("expected receiverless call");
        };
        assert_eq!(method_name.as_str(), "f");
        let [first, second] = &**args else {
            panic!("expected two arguments")
        };
        assert!(matches!(
            r.body.exprs[*first],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(1)
            })
        ));
        assert!(matches!(
            r.body.exprs[*second],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(2)
            })
        ));
        let [first_name, second_name] = &**arg_names else {
            panic!("expected two names")
        };
        assert!(first_name.is_none());
        assert_eq!(second_name.as_deref(), Some("other"));
        assert!(matches!(&**type_args, [TypeRef::Named { name, .. }] if name.as_str() == "Int"));
        let [site] = r.source_map.convention_sites() else {
            panic!("expected call site")
        };
        assert_eq!(site.expr, root);
        assert_eq!(site.kind, ConventionSiteKind::ValueCall);
        assert_eq!(r.source_map.member_name_in_body(&root), Some(&site.range));
    });
}

#[test]
fn dot_call_and_value_invocation_have_different_receivers() {
    with_expression("a.trim()", |r, root| {
        let Expr::Call {
            receiver: Some(receiver),
            method_name,
            args,
            ..
        } = &r.body.exprs[root]
        else {
            panic!("expected receiver call");
        };
        assert_eq!(method_name.as_str(), "trim");
        assert!(args.is_empty());
        assert!(matches!(&r.body.exprs[*receiver], Expr::Path(p) if p.segments[0] == "a"));
    });
    with_expression("(f)(1)", |r, root| {
        let Expr::Call {
            receiver: Some(receiver),
            method_name,
            args,
            ..
        } = &r.body.exprs[root]
        else {
            panic!("expected value invocation");
        };
        assert_eq!(method_name.as_str(), "invoke");
        assert_eq!(args.len(), 1);
        assert!(matches!(&r.body.exprs[*receiver], Expr::Path(p) if p.segments[0] == "f"));
        assert_eq!(
            r.source_map.convention_sites()[0].kind,
            ConventionSiteKind::Unnamed
        );
    });
}

#[test]
fn trailing_lambda_flattens_call_and_keeps_generic_arguments() {
    for source in ["f<Int>(1) { 2 }", "f<Int> { 2 }"] {
        with_expression(source, |r, root| {
            let Expr::Call {
                receiver: None,
                method_name,
                args,
                arg_names,
                type_args,
                ..
            } = &r.body.exprs[root]
            else {
                panic!("expected outer call");
            };
            assert_eq!(method_name.as_str(), "f");
            let expected_args = if source.contains("(1)") { 2 } else { 1 };
            assert_eq!(args.len(), expected_args);
            assert_eq!(arg_names.len(), expected_args);
            assert!(arg_names.iter().all(Option::is_none));
            assert!(
                matches!(&**type_args, [TypeRef::Named { name, .. }] if name.as_str() == "Int")
            );
            assert!(matches!(
                r.body.exprs[*args.last().unwrap()],
                Expr::Lambda { .. }
            ));
            assert!(r.source_map.has_trailing_lambda(&root));
            assert_eq!(
                r.body
                    .exprs
                    .iter()
                    .filter(|(_, expr)| matches!(expr, Expr::Call { .. }))
                    .count(),
                1
            );
        });
    }
}

#[test]
fn safe_call_selector_holds_receiver_and_reports_whole_call() {
    with_expression("a?.trim()", |r, root| {
        let Expr::SafeCall { receiver, call } = r.body.exprs[root] else {
            panic!("expected safe call");
        };
        assert!(matches!(&r.body.exprs[call],
            Expr::Call { receiver: Some(inner), method_name, .. } if *inner == receiver && method_name == "trim"));
        assert!(r.source_map.expr_source(call).is_some_and(Option::is_none));
        assert!(r.source_map.member_name_in_body(&call).is_some());
        assert!(r.source_map.expr_source(root).is_some_and(Option::is_some));
    });
}

#[test]
fn safe_property_selector_and_missing_name_remain_field_accesses() {
    for (source, expected) in [
        ("a?.length", "length"),
        ("a?.", vlie_hir_model::MISSING_NAME),
    ] {
        with_expression(source, |r, root| {
            let Expr::SafeCall { receiver, call } = r.body.exprs[root] else {
                panic!("expected safe call");
            };
            assert!(
                matches!(&r.body.exprs[call], Expr::FieldAccess { receiver: inner, name } if *inner == receiver && name == expected)
            );
        });
    }
}

#[test]
fn extension_value_invocation_passes_base_before_explicit_argument() {
    for (source, safe) in [("a.(f)(1)", false), ("a?.(f)(1)", true)] {
        with_expression(source, |r, root| {
            let call = match r.body.exprs[root] {
                Expr::SafeCall { call, .. } if safe => call,
                Expr::Call { .. } if !safe => root,
                _ => panic!("unexpected invocation kind"),
            };
            let Expr::Call {
                receiver: Some(function),
                method_name,
                args,
                arg_names,
                ..
            } = &r.body.exprs[call]
            else {
                panic!("expected function call");
            };
            assert_eq!(method_name.as_str(), "invoke");
            assert!(matches!(&r.body.exprs[*function], Expr::Path(p) if p.segments[0] == "f"));
            let [base, arg] = &**args else {
                panic!("expected leading receiver and argument")
            };
            let actual_base = match r.body.exprs[*base] {
                Expr::NotNullAssert(inner) if safe => inner,
                _ if !safe => *base,
                _ => panic!("safe receiver must be nonnull"),
            };
            assert!(matches!(&r.body.exprs[actual_base], Expr::Path(p) if p.segments[0] == "a"));
            assert!(matches!(
                r.body.exprs[*arg],
                Expr::Literal(Literal {
                    kind: LiteralKind::Int(1)
                })
            ));
            assert_eq!(arg_names.len(), 2);
            assert!(arg_names.iter().all(Option::is_none));
        });
    }
}

#[test]
fn safe_call_chains_share_receiver_without_duplicate_walk() {
    for links in ["?.f(1)?.p", "?.(f)(1)?.{ 2 }()"] {
        with_expression(&format!("a{}", links.repeat(6)), |r, _| {
            assert_eq!(
                r.body
                    .exprs
                    .iter()
                    .filter(|(_, expr)| matches!(expr, Expr::SafeCall { .. }))
                    .count(),
                12
            );
            assert!(validate_body(&r.body).is_empty());
            let mut visits = vec![0; r.body.exprs.len()];
            walk_body(&r.body, |step| {
                if let WalkStep::Enter(HirNode::Expr(expr)) = step {
                    visits[expr.into_raw().into_u32() as usize] += 1;
                }
            });
            assert!(visits.iter().all(|count| *count == 1), "{visits:?}");
        });
    }
}

#[test]
fn typed_lambda_parameters_are_aligned_with_patterns() {
    with_expression("{ x: Int, y: String -> x }", |r, root| {
        let Expr::Lambda {
            params,
            param_types,
            body,
            signature: None,
            ..
        } = &r.body.exprs[root]
        else {
            panic!("expected lambda");
        };
        assert_eq!(params.len(), 2);
        for ((pat, ty), (name, type_name)) in params
            .iter()
            .zip(param_types.iter())
            .zip([("x", "Int"), ("y", "String")])
        {
            let Pat::Bind { binding, .. } = r.body.pats[*pat] else {
                panic!("expected parameter")
            };
            assert_eq!(r.body.bindings[binding].name.as_str(), name);
            assert!(!r.body.bindings[binding].is_mutable);
            assert!(matches!(ty, Some(TypeRef::Named { name, .. }) if name.as_str() == type_name));
        }
        let Expr::Block {
            tail: Some(tail), ..
        } = r.body.exprs[*body]
        else {
            panic!("expected lambda tail")
        };
        assert!(matches!(&r.body.exprs[tail], Expr::Path(p) if p.segments[0] == "x"));
    });
}

#[test]
fn local_function_signature_keeps_default_and_vararg() {
    with_function(
        "fun outer() { fun inner(x: Int = 1, vararg ys: String): Int = x; inner() }",
        false,
        |r, _| {
            let (_, function) = r
                .body
                .exprs
                .iter()
                .find(|(_, e)| matches!(e, Expr::Lambda { .. }))
                .expect("local function");
            let Expr::Lambda {
                params,
                param_types,
                return_type,
                signature: Some(signature),
                ..
            } = function
            else {
                panic!("expected full function signature");
            };
            assert_eq!(params.len(), 2);
            assert_eq!(param_types.len(), 2);
            assert!(
                matches!(return_type, Some(TypeRef::Named { name, .. }) if name.as_str() == "Int")
            );
            assert_eq!(signature.vararg, Some(params[1]));
            let [(pat, default)] = &*signature.param_defaults else {
                panic!("expected one default")
            };
            assert_eq!(*pat, params[0]);
            assert!(matches!(
                r.body.exprs[*default],
                Expr::Literal(Literal {
                    kind: LiteralKind::Int(1)
                })
            ));
            assert!(r.body.param_defaults.is_empty());
        },
    );
}

#[test]
fn object_literal_has_distinct_type_for_each_creation() {
    with_function(
        "fun outer() { val a = object : Base(1) {}; val b = object : Base(2) {} }",
        false,
        |r, _| {
            let anonymous: Vec<_> = r
                .body
                .exprs
                .iter()
                .filter_map(|(_, expr)| {
                    if let Expr::NewAnonymous {
                        base_type,
                        anonymous_type_id,
                        args,
                        ..
                    } = expr
                    {
                        Some((base_type, anonymous_type_id, args))
                    } else {
                        None
                    }
                })
                .collect();
            let [
                (first_base, first_id, first_args),
                (second_base, second_id, second_args),
            ] = anonymous.as_slice()
            else {
                panic!("expected two object literals");
            };
            assert_ne!(first_id, second_id);
            assert_eq!(first_base, second_base);
            assert!(matches!(first_base, TypeRef::Named { name, .. } if name.as_str() == "Base"));
            assert!(matches!(
                r.body.exprs[first_args[0]],
                Expr::Literal(Literal {
                    kind: LiteralKind::Int(1)
                })
            ));
            assert!(matches!(
                r.body.exprs[second_args[0]],
                Expr::Literal(Literal {
                    kind: LiteralKind::Int(2)
                })
            ));
        },
    );
}

#[test]
fn explicit_label_survives_lambda_annotation_and_return() {
    for source in ["f here@{ return@here 1 }", "f @Ann here@{ return@here 1 }"] {
        with_expression(source, |r, root| {
            let Expr::Call { args, .. } = &r.body.exprs[root] else {
                panic!("expected call")
            };
            let [lambda] = &**args else {
                panic!("expected lambda argument")
            };
            let lambda = r.body.unannotated(*lambda).expect("lambda");
            let Expr::Lambda {
                label: Some(label), ..
            } = r.body.exprs[lambda]
            else {
                panic!("expected labeled lambda")
            };
            assert_eq!(r.body.labels[label].name.as_str(), "here");
            assert!(r.body.exprs.iter().any(|(_, expr)| matches!(expr, Expr::Return { target: Some(target), value: Some(value) }
                if *target == label && matches!(r.body.exprs[*value], Expr::Literal(Literal { kind: LiteralKind::Int(1) })))));
        });
    }
}

#[test]
fn destructured_lambda_parameter_is_synthetic_and_components_are_separate() {
    with_expression("{ (first, _, third) -> first }", |r, root| {
        let Expr::Lambda { params, body, .. } = &r.body.exprs[root] else {
            panic!("expected lambda")
        };
        let [pat] = &**params else {
            panic!("expected one parameter")
        };
        let Pat::Bind {
            binding: parameter, ..
        } = r.body.pats[*pat]
        else {
            panic!("expected synthetic parameter")
        };
        let Expr::Block {
            stmts,
            tail: Some(tail),
            ..
        } = &r.body.exprs[*body]
        else {
            panic!("expected lambda body")
        };
        let [first, third] = &**stmts else {
            panic!("expected component declarations")
        };
        let mut receivers = Vec::new();
        for (stmt, method, name) in [
            (*first, "component1", "first"),
            (*third, "component3", "third"),
        ] {
            let vlie_hir_model::Stmt::Let {
                pat,
                initializer: Some(init),
                ..
            } = r.body.stmts[stmt]
            else {
                panic!("expected component let")
            };
            let Pat::Bind { binding, .. } = r.body.pats[pat] else {
                panic!("component binding")
            };
            assert_eq!(r.body.bindings[binding].name.as_str(), name);
            let Expr::Call {
                receiver: Some(receiver),
                method_name,
                ..
            } = &r.body.exprs[init]
            else {
                panic!("component call")
            };
            assert_eq!(method_name.as_str(), method);
            assert!(matches!(r.body.exprs[*receiver], Expr::LocalRef(read) if read == parameter));
            receivers.push(*receiver);
        }
        assert_ne!(receivers[0], receivers[1]);
        assert!(matches!(&r.body.exprs[*tail], Expr::Path(p) if p.segments[0] == "first"));
    });
}

#[test]
fn destructured_lambda_parameter_does_not_shadow_written_identifier() {
    with_function(
        "fun f(`$destructured0`: String) { { (first, second) -> `$destructured0` } }",
        false,
        |r, _| {
            let Pat::Bind {
                binding: written, ..
            } = r.body.pats[r.body.params[0]]
            else {
                panic!("expected written parameter");
            };
            let (_, lambda) = r
                .body
                .exprs
                .iter()
                .find(|(_, e)| matches!(e, Expr::Lambda { .. }))
                .expect("lambda");
            let Expr::Lambda { params, body, .. } = lambda else {
                panic!("expected lambda")
            };
            let Pat::Bind {
                binding: synthetic, ..
            } = r.body.pats[params[0]]
            else {
                panic!("expected destructured parameter");
            };
            assert_ne!(written, synthetic);
            assert_eq!(
                r.body.bindings[synthetic].name,
                r.body.bindings[written].name
            );
            let Expr::Block {
                tail: Some(read), ..
            } = r.body.exprs[*body]
            else {
                panic!("expected lambda tail");
            };
            assert!(
                matches!(&r.body.exprs[read], Expr::Path(p) if p.segments[0] == "$destructured0")
            );
            assert_eq!(r.scopes.local_named(read, "$destructured0"), Some(written));
            assert!(r.source_map.binding_map_back[synthetic].is_some());
        },
    );
    with_expression("{ (first, second) -> `$destructured0` }", |r, root| {
        let Expr::Lambda { body, .. } = r.body.exprs[root] else {
            panic!("expected lambda")
        };
        let Expr::Block {
            tail: Some(read), ..
        } = r.body.exprs[body]
        else {
            panic!("expected lambda tail");
        };
        assert_eq!(r.scopes.local_named(read, "$destructured0"), None);
    });
}

#[test]
fn written_destructuring_parameter_type_is_kept_on_lambda() {
    with_expression(
        "{ (first, second): Pair<Int, String> -> first }",
        |r, root| {
            let Expr::Lambda {
                params,
                param_types,
                ..
            } = &r.body.exprs[root]
            else {
                panic!("expected lambda");
            };
            assert_eq!(params.len(), 1);
            let [
                Some(TypeRef::Named {
                    name, type_args, ..
                }),
            ] = &**param_types
            else {
                panic!("expected written type on destructuring parameter: {param_types:?}");
            };
            assert_eq!(name.as_str(), "Pair");
            assert!(matches!(
                &**type_args,
                [TypeRef::Named { name: first, .. }, TypeRef::Named { name: second, .. }]
                    if first.as_str() == "Int" && second.as_str() == "String"
            ));
        },
    );
}

#[test]
fn call_after_trailing_lambda_invokes_the_result() {
    for source in ["make { 1 }()", "make<Int> { 1 }()", "receiver.make { 1 }()"] {
        with_expression(source, |r, root| {
            let Expr::Call {
                receiver: Some(inner),
                method_name,
                args,
                type_args,
                ..
            } = &r.body.exprs[root]
            else {
                panic!("expected invocation of inner call: {source}");
            };
            assert_eq!(method_name.as_str(), "invoke");
            assert!(args.is_empty());
            assert!(
                type_args.is_empty(),
                "the outer invocation has no type arguments"
            );
            let Expr::Call {
                receiver,
                method_name,
                args,
                arg_names,
                type_args,
                ..
            } = &r.body.exprs[*inner]
            else {
                panic!("expected inner call");
            };
            assert_eq!(method_name.as_str(), "make");
            assert_eq!(receiver.is_some(), source.starts_with("receiver"));
            let [lambda] = &**args else {
                panic!("expected the trailing lambda argument")
            };
            assert!(matches!(r.body.exprs[*lambda], Expr::Lambda { .. }));
            assert_eq!(arg_names.len(), 1);
            assert!(arg_names[0].is_none());
            assert_eq!(type_args.len(), usize::from(source.contains("<Int>")));
            assert!(r.source_map.has_trailing_lambda(inner));
            assert!(!r.source_map.has_trailing_lambda(&root));
            assert!(r.source_map.member_name_in_body(inner).is_some());
            assert!(r.source_map.member_name_in_body(&root).is_none());
            assert!(validate_body(&r.body).is_empty());
        });
    }
}

#[test]
fn empty_destructuring_lambda_keeps_written_type_without_component_statements() {
    with_expression("{ (): Pair<Int, Int> -> 1 }", |r, root| {
        let Expr::Lambda {
            param_types,
            params,
            body,
            ..
        } = &r.body.exprs[root]
        else {
            panic!("expected lambda");
        };
        assert_eq!(params.len(), 1);
        assert!(
            matches!(&**param_types, [Some(TypeRef::Named { name, .. })] if name.as_str() == "Pair")
        );
        let Expr::Block {
            stmts,
            tail: Some(tail),
            ..
        } = &r.body.exprs[*body]
        else {
            panic!("expected lambda block");
        };
        assert!(stmts.is_empty());
        assert!(matches!(
            r.body.exprs[*tail],
            Expr::Literal(Literal {
                kind: LiteralKind::Int(1)
            })
        ));
    });
}

#[test]
fn safe_trailing_lambda_is_recorded_on_inner_call() {
    with_expression("receiver?.apply { 1 }", |r, root| {
        let Expr::SafeCall { receiver, call } = r.body.exprs[root] else {
            panic!("expected safe call");
        };
        let Expr::Call {
            receiver: Some(inner),
            method_name,
            args,
            ..
        } = &r.body.exprs[call]
        else {
            panic!("expected selector call");
        };
        assert_eq!(receiver, *inner);
        assert_eq!(method_name.as_str(), "apply");
        let [lambda] = &**args else {
            panic!("expected lambda argument")
        };
        assert!(matches!(r.body.exprs[*lambda], Expr::Lambda { .. }));
        assert!(r.source_map.has_trailing_lambda(&call));
        assert!(!r.source_map.has_trailing_lambda(&root));
        assert!(validate_body(&r.body).is_empty());
    });
}

#[test]
fn local_extension_function_retains_receiver_and_where_bound() {
    with_function(
        "fun outer() { fun <T> String.ext(value: T): T where T: Any = value; ext() }",
        false,
        |r, _| {
            let (
                _,
                Expr::Lambda {
                    signature: Some(signature),
                    ..
                },
            ) = r
                .body
                .exprs
                .iter()
                .find(|(_, expr)| {
                    matches!(
                        expr,
                        Expr::Lambda {
                            signature: Some(_),
                            ..
                        }
                    )
                })
                .expect("local function signature")
            else {
                panic!("expected local function");
            };
            assert!(
                matches!(&signature.receiver_type, Some(TypeRef::Named { name, .. }) if name.as_str() == "String")
            );
            let [param] = &*signature.type_params else {
                panic!("expected a type parameter")
            };
            assert_eq!(param.name.as_str(), "T");
            assert!(
                matches!(&*param.bounds, [TypeRef::Named { name, .. }] if name.as_str() == "Any")
            );
        },
    );
}
