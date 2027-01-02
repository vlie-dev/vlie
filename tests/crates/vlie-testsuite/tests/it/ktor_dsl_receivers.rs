// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pin the inferred receiver scopes and call targets of the binary-library
//! DSL reductions independently of their diagnostics.

use std::{collections::BTreeMap, path::Path, sync::Arc};

use vlie_core::{KotlinVersion, Language, TargetPlatform, TargetVersions};
use vlie_gold::{GoldWriter, infer::format_type};
use vlie_hir_queries::{Expr, ScopeKind};
use vlie_salsa::{
    ClasspathInput, Compilation, CompilationId, Db, FileCompilations, JarEntry, LanguageVersions,
    SourceFile,
};
use vlie_test_mocks::TestDb;

fn assert_receivers(fixture: &str, source: &str, expected: &[(&str, &str)]) {
    let writer = GoldWriter::new(source, fixture, Language::Kotlin);
    assert_receiver_bindings(
        fixture,
        writer.test_db().db(),
        writer.primary_file(),
        expected,
    );
}

fn assert_receiver_bindings(
    fixture: &str,
    db: &dyn Db,
    file: SourceFile,
    expected: &[(&str, &str)],
) {
    let mut receivers = Vec::new();
    for func in vlie_hir_queries::file_functions(db, file) {
        let body = vlie_hir_queries::function_body(db, func);
        let result = vlie_inference_bodies::inference(db, func);
        for (scope, data) in body.scopes.iter() {
            if data.kind == ScopeKind::Lambda {
                let (ty, label) = result
                    .lambda_receiver_with_label(scope)
                    .expect("declared lambda receiver");
                receivers.push((label.expect("lambda label").to_owned(), format_type(ty, db)));
            }
        }
        for (expr, node) in body.body.exprs.iter() {
            if let Expr::Call { method_name, .. } = node {
                assert!(
                    result.call_resolutions.get(expr).is_some(),
                    "{fixture}: {method_name} did not resolve"
                );
            }
        }
    }
    receivers.sort_unstable();
    let mut expected: Vec<_> = expected
        .iter()
        .map(|&(label, ty)| (label.to_owned(), ty.to_owned()))
        .collect();
    expected.sort_unstable();
    assert_eq!(receivers, expected, "{fixture}: declared lambda receivers");
}

#[test]
fn ktor_library_lambdas_bind_their_declared_receivers() {
    assert_receivers(
        "KtorEmbeddedServerReceiverIsClean.kt",
        include_str!(
            "../../../../diagnostics/kotlin/06-resolution/KtorEmbeddedServerReceiverIsClean.kt"
        ),
        &[
            ("embeddedServer", "Application"),
            ("routing", "Routing"),
            ("post", "RoutingContext"),
        ],
    );
    assert_receivers(
        "KtorParametersBuilderReceiverIsClean.kt",
        include_str!(
            "../../../../diagnostics/kotlin/06-resolution/KtorParametersBuilderReceiverIsClean.kt"
        ),
        &[("build", "ParametersBuilder")],
    );
    assert_receivers(
        "KtorRouteHandlerReceiverIsClean.kt",
        include_str!(
            "../../../../diagnostics/kotlin/06-resolution/KtorRouteHandlerReceiverIsClean.kt"
        ),
        &[("post", "RoutingContext"); 5],
    );
    assert_receivers(
        "KtorTestApplicationReceiverIsClean.kt",
        include_str!(
            "../../../../diagnostics/kotlin/06-resolution/KtorTestApplicationReceiverIsClean.kt"
        ),
        &[
            ("testApplication", "ApplicationTestBuilder"),
            ("application", "Application"),
        ],
    );
}

#[test]
fn ktor_common_metadata_lambdas_bind_their_declared_receivers() {
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-binary-library-tests/tests/fixtures");
    let source =
        include_str!("../../../vlie-binary-library-tests/tests/fixtures/ktor-receivers/Use.kt");
    let stdlib = fixtures.join("stdlib-slice.jar");
    let stdlib_hash = vlie_runtime::hash_file(&stdlib).unwrap();
    for (archive, source_set) in [
        ("ktor-receivers.klib", None),
        ("ktor-receivers-metadata.jar", Some("commonMain")),
    ] {
        let (mut db, file) = TestDb::single_kotlin(source);
        let path = fixtures.join(archive);
        let hash = vlie_runtime::hash_file(&path).unwrap();
        let (entry, source_sets) = match source_set {
            Some(source_set) => (
                JarEntry::source_set_of(path.clone(), *hash.as_bytes(), source_set.into()),
                BTreeMap::from([(path.clone(), Arc::from([source_set.into()]))]),
            ),
            None => (
                JarEntry::new(path.clone(), *hash.as_bytes()),
                BTreeMap::new(),
            ),
        };
        let classpath = ClasspathInput::new(
            db.db(),
            Arc::from([
                entry,
                JarEntry::new(stdlib.clone(), *stdlib_hash.as_bytes()),
            ]),
        );
        db.db_mut().set_classpath(classpath);
        let versions = LanguageVersions::new(
            db.db(),
            BTreeMap::new(),
            TargetVersions {
                kotlin: KotlinVersion::V2_3,
                ..TargetVersions::default()
            },
        );
        db.db_mut().set_language_versions(versions);
        let common = CompilationId {
            module: ":app".into(),
            name: "commonMain".into(),
        };
        let compilation = Compilation {
            target_platform: TargetPlatform::Common,
            archives: Some(Arc::from([path, stdlib.clone()])),
            kmp_source_sets: Arc::new(source_sets),
            ..Compilation::default()
        };
        let table = FileCompilations::new(
            db.db(),
            BTreeMap::from([(file.file_id(db.db()), common.clone())]),
            BTreeMap::from([(common, compilation)]),
        );
        db.db_mut().set_file_compilations(table);
        db.seal_workspace();
        let unresolved = vlie_analysis::unresolved_name_diagnostics(db.db(), file);
        assert!(unresolved.is_empty(), "{archive}: {unresolved:#?}");
        assert_receiver_bindings(
            archive,
            db.db(),
            file,
            &[
                ("embeddedServer", "Application"),
                ("routing", "Routing"),
                ("post", "RoutingContext"),
                ("build", "ParametersBuilder"),
                ("post", "RoutingContext"),
                ("post", "RoutingContext"),
                ("testApplication", "ApplicationTestBuilder"),
                ("application", "Application"),
            ],
        );
        let diagnostics = vlie_analysis::all_diagnostics(db.db(), file);
        assert!(diagnostics.is_empty(), "{archive}: {diagnostics:#?}");
    }
}
