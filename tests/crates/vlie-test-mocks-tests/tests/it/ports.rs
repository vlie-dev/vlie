// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Paired contract tests verifying that both in-memory test substitutes and
//! real production adapters satisfy the exact same port contracts.

use std::io::{Cursor, Read as _, Write as _};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use semver::Version;
use serde_json::{Value, json};
use vlie_analysis::{CostKey, CostLedger};
use vlie_compiler_options::{JavacOptions, PathProbe};
use vlie_core::{ContentHash, OsProcessRunner, ProcessOutput, ProcessRequest, ProcessRunner};
use vlie_extension_abi::{
    Access, CallError, ClassDecl, ClassKind, ExtensionHost, Modality, PluginFailure, PluginOutput,
};
use vlie_release_check::{Clock, ReleaseTransport, SystemClock, UreqReleaseTransport, check_with};
use vlie_runtime::OsPathProbe;
use vlie_salsa::{PersistedReader, TextLoad, TextLoader};
use vlie_test_mocks::{
    FakeClock, MemoryCostLedger, MemoryPersistedReader, MemoryTextLoader, MockEvalHost,
    MockExtensionHost, MockPathProbe, MockProcessRunner, MockReleaseTransport,
};

/// Shared contract for [`TextLoader`]: matching hash loads text, mismatched
/// content reports [`TextLoad::HashMismatch`] with the actual hash, and missing
/// target reports [`TextLoad::Deleted`].
fn assert_text_loader_contract(
    present: &dyn TextLoader,
    modified: &dyn TextLoader,
    missing: &dyn TextLoader,
    expected_text: &str,
    modified_text: &str,
) {
    let expected_hash = ContentHash::of(expected_text);
    let modified_hash = ContentHash::of(modified_text);
    assert!(matches!(
        present.load(expected_hash),
        TextLoad::Loaded { ref content, undecodable: None } if content.as_ref() == expected_text
    ));
    assert!(matches!(
        present.load(modified_hash),
        TextLoad::HashMismatch { .. }
    ));
    assert!(matches!(
        modified.load(expected_hash),
        TextLoad::HashMismatch { actual } if actual == modified_hash
    ));
    assert!(matches!(missing.load(expected_hash), TextLoad::Deleted));
}

#[test]
fn text_loader_contract_holds_for_mock_and_disk_reader() {
    let expected_text = "class A {}";
    let modified_text = "class Modified {}";

    // Pure in-memory mock substitute (zero disk I/O).
    let (mock_present, _) = MemoryTextLoader::with_text(expected_text);
    let (mock_modified, _) = MemoryTextLoader::with_text(modified_text);
    let mock_missing = MemoryTextLoader::missing();
    assert_text_loader_contract(
        &mock_present,
        &mock_modified,
        &mock_missing,
        expected_text,
        modified_text,
    );
    assert_eq!(mock_present.load_count(), 2);

    // Real production DiskTextLoader adapter over Vfs::disk_reader.
    let dir = tempfile::tempdir().unwrap();
    let file_path = dir.path().join("A.java");
    let modified_path = dir.path().join("Modified.java");
    std::fs::write(&file_path, expected_text).unwrap();
    std::fs::write(&modified_path, modified_text).unwrap();
    let vfs = vlie_vfs::Vfs::new();
    let (tx, _rx) = vlie_vfs::disk_channel(8);
    let expected = ContentHash::of(expected_text);
    let present_src =
        vlie_vfs::DiskTextSource::new(file_path, expected, vfs.disk_reader(), tx.clone()).unwrap();
    let modified_src =
        vlie_vfs::DiskTextSource::new(modified_path, expected, vfs.disk_reader(), tx.clone())
            .unwrap();
    let missing_src = vlie_vfs::DiskTextSource::new(
        dir.path().join("Absent.java"),
        expected,
        vfs.disk_reader(),
        tx,
    )
    .unwrap();
    let disk_present = vlie_workspace::DiskTextLoader::new(present_src);
    let disk_modified = vlie_workspace::DiskTextLoader::new(modified_src);
    let disk_missing = vlie_workspace::DiskTextLoader::new(missing_src);
    assert_text_loader_contract(
        &disk_present,
        &disk_modified,
        &disk_missing,
        expected_text,
        modified_text,
    );
}

/// Shared contract for [`PersistedReader`]: stable non-zero identity, reading
/// stored bytes, returning `false` on absent keys, and quarantining on corrupt
/// callback rejection.
fn assert_persisted_reader_contract(
    reader: &dyn PersistedReader,
    table: &str,
    key: &[u8],
    val: &[u8],
) {
    let id_a = reader.identity("src/A.java", None);
    let id_b = reader.identity("src/A.java", None);
    assert_eq!(id_a, id_b);
    assert_ne!(id_a, [0; 16]);

    let mut seen = Vec::new();
    assert!(reader.read_bytes(table, key, &mut |bytes| {
        seen.extend_from_slice(bytes);
        true
    }));
    assert_eq!(seen, val);
    assert!(!reader.read_bytes(table, b"__absent_key__", &mut |_| true));
    assert!(!reader.read_bytes(table, key, &mut |_| false));
}

#[test]
fn persisted_reader_contract_holds_for_mock_and_store_adapter() {
    let mock = MemoryPersistedReader::new();
    mock.insert("item_tree", b"k".to_vec(), b"v".to_vec());
    assert_persisted_reader_contract(&mock, "item_tree", b"k", b"v");
    assert!(mock.is_corrupt());
    assert!(!mock.read_bytes("item_tree", b"k", &mut |_| true));

    // Real LMDB Store + CheckoutReader adapter satisfies the same PersistedReader contract.
    let dir = tempfile::tempdir().unwrap();
    let store = vlie_store::Store::shared(dir.path()).unwrap();
    let key = [7u8; 16];
    let payload = b"archived-item-tree";
    store
        .write(|writer| writer.put_raw(vlie_store::Table::ItemTree, &key, payload))
        .unwrap();
    let checkout = vlie_item_tree::persist::CheckoutStore::new(store, dir.path());
    let reader = checkout.reader();
    assert_persisted_reader_contract(reader.as_ref(), "item_tree", &key, payload);
    assert!(reader.is_corrupt());
}

fn sample_class_decl(name: &str) -> ClassDecl {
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
        package: "com.example".into(),
        imports: Vec::new(),
        superclass: None,
        interfaces: Vec::new(),
        config: Vec::new(),
    }
}

/// Shared contract for [`ExtensionHost`]: evaluating a loaded extension
/// succeeds, cancelling stops evaluation with [`CallError::Cancelled`], and
/// asking for an unloaded id returns [`PluginFailure::NotLoaded`].
fn assert_extension_host_contract(host: &dyn ExtensionHost, loaded_id: &str, decl: &ClassDecl) {
    assert!(host.evaluate(loaded_id, decl, &|| false).is_ok());
    assert_eq!(
        host.evaluate(loaded_id, decl, &|| true),
        Err(CallError::Cancelled)
    );
    assert!(matches!(
        host.evaluate("missing-ext", decl, &|| false),
        Err(CallError::Failed(PluginFailure::NotLoaded(_)))
    ));
}

