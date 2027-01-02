// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_model::{Expr, IntroductionRule, Pat, Stmt};
use vlie_item_tree::{ClassKind, PrimitiveType, TypeRef};

use crate::common::{JavaCase, int_value, source_text};

#[test]
fn switch_colon_guard_introduces_bindings_into_its_own_group() {
    let source = "class C { void f(Object o, Object p) { switch (o) { case String s when p instanceof Integer i: use(s, i); break; default: other(); } } }";
    let case = JavaCase::new(source);
    let body = case.lower_method("f");
    let (_, arms) = body
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Match {
                arms,
                is_expression: false,
                ..
            } => Some((id, arms)),
            _ => None,
        })
        .expect("switch statement");
    assert_eq!(arms.len(), 2);
    let guard = arms[0].guard.expect("guard expression");
    let Expr::TypeCheck {
        binding: Some(guard_binding),
        ..
    } = body.body.exprs[guard]
    else {
        panic!("guard pattern");
    };
    let Pat::TypeTest {
        binding: Some(label_binding),
        ..
    } = body.body.pats[arms[0].pat]
    else {
        panic!("label pattern");
    };
    assert_eq!(body.scopes.local_named(guard, "s"), Some(label_binding));
    let call = body
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| {
            matches!(expr, Expr::Call { method_name, .. } if method_name == "use").then_some(id)
        })
        .unwrap();
    assert_eq!(body.scopes.local_named(call, "s"), Some(label_binding));
    assert_eq!(body.scopes.local_named(call, "i"), Some(guard_binding));
    let other = body
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| {
            matches!(expr, Expr::Call { method_name, .. } if method_name == "other").then_some(id)
        })
        .unwrap();
    assert_eq!(body.scopes.local_named(other, "s"), None);
    assert_eq!(body.scopes.local_named(other, "i"), None);
}

#[test]
fn recovered_mixed_switch_keeps_trailing_rule_separate() {
    let case = JavaCase::new(
        "class C { void f(int n) { switch (n) { case 0: first(); break; default -> second(); } } }",
    );
    let body = case.lower_method("f");
    let arms = body
        .body
        .exprs
        .iter()
        .find_map(|(_, exp)| match exp {
            Expr::Match { arms, .. } => Some(arms),
            _ => None,
        })
        .unwrap();
    assert_eq!(arms.len(), 2);
    assert!(!arms[1].falls_through);
    let Expr::Block { stmts, .. } = &body.body.exprs[arms[0].body] else {
        panic!("colon group");
    };
    assert_eq!(stmts.len(), 2);
    let Stmt::Expr(first) = body.body.stmts[stmts[0]] else {
        panic!("colon expression statement");
    };
    assert!(
        matches!(&body.body.exprs[first], Expr::Call { method_name, .. } if method_name == "first")
    );
    assert!(
        matches!(&body.body.exprs[arms[1].body], Expr::Call { method_name, .. } if method_name == "second")
    );
}

#[test]
fn nested_record_pattern_ignores_unnamed_components_and_keeps_source_order() {
    let case = JavaCase::new(
        "class C { void f(Object o) { if (o instanceof R(String first, S(_, int last))) { use(first, last); } } }",
    );
    let body = case.lower_method("f");
    let pat = body
        .body
        .exprs
        .iter()
        .find_map(|(_, expr)| match expr {
            Expr::TypeCheck {
                pattern: Some(pat), ..
            } => Some(*pat),
            _ => None,
        })
        .unwrap();
    let Pat::Destructure { fields, .. } = &body.body.pats[pat] else {
        panic!("outer record pattern");
    };
    let [first, nested] = fields.as_ref() else {
        panic!("two outer components");
    };
    let Pat::TypeTest {
        binding: Some(first),
        ..
    } = body.body.pats[*first]
    else {
        panic!("first binding");
    };
    let Pat::Destructure { fields, .. } = &body.body.pats[*nested] else {
        panic!("nested record pattern");
    };
    let [wild, last] = fields.as_ref() else {
        panic!("two nested components");
    };
    assert!(matches!(body.body.pats[*wild], Pat::Wild));
    let Pat::TypeTest {
        binding: Some(last),
        ..
    } = body.body.pats[*last]
    else {
        panic!("last binding");
    };
    let call = body
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| {
            matches!(expr, Expr::Call { method_name, .. } if method_name == "use").then_some(id)
        })
        .unwrap();
    assert_eq!(body.scopes.local_named(call, "first"), Some(first));
    assert_eq!(body.scopes.local_named(call, "last"), Some(last));
    assert_eq!(body.scopes.local_named(call, "_"), None);
}

