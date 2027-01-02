// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use la_arena::{Idx, RawIdx};
use rowan::{TextRange, TextSize};
use vlie_hir_model::{
    Body, BodySites, CaseLabelRange, CaseLabelSite, CatchSite, CreationSite, ExplicitTypeArgument,
    Expr, ExprId, ImplicitVariable, IntersectionCastSite, JavacSite, LocalClassScope,
    LocalClassSite, MethodRefSite, ParameterlessLambda, Path, SwitchCaseSite, TypeRef,
};

fn expr(id: u32) -> ExprId<'static> {
    Idx::from_raw(RawIdx::from_u32(id))
}

fn range(start: u32, end: u32) -> TextRange {
    TextRange::new(start.into(), end.into())
}

fn site(start: u32, end: u32, at: u32) -> JavacSite {
    JavacSite {
        range: range(start, end),
        at: at.into(),
    }
}

#[test]
fn creation_rebase_moves_nested_sites_with_optional_braces_and_positions() {
    let mut sites = BodySites::default();
    let id = expr(0);
    sites.java.creations.insert(
        id,
        CreationSite {
            new_keyword: Some(range(120, 123)),
            arguments_end: Some(130.into()),
            class_type: Some(site(124, 129, 126)),
            class_body: Some((range(131, 135), 131.into())),
            class_body_brace: Some(range(131, 132)),
        },
    );
    sites.java.creations.insert(
        expr(1),
        CreationSite {
            new_keyword: None,
            arguments_end: None,
            class_type: None,
            class_body: None,
            class_body_brace: None,
        },
    );
    sites.java.invocation_positions.insert(id, 129.into());
    sites.make_relative(100.into());
    let creation = sites.java().creation(&id).unwrap();
    assert_eq!(creation.new_keyword_in_body(), Some(range(20, 23)));
    assert_eq!(creation.arguments_end_in_body(), Some(30.into()));
    assert_eq!(creation.class_type, Some(site(24, 29, 26)));
    assert_eq!(
        creation.class_body_in_body(),
        Some((range(31, 35), 31.into()))
    );
    assert_eq!(creation.class_body_brace_in_body(), Some(range(31, 32)));
    assert_eq!(
        sites
            .java()
            .creation(&expr(1))
            .unwrap()
            .class_body_in_body(),
        None
    );
    assert_eq!(sites.java().creation(&expr(2)), None);
    assert_eq!(
        sites
            .java()
            .invocation_position_in_body(&id)
            .map(|pos| *pos + TextSize::from(200)),
        Some(229.into())
    );
    assert_eq!(sites.java().invocation_position_in_body(&expr(2)), None);
}

#[test]
fn written_type_sites_keep_order_and_type_identity_during_rebase() {
    let mut sites = BodySites::default();
    let ty = TypeRef::named(Vec::new(), vlie_item_tree::Name::new("T"));
    let cast = expr(0);
    let call = expr(1);
    let reference = expr(2);
    sites.java.intersection_casts.insert(
        cast,
        IntersectionCastSite {
            open: 100.into(),
            components: Box::new([site(101, 102, 101), site(105, 107, 106)]),
        },
    );
    sites.java.explicit_type_arguments.insert(
        call,
        Box::new([ExplicitTypeArgument {
            index: 1,
            type_ref: ty.clone(),
            site: site(120, 121, 120),
        }]),
    );
    sites.java.method_refs.insert(
        reference,
        MethodRefSite {
            qualifier: Some(site(130, 134, 131)),
            class_type_qualifier: true,
            qualifier_type_args: true,
            method_type_args: false,
        },
    );
    sites.java.annotated_casts.insert(cast);
    sites.make_relative(99.into());
    let intersection = sites.java().intersection_cast(&cast).unwrap();
    assert_eq!(intersection.offset_in_body(), 1.into());
    assert_eq!(intersection.components(), &[site(2, 3, 2), site(6, 8, 7)]);
    let [argument] = sites.java().explicit_type_arguments(&call).unwrap() else {
        panic!("one written argument")
    };
    assert_eq!(argument.index, 1);
    assert_eq!(argument.type_ref, ty);
    assert_eq!(argument.site, site(21, 22, 21));
    assert_eq!(
        sites.java().method_ref(&reference),
        Some(&MethodRefSite {
            qualifier: Some(site(31, 35, 32)),
            class_type_qualifier: true,
            qualifier_type_args: true,
            method_type_args: false
        })
    );
    assert!(sites.java().is_annotated_cast(&cast));
    assert!(!sites.java().is_annotated_cast(&call));
}