#[test]
fn extension_host_contract_holds_for_mock_and_starlark_host() {
    let decl = sample_class_decl("Demo");

    // Mock substitute.
    let mock = MockExtensionHost::new(Vec::new());
    mock.script("lombok", "Demo", Ok(PluginOutput::default()));
    assert_extension_host_contract(&mock, "lombok", &decl);
    assert_eq!(
        mock.recorded_calls(),
        vec![
            ("lombok".to_owned(), "Demo".to_owned()),
            ("missing-ext".to_owned(), "Demo".to_owned()),
        ]
    );

    // Real StarlarkHost loaded with the bundled Lombok extension.
    let mut starlark = vlie_extension_starlark::StarlarkHost::default();
    for source in vlie_extension_starlark::StarlarkHost::bundled_sources() {
        starlark.load_source(&source).unwrap();
    }
    assert_extension_host_contract(&starlark, "lombok", &decl);
}

/// Shared contract for [`ProcessRunner`]: a succeeding command returns
/// `success == true`, exit code `Some(0)`, and captured stdout; a failing
/// command returns `success == false` with its non-zero exit code.
fn assert_process_runner_contract(
    runner: &dyn ProcessRunner,
    ok_request: &ProcessRequest,
    fail_request: &ProcessRequest,
) {
    let ok = runner
        .output(ok_request)
        .expect("successful process output");
    assert!(ok.success);
    assert_eq!(ok.code, Some(0));
    assert!(
        String::from_utf8_lossy(&ok.stdout).contains("ok"),
        "stdout: {:?}",
        String::from_utf8_lossy(&ok.stdout)
    );

    let fail = runner.output(fail_request).expect("failed process output");
    assert!(!fail.success);
    assert_eq!(fail.code, Some(7));
}

const PROCESS_CONTRACT_MODE: &str = "VLIE_PORTS_PROCESS_CONTRACT_MODE";
const PROCESS_CONTRACT_REMOVE: &str = "VLIE_PORTS_PROCESS_CONTRACT_REMOVE";
const PROCESS_CONTRACT_OVERRIDE: &str = "VLIE_PORTS_PROCESS_CONTRACT_OVERRIDE";

struct PipedProcessCase {
    request: ProcessRequest,
    input: Vec<u8>,
    expected: ProcessOutput,
}

fn assert_piped_process_contract(runner: &dyn ProcessRunner, cases: &[PipedProcessCase]) {
    for case in cases {
        let output = runner
            .output_with_input(&case.request, &case.input)
            .expect("captured process result");
        assert_eq!(output.success, case.expected.success);
        assert_eq!(output.code, case.expected.code);
        assert_eq!(output.stdout, case.expected.stdout);
        assert_eq!(output.stderr, case.expected.stderr);
    }
}

fn process_contract_request(mode: &str) -> ProcessRequest {
    let probe = std::env::var_os("NEXTEST_BIN_EXE_process-contract-probe")
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_process-contract-probe").into());
    ProcessRequest::new(probe).env(PROCESS_CONTRACT_MODE, mode)
}

