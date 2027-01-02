// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use semver::Version;
use sha2::{Digest, Sha256};
use tracing::field::{Field, Visit};
use tracing_subscriber::{Layer, layer::SubscriberExt};
use vlie_extension_abi::{CallError, ExtensionHost, ExtensionInfo, PluginFailure, PluginOutput};
use vlie_extension_wasm::{LoadError, PackSource, Run, WasmHost};

use crate::cache::{
    archive_envelope, expected_engine_hash, expected_entry_key, expected_entry_path,
};
use wasmtime::{Config, Engine, ModuleVersionStrategy, WasmFeatures};

// Expected values from the extension interface specification, independent
// of the implementation constants.
const SOURCE_BYTES: usize = 1024 * 1024;
const HOSTCALL_BYTES: usize = 1024 * 1024;
const COMPONENT_HANDLES: usize = 4096;
const STACK_BYTES: usize = 256 * 1024;

const REPEAT: &str = include_str!("../fixtures/repeat.wat");
const LOOP: &str = include_str!("../fixtures/loop.wat");
const GROW: &str = include_str!("../fixtures/grow.wat");
const CANCEL: &str = include_str!("../fixtures/cancel.wat");
const TRAP: &str = "(component (core module $m (func $start unreachable) (start $start))
                    (core instance (instantiate $m)))";

pub(super) fn descriptor(id: &str, bytes: &[u8]) -> ExtensionInfo {
    ExtensionInfo {
        id: id.into(),
        content_hash: Sha256::digest(bytes).into(),
        referenced_names: Vec::new(),
        processor: None,
        annotations: Vec::new(),
        local_types: Vec::new(),
        helpers: Vec::new(),
        stripped_elements: Vec::new(),
        sneaky_throws_annotations: Vec::new(),
        config_files: Vec::new(),
        config_import: None,
    }
}

pub(super) fn pack_source<'a>(id: &str, bytes: &'a [u8]) -> PackSource<'a> {
    PackSource {
        info: descriptor(id, bytes),
        version: Version::new(2, 0, 0),
        bytes,
    }
}

pub(super) fn load(host: &mut WasmHost, id: &str, wat: &str) -> Result<(), LoadError> {
    let bytes = wat::parse_str(wat).unwrap();
    host.load(pack_source(id, &bytes))
}

/// Observe ordinary runtime debug events for initialization and cache
/// provenance. The production host need not maintain a separate counter or
/// expose its engine or cache directory to answer these questions.
#[derive(Default)]
struct LoadCounts {
    engine_initialized: AtomicBool,
    source_compilations: AtomicU64,
    cache_hits: AtomicU64,
}

#[derive(Clone, Default)]
struct LoadEvents(Arc<LoadCounts>);

impl<S: tracing::Subscriber> Layer<S> for LoadEvents {
    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        if event.metadata().target() != "vlie_extension_wasm" {
            return;
        }
        struct Record<'a>(&'a LoadCounts);
        impl Visit for Record<'_> {
            fn record_bool(&mut self, field: &Field, value: bool) {
                match (field.name(), value) {
                    ("cache_hit", true) => {
                        self.0.cache_hits.fetch_add(1, Ordering::Relaxed);
                    }
                    ("cache_hit", false) => {
                        self.0.source_compilations.fetch_add(1, Ordering::Relaxed);
                    }
                    _ => {}
                }
            }
            fn record_str(&mut self, field: &Field, value: &str) {
                if field.name() == "message" && value == "initialized WebAssembly extension engine"
                {
                    self.0.engine_initialized.store(true, Ordering::Relaxed);
                }
            }
            fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
                if field.name() == "message"
                    && format!("{value:?}") == "initialized WebAssembly extension engine"
                {
                    self.0.engine_initialized.store(true, Ordering::Relaxed);
                }
            }
        }
        event.record(&mut Record(&self.0));
    }
}

/// The test owns its cache path, and the engine is observed from inside a
/// real call on an admitted pack.
#[derive(Default)]
pub(super) struct ObservedHost {
    pub(super) host: WasmHost,
    cache_dir: Option<PathBuf>,
    events: LoadEvents,
}

