// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Standalone unit tests covering mock-specific behaviors, edge cases,
//! error scripting, call recording, boundary limits, and concurrency for
//! every substitute in `vlie-test-mocks`.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use serde_json::{Map, json};
use vlie_analysis::{CostKey, CostLedger};
use vlie_compiler_options::PathProbe;
use vlie_core::{ContentHash, ProcessOutput, ProcessRequest, ProcessRunner};
use vlie_extension_abi::{
    Access, CallError, ClassDecl, ClassKind, ExtensionHost, ExtensionInfo, Modality, PluginFailure,
    PluginOutput,
};
use vlie_ide_declaration_rendering::library::{LibrarySourceReader, sources::read_source};
use vlie_mcp::{
    Code, EvalContext, EvalError, EvalHost, EvalItem, EvalOptions, EvalOutcome, PackagedScript,
};
use vlie_release_check::{Clock, ReleaseTransport};
use vlie_runtime::evaluation::{EvalMode, Verify};
use vlie_salsa::{CompilationId, PersistedReader, TextLoad, TextLoader};
use vlie_test_mocks::{
    FakeClock, MemoryCostLedger, MemoryLibrarySourceReader, MemoryPersistedReader,
    MemoryTextLoader, MockEvalHost, MockExtensionHost, MockPathProbe, MockProcessRunner,
    MockReleaseTransport,
};

fn sample_class(name: &str) -> ClassDecl {
    ClassDecl {
        name: name.into(),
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
        package: "p".into(),
        imports: Vec::new(),
        superclass: None,
        interfaces: Vec::new(),
        config: Vec::new(),
    }
}

#[test]
fn memory_text_loader_counts_every_load_and_handles_loaded_mismatch_and_deleted() {
    let (loader, hash) = MemoryTextLoader::with_text("class A {}");
    assert_eq!(loader.load_count(), 0);

    // Matching hash returns Loaded with undecodable: None.
    match loader.load(hash) {
        TextLoad::Loaded {
            content,
            undecodable,
        } => {
            assert_eq!(content.as_ref(), "class A {}");
            assert_eq!(undecodable, None);
        }
        other => panic!("expected Loaded, got {other:?}"),
    }
    assert_eq!(loader.load_count(), 1);

    // Mismatched hash returns HashMismatch with the actual stored hash.
    let other_hash = ContentHash::of("class B {}");
    assert!(matches!(
        loader.load(other_hash),
        TextLoad::HashMismatch { actual } if actual == hash
    ));
    assert_eq!(loader.load_count(), 2);

    // Missing and Default loaders both report Deleted and increment load_count.
    for missing in [MemoryTextLoader::missing(), MemoryTextLoader::default()] {
        assert_eq!(missing.load_count(), 0);
        assert!(matches!(missing.load(hash), TextLoad::Deleted));
        assert_eq!(missing.load_count(), 1);
    }
}

#[test]
fn memory_persisted_reader_isolates_tables_distinguishes_compilations_and_quarantines_on_corrupt() {
    let reader = MemoryPersistedReader::default();
    assert!(!reader.is_corrupt());

    // Identity varies by path and by compilation presence/value.
    let id_none = reader.identity("a/A.java", None);
    let id_other_path = reader.identity("a/B.java", None);
    let c1 = CompilationId {
        module: "app".into(),
        name: "main".into(),
    };
    let c2 = CompilationId {
        module: "app".into(),
        name: "test".into(),
    };
    let id_c1 = reader.identity("a/A.java", Some(&c1));
    let id_c2 = reader.identity("a/A.java", Some(&c2));
    assert_ne!(id_none, id_other_path);
    assert_ne!(id_none, id_c1);
    assert_ne!(id_c1, id_c2);
    assert_eq!(id_c1, reader.identity("a/A.java", Some(&c1)));

    // Tables isolate identical keys.
    reader.insert("t1", b"k".to_vec(), b"v1".to_vec());
    reader.insert("t2", b"k".to_vec(), b"v2".to_vec());
    let mut seen = Vec::new();
    assert!(reader.read_bytes("t1", b"k", &mut |b| {
        seen = b.to_vec();
        true
    }));
    assert_eq!(seen, b"v1");
    assert!(reader.read_bytes("t2", b"k", &mut |b| {
        seen = b.to_vec();
        true
    }));
    assert_eq!(seen, b"v2");
    assert!(!reader.read_bytes("t3", b"k", &mut |_| true));

    // Callback returning false marks the reader corrupt and blocks all future reads.
    assert!(!reader.read_bytes("t1", b"k", &mut |_| false));
    assert!(reader.is_corrupt());
    assert!(!reader.read_bytes("t2", b"k", &mut |_| panic!(
        "must not invoke callback when corrupt"
    )));

    // Explicit `mark_corrupt` also blocks reads immediately.
    let reader2 = MemoryPersistedReader::new();
    reader2.insert("t1", b"k".to_vec(), b"v".to_vec());
    reader2.mark_corrupt();
    assert!(reader2.is_corrupt());
    assert!(!reader2.read_bytes("t1", b"k", &mut |_| true));
}