#[test]
fn piped_process_contract_holds_for_mock_and_os_adapter() {
    let mode = std::env::var(PROCESS_CONTRACT_MODE).unwrap_or_default();
    if mode != "contract" {
        // Seed the inherited environment in an isolated launcher instead of
        // changing this parallel test process's environment.
        let request = ProcessRequest::new(std::env::current_exe().unwrap())
            .arg("--exact")
            .arg("ports::piped_process_contract_holds_for_mock_and_os_adapter")
            .arg("--nocapture")
            .env(PROCESS_CONTRACT_MODE, "contract")
            .env(PROCESS_CONTRACT_REMOVE, "ambient")
            .env(PROCESS_CONTRACT_OVERRIDE, "ambient");
        let output = OsProcessRunner.output(&request).unwrap();
        assert!(
            output.success && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "contract subprocess failed: stdout={:?}, stderr={:?}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }

    assert_eq!(std::env::var(PROCESS_CONTRACT_REMOVE).unwrap(), "ambient");
    assert_eq!(std::env::var(PROCESS_CONTRACT_OVERRIDE).unwrap(), "ambient");
    let payload = b"first\nsecond\0\xff".to_vec();
    let mut echoed = b"port:absent:override\n".to_vec();
    echoed.extend_from_slice(&payload);
    let readded_payload = b"other\0input".to_vec();
    let mut readded = b"port:restored:override\n".to_vec();
    readded.extend_from_slice(&readded_payload);
    let cases = [
        PipedProcessCase {
            request: process_contract_request("echo")
                .env_remove(PROCESS_CONTRACT_REMOVE)
                .env(PROCESS_CONTRACT_OVERRIDE, "override"),
            input: Vec::new(),
            expected: ProcessOutput {
                success: true,
                code: Some(0),
                stdout: b"port:absent:override\n".to_vec(),
                stderr: b"child diagnostic\0".to_vec(),
            },
        },
        PipedProcessCase {
            request: process_contract_request("echo")
                .env(PROCESS_CONTRACT_REMOVE, "discarded")
                .env_remove(PROCESS_CONTRACT_REMOVE)
                .env(PROCESS_CONTRACT_OVERRIDE, "override"),
            input: payload,
            expected: ProcessOutput {
                success: true,
                code: Some(0),
                stdout: echoed,
                stderr: b"child diagnostic\0".to_vec(),
            },
        },
        PipedProcessCase {
            request: process_contract_request("echo")
                .env_remove(PROCESS_CONTRACT_REMOVE)
                .env(PROCESS_CONTRACT_REMOVE, "restored")
                .env(PROCESS_CONTRACT_OVERRIDE, "override"),
            input: readded_payload,
            expected: ProcessOutput {
                success: true,
                code: Some(0),
                stdout: readded,
                stderr: b"child diagnostic\0".to_vec(),
            },
        },
        PipedProcessCase {
            request: process_contract_request("fail")
                .env_remove(PROCESS_CONTRACT_REMOVE)
                .env(PROCESS_CONTRACT_OVERRIDE, "override"),
            // Larger than a pipe buffer: the child may fail while the runner
            // is writing. Its status and captured streams must survive.
            input: vec![b'x'; 4 * 1024 * 1024],
            expected: ProcessOutput {
                success: false,
                code: Some(7),
                stdout: b"port:absent:override\n".to_vec(),
                stderr: b"child failed".to_vec(),
            },
        },
    ];

    let mock = MockProcessRunner::new();
    for case in &cases {
        mock.script_input(
            case.request.clone(),
            case.input.clone(),
            case.expected.clone(),
        );
    }
    assert_piped_process_contract(&mock, &cases);
    assert_piped_process_contract(&OsProcessRunner, &cases);
    assert_eq!(
        mock.recorded_requests(),
        cases
            .iter()
            .map(|case| case.request.clone())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        mock.recorded_inputs(),
        cases
            .iter()
            .map(|case| case.input.clone())
            .collect::<Vec<_>>()
    );

    // An unscripted variant must fail, even if an executable-wide fallback
    // has been provided. Otherwise a lost input or environment override
    // could accidentally make the mock return the expected output.
    mock.script_ok(&cases[0].request.program, cases[0].expected.clone());
    assert_eq!(
        mock.output_with_input(&cases[0].request, b"wrong bytes")
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::InvalidInput
    );
    let wrong_environment = cases[0]
        .request
        .clone()
        .env(PROCESS_CONTRACT_REMOVE, "unexpected");
    assert_eq!(
        mock.output_with_input(&wrong_environment, &cases[0].input)
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::InvalidInput
    );
}

#[test]
fn process_runner_contract_holds_for_mock_and_os_adapter() {
    // Pure in-memory mock substitute.
    let mock = MockProcessRunner::new();
    mock.script_ok(
        "/mock/ok",
        ProcessOutput {
            success: true,
            code: Some(0),
            stdout: b"ok".to_vec(),
            stderr: Vec::new(),
        },
    );
    mock.script_ok(
        "/mock/fail",
        ProcessOutput {
            success: false,
            code: Some(7),
            stdout: Vec::new(),
            stderr: Vec::new(),
        },
    );
    assert_process_runner_contract(
        &mock,
        &ProcessRequest::new("/mock/ok"),
        &ProcessRequest::new("/mock/fail"),
    );

    // Real OsProcessRunner adapter satisfies the identical contract.
    let (os_ok, os_fail) = if cfg!(windows) {
        (
            ProcessRequest::new("cmd").arg("/C").arg("echo ok"),
            ProcessRequest::new("cmd").arg("/C").arg("exit /B 7"),
        )
    } else {
        (
            ProcessRequest::new("/bin/sh").arg("-c").arg("printf ok"),
            ProcessRequest::new("/bin/sh").arg("-c").arg("exit 7"),
        )
    };
    assert_process_runner_contract(&OsProcessRunner, &os_ok, &os_fail);

    // Exercise both vlie-sync-core ProcessRunner consumers (login shell & JDK probe)
    // through MockProcessRunner with zero spawned processes.
    let sync_runner = MockProcessRunner::new();
    sync_runner.script_ok(
        "/bin/sh",
        ProcessOutput {
            success: true,
            code: Some(0),
            stdout: b"__VLIE_ENVIRONMENT__\0JAVA_HOME=/mock/jdk\0__VLIE_ENVIRONMENT_END__\0"
                .to_vec(),
            stderr: Vec::new(),
        },
    );
    let env: vlie_sync_core::SyncEnvironment = [("SHELL", "/bin/sh")].into_iter().collect();
    if !cfg!(windows) {
        let vars = env
            .login_shell_variables_with(Path::new("/virtual/project"), &sync_runner)
            .unwrap();
        assert_eq!(vars, vec![("JAVA_HOME".into(), "/mock/jdk".into())]);
    }

    let dir = tempfile::tempdir().unwrap();
    let fake_jdk = dir.path().join("fake-jdk");
    std::fs::create_dir_all(fake_jdk.join("bin")).unwrap();
    std::fs::write(fake_jdk.join("bin").join("javac"), "").unwrap();
    let jdk_runner = MockProcessRunner::new();
    jdk_runner.script_ok(
        "/mock/bin/java",
        ProcessOutput {
            success: true,
            code: Some(0),
            stdout: Vec::new(),
            stderr: format!(
                "Property settings:\n    java.home = {}\n",
                fake_jdk.display()
            )
            .into_bytes(),
        },
    );
    let options = vlie_sync_core::SyncOptions::new(dir.path().to_path_buf());
    let found = vlie_sync_core::jdk::reported_jdk_with(
        dir.path(),
        Path::new("/mock/bin/java"),
        None,
        vlie_sync_core::BuildTool::Gradle,
        &options,
        &jdk_runner,
    )
    .unwrap();
    assert_eq!(
        found.as_deref(),
        Some(fake_jdk.canonicalize().unwrap().as_path())
    );
}

/// Shared contract for [`Clock`]: returns a post-2017 Unix timestamp that never
/// moves backwards across consecutive reads.
fn assert_clock_contract(clock: &dyn Clock) {
    let first = clock.now_unix_secs().expect("unix timestamp");
    assert!(first > 1_500_000_000);
    let second = clock.now_unix_secs().expect("unix timestamp");
    assert!(second >= first);
}

#[test]
fn clock_contract_holds_for_fake_and_system_clock() {
    let fake = FakeClock::new(1_700_000_000);
    assert_clock_contract(&fake);
    fake.advance(42);
    assert_eq!(fake.now_unix_secs(), Some(1_700_000_042));

    assert_clock_contract(&SystemClock);
}

/// Shared contract for [`ReleaseTransport`]: returns the payload bytes served
/// at `url` when the body fits within `max_bytes`.
fn assert_release_transport_contract(
    transport: &dyn ReleaseTransport,
    url: &str,
    expected_body: &[u8],
) {
    let body = transport
        .get_bytes(url, 64 * 1024)
        .expect("release payload bytes");
    assert_eq!(body, expected_body);
}

#[test]
fn release_transport_contract_holds_for_mock_and_ureq_adapter() {
    let payload = br#"[{"tag_name":"v2.0.0","draft":false,"prerelease":false}]"#.to_vec();

    // Pure in-memory mock substitute.
    let mock = MockReleaseTransport::new(Some(payload.clone()));
    assert_release_transport_contract(&mock, "https://example.invalid/releases", &payload);
    assert_eq!(mock.recorded_urls().len(), 1);

    // Deterministic release-check policy over mock transport + fake clock.
    let dir = tempfile::tempdir().unwrap();
    let policy_transport = MockReleaseTransport::new(Some(payload.clone()));
    let clock = FakeClock::new(100_000);
    let current = Version::parse("1.0.0").unwrap();
    let mut delivered = Vec::new();
    check_with(
        dir.path(),
        &policy_transport,
        &clock,
        &current,
        Path::new("/opt/vlie/vlied"),
        |msg| {
            delivered.push(msg);
            true
        },
    );
    assert_eq!(delivered.len(), 1);
    assert!(delivered[0].contains("2.0.0"));
    assert_eq!(policy_transport.recorded_urls().len(), 1);
    // Within one day, no second lookup or duplicate notice occurs.
    clock.advance(60);
    check_with(
        dir.path(),
        &policy_transport,
        &clock,
        &current,
        Path::new("/opt/vlie/vlied"),
        |_| panic!("duplicate notice within same day"),
    );
    assert_eq!(policy_transport.recorded_urls().len(), 1);

    // Real UreqReleaseTransport adapter talking to a local loopback listener.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback listener");
    let addr = listener.local_addr().expect("listener address");
    let server_payload = payload.clone();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept client");
        let mut req_buf = [0u8; 1024];
        let _ = stream.read(&mut req_buf);
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            server_payload.len()
        );
        stream.write_all(header.as_bytes()).expect("write header");
        stream.write_all(&server_payload).expect("write body");
        stream.flush().expect("flush response");
    });
    let url = format!("http://{addr}/releases");
    let real_transport = UreqReleaseTransport::with_proxy(None);
    assert_release_transport_contract(&real_transport, &url, &payload);
    server.join().expect("server thread finished");
}