#[test]
fn labels_around_if_preserve_its_conditional_pattern_introduction() {
    let case = JavaCase::new(
        "class C { void f(Object o) { outer: inner: if (!(o instanceof String s)) return; use(s); } }",
    );
    let body = case.lower_method("f");
    let use_id = body
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| {
            matches!(expr, Expr::Call { method_name, .. } if method_name == "use").then_some(id)
        })
        .unwrap();
    let binding = body.scopes.local_named(use_id, "s").unwrap();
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
        .unwrap();
    assert!(matches!(
        introduction.rule,
        IntroductionRule::If { normal: None, .. }
    ));
    let labels: Vec<_> = introduction
        .labeled
        .iter()
        .map(|&id| {
            let Expr::Block {
                label: Some(label), ..
            } = body.body.exprs[id]
            else {
                panic!("labeled block");
            };
            body.body.labels[label].name.as_str()
        })
        .collect();
    assert_eq!(labels, ["inner", "outer"]);
}

#[test]
fn enhanced_for_preserves_dimensions_after_the_variable_name() {
    let case = JavaCase::new(
        "class C { void f(int[][] values) { for (int item[] : values) { use(item); } } }",
    );
    let body = case.lower_method("f");
    let let_stmt = body.body.stmts.iter().find_map(|(_, stmt)| match stmt {
        Stmt::Let { pat, type_ref: Some(ty), .. } if matches!(body.body.pats[*pat], Pat::Bind { binding, .. } if body.body.bindings[binding].name == "item") => Some(ty),
        _ => None,
    }).expect("enhanced for iteration declaration");
    assert!(
        matches!(let_stmt, TypeRef::Array { element, .. } if **element == TypeRef::Primitive(PrimitiveType::Int))
    );
}

#[test]
fn local_interface_records_its_superinterfaces_and_member_types() {
    let case = JavaCase::new(
        "class C { void f() { interface Local extends First, Second { class Member {} } } }",
    );
    let body = case.lower_method("f");
    let classes = body.body.local_classes.as_ref();
    let [local, member] = classes else {
        panic!("local interface and member type");
    };
    assert_eq!(local.kind, ClassKind::Interface);
    assert_eq!(local.name, "Local");
    assert!(local.superclass.is_none());
    let [
        TypeRef::Named { name: first, .. },
        TypeRef::Named { name: second, .. },
    ] = local.interfaces.as_ref()
    else {
        panic!("both written superinterfaces");
    };
    assert_eq!(first.as_str(), "First");
    assert_eq!(second.as_str(), "Second");
    assert_eq!(member.parent_local_index, Some(0));
    assert_eq!(member.name, "Member");
}

#[test]
fn annotation_values_on_enum_constant_member_types_are_not_runtime_expressions() {
    let case = JavaCase::new("enum E { ONE { @A(12) class Member {} }; }");
    let node = case
        .root()
        .descendants()
        .find(|node| node.kind() == vlie_syntax_kind::SyntaxKind::ENUM_CONSTANT)
        .unwrap();
    let mut ctx = case.ctx();
    let root = vlie_hir_lower_java::lower_enum_constant(&mut ctx, &node, "E");
    let body = ctx.finish(Box::new([]), Some(root));
    let [id] = body.body.annotation_values.as_ref() else {
        panic!("member annotation value");
    };
    assert_eq!(int_value(&body, *id), 12);
    assert_eq!(body.body.local_classes[0].parent_anonymous_index, Some(0));
    let mut visited = Vec::new();
    vlie_hir_model::walk_body(&body.body, |step| {
        if let vlie_hir_model::WalkStep::Enter(vlie_hir_model::HirNode::Expr(expr)) = step {
            visited.push(expr);
        }
    });
    assert!(!visited.contains(id));
}

