// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

/// REQ-9766: `vlie-inference-constraints-kotlin` imports nothing from `vlie-inference-constraints::java`,
/// and the neutral module `vlie-inference-constraints::constraints` imports neither
/// language policy, so no Java-only rule is reachable from `KotlinPolicy`.
#[test]
fn no_java_only_rule_is_reachable_from_the_kotlin_policy() {
    let kotlin = include_str!("lib.rs");
    let (policy, _) = kotlin
        .split_once("#[cfg(test)]")
        .expect("the test module follows the policy");
    let readiness_src = include_str!("readiness.rs");
    let (readiness_impl, _) = readiness_src
        .split_once("#[cfg(test)]")
        .expect("the test module follows the readiness helper");
    let completion_src = include_str!("completion.rs");
    let completion_impl = completion_src
        .split_once("#[cfg(test)]")
        .map_or(completion_src, |(head, _)| head);
    let direction_src = include_str!("direction.rs");
    let direction_impl = direction_src
        .split_once("#[cfg(test)]")
        .map_or(direction_src, |(head, _)| head);
    let literal_src = include_str!("literal.rs");
    let literal_impl = literal_src
        .split_once("#[cfg(test)]")
        .map_or(literal_src, |(head, _)| head);
    let bounds_check_src = include_str!("bounds_check.rs");
    let bounds_check_impl = bounds_check_src
        .split_once("#[cfg(test)]")
        .map_or(bounds_check_src, |(head, _)| head);
    let capture_mod_src = include_str!("capture/mod.rs");
    let capture_mod_impl = capture_mod_src
        .split_once("#[cfg(test)]")
        .map_or(capture_mod_src, |(head, _)| head);
    let capture_contradiction_src = include_str!("capture/contradiction.rs");
    let capture_contradiction_impl = capture_contradiction_src
        .split_once("#[cfg(test)]")
        .map_or(capture_contradiction_src, |(head, _)| head);
    let capture_step_src = include_str!("capture/step.rs");
    let capture_step_impl = capture_step_src
        .split_once("#[cfg(test)]")
        .map_or(capture_step_src, |(head, _)| head);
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
            include_str!("../../vlie-inference-constraints/src/constraints/mod.rs"),
        ),
        (
            "vlie-inference-constraints/src/constraints/resolve.rs",
            include_str!("../../vlie-inference-constraints/src/constraints/resolve.rs"),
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