impl ObservedHost {
    pub(super) fn with_cache_dir(dir: PathBuf) -> Self {
        Self {
            host: WasmHost::with_cache_dir(dir.clone()),
            cache_dir: Some(dir),
            events: LoadEvents::default(),
        }
    }

    pub(super) fn load(&mut self, source: PackSource<'_>) -> Result<(), LoadError> {
        let subscriber = tracing_subscriber::registry().with(self.events.clone());
        tracing::subscriber::with_default(subscriber, || self.host.load(source))
    }

    pub(super) fn load_wat(&mut self, id: &str, wat: &str) -> Result<(), LoadError> {
        let bytes = wat::parse_str(wat).unwrap();
        self.load(pack_source(id, &bytes))
    }

    pub(super) fn source_compilations(&self) -> u64 {
        self.events.0.source_compilations.load(Ordering::Relaxed)
    }

    pub(super) fn cache_hits(&self) -> u64 {
        self.events.0.cache_hits.load(Ordering::Relaxed)
    }

    pub(super) fn engine_was_initialized(&self) -> bool {
        self.events.0.engine_initialized.load(Ordering::Relaxed)
    }

    pub(super) fn engine_for_pack(&self) -> Engine {
        let id = self.host.extensions().first().unwrap().id.as_str();
        self.host
            .run(id, "engine settings", &|| false, |store, _| {
                Ok(store.engine().clone())
            })
            .result
            .unwrap()
    }

    pub(super) fn cache_path(&self, content_hash: &[u8; 32]) -> PathBuf {
        let engine = self.engine_for_pack();
        let key = expected_entry_key(
            content_hash,
            ModuleVersionStrategy::WasmtimeVersion.as_str(),
            &expected_engine_hash(&engine),
        );
        expected_entry_path(self.cache_dir.as_ref().unwrap(), &key)
    }
}

