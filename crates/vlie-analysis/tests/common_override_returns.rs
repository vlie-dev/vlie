// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Override return compatibility in differing compilation classpaths.

use vlie_common::{Language, TargetPlatform};
use vlie_salsa::{ClasspathInput, Compilation, CompilationId, FileCompilations, JarEntry, TestDb};

#[test]
fn delegated_generic_returns_in_common_source() {
    let mut fixture = TestDb::new();
    let (_, model_file) = fixture.add_file_at(
        "model/Page.kt",
        "interface Page<T> : List<T>\n\
         class PageImpl<T>(items: List<T>) : Page<T>, List<T> by items",
        Language::Kotlin,
    );
    let (source, common_file) = fixture.add_file_at(
        "commonMain/Retriever.kt",
        r#"interface Retriever {
    suspend fun items(): List<String>
    val page: List<String?>
    fun wrong(): List<Int>
}
abstract class RetrieverImpl : Retriever {
    abstract override suspend fun items(): PageImpl<String>
    abstract override val page: PageImpl<String>
    abstract override fun wrong(): PageImpl<String>
}"#,
        Language::Kotlin,
    );
    fixture.seal_workspace();
    let stdlib = vlie_stubs::detect_kotlin_stdlib().expect("Kotlin standard library is installed");
    let fingerprint = vlie_stubs::archive_version_fingerprint(&stdlib);
    let classpath = ClasspathInput::new(
        fixture.db(),
        vec![JarEntry::new(stdlib.clone(), fingerprint)].into(),
    );
    fixture.db_mut().set_classpath(classpath);
    let model_id = CompilationId {
        module: "model".into(),
        name: "commonMain".into(),
    };
    let common_id = CompilationId {
        module: "client".into(),
        name: "commonMain".into(),
    };
    let model = Compilation {
        target_platform: TargetPlatform::Common,
        archives: Some(vec![stdlib].into()),
        ..Default::default()
    };
    let common = Compilation {
        target_platform: TargetPlatform::Common,
        archives: Some([].into()),
        depends_on: vec![model_id.clone()],
        ..Default::default()
    };
    let compilations = FileCompilations::builder(
        [(model_file, model_id.clone()), (common_file, common_id.clone())].into(),
        [(model_id, model), (common_id, common)].into(),
    )
    .new(fixture.db());
    fixture.db_mut().set_file_compilations(compilations);

    let diagnostics = vlie_analysis::all_diagnostics(fixture.db(), source);
    let reported: Vec<_> = diagnostics
        .iter()
        .map(|diagnostic| (diagnostic.code(), diagnostic.args.first().map(|arg| arg.as_str())))
        .collect();
    assert_eq!(reported, [("K13007", Some("wrong"))]);
}