fn assert_path_probe_contract(root: &Path, probe: &dyn PathProbe) {
    let mut opts = JavacOptions::parse(&["-cp".into(), "present:absent".into()]);
    opts.find_missing_path_elements_with(root, probe);
    assert_eq!(opts.missing_path_elements, vec![Path::new("absent")]);
    let present = root.join("present");
    let link = root.join("link");
    let absent = root.join("absent");
    assert!(probe.exists(&present));
    assert!(probe.exists(&link));
    assert!(!probe.exists(&absent));
    assert_eq!(
        probe.canonicalize(&link).expect("canonicalize link"),
        probe.canonicalize(&present).expect("canonicalize present")
    );
    assert!(probe.canonicalize(&absent).is_err());
}

#[test]
fn path_probe_contract_holds_for_mock_and_os_adapter() {
    let mock = MockPathProbe::new();
    mock.add_existing("/work/present");
    mock.add_canonical("/work/link", "/work/present");
    assert_path_probe_contract(Path::new("/work"), &mock);

    let dir = tempfile::tempdir().unwrap();
    let present = dir.path().join("present");
    std::fs::create_dir(&present).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&present, dir.path().join("link")).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_dir(&present, dir.path().join("link")).unwrap();
    assert_path_probe_contract(dir.path(), &OsPathProbe);
}

/// Shared contract for [`CostLedger`]: unknown keys recall as `None`, recorded
/// durations round-trip by key, and later writes overwrite earlier durations.
fn assert_cost_ledger_contract(ledger: &dyn CostLedger) {
    let k1 = CostKey::File(ContentHash::of("A.java"));
    let k2 = CostKey::Body(ContentHash::of("m()"));
    assert_eq!(ledger.recall(&[k1, k2]), vec![None, None]);

    ledger.record(&[(k1, Duration::from_millis(12))]);
    assert_eq!(
        ledger.recall(&[k1, k2]),
        vec![Some(Duration::from_millis(12)), None]
    );

    ledger.record(&[
        (k1, Duration::from_millis(34)),
        (k2, Duration::from_millis(5)),
    ]);
    assert_eq!(
        ledger.recall(&[k1, k2]),
        vec![
            Some(Duration::from_millis(34)),
            Some(Duration::from_millis(5)),
        ]
    );
}

#[test]
fn cost_ledger_contract_holds_for_mock_and_store_costs() {
    let mock = MemoryCostLedger::new();
    assert_cost_ledger_contract(&mock);
    assert_eq!(mock.len(), 2);

    // Real LMDB StoreCosts adapter satisfies the identical CostLedger contract.
    let dir = tempfile::tempdir().unwrap();
    let store = vlie_store::Store::shared(dir.path()).unwrap();
    let real = vlied_check::StoreCosts::new(store).unwrap();
    assert_cost_ledger_contract(&real);
}

fn assert_library_source_reader_contract(
    archive_path: &Path,
    missing_path: &Path,
    reader: &dyn vlie_ide_declaration_rendering::library::LibrarySourceReader,
) {
    use vlie_ide_declaration_rendering::library::Sources;

    assert!(reader.archive_exists(archive_path));
    assert!(!reader.archive_exists(missing_path));
    assert!(reader.open_archive(missing_path).is_none());

    let mut archive = reader.open_archive(archive_path).expect("open archive");
    assert_eq!(archive.len(), 1);
    let idx = archive
        .index_for_name("demo/Box.java")
        .expect("demo/Box.java index");
    assert!(archive.index_for_name("demo/Absent.java").is_none());
    assert_eq!(
        archive.name_for_index(idx).as_deref(),
        Some("demo/Box.java")
    );
    assert_eq!(
        archive.read_index(idx).as_deref(),
        Some("package demo; class Box {}")
    );

    assert!(Sources::open_with(missing_path, reader).is_none());
    let mut sources = Sources::open_with(archive_path, reader).expect("open Sources");
    assert_eq!(sources.len(), 1);
    let box_src = sources.read(idx).expect("read entry via Sources");
    assert_eq!(box_src.text().as_ref(), "package demo; class Box {}");
}

#[test]
fn library_source_reader_contract_holds_for_mock_and_zip_adapter() {
    use vlie_ide_declaration_rendering::library::ZipLibrarySourceReader;
    use vlie_test_mocks::MemoryLibrarySourceReader;

    let mock = MemoryLibrarySourceReader::new();
    let mock_jar = Path::new("/virtual/demo-sources.jar");
    mock.insert_entry(mock_jar, "demo/Box.java", "package demo; class Box {}");
    assert_library_source_reader_contract(mock_jar, Path::new("/virtual/missing.jar"), &mock);

    // Real ZipLibrarySourceReader adapter passes the identical contract.
    let dir = tempfile::tempdir().unwrap();
    let jar_path = dir.path().join("demo-sources.jar");
    {
        let file = std::fs::File::create(&jar_path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        zip.start_file("demo/Box.java", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"package demo; class Box {}").unwrap();
        zip.finish().unwrap();
    }
    assert_library_source_reader_contract(
        &jar_path,
        &dir.path().join("missing.jar"),
        &ZipLibrarySourceReader,
    );
}

/// Shared contract for [`vlie_mcp::EvalHost`] verified through the production
/// [`vlie_mcp::serve`] JSON-RPC protocol loop without test-only accessors.
fn assert_eval_host_contract(host: &dyn vlie_mcp::EvalHost, root: &Path) {
    assert!(!host.api_reference().is_empty());
    let _ = host.scripts(root);
    host.script_output("hello\n");

    const MODERN: &str = "2026-07-28";
    let make_req = |id: u32, method: &str, mut params: Value| {
        params["_meta"]["io.modelcontextprotocol/protocolVersion"] = json!(MODERN);
        params["_meta"]["io.modelcontextprotocol/clientCapabilities"] = json!({});
        json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
    };
    let requests = [
        make_req(1, "server/discover", json!({})),
        make_req(2, "resources/read", json!({"uri": "vlie://api"})),
        make_req(
            3,
            "tools/call",
            json!({
                "name": "vlie_eval",
                "arguments": {
                    "script": "1 + 1",
                    "no_sync": true
                }
            }),
        ),
    ];
    let wire_in: String = requests.iter().map(|m| format!("{m}\n")).collect();
    let (in_tx, in_rx) = std::sync::mpsc::channel::<Vec<u8>>();
    let (out_tx, out_rx) = std::sync::mpsc::channel::<Value>();
    in_tx.send(wire_in.into_bytes()).unwrap();

    struct ChannelReader {
        rx: std::sync::mpsc::Receiver<Vec<u8>>,
        cur: Cursor<Vec<u8>>,
    }
    impl std::io::Read for ChannelReader {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.cur.read(buf)?;
            if n > 0 {
                return Ok(n);
            }
            let Ok(next) = self.rx.recv() else {
                return Ok(0);
            };
            self.cur = Cursor::new(next);
            self.cur.read(buf)
        }
    }
    struct ChannelWriter {
        tx: std::sync::mpsc::Sender<Value>,
        buf: Vec<u8>,
    }
    impl std::io::Write for ChannelWriter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.buf.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            if let Some(line) = self.buf.strip_suffix(b"\n") {
                let frame: Value = serde_json::from_slice(line).expect("JSON reply");
                self.buf.clear();
                self.tx
                    .send(frame)
                    .map_err(|_| std::io::ErrorKind::BrokenPipe.into())
            } else {
                Ok(())
            }
        }
    }

    let replies = std::thread::scope(|scope| {
        let server = scope.spawn(move || {
            let reader = ChannelReader {
                rx: in_rx,
                cur: Cursor::new(Vec::new()),
            };
            let writer = ChannelWriter {
                tx: out_tx,
                buf: Vec::new(),
            };
            vlie_mcp::serve(
                std::io::BufReader::new(reader),
                writer,
                host,
                root,
                "0.0.0-test",
            )
            .expect("serve MCP session");
        });
        let mut collected = Vec::with_capacity(3);
        for _ in 0..3 {
            collected.push(
                out_rx
                    .recv_timeout(Duration::from_secs(10))
                    .expect("expected 3 JSON-RPC replies"),
            );
        }
        drop(in_tx);
        server.join().expect("MCP server thread finished");
        collected
    });
    assert_eq!(replies.len(), 3, "replies: {replies:?}");

    let api_reply = replies.iter().find(|r| r["id"] == 2).expect("api reply");
    assert_eq!(
        api_reply["result"]["contents"][0]["text"].as_str(),
        Some(host.api_reference())
    );

    let eval_reply = replies.iter().find(|r| r["id"] == 3).expect("eval reply");
    assert!(
        eval_reply.get("error").is_none(),
        "unexpected JSON-RPC error: {eval_reply}"
    );
    assert_ne!(
        eval_reply["result"]["isError"],
        json!(true),
        "unexpected tool error: {eval_reply}"
    );
    let reply_text = eval_reply["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default();
    assert!(
        reply_text.contains('2'),
        "expected eval reply to contain `2`, got: {eval_reply}"
    );
}

