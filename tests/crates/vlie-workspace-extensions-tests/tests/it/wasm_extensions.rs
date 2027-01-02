// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Integration tests for WebAssembly packs admitted into workspace databases.
//!
//! Category (`REQ-9420`): an error path that no source file can reach.
//! Workspace discovery reads Starlark manifests rather than binary `.wasm`
//! packs, so source-only gold fixtures under `tests/diagnostics/` cannot load
//! a binary WebAssembly component; `J33058 ExtensionFailed` itself has gold
//! coverage in `tests/diagnostics/java/33-compilation/ExtensionFailed-lombok-tick-budget.java`.

use std::sync::Arc;

use semver::Version;
use sha2::{Digest, Sha256};
use vlie_diagnostics::{DiagnosticKind, Severity};
use vlie_extension_abi::{ExtensionHost, ExtensionInfo};
use vlie_extension_starlark::{ExtensionOrigin, ExtensionSource, StarlarkHost};
use vlie_extension_wasm::PackSource;
use vlie_test_mocks::TestDb;
use vlie_workspace_extensions::{CollectedExtensions, ExtensionHosts, apply_collected_extensions};

fn load(host: &mut CollectedExtensions, id: &str, annotation: &str, wat: &str) {
    let bytes = wat::parse_str(wat).expect("test component must be valid WAT");
    host.admit_pack(PackSource {
        info: ExtensionInfo {
            id: id.into(),
            content_hash: Sha256::digest(&bytes).into(),
            referenced_names: Vec::new(),
            processor: None,
            annotations: vec![annotation.into()],
            local_types: Vec::new(),
            helpers: Vec::new(),
            stripped_elements: Vec::new(),
            sneaky_throws_annotations: Vec::new(),
            config_files: Vec::new(),
            config_import: None,
        },
        version: Version::new(2, 0, 0),
        bytes: &bytes,
    });
}

fn starlark() -> StarlarkHost {
    let mut host = StarlarkHost::default();
    host.load_source(&ExtensionSource {
        origin: ExtensionOrigin::Bundled,
        manifest: Arc::from(r#"
[extension]
id = "good"
version = "0.1.0"
api = ">=1.0, <2.0"
kinds = ["plugin"]
[plugin]
entry = "good.star"
[enable]
always = true
"#),
        entry: Arc::from("def members(cls):\n    return [report(\"fine\", error = False)]\n\nPLUGIN = plugin(annotations = [\"q.Ok\"], members = members)\n"),
    }).expect("test Starlark extension must load");
    host
}

#[test]
fn failed_wasm_calls_report_warnings_and_other_extensions_continue() {
    let root = tempfile::tempdir().unwrap();
    let mut collection = CollectedExtensions {
        host: ExtensionHosts::with_wasm_cache_dir(starlark(), root.path().join("wasm-cache")),
        refused: Vec::new(),
        skipped: Vec::new(),
    };
    load(
        &mut collection,
        "loops",
        "q.Loops",
        include_str!("../../../vlie-extension-wasm-tests/tests/fixtures/loop.wat"),
    );
    load(
        &mut collection,
        "grows",
        "q.Grows",
        include_str!("../../../vlie-extension-wasm-tests/tests/fixtures/grow.wat"),
    );
    load(
        &mut collection,
        "traps",
        "q.Traps",
        "(component (core module $m (func $s unreachable) (start $s)) (core instance (instantiate $m)))",
    );
    assert_eq!(collection.host.extensions().len(), 4);
    assert!(collection.refused.is_empty());
    let mut db = TestDb::new();
    let text = "@q.Loops class A {}\n@q.Grows class B {}\n@q.Traps class C {}\n@q.Ok class D {}";
    let (first, _) = db.add_java(text);
    let (second, _) = db.add_java("@q.Ok class E {}");
    let report = apply_collected_extensions(
        db.db_mut(),
        &vlie_project_model::Config::default(),
        root.path(),
        collection,
    );
    assert!(report.refused.is_empty());
    db.seal_workspace();
    let diagnostics = vlie_analysis::semantic::semantic_diagnostics(db.db(), first);
    let mut failures: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.kind == DiagnosticKind::ExtensionFailed)
        .collect();
    failures.sort_by_key(|d| d.range.start());
    assert_eq!(failures.len(), 3);
    for (diagnostic, (class, id, reason)) in failures.into_iter().zip([
        ("A", "loops", "fuel exhausted"),
        ("B", "grows", "linear memory"),
        ("C", "traps", "unreachable"),
    ]) {
        let at = usize::from(diagnostic.range.start())..usize::from(diagnostic.range.end());
        // The declaration name range includes preceding trivia, as in the
        // existing J33058 emitter tests.
        assert_eq!(text[at].trim(), class);
        assert_eq!(diagnostic.kind.default_severity(), Severity::Warning);
        let message = diagnostic.message().to_string();
        assert!(
            message.contains(id) && message.contains("members") && message.contains(reason),
            "{message}"
        );
    }
    assert!(
        diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::ExtensionWarning)
    );
    let second = vlie_analysis::semantic::semantic_diagnostics(db.db(), second);
    assert!(
        second
            .iter()
            .any(|d| d.kind == DiagnosticKind::ExtensionWarning)
    );
    assert!(
        !second
            .iter()
            .any(|d| d.kind == DiagnosticKind::ExtensionFailed)
    );
}

#[test]
fn two_runtimes_cannot_shadow_the_same_extension_identity() {
    let mut collection = CollectedExtensions {
        host: starlark().into(),
        refused: Vec::new(),
        skipped: Vec::new(),
    };
    load(&mut collection, "good", "q.Ok", "(component)");
    let [refusal] = collection.refused.as_slice() else {
        panic!("expected one refusal")
    };
    assert_eq!(refusal.location, "good");
    assert_eq!(collection.host.extensions().len(), 1);
}

