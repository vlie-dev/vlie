// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for Kotlin `testData` discovery, sharding, and staging (REQ-9707).

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use vlie_core::TargetPlatform;
use vlie_fixtures::parse_kotlin_testdata;
use vlie_oracle::oracle::KotlinStdlib;
use vlie_oracle::oracle::kotlin_testdata::*;

fn fake_stdlib(dir: &Path) -> KotlinStdlib {
    KotlinStdlib {
        kotlinc: PathBuf::from("kotlinc"),
        jar: dir.join("kotlin-stdlib.jar"),
        version: "2.4.20".to_string(),
        annotations: Some(dir.join("annotations-13.0.jar")),
    }
}

#[test]
fn suite_filter_separates_pure_kotlin_from_mixed_tests() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir_all(&src).unwrap();
    fs::write(
        src.join("pure.kt"),
        "fun f(): Int = <!TYPE_MISMATCH!>\"a\"<!>\n",
    )
    .unwrap();
    fs::write(
        src.join("mixed.kt"),
        "// FILE: J.java\npublic class J {}\n// FILE: K.kt\nclass K : J()\n",
    )
    .unwrap();
    fs::write(
        src.join("js_only.kt"),
        "// TARGET_BACKEND: JS_IR\nfun js() {}\n",
    )
    .unwrap();

    let stdlib = fake_stdlib(dir.path());
    let all = stage_tests(
        std::slice::from_ref(&src),
        KotlinSuite::All,
        Shard::ALL,
        &dir.path().join("w_all"),
        &stdlib,
    )
    .unwrap();
    assert_eq!(all.tests.len(), 2);
    assert_eq!(
        all.skipped,
        BTreeMap::from([("for another platform than the JVM", 1)])
    );

    let kotlin = stage_tests(
        std::slice::from_ref(&src),
        KotlinSuite::Kotlin,
        Shard::ALL,
        &dir.path().join("w_kt"),
        &stdlib,
    )
    .unwrap();
    assert_eq!(kotlin.tests.len(), 1);
    assert_eq!(
        kotlin.skipped,
        BTreeMap::from([
            ("for another platform than the JVM", 1),
            ("outside the suite", 1)
        ])
    );
    assert!(!kotlin.tests[0].bundle.is_mixed());

    let mixed = stage_tests(
        &[src],
        KotlinSuite::Mixed,
        Shard::ALL,
        &dir.path().join("w_mx"),
        &stdlib,
    )
    .unwrap();
    assert_eq!(mixed.tests.len(), 1);
    assert_eq!(
        mixed.skipped,
        BTreeMap::from([
            ("for another platform than the JVM", 1),
            ("outside the suite", 1)
        ])
    );
    assert!(mixed.tests[0].bundle.is_mixed());
}

/// A file's name in the report is its own, so no two tests add to one
/// file's figures.
#[test]
fn inputs_of_one_name_keep_their_tests_apart() {
    let dir = tempfile::tempdir().unwrap();
    let inputs = ["x/tests", "y/tests"].map(|input| {
        let input = dir.path().join(input);
        fs::create_dir_all(&input).unwrap();
        fs::write(input.join("a.kt"), "fun f() {}\n").unwrap();
        input
    });

    let staged = stage_tests(
        &inputs,
        KotlinSuite::All,
        Shard::ALL,
        &dir.path().join("w"),
        &fake_stdlib(dir.path()),
    )
    .unwrap();

    assert_eq!(staged.tests.len(), 2);
    assert_ne!(staged.tests[0].name, staged.tests[1].name);
}

/// The shards of one suite run every matching test exactly once between
/// them, and none counts another shard's tests as skipped.
#[test]
fn shards_partition_the_matching_tests() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir_all(&src).unwrap();
    for i in 0..7 {
        fs::write(src.join(format!("t{i}.kt")), format!("fun f{i}() {{}}\n")).unwrap();
    }
    fs::write(
        src.join("js_only.kt"),
        "// TARGET_BACKEND: JS_IR\nfun js() {}\n",
    )
    .unwrap();
    let stdlib = fake_stdlib(dir.path());

    let mut seen = Vec::new();
    for k in 1..=3 {
        let shard: Shard = format!("{k}/3").parse().unwrap();
        let staged = stage_tests(
            std::slice::from_ref(&src),
            KotlinSuite::All,
            shard,
            &dir.path().join(format!("w{k}")),
            &stdlib,
        )
        .unwrap();
        assert_eq!(staged.skipped.values().sum::<usize>(), 1, "shard {shard}");
        seen.extend(
            staged
                .tests
                .into_iter()
                .map(|t| t.modules[0].files[0].0.clone()),
        );
    }
    seen.sort();
    let expected: Vec<String> = (0..7).map(|i| format!("t{i}.kt")).collect();
    assert_eq!(seen, expected);
}

