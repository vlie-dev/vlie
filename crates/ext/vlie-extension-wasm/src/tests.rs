// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, resume_unwind};

use super::*;

const REPEAT: &str =
    include_str!("../../../../tests/crates/vlie-extension-wasm-tests/tests/fixtures/repeat.wat");
const LOOP: &str =
    include_str!("../../../../tests/crates/vlie-extension-wasm-tests/tests/fixtures/loop.wat");
const GROW: &str =
    include_str!("../../../../tests/crates/vlie-extension-wasm-tests/tests/fixtures/grow.wat");
const CANCEL: &str =
    include_str!("../../../../tests/crates/vlie-extension-wasm-tests/tests/fixtures/cancel.wat");
const TRAP: &str = "(component (core module $m (func $start unreachable) (start $start))
                    (core instance (instantiate $m)))";

fn descriptor(id: &str, bytes: &[u8]) -> ExtensionInfo {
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

fn load(host: &mut WasmHost, id: &str, wat: &str) -> Result<(), LoadError> {
    let bytes = wat::parse_str(wat).unwrap();
    host.load(PackSource {
        info: descriptor(id, &bytes),
        version: Version::new(2, 0, 0),
        bytes: &bytes,
    })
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
        assert!(admission::check(&whole).is_ok(), "{wat}");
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
            let _ = admission::check(&bytes);
        }
    }
}