#[test]
fn a_refused_pack_is_reported_by_the_workspace_with_its_import() {
    let root = tempfile::tempdir().unwrap();
    let mut collection = CollectedExtensions {
        host: ExtensionHosts::with_wasm_cache_dir(starlark(), root.path().join("wasm-cache")),
        refused: Vec::new(),
        skipped: Vec::new(),
    };
    load(
        &mut collection,
        "refused",
        "q.Refused",
        "(component (import \"wasi:clocks/wall-clock@0.2.0\" (instance (export \"now\" (func)))))",
    );
    let mut db = TestDb::new();
    let report = apply_collected_extensions(
        db.db_mut(),
        &vlie_project_model::Config::default(),
        root.path(),
        collection,
    );
    let [refusal] = report.refused.as_slice() else {
        panic!("expected one refusal")
    };
    assert_eq!(refusal.location, "refused");
    assert!(refusal.reason.contains("wasi:clocks/wall-clock@0.2.0"));
}

#[test]
fn a_pack_cannot_observe_a_same_named_pack_in_another_workspace() {
    let mut first = TestDb::new();
    let mut second = TestDb::new();
    let first_root = tempfile::tempdir().unwrap();
    let second_root = tempfile::tempdir().unwrap();
    let shared_cache = tempfile::tempdir().unwrap();
    let shared_cache_dir = shared_cache.path().join("wasm");
    let configure = |db: &mut TestDb, root: &std::path::Path, wat: &str| {
        let mut collection = CollectedExtensions {
            host: ExtensionHosts::with_wasm_cache_dir(
                StarlarkHost::default(),
                shared_cache_dir.clone(),
            ),
            refused: Vec::new(),
            skipped: Vec::new(),
        };
        load(&mut collection, "shared-id", "q.Gen", wat);
        let (file, _) = db.add_java("@q.Gen class C {}");
        let report = apply_collected_extensions(
            db.db_mut(),
            &vlie_project_model::Config::default(),
            root,
            collection,
        );
        assert!(report.refused.is_empty());
        db.seal_workspace();
        file
    };
    let first_file = configure(
        &mut first,
        first_root.path(),
        "(component (core module $m (func $s unreachable) (start $s))
                    (core instance (instantiate $m)))",
    );
    let second_file = configure(&mut second, second_root.path(), "(component)");
    let fails = |db: &TestDb, file| {
        vlie_analysis::semantic_diagnostics(db.db(), file)
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::ExtensionFailed)
    };
    assert!(fails(&first, first_file));
    assert!(!fails(&second, second_file));
    assert!(fails(&first, first_file));

    // Re-admitting the same pack in a third workspace against the shared cache
    // reuses the cached artifact cleanly and preserves workspace isolation.
    let mut third = TestDb::new();
    let third_root = tempfile::tempdir().unwrap();
    let third_file = configure(&mut third, third_root.path(), "(component)");
    assert!(!fails(&third, third_file));
    assert!(fails(&first, first_file));
    let cached: Vec<_> = std::fs::read_dir(&shared_cache_dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(cached.len(), 2);
}

#[test]
fn composite_host_distinguishes_cancellation_and_unknown_extension() {
    use vlie_extension_abi::{Access, CallError, ClassDecl, ClassKind, Modality, PluginFailure};
    use vlie_test_mocks::MockExtensionHost;

    let empty = ExtensionHosts::with_wasm_cache_dir(StarlarkHost::default(), "unused".into());
    let class = ClassDecl {
        name: "C".into(),
        kind: ClassKind::Class,
        access: Access::Public,
        modality: Modality::Open,
        modifiers: Vec::new(),
        annotations: Vec::new(),
        type_params: Vec::new(),
        fields: Vec::new(),
        properties: Vec::new(),
        record_components: Vec::new(),
        constructors: Vec::new(),
        methods: Vec::new(),
        nested: Vec::new(),
        enclosing: Vec::new(),
        package: Default::default(),
        imports: Vec::new(),
        superclass: None,
        interfaces: Vec::new(),
        config: Vec::new(),
    };
    assert!(empty.extensions().is_empty());
    assert_eq!(
        empty.evaluate("missing", &class, &|| true),
        Err(CallError::Cancelled)
    );
    assert_eq!(
        empty.evaluate("missing", &class, &|| false),
        Err(CallError::Failed(PluginFailure::NotLoaded(
            "missing".into()
        )))
    );

    let real = starlark();
    let expected = real.evaluate("good", &class, &|| false).unwrap();
    assert!(!expected.facts.is_empty());
    let mock = MockExtensionHost::new(real.extensions().to_vec());
    mock.script("good", "C", Ok(expected.clone()));
    let real = ExtensionHosts::with_wasm_cache_dir(real, "unused".into());
    let substitute = ExtensionHosts::with_wasm_cache_dir(mock, "unused".into());

    // The real adapter and substitute obey the same dispatch and
    // cancellation contract through the composite port.
    for host in [
        &real as &dyn ExtensionHost,
        &substitute as &dyn ExtensionHost,
    ] {
        assert_eq!(host.extensions()[0].id, "good");
        assert_eq!(
            host.evaluate("good", &class, &|| false),
            Ok(expected.clone())
        );
        assert_eq!(
            host.evaluate("good", &class, &|| true),
            Err(CallError::Cancelled)
        );
        assert_eq!(
            host.evaluate("missing", &class, &|| true),
            Err(CallError::Cancelled)
        );
        assert_eq!(
            host.evaluate("missing", &class, &|| false),
            Err(CallError::Failed(PluginFailure::NotLoaded(
                "missing".into()
            )))
        );
    }
}
