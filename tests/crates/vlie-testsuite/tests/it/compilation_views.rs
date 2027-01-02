// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Diagnostics of a common source file in its refining compilation views.

use std::path::Path;

use vlie_core::{Language, TargetPlatform};
use vlie_fixtures::split_multi_file_fixture;
use vlie_salsa::{ClasspathInput, Compilation, CompilationId, FileCompilations, JarEntry};
use vlie_test_mocks::TestDb;

#[test]
fn delegated_generic_override_returns_match_in_refining_views() {
    // Gold fixtures exercise module dependencies, but cannot select two
    // compilation views of the same physical file with different platforms.
    // Reuse the compiler-verdict fixture and supply those views directly.
    let source = include_str!(
        "../../../../diagnostics/kotlin/13-overriding-and-inheritance/DelegatedGenericOverrideReturnsWithoutStdlib.kt"
    );
    let files = split_multi_file_fixture(source, Language::Kotlin);
    let text = files
        .iter()
        .map(|file| file.content.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let mut fixture = TestDb::new();
    let (common_source, common_file) =
        fixture.add_file_at("app/commonMain/Page.kt", &text, Language::Kotlin);
    let (jvm_source, jvm_file) =
        fixture.add_file_at("app/commonMain/Page.kt", &text, Language::Kotlin);
    fixture.seal_workspace();

    let stdlib = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures/stdlib-slice.jar");
    let hash = vlie_runtime::hash_file(&stdlib).expect("standard library fixture is readable");
    let classpath = ClasspathInput::new(
        fixture.db(),
        vec![JarEntry::new(stdlib.clone(), *hash.as_bytes())].into(),
    );
    fixture.db_mut().set_classpath(classpath);
    let common_id = CompilationId {
        module: "app".into(),
        name: "commonMain".into(),
    };
    let jvm_id = CompilationId {
        module: "app".into(),
        name: "jvmMain".into(),
    };
    let common = Compilation {
        target_platform: TargetPlatform::Common,
        archives: Some([].into()),
        ..Default::default()
    };
    let jvm = Compilation {
        target_platform: TargetPlatform::Jvm,
        archives: Some(vec![stdlib].into()),
        depends_on: vec![common_id.clone()],
        kmp_depends_on: vec![common_id.clone()],
        ..Default::default()
    };
    let compilations = FileCompilations::builder(
        [(common_file, common_id.clone()), (jvm_file, jvm_id.clone())].into(),
        [(common_id, common), (jvm_id, jvm)].into(),
    )
    .new(fixture.db());
    fixture.db_mut().set_file_compilations(compilations);

    for (source, platform) in [
        (common_source, TargetPlatform::Common),
        (jvm_source, TargetPlatform::Jvm),
    ] {
        let diagnostics = vlie_analysis::all_diagnostics(fixture.db(), source);
        let reported: Vec<_> = diagnostics
            .iter()
            .map(|diagnostic| {
                (
                    diagnostic.code(),
                    diagnostic.args.first().map(|arg| arg.as_str()),
                )
            })
            .collect();
        assert_eq!(reported, [("K13007", Some("wrong"))], "{platform:?} view");
    }
}