#[test]
fn a_shard_is_written_k_of_n() {
    assert_eq!("2/8".parse::<Shard>().unwrap().to_string(), "2/8");
    assert_eq!("1/1".parse::<Shard>().unwrap(), Shard::ALL);
    for bad in ["0/4", "5/4", "4", "a/b", "1/0"] {
        assert!(bad.parse::<Shard>().is_err(), "{bad}");
    }
}

#[test]
fn staged_multimodule_bundle_records_deps_and_compiler_args() {
    let dir = tempfile::tempdir().unwrap();
    let raw = "\
// LANGUAGE: +ContextParameters
// LANGUAGE_VERSION: 2.2
// MODULE: lib
// FILE: Lib.kt
class Lib
// MODULE: app(lib)
// FILE: App.kt
fun use(l: Lib) = l
";
    let bundle = parse_kotlin_testdata(raw, "multi.kt");
    let staged = stage_one_bundle(
        &dir.path().join("p"),
        "multi.kt",
        bundle,
        &fake_stdlib(dir.path()),
        "",
    )
    .unwrap();
    let config = vlie_sync_dispatch::load_project_config(&staged.project_dir)
        .unwrap()
        .unwrap();
    assert_eq!(config.modules.len(), 2);
    assert_eq!(config.modules[0].id, ":lib");
    assert_eq!(config.modules[1].id, ":app");
    assert_eq!(config.modules[1].module_deps.len(), 1);
    assert_eq!(config.modules[1].module_deps[0].id, ":lib");
    let compiler = config.modules[1].compiler.as_ref().unwrap();
    assert_eq!(compiler.kotlin_language_version.as_deref(), Some("2.2"));
    assert!(
        compiler
            .kotlin_compiler_args
            .iter()
            .any(|a| a == "-XXLanguage:+ContextParameters")
    );
}

#[test]
fn staged_kmp_bundle_records_kmp_depends_on_and_builds_fragment_args() {
    let dir = tempfile::tempdir().unwrap();
    let raw = "\
// LANGUAGE: +MultiPlatformProjects
// MODULE: m1-common
// FILE: common.kt
expect class Foo
// MODULE: m2-jvm()()(m1-common)
// FILE: jvm.kt
actual class Foo
";
    let bundle = parse_kotlin_testdata(raw, "kmp.kt");
    let staged = stage_one_bundle(
        &dir.path().join("p"),
        "kmp.kt",
        bundle,
        &fake_stdlib(dir.path()),
        "",
    )
    .unwrap();

    let config = vlie_sync_dispatch::load_project_config(&staged.project_dir)
        .unwrap()
        .unwrap();
    assert_eq!(config.modules.len(), 1);
    let comps = &config.modules[0].compilations;
    assert_eq!(comps.len(), 2);
    assert_eq!(comps[0].name, "m1-common");
    assert_eq!(comps[0].target_platform, TargetPlatform::Common);
    assert!(comps[0].kmp_depends_on.is_empty());
    assert_eq!(comps[1].name, "m2-jvm");
    assert_eq!(comps[1].target_platform, TargetPlatform::Jvm);
    assert_eq!(comps[1].kmp_depends_on, vec!["m1-common"]);

    let units = runs::compilation_units(&staged.modules);
    assert_eq!(units.len(), 1);
    assert!(units[0].is_multiplatform);
    let classes = staged.project_dir.join("classes/u0");
    let args: Vec<String> =
        runs::kotlinc_args_for_unit(&staged, &units[0], &runs::PriorOutputs::default(), &classes)
            .unwrap()
            .into_iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
    let common_path = staged.modules[0].files[0].1.to_string_lossy().into_owned();
    let jvm_path = staged.modules[1].files[0].1.to_string_lossy().into_owned();
    assert!(args.contains(&"-Xmulti-platform".to_string()), "{args:?}");
    assert!(
        args.contains(&"-Xfragments=m1-common,m2-jvm".to_string()),
        "{args:?}"
    );
    assert!(
        args.contains(&"-Xfragment-refines=m2-jvm:m1-common".to_string()),
        "{args:?}"
    );
    assert!(
        args.contains(&format!("-Xfragment-sources=m1-common:{common_path}")),
        "{args:?}"
    );
    assert!(
        args.contains(&format!("-Xfragment-sources=m2-jvm:{jvm_path}")),
        "{args:?}"
    );
    assert!(args.contains(&common_path), "{args:?}");
    assert!(args.contains(&jvm_path), "{args:?}");
}

