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
use vlie_config::{ConfigError, ConfigSource, FileConfigSource, USER_CONFIG_FILE_NAME, UserConfig};
use vlie_core::{ContentHash, OsProcessRunner, ProcessOutput, ProcessRequest, ProcessRunner};
use vlie_extension_abi::{
    Access, CallError, ClassDecl, ClassKind, ExtensionHost, Modality, PluginFailure, PluginOutput,
};
use vlie_release_check::{
    Clock, FileReleaseStateStore, ReleaseStateStore, ReleaseTransport, SystemClock,
    UreqReleaseTransport, check_with_store,
};
use vlie_runtime::OsPathProbe;
use vlie_salsa::{PersistedReader, TextLoad, TextLoader};
use vlie_store::{ExtentFile, StoreError, publish_extent};
use vlie_test_mocks::{
    FakeClock, MemoryConfigSource, MemoryCostLedger, MemoryExtentFile, MemoryPersistedReader,
    MemoryReleaseStateStore, MemoryTextLoader, MockEvalHost, MockExtensionHost, MockPathProbe,
    MockProcessRunner, MockReleaseTransport,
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
    let store = MemoryReleaseStateStore::default();
    let policy_transport = MockReleaseTransport::new(Some(payload.clone()));
    let clock = FakeClock::new(100_000);
    let current = Version::parse("1.0.0").unwrap();
    let mut delivered = Vec::new();
    check_with_store(
        &store,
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
    check_with_store(
        &store,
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
    let real_transport = UreqReleaseTransport::new(None);
    assert_release_transport_contract(&real_transport, &url, &payload);
    server.join().expect("server thread finished");
}

/// A configuration source reports UTF-8 bytes, missing files, and input
/// failures distinctly, so the real user loader makes the same decisions
/// with either implementation.
fn assert_config_source_contract(source: &dyn ConfigSource, root: &Path) {
    use std::io::ErrorKind;

    let dir = root.join("valid");
    let path = dir.join("vlie").join(USER_CONFIG_FILE_NAME);
    assert_eq!(
        source.read_to_string(&path).unwrap(),
        "release_check = false\n"
    );
    let config_at = |dir: &Path| {
        vlie_config::load_from(
            |name| (name == "XDG_CONFIG_HOME").then(|| dir.into()),
            source,
        )
    };
    assert_eq!(config_at(&dir).unwrap().release_check, Some(false));

    let absent = root.join("missing");
    let path = absent.join("vlie").join(USER_CONFIG_FILE_NAME);
    assert_eq!(
        source.read_to_string(&path).unwrap_err().kind(),
        ErrorKind::NotFound
    );
    assert_eq!(config_at(&absent).unwrap(), UserConfig::default());

    let invalid = root.join("invalid");
    let path = invalid.join("vlie").join(USER_CONFIG_FILE_NAME);
    assert_eq!(
        source.read_to_string(&path).unwrap_err().kind(),
        ErrorKind::InvalidData
    );
    assert!(
        matches!(config_at(&invalid), Err(ConfigError::Io { path: p, source })
        if p == path && source.kind() == ErrorKind::InvalidData)
    );

    let unreadable = root.join("unreadable");
    let path = unreadable.join("vlie").join(USER_CONFIG_FILE_NAME);
    assert_ne!(
        source.read_to_string(&path).unwrap_err().kind(),
        ErrorKind::NotFound
    );
    assert!(
        matches!(config_at(&unreadable), Err(ConfigError::Io { path: p, source })
        if p == path && source.kind() != ErrorKind::NotFound)
    );
}

#[test]
fn config_source_contract_holds_for_mock_and_disk_adapter() {
    let root = tempfile::tempdir().unwrap();
    let path = |name: &str| {
        root.path()
            .join(name)
            .join("vlie")
            .join(USER_CONFIG_FILE_NAME)
    };
    let mut memory = MemoryConfigSource::default();
    memory.insert(path("valid"), b"release_check = false\n");
    memory.insert(path("invalid"), &[0xff]);
    memory.refuse(path("unreadable"), std::io::ErrorKind::PermissionDenied);
    assert_config_source_contract(&memory, root.path());

    for (name, bytes) in [
        ("valid", &b"release_check = false\n"[..]),
        ("invalid", &[0xff]),
    ] {
        let file = path(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, bytes).unwrap();
    }
    std::fs::create_dir_all(path("unreadable")).unwrap();
    assert_config_source_contract(&FileConfigSource, root.path());
}

/// Both stores acquire an initially empty session, exclude competitors, and
/// publish complete replacements that persist across sessions. The release
/// policy must use the persisted attempt and notice on the next check.
fn assert_release_state_contract(store: &impl ReleaseStateStore) {
    store
        .with_lock(|state| {
            assert_eq!(state.read(), None);
            assert!(
                store
                    .with_lock(|_| panic!("a competing session ran"))
                    .is_none()
            );
            state.replace(b"old state").unwrap();
            assert_eq!(state.read().as_deref(), Some(&b"old state"[..]));
            state.replace(b"replacement").unwrap();
            assert_eq!(state.read().as_deref(), Some(&b"replacement"[..]));
        })
        .unwrap();
    store
        .with_lock(|state| {
            assert_eq!(state.read().as_deref(), Some(&b"replacement"[..]));
        })
        .unwrap();

    let transport = MockReleaseTransport::new(Some(
        br#"[{"tag_name":"v2.0.0","draft":false,"prerelease":false}]"#.to_vec(),
    ));
    let clock = FakeClock::new(100_000);
    let current = Version::parse("1.0.0").unwrap();
    let mut delivered = Vec::new();
    check_with_store(
        store,
        &transport,
        &clock,
        &current,
        Path::new("vlie"),
        |notice| {
            delivered.push(notice);
            true
        },
    )
    .unwrap();
    assert_eq!(delivered.len(), 1);
    assert!(delivered[0].contains("2.0.0"));
    clock.advance(60);
    check_with_store(
        store,
        &transport,
        &clock,
        &current,
        Path::new("vlie"),
        |_| panic!("duplicate notice within same day"),
    )
    .unwrap();
    assert_eq!(transport.recorded_urls().len(), 1);
}

#[test]
fn release_state_contract_holds_for_mock_and_disk_adapter() {
    assert_release_state_contract(&MemoryReleaseStateStore::default());
    let dir = tempfile::tempdir().unwrap();
    let store = FileReleaseStateStore::new(dir.path());
    assert_release_state_contract(&store);

    fn assert_unavailable_store(store: &impl ReleaseStateStore) {
        assert!(
            store
                .with_lock(|_| panic!("unavailable store was opened"))
                .is_none()
        );
    }
    let unavailable = MemoryReleaseStateStore::unavailable();
    assert_unavailable_store(&unavailable);
    let file = dir.path().join("not-a-directory");
    std::fs::write(&file, "").unwrap();
    assert_unavailable_store(&FileReleaseStateStore::new(&file));

    fn assert_failed_publication(store: &impl ReleaseStateStore) {
        store
            .with_lock(|state| {
                assert!(state.read().is_none());
                assert_eq!(state.replace(b"new state"), None);
                assert!(state.read().is_none());
            })
            .unwrap();
    }
    assert_failed_publication(&MemoryReleaseStateStore::default().rejecting_writes_after(0));
    let blocked = tempfile::tempdir().unwrap();
    std::fs::create_dir(blocked.path().join("release-check.json")).unwrap();
    assert_failed_publication(&FileReleaseStateStore::new(blocked.path()));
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

/// Both backing files reserve before publication, retain the previous extent
/// after a failed commit, and trim only after a successful commit.
fn assert_extent_file_contract(file: &impl ExtentFile) {
    file.set_length(16).unwrap();
    let value = publish_extent(file, 16, 64, || {
        assert_eq!(file.length().unwrap(), 64);
        Ok((42, 32))
    })
    .unwrap();
    assert_eq!(value, 42);
    assert_eq!(file.length().unwrap(), 32);
    let failed = publish_extent(file, 32, 128, || -> Result<((), u64), StoreError> {
        assert_eq!(file.length().unwrap(), 128);
        Err(StoreError::Io(std::io::ErrorKind::Interrupted.into()))
    });
    assert!(
        matches!(failed, Err(StoreError::Io(error)) if error.kind() == std::io::ErrorKind::Interrupted)
    );
    assert_eq!(file.length().unwrap(), 128);
    publish_extent(file, 32, 128, || Ok(((), 48))).unwrap();
    assert_eq!(file.length().unwrap(), 48);
    file.set_length(15).unwrap();
    assert!(matches!(
        publish_extent(file, 48, 128, || -> Result<((), u64), StoreError> {
            panic!("a truncated store cannot publish")
        }),
        Err(StoreError::Corrupt { table: "data.mdb" })
    ));
    assert_eq!(file.length().unwrap(), 15);
}

#[test]
fn extent_publication_contract_holds_for_memory_and_file() {
    assert_extent_file_contract(&MemoryExtentFile::new(0));
    assert_extent_file_contract(&tempfile::tempfile().unwrap());
}

#[test]
fn extent_publication_reservation_failure_stops_commit_and_trim_failure_keeps_it() {
    let mock = MemoryExtentFile::new(16);
    mock.refuse_resize();
    assert!(matches!(
        publish_extent(&mock, 16, 64, || -> Result<((), u64), StoreError> { panic!("reservation failed") }),
        Err(StoreError::Io(error)) if error.kind() == std::io::ErrorKind::PermissionDenied
    ));
    assert_eq!(mock.length().unwrap(), 16);
    let mock = MemoryExtentFile::new(16);
    let result = publish_extent(&mock, 16, 64, || {
        mock.refuse_resize();
        Ok((42, 32))
    })
    .unwrap();
    assert_eq!(result, 42);
    assert_eq!(mock.length().unwrap(), 64);
}

#[test]
fn extent_publication_metadata_failure_after_commit_keeps_success() {
    let mock = MemoryExtentFile::new(16);
    let value = publish_extent(&mock, 16, 64, || {
        mock.refuse_metadata();
        Ok((42, 32))
    })
    .unwrap();
    assert_eq!(value, 42);
    assert!(matches!(
        publish_extent(&mock, 32, 64, || -> Result<((), u64), StoreError> { panic!("the prior extent is unknown") }),
        Err(StoreError::Io(error)) if error.kind() == std::io::ErrorKind::PermissionDenied
    ));
}

#[test]
fn extent_publication_rejects_an_impossible_or_missing_committed_extent() {
    for (end, physical) in [(15, 64), (65, 64), (32, 31)] {
        let file = MemoryExtentFile::new(16);
        assert!(matches!(
            publish_extent(&file, 16, 64, || {
                file.set_length(physical).unwrap();
                Ok(((), end))
            }),
            Err(StoreError::Corrupt { table: "data.mdb" })
        ));
    }
}