#[test]
fn engine_settings_are_deterministic() {
    let engine = engine().unwrap();
    assert!(engine.get_consume_fuel());
    assert!(!engine.get_memory_init_cow());
    assert!(!engine.get_epoch_interruption());
    assert_eq!(engine.get_cranelift_nan_canonicalization(), Some(true));
    assert!(engine.get_relaxed_simd_deterministic());
    assert!(!engine.get_wasm_features().contains(WasmFeatures::THREADS));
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
    let mut host = WasmHost::default();
    load(&mut host, "counter", REPEAT).unwrap();
    let run = || {
        host.run("counter", "count", &|| false, |store, instance| {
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
fn capability_imports_and_runtime_loading_are_refused_at_admission() {
    let mut host = WasmHost::default();
    for (name, function) in [
        ("wasi:clocks/wall-clock@0.2.0", "now"),
        ("wasi:random/random@0.2.0", "get-random-bytes"),
        ("wasi:filesystem/types@0.2.0", "read-via-stream"),
        ("wasi:sockets/tcp@0.2.0", "connect"),
        ("wasi:cli/environment@0.2.0", "get-environment"),
        ("wasi:cli/exit@0.2.0", "exit"),
        ("vlie:ext/load-component@2.0.0", "load"),
        ("vlie:ext/semantic@2.1.0", "resolve"),
    ] {
        let wat =
            format!("(component (import \"{name}\" (instance (export \"{function}\" (func)))))");
        let error = load(&mut host, "refused", &wat).unwrap_err().to_string();
        assert!(error.contains("refused"));
        assert!(error.contains(name), "{error}");
    }
    let invalid = "(component (import \"vlie:ext/semantic@2.0.0\" (instance
                   (export \"load\" (func)))))";
    assert!(
        load(&mut host, "refused", invalid)
            .unwrap_err()
            .to_string()
            .contains("load")
    );
    assert!(host.extensions().is_empty());
    load(&mut host, "allowed", CANCEL).unwrap();
    let patch = CANCEL.replace("@2.0.0", "@2.0.9");
    load(&mut host, "compatible-patch", &patch).unwrap();
    assert!(
        host.run("allowed", "members", &|| false, |_, _| Ok(()))
            .result
            .is_ok()
    );
}

#[test]
fn exhausted_calls_are_repeatable_and_other_packs_continue() {
    let mut host = WasmHost::default();
    load(&mut host, "loop", LOOP).unwrap();
    load(&mut host, "grow", GROW).unwrap();
    load(&mut host, "trap", TRAP).unwrap();
    load(&mut host, "ok", "(component)").unwrap();
    let run = |id| host.run(id, "members", &|| false, |_, _| Ok(()));
    for (id, reason) in [
        ("loop", "fuel exhausted"),
        ("grow", "linear memory"),
        ("trap", "unreachable"),
    ] {
        let first = run(id);
        let second = run(id);
        assert_eq!(first.result, second.result);
        assert_eq!(first.fuel, second.fuel);
        let message = first.result.unwrap_err().to_string();
        assert!(
            message.contains(id) && message.contains("members") && message.contains(reason),
            "{message}"
        );
        assert!(run("ok").result.is_ok());
    }
}

#[test]
fn cancellation_from_an_import_unwinds_after_guest_execution() {
    let mut host = WasmHost::default();
    load(&mut host, "cancelling", CANCEL).unwrap();
    let probes = Cell::new(0);
    let probe = || {
        probes.set(probes.get() + 1);
        if probes.get() == 2 {
            resume_unwind(Box::new(salsa::Cancelled::Local));
        }
        false
    };
    // The failed invocation's store is dropped and only an owned cancellation
    // payload is read after the unwind. The test-local probe counter is a Cell.
    let cancelled = salsa::Cancelled::catch(AssertUnwindSafe(|| {
        host.run("cancelling", "members", &probe, |_, _| Ok(()))
    }));
    assert!(matches!(cancelled, Err(salsa::Cancelled::Local)));
    assert_eq!(probes.get(), 2);
    probes.set(0);
    let normal = || {
        probes.set(probes.get() + 1);
        false
    };
    assert!(
        host.run("cancelling", "members", &normal, |_, _| Ok(()))
            .result
            .is_ok()
    );
    // Initial and final probes plus both guest imports.
    assert_eq!(probes.get(), 4);
}

#[test]
fn tampered_and_oversized_components_are_refused_before_compilation() {
    let mut host = WasmHost::default();
    let bytes = wat::parse_str("(component)").unwrap();
    let mut info = descriptor("tampered", &bytes);
    info.content_hash[0] ^= 1;
    let version = Version::new(2, 0, 0);
    assert!(matches!(
        host.load(PackSource {
            info,
            version,
            bytes: &bytes
        }),
        Err(LoadError::Digest(_))
    ));
    let bytes = vec![0; SOURCE_BYTES + 1];
    assert!(matches!(
        host.load(PackSource {
            info: descriptor("oversized", &bytes),
            version: Version::new(2, 0, 0),
            bytes: &bytes
        }),
        Err(LoadError::Size(_))
    ));
    assert!(host.extensions().is_empty());
}

#[test]
fn shared_memory_is_refused() {
    let mut host = WasmHost::default();
    assert!(
        load(
            &mut host,
            "shared",
            "(component (core module (memory 1 1 shared)))"
        )
        .is_err()
    );
}

#[test]
fn memory_is_charged_across_all_core_instances() {
    let mut host = WasmHost::default();
    let wat = "(component
        (core module $m (memory 129))
        (core instance (instantiate $m))
        (core instance (instantiate $m)))";
    load(&mut host, "multiple-memories", wat).unwrap();
    let error = host
        .run("multiple-memories", "members", &|| false, |_, _| Ok(()))
        .result
        .unwrap_err()
        .to_string();
    assert!(error.contains("linear memory exceeded"), "{error}");
}

#[test]
fn cancellation_probe_returning_true_stops_the_guest() {
    let mut host = WasmHost::default();
    load(&mut host, "cancelling", CANCEL).unwrap();
    let probes = Cell::new(0);
    let probe = || {
        probes.set(probes.get() + 1);
        probes.get() == 2
    };
    assert_eq!(
        host.run("cancelling", "members", &probe, |_, _| Ok(()))
            .result,
        Err(CallError::Cancelled)
    );
    assert_eq!(probes.get(), 2);
}

#[test]
fn excessively_nested_binary_code_is_refused_before_compilation() {
    let mut host = WasmHost::default();
    let depth = crate::limits::EXPRESSION_DEPTH + 1;
    let wat = format!(
        "(component (core module (func {} {})))",
        "block ".repeat(depth),
        "end ".repeat(depth)
    );
    let error = load(&mut host, "deep", &wat).unwrap_err().to_string();
    assert!(error.contains("expression nesting"), "{error}");
    let wat = format!("{}{}", "(component ".repeat(65), ")".repeat(65));
    let error = load(&mut host, "containers", &wat).unwrap_err().to_string();
    assert!(error.contains("component nesting"), "{error}");
}

#[test]
fn recursive_calls_and_table_allocations_are_bounded() {
    let mut host = WasmHost::default();
    let recursion = "(component (core module $m (func $recurse call $recurse)
        (start $recurse)) (core instance (instantiate $m)))";
    load(&mut host, "recursion", recursion).unwrap();
    let table = format!(
        "(component (core module $m (table {} funcref))
        (core instance (instantiate $m)))",
        crate::limits::TABLE_ELEMENTS + 1
    );
    load(&mut host, "table", &table).unwrap();
    for (id, reason) in [
        ("recursion", "call stack exhausted"),
        ("table", "table elements exceeded"),
    ] {
        let error = host
            .run(id, "members", &|| false, |_, _| Ok(()))
            .result
            .unwrap_err()
            .to_string();
        assert!(error.contains(reason), "{error}");
    }
}

#[test]
fn host_import_lifting_is_bounded() {
    let mut host = WasmHost::default();
    load(
        &mut host,
        "large-import",
        include_str!(
            "../../../../tests/crates/vlie-extension-wasm-tests/tests/fixtures/large-import.wat"
        ),
    )
    .unwrap();
    let run = || host.run("large-import", "members", &|| false, |_, _| Ok(()));
    let first = run();
    let second = run();
    assert_eq!(first.result, second.result);
    assert_eq!(first.fuel, second.fuel);
    let message = first.result.unwrap_err().to_string();
    assert!(message.contains("hostcall fuel exhausted"), "{message}");
}

#[test]
fn data_initialization_has_a_portable_exact_fuel_count() {
    let mut host = WasmHost::default();
    load(
        &mut host,
        "data",
        include_str!("../../../../tests/crates/vlie-extension-wasm-tests/tests/fixtures/data-init.wat"),
    )
    .unwrap();
    for _ in 0..2 {
        let run = host.run("data", "members", &|| false, |_, _| Ok(()));
        assert_eq!(run.result, Ok(()));
        // Wasmtime 52 charges the 16 data bytes plus two units of initialization.
        assert_eq!(run.fuel, 18);
    }
}

#[test]
fn expanded_instantiations_are_bounded_before_compilation() {
    let mut host = WasmHost::default();
    // A small group is inexpensive individually. Count its expansion each time
    // it is instantiated, including the component it aliases from its parent.
    let fixture = |groups| {
        format!(
            "(component (component $leaf) (component $group {} ) {})",
            "(instance (instantiate $leaf))".repeat(11),
            "(instance (instantiate $group))".repeat(groups)
        )
    };
    let message = load(&mut host, "over-limit", &fixture(12))
        .unwrap_err()
        .to_string();
    assert!(message.contains("expanded instance count"), "{message}");
    assert!(
        host.engine().is_none(),
        "refuse before creating the compilation engine"
    );
    load(&mut host, "within-limit", &fixture(4)).unwrap();
    assert!(
        host.run("within-limit", "members", &|| false, |_, _| Ok(()))
            .result
            .is_ok()
    );
}

fn assert_entity_limit(name: &str, fixture: impl Fn(usize) -> String) {
    let mut host = WasmHost::default();
    let limit = crate::limits::ENTITIES;
    load(&mut host, "within", &fixture(limit)).unwrap();
    assert!(
        host.run("within", "members", &|| false, |_, _| Ok(()))
            .result
            .is_ok()
    );
    load(&mut host, name, &fixture(limit + 1)).unwrap();
    let result = host
        .run(name, "members", &|| false, |_, _| Ok(()))
        .result
        .unwrap_err()
        .to_string();
    assert!(
        result.contains(&format!("{name} count too high")),
        "{result}"
    );
}

#[test]
fn core_instance_count_is_bounded() {
    assert_entity_limit("instance", |count| {
        format!(
            "(component (core module $m) {})",
            "(core instance (instantiate $m))".repeat(count)
        )
    });
}

#[test]
fn memory_count_is_bounded() {
    assert_entity_limit("memory", |count| {
        format!(
            "(component (core module $m {}) (core instance (instantiate $m)))",
            "(memory 0)".repeat(count)
        )
    });
}

#[test]
fn table_count_is_bounded() {
    assert_entity_limit("table", |count| {
        format!(
            "(component (core module $m {}) (core instance (instantiate $m)))",
            "(table 0 funcref)".repeat(count)
        )
    });
}

#[test]
fn total_host_import_input_is_bounded() {
    let mut host = WasmHost::default();
    let fixture = include_str!(
        "../../../../tests/crates/vlie-extension-wasm-tests/tests/fixtures/large-import.wat"
    );
    // Each crossing is below its individual lift limit. The bounded sequence
    // exceeds the aggregate allowance without a long-running guest loop.
    let calls = "i32.const 0 i32.const 524288 i32.const 1100000 call $resolve ".repeat(17);
    let wat = fixture.replace(
        "i32.const 0 i32.const 1048577 i32.const 1100000 call $resolve",
        &calls,
    );
    load(&mut host, "aggregate", &wat).unwrap();
    let result = host
        .run("aggregate", "members", &|| false, |_, _| Ok(()))
        .result
        .unwrap_err()
        .to_string();
    assert!(
        result.contains("host import input budget exceeded"),
        "{result}"
    );
}

#[test]
fn admitted_component_values_travel_through_arguments_and_aliases() {
    let mut host = WasmHost::default();
    let wat = "(component
        (component $leaf)
        (instance $bundle (export \"leaf\" (component $leaf)))
        (alias export $bundle \"leaf\" (component $aliased))
        (component $runner
          (type $c (component))
          (import \"leaf\" (component $external (type $c)))
          (instance (instantiate $external)))
        (instance (instantiate $runner (with \"leaf\" (component $aliased)))))";
    load(&mut host, "composition", wat).unwrap();
    assert!(
        host.run("composition", "members", &|| false, |_, _| Ok(()))
            .result
            .is_ok()
    );
}

#[test]
fn repeated_component_input_is_bounded_before_compilation() {
    let mut host = WasmHost::default();
    let fixture = format!(
        "(component (component $unit (core module (data \"{}\"))) {})",
        "x".repeat(SOURCE_BYTES / 4),
        "(instance (instantiate $unit))".repeat(32)
    );
    let result = load(&mut host, "large-expansion", &fixture)
        .unwrap_err()
        .to_string();
    assert!(result.contains("expanded component input"), "{result}");
    assert!(host.engine().is_none());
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
    let mut first = WasmHost::with_cache_dir(cache_dir.clone());
    load(&mut first, "counter", REPEAT).unwrap();
    assert_eq!(first.compilations(), 1);
    let first_run = run_counter(&first);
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

    let mut second = WasmHost::with_cache_dir(cache_dir);
    load(&mut second, "counter", REPEAT).unwrap();
    assert_eq!(second.compilations(), 0);
    let second_run = run_counter(&second);
    assert_eq!(second_run.result, first_run.result);
    assert_eq!(second_run.fuel, first_run.fuel);
}

#[test]
fn changing_wasmtime_version_or_engine_config_hash_misses_cache() {
    let dir = tempfile::tempdir().unwrap();
    let cache_dir = dir.path().join("wasm");
    let mut initial = WasmHost::with_cache_dir(cache_dir.clone());
    load(&mut initial, "counter", REPEAT).unwrap();
    assert_eq!(initial.compilations(), 1);

    let mut other_version = WasmHost::with_cache(cache::DiskCache::with_overrides(
        cache_dir.clone(),
        Some("0.0.0-other".to_owned()),
        None,
    ));
    load(&mut other_version, "counter", REPEAT).unwrap();
    assert_eq!(other_version.compilations(), 1);

    let mut other_config = WasmHost::with_cache(cache::DiskCache::with_overrides(
        cache_dir.clone(),
        None,
        Some([0xAB; 32]),
    ));
    load(&mut other_config, "counter", REPEAT).unwrap();
    assert_eq!(other_config.compilations(), 1);

    let default_engine = engine().unwrap();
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
        cache::engine_config_hash(&default_engine),
        cache::engine_config_hash(&alt_compile_engine)
    );
    let mut alt_compile_host = WasmHost::with_engine_and_cache(
        alt_compile_engine,
        cache::DiskCache::new(cache_dir.clone()),
    );
    load(&mut alt_compile_host, "counter", REPEAT).unwrap();
    assert_eq!(alt_compile_host.compilations(), 1);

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
        cache::engine_config_hash(&default_engine),
        cache::engine_config_hash(&alt_runtime_engine)
    );
    let mut alt_runtime_host =
        WasmHost::with_engine_and_cache(alt_runtime_engine, cache::DiskCache::new(cache_dir));
    load(&mut alt_runtime_host, "counter", REPEAT).unwrap();
    assert_eq!(alt_runtime_host.compilations(), 1);
}

#[test]
fn truncated_and_tampered_cache_files_fall_back_to_compiling_and_replace_entry() {
    let dir = tempfile::tempdir().unwrap();
    let cache_dir = dir.path().join("wasm");
    let bytes = wat::parse_str(REPEAT).unwrap();
    let info = descriptor("counter", &bytes);

    let mut first = WasmHost::with_cache_dir(cache_dir.clone());
    first
        .load(PackSource {
            info: info.clone(),
            version: Version::new(2, 0, 0),
            bytes: &bytes,
        })
        .unwrap();
    assert_eq!(first.compilations(), 1);
    let entry_path = first
        .cache
        .as_ref()
        .unwrap()
        .entry_path(first.engine().unwrap(), &info.content_hash);
    let original = std::fs::read(&entry_path).unwrap();
    assert!(original.len() > 100);

    // Truncated cache file falls back to compiling and is replaced.
    std::fs::write(&entry_path, &original[..original.len() / 2]).unwrap();
    let mut after_truncation = WasmHost::with_cache_dir(cache_dir.clone());
    after_truncation
        .load(PackSource {
            info: info.clone(),
            version: Version::new(2, 0, 0),
            bytes: &bytes,
        })
        .unwrap();
    assert_eq!(after_truncation.compilations(), 1);
    assert_eq!(run_counter(&after_truncation).result, Ok(17));

    // A subsequent load hits the replaced entry without compiling.
    let mut after_repair = WasmHost::with_cache_dir(cache_dir.clone());
    after_repair
        .load(PackSource {
            info: info.clone(),
            version: Version::new(2, 0, 0),
            bytes: &bytes,
        })
        .unwrap();
    assert_eq!(after_repair.compilations(), 0);
    assert_eq!(run_counter(&after_repair).result, Ok(17));

    // Tampered payload byte is rejected before deserialization, recompiled, and replaced.
    let mut tampered = std::fs::read(&entry_path).unwrap();
    let last = tampered.len() - 1;
    tampered[last] ^= 0xFF;
    std::fs::write(&entry_path, &tampered).unwrap();
    let mut after_tamper = WasmHost::with_cache_dir(cache_dir.clone());
    after_tamper
        .load(PackSource {
            info: info.clone(),
            version: Version::new(2, 0, 0),
            bytes: &bytes,
        })
        .unwrap();
    assert_eq!(after_tamper.compilations(), 1);
    assert_eq!(run_counter(&after_tamper).result, Ok(17));

    // Truncated header (< 80 bytes) and bad magic also fall back and are replaced.
    for corrupt in [b"short".as_slice(), &[0u8; 100]] {
        std::fs::write(&entry_path, corrupt).unwrap();
        let mut after_corrupt = WasmHost::with_cache_dir(cache_dir.clone());
        after_corrupt
            .load(PackSource {
                info: info.clone(),
                version: Version::new(2, 0, 0),
                bytes: &bytes,
            })
            .unwrap();
        assert_eq!(after_corrupt.compilations(), 1);
    }

    let mut after_tamper_repair = WasmHost::with_cache_dir(cache_dir);
    after_tamper_repair
        .load(PackSource {
            info,
            version: Version::new(2, 0, 0),
            bytes: &bytes,
        })
        .unwrap();
    assert_eq!(after_tamper_repair.compilations(), 0);
}

#[test]
fn refused_pack_is_never_cached_and_symlink_cache_entry_is_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let cache_dir = dir.path().join("wasm");
    let mut host = WasmHost::with_cache_dir(cache_dir.clone());
    let forbidden =
        "(component (import \"wasi:clocks/wall-clock@0.2.0\" (instance (export \"now\" (func)))))";
    assert!(load(&mut host, "forbidden", forbidden).is_err());
    assert!(
        !cache_dir.exists(),
        "refused pack must not write a cache entry"
    );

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
        let mut seed = WasmHost::with_cache_dir(target_dir.path().join("wasm"));
        seed.load(PackSource {
            info: info.clone(),
            version: Version::new(2, 0, 0),
            bytes: &bytes,
        })
        .unwrap();
        let target_file = seed
            .cache
            .as_ref()
            .unwrap()
            .entry_path(seed.engine().unwrap(), &info.content_hash);
        let link_path = cache::DiskCache::new(cache_dir.clone())
            .entry_path(seed.engine().unwrap(), &info.content_hash);
        std::os::unix::fs::symlink(&target_file, &link_path).unwrap();

        let mut symlink_host = WasmHost::with_cache_dir(cache_dir);
        symlink_host
            .load(PackSource {
                info,
                version: Version::new(2, 0, 0),
                bytes: &bytes,
            })
            .unwrap();
        assert_eq!(symlink_host.compilations(), 1);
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

    let mut seed = WasmHost::with_cache_dir(cache_dir.clone());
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
    let eng = seed.engine().unwrap();
    let cache_handle = seed.cache.as_ref().unwrap();
    let target_path = cache_handle.entry_path(eng, &info.content_hash);
    let other_path = cache_handle.entry_path(eng, &other_info.content_hash);

    // Mismatched envelope key digest falls back to compiling and replaces the entry.
    let other_entry = std::fs::read(&other_path).unwrap();
    std::fs::write(&target_path, &other_entry).unwrap();
    let mut after_mismatch = WasmHost::with_cache_dir(cache_dir.clone());
    after_mismatch
        .load(PackSource {
            info: info.clone(),
            version: Version::new(2, 0, 0),
            bytes: &bytes,
        })
        .unwrap();
    assert_eq!(after_mismatch.compilations(), 1);
    assert_eq!(run_counter(&after_mismatch).result, Ok(17));

    // Valid envelope wrapping non-CWASM payload triggers Component::deserialize error fallback.
    cache_handle
        .write_raw_envelope(eng, &info.content_hash, b"not-a-valid-cwasm-payload")
        .unwrap();
    let mut after_deserialize_err = WasmHost::with_cache_dir(cache_dir.clone());
    after_deserialize_err
        .load(PackSource {
            info: info.clone(),
            version: Version::new(2, 0, 0),
            bytes: &bytes,
        })
        .unwrap();
    assert_eq!(after_deserialize_err.compilations(), 1);
    assert_eq!(run_counter(&after_deserialize_err).result, Ok(17));

    let mut after_repair = WasmHost::with_cache_dir(cache_dir.clone());
    after_repair
        .load(PackSource {
            info: info.clone(),
            version: Version::new(2, 0, 0),
            bytes: &bytes,
        })
        .unwrap();
    assert_eq!(after_repair.compilations(), 0);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&target_path, std::fs::Permissions::from_mode(0o000)).unwrap();
        let mut after_unreadable = WasmHost::with_cache_dir(cache_dir.clone());
        after_unreadable
            .load(PackSource {
                info: info.clone(),
                version: Version::new(2, 0, 0),
                bytes: &bytes,
            })
            .unwrap();
        assert_eq!(after_unreadable.compilations(), 1);
        assert_eq!(run_counter(&after_unreadable).result, Ok(17));

        let mut after_replace = WasmHost::with_cache_dir(cache_dir);
        after_replace
            .load(PackSource {
                info,
                version: Version::new(2, 0, 0),
                bytes: &bytes,
            })
            .unwrap();
        assert_eq!(after_replace.compilations(), 0);
    }
}

#[cfg(unix)]
#[test]
fn unsafe_and_unwritable_cache_directories_fail_closed() {
    use std::os::unix::fs::PermissionsExt;

    // A group/world-writable cache directory fails closed: neither written nor read.
    let shared_dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(shared_dir.path(), std::fs::Permissions::from_mode(0o777)).unwrap();
    let mut first = WasmHost::with_cache_dir(shared_dir.path().to_path_buf());
    load(&mut first, "counter", REPEAT).unwrap();
    assert_eq!(first.compilations(), 1);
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
    let mut readonly_host = WasmHost::with_cache_dir(readonly_dir.path().to_path_buf());
    load(&mut readonly_host, "counter", REPEAT).unwrap();
    assert_eq!(readonly_host.compilations(), 1);
    assert_eq!(run_counter(&readonly_host).result, Ok(17));
    std::fs::set_permissions(readonly_dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();

    // A group/world-writable file inside a safe directory is ignored and atomically replaced.
    let private_dir = tempfile::tempdir().unwrap();
    let cache_dir = private_dir.path().join("wasm");
    let bytes = wat::parse_str(REPEAT).unwrap();
    let info = descriptor("counter", &bytes);
    let mut seed = WasmHost::with_cache_dir(cache_dir.clone());
    seed.load(PackSource {
        info: info.clone(),
        version: Version::new(2, 0, 0),
        bytes: &bytes,
    })
    .unwrap();
    let entry_path = seed
        .cache
        .as_ref()
        .unwrap()
        .entry_path(seed.engine().unwrap(), &info.content_hash);
    std::fs::set_permissions(&entry_path, std::fs::Permissions::from_mode(0o666)).unwrap();
    let mut reload = WasmHost::with_cache_dir(cache_dir);
    reload
        .load(PackSource {
            info,
            version: Version::new(2, 0, 0),
            bytes: &bytes,
        })
        .unwrap();
    assert_eq!(reload.compilations(), 1);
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
                let mut host = WasmHost::with_cache_dir(cache_dir.clone());
                host.load(PackSource {
                    info: info.clone(),
                    version: Version::new(2, 0, 0),
                    bytes: &bytes,
                })
                .unwrap();
                run_counter(&host)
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
                let mut host = WasmHost::with_cache_dir(cache_dir.clone());
                host.load(PackSource {
                    info: info.clone(),
                    version: Version::new(2, 0, 0),
                    bytes: &bytes,
                })
                .unwrap();
                assert_eq!(host.compilations(), 0);
                let run = run_counter(&host);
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
    let mut host = WasmHost::default();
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
        host.engine().is_none(),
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

    load(&mut host, "counter", REPEAT).unwrap();
    assert!(matches!(
        load(&mut host, "counter", REPEAT),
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
        host.evaluate("missing", &empty_class, &|| true),
        Err(CallError::Cancelled)
    );
    assert_eq!(
        host.evaluate("missing", &empty_class, &|| false),
        Err(CallError::Failed(PluginFailure::NotLoaded(
            "missing".into()
        )))
    );
    assert_eq!(
        host.evaluate("counter", &empty_class, &|| false),
        Ok(PluginOutput::default())
    );
}
