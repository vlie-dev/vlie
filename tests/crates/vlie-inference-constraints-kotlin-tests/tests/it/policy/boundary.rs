// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Kotlin policy stands on the shared engine alone.

/// The Kotlin rules use no rule of Java's, and the shared reduction uses no
/// rule of either language, so a change to one language's rules can't change
/// what the other infers.
#[test]
fn no_java_only_rule_is_reachable_from_the_kotlin_policy() {
    macro_rules! sources {
        ($krate:literal: $($file:literal),+ $(,)?) => {
            [$((
                concat!($krate, "/src/", $file),
                include_str!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../../crates/infer/", $krate, "/src/", $file
                )),
            )),+]
        };
    }
    const JAVA: [&str; 5] = [
        "crate::java",
        "infer::java",
        "java::",
        "JavaPolicy",
        "Lang::Java",
    ];
    const KOTLIN: [&str; 4] = ["crate::kotlin", "infer::kotlin", "kotlin::", "KotlinPolicy"];
    let kotlin = sources!("vlie-inference-constraints-kotlin":
        "lib.rs",
        "bounds_check.rs",
        "capture/contradiction.rs",
        "capture/mod.rs",
        "capture/step.rs",
        "completion.rs",
        "forks.rs",
        "ground.rs",
        "literal.rs",
        "nullable.rs",
        "only_input.rs",
        "policy.rs",
        "readiness.rs",
        "reduction.rs",
        "resolution.rs",
        "self_type.rs",
    );
    let shared = sources!("vlie-inference-constraints":
        "constraints/capture.rs",
        "constraints/containment.rs",
        "constraints/mod.rs",
        "constraints/resolve.rs",
        "constraints/star_bound.rs",
        "constraints/type_variable.rs",
    );
    for (name, source) in kotlin.into_iter().chain(shared) {
        for forbidden in JAVA {
            assert!(!source.contains(forbidden), "{name} names `{forbidden}`");
        }
    }
    for (name, source) in shared {
        for forbidden in KOTLIN {
            assert!(!source.contains(forbidden), "{name} names `{forbidden}`");
        }
    }
}