/// A repository ships the binary of a pack, so any bytes at all are admitted
/// or refused: the inspection before the engine reads them never panics.
#[test]
fn a_damaged_component_is_admitted_or_refused() {
    // A linear congruential generator, seeded so that a failure repeats.
    let mut state = 1430_u64;
    let mut random = |below: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(state >> 33).unwrap() % below
    };
    let nested = "(component $outer
        (component $inner (component $leaf) (export \"leaf\" (component $leaf)))
        (instance $a (instantiate $inner))
        (alias export $a \"leaf\" (component $again))
        (component $sibling (alias outer $outer $inner (component $up))
            (instance (instantiate $up)))
        (instance $b (instantiate $again)) (instance (instantiate $sibling))
        (export \"b\" (instance $b)))";
    for wat in [REPEAT, LOOP, GROW, CANCEL, TRAP, nested] {
        let whole = wat::parse_str(wat).unwrap();
        let mut original = ObservedHost::default();
        let loaded = original.load(pack_source("original", &whole));
        assert!(original.engine_was_initialized(), "{wat}: {loaded:?}");
        let mut first = WasmHost::default();
        let mut second = WasmHost::default();
        for _ in 0..2000 {
            let mut bytes = whole.clone();
            for _ in 0..=random(4) {
                let at = random(bytes.len());
                match random(4) {
                    0 => bytes[at] = u8::try_from(random(256)).unwrap(),
                    1 => bytes[at] = [0, 1, 0x7F, 0x80, 0xFF][random(5)],
                    2 => bytes.truncate(at + 1),
                    _ => {
                        let end = bytes.len().min(at + 1 + random(32));
                        let copy = bytes[at..end].to_vec();
                        bytes.splice(at..at, copy);
                    }
                }
            }
            let verdict = first
                .load(pack_source("mutated", &bytes))
                .map_err(|error| error.to_string());
            let repeat = second
                .load(pack_source("mutated", &bytes))
                .map_err(|error| error.to_string());
            assert_eq!(repeat, verdict);
            if verdict.is_ok() {
                first = WasmHost::default();
                second = WasmHost::default();
            }
        }
    }
}

#[test]
fn engine_settings_are_deterministic() {
    let mut host = ObservedHost::default();
    assert!(!host.engine_was_initialized());
    host.load_wat("config", "(component)").unwrap();
    assert!(host.engine_was_initialized());
    let engine = host.engine_for_pack();
    assert!(engine.get_consume_fuel());
    assert!(!engine.get_memory_init_cow());
    assert!(!engine.get_epoch_interruption());
    assert_eq!(engine.get_cranelift_nan_canonicalization(), Some(true));
    assert!(engine.get_relaxed_simd_deterministic());
    assert!(!engine.get_wasm_features().contains(WasmFeatures::THREADS));
    assert!(!engine.get_wasm_features().contains(WasmFeatures::MEMORY64));
    assert!(!engine.get_shared_memory());
    assert!(
        !engine
            .get_wasm_features()
            .intersects(WasmFeatures::SHARED_EVERYTHING_THREADS | WasmFeatures::CM_ASYNC)
    );
    assert_eq!(engine.get_wasm_backtrace_max_frames(), 0);
    assert!(!engine.get_concurrency_support());
    assert_eq!(engine.get_max_wasm_stack(), STACK_BYTES);
}

#[test]
fn every_call_starts_with_fresh_state_and_repeatable_fuel() {
    let mut host = ObservedHost::default();
    host.load_wat("counter", REPEAT).unwrap();
    let run = || {
        host.host
            .run("counter", "count", &|| false, |store, instance| {
                assert_eq!(store.hostcall_fuel(), HOSTCALL_BYTES);
                assert_eq!(store.max_component_handles(), COMPONENT_HANDLES);
                let count = instance.get_typed_func::<(u32,), (u32,)>(&mut *store, "count")?;
                let (output,) = count.call(&mut *store, (17,))?;
                Ok(output)
            })
    };
    let first = run();
    let second = run();
    assert_eq!(first.result, Ok(17));
    assert_eq!(first.result, second.result);
    assert!(first.fuel > 0);
    assert_eq!(first.fuel, second.fuel);
}

#[test]
fn expanded_instantiations_are_bounded_before_compilation() {
    let mut host = ObservedHost::default();
    // A small group is inexpensive individually. Count its expansion each time
    // it is instantiated, including the component it aliases from its parent.
    let fixture = |groups| {
        format!(
            "(component (component $leaf) (component $group {} ) {})",
            "(instance (instantiate $leaf))".repeat(11),
            "(instance (instantiate $group))".repeat(groups)
        )
    };
    let message = host
        .load_wat("over-limit", &fixture(12))
        .unwrap_err()
        .to_string();
    assert!(message.contains("expanded instance count"), "{message}");
    assert!(
        !host.engine_was_initialized(),
        "refuse before creating the compilation engine"
    );
    host.load_wat("within-limit", &fixture(4)).unwrap();
    assert!(host.engine_was_initialized());
    assert!(
        host.host
            .run("within-limit", "members", &|| false, |_, _| Ok(()))
            .result
            .is_ok()
    );
}

#[test]
fn repeated_component_input_is_bounded_before_compilation() {
    let mut host = ObservedHost::default();
    let fixture = format!(
        "(component (component $unit (core module (data \"{}\"))) {})",
        "x".repeat(SOURCE_BYTES / 4),
        "(instance (instantiate $unit))".repeat(32)
    );
    let result = host
        .load_wat("large-expansion", &fixture)
        .unwrap_err()
        .to_string();
    assert!(result.contains("expanded component input"), "{result}");
    assert!(!host.engine_was_initialized());
}

fn run_counter(host: &WasmHost) -> Run<u32> {
    host.run("counter", "count", &|| false, |store, instance| {
        let count = instance.get_typed_func::<(u32,), (u32,)>(&mut *store, "count")?;
        let (output,) = count.call(&mut *store, (17,))?;
        Ok(output)
    })
}

#[test]
fn cached_pack_deserializes_on_second_load_without_compiling() {
    let dir = tempfile::tempdir().unwrap();
    let cache_dir = dir.path().join("wasm");
    let mut first = ObservedHost::with_cache_dir(cache_dir.clone());
    first.load_wat("counter", REPEAT).unwrap();
    assert_eq!(first.source_compilations(), 1);
    assert_eq!(first.cache_hits(), 0);
    let first_run = run_counter(&first.host);
    assert_eq!(first_run.result, Ok(17));

    let entries: Vec<_> = std::fs::read_dir(&cache_dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0].extension().and_then(|e| e.to_str()),
        Some("cwasm")
    );

    let mut second = ObservedHost::with_cache_dir(cache_dir);
    second.load_wat("counter", REPEAT).unwrap();
    assert_eq!(second.source_compilations(), 0);
    assert_eq!(second.cache_hits(), 1);
    let second_run = run_counter(&second.host);
    assert_eq!(second_run.result, first_run.result);
    assert_eq!(second_run.fuel, first_run.fuel);
}

/// Re-key an existing, valid compiled payload as produced by an older engine.
fn archive_cache_entry(dir: &std::path::Path, old: &std::path::Path, digest: &[u8; 32]) {
    let payload = std::fs::read(old).unwrap();
    let new = expected_entry_path(dir, digest);
    archive_envelope(&new, digest, &payload[80..]);
    std::fs::remove_file(old).unwrap();
}

#[test]
fn changing_wasmtime_version_or_engine_config_hash_misses_cache() {
    let dir = tempfile::tempdir().unwrap();
    let cache_dir = dir.path().join("wasm");
    let mut initial = ObservedHost::with_cache_dir(cache_dir.clone());
    initial.load_wat("counter", REPEAT).unwrap();
    assert_eq!(initial.source_compilations(), 1);

    let bytes = wat::parse_str(REPEAT).unwrap();
    let hash = descriptor("counter", &bytes).content_hash;
    let current_engine = initial.engine_for_pack();
    let config_hash = expected_engine_hash(&current_engine);
    let original = initial.cache_path(&hash);
    let alternate = expected_entry_key(&hash, "0.0.0-other", &config_hash);
    archive_cache_entry(&cache_dir, &original, &alternate);
    let mut other_version = ObservedHost::with_cache_dir(cache_dir.clone());
    other_version.load_wat("counter", REPEAT).unwrap();
    assert_eq!(other_version.source_compilations(), 1);

    let alternate = expected_entry_key(
        &hash,
        ModuleVersionStrategy::WasmtimeVersion.as_str(),
        &[0xAB; 32],
    );
    archive_cache_entry(&cache_dir, &original, &alternate);
    let mut other_config = ObservedHost::with_cache_dir(cache_dir.clone());
    other_config.load_wat("counter", REPEAT).unwrap();
    assert_eq!(other_config.source_compilations(), 1);

    let default_engine = initial.engine_for_pack();
    let mut alt_compile_config = Config::new();
    alt_compile_config
        .consume_fuel(true)
        .memory_init_cow(false)
        .epoch_interruption(false)
        .cranelift_nan_canonicalization(false)
        .relaxed_simd_deterministic(true)
        .wasm_features(WasmFeatures::THREADS, false)
        .shared_memory(false)
        .wasm_memory64(false)
        .wasm_features(
            WasmFeatures::CM_ASYNC | WasmFeatures::SHARED_EVERYTHING_THREADS,
            false,
        )
        .concurrency_support(false)
        .max_wasm_stack(STACK_BYTES)
        .wasm_backtrace_max_frames(None);
    let alt_compile_engine = Engine::new(&alt_compile_config).unwrap();
    assert_ne!(
        expected_engine_hash(&default_engine),
        expected_engine_hash(&alt_compile_engine)
    );
    let alternate = expected_entry_key(
        &hash,
        ModuleVersionStrategy::WasmtimeVersion.as_str(),
        &expected_engine_hash(&alt_compile_engine),
    );
    archive_cache_entry(&cache_dir, &original, &alternate);
    let mut alt_compile_host = ObservedHost::with_cache_dir(cache_dir.clone());
    alt_compile_host.load_wat("counter", REPEAT).unwrap();
    assert_eq!(alt_compile_host.source_compilations(), 1);

    let mut alt_runtime_config = Config::new();
    alt_runtime_config
        .consume_fuel(true)
        .memory_init_cow(false)
        .epoch_interruption(false)
        .cranelift_nan_canonicalization(true)
        .relaxed_simd_deterministic(true)
        .wasm_features(WasmFeatures::THREADS, false)
        .shared_memory(false)
        .wasm_memory64(false)
        .wasm_features(
            WasmFeatures::CM_ASYNC | WasmFeatures::SHARED_EVERYTHING_THREADS,
            false,
        )
        .concurrency_support(false)
        .max_wasm_stack(STACK_BYTES)
        .wasm_backtrace_max_frames(std::num::NonZeroUsize::new(4));
    let alt_runtime_engine = Engine::new(&alt_runtime_config).unwrap();
    assert_ne!(
        expected_engine_hash(&default_engine),
        expected_engine_hash(&alt_runtime_engine)
    );
    let alternate = expected_entry_key(
        &hash,
        ModuleVersionStrategy::WasmtimeVersion.as_str(),
        &expected_engine_hash(&alt_runtime_engine),
    );
    archive_cache_entry(&cache_dir, &original, &alternate);
    let mut alt_runtime_host = ObservedHost::with_cache_dir(cache_dir);
    alt_runtime_host.load_wat("counter", REPEAT).unwrap();
    assert_eq!(alt_runtime_host.source_compilations(), 1);
}

#[test]
fn truncated_and_tampered_cache_files_fall_back_to_compiling_and_replace_entry() {
    let dir = tempfile::tempdir().unwrap();
    let cache_dir = dir.path().join("wasm");
    let bytes = wat::parse_str(REPEAT).unwrap();
    let info = descriptor("counter", &bytes);

    let mut first = ObservedHost::with_cache_dir(cache_dir.clone());
    first
        .load(PackSource {
            info: info.clone(),
            version: Version::new(2, 0, 0),
            bytes: &bytes,
        })
        .unwrap();
    assert_eq!(first.source_compilations(), 1);
    let entry_path = first.cache_path(&info.content_hash);
    let original = std::fs::read(&entry_path).unwrap();
    assert!(original.len() > 100);

    // Truncated cache file falls back to compiling and is replaced.
    std::fs::write(&entry_path, &original[..original.len() / 2]).unwrap();
    let mut after_truncation = ObservedHost::with_cache_dir(cache_dir.clone());
    after_truncation
        .load(PackSource {
            info: info.clone(),
            version: Version::new(2, 0, 0),
            bytes: &bytes,
        })
        .unwrap();
    assert_eq!(after_truncation.source_compilations(), 1);
    assert_eq!(run_counter(&after_truncation.host).result, Ok(17));

    // A subsequent load hits the replaced entry without compiling.
    let mut after_repair = ObservedHost::with_cache_dir(cache_dir.clone());
    after_repair
        .load(PackSource {
            info: info.clone(),
            version: Version::new(2, 0, 0),
            bytes: &bytes,
        })
        .unwrap();
    assert_eq!(after_repair.source_compilations(), 0);
    assert_eq!(run_counter(&after_repair.host).result, Ok(17));

    // Tampered payload byte is rejected before deserialization, recompiled, and replaced.
    let mut tampered = std::fs::read(&entry_path).unwrap();
    let last = tampered.len() - 1;
    tampered[last] ^= 0xFF;
    std::fs::write(&entry_path, &tampered).unwrap();
    let mut after_tamper = ObservedHost::with_cache_dir(cache_dir.clone());
    after_tamper
        .load(PackSource {
            info: info.clone(),
            version: Version::new(2, 0, 0),
            bytes: &bytes,
        })
        .unwrap();
    assert_eq!(after_tamper.source_compilations(), 1);
    assert_eq!(run_counter(&after_tamper.host).result, Ok(17));

    // Truncated header (< 80 bytes) and bad magic also fall back and are replaced.
    for corrupt in [b"short".as_slice(), &[0u8; 100]] {
        std::fs::write(&entry_path, corrupt).unwrap();
        let mut after_corrupt = ObservedHost::with_cache_dir(cache_dir.clone());
        after_corrupt
            .load(PackSource {
                info: info.clone(),
                version: Version::new(2, 0, 0),
                bytes: &bytes,
            })
            .unwrap();
        assert_eq!(after_corrupt.source_compilations(), 1);
    }

    let mut after_tamper_repair = ObservedHost::with_cache_dir(cache_dir);
    after_tamper_repair
        .load(PackSource {
            info,
            version: Version::new(2, 0, 0),
            bytes: &bytes,
        })
        .unwrap();
    assert_eq!(after_tamper_repair.source_compilations(), 0);
}

#[test]
fn refused_pack_is_never_cached_and_symlink_cache_entry_is_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let cache_dir = dir.path().join("wasm");
    let mut host = ObservedHost::with_cache_dir(cache_dir.clone());
    let forbidden =
        "(component (import \"wasi:clocks/wall-clock@0.2.0\" (instance (export \"now\" (func)))))";
    assert!(host.load_wat("forbidden", forbidden).is_err());
    assert!(!host.engine_was_initialized());
    assert_eq!(host.source_compilations(), 0);
    assert!(
        !cache_dir.exists(),
        "refused pack must not write a cache entry"
    );
    // The reviewed interface name gets through binary admission, but the
    // linker refuses an unknown function. Compiled but refused packs also
    // must not enter the disk cache.
    let wrong_function =
        "(component (import \"vlie:ext/semantic@2.0.0\" (instance (export \"load\" (func)))))";
    assert!(host.load_wat("wrong-function", wrong_function).is_err());
    assert!(host.engine_was_initialized());
    assert_eq!(host.source_compilations(), 1);
    assert!(!cache_dir.exists());
    assert!(host.host.extensions().is_empty());

    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&cache_dir)
            .unwrap();
        let bytes = wat::parse_str(REPEAT).unwrap();
        let info = descriptor("counter", &bytes);
        let target_dir = tempfile::tempdir().unwrap();
        let mut seed = ObservedHost::with_cache_dir(target_dir.path().join("wasm"));
        seed.load(PackSource {
            info: info.clone(),
            version: Version::new(2, 0, 0),
            bytes: &bytes,
        })
        .unwrap();
        let target_file = seed.cache_path(&info.content_hash);
        let link_path = cache_dir.join(target_file.file_name().unwrap());
        std::os::unix::fs::symlink(&target_file, &link_path).unwrap();

        let mut symlink_host = ObservedHost::with_cache_dir(cache_dir);
        symlink_host
            .load(PackSource {
                info,
                version: Version::new(2, 0, 0),
                bytes: &bytes,
            })
            .unwrap();
        assert_eq!(symlink_host.source_compilations(), 1);
        assert!(
            std::fs::symlink_metadata(&link_path)
                .unwrap()
                .file_type()
                .is_file()
        );
    }
}

