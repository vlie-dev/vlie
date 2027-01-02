// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use wasmtime::{Engine, ModuleVersionStrategy};

use crate::host::{ObservedHost, pack_source};

const HEADER_LEN: usize = 80;
const MAX_CACHED_BYTES: u64 = 64 * 1024 * 1024;
const EMPTY: &str = "(component)";

// A wire-format oracle, independent of the cache implementation. Accumulate
// the engine compatibility Hash input and the configuration fields into a
// byte buffer before digesting the complete transcript.
#[derive(Default)]
struct HashInput(Vec<u8>);

impl Hasher for HashInput {
    fn finish(&self) -> u64 {
        unreachable!("hash input is digested as a complete byte sequence")
    }

    fn write(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

pub(super) fn expected_engine_hash(engine: &Engine) -> [u8; 32] {
    let mut input = HashInput::default();
    engine.precompile_compatibility_hash().hash(&mut input);
    engine.get_consume_fuel().hash(&mut input);
    engine.get_memory_init_cow().hash(&mut input);
    engine.get_epoch_interruption().hash(&mut input);
    engine.get_cranelift_nan_canonicalization().hash(&mut input);
    engine.get_relaxed_simd_deterministic().hash(&mut input);
    engine.get_shared_memory().hash(&mut input);
    engine.get_concurrency_support().hash(&mut input);
    engine.get_max_wasm_stack().hash(&mut input);
    engine.get_wasm_backtrace_max_frames().hash(&mut input);
    engine.get_wasm_features().bits().hash(&mut input);
    Sha256::digest(input.0).into()
}

pub(super) fn expected_entry_key(content: &[u8; 32], version: &str, config: &[u8; 32]) -> [u8; 32] {
    let mut input = b"vlie-wasm-cache-v1\0".to_vec();
    input.extend(content);
    input.extend(u64::try_from(version.len()).unwrap().to_le_bytes());
    input.extend(version.as_bytes());
    input.extend(config);
    Sha256::digest(input).into()
}

pub(super) fn expected_entry_path(dir: &Path, key: &[u8; 32]) -> PathBuf {
    let name = key
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    dir.join(format!("{name}.cwasm"))
}

fn envelope(key: &[u8; 32], payload: &[u8]) -> Vec<u8> {
    let mut expected = b"VLIECW01".to_vec();
    expected.extend(key);
    expected.extend(Sha256::digest(payload));
    expected.extend(u64::try_from(payload.len()).unwrap().to_le_bytes());
    expected.extend(payload);
    expected
}

/// Construct an archived or intentionally invalid cache artifact as external
/// input to the host. This never calls the production encoder.
pub(super) fn archive_envelope(path: &Path, key: &[u8; 32], payload: &[u8]) {
    fs::write(path, envelope(key, payload)).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
    }
}

fn load(cache: &Path, bytes: &[u8]) -> ObservedHost {
    let mut host = ObservedHost::with_cache_dir(cache.to_path_buf());
    host.load(pack_source("pack", bytes)).unwrap();
    host
}

fn seed(cache: &Path, bytes: &[u8]) -> PathBuf {
    let host = load(cache, bytes);
    assert_eq!(host.source_compilations(), 1);
    host.cache_path(&Sha256::digest(bytes).into())
}

fn assert_warm(cache: &Path, bytes: &[u8]) {
    let host = load(cache, bytes);
    assert_eq!(host.source_compilations(), 0);
    assert_eq!(host.cache_hits(), 1);
}

#[cfg(unix)]
#[test]
fn fifo_cache_entry_does_not_block_and_is_ignored() {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let bytes = wat::parse_str(EMPTY).unwrap();
    let entry = seed(&cache, &bytes);
    fs::remove_file(&entry).unwrap();
    let c_path = CString::new(entry.as_os_str().as_bytes()).unwrap();
    // SAFETY: `c_path` is a valid NUL-terminated path in this test's cache.
    let rc = unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) };
    assert_eq!(rc, 0, "mkfifo failed: {}", std::io::Error::last_os_error());

    // No writer opens the FIFO. Loading the pack must reject the special
    // file, compile from the pinned source, and replace the cache entry.
    let host = load(&cache, &bytes);
    assert_eq!(host.source_compilations(), 1);
    assert_eq!(host.cache_hits(), 0);
    assert!(entry.symlink_metadata().unwrap().is_file());
    assert_warm(&cache, &bytes);
}

#[cfg(windows)]
#[test]
fn opened_windows_reparse_point_is_refused() {
    use std::process::Command;

    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let bytes = wat::parse_str(EMPTY).unwrap();
    let entry = seed(&cache, &bytes);
    assert_warm(&cache, &bytes);
    fs::remove_file(&entry).unwrap();

    let target = dir.path().join("target_dir");
    fs::create_dir(&target).unwrap();
    let marker = target.join("marker");
    fs::write(&marker, "keep").unwrap();
    // Directory junctions (`mklink /J`) require no symlink privileges on Windows.
    let status = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&entry)
        .arg(&target)
        .status()
        .unwrap();
    assert!(status.success(), "mklink /J must succeed");
    let host = load(&cache, &bytes);
    assert_eq!(host.source_compilations(), 1);
    assert_eq!(host.cache_hits(), 0);
    assert_eq!(fs::read_to_string(marker).unwrap(), "keep");
}