#[test]
fn java_variable_and_switch_sites_rebase_without_changing_arena_ids() {
    let mut sites = BodySites::default();
    let pat = Idx::from_raw(RawIdx::from_u32(2));
    let binding = Idx::from_raw(RawIdx::from_u32(7));
    let id = expr(0);
    sites.java.local_header_starts.insert(pat, 101.into());
    sites.java.sole_declarators.insert(pat);
    sites.java.implicit_variables.insert(
        binding,
        ImplicitVariable {
            first_token: range(102, 105),
            scope_start: 100.into(),
        },
    );
    sites.java.inferred_type_variables = Box::new([(binding, range(106, 108))]);
    sites.java.catch_clauses.insert(
        id,
        CatchSite {
            header: Some(range(109, 120)),
            alternatives: Box::new([range(110, 111), range(115, 116)]),
        },
    );
    sites.java.switch_cases.insert(
        id,
        Box::new([SwitchCaseSite {
            case_keyword: Some(range(122, 126)),
            guarded: true,
            guard: Some(expr(1)),
            labels: Box::new([
                CaseLabelSite::Default(CaseLabelRange(range(127, 134))),
                CaseLabelSite::TypePattern(pat, CaseLabelRange(range(135, 137))),
                CaseLabelSite::Other(pat),
            ]),
        }]),
    );
    sites.make_relative(100.into());
    let java = sites.java();
    assert_eq!(
        java.local_header_start_in_body(&pat),
        Some(&TextSize::from(1))
    );
    assert!(java.is_sole_declarator(&pat));
    assert!(!java.is_later_var_declarator(&pat));
    let var = java.implicit_variable(&binding).unwrap();
    assert_eq!(var.first_token_in_body(), range(2, 5));
    assert_eq!(var.scope_start_in_body(), 0.into());
    assert_eq!(
        java.inferred_type_variables_in_body(),
        &[(binding, range(6, 8))]
    );
    let catch = java.catch_clause(&id).unwrap();
    assert_eq!(catch.header_in_body(), Some(range(9, 20)));
    assert_eq!(
        catch.alternatives_in_body(),
        &[range(10, 11), range(15, 16)]
    );
    let [case] = java.switch_cases(&id).unwrap() else {
        panic!("one switch case")
    };
    assert_eq!(case.case_keyword_in_body(), Some(range(22, 26)));
    assert_eq!(case.guard, Some(expr(1)));
    assert!(case.guarded);
    assert_eq!(
        case.labels.as_ref(),
        &[
            CaseLabelSite::Default(CaseLabelRange(range(27, 34))),
            CaseLabelSite::TypePattern(pat, CaseLabelRange(range(35, 37))),
            CaseLabelSite::Other(pat)
        ]
    );
}

#[test]
fn local_class_scope_keeps_missing_java_or_kotlin_declarations_absent() {
    let mut sites = BodySites::default();
    sites.java.local_classes = Box::new([
        Some(LocalClassSite {
            declared: range(20, 30),
            block: Some(range(19, 50)),
            annotations: Box::new([]),
        }),
        Some(LocalClassSite {
            declared: range(31, 40),
            block: None,
            annotations: Box::new([]),
        }),
        None,
    ]);
    sites.make_relative(10.into());
    assert_eq!(
        sites.local_class_scope_in_body(0),
        Some(LocalClassScope {
            declared: range(10, 20),
            block: range(9, 40)
        })
    );
    assert_eq!(sites.local_class_scope_in_body(1), None);
    assert_eq!(sites.local_class_scope_in_body(2), None);
    assert_eq!(sites.local_class_scope_in_body(3), None);
    let mut sites = BodySites::default();
    sites.kotlin.local_classes = Box::new([
        Some(LocalClassScope {
            declared: range(20, 30),
            block: range(19, 50),
        }),
        None,
    ]);
    sites.kotlin.anonymous_supertype_arguments = Box::new([None, Some(range(40, 50))]);
    sites.make_relative(10.into());
    assert_eq!(
        sites.local_class_scope_in_body(0),
        Some(LocalClassScope {
            declared: range(10, 20),
            block: range(9, 40)
        })
    );
    assert_eq!(sites.local_class_scope_in_body(1), None);
    assert_eq!(
        sites.kotlin().anonymous_supertype_arguments_in_body(),
        &[None, Some(range(30, 40))]
    );
}