#[test]
fn mock_extension_host_exposes_metadata_records_calls_scripts_errors_and_honors_cancellation() {
    let info = ExtensionInfo {
        id: "demo-ext".into(),
        content_hash: [0u8; 32],
        referenced_names: Vec::new(),
        processor: None,
        annotations: vec!["p.Ann".into()],
        local_types: Vec::new(),
        helpers: Vec::new(),
        stripped_elements: Vec::new(),
        sneaky_throws_annotations: Vec::new(),
        config_files: Vec::new(),
        config_import: None,
    };
    let host = MockExtensionHost::new(vec![info.clone()]);
    assert_eq!(host.extensions(), &[info]);
    assert!(host.recorded_calls().is_empty());

    let decl_a = sample_class("Alpha");
    let decl_b = sample_class("Beta");

    host.script("demo-ext", "Alpha", Ok(PluginOutput::default()));
    host.script(
        "demo-ext",
        "Beta",
        Err(CallError::Failed(PluginFailure::Error("boom".into()))),
    );

    assert!(host.evaluate("demo-ext", &decl_a, &|| false).is_ok());
    assert!(matches!(
        host.evaluate("demo-ext", &decl_b, &|| false),
        Err(CallError::Failed(PluginFailure::Error(msg))) if msg == "boom"
    ));

    // Cancellation short-circuits BEFORE recording a call.
    assert_eq!(
        host.evaluate("demo-ext", &decl_a, &|| true),
        Err(CallError::Cancelled)
    );

    // Unscripted pair returns NotLoaded and still records the call.
    assert!(matches!(
        host.evaluate("unknown", &decl_a, &|| false),
        Err(CallError::Failed(PluginFailure::NotLoaded(id))) if id == "unknown"
    ));

    assert_eq!(
        host.recorded_calls(),
        vec![
            ("demo-ext".into(), "Alpha".into()),
            ("demo-ext".into(), "Beta".into()),
            ("unknown".into(), "Alpha".into()),
        ]
    );
    assert!(MockExtensionHost::default().extensions().is_empty());
}

#[test]
fn mock_process_runner_records_requests_and_returns_scripted_ok_err_and_not_found() {
    let runner = MockProcessRunner::new();
    runner.script_ok(
        "/bin/ok",
        ProcessOutput {
            success: true,
            code: Some(0),
            stdout: b"hello".to_vec(),
            stderr: b"warn".to_vec(),
        },
    );
    runner.script_err("/bin/denied", io::ErrorKind::PermissionDenied, "no exec");

    let req1 = ProcessRequest::new("/bin/ok")
        .arg("--flag")
        .current_dir("/work")
        .env("K", "V");
    let out = runner.output(&req1).unwrap();
    assert!(out.success);
    assert_eq!(out.code, Some(0));
    assert_eq!(out.stdout, b"hello");
    assert_eq!(out.stderr, b"warn");

    let req2 = ProcessRequest::new("/bin/denied");
    let err = runner.output(&req2).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    assert!(err.to_string().contains("no exec"), "{err}");

    let req3 = ProcessRequest::new("/bin/unscripted");
    let err = runner.output(&req3).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::NotFound);
    assert!(err.to_string().contains("/bin/unscripted"), "{err}");

    let recorded = runner.recorded_requests();
    assert_eq!(recorded.len(), 3);
    assert_eq!(recorded[0], req1);
    assert_eq!(recorded[1], req2);
    assert_eq!(recorded[2], req3);
}

