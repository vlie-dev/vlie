// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! WebAssembly extension admission, deterministic execution, cancellation,
//! and resource-limit contract tests.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, resume_unwind};
use std::sync::Arc;

use parking_lot::Mutex;
use semver::Version;
use sha2::{Digest, Sha256};
use tracing::field::{Field, Visit};
use tracing_subscriber::{Layer, layer::SubscriberExt};
use vlie_extension_abi::{
    Access, CallError, ClassDecl, ClassKind, ExtensionHost, ExtensionInfo, Modality,
};
use vlie_extension_wasm::{LoadError, PackSource, WasmHost};
use vlie_test_support as _;

const LOOP: &str = include_str!("fixtures/loop.wat");
const GROW: &str = include_str!("fixtures/grow.wat");
const CANCEL: &str = include_str!("fixtures/cancel.wat");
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

fn empty_class() -> ClassDecl {
    ClassDecl {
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
    }
}

/// The public host reports each invocation's fuel in its trace event.
#[derive(Clone, Default)]
struct Fuel(Arc<Mutex<Vec<u64>>>);

impl<S: tracing::Subscriber> Layer<S> for Fuel {
    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        if event.metadata().target() != "vlie_extension_wasm" {
            return;
        }
        struct Record<'a>(&'a mut Vec<u64>);
        impl Visit for Record<'_> {
            fn record_u64(&mut self, field: &Field, value: u64) {
                if field.name() == "fuel" {
                    self.0.push(value);
                }
            }
            fn record_debug(&mut self, _: &Field, _: &dyn std::fmt::Debug) {}
        }
        event.record(&mut Record(&mut self.0.lock()));
    }
}

struct ObservedCall {
    result: Result<(), CallError>,
    fuel: u64,
}

fn observed_call(host: &WasmHost, id: &str) -> ObservedCall {
    let fuel = Fuel::default();
    let subscriber = tracing_subscriber::registry().with(fuel.clone());
    let result = tracing::subscriber::with_default(subscriber, || {
        host.evaluate(id, &empty_class(), &|| false).map(|_| ())
    });
    let recorded = fuel.0.lock();
    assert_eq!(recorded.len(), 1, "one trace event for {id}");
    ObservedCall {
        result,
        fuel: recorded[0],
    }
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
    assert!(host.evaluate("allowed", &empty_class(), &|| false).is_ok());
}

#[test]
fn exhausted_calls_are_repeatable_and_other_packs_continue() {
    let mut host = WasmHost::default();
    load(&mut host, "loop", LOOP).unwrap();
    load(&mut host, "grow", GROW).unwrap();
    load(&mut host, "trap", TRAP).unwrap();
    load(&mut host, "ok", "(component)").unwrap();
    let run = |id| observed_call(&host, id);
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
        host.evaluate("cancelling", &empty_class(), &probe)
    }));
    assert!(matches!(cancelled, Err(salsa::Cancelled::Local)));
    assert_eq!(probes.get(), 2);
    probes.set(0);
    let normal = || {
        probes.set(probes.get() + 1);
        false
    };
    assert!(host.evaluate("cancelling", &empty_class(), &normal).is_ok());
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
    let bytes = vec![0; 1024 * 1024 + 1];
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
        .evaluate("multiple-memories", &empty_class(), &|| false)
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
        host.evaluate("cancelling", &empty_class(), &probe),
        Err(CallError::Cancelled)
    );
    assert_eq!(probes.get(), 2);
}

#[test]
fn excessively_nested_binary_code_is_refused_before_compilation() {
    let mut host = WasmHost::default();
    let depth = 256 + 1;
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
        16_384 + 1
    );
    load(&mut host, "table", &table).unwrap();
    for (id, reason) in [
        ("recursion", "call stack exhausted"),
        ("table", "table elements exceeded"),
    ] {
        let error = host
            .evaluate(id, &empty_class(), &|| false)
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
        include_str!("fixtures/large-import.wat"),
    )
    .unwrap();
    let run = || observed_call(&host, "large-import");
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
    load(&mut host, "data", include_str!("fixtures/data-init.wat")).unwrap();
    for _ in 0..2 {
        let run = observed_call(&host, "data");
        assert_eq!(run.result, Ok(()));
        // Wasmtime 52 charges the 16 data bytes plus two units of initialization.
        assert_eq!(run.fuel, 18);
    }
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
    let fixture = include_str!("fixtures/large-import.wat");
    // Each crossing is below its individual lift limit. The bounded sequence
    // exceeds the aggregate allowance without a long-running guest loop.
    let calls = "i32.const 0 i32.const 524288 i32.const 1100000 call $resolve ".repeat(17);
    let wat = fixture.replace(
        "i32.const 0 i32.const 1048577 i32.const 1100000 call $resolve",
        &calls,
    );
    load(&mut host, "aggregate", &wat).unwrap();
    let result = host
        .evaluate("aggregate", &empty_class(), &|| false)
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
        host.evaluate("composition", &empty_class(), &|| false)
            .is_ok()
    );
}

