// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use text_size::TextSize;
use vlie_hir_model::{Expr, Pat, Stmt};

use crate::common::{JavaCase, source_text};

#[test]
fn invocation_sites_keep_parenthesized_arguments_and_explicit_type_arguments() {
    let source = "class C { void f() { receiver.<String>m((1), 2); } }";
    let case = JavaCase::new(source);
    let body = case.lower_method("f");
    let sites = case.sites(&body);
    let (call, args) = body
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Call {
                method_name, args, ..
            } if method_name == "m" => Some((id, args)),
            _ => None,
        })
        .unwrap();
    let base = TextSize::default();
    assert_eq!(
        source_text(
            source,
            sites.argument_site(&args[0]).unwrap().range_in_body() + base
        ),
        "(1)"
    );
    assert_eq!(
        source_text(
            source,
            sites.argument_site(&args[1]).unwrap().range_in_body() + base
        ),
        "2"
    );
    let [argument] = sites.explicit_type_arguments(&call).unwrap() else {
        panic!("one explicit type argument");
    };
    assert_eq!(argument.index, 0);
    assert_eq!(
        source_text(source, argument.site.range_in_body() + base),
        "String"
    );
    assert!(sites.invocation_position_in_body(&call).is_some());
}

#[test]
fn creation_sites_distinguish_new_keyword_argument_end_and_anonymous_body() {
    let source = "class C { Object f() { return new A(1) { void g() {} }; } }";
    let case = JavaCase::new(source);
    let body = case.lower_method("f");
    let sites = case.sites(&body);
    let id = body
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::NewAnonymous { .. }).then_some(id))
        .unwrap();
    let creation = sites.creation(&id).unwrap();
    assert_eq!(
        source_text(source, creation.new_keyword_in_body().unwrap()),
        "new"
    );
    assert_eq!(
        source_text(source, creation.class_body_brace_in_body().unwrap()),
        "{"
    );
    let (class_body, _) = creation.class_body_in_body().unwrap();
    assert_eq!(source_text(source, class_body), "{ void g() {} }");
    let end = usize::from(creation.arguments_end_in_body().unwrap());
    assert_eq!(&source[end - 1..end], ")");
}

#[test]
fn local_declaration_sites_distinguish_sole_declarator_and_later_var() {
    let source = "class C { void f() { int a = 1; int b = 2, c = 3; var x = 4, y = 5; } }";
    let case = JavaCase::new(source);
    let body = case.lower_method("f");
    let sites = case.sites(&body);
    let declarations: Vec<_> = body
        .body
        .stmts
        .iter()
        .filter_map(|(_, stmt)| {
            let Stmt::Let { pat, .. } = stmt else {
                return None;
            };
            let Pat::Bind { binding, .. } = body.body.pats[*pat] else {
                panic!("local pattern");
            };
            Some((body.body.bindings[binding].name.as_str(), *pat, binding))
        })
        .collect();
    assert_eq!(declarations.len(), 5);
    for (name, pat, binding) in declarations {
        assert_eq!(sites.is_sole_declarator(&pat), name == "a");
        assert_eq!(sites.is_later_var_declarator(&pat), name == "y");
        assert_eq!(
            sites.implicit_variable(&binding).is_some(),
            matches!(name, "x" | "y")
        );
        assert!(sites.local_header_start_in_body(&pat).is_some());
    }
}

#[test]
fn safe_varargs_sites_require_both_annotation_and_vararg_parameter() {
    for (signature, expected) in [
        ("@SafeVarargs static void f(String... names)", true),
        (
            "@java.lang.SafeVarargs static void f(String... names)",
            true,
        ),
        ("@other.SafeVarargs static void f(String... names)", false),
        ("@SafeVarargs static void f(String names)", false),
        ("static void f(String... names)", false),
    ] {
        let case = JavaCase::new(&format!("class C {{ {signature} {{}} }}"));
        let body = case.lower_method("f");
        let sites = case.sites(&body);
        assert_eq!(sites.safe_varargs().is_some(), expected, "{signature}");
        if let Some(site) = sites.safe_varargs() {
            assert_eq!(body.body.bindings[site.binding].name, "names");
            assert!(site.is_static);
            assert!(!site.constructor);
        }
    }
}

