// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::{collections::BTreeMap, sync::Arc};

use vlie_core::FileId;
use vlie_inference_context::context::InferenceContext;
use vlie_inference_dataframe_kotlin::{dataframe_enabled, is_configured, refine_result};
use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions};
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferTy, Type};

fn configure(fixture: &mut TestDb, file: FileId, plugins: &[&str]) {
    let mut options = KotlincOptions::default();
    for plugin in plugins {
        options.activate_plugin(plugin);
    }
    let id = CompilationId {
        module: "test".into(),
        name: "main".into(),
    };
    let compilation = Compilation {
        kotlinc: Some(Arc::new(options)),
        ..Default::default()
    };
    let inputs = FileCompilations::new(
        fixture.db(),
        [(file, id.clone())].into_iter().collect(),
        BTreeMap::from([(id, compilation)]),
    );
    fixture.db_mut().set_file_compilations(inputs);
}

#[test]
fn dataframe_configuration_recognizes_ids_and_versioned_archive_names() {
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_kotlin("fun use() = 0");
    fixture.seal_workspace();
    assert!(!dataframe_enabled(fixture.db(), file));
    for id in [
        "org.jetbrains.kotlin.dataframe",
        "org.jetbrains.kotlin.plugin.dataframe",
        "/plugins/kotlin-dataframe-compiler-plugin-2.4.0.jar",
        r"C:\plugins\kotlin-dataframe-compiler-plugin-embeddable-2.4.0.jar",
    ] {
        configure(&mut fixture, file, &["unrelated", id]);
        assert!(dataframe_enabled(fixture.db(), file), "{id}");
    }
    for id in [
        "dataframe",
        "kotlin-dataframe-compiler-plugin.jar",
        "kotlin-dataframe-compiler-plugin-dev.jar",
        "kotlin-dataframe-compiler-plugin-2.zip",
        "org.jetbrains.kotlin.dataframe.extra",
    ] {
        configure(&mut fixture, file, &[id]);
        assert!(!dataframe_enabled(fixture.db(), file), "{id}");
    }
    configure(&mut fixture, file, &[]);
    assert!(!dataframe_enabled(fixture.db(), file));
}

#[test]
fn dataframe_configuration_is_compilation_local() {
    let mut fixture = TestDb::new();
    let (_, enabled) = fixture.add_kotlin("fun first() = 0");
    let (_, disabled) = fixture.add_kotlin("fun second() = 0");
    fixture.seal_workspace();
    configure(&mut fixture, enabled, &["org.jetbrains.kotlin.dataframe"]);
    assert!(dataframe_enabled(fixture.db(), enabled));
    assert!(!dataframe_enabled(fixture.db(), disabled));
}

#[test]
fn unresolved_or_reported_calls_keep_their_ordinary_result() {
    let mut fixture = TestDb::new();
    let (source, file) = fixture.add_kotlin("fun use() = missing()");
    fixture.seal_workspace();
    configure(&mut fixture, file, &["org.jetbrains.kotlin.dataframe"]);
    let db = fixture.db();
    let func = vlie_hir_queries::file_functions(db, source)[0];
    let body = vlie_hir_queries::function_body(db, func);
    let call = body
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, vlie_hir_queries::Expr::Call { .. }).then_some(id))
        .expect("call");
    let imports = vlie_name_resolution::file_import_map(db, source);
    let mut ctx = InferenceContext::new(db, func, body, imports);
    assert!(is_configured(&ctx));
    assert_eq!(
        refine_result(&mut ctx, call, None, &[], InferTy::IntLiteral),
        InferTy::IntLiteral
    );
    let ty = Type::new_error(db);
    assert_eq!(
        refine_result(&mut ctx, call, None, &[], InferTy::Resolved(ty)),
        InferTy::Resolved(ty)
    );
    ctx.in_progress.reported_calls.insert(call);
    assert_eq!(
        refine_result(&mut ctx, call, None, &[], InferTy::Resolved(ty)),
        InferTy::Resolved(ty)
    );
    assert!(ctx.in_progress.schema_sources.is_empty());
}