fn assert_entity_limit(name: &str, fixture: impl Fn(usize) -> String) {
    let mut host = WasmHost::default();
    let limit = 32;
    load(&mut host, "within", &fixture(limit)).unwrap();
    assert!(host.evaluate("within", &empty_class(), &|| false).is_ok());
    load(&mut host, name, &fixture(limit + 1)).unwrap();
    let result = host
        .evaluate(name, &empty_class(), &|| false)
        .unwrap_err()
        .to_string();
    assert!(
        result.contains(&format!("{name} count too high")),
        "{result}"
    );
}

#[test]
fn guest_memory_maximum_refusal_does_not_consume_host_allowance() {
    let mut host = WasmHost::default();
    let wat = "(component
        (core module $m
            (memory $limited 1 1)
            (memory $spare 254)
            (func $start
                i32.const 1 memory.grow $limited i32.const -1 i32.ne
                if unreachable end
                i32.const 1 memory.grow $spare i32.const 254 i32.ne
                if unreachable end)
            (start $start))
        (core instance (instantiate $m)))";
    load(&mut host, "guest-max", wat).unwrap();
    assert!(
        host.evaluate("guest-max", &empty_class(), &|| false)
            .is_ok()
    );

    let over = wat.replace("i32.const 254 i32.ne\n                if unreachable end)", "i32.const 254 i32.ne\n                if unreachable end\n                i32.const 1 memory.grow $spare drop)");
    load(&mut host, "host-max", &over).unwrap();
    let error = host
        .evaluate("host-max", &empty_class(), &|| false)
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("linear memory exceeded 16777216 bytes"),
        "{error}"
    );
}

#[test]
fn guest_table_maximum_refusal_does_not_consume_host_allowance() {
    let mut host = WasmHost::default();
    let wat = "(component
        (core module $m
            (table $limited 1 1 funcref)
            (table $spare 16382 funcref)
            (func $start
                ref.null func i32.const 1 table.grow $limited i32.const -1 i32.ne
                if unreachable end
                ref.null func i32.const 1 table.grow $spare i32.const 16382 i32.ne
                if unreachable end)
            (start $start))
        (core instance (instantiate $m)))";
    load(&mut host, "guest-max", wat).unwrap();
    assert!(
        host.evaluate("guest-max", &empty_class(), &|| false)
            .is_ok()
    );

    let over = wat.replace("i32.const 16382 i32.ne\n                if unreachable end)", "i32.const 16382 i32.ne\n                if unreachable end\n                ref.null func i32.const 1 table.grow $spare drop)");
    load(&mut host, "host-max", &over).unwrap();
    let error = host
        .evaluate("host-max", &empty_class(), &|| false)
        .unwrap_err();
    assert!(
        error.to_string().contains("table elements exceeded 16384"),
        "{error}"
    );
}

#[test]
fn aggregate_table_elements_are_charged_at_exact_limit() {
    let mut host = WasmHost::default();
    for (count, allowed) in [(8192, true), (8193, false)] {
        let source = format!(
            "(component (core module $m (table {count} funcref)) (core instance (instantiate $m)) (core instance (instantiate $m)))"
        );
        let id = count.to_string();
        load(&mut host, &id, &source).unwrap();
        let result = host.evaluate(&id, &empty_class(), &|| false);
        if allowed {
            assert!(result.is_ok());
        } else {
            assert!(
                result
                    .unwrap_err()
                    .to_string()
                    .contains("table elements exceeded 16384")
            );
        }
    }
}

#[test]
fn host_final_cancellation_precedes_guest_trap_and_discards_successful_output() {
    let mut host = WasmHost::default();
    load(&mut host, "ok", "(component)").unwrap();
    load(&mut host, "trap", TRAP).unwrap();
    for id in ["ok", "trap"] {
        let probes = Cell::new(0);
        let probe = || {
            probes.set(probes.get() + 1);
            probes.get() == 2
        };
        assert_eq!(
            host.evaluate(id, &empty_class(), &probe),
            Err(CallError::Cancelled)
        );
        assert_eq!(probes.get(), 2);
    }
    assert!(host.evaluate("ok", &empty_class(), &|| false).is_ok());
    let error = host
        .evaluate("trap", &empty_class(), &|| false)
        .unwrap_err();
    assert!(error.to_string().contains("unreachable"), "{error}");
}