#[test]
fn unreadable_mismatched_and_deserialization_error_cache_entries_fall_back() {
    let dir = tempfile::tempdir().unwrap();
    let cache_dir = dir.path().join("wasm");
    let bytes = wat::parse_str(REPEAT).unwrap();
    let info = descriptor("counter", &bytes);
    let other_bytes = wat::parse_str(TRAP).unwrap();
    let other_info = descriptor("other", &other_bytes);

    let mut seed = ObservedHost::with_cache_dir(cache_dir.clone());
    seed.load(PackSource {
        info: info.clone(),
        version: Version::new(2, 0, 0),
        bytes: &bytes,
    })
    .unwrap();
    seed.load(PackSource {
        info: other_info.clone(),
        version: Version::new(2, 0, 0),
        bytes: &other_bytes,
    })
    .unwrap();
    let eng = seed.engine_for_pack();
    let target_path = seed.cache_path(&info.content_hash);
    let other_path = seed.cache_path(&other_info.content_hash);

    // Mismatched envelope key digest falls back to compiling and replaces the entry.
    let other_entry = std::fs::read(&other_path).unwrap();
    std::fs::write(&target_path, &other_entry).unwrap();
    let mut after_mismatch = ObservedHost::with_cache_dir(cache_dir.clone());
    after_mismatch
        .load(PackSource {
            info: info.clone(),
            version: Version::new(2, 0, 0),
            bytes: &bytes,
        })
        .unwrap();
    assert_eq!(after_mismatch.source_compilations(), 1);
    assert_eq!(run_counter(&after_mismatch.host).result, Ok(17));

    // Valid envelope wrapping non-CWASM payload triggers Component::deserialize error fallback.
    let digest = expected_entry_key(
        &info.content_hash,
        ModuleVersionStrategy::WasmtimeVersion.as_str(),
        &expected_engine_hash(&eng),
    );
    archive_envelope(&target_path, &digest, b"not-a-valid-cwasm-payload");
    let mut after_deserialize_err = ObservedHost::with_cache_dir(cache_dir.clone());
    after_deserialize_err
        .load(PackSource {
            info: info.clone(),
            version: Version::new(2, 0, 0),
            bytes: &bytes,
        })
        .unwrap();
    assert_eq!(after_deserialize_err.source_compilations(), 1);
    assert_eq!(run_counter(&after_deserialize_err.host).result, Ok(17));

    let mut after_repair = ObservedHost::with_cache_dir(cache_dir.clone());
    after_repair
        .load(PackSource {
            info: info.clone(),
            version: Version::new(2, 0, 0),
            bytes: &bytes,
        })
        .unwrap();
    assert_eq!(after_repair.source_compilations(), 0);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&target_path, std::fs::Permissions::from_mode(0o000)).unwrap();
        let mut after_unreadable = ObservedHost::with_cache_dir(cache_dir.clone());
        after_unreadable
            .load(PackSource {
                info: info.clone(),
                version: Version::new(2, 0, 0),
                bytes: &bytes,
            })
            .unwrap();
        assert_eq!(after_unreadable.source_compilations(), 1);
        assert_eq!(run_counter(&after_unreadable.host).result, Ok(17));

        let mut after_replace = ObservedHost::with_cache_dir(cache_dir);
        after_replace
            .load(PackSource {
                info,
                version: Version::new(2, 0, 0),
                bytes: &bytes,
            })
            .unwrap();
        assert_eq!(after_replace.source_compilations(), 0);
    }
}