#[test]
fn name_chains_exclude_field_access_through_a_call() {
    let case = JavaCase::new("class C { void f() { use(a.b.c); use(make().d); } }");
    let body = case.lower_method("f");
    let sites = case.sites(&body);
    for (id, expr) in body.body.exprs.iter() {
        if let Expr::FieldAccess { name, .. } = expr {
            assert_eq!(sites.is_name_chain(&id), name != "d");
        }
        if matches!(expr, Expr::Path(p) if p.segments.as_ref() == ["a"]) {
            let names: Vec<_> = sites
                .dotted_names_in_body(&id)
                .unwrap()
                .iter()
                .map(|(name, _)| name.as_str())
                .collect();
            assert_eq!(names, ["a", "b", "c"]);
        }
    }
}

#[test]
fn intersection_cast_sites_keep_every_component_and_the_opening_parenthesis() {
    let source = "class C { Object f(Object o) { return (A & B) o; } }";
    let case = JavaCase::new(source);
    let body = case.lower_method("f");
    let sites = case.sites(&body);
    let cast = body
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Cast { .. }).then_some(id))
        .unwrap();
    let site = sites.intersection_cast(&cast).unwrap();
    let components: Vec<_> = site
        .components()
        .iter()
        .map(|c| source_text(source, c.range_in_body()))
        .collect();
    assert_eq!(components, ["A", "B"]);
    assert_eq!(&source[usize::from(site.offset_in_body())..][..1], "(");
    assert!(!sites.is_annotated_cast(&cast));
}

#[test]
fn union_catch_sites_preserve_alternative_type_ranges() {
    let source = "class C { void f() { try { run(); } catch (A | B ex) {} } }";
    let case = JavaCase::new(source);
    let body = case.lower_method("f");
    let sites = case.sites(&body);
    let clause = body
        .body
        .exprs
        .iter()
        .find_map(|(_, expr)| match expr {
            Expr::Try { catches, .. } => catches.first(),
            _ => None,
        })
        .unwrap();
    let site = sites.catch_clause(&clause.body).unwrap();
    let names: Vec<_> = site
        .alternatives_in_body()
        .iter()
        .map(|&r| source_text(source, r).trim())
        .collect();
    assert_eq!(names, ["A", "B"]);
    assert!(source_text(source, site.header_in_body().unwrap()).contains("catch"));
}

#[test]
fn overflowing_source_ranges_do_not_create_java_syntax_sites() {
    let case = JavaCase::new("class C { void f() { var x = obj.value; use(x); use(C.class); } }");
    let body = case.lower_method("f");
    let binding = body
        .body
        .bindings
        .iter()
        .find(|(_, b)| b.name == "x")
        .unwrap()
        .0;
    let pat = body
        .body
        .pats
        .iter()
        .find(|(_, p)| matches!(p, Pat::Bind { binding: b, .. } if *b == binding))
        .unwrap()
        .0;
    let field = body
        .body
        .exprs
        .iter()
        .find(|(_, e)| matches!(e, Expr::FieldAccess { name, .. } if name == "value"))
        .unwrap()
        .0;
    let literal = body
        .body
        .exprs
        .iter()
        .find(|(_, e)| matches!(e, Expr::ClassLiteral(_)))
        .unwrap()
        .0;
    assert!(
        case.sites(&body)
            .class_literal_name_in_body(&literal)
            .is_some()
    );
    let sites = vlie_hir_lower_java::lower_java::sites::record(
        &body.body,
        &body.source_map,
        &case.root(),
        TextSize::from(u32::MAX),
    );
    assert_eq!(sites.class_literal_name_in_body(&literal), None);
    assert_eq!(sites.member_selection_in_body(&field), None);
    assert_eq!(sites.local_header_start_in_body(&pat), None);
    assert_eq!(sites.implicit_variable(&binding), None);
    assert!(sites.inferred_type_variables_in_body().is_empty());
}