#[test]
fn staged_friend_bundle_records_friend_compilations_and_skips_non_jvm_kmp() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir_all(&src).unwrap();
    fs::write(
        src.join("friends.kt"),
        "// MODULE: m1\n// FILE: a.kt\ninternal class A\n// MODULE: m2()(m1)\n// FILE: b.kt\nfun f(a: A) = a\n",
    )
    .unwrap();
    fs::write(
        src.join("js_kmp.kt"),
        "// MODULE: m1-common\nexpect class A\n// MODULE: m2-js()()(m1-common)\nactual class A\n",
    )
    .unwrap();

    let staged = stage_tests(
        &[src],
        KotlinSuite::All,
        Shard::ALL,
        &dir.path().join("w"),
        &fake_stdlib(dir.path()),
    )
    .unwrap();
    assert_eq!(staged.tests.len(), 1);
    assert_eq!(staged.skipped.values().sum::<usize>(), 1);

    let config = vlie_sync_dispatch::load_project_config(&staged.tests[0].project_dir)
        .unwrap()
        .unwrap();
    assert_eq!(config.modules.len(), 1);
    let comps = &config.modules[0].compilations;
    assert_eq!(comps.len(), 2);
    assert_eq!(comps[1].name, "m2");
    assert_eq!(comps[1].depends_on, vec!["m1"]);
    assert_eq!(comps[1].friend_compilations, vec!["m1"]);
    assert!(comps[1].kmp_depends_on.is_empty());
}

#[test]
fn named_subjects_partition_the_matching_fixtures_without_renaming_them() {
    let scratch = tempfile::tempdir().unwrap();
    let inputs = ["tests", "testsWithStdLib", "testsWithJvmBackend"].map(|root| {
        let root = scratch.path().join(root);
        for folder in ["annotations", "resolve"] {
            let path = root.join(folder);
            fs::create_dir_all(&path).unwrap();
            fs::write(path.join("pure.kt"), "fun f() = 0\n").unwrap();
            fs::write(
                path.join("mixed.kt"),
                "// FILE: J.java\npublic class J {}\n// FILE: K.kt\nclass K : J()\n",
            )
            .unwrap();
            fs::write(
                path.join("js.kt"),
                "// TARGET_BACKEND: JS_IR\nfun js() {}\n",
            )
            .unwrap();
        }
        root
    });
    let stdlib = fake_stdlib(scratch.path());
    let whole = stage_tests(
        &inputs,
        KotlinSuite::All,
        Shard::ALL,
        &scratch.path().join("whole"),
        &stdlib,
    )
    .unwrap();
    let expected: std::collections::BTreeSet<_> =
        whole.tests.into_iter().map(|test| test.name).collect();
    assert_eq!(expected.len(), 12);
    let out = scratch.path().join("plan");
    let plan = subjects::plan(&inputs, &out).unwrap();
    assert_eq!(plan.iter().filter(|part| part.suite == "mixed").count(), 2);
    let mut seen = std::collections::BTreeSet::new();
    for part in plan {
        assert!(part.name.contains("tests"));
        assert!(part.name.contains("resolve") || part.name.contains("annotations"));
        assert_eq!(part.shard, "1/1");
        let selection = subjects::read_selection(&out.join(part.only)).unwrap();
        let suite = if part.suite == "mixed" {
            KotlinSuite::Mixed
        } else {
            KotlinSuite::Kotlin
        };
        let staged = stage_selection(
            &inputs,
            Selection {
                suite,
                shard: Shard::ALL,
                only: Some(&selection),
            },
            &scratch.path().join(part.tag),
            &stdlib,
        )
        .unwrap();
        let actual: std::collections::BTreeSet<_> =
            staged.tests.iter().map(|test| test.name.clone()).collect();
        assert_eq!(actual, selection);
        for name in actual {
            assert!(seen.insert(name), "fixture appeared in two subjects");
        }
    }
    assert_eq!(seen, expected);
    let stale = std::collections::BTreeSet::from(["tests/missing.kt".to_owned()]);
    assert!(
        stage_selection(
            &inputs,
            Selection {
                suite: KotlinSuite::Kotlin,
                shard: Shard::ALL,
                only: Some(&stale)
            },
            &scratch.path().join("stale"),
            &stdlib
        )
        .is_err()
    );
}