#[cfg(unix)]
#[test]
fn unsafe_and_unwritable_cache_directories_fail_closed() {
    use std::os::unix::fs::PermissionsExt;

    // A group/world-writable cache directory fails closed: neither written nor read.
    let shared_dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(shared_dir.path(), std::fs::Permissions::from_mode(0o777)).unwrap();
    let mut first = ObservedHost::with_cache_dir(shared_dir.path().to_path_buf());
    first.load_wat("counter", REPEAT).unwrap();
    assert_eq!(first.source_compilations(), 1);
    assert!(
        std::fs::read_dir(shared_dir.path())
            .unwrap()
            .next()
            .is_none(),
        "unsafe cache directory must not be written"
    );

    // An unwritable owner-private cache directory still loads packs from source.
    let readonly_dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(readonly_dir.path(), std::fs::Permissions::from_mode(0o500)).unwrap();
    let mut readonly_host = ObservedHost::with_cache_dir(readonly_dir.path().to_path_buf());
    readonly_host.load_wat("counter", REPEAT).unwrap();
    assert_eq!(readonly_host.source_compilations(), 1);
    assert_eq!(run_counter(&readonly_host.host).result, Ok(17));
    std::fs::set_permissions(readonly_dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();

    // A group/world-writable file inside a safe directory is ignored and atomically replaced.
    let private_dir = tempfile::tempdir().unwrap();
    let cache_dir = private_dir.path().join("wasm");
    let bytes = wat::parse_str(REPEAT).unwrap();
    let info = descriptor("counter", &bytes);
    let mut seed = ObservedHost::with_cache_dir(cache_dir.clone());
    seed.load(PackSource {
        info: info.clone(),
        version: Version::new(2, 0, 0),
        bytes: &bytes,
    })
    .unwrap();
    let entry_path = seed.cache_path(&info.content_hash);
    std::fs::set_permissions(&entry_path, std::fs::Permissions::from_mode(0o666)).unwrap();
    let mut reload = ObservedHost::with_cache_dir(cache_dir);
    reload
        .load(PackSource {
            info,
            version: Version::new(2, 0, 0),
            bytes: &bytes,
        })
        .unwrap();
    assert_eq!(reload.source_compilations(), 1);
    let replaced_mode = std::fs::symlink_metadata(&entry_path)
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(replaced_mode & 0o022, 0);
}

#[test]
fn concurrent_cache_loads_never_observe_partial_files() {
    let dir = tempfile::tempdir().unwrap();
    let cache_dir = dir.path().join("wasm");
    let bytes = wat::parse_str(REPEAT).unwrap();
    let info = descriptor("counter", &bytes);
    let threads = 4;
    let barrier = std::sync::Barrier::new(threads);

    let results: Vec<_> = std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(threads);
        for _ in 0..threads {
            handles.push(scope.spawn(|| {
                barrier.wait();
                let mut host = ObservedHost::with_cache_dir(cache_dir.clone());
                host.load(PackSource {
                    info: info.clone(),
                    version: Version::new(2, 0, 0),
                    bytes: &bytes,
                })
                .unwrap();
                run_counter(&host.host)
            }));
        }
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect()
    });
    let expected_fuel = results[0].fuel;
    for run in &results {
        assert_eq!(run.result, Ok(17));
        assert_eq!(run.fuel, expected_fuel);
    }

    let entries: Vec<_> = std::fs::read_dir(&cache_dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0].extension().and_then(|e| e.to_str()),
        Some("cwasm")
    );

    let warm_barrier = std::sync::Barrier::new(threads);
    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(threads);
        for _ in 0..threads {
            handles.push(scope.spawn(|| {
                warm_barrier.wait();
                let mut host = ObservedHost::with_cache_dir(cache_dir.clone());
                host.load(PackSource {
                    info: info.clone(),
                    version: Version::new(2, 0, 0),
                    bytes: &bytes,
                })
                .unwrap();
                assert_eq!(host.source_compilations(), 0);
                let run = run_counter(&host.host);
                assert_eq!(run.result, Ok(17));
                assert_eq!(run.fuel, expected_fuel);
            }));
        }
        for handle in handles {
            handle.join().unwrap();
        }
    });
}

