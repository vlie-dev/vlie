// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_hir_queries::*;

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
    let (mut db, sf) = vlie_salsa::TestDb::single_java(source);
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
    let selection = *sites
        .member_selection_in_body(&call)
        .expect("the member selection")
        + base;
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
    let (mut db, sf) = vlie_salsa::TestDb::single_java(source);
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
    let (mut db, sf) = vlie_salsa::TestDb::single_kotlin(source);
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
        let (mut db, sf) = vlie_salsa::TestDb::single_kotlin(source);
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
    let (mut db, sf) = vlie_salsa::TestDb::single_kotlin(source);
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
    let (mut db, sf) = vlie_salsa::TestDb::single_kotlin(source);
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
    let (mut db, sf) = vlie_salsa::TestDb::single_kotlin(source);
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
    let (mut db, sf) = vlie_salsa::TestDb::single_kotlin(source);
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
    let (mut db, sf) = vlie_salsa::TestDb::single_kotlin(source);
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
    let (mut db, sf) = vlie_salsa::TestDb::single_java(source);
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
    use vlie_salsa::TestDb;
    use vlie_syntax_kind::SyntaxKind;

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
    let mut db = vlie_salsa::TestDb::new();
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
        let (mut db, sf) = vlie_salsa::TestDb::single_kotlin(&source);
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
        let (mut db, sf) = vlie_salsa::TestDb::single_kotlin(source);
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