#[test]
fn eval_host_contract_holds_for_mock_and_daemon_script_host() {
    use vlie_mcp::{EvalItem, EvalOutcome, PackagedScript};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();

    // Pure in-memory mock substitute.
    let mock = MockEvalHost::new(
        "vlie api ref",
        Ok(EvalOutcome::success(vec![EvalItem::Result("2\n".into())])),
    );
    mock.add_script(PackagedScript {
        name: "lint".into(),
        description: "Run lints".into(),
        arguments: json!({}),
    });
    assert_eval_host_contract(&mock, &root);
    assert_eq!(mock.recorded_outputs(), vec!["hello\n".to_owned()]);
    assert_eq!(mock.recorded_evals().len(), 1);

    // Construct the real workspace before exchanging protocol frames. The
    // port contract measures delivery of an evaluation on an opened workspace;
    // first-time classpath discovery belongs to workspace setup.
    let workspace = Mutex::new(
        vlied_script_commands::script::ScriptWorkspace::open(
            &root,
            None,
            &[],
            &std::sync::atomic::AtomicBool::new(false),
            |_| {},
        )
        .expect("open the script workspace"),
    );
    let captured_prints = Arc::new(Mutex::new(Vec::<String>::new()));
    let prints_clone = Arc::clone(&captured_prints);
    let real_host = vlied::mcp::ScriptHost::new(
        |script, options, cancelled| {
            assert_eq!(options.root, root);
            let output = workspace.lock().run(
                script,
                vlie_script::Arguments::Json(&options.args),
                options.max_steps,
                vlie_script::Attached::Diagnostics,
                cancelled,
            );
            Ok(vlied::mcp::Answer {
                output,
                unsaved: Vec::new(),
            })
        },
        move |text| prints_clone.lock().push(text.to_owned()),
    );
    assert_eval_host_contract(&real_host, &root);
    assert_eq!(*captured_prints.lock(), vec!["hello\n".to_owned()]);
}

/// The diagnostic port selects source files, orders its source findings by
/// path, and changes only the offered actions when the caller omits fixes.
fn assert_script_analysis_selection_contract(
    host: &dyn vlie_script::Analysis,
    db: &vlie_salsa::VlieDatabase,
    uses: vlie_core::FileId,
    other: vlie_core::FileId,
) {
    use vlie_script::CodeActionMode;
    fn selected(records: Vec<Value>) -> Vec<Value> {
        records
            .into_iter()
            .filter(|record| {
                record["file"]
                    .as_str()
                    .is_some_and(|path| path.ends_with("Use.java") || path.ends_with("Other.java"))
            })
            .collect()
    }
    let diagnostics =
        |files: &[vlie_core::FileId], mode| selected(host.diagnostics(db, files, mode).unwrap());
    assert!(diagnostics(&[], CodeActionMode::Include).is_empty());
    let with = diagnostics(&[uses], CodeActionMode::Include);
    assert!(!with.is_empty());
    assert!(
        with.iter()
            .all(|finding| finding["file"].as_str().unwrap().ends_with("Use.java"))
    );
    assert!(with.iter().any(|finding| {
        finding["codeActions"]
            .as_array()
            .is_some_and(|fixes| fixes.iter().any(|fix| fix["id"] == "add-import:p.Single"))
    }));
    let omitted = diagnostics(&[uses], CodeActionMode::Omit);
    let expected: Vec<_> = with
        .iter()
        .map(|finding| {
            let mut finding = finding.clone();
            finding["codeActions"] = json!([]);
            finding
        })
        .collect();
    assert_eq!(omitted, expected);
    let other_only = diagnostics(&[other], CodeActionMode::Include);
    assert!(!other_only.is_empty());
    assert!(
        other_only
            .iter()
            .all(|finding| finding["file"].as_str().unwrap().ends_with("Other.java"))
    );
    let both = diagnostics(&[uses, other], CodeActionMode::Include);
    assert_eq!(both, [other_only, with].concat());
}

