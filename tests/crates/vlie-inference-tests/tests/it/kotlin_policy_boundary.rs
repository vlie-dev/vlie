// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

/// REQ-9766: `vlie-inference-constraints-kotlin` imports nothing from `vlie-inference-constraints::java`,
/// and the neutral module `vlie-inference-constraints::constraints` imports neither
/// language policy, so no Java-only rule is reachable from `KotlinPolicy`.
#[test]
fn no_java_only_rule_is_reachable_from_the_kotlin_policy() {
    let kotlin = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../crates/infer/vlie-inference-constraints-kotlin/src/lib.rs"
    ));
    let policy = kotlin;
    let readiness_src = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../crates/infer/vlie-inference-constraints-kotlin/src/readiness.rs"
    ));
    let readiness_impl = readiness_src;
    let completion_src = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../crates/infer/vlie-inference-constraints-kotlin/src/completion.rs"
    ));
    let completion_impl = completion_src;
    let direction_src = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../crates/infer/vlie-inference-constraints-kotlin/src/direction.rs"
    ));
    let direction_impl = direction_src;
    let literal_src = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../crates/infer/vlie-inference-constraints-kotlin/src/literal.rs"
    ));
    let literal_impl = literal_src;
    let bounds_check_src = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../crates/infer/vlie-inference-constraints-kotlin/src/bounds_check.rs"
    ));
    let bounds_check_impl = bounds_check_src;
    let capture_mod_src = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../crates/infer/vlie-inference-constraints-kotlin/src/capture/mod.rs"
    ));
    let capture_mod_impl = capture_mod_src;
    let capture_contradiction_src = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../crates/infer/vlie-inference-constraints-kotlin/src/capture/contradiction.rs"
    ));
    let capture_contradiction_impl = capture_contradiction_src;
    let capture_step_src = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../crates/infer/vlie-inference-constraints-kotlin/src/capture/step.rs"
    ));
    let capture_step_impl = capture_step_src;
    for (name, src) in [
        ("vlie-inference-constraints-kotlin/src/lib.rs", policy),
        (
            "vlie-inference-constraints-kotlin/src/readiness.rs",
            readiness_impl,
        ),
        (
            "vlie-inference-constraints-kotlin/src/completion.rs",
            completion_impl,
        ),
        (
            "vlie-inference-constraints-kotlin/src/direction.rs",
            direction_impl,
        ),
        (
            "vlie-inference-constraints-kotlin/src/literal.rs",
            literal_impl,
        ),
        (
            "vlie-inference-constraints-kotlin/src/bounds_check.rs",
            bounds_check_impl,
        ),
        (
            "vlie-inference-constraints-kotlin/src/capture/mod.rs",
            capture_mod_impl,
        ),
        (
            "vlie-inference-constraints-kotlin/src/capture/contradiction.rs",
            capture_contradiction_impl,
        ),
        (
            "vlie-inference-constraints-kotlin/src/capture/step.rs",
            capture_step_impl,
        ),
    ] {
        for forbidden in [
            "crate::java",
            "infer::java",
            "java::",
            "JavaPolicy",
            "Lang::Java",
        ] {
            assert!(
                !src.contains(forbidden),
                "{name} must not reference `{forbidden}`"
            );
        }
    }

    for (name, neutral) in [
        (
            "vlie-inference-constraints/src/constraints/mod.rs",
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../crates/infer/vlie-inference-constraints/src/constraints/mod.rs"
            )),
        ),
        (
            "vlie-inference-constraints/src/constraints/resolve.rs",
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../crates/infer/vlie-inference-constraints/src/constraints/resolve.rs"
            )),
        ),
    ] {
        for forbidden in [
            "crate::java",
            "infer::java",
            "java::",
            "JavaPolicy",
            "crate::kotlin",
            "infer::kotlin",
            "kotlin::",
            "KotlinPolicy",
        ] {
            assert!(
                !neutral.contains(forbidden),
                "{name} must stay language-neutral and not reference `{forbidden}`"
            );
        }
    }
}