#[test]
fn java_sites_distinguish_conditional_and_parenthesized_lambda_bodies() {
    let case =
        JavaCase::new("class C { void f() { use(x -> x != 0 ? 1 : 2); use(x -> (x + 1)); } }");
    let body = case.lower_method("f");
    let sites = case.sites(&body);
    let lambdas: Vec<_> = body
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| matches!(expr, Expr::Lambda { .. }).then_some(id))
        .collect();
    assert_eq!(lambdas.len(), 2);
    assert!(sites.is_argument_lambda(&lambdas[0]));
    assert!(sites.has_conditional_lambda_body(&lambdas[0]));
    assert!(!sites.has_parenthesized_lambda_body(&lambdas[0]));
    assert!(sites.is_argument_lambda(&lambdas[1]));
    assert!(!sites.has_conditional_lambda_body(&lambdas[1]));
    assert!(sites.has_parenthesized_lambda_body(&lambdas[1]));
}

#[test]
fn inferred_lambda_and_enhanced_for_variables_point_to_name_or_var_keyword() {
    let source = "class C { void f() { use(x -> x); use((var y) -> y); for (var z : items) {} use((int t) -> t); } }";
    let case = JavaCase::new(source);
    let body = case.lower_method("f");
    let sites = case.sites(&body);
    let variables: Vec<_> = sites
        .inferred_type_variables_in_body()
        .iter()
        .map(|(binding, range)| {
            (
                body.body.bindings[*binding].name.as_str(),
                source_text(source, *range).trim(),
            )
        })
        .collect();
    assert_eq!(variables, [("x", "x"), ("y", "var"), ("z", "var")]);
}

#[test]
fn safe_varargs_constructor_site_keeps_private_constructor_flag() {
    let source = "class C { @SafeVarargs private C(String... args) {} }";
    let case = JavaCase::new(source);
    let node = case
        .root()
        .descendants()
        .find(|n| n.kind() == vlie_syntax_kind::SyntaxKind::CONSTRUCTOR_DECL)
        .unwrap();
    let body = case.lower_member(&node);
    let site = case
        .sites(&body)
        .safe_varargs()
        .expect("annotated vararg constructor");
    assert!(site.constructor);
    assert!(site.is_private);
    assert!(!site.is_static);
    assert!(!site.is_final);
    assert_eq!(body.body.bindings[site.binding].name, "args");
}

#[test]
fn local_class_sites_keep_annotations_and_the_enclosing_case_range() {
    let source = "class C { void f(int n) { switch (n) { case 0: @p.Mark class Local {} break; default: break; } } }";
    let case = JavaCase::new(source);
    let body = case.lower_method("f");
    let sites = case.sites(&body);
    let class = sites.local_class(0).expect("local class site");
    assert_eq!(
        source_text(source, class.declared_in_body()).trim(),
        "@p.Mark class Local {}"
    );
    assert!(
        source_text(source, class.block_in_body().unwrap())
            .trim()
            .starts_with("case 0:")
    );
    assert!(
        source_text(source, class.block_in_body().unwrap())
            .trim()
            .ends_with("break;")
    );
    assert_eq!(class.annotations[0].as_ref(), ["p", "Mark"]);
}