#[test]
fn core_module_duplicate_version_and_cancel_precedence_hold() {
    let mut host = ObservedHost::default();
    let core_module = wat::parse_str("(module)").unwrap();
    let core_err = host
        .load(PackSource {
            info: descriptor("core", &core_module),
            version: Version::new(2, 0, 0),
            bytes: &core_module,
        })
        .unwrap_err();
    assert!(
        matches!(core_err, LoadError::Component { ref reason, .. } if reason.contains("core module")),
        "{core_err}"
    );
    assert!(
        !host.engine_was_initialized(),
        "core module must be refused before creating an engine"
    );

    let bytes = wat::parse_str(REPEAT).unwrap();
    let prerelease = Version::parse("2.0.0-alpha.1").unwrap();
    assert!(matches!(
        host.load(PackSource {
            info: descriptor("pre", &bytes),
            version: prerelease,
            bytes: &bytes,
        }),
        Err(LoadError::Version(_, _))
    ));
    assert!(matches!(
        host.load(PackSource {
            info: descriptor("future", &bytes),
            version: Version::new(2, 1, 0),
            bytes: &bytes,
        }),
        Err(LoadError::Version(_, _))
    ));

    host.load_wat("counter", REPEAT).unwrap();
    assert!(matches!(
        host.load_wat("counter", REPEAT),
        Err(LoadError::Duplicate(_))
    ));

    let empty_class = vlie_extension_abi::ClassDecl {
        name: "C".into(),
        kind: vlie_extension_abi::ClassKind::Class,
        access: vlie_extension_abi::Access::Public,
        modality: vlie_extension_abi::Modality::Open,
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
    assert_eq!(
        host.host.evaluate("missing", &empty_class, &|| true),
        Err(CallError::Cancelled)
    );
    assert_eq!(
        host.host.evaluate("missing", &empty_class, &|| false),
        Err(CallError::Failed(PluginFailure::NotLoaded(
            "missing".into()
        )))
    );
    assert_eq!(
        host.host.evaluate("counter", &empty_class, &|| false),
        Ok(PluginOutput::default())
    );
}