#[test]
fn kotlin_parameterless_lambda_links_distinguish_own_and_enclosing_bodies() {
    let mut sites = BodySites::default();
    let outer = expr(0);
    let inner = expr(1);
    let use_it = expr(2);
    sites
        .kotlin
        .implicit_parameter_lambdas
        .insert(outer, Some(ParameterlessLambda::Enclosing));
    sites
        .kotlin
        .implicit_parameter_lambdas
        .insert(inner, Some(ParameterlessLambda::Own(outer)));
    sites
        .kotlin
        .implicit_it
        .insert(use_it, ParameterlessLambda::Own(inner));
    assert!(sites.kotlin().is_parameterless_lambda(inner));
    assert!(!sites.kotlin().is_parameterless_lambda(use_it));
    assert_eq!(
        sites.kotlin().implicit_it(&use_it),
        Some(&ParameterlessLambda::Own(inner))
    );
    assert_eq!(
        sites.kotlin().parameterless_lambda_around(inner),
        Some(ParameterlessLambda::Own(outer))
    );
    assert_eq!(
        sites.kotlin().parameterless_lambda_around(outer),
        Some(ParameterlessLambda::Enclosing)
    );
    assert_eq!(sites.kotlin().parameterless_lambda_around(use_it), None);
}

#[test]
fn qualified_java_names_stop_at_non_names_cycles_and_dangling_indices() {
    let mut body = Body::default();
    let path = body.exprs.alloc(Expr::Path(Path {
        segments: Box::new(["java".into(), "util".into()]),
    }));
    let member = body.exprs.alloc(Expr::FieldAccess {
        receiver: path,
        name: "List".into(),
    });
    let cycle = body.exprs.alloc(Expr::Missing);
    body.exprs[cycle] = Expr::FieldAccess {
        receiver: cycle,
        name: "cycle".into(),
    };
    let dangling = body.exprs.alloc(Expr::FieldAccess {
        receiver: expr(99),
        name: "miss".into(),
    });
    let non_name = body.exprs.alloc(Expr::This { qualifier: None });
    let qualified = body.exprs.alloc(Expr::FieldAccess {
        receiver: non_name,
        name: "name".into(),
    });
    let mut sites = BodySites::default();
    assert_eq!(sites.java().qualified_name(&body, member), None);
    for id in [member, cycle, dangling, qualified, expr(99)] {
        sites.java.record_name_chain(id);
    }
    let names = sites
        .java()
        .qualified_name(&body, member)
        .expect("pure name chain");
    assert_eq!(
        names.iter().map(|name| name.as_str()).collect::<Vec<_>>(),
        ["java", "util", "List"]
    );
    for id in [cycle, dangling, qualified, expr(99)] {
        assert_eq!(sites.java().qualified_name(&body, id), None);
    }
}

