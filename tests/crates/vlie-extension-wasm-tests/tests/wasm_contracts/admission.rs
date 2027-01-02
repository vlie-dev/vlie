// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_extension_wasm::LoadError;

use crate::host::{ObservedHost, pack_source};

fn assert_admitted(wat: &str) {
    let mut host = ObservedHost::default();
    let result = host.load_wat("pack", wat);
    // These cases pin the pre-compilation parser boundary. A binary may
    // reach the engine but fail its subsequent Wasm feature or type check
    // (for example legacy exception instructions or import version names).
    assert!(host.engine_was_initialized(), "{wat}: {result:?}");
}

fn assert_refusal(bytes: &[u8], reason_prefix: &str) {
    let mut host = ObservedHost::default();
    let error = host.load(pack_source("pack", bytes)).unwrap_err();
    assert!(
        matches!(&error, LoadError::Component { pack, reason } if pack == "pack" && reason.starts_with(reason_prefix)),
        "{error}"
    );
    assert!(!host.engine_was_initialized(), "{error}");
}

fn assert_wat_refusal(wat: &str, reason_prefix: &str) {
    assert_refusal(&wat::parse_str(wat).unwrap(), reason_prefix);
}

#[test]
fn component_admission_distinguishes_binary_errors_from_core_modules() {
    assert_wat_refusal(
        "(module)",
        "expected a WebAssembly component, not a core module",
    );
    assert_admitted("(component)");

    let valid = wat::parse_str("(component (component) (instance (instantiate 0)))").unwrap();
    // Every proper prefix of the mandatory eight-byte header is invalid.
    for size in 0..8 {
        assert_refusal(&valid[..size], "invalid WebAssembly binary:");
    }
    let mut invalid = valid;
    invalid[0] ^= 0x80;
    assert_refusal(&invalid, "invalid WebAssembly binary:");
}

#[test]
fn component_admission_applies_container_depth_to_modules_and_components() {
    let components = |depth: usize| format!("{}{}", "(component ".repeat(depth), ")".repeat(depth));
    assert_admitted(&components(64));
    assert_wat_refusal(&components(65), "component nesting exceeds 64 levels");

    let with_module = |depth: usize| {
        format!(
            "{}(core module){}",
            "(component ".repeat(depth),
            ")".repeat(depth)
        )
    };
    assert_admitted(&with_module(63));
    assert_wat_refusal(&with_module(64), "component nesting exceeds 64 levels");
}

#[test]
fn component_admission_counts_structured_expression_depth_in_each_function() {
    for (opening, closing) in [
        ("block ", "end "),
        ("loop ", "end "),
        ("i32.const 0 if ", "end "),
        ("try ", "catch_all end "),
        ("try_table ", "end "),
    ] {
        let body = |depth: usize| format!("{}{}", opening.repeat(depth), closing.repeat(depth));
        let component = |depth: usize| {
            format!(
                "(component (core module (func {}) (func {})))",
                body(depth),
                body(depth)
            )
        };
        assert_admitted(&component(256));
        assert_wat_refusal(&component(257), "expression nesting exceeds 256 levels");
    }
    // Adjacent blocks and the second arm of an if do not increase nesting.
    for independent in ["block end ", "try delegate 0 "] {
        let blocks = independent.repeat(257);
        assert_admitted(&format!("(component (core module (func {blocks})))"));
    }
    let branch = format!(
        "i32.const 0 if {} else {} end",
        "block ".repeat(255) + &"end ".repeat(255),
        "block ".repeat(255) + &"end ".repeat(255)
    );
    assert_admitted(&format!("(component (core module (func {branch})))"));
}

#[test]
fn component_admission_counts_root_and_synthetic_instances_at_exact_limit() {
    // The limit counts each component instance whether instantiated or built
    // from exports, and every core instance, in addition to the root.
    for (definition, instance) in [
        ("(component $unit)", "(instance (instantiate $unit))"),
        ("(core module $unit)", "(core instance (instantiate $unit))"),
        ("", "(instance)"),
        ("", "(core instance)"),
    ] {
        let component =
            |count: usize| format!("(component {definition} {})", instance.repeat(count));
        assert_admitted(&component(127));
        assert_wat_refusal(&component(128), "expanded instance count exceeds 128");
    }
}

