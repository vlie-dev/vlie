// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_extension_wasm::admission::{AdmissionError, check};

fn inspect(wat: &str) -> Result<(), AdmissionError> {
    check(&wat::parse_str(wat).unwrap())
}

#[test]
fn component_admission_distinguishes_binary_errors_from_core_modules() {
    assert!(matches!(inspect("(module)"), Err(AdmissionError::NotComponent)));
    assert!(inspect("(component)").is_ok());

    let valid = wat::parse_str("(component (component) (instance (instantiate 0)))").unwrap();
    // Every proper prefix of the mandatory eight-byte header is invalid.
    for size in 0..8 {
        assert!(matches!(check(&valid[..size]), Err(AdmissionError::Binary(_))));
    }
    let mut invalid = valid;
    invalid[0] ^= 0x80;
    assert!(matches!(check(&invalid), Err(AdmissionError::Binary(_))));
}

#[test]
fn component_admission_applies_container_depth_to_modules_and_components() {
    let components = |depth: usize| format!("{}{}", "(component ".repeat(depth), ")".repeat(depth));
    assert!(inspect(&components(64)).is_ok());
    assert!(matches!(inspect(&components(65)), Err(AdmissionError::Container)));

    let with_module = |depth: usize| {
        format!("{}(core module){}", "(component ".repeat(depth), ")".repeat(depth))
    };
    assert!(inspect(&with_module(63)).is_ok());
    assert!(matches!(inspect(&with_module(64)), Err(AdmissionError::Container)));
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
            format!("(component (core module (func {}) (func {})))", body(depth), body(depth))
        };
        assert!(inspect(&component(256)).is_ok(), "{opening}");
        assert!(matches!(inspect(&component(257)), Err(AdmissionError::Expression)), "{opening}");
    }
    // Adjacent blocks and the second arm of an if do not increase nesting.
    for independent in ["block end ", "try delegate 0 "] {
        let blocks = independent.repeat(257);
        assert!(inspect(&format!("(component (core module (func {blocks})))")).is_ok(), "{independent}");
    }
    let branch = format!("i32.const 0 if {} else {} end", "block ".repeat(255) + &"end ".repeat(255), "block ".repeat(255) + &"end ".repeat(255));
    assert!(inspect(&format!("(component (core module (func {branch})))")).is_ok());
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
        let component = |count: usize| format!("(component {definition} {})", instance.repeat(count));
        assert!(inspect(&component(127)).is_ok(), "{instance}");
        assert!(matches!(inspect(&component(128)), Err(AdmissionError::Instances)), "{instance}");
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
    assert!(inspect(&component(0)).is_ok());
    assert!(inspect(&component(30)).is_ok());
    assert!(matches!(inspect(&component(31)), Err(AdmissionError::ExpandedBytes)));
}

#[test]
fn component_admission_rejects_unresolvable_component_targets() {
    // The binary reader handles numeric indices before Wasmtime's validator.
    assert!(matches!(inspect("(component (instance (instantiate 0)))"), Err(AdmissionError::Unresolved)));
    assert!(inspect("(component (component) (instance (instantiate 0)))").is_ok());
    assert!(matches!(inspect("(component (component) (instance (instantiate 1)))"), Err(AdmissionError::Unresolved)));

    let alias = |index: u32| {
        format!("(component (component $leaf) (component $use (alias outer 1 {index} (component $up)) (instance (instantiate $up))) (instance (instantiate $use)))")
    };
    assert!(inspect(&alias(0)).is_ok());
    assert!(matches!(inspect(&alias(2)), Err(AdmissionError::Unresolved)));
    let out_of_scope = "(component (component $leaf) (component $use (alias outer 2 0 (component $up)) (instance (instantiate $up))) (instance (instantiate $use)))";
    assert!(matches!(inspect(out_of_scope), Err(AdmissionError::Unresolved)));

    let exported = |name: &str, instance: u32| {
        format!("(component (component $leaf) (instance (export \"leaf\" (component $leaf))) (alias export {instance} \"{name}\" (component $up)) (instance (instantiate $up)))")
    };
    assert!(inspect(&exported("leaf", 0)).is_ok());
    assert!(matches!(inspect(&exported("missing", 0)), Err(AdmissionError::Unresolved)));
    assert!(matches!(inspect(&exported("leaf", 1)), Err(AdmissionError::Unresolved)));
}

#[test]
fn component_admission_tracks_exported_instances_passed_as_arguments() {
    let graph = |instances: usize| {
        format!("(component
            (component $leaf)
            (instance $bundle (export \"leaf\" (component $leaf)))
            (component $wrapper (type $c (component))
              (import \"bundle\" (instance $input (export \"leaf\" (component (type $c)))))
              (alias export $input \"leaf\" (component $alias))
              {})
            (instance (instantiate $wrapper (with \"bundle\" (instance $bundle)))))",
            "(instance (instantiate $alias))".repeat(instances))
    };
    // Root, synthetic bundle and wrapper each occupy one instance.
    assert!(inspect(&graph(125)).is_ok());
    assert!(matches!(inspect(&graph(126)), Err(AdmissionError::Instances)));
}

#[test]
fn component_admission_restricts_root_import_names_versions_and_kinds() {
    for interface in ["types", "semantic"] {
        for version in ["2.0.0", "2.0.9", "2.0.0+build"] {
            let name = format!("vlie:ext/{interface}@{version}");
            assert!(inspect(&format!("(component (import \"{name}\" (instance)))")).is_ok(), "{name}");
        }
        for version in ["1.0.0", "2.1.0", "3.0.0", "2.0.0-alpha.1", "bad"] {
            let name = format!("vlie:ext/{interface}@{version}");
            assert!(matches!(inspect(&format!("(component (import \"{name}\" (instance)))")), Err(AdmissionError::Import(rejected)) if rejected == name));
        }
    }
    for name in ["vlie:ext/types", "ext", "vlie:ext/unknown@2.0.0"] {
        assert!(matches!(inspect(&format!("(component (import \"{name}\" (instance)))")), Err(AdmissionError::Import(rejected)) if rejected == name));
    }
    // Even an accepted name must describe an instance at the root.
    for signature in ["(func)", "(component)"] {
        assert!(matches!(inspect(&format!("(component (import \"vlie:ext/types@2.0.0\" {signature}))")), Err(AdmissionError::Import(rejected)) if rejected == "vlie:ext/types@2.0.0"));
    }
}
