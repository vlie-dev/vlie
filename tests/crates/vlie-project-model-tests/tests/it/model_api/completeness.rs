// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_project_model::ProjectConfig;

#[test]
fn path_is_within_normalizes_separators_and_boundaries() {
    assert!(ProjectConfig::path_is_within("nested/sub", "nested/sub"));
    assert!(ProjectConfig::path_is_within(
        "./nested\\sub\\src/main",
        "nested/sub/"
    ));
    assert!(!ProjectConfig::path_is_within("nested/sub2", "nested/sub"));
    assert!(!ProjectConfig::path_is_within("/nested/sub", "nested/sub"));
    assert!(!ProjectConfig::path_is_within(
        "/nested/sub/src",
        "nested/sub"
    ));
    assert!(!ProjectConfig::path_is_within("any", "."));
    assert!(!ProjectConfig::path_is_within("any", ""));
}

#[test]
fn generated_sources_incomplete_propagates_to_dependents_but_classpath_incomplete_does_not() {
    let model: ProjectConfig = serde_json::from_str(
        r#"{
            "version": 2,
            "modules": [
                {
                    "id": ":gen-lib",
                    "path": "gen-lib",
                    "source_roots": [
                        {"path": "gen-lib/src/main/kotlin", "kind": "source", "language": "kotlin"},
                        {"path": "gen-lib/src/test/kotlin", "kind": "test", "language": "kotlin"}
                    ],
                    "compilations": [
                        {
                            "name": "main",
                            "source_roots": ["gen-lib/src/main/kotlin"],
                            "scopes": ["compile"],
                            "generated_sources_incomplete": true
                        },
                        {
                            "name": "test",
                            "source_roots": ["gen-lib/src/test/kotlin"],
                            "scopes": ["test"],
                            "depends_on": ["main"]
                        }
                    ]
                },
                {
                    "id": ":consumer",
                    "path": "consumer",
                    "source_roots": [
                        {"path": "consumer/src/main/kotlin", "kind": "source", "language": "kotlin"}
                    ],
                    "module_deps": [{"id": ":gen-lib", "scope": "compile"}],
                    "compilations": [
                        {
                            "name": "main",
                            "source_roots": ["consumer/src/main/kotlin"],
                            "scopes": ["compile"]
                        }
                    ]
                },
                {
                    "id": ":transitive",
                    "path": "transitive",
                    "source_roots": [
                        {"path": "transitive/src/main/kotlin", "kind": "source", "language": "kotlin"}
                    ],
                    "compilations": [
                        {
                            "name": "main",
                            "source_roots": ["transitive/src/main/kotlin"],
                            "scopes": ["compile"],
                            "classpath": [{"module": ":consumer", "compilation": "main"}]
                        }
                    ]
                },
                {
                    "id": ":test-only-gen",
                    "path": "test-only-gen",
                    "source_roots": [
                        {"path": "test-only-gen/src/main/kotlin", "kind": "source", "language": "kotlin"},
                        {"path": "test-only-gen/src/test/kotlin", "kind": "test", "language": "kotlin"}
                    ],
                    "compilations": [
                        {
                            "name": "main",
                            "source_roots": ["test-only-gen/src/main/kotlin"],
                            "scopes": ["compile"]
                        },
                        {
                            "name": "test",
                            "source_roots": ["test-only-gen/src/test/kotlin"],
                            "scopes": ["test"],
                            "depends_on": ["main"],
                            "generated_sources_incomplete": true
                        }
                    ]
                },
                {
                    "id": ":kmp",
                    "path": "kmp",
                    "source_roots": [
                        {"path": "kmp/src/commonTest/kotlin", "kind": "test", "language": "kotlin"}
                    ],
                    "compilations": [
                        {
                            "name": "commonTest",
                            "source_roots": ["kmp/src/commonTest/kotlin"],
                            "scopes": ["commonTest"],
                            "classpath_incomplete": true
                        },
                        {
                            "name": "jvmTest",
                            "source_roots": ["kmp/src/commonTest/kotlin"],
                            "scopes": ["jvmTest"],
                            "kmp_depends_on": ["commonTest"]
                        }
                    ]
                },
                {
                    "id": ":unrelated",
                    "path": "unrelated",
                    "source_roots": [
                        {"path": "unrelated/src/main/kotlin", "kind": "source", "language": "kotlin"}
                    ],
                    "compilations": [
                        {
                            "name": "main",
                            "source_roots": ["unrelated/src/main/kotlin"],
                            "scopes": ["compile"]
                        }
                    ]
                }
            ]
        }"#,
    )
    .unwrap();

    let incomplete = model.incomplete_compilations();
    assert!(!model.is_complete());
    assert!(incomplete.contains(&(":gen-lib".into(), "main".into())));
    assert!(incomplete.contains(&(":gen-lib".into(), "test".into())));
    assert!(incomplete.contains(&(":consumer".into(), "main".into())));
    assert!(incomplete.contains(&(":transitive".into(), "main".into())));

    assert!(!incomplete.contains(&(":test-only-gen".into(), "main".into())));
    assert!(incomplete.contains(&(":test-only-gen".into(), "test".into())));

    assert!(incomplete.contains(&(":kmp".into(), "commonTest".into())));
    assert!(!incomplete.contains(&(":kmp".into(), "jvmTest".into())));

    assert!(!incomplete.contains(&(":unrelated".into(), "main".into())));
}