#[test]
fn mock_release_transport_enforces_max_bytes_boundary_and_records_every_url() {
    let payload = b"0123456789".to_vec();
    let transport = MockReleaseTransport::new(Some(payload.clone()));

    // Exact size succeeds; one byte smaller returns None; larger succeeds.
    assert_eq!(
        transport.get_bytes("https://a.invalid/1", 10),
        Some(payload.clone())
    );
    assert_eq!(transport.get_bytes("https://a.invalid/2", 9), None);
    assert_eq!(
        transport.get_bytes("https://a.invalid/3", 100),
        Some(payload)
    );
    assert_eq!(
        transport.recorded_urls(),
        vec![
            "https://a.invalid/1",
            "https://a.invalid/2",
            "https://a.invalid/3",
        ]
    );

    // None payload always returns None while still recording URLs.
    let empty = MockReleaseTransport::default();
    assert_eq!(empty.get_bytes("https://none.invalid", 1024), None);
    assert_eq!(empty.recorded_urls(), vec!["https://none.invalid"]);
}

#[test]
fn fake_clock_starts_at_seed_advances_deterministically_and_is_thread_safe() {
    let clock = FakeClock::new(1_700_000_000);
    assert_eq!(clock.now_unix_secs(), Some(1_700_000_000));
    clock.advance(0);
    assert_eq!(clock.now_unix_secs(), Some(1_700_000_000));
    clock.advance(120);
    assert_eq!(clock.now_unix_secs(), Some(1_700_000_120));

    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                for _ in 0..25 {
                    clock.advance(1);
                }
            });
        }
    });
    assert_eq!(clock.now_unix_secs(), Some(1_700_000_220));
}

#[test]
fn mock_path_probe_tracks_existing_canonical_links_and_missing_not_found() {
    let probe = MockPathProbe::new();
    probe.add_existing("/work/plain");
    probe.add_canonical("/work/link", "/real/target");

    assert!(probe.exists(Path::new("/work/plain")));
    assert!(probe.exists(Path::new("/real/target")));
    assert!(!probe.exists(Path::new("/work/missing")));

    assert_eq!(
        probe.canonicalize(Path::new("/work/plain")).unwrap(),
        PathBuf::from("/work/plain")
    );
    assert_eq!(
        probe.canonicalize(Path::new("/work/link")).unwrap(),
        PathBuf::from("/real/target")
    );
    assert_eq!(
        probe.canonicalize(Path::new("/real/target")).unwrap(),
        PathBuf::from("/real/target")
    );

    let err = probe.canonicalize(Path::new("/work/missing")).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::NotFound);
    assert!(err.to_string().contains("/work/missing"), "{err}");
}

#[test]
fn memory_cost_ledger_tracks_len_is_empty_overwrites_and_distinct_key_kinds() {
    let ledger = MemoryCostLedger::new();
    assert!(ledger.is_empty());
    assert_eq!(ledger.len(), 0);

    let hash = ContentHash::of("same-bytes");
    let file_key = CostKey::File(hash);
    let body_key = CostKey::Body(hash);

    assert_eq!(ledger.recall(&[file_key, body_key]), vec![None, None]);
    ledger.record(&[(file_key, Duration::from_millis(10))]);
    assert!(!ledger.is_empty());
    assert_eq!(ledger.len(), 1);
    assert_eq!(
        ledger.recall(&[file_key, body_key]),
        vec![Some(Duration::from_millis(10)), None]
    );

    // Overwriting existing key does not grow len; adding Body key grows len to 2.
    ledger.record(&[
        (file_key, Duration::from_millis(25)),
        (body_key, Duration::from_millis(3)),
    ]);
    assert_eq!(ledger.len(), 2);
    assert_eq!(
        ledger.recall(&[file_key, body_key]),
        vec![
            Some(Duration::from_millis(25)),
            Some(Duration::from_millis(3)),
        ]
    );
}

