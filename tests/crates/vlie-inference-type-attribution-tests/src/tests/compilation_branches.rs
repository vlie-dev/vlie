// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use attribution::{candidate_throws_types, member_type_projection};
use std::collections::BTreeMap;
use vlie_diagnostics::DiagnosticKind as D;
use vlie_salsa::{Compilation, CompilationId, FileCompilations, LanguageVersions};

#[test]
fn branch_platform_coercion_suppresses_synthetic_iterator_steps_but_reports_written_calls() {
    use attribution::application_diagnostics::maybe_emit_platform_coercion;
    use vlie_inference_receiver_lookup::call_site::is_synthetic_iterator_step_call;
    use vlie_name_resolution::ConventionName;
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Box\nfun f(b:Box) { for (x in b) {} ; b.hasNext(); b.next() }",
    );
    fixture.seal_workspace();
    let config = vlie_salsa::DiagnosticsConfig::new(
        fixture.db(),
        Default::default(),
        Default::default(),
        BTreeMap::from([(
            D::KPlatformTypeCoercion.code().to_owned(),
            vlie_diagnostics::Severity::Warning,
        )]),
        Default::default(),
        true,
        None,
        None,
    );
    fixture.db_mut().set_diagnostics_config(config);
    let mut ctx = context(&fixture, file, 1);
    let db = ctx.db;
    let id = vlie_declaration_index::resolve_type_id(db, "", "Box").expect("Box");
    let platform = applied(db, id, vec![]).with_top_nullability(db, Nullability::Unknown);
    assert!(ctx.check_enabled(D::KPlatformTypeCoercion));
    for step in [ConventionName::HasNext, ConventionName::Next] {
        let calls: Vec<_> = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .filter_map(|(id, e)| match e {
                Expr::Call {
                    method_name, args, ..
                } if method_name.as_str() == step.as_str() => Some((
                    id,
                    is_synthetic_iterator_step_call(&ctx, id, method_name, args, step),
                )),
                _ => None,
            })
            .collect();
        assert_eq!(calls.len(), 2);
        let synthetic = calls
            .iter()
            .find(|(_, synthetic)| *synthetic)
            .expect("synthetic iterator call")
            .0;
        let written = calls
            .iter()
            .find(|(_, synthetic)| !*synthetic)
            .expect("written iterator call")
            .0;
        assert_ne!(
            ctx.expr_range(synthetic),
            ctx.expr_diagnostic_range(synthetic)
        );
        let previous = ctx.in_progress.diagnostics.len();
        maybe_emit_platform_coercion(&mut ctx, synthetic, &InferTy::Resolved(platform));
        assert_eq!(ctx.in_progress.diagnostics.len(), previous);
        maybe_emit_platform_coercion(&mut ctx, written, &InferTy::Resolved(platform));
        assert_eq!(ctx.in_progress.diagnostics.len(), previous + 1);
        assert_eq!(
            ctx.in_progress
                .diagnostics
                .last()
                .expect("platform coercion")
                .range,
            ctx.expr_diagnostic_range(written)
        );
    }
}