#[test]
fn cache_digest_binds_content_version_and_configuration_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let version = ModuleVersionStrategy::WasmtimeVersion.as_str();
    // Each admitted binary comes with its actual SHA-256 digest. The key must
    // include all of that digest and the complete fixed engine configuration.
    for i in 0..32 {
        let source = format!("(component (@custom \"key\" \"{i}\"))");
        let bytes = wat::parse_str(&source).unwrap();
        let host = load(&cache, &bytes);
        assert_eq!(host.source_compilations(), 1);
        let key = expected_entry_key(
            &Sha256::digest(&bytes).into(),
            version,
            &expected_engine_hash(&host.engine_for_pack()),
        );
        let path = expected_entry_path(&cache, &key);
        let actual = fs::read(path).unwrap();
        assert_eq!(&actual[8..40], &key);
    }
    assert_eq!(fs::read_dir(cache).unwrap().count(), 32);
}

#[test]
fn cache_write_round_trips_exact_envelope_and_replaces_entry() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    // Vary the compiled payload through actual admitted component bodies.
    // The encoder must preserve the complete serialized payload, irrespective
    // of source size and content, and atomically repair corrupt artifacts.
    for size in [0, 1, 63, 64, 65, 255, 256, 257, 1024] {
        let data = "x".repeat(size);
        let source = format!("(component (core module (data \"{data}\")))");
        let bytes = wat::parse_str(&source).unwrap();
        let host = load(&cache, &bytes);
        assert_eq!(host.source_compilations(), 1);
        let key = expected_entry_key(
            &Sha256::digest(&bytes).into(),
            ModuleVersionStrategy::WasmtimeVersion.as_str(),
            &expected_engine_hash(&host.engine_for_pack()),
        );
        let entry = expected_entry_path(&cache, &key);
        let stored = fs::read(&entry).unwrap();
        assert!(stored.len() > HEADER_LEN);
        assert_eq!(stored, envelope(&key, &stored[HEADER_LEN..]));
        fs::write(&entry, b"corrupt").unwrap();
        let repaired = load(&cache, &bytes);
        assert_eq!(repaired.source_compilations(), 1);
        let stored = fs::read(&entry).unwrap();
        assert_eq!(stored, envelope(&key, &stored[HEADER_LEN..]));
        assert_warm(&cache, &bytes);
    }
    assert_eq!(fs::read_dir(cache).unwrap().count(), 9);
}

#[test]
fn cache_atomic_failure_does_not_replace_a_directory_or_leak_temporary_file() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let bytes = wat::parse_str(EMPTY).unwrap();
    let entry = seed(&cache, &bytes);
    fs::remove_file(&entry).unwrap();
    fs::create_dir(&entry).unwrap();
    let marker = entry.join("marker");
    fs::write(&marker, "keep").unwrap();
    let host = load(&cache, &bytes);
    assert_eq!(host.source_compilations(), 1);
    assert_eq!(host.cache_hits(), 0);
    assert_eq!(fs::read_to_string(marker).unwrap(), "keep");
    assert_eq!(fs::read_dir(cache).unwrap().count(), 1);
}

#[test]
fn cache_reader_refuses_nonregular_missing_and_oversized_entries() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let bytes = wat::parse_str(EMPTY).unwrap();
    let entry = seed(&cache, &bytes);
    fs::remove_file(&entry).unwrap();
    assert!(!entry.exists());
    assert_eq!(load(&cache, &bytes).source_compilations(), 1);
    assert_warm(&cache, &bytes);

    fs::remove_file(&entry).unwrap();
    fs::create_dir(&entry).unwrap();
    assert_eq!(load(&cache, &bytes).source_compilations(), 1);
    assert!(entry.is_dir());
    fs::remove_dir(&entry).unwrap();
    assert_eq!(load(&cache, &bytes).source_compilations(), 1);
    assert_warm(&cache, &bytes);

    fs::OpenOptions::new()
        .write(true)
        .open(&entry)
        .unwrap()
        .set_len(MAX_CACHED_BYTES + 1)
        .unwrap();
    assert_eq!(load(&cache, &bytes).source_compilations(), 1);
    assert!(entry.metadata().unwrap().len() <= MAX_CACHED_BYTES);
    assert_warm(&cache, &bytes);
}

#[cfg(unix)]
#[test]
fn cache_reader_and_writer_refuse_a_symlinked_cache_root() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    let linked = dir.path().join("linked");
    let bytes = wat::parse_str(EMPTY).unwrap();
    let entry = seed(&real, &bytes);
    assert_warm(&real, &bytes);
    let original = fs::read(&entry).unwrap();
    symlink(&real, &linked).unwrap();
    let host = load(&linked, &bytes);
    assert_eq!(host.source_compilations(), 1);
    assert_eq!(host.cache_hits(), 0);
    assert_eq!(fs::read(&entry).unwrap(), original);

    fs::write(&entry, b"old").unwrap();
    assert_eq!(load(&linked, &bytes).source_compilations(), 1);
    assert_eq!(fs::read(entry).unwrap(), b"old");
}