#[test]
fn memory_library_source_reader_isolates_archives_sorts_entries_and_bounds_indices() {
    let reader = MemoryLibrarySourceReader::new();
    let jar_a = Path::new("/virtual/a-sources.jar");
    let jar_b = Path::new("/virtual/b-sources.jar");
    let missing = Path::new("/virtual/missing.jar");

    reader.insert_entry(jar_a, "p/Z.java", "class Z {}");
    reader.insert_entry(jar_a, "p/A.java", "class A {}");
    reader.insert_entry(jar_b, "q/B.java", "class B {}");

    assert!(reader.archive_exists(jar_a));
    assert!(reader.archive_exists(jar_b));
    assert!(!reader.archive_exists(missing));
    assert!(reader.open_archive(missing).is_none());

    let mut arch_a = reader.open_archive(jar_a).expect("jar a");
    assert_eq!(arch_a.len(), 2);
    // Sorted alphabetically regardless of insertion order.
    assert_eq!(arch_a.name_for_index(0).as_deref(), Some("p/A.java"));
    assert_eq!(arch_a.name_for_index(1).as_deref(), Some("p/Z.java"));
    assert_eq!(arch_a.name_for_index(2), None);
    assert_eq!(arch_a.index_for_name("p/A.java"), Some(0));
    assert_eq!(arch_a.index_for_name("p/Z.java"), Some(1));
    assert_eq!(arch_a.index_for_name("q/B.java"), None);
    assert_eq!(
        read_source(arch_a.open_index(0).unwrap()).as_deref(),
        Some("class A {}")
    );
    assert_eq!(
        read_source(arch_a.open_index(1).unwrap()).as_deref(),
        Some("class Z {}")
    );
    assert!(arch_a.open_index(2).is_none());

    let mut arch_b = reader.open_archive(jar_b).expect("jar b");
    assert_eq!(arch_b.len(), 1);
    assert_eq!(
        read_source(arch_b.open_index(0).unwrap()).as_deref(),
        Some("class B {}")
    );
}

#[test]
fn mock_eval_host_records_scripts_outputs_evals_errors_and_handles_cancellation() {
    let host = MockEvalHost::new(
        "API reference text",
        Ok(EvalOutcome::success(vec![EvalItem::Result("ok".into())])),
    );
    assert_eq!(host.api_reference(), "API reference text");
    assert!(host.scripts(Path::new("/any")).is_empty());

    let script = PackagedScript {
        name: "audit".into(),
        description: "Audit workspace".into(),
        arguments: json!({"type": "object"}),
    };
    host.add_script(script.clone());
    assert_eq!(host.scripts(Path::new("/any")), vec![script]);

    host.script_output("line 1\n");
    host.script_output("line 2\n");
    assert_eq!(
        host.recorded_outputs(),
        vec!["line 1\n".to_owned(), "line 2\n".to_owned()]
    );

    let code = Code::Inline("1 + 1".into());
    let options = EvalOptions {
        root: PathBuf::from("/work"),
        args: Map::new(),
        no_sync: true,
        disk: false,
        base: None,
        mode: EvalMode::ReadOnly,
        verify: Verify::None,
        allow_dirty: false,
        max_output_bytes: 64 * 1024,
        max_steps: None,
    };

    // Active (uncancelled) eval records the code and returns scripted outcome.
    let active = Arc::new(AtomicBool::new(false));
    let progress = |_: u64, _: Option<u64>| {};
    let ctx = EvalContext::new(&active, &progress);
    assert!(host.eval(&code, &options, &ctx).is_ok());
    assert_eq!(host.recorded_evals(), vec![code.clone()]);

    // Cancelled eval returns Ok(cancelled outcome) without recording a second eval.
    let cancelled = Arc::new(AtomicBool::new(true));
    let cancel_ctx = EvalContext::new(&cancelled, &progress);
    assert!(host.eval(&code, &options, &cancel_ctx).is_ok());
    assert_eq!(host.recorded_evals().len(), 1);

    // Scripted EvalError propagates cleanly.
    let err_host = MockEvalHost::new("ref", Err(EvalError::Untrusted("trust workspace".into())));
    match err_host.eval(&code, &options, &ctx) {
        Err(EvalError::Untrusted(msg)) => assert_eq!(msg, "trust workspace"),
        Err(other) => panic!("unexpected error variant: {other:?}"),
        Ok(_) => panic!("expected Untrusted error"),
    }
}