#[test]
fn script_analysis_selection_contract_holds_for_memory_and_check_adapter() {
    use vlie_script::{Analysis, CodeActionMode};
    use vlie_test_mocks::MemoryScriptAnalysis;
    use vlied_script_commands::script::{ScriptWorkspace, analysis::CheckAnalysis};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for (path, text) in [
        ("src/p/Single.java", "package p; public class Single {}\n"),
        ("src/q/Use.java", "package q; class Use { Single field; }\n"),
        (
            "src/q/Other.java",
            "package q; class Other { int field = true; }\n",
        ),
    ] {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    std::fs::create_dir(root.join(".vlie")).unwrap();
    let model = json!({
        "version":3, "model_features":vlie_sync_core::MODEL_FEATURES,
        "build_files":{}, "module_edges_complete":true,
        "modules":[{"id":"app", "path":".", "source_roots":[{"path":"src","kind":"source","language":"java"}],
            "compilations":[{"name":"main","target_platform":"jvm","source_roots":["src"],"scopes":["main"],"classpath":[]}]}]
    });
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    let workspace = ScriptWorkspace::open(
        &root,
        None,
        &[],
        &std::sync::atomic::AtomicBool::new(false),
        |_| {},
    )
    .expect("open analysis contract workspace");
    let rev = workspace.revision();
    let uses = rev.vfs.lookup(&root.join("src/q/Use.java")).unwrap();
    let other = rev.vfs.lookup(&root.join("src/q/Other.java")).unwrap();
    let real = CheckAnalysis::staged(
        workspace.check_settings().clone(),
        rev.vfs,
        rev.layout,
        rev.config,
    );
    let mut records = Vec::new();
    for (file, name) in [(uses, "Use.java"), (other, "Other.java")] {
        let findings = real
            .diagnostics(&rev.db, &[file], CodeActionMode::Include)
            .unwrap();
        assert!(
            findings.iter().any(|record| record["file"]
                .as_str()
                .is_some_and(|path| path.ends_with(name))),
            "fixture for {name}: {findings:?}"
        );
        records.extend(
            findings
                .into_iter()
                .filter(|record| {
                    record["file"]
                        .as_str()
                        .is_some_and(|path| path.ends_with(name))
                })
                .map(|record| (Some(file), record)),
        );
    }
    let mock = MemoryScriptAnalysis::seeded(records);
    assert_script_analysis_selection_contract(&mock, &rev.db, uses, other);
    assert_script_analysis_selection_contract(&real, &rev.db, uses, other);
}

#[test]
fn memory_script_analysis_preserves_workspace_findings_and_refuses_cancelled_reads() {
    use vlie_core::FileId;
    use vlie_script::{Analysis, CodeActionMode};
    use vlie_test_mocks::{MemoryScriptAnalysis, TestDb};

    let mut db = TestDb::new();
    let (_, file) = db.add_java("class A {}");
    db.seal_workspace();
    let early = json!({"file":"A.java","range":{"start":{"line":0,"character":1}},"codeActions":[{"id":"early"}]});
    let later = json!({"file":"A.java","range":{"start":{"line":0,"character":5}},"codeActions":[{"id":"later"}]});
    let global = json!({"message":"workspace","codeActions":[]});
    let invalid = json!({"file":"Gone.java","codeActions":[]});
    let mock = MemoryScriptAnalysis::seeded([
        (Some(file), later.clone()),
        (None, global.clone()),
        (Some(FileId::new(99)), invalid),
        (Some(file), early.clone()),
    ]);
    assert_eq!(
        mock.diagnostics(
            db.db(),
            &[file, file, FileId::new(99)],
            CodeActionMode::Include
        ),
        Some(vec![early.clone(), later.clone(), global.clone()])
    );
    assert_eq!(
        mock.diagnostics(db.db(), &[], CodeActionMode::Include),
        Some(vec![global.clone()])
    );
    let mut early = early;
    early["codeActions"] = json!([]);
    let mut later = later;
    later["codeActions"] = json!([]);
    assert_eq!(
        mock.diagnostics(db.db(), &[file], CodeActionMode::Omit),
        Some(vec![early, later, global])
    );
    let cancellation = Arc::new(vlie_salsa::CallCancellation::default());
    let mut snapshot = db.db().clone();
    snapshot.set_call(Some(cancellation.clone()));
    cancellation.cancel();
    assert_eq!(
        mock.diagnostics(&snapshot, &[file], CodeActionMode::Include),
        None
    );
}

#[test]
fn inference_walk_contract_holds_for_mock_and_real_worklist() {
    use vlie_hir_queries::Expr;
    use vlie_inference_bodies::worklist_walk::WorklistWalk;
    use vlie_inference_context::{ExprWalk, InferenceContext};
    use vlie_inference_flow_facts::{NarrowTarget, Narrowing};
    use vlie_name_resolution::ResolvedName;
    use vlie_test_mocks::{InferenceWalk, TestDb, inference::context};
    use vlie_type_model::{InferTy, PrimitiveType};

    fn assert_contract<'db, W: ExprWalk<'db>>(ctx: &mut InferenceContext<'db>) {
        let condition = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| {
                matches!(
                    expr,
                    Expr::BinaryOp {
                        op: vlie_hir_queries::BinaryOp::Ne,
                        ..
                    }
                )
                .then_some(id)
            })
            .unwrap();
        let (call, arg) = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| match expr {
                Expr::Call {
                    method_name, args, ..
                } if method_name == "selected" => Some((id, args[0])),
                _ => None,
            })
            .unwrap();
        let int = ctx.value_type(PrimitiveType::Int);
        ctx.in_progress.record_expr(arg, InferTy::Resolved(int));
        assert_eq!(W::infer_expr(ctx, arg), InferTy::Resolved(int));
        W::post_call_args(ctx, call);
        assert_eq!(ctx.expr_ty(call), InferTy::Resolved(int));

        let binding = ctx
            .bwsm
            .body
            .bindings
            .iter()
            .find_map(|(id, binding)| (binding.name == "x").then_some(id))
            .unwrap();
        let (yes, no) = W::narrowings_of(ctx, condition);
        assert_eq!(
            yes.as_slice(),
            &[(NarrowTarget::Local(binding), Narrowing::NotNull)]
        );
        assert_eq!(
            no.as_slice(),
            &[(NarrowTarget::Local(binding), Narrowing::Null)]
        );

        let owner =
            vlie_declaration_index::workspace_type_index(ctx.db).lookup("", "Properties")[0];
        let property = ResolvedName::Member {
            owner,
            member_index: 0,
        };
        assert_eq!(
            W::most_specific_extension_property(ctx, &[], None, int),
            None
        );
        assert_eq!(
            W::most_specific_extension_property(ctx, std::slice::from_ref(&property), None, int),
            Some(property)
        );
    }

    let (mut fixture, source) = TestDb::single_kotlin(
        "fun f(x: String?): Int { if (x != null) selected(17); return 1 }\n\
         fun selected(n: Int): Int = n\n\
         class Properties { val Int.mark: Int get() = 1 }",
    );
    fixture.seal_workspace();
    let mut real = context(fixture.db(), source, 0);
    assert_contract::<WorklistWalk>(&mut real);

    let mut mock = context(fixture.db(), source, 0);
    InferenceWalk::with_post_call_args(
        |ctx, call| {
            let int = ctx.value_type(PrimitiveType::Int);
            ctx.in_progress.record_expr(call, InferTy::Resolved(int));
        },
        || {
            InferenceWalk::with_narrowings_of(
                |ctx, _| {
                    let binding = ctx
                        .bwsm
                        .body
                        .bindings
                        .iter()
                        .find_map(|(id, binding)| (binding.name == "x").then_some(id))
                        .unwrap();
                    (
                        [(NarrowTarget::Local(binding), Narrowing::NotNull)]
                            .into_iter()
                            .collect(),
                        [(NarrowTarget::Local(binding), Narrowing::Null)]
                            .into_iter()
                            .collect(),
                    )
                },
                || assert_contract::<InferenceWalk>(&mut mock),
            );
        },
    );
}