#[test]
fn legacy_partial_model_without_flags_marks_only_reported_compilations() {
    let model: ProjectConfig = serde_json::from_str(
        r#"{
            "version": 2,
            "failed_builds": [
                {
                    "path": ".",
                    "error": "module :broken: 2 unresolved or skipped dependencies: org.missing:a:1 (main: not found); org.missing:b:1 (testAnnotationProcessor)",
                    "unresolved_only": true
                },
                {
                    "path": "nested/sub",
                    "error": "module :child: 1 unresolved or skipped dependency: org.missing:c:1 (jvmMain)",
                    "unresolved_only": true
                }
            ],
            "modules": [
                {
                    "id": ":broken",
                    "path": "broken",
                    "source_roots": [
                        {"path": "broken/src/main/java", "kind": "source", "language": "java"},
                        {"path": "broken/src/test/java", "kind": "test", "language": "java"},
                        {"path": "broken/src/extra/java", "kind": "source", "language": "java"}
                    ],
                    "compilations": [
                        {"name": "main", "source_roots": ["broken/src/main/java"], "scopes": ["compile"]},
                        {"name": "test", "source_roots": ["broken/src/test/java"], "scopes": ["test"]},
                        {"name": "extra", "source_roots": ["broken/src/extra/java"], "scopes": ["compile"]}
                    ]
                },
                {
                    "id": ":nested:sub:child",
                    "path": "nested/sub/child",
                    "source_roots": [
                        {"path": "nested/sub/child/src/jvmMain/kotlin", "kind": "source", "language": "kotlin"},
                        {"path": "nested/sub/child/src/jsMain/kotlin", "kind": "source", "language": "kotlin"}
                    ],
                    "compilations": [
                        {"name": "jvmMain", "source_roots": ["nested/sub/child/src/jvmMain/kotlin"], "scopes": ["jvmMain"]},
                        {"name": "jsMain", "source_roots": ["nested/sub/child/src/jsMain/kotlin"], "scopes": ["jsMain"]}
                    ]
                },
                {
                    "id": ":healthy",
                    "path": "healthy",
                    "source_roots": [{"path": "healthy/src/main/java", "kind": "source", "language": "java"}],
                    "compilations": [{"name": "main", "source_roots": ["healthy/src/main/java"], "scopes": ["compile"]}]
                }
            ]
        }"#,
    )
    .unwrap();

    let incomplete = model.incomplete_compilations();
    assert!(incomplete.contains(&(":broken".into(), "main".into())));
    assert!(incomplete.contains(&(":broken".into(), "test".into())));
    assert!(!incomplete.contains(&(":broken".into(), "extra".into())));
    assert!(incomplete.contains(&(":nested:sub:child".into(), "jvmMain".into())));
    assert!(!incomplete.contains(&(":nested:sub:child".into(), "jsMain".into())));
    assert!(!incomplete.contains(&(":healthy".into(), "main".into())));
}