#[test]
fn branch_member_typealias_availability_depends_on_compilation_api_and_lookup_mode() {
    use std::sync::Arc;
    use vlie_declaration_index::TypeParameterScope;
    use vlie_inference_context::context::BodyTypeName;
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Available\nclass Owner { fun f() {}\n @kotlin.SinceKotlin(\"2.4\") typealias Future=Available }",
    );
    fixture.add_kotlin("package kotlin\nannotation class SinceKotlin(val version: String)");
    fixture.seal_workspace();
    let id = file.file_id(fixture.db());
    let compilation = CompilationId {
        module: "main".into(),
        name: "main".into(),
    };
    for (api, available) in [("2.3", false), ("2.5", true)] {
        let options = Arc::new(vlie_salsa::KotlincOptions::parse(&[format!(
            "-api-version={api}"
        )]));
        let table = FileCompilations::new(
            fixture.db(),
            BTreeMap::from([(id, compilation.clone())]),
            BTreeMap::from([(
                compilation.clone(),
                Compilation {
                    kotlinc: Some(options),
                    ..Default::default()
                },
            )]),
        );
        fixture.db_mut().set_file_compilations(table);
        let ctx = context(&fixture, file, 1);
        let db = ctx.db;
        let target =
            vlie_declaration_index::resolve_type_id(db, "", "Available").expect("Available");
        let owner = vlie_declaration_index::resolve_type_id(db, "", "Owner").expect("Owner");
        let lookup = |check| {
            member_type_projection::body_scope_type_name_in(
                &ctx,
                TypeParameterScope::Captured,
                "Future",
                None,
                check,
            )
        };
        assert!(matches!(lookup(false),Some(BodyTypeName::Class(id)) if id==target));
        assert_eq!(
            matches!(lookup(true),Some(BodyTypeName::Class(id)) if id==target),
            available
        );
        assert_eq!(
            member_type_projection::qualified_nested_class(&ctx, owner, "Future"),
            Some(target)
        );
    }
}

#[test]
fn branch_platform_coercion_obeys_warning_policy_and_ignores_operator_or_enhanced_types() {
    use attribution::application_diagnostics::maybe_emit_platform_coercion;
    use vlie_type_model::WarningEnhancementOrigin;
    let (mut fixture, file) =
        TestDb::single_kotlin("class Box\nfun f(b:Box) { b.call(); b + 1; -b; b.field }");
    fixture.seal_workspace();
    for enabled in [false, true] {
        let disabled = if enabled {
            Default::default()
        } else {
            [D::KPlatformTypeCoercion.code().to_owned()]
                .into_iter()
                .collect()
        };
        let overrides = if enabled {
            BTreeMap::from([(
                D::KPlatformTypeCoercion.code().to_owned(),
                vlie_diagnostics::Severity::Warning,
            )])
        } else {
            Default::default()
        };
        let config = vlie_salsa::DiagnosticsConfig::new(
            fixture.db(),
            disabled,
            Default::default(),
            overrides,
            Default::default(),
            true,
            None,
            None,
        );
        fixture.db_mut().set_diagnostics_config(config);
        let mut ctx = context(&fixture, file, 1);
        let db = ctx.db;
        let call = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
        let binary = expression(&ctx, |e| matches!(e, Expr::BinaryOp { .. }));
        let unary = expression(&ctx, |e| matches!(e, Expr::UnaryOp { .. }));
        let field = expression(&ctx, |e| matches!(e, Expr::FieldAccess { .. }));
        let id = vlie_declaration_index::resolve_type_id(db, "", "Box").expect("Box");
        let proper = applied(db, id, vec![]);
        let platform = proper.with_top_nullability(db, Nullability::Unknown);
        let enhanced =
            platform.with_warning_enhancement(db, proper, WarningEnhancementOrigin::JavaAnnotation);
        assert_eq!(ctx.check_enabled(D::KPlatformTypeCoercion), enabled);
        for expr in [binary, unary] {
            maybe_emit_platform_coercion(&mut ctx, expr, &InferTy::Resolved(platform));
        }
        for ty in [
            InferTy::IntLiteral,
            InferTy::Resolved(proper),
            InferTy::Resolved(proper.with_top_nullability(db, Nullability::Nullable)),
            InferTy::Resolved(enhanced),
        ] {
            maybe_emit_platform_coercion(&mut ctx, call, &ty);
        }
        assert!(ctx.in_progress.diagnostics.is_empty());
        for expr in [call, call, field] {
            maybe_emit_platform_coercion(&mut ctx, expr, &InferTy::Resolved(platform));
        }
        assert_eq!(
            ctx.in_progress.diagnostics.len(),
            if enabled { 2 } else { 0 }
        );
        assert!(
            ctx.in_progress
                .diagnostics
                .iter()
                .all(|d| d.kind == D::KPlatformTypeCoercion)
        );
    }
}

#[test]
fn branch_context_classifier_feature_gate_and_structural_bound_search() {
    let (mut fixture, file) =
        TestDb::single_kotlin("open class Choice\nclass Owner<T:Choice> { fun use(){} }");
    fixture.seal_workspace();
    let mut versions =
        vlie_salsa::resolve_target_versions(fixture.db(), file.file_id(fixture.db()));
    versions.kotlin_features = versions
        .kotlin_features
        .with("ContextSensitiveResolutionUsingExpectedType", false);
    let input = LanguageVersions::new(fixture.db(), Default::default(), versions);
    fixture.db_mut().set_language_versions(input);
    {
        let ctx = context(&fixture, file, 1);
        let id = vlie_declaration_index::resolve_type_id(ctx.db, "", "Choice").expect("Choice");
        assert_eq!(
            member_type_projection::context_classifier(
                &ctx,
                &InferTy::Resolved(applied(ctx.db, id, vec![]))
            ),
            None
        );
    }
    versions.kotlin_features = versions
        .kotlin_features
        .with("ContextSensitiveResolutionUsingExpectedType", true);
    let input = LanguageVersions::new(fixture.db(), Default::default(), versions);
    fixture.db_mut().set_language_versions(input);
    let ctx = context(&fixture, file, 1);
    let db = ctx.db;
    let id = vlie_declaration_index::resolve_type_id(db, "", "Choice").expect("Choice");
    let owner = vlie_declaration_index::resolve_type_id(db, "", "Owner").expect("Owner");
    let choice = applied(db, id, vec![]);
    let variable = Type::new(
        db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let any = applied(
        db,
        vlie_declaration_index::kotlin_builtin_type_id(db, "Any").expect("Any"),
        vec![],
    );
    let flexible = Type::new(
        db,
        TypeKind::Flexible {
            lower: choice,
            upper: choice.with_top_nullability(db, Nullability::Nullable),
        },
        Nullability::Unknown,
    );
    let intersection = Type::new(
        db,
        TypeKind::Intersection(Box::new([variable, any])),
        Nullability::NotNull,
    );
    for ty in [choice, variable, flexible, intersection] {
        assert_eq!(
            member_type_projection::context_classifier(&ctx, &InferTy::Resolved(ty)),
            Some(id)
        );
    }
    for infer in [
        InferTy::IntLiteral,
        InferTy::Resolved(any),
        InferTy::Resolved(int(db)),
        InferTy::Resolved(Type::new_error(db)),
    ] {
        assert_eq!(
            member_type_projection::context_classifier(&ctx, &infer),
            None
        );
    }
}

#[test]
fn branch_internal_top_level_visibility_respects_compilation_friends_and_java_projection() {
    let mut fixture = TestDb::new();
    let (_, decl_id) =
        fixture.add_kotlin("package p\ninternal fun hidden() {}\nfun publicValue() {}");
    let (ordinary, ordinary_id) = fixture.add_kotlin("package q\nfun use(){ hidden() }");
    let (friend, friend_id) = fixture.add_kotlin("package q\nfun use(){ hidden() }");
    let (java, java_id) = fixture.add_java("package q; class Java { void use(){ hidden(); } }");
    fixture.seal_workspace();
    let make = |module: &str| CompilationId {
        module: module.into(),
        name: "main".into(),
    };
    let lib = make("lib");
    let consumer = make("regular");
    let trusted = make("friend");
    let by_file = BTreeMap::from([
        (decl_id, lib.clone()),
        (ordinary_id, consumer.clone()),
        (friend_id, trusted.clone()),
        (java_id, consumer.clone()),
    ]);
    let table = FileCompilations::new(
        fixture.db(),
        by_file,
        BTreeMap::from([
            (lib.clone(), Compilation::default()),
            (
                consumer,
                Compilation {
                    depends_on: vec![lib.clone()],
                    ..Default::default()
                },
            ),
            (
                trusted,
                Compilation {
                    depends_on: vec![lib.clone()],
                    friend_compilations: vec![lib],
                    ..Default::default()
                },
            ),
        ]),
    );
    fixture.db_mut().set_file_compilations(table);
    for (file, expected) in [(ordinary, true), (friend, false), (java, false)] {
        let mut ctx = context(&fixture, file, 0);
        let expr = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
        let range = ctx.expr_diagnostic_range(expr);
        member_type_projection::check_top_level_visible_at(&mut ctx, decl_id, 1, range);
        assert!(ctx.in_progress.diagnostics.is_empty());
        member_type_projection::check_top_level_visible_at(&mut ctx, decl_id, 0, range);
        assert_eq!(ctx.in_progress.diagnostics.len(), usize::from(expected));
        if expected {
            assert_eq!(ctx.in_progress.diagnostics[0].kind, D::KInvisibleReference);
        }
    }
}

#[test]
fn branch_source_output_throws_includes_class_vars_except_shadowed_member_parameters() {
    let mut fixture = TestDb::new();
    let (library,library_id)=fixture.add_java("package p; public class Resource<A extends Exception,B extends Exception,C extends Exception> { int field; <A extends Exception> void shadow() throws A {} void first() throws B {} Resource() throws C {} }");
    let (reader, reader_id) = fixture.add_java("package q; class Reader { void f() {} }");
    let (kotlin, kotlin_id) = fixture.add_kotlin("package q\nfun f() {} ");
    fixture.seal_workspace();
    let make = |module: &str| CompilationId {
        module: module.into(),
        name: "main".into(),
    };
    let provider = make("library");
    let consumer = make("consumer");
    let by_file = BTreeMap::from([
        (library_id, provider.clone()),
        (reader_id, consumer.clone()),
        (kotlin_id, consumer.clone()),
    ]);
    let compilations = BTreeMap::from([
        (provider.clone(), Compilation::default()),
        (
            consumer,
            Compilation {
                depends_on: vec![provider],
                ..Default::default()
            },
        ),
    ]);
    let table = FileCompilations::new(fixture.db(), by_file, compilations);
    fixture.db_mut().set_file_compilations(table);
    let ctx = context(&fixture, reader, 0);
    let db = ctx.db;
    let owner = vlie_declaration_index::resolve_type_id_from(db, reader_id, "p", "Resource")
        .expect("dependency class");
    assert!(!vlie_declaration_index::reads_from_source(
        db, reader_id, library_id
    ));
    let params = vlie_hir_queries::class_type_params(db, ctx.view, owner);
    assert_eq!(params.len(), 3);
    assert_eq!(
        candidate_throws_types::class_file_thrown_params(&ctx, owner, &params),
        [1, 2]
    );
    let source = context(&fixture, library, 0);
    assert!(candidate_throws_types::class_file_thrown_params(&source, owner, &params).is_empty());
    let kotlin = context(&fixture, kotlin, 0);
    assert!(candidate_throws_types::class_file_thrown_params(&kotlin, owner, &params).is_empty());
}