#[test]
fn class_archive_reader_contract_holds_for_mock_and_zip_adapter() {
    use vlie_class_file::class_references::top_level_class_key;
    use vlie_declaration_index::{ClassViewKey, classpath_type_id, type_decl_in};
    use vlie_library_index::{
        jar_callable_index, jar_class_index, jar_class_references, jar_symbol_index,
        lookup_class_stub,
    };
    use vlie_salsa::{ClasspathInput, InternedPath, JarEntry, VlieDatabase};
    use vlie_test_mocks::{MemoryClassArchive, TestDb};

    let class_bytes = MemoryClassArchive::minimal_signed_class_bytes(
        "p/BinaryDemo",
        "<T:Ljava/lang/Number;>Ljava/lang/Object;",
    );
    let extra_bytes =
        MemoryClassArchive::minimal_signed_class_bytes("p/SecondDemo", "Ljava/lang/Object;");

    let write_zip = |path: &Path, entries: &[(&str, &[u8])]| {
        let file = std::fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for &(name, bytes) in entries {
            zip.start_file(name, opts).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
    };

    let assert_loaded = |db: &VlieDatabase, sf: vlie_salsa::SourceFile, entry: &JarEntry| {
        let view = ClassViewKey::of_file(db, sf.file_id(db));
        let tid = classpath_type_id(db, "p", "BinaryDemo").expect("BinaryDemo on classpath");
        let decl = type_decl_in(db, view, tid);
        let params = decl.type_params(db);
        assert_eq!(params.len(), 1);
        assert_eq!(params[0].name.as_str(), "T");
        assert!(classpath_type_id(db, "p", "Absent").is_none());

        let jar = entry.jar_id(db);
        assert!(jar_class_index(db, jar).contains("p.BinaryDemo"));
        let stub = lookup_class_stub(
            db,
            jar,
            InternedPath::new(db, smol_str::SmolStr::new_static("p/BinaryDemo.class")),
        )
        .expect("BinaryDemo stub");
        assert_eq!(stub.fqn.as_str(), "p.BinaryDemo");
        assert!(
            lookup_class_stub(
                db,
                jar,
                InternedPath::new(db, smol_str::SmolStr::new_static("p/Absent.class")),
            )
            .is_none()
        );

        let symbols = jar_symbol_index(db, jar);
        assert!(
            symbols
                .entries()
                .iter()
                .any(|e| e.qualified_name().as_str() == "p.BinaryDemo"),
            "symbol index must list BinaryDemo"
        );
        assert!(
            jar_callable_index(db, jar).is_none(),
            "pure Java archive has no Kotlin metadata"
        );

        let refs = jar_class_references(db, jar);
        assert!(refs.may_name(top_level_class_key("java/lang/Object")));
        assert!(!refs.may_name(top_level_class_key("unrelated/NeverNamed")));
    };

    // 1. In-memory ClassArchiveReader substitute.
    let archive = Arc::new(MemoryClassArchive::new());
    let virtual_jar = "/virtual/demo.jar";
    archive.add_class(virtual_jar, "p/BinaryDemo", class_bytes.clone());
    let entry = archive.jar_entry(virtual_jar);
    let (mut mock_fixture, mock_sf) = TestDb::single_java("class Use {}");
    mock_fixture
        .db_mut()
        .set_class_archive_reader(Some(Arc::clone(&archive) as _));
    let mock_cp = ClasspathInput::new(mock_fixture.db(), vec![entry.clone()].into());
    mock_fixture.db_mut().set_classpath(mock_cp);
    mock_fixture.seal_workspace();
    assert_loaded(mock_fixture.db(), mock_sf, &entry);

    // 2. Real disk ZIP adapter satisfies the identical contract across all 4 archive queries.
    let dir = tempfile::tempdir().unwrap();
    let jar_path = dir.path().join("demo.jar");
    write_zip(&jar_path, &[("p/BinaryDemo.class", &class_bytes)]);
    let hash = *vlie_runtime::hash_archive(&jar_path).unwrap().as_bytes();
    let real_entry = JarEntry::new(jar_path.clone(), hash);
    let (mut real_fixture, real_sf) = TestDb::single_java("class Use {}");
    let real_cp = ClasspathInput::new(real_fixture.db(), vec![real_entry.clone()].into());
    real_fixture.db_mut().set_classpath(real_cp);
    real_fixture.seal_workspace();
    assert_loaded(real_fixture.db(), real_sf, &real_entry);

    // 3. Stale-hash rejection (REQ-3108): updating an archive after its JarEntry was hashed
    //    marks jar_class_references open (Replaced) on both mock and real ZIP adapters, and
    //    never leaks new bytes through the old hash.
    archive.add_class(virtual_jar, "p/SecondDemo", extra_bytes.clone());
    let new_mock_entry = archive.jar_entry(virtual_jar);
    assert_ne!(entry.hash, new_mock_entry.hash);
    // Warm mock_fixture still holds old revision until a reader or classpath change; verify on
    // a fresh database carrying the stale entry against the mutated reader.
    let (mut stale_mock, _) = TestDb::single_java("class Use {}");
    stale_mock
        .db_mut()
        .set_class_archive_reader(Some(Arc::clone(&archive) as _));
    let stale_mock_jar = entry.jar_id(stale_mock.db());
    assert!(jar_class_index(stale_mock.db(), stale_mock_jar).is_empty());
    assert!(
        lookup_class_stub(
            stale_mock.db(),
            stale_mock_jar,
            InternedPath::new(
                stale_mock.db(),
                smol_str::SmolStr::new_static("p/SecondDemo.class"),
            ),
        )
        .is_none()
    );
    assert!(
        jar_class_references(stale_mock.db(), stale_mock_jar)
            .may_name(top_level_class_key("unrelated/NeverNamed")),
        "stale-hash mock archive marks references open (IndexState::Replaced)"
    );
    let fresh_mock_jar = new_mock_entry.jar_id(stale_mock.db());
    assert!(jar_class_index(stale_mock.db(), fresh_mock_jar).contains("p.SecondDemo"));

    // Overwrite the real ZIP on disk and query with the stale JarEntry hash.
    write_zip(
        &jar_path,
        &[
            ("p/BinaryDemo.class", &class_bytes),
            ("p/SecondDemo.class", &extra_bytes),
        ],
    );
    let (stale_real, _) = TestDb::single_java("class Use {}");
    let stale_real_jar = real_entry.jar_id(stale_real.db());
    assert!(
        jar_class_references(stale_real.db(), stale_real_jar)
            .may_name(top_level_class_key("unrelated/NeverNamed")),
        "replaced real ZIP marks references open (IndexState::Replaced)"
    );
    let new_real_hash = *vlie_runtime::hash_archive(&jar_path).unwrap().as_bytes();
    let new_real_entry = JarEntry::new(jar_path, new_real_hash);
    let fresh_real_jar = new_real_entry.jar_id(stale_real.db());
    assert!(jar_class_index(stale_real.db(), fresh_real_jar).contains("p.SecondDemo"));
}

#[test]
fn class_archive_reader_invalidates_warm_queries_handles_fallback_and_survives_rebuild() {
    use vlie_class_file::class_references::top_level_class_key;
    use vlie_library_index::{
        jar_class_index, jar_class_references, jar_symbol_index, lookup_class_stub,
    };
    use vlie_salsa::{ClasspathInput, InternedPath, JarEntry, VlieDatabase};
    use vlie_test_mocks::{MemoryClassArchive, TestDb};

    let v1_bytes = MemoryClassArchive::minimal_signed_class_bytes("p/One", "Ljava/lang/Object;");
    let v2_bytes = MemoryClassArchive::minimal_signed_class_bytes("p/Two", "Ljava/lang/Object;");
    let disk_only_bytes =
        MemoryClassArchive::minimal_signed_class_bytes("p/DiskOnly", "Ljava/lang/Object;");
    let shadowed_disk_bytes =
        MemoryClassArchive::minimal_signed_class_bytes("p/ShadowedOnDisk", "Ljava/lang/Object;");

    let dir = tempfile::tempdir().unwrap();
    let write_zip = |path: &Path, name: &str, bytes: &[u8]| {
        let file = std::fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        zip.start_file(name, opts).unwrap();
        zip.write_all(bytes).unwrap();
        zip.finish().unwrap();
    };
    let unhandled_zip = dir.path().join("unhandled.jar");
    write_zip(&unhandled_zip, "p/DiskOnly.class", &disk_only_bytes);
    let unhandled_hash = *vlie_runtime::hash_archive(&unhandled_zip)
        .unwrap()
        .as_bytes();
    let unhandled_entry = JarEntry::new(unhandled_zip, unhandled_hash);

    // Put a real ZIP at `managed_path` containing `p/ShadowedOnDisk.class`, while the in-memory
    // reader owns `managed_path` with `p/One.class` only: absent entries must NOT leak to disk.
    let managed_path = dir.path().join("managed.jar");
    write_zip(
        &managed_path,
        "p/ShadowedOnDisk.class",
        &shadowed_disk_bytes,
    );

    let reader_a = Arc::new(MemoryClassArchive::new());
    reader_a.add_class(&managed_path, "p/One", v1_bytes);
    let entry_a = reader_a.jar_entry(&managed_path);

    let reader_b = Arc::new(MemoryClassArchive::new());
    reader_b.add_class(&managed_path, "p/Two", v2_bytes);
    let entry_b = reader_b.jar_entry(&managed_path);

    // Start with NO reader installed and warm all queries on `entry_a`.
    let (mut fixture, _) = TestDb::single_java("class Use {}");
    let cp = ClasspathInput::new(
        fixture.db(),
        vec![entry_a.clone(), unhandled_entry.clone()].into(),
    );
    fixture.db_mut().set_classpath(cp);
    fixture.seal_workspace();

    // Before reader install, `managed_path` reads the real ZIP (hash mismatch -> Replaced,
    // still doesn't hold p.One).
    {
        let jar_a = entry_a.jar_id(fixture.db());
        let one_path =
            InternedPath::new(fixture.db(), smol_str::SmolStr::new_static("p/One.class"));
        assert!(!jar_class_index(fixture.db(), jar_a).contains("p.One"));
        assert!(lookup_class_stub(fixture.db(), jar_a, one_path).is_none());
    }

    // 1. Install `reader_a`: warm queries invalidate and now serve `p.One` without leaking
    //    `p.ShadowedOnDisk` from disk, while `unhandled_entry` still reads `p.DiskOnly` from disk.
    fixture
        .db_mut()
        .set_class_archive_reader(Some(Arc::clone(&reader_a) as _));
    {
        let jar_a = entry_a.jar_id(fixture.db());
        let one_path =
            InternedPath::new(fixture.db(), smol_str::SmolStr::new_static("p/One.class"));
        let shadowed_path = InternedPath::new(
            fixture.db(),
            smol_str::SmolStr::new_static("p/ShadowedOnDisk.class"),
        );
        assert!(jar_class_index(fixture.db(), jar_a).contains("p.One"));
        assert_eq!(
            lookup_class_stub(fixture.db(), jar_a, one_path)
                .expect("p.One stub after reader install")
                .fqn
                .as_str(),
            "p.One"
        );
        assert!(
            lookup_class_stub(fixture.db(), jar_a, shadowed_path).is_none(),
            "handled archive Missing {{ replaced: false }} must never fall back to disk"
        );
        let unhandled_jar = unhandled_entry.jar_id(fixture.db());
        assert!(
            jar_class_index(fixture.db(), unhandled_jar).contains("p.DiskOnly"),
            "unhandled path falls back to real ZIP adapter"
        );
    }

    // 2. Database rebuild preserves both the reader and its Salsa identity token.
    let rebuilt = fixture.db().rebuild_into(VlieDatabase::new());
    assert_eq!(
        rebuilt.class_archive_reader_id(),
        fixture.db().class_archive_reader_id()
    );
    let rebuilt_jar = entry_a.jar_id(&rebuilt);
    assert!(jar_class_index(&rebuilt, rebuilt_jar).contains("p.One"));
    assert_eq!(
        lookup_class_stub(
            &rebuilt,
            rebuilt_jar,
            InternedPath::new(&rebuilt, smol_str::SmolStr::new_static("p/One.class")),
        )
        .expect("rebuilt stub")
        .fqn
        .as_str(),
        "p.One"
    );
    assert!(
        jar_symbol_index(&rebuilt, rebuilt_jar)
            .entries()
            .iter()
            .any(|e| e.qualified_name().as_str() == "p.One")
    );
    assert!(
        jar_class_references(&rebuilt, rebuilt_jar)
            .may_name(top_level_class_key("java/lang/Object"))
    );

    // 3. Replace `reader_a` with `reader_b`: warm queries on `entry_a` invalidate (stale hash)
    //    and queries on `entry_b` serve `p.Two`.
    fixture
        .db_mut()
        .set_class_archive_reader(Some(Arc::clone(&reader_b) as _));
    {
        let jar_a = entry_a.jar_id(fixture.db());
        let one_path =
            InternedPath::new(fixture.db(), smol_str::SmolStr::new_static("p/One.class"));
        assert!(jar_class_index(fixture.db(), jar_a).is_empty());
        assert!(lookup_class_stub(fixture.db(), jar_a, one_path).is_none());
        let jar_b = entry_b.jar_id(fixture.db());
        assert!(jar_class_index(fixture.db(), jar_b).contains("p.Two"));
    }

    // 4. Clear the reader (`None`): warm queries invalidate back to disk behavior.
    fixture.db_mut().set_class_archive_reader(None);
    {
        let jar_b = entry_b.jar_id(fixture.db());
        assert!(!jar_class_index(fixture.db(), jar_b).contains("p.Two"));
        assert!(
            lookup_class_stub(
                fixture.db(),
                jar_b,
                InternedPath::new(fixture.db(), smol_str::SmolStr::new_static("p/Two.class")),
            )
            .is_none()
        );
    }
}