#[test]
fn recovered_interleaved_switch_rules_keep_arm_source_order() {
    let source = "class C { void f(int n) { switch (n) { case 0: first(); break; case 1 -> second(); case 2: third(); } } }";
    let case = JavaCase::new(source);
    let body = case.lower_method("f");
    let (id, arms) = body
        .body
        .exprs
        .iter()
        .find_map(|(id, exp)| match exp {
            Expr::Match { arms, .. } => Some((id, arms)),
            _ => None,
        })
        .expect("switch");
    assert_eq!(arms.len(), 3);
    let labels: Vec<_> = arms
        .iter()
        .map(|arm| match body.body.pats[arm.pat] {
            Pat::Literal(expr) => int_value(&body, expr),
            _ => panic!("a constant label"),
        })
        .collect();
    assert_eq!(labels, [0, 1, 2]);
    assert!(arms.iter().all(|arm| !arm.falls_through));
    let sites = case.sites(&body);
    let source_cases = sites.switch_cases(&id).unwrap();
    assert_eq!(source_cases.len(), arms.len());
    for (arm, case) in arms.iter().zip(source_cases) {
        assert!(
            matches!(case.labels.as_ref(), [vlie_hir_model::CaseLabelSite::Other(pat)] if *pat == arm.pat)
        );
    }
}

#[test]
fn recovered_label_only_group_preceding_a_rule_keeps_its_label() {
    let case = JavaCase::new(
        "class C { void f(int n) { switch (n) { case 0: case 1 -> run(); case 2: done(); } } }",
    );
    let body = case.lower_method("f");
    let arms = body
        .body
        .exprs
        .iter()
        .find_map(|(_, exp)| match exp {
            Expr::Match { arms, .. } => Some(arms),
            _ => None,
        })
        .expect("switch");
    assert_eq!(arms.len(), 3);
    let labels: Vec<_> = arms
        .iter()
        .map(|arm| match body.body.pats[arm.pat] {
            Pat::Literal(expr) => int_value(&body, expr),
            _ => panic!("a constant label"),
        })
        .collect();
    assert_eq!(labels, [0, 1, 2]);
    assert!(
        matches!(&body.body.exprs[arms[0].body], Expr::Block { stmts, .. } if stmts.is_empty())
    );
    assert!(!arms[0].falls_through);
}

#[test]
fn annotated_resource_iteration_and_catch_keep_values_outside_the_executable_body() {
    let case = JavaCase::new(
        "class C {
            void f(int[] items) {
                try (@A(7) R r = open()) {
                    for (@A(8) final int item : items) use(r, item);
                } catch (@A(9) E e) { handle(e); }
            }
        }",
    );
    let body = case.lower_method("f");
    let values: Vec<_> = body
        .body
        .annotation_values
        .iter()
        .map(|&id| int_value(&body, id))
        .collect();
    assert_eq!(values, [7, 8, 9]);

    let mut executed = Vec::new();
    vlie_hir_model::walk_body(&body.body, |step| {
        if let vlie_hir_model::WalkStep::Enter(vlie_hir_model::HirNode::Expr(expr)) = step {
            executed.push(expr);
        }
    });
    assert!(
        body.body
            .annotation_values
            .iter()
            .all(|id| !executed.contains(id))
    );
    let use_call = body
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| {
            matches!(expr, Expr::Call { method_name, .. } if method_name == "use").then_some(id)
        })
        .unwrap();
    let item = body
        .scopes
        .local_named(use_call, "item")
        .expect("iteration binding");
    assert!(!body.body.bindings[item].is_mutable);
    assert!(body.scopes.local_named(use_call, "r").is_some());
    assert!(body.body.stmts.iter().any(|(_, stmt)| matches!(
        stmt,
        Stmt::Let { pat, is_mutable: false, .. }
            if matches!(body.body.pats[*pat], Pat::Bind { binding, .. } if binding == item)
    )));
    let handle_call = body
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| {
            matches!(expr, Expr::Call { method_name, .. } if method_name == "handle").then_some(id)
        })
        .unwrap();
    assert!(body.scopes.local_named(handle_call, "e").is_some());
    assert!(body.scopes.local_named(handle_call, "r").is_none());
}