#[test]
fn component_admission_counts_repeated_bytes_only_for_instantiated_definitions() {
    let component = |count: usize| {
        format!(
            "(component (component $unit (core module (data \"{}\"))) {})",
            "x".repeat(256 * 1024),
            "(instance (instantiate $unit))".repeat(count),
        )
    };
    // Thirty-one copies plus the root already consume 8 MiB of data, and
    // the encoded declarations add a few more bytes. Thirty copies fit.
    assert_admitted(&component(0));
    assert_admitted(&component(30));
    assert_wat_refusal(
        &component(31),
        "expanded component input exceeds 8388608 bytes",
    );
}

#[test]
fn component_admission_rejects_unresolvable_component_targets() {
    // The binary reader handles numeric indices before Wasmtime's validator.
    assert_wat_refusal(
        "(component (instance (instantiate 0)))",
        "component instantiation target cannot be resolved from the admitted binary",
    );
    assert_admitted("(component (component) (instance (instantiate 0)))");
    assert_wat_refusal(
        "(component (component) (instance (instantiate 1)))",
        "component instantiation target cannot be resolved from the admitted binary",
    );

    let alias = |index: u32| {
        format!(
            "(component (component $leaf) (component $use (alias outer 1 {index} (component $up)) (instance (instantiate $up))) (instance (instantiate $use)))"
        )
    };
    assert_admitted(&alias(0));
    assert_wat_refusal(
        &alias(2),
        "component instantiation target cannot be resolved from the admitted binary",
    );
    let out_of_scope = "(component (component $leaf) (component $use (alias outer 2 0 (component $up)) (instance (instantiate $up))) (instance (instantiate $use)))";
    assert_wat_refusal(
        out_of_scope,
        "component instantiation target cannot be resolved from the admitted binary",
    );

    let exported = |name: &str, instance: u32| {
        format!(
            "(component (component $leaf) (instance (export \"leaf\" (component $leaf))) (alias export {instance} \"{name}\" (component $up)) (instance (instantiate $up)))"
        )
    };
    assert_admitted(&exported("leaf", 0));
    assert_wat_refusal(
        &exported("missing", 0),
        "component instantiation target cannot be resolved from the admitted binary",
    );
    assert_wat_refusal(
        &exported("leaf", 1),
        "component instantiation target cannot be resolved from the admitted binary",
    );
}

#[test]
fn component_admission_tracks_exported_instances_passed_as_arguments() {
    let graph = |instances: usize| {
        format!(
            "(component
            (component $leaf)
            (instance $bundle (export \"leaf\" (component $leaf)))
            (component $wrapper (type $c (component))
              (import \"bundle\" (instance $input (export \"leaf\" (component (type $c)))))
              (alias export $input \"leaf\" (component $alias))
              {})
            (instance (instantiate $wrapper (with \"bundle\" (instance $bundle)))))",
            "(instance (instantiate $alias))".repeat(instances)
        )
    };
    // Root, synthetic bundle and wrapper each occupy one instance.
    assert_admitted(&graph(125));
    assert_wat_refusal(&graph(126), "expanded instance count exceeds 128");
}

#[test]
fn component_admission_restricts_root_import_names_versions_and_kinds() {
    for interface in ["types", "semantic"] {
        for version in ["2.0.0", "2.0.9", "2.0.0+build"] {
            let name = format!("vlie:ext/{interface}@{version}");
            assert_admitted(&format!("(component (import \"{name}\" (instance)))"));
        }
        for version in ["1.0.0", "2.1.0", "3.0.0", "2.0.0-alpha.1", "bad"] {
            let name = format!("vlie:ext/{interface}@{version}");
            assert_wat_refusal(
                &format!("(component (import \"{name}\" (instance)))"),
                &format!("refused import `{name}`"),
            );
        }
    }
    for name in ["vlie:ext/types", "ext", "vlie:ext/unknown@2.0.0"] {
        assert_wat_refusal(
            &format!("(component (import \"{name}\" (instance)))"),
            &format!("refused import `{name}`"),
        );
    }
    // Even an accepted name must describe an instance at the root.
    for signature in ["(func)", "(component)"] {
        assert_wat_refusal(
            &format!("(component (import \"vlie:ext/types@2.0.0\" {signature}))"),
            "refused import `vlie:ext/types@2.0.0`",
        );
    }
}
