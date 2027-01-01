// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;
use vlie_sync_bazel::actions::{CompilerInputs, parse_actions};
use vlie_sync_bazel::model::AspectTarget;

#[test]
fn java_builder_flags_preserve_javac_options() {
    let arguments = [
        "--output",
        "out.jar",
        "--javacopts",
        "--source",
        "17",
        "--target=17",
        "--add-opens",
        "m/p=ALL-UNNAMED",
        "--",
        "--processors",
        "P",
    ];
    let inputs = CompilerInputs::parse(arguments.into_iter().map(str::to_owned), true);
    assert_eq!(inputs.values("--output"), ["out.jar"]);
    assert_eq!(
        inputs.values("--javacopts"),
        [
            "--source",
            "17",
            "--target=17",
            "--add-opens",
            "m/p=ALL-UNNAMED"
        ]
    );
    assert_eq!(inputs.values("--processors"), ["P"]);
}

#[test]
fn android_actions_match_the_configuration_and_sources() {
    let targets: Vec<AspectTarget> = serde_json::from_value(json!([
        {"label": "//:lib", "kind": "android_library", "srcs": [{"path": "L.java"}],
            "output_root": "bazel-out/cfg/bin"},
        {"label": "//:lib", "kind": "android_library", "srcs": [{"path": "L.java"}],
            "output_root": "bazel-out/unbuilt/bin"},
    ]))
    .unwrap();
    let graph = json!({
        "targets": [{"id": 1, "label": "//:lib"}],
        "actions": [
            {"targetId": 1, "mnemonic": "Javac", "arguments": [
                "--source_jars", "bazel-out/cfg/bin/R.srcjar",
                "--output", "bazel-out/cfg/bin/R.jar"]},
            {"targetId": 1, "mnemonic": "Javac", "arguments": [
                "--sources", "L.java", "--output", "bazel-out/cfg/bin/lib.jar"]},
        ],
    });
    let graph = parse_actions(&serde_json::to_vec(&graph).unwrap()).unwrap();
    let built = graph.actions_for(&targets[0]);
    assert_eq!(built.java.unwrap().values("--sources"), ["L.java"]);
    assert_eq!(built.auxiliary_outputs, ["bazel-out/cfg/bin/R.jar"]);
    assert!(graph.actions_for(&targets[1]).java.is_none());
}

/// The sources a Javac action compiles can come from KAPT or from source
/// archives only; the resource action comes first in both graphs.
#[test]
fn android_actions_match_generated_sources() {
    let targets: Vec<AspectTarget> = serde_json::from_value(json!([
        {"label": "//:kapt", "kind": "android_library", "srcs": [{"path": "K.kt"}]},
        {"label": "//:archive", "kind": "android_instrumentation_test",
            "generated_srcjars": [{"path": "Input.srcjar"}]},
    ]))
    .unwrap();
    let graph = json!({
        "targets": [{"id": 1, "label": "//:kapt"}, {"id": 2, "label": "//:archive"}],
        "actions": [
            {"targetId": 1, "mnemonic": "Javac", "arguments": [
                "--source_jars", "R.srcjar", "--output", "kapt-R.jar"]},
            {"targetId": 1, "mnemonic": "Javac", "arguments": [
                "--source_jars", "Kapt.srcjar", "--output", "kapt.jar"]},
            {"targetId": 1, "mnemonic": "KotlinKapt", "arguments": [
                "--sources", "K.kt", "--generated_java_srcjar", "Kapt.srcjar"]},
            {"targetId": 2, "mnemonic": "Javac", "arguments": [
                "--source_jars", "R.srcjar", "--output", "archive-R.jar"]},
            {"targetId": 2, "mnemonic": "Javac", "arguments": [
                "--source_jars", "Input.srcjar", "--output", "archive.jar"]},
        ],
    });
    let graph = parse_actions(&serde_json::to_vec(&graph).unwrap()).unwrap();
    for (target, source_jar, resource_jar) in [
        (&targets[0], "Kapt.srcjar", "kapt-R.jar"),
        (&targets[1], "Input.srcjar", "archive-R.jar"),
    ] {
        let actions = graph.actions_for(target);
        assert_eq!(actions.java.unwrap().values("--source_jars"), [source_jar]);
        assert_eq!(actions.auxiliary_outputs, [resource_jar]);
    }
}

#[test]
fn worker_equals_flag_does_not_corrupt_preceding_multivalue_flag() {
    let inputs = CompilerInputs::parse(
        [
            "--classpath",
            "a.jar",
            "--strict_java_deps=ERROR",
            "--sources",
            "Main.java",
            "--kotlin_passthrough_flags=-Xcontext-receivers",
        ]
        .into_iter()
        .map(str::to_owned),
        true,
    );
    assert_eq!(inputs.values("--classpath"), ["a.jar"]);
    assert_eq!(inputs.values("--strict_java_deps"), ["ERROR"]);
    assert_eq!(inputs.values("--sources"), ["Main.java"]);
    assert_eq!(
        inputs.values("--kotlin_passthrough_flags"),
        ["-Xcontext-receivers"]
    );
}