#[test]
fn load_refusals_preserve_descriptor_order_and_leave_no_partial_pack() {
    let mut host = WasmHost::default();
    load(&mut host, "first", "(component)").unwrap();
    // Valid binary structure with an invalid function index reaches validation
    // after admission. Neither its descriptor nor a partial instance is kept.
    let broken = "(component (core module (func call 1)))";
    let failure = load(&mut host, "second", broken).unwrap_err();
    assert!(matches!(failure, LoadError::Component { pack, .. } if pack == "second"));
    assert_eq!(host.extensions().len(), 1);
    assert_eq!(host.extensions()[0].id.as_str(), "first");
    load(&mut host, "second", "(component)").unwrap();
    assert_eq!(
        host.extensions()
            .iter()
            .map(|info| info.id.as_str())
            .collect::<Vec<_>>(),
        ["first", "second"]
    );
    for id in ["first", "second"] {
        assert!(host.evaluate(id, &empty_class(), &|| false).is_ok());
    }
}

#[test]
fn component_admission_accepts_the_exact_source_byte_limit() {
    fn padded_component(size: usize) -> Vec<u8> {
        let mut bytes = wat::parse_str("(component)").unwrap();
        // A custom section's id takes one byte and its size takes three LEB128
        // bytes at this boundary. The first two payload bytes name the section.
        let length = size - bytes.len() - 4;
        let mut remaining = u32::try_from(length).unwrap();
        bytes.push(0);
        while remaining >= 128 {
            bytes.push(u8::try_from(remaining & 127).unwrap() | 128);
            remaining >>= 7;
        }
        bytes.push(u8::try_from(remaining).unwrap());
        bytes.extend([1, b'p']);
        bytes.resize(size, 0);
        bytes
    }

    let mut host = WasmHost::default();
    let inclusive = padded_component(1024 * 1024);
    host.load(PackSource {
        info: descriptor("inclusive", &inclusive),
        version: Version::new(2, 0, 0),
        bytes: &inclusive,
    })
    .unwrap();
    assert!(
        host.evaluate("inclusive", &empty_class(), &|| false)
            .is_ok()
    );

    let excessive = padded_component(1024 * 1024 + 1);
    let error = host
        .load(PackSource {
            info: descriptor("excessive", &excessive),
            version: Version::new(2, 0, 0),
            bytes: &excessive,
        })
        .unwrap_err();
    assert!(matches!(error, LoadError::Size(ref pack) if pack == "excessive"));
    assert_eq!(
        error.to_string(),
        "pack excessive exceeds the 1048576-byte component limit"
    );
    assert_eq!(host.extensions().len(), 1);
}

#[test]
fn load_refusals_preserve_the_identity_in_each_validation_error() {
    let mut host = WasmHost::default();
    let bytes = wat::parse_str("(component)").unwrap();
    load(&mut host, "first", "(component)").unwrap();
    let large = vec![0; 1024 * 1024 + 1];
    let version = Version::new(3, 0, 0);
    let duplicate = host
        .load(PackSource {
            info: descriptor("first", &bytes),
            version: version.clone(),
            bytes: &large,
        })
        .unwrap_err();
    assert!(matches!(duplicate, LoadError::Duplicate(ref id) if id == "first"));
    assert_eq!(duplicate.to_string(), "pack first is already loaded");

    let size = host
        .load(PackSource {
            info: descriptor("second", &bytes),
            version: version.clone(),
            bytes: &large,
        })
        .unwrap_err();
    assert!(matches!(size, LoadError::Size(ref id) if id == "second"));

    let mut info = descriptor("second", &bytes);
    info.content_hash[0] ^= 1;
    let digest = host
        .load(PackSource {
            info,
            version: version.clone(),
            bytes: &bytes,
        })
        .unwrap_err();
    assert!(matches!(digest, LoadError::Digest(ref id) if id == "second"));
    assert_eq!(
        digest.to_string(),
        "pack second has a different SHA-256 digest"
    );

    let incompatible = host
        .load(PackSource {
            info: descriptor("second", &bytes),
            version: version.clone(),
            bytes: &bytes,
        })
        .unwrap_err();
    assert!(
        matches!(&incompatible, LoadError::Version(id, rejected) if id == "second" && rejected == &version)
    );
    assert_eq!(
        incompatible.to_string(),
        "pack second uses an incompatible extension interface version 3.0.0"
    );
    assert_eq!(host.extensions().len(), 1);
}