#[test]
fn java_diagnostic_sites_keep_distinct_selection_argument_throw_and_class_literal_positions() {
    let mut sites = BodySites::default();
    let id = expr(0);
    let other = expr(1);
    let binding = Idx::from_raw(RawIdx::from_u32(7));
    sites.java.member_selections.insert(id, range(105, 110));
    sites.java.class_literal_names.insert(id, range(111, 116));
    sites.java.argument_sites.insert(id, site(117, 125, 119));
    sites.java.return_value_positions.insert(id, 126.into());
    sites.java.throw_positions.insert(id, 127.into());
    sites.java.local_classes = Box::new([
        Some(LocalClassSite {
            declared: range(128, 135),
            block: Some(range(120, 140)),
            annotations: Box::new([Box::new(["A".into()])]),
        }),
        None,
    ]);
    sites.java.safe_varargs = Some(vlie_hir_model::SafeVarargsParameter {
        binding,
        constructor: true,
        is_static: false,
        is_final: false,
        is_private: true,
    });
    sites.java.argument_lambdas.insert(id);
    sites.java.conditional_lambda_bodies.insert(id);
    sites.java.parenthesized_lambda_bodies.insert(other);
    sites
        .java
        .later_var_declarators
        .insert(Idx::from_raw(RawIdx::from_u32(3)));
    sites.make_relative(100.into());
    let java = sites.java();
    assert_eq!(java.member_selection_in_body(&id), Some(&range(5, 10)));
    assert_eq!(
        java.member_selection_in_body(&id)
            .map(|range| *range + TextSize::from(200)),
        Some(range(205, 210))
    );
    assert_eq!(java.class_literal_name_in_body(&id), Some(&range(11, 16)));
    assert_eq!(java.argument_site(&id), Some(&site(17, 25, 19)));
    assert_eq!(java.return_value_position_in_body(&id), Some(&26.into()));
    assert_eq!(java.throw_position_in_body(&id), Some(&27.into()));
    assert_eq!(
        java.local_class(0).unwrap().declared_in_body(),
        range(28, 35)
    );
    assert_eq!(
        java.local_class(0).unwrap().block_in_body(),
        Some(range(20, 40))
    );
    assert_eq!(java.local_class(1), None);
    assert_eq!(java.local_class(2), None);
    assert_eq!(java.argument_lambdas.len(), 1);
    assert!(java.is_argument_lambda(&id));
    assert!(!java.is_argument_lambda(&other));
    assert!(java.has_conditional_lambda_body(&id));
    assert!(java.has_parenthesized_lambda_body(&other));
    assert!(!java.has_parenthesized_lambda_body(&id));
    assert!(java.is_later_var_declarator(&Idx::from_raw(RawIdx::from_u32(3))));
    assert_eq!(java.safe_varargs().unwrap().binding, binding);
    assert!(java.safe_varargs().unwrap().is_private);
    assert_eq!(java.throw_position_in_body(&other), None);
}

#[test]
fn kotlin_site_rebase_keeps_qualifiers_and_class_lambda_identity() {
    let mut sites = BodySites::default();
    let name = expr(0);
    let lambda = expr(1);
    let binding = Idx::from_raw(RawIdx::from_u32(2));
    let class = vlie_hir_model::InnerClass::Local(0);
    sites.kotlin.dotted_names.insert(
        name,
        Box::new([("a".into(), range(10, 11)), ("b".into(), range(12, 13))]),
    );
    sites.kotlin.qualifier_names.insert(name);
    sites
        .kotlin
        .local_declaration_blocks
        .insert(binding, range(9, 20));
    sites
        .kotlin
        .class_lambdas
        .insert(class, ParameterlessLambda::Own(lambda));
    sites.kotlin.local_classes = Box::new([Some(LocalClassScope {
        declared: range(14, 17),
        block: range(9, 20),
    })]);
    sites.make_relative(9.into());
    let kotlin = sites.kotlin();
    assert_eq!(
        kotlin.dotted_names_in_body(&name).unwrap(),
        &[
            (smol_str::SmolStr::new("a"), range(1, 2)),
            (smol_str::SmolStr::new("b"), range(3, 4))
        ]
    );
    assert!(kotlin.is_qualifier_name(&name));
    assert!(!kotlin.is_qualifier_name(&lambda));
    assert_eq!(
        kotlin.class_lambda(&class),
        Some(&ParameterlessLambda::Own(lambda))
    );
    assert_eq!(
        kotlin.class_lambda(&vlie_hir_model::InnerClass::Anonymous(0)),
        None
    );
    assert_eq!(
        kotlin.local_declaration_block_in_body(binding),
        Some(range(0, 11))
    );
    let local = kotlin.local_class_scopes()[0].unwrap();
    assert_eq!(local.declared_in_body(), range(5, 8));
    assert_eq!(local.block_in_body(), range(0, 11));
}
