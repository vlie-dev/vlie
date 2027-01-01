// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A Kotlin Multiplatform metadata compilation reads the source sets of a
//! library's composite metadata archive that its platform compilations see.

use std::path::{Path, PathBuf};

/// The archives of the library the Kotlin Gradle plugin 2.4.20 published
/// from Vlie's own sources, as `tests/crates/vlie-binary-library-tests/tests/it/jar_integration.rs`
/// describes them: the composite metadata archive, whose `commonMain`
/// declares `CommonApi`, `commonFun` and `expect class Platform`, whose
/// `nonJvmMain` declares `nonJvmFun` and whose `webMain` declares `WebApi`,
/// and the js platform klib.
fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures")
        .join(name)
}

/// A project whose `commonMain` compiles against the composite archive and
/// whose `jsMain`, the default source set of the js compilation, refines it
/// and compiles against the js klib, as `vlie sync` writes it for a Gradle
/// build with the js target alone. `variants`
/// is the `kmp_variants` record of `jsMain`, `None` for a model that
/// records none.
fn project(variants: Option<serde_json::Value>) -> tempfile::TempDir {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("common")).unwrap();
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(
        root.join("common/Use.kt"),
        "import fixture.lib.CommonApi\nimport fixture.lib.Platform\nimport fixture.lib.commonFun\n\n\
         fun use() = CommonApi().greet() + Platform().name + commonFun()\n",
    )
    .unwrap();
    std::fs::write(
        root.join("common/Shared.kt"),
        "import fixture.lib.nonJvmFun\n\nfun shared() = nonJvmFun()\n",
    )
    .unwrap();
    std::fs::write(
        root.join("common/Web.kt"),
        "import fixture.lib.WebApi\n\nfun web() = WebApi()\n",
    )
    .unwrap();
    let archive = |artifact: &str, file: &str, scope: &str| {
        serde_json::json!({
            "id": format!("fixture:{artifact}:1.0"), "group": "fixture", "artifact": artifact,
            "version": "1.0", "path": fixture(file).to_string_lossy(), "scope": scope
        })
    };
    let mut js = serde_json::json!({
        "name": "jsMain", "target_platform": "js", "kmp_depends_on": ["commonMain"],
        "kmp_default_source_set": true,
        "source_roots": [], "scopes": ["jsMain"], "classpath": [{"ref": 1}]
    });
    if let Some(variants) = variants {
        js["kmp_variants"] = variants;
    }
    let model = serde_json::json!({
        "version": 3,
        "model_features": vlie_sync_dispatch::MODEL_FEATURES,
        "build_files": {},
        "build_system": "gradle",
        "jar_pool": [
            archive("kmplib", "kmplib-metadata-1.0.jar", "commonMain"),
            archive("kmplib-js", "kmplib-js-1.0.klib", "jsMain"),
        ],
        "modules": [{
            "id": ":app", "path": ".",
            "source_roots": [{"path": "common", "kind": "source", "language": "kotlin"}],
            "dependency_refs": [{"ref": 0, "scope": "commonMain"}, {"ref": 1, "scope": "jsMain"}],
            "compilations": [
                {"name": "commonMain", "target_platform": "common", "source_roots": ["common"],
                 "scopes": ["commonMain"], "classpath": [{"ref": 0}]},
                js
            ]
        }]
    });
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    tmp
}

/// The `(file, code)` of each diagnostic `vlie check` reports on `root`,
/// sorted.
fn diagnostics(root: &Path) -> Vec<(String, String)> {
    let output = crate::vlie_command()
        .args([
            "check",
            "--all",
            "--no-sync",
            "--format",
            "json",
            "--project",
            root.to_str().unwrap(),
        ])
        .env("VLIE_STORE", "0")
        .env("XDG_CACHE_HOME", root.join(".cache"))
        .output()
        .expect("failed to run vlie binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut platform = Vec::new();
    let mut found: Vec<(String, String)> = stdout
        .lines()
        .filter_map(|line| {
            let value: serde_json::Value = serde_json::from_str(line).expect("valid JSON");
            if value["code"] == "J33062" {
                platform.push(value);
                return None;
            }
            let file = value["file"].as_str().unwrap();
            let name = Path::new(file).file_name().unwrap().to_string_lossy();
            Some((
                name.into_owned(),
                value["code"].as_str().unwrap().to_owned(),
            ))
        })
        .collect();
    assert_eq!(platform.len(), 1, "{platform:?}");
    assert!(
        platform[0]["message"]
            .as_str()
            .unwrap()
            .contains("Kotlin stdlib")
    );
    found.sort();
    found
}

/// With no recorded variants, `commonMain` reads the source set every
/// published variant includes, `commonMain`, so its declarations resolve and
/// those of `nonJvmMain` and `webMain` don't, as kotlinc reports for a
/// `commonMain` that also targets jvm.
#[test]
fn a_metadata_compilation_reads_the_common_source_set_of_a_composite_archive() {
    let project = project(None);
    let unresolved = |file: &str| {
        [
            (file.to_owned(), "K03001".to_owned()),
            (file.to_owned(), "K06004".to_owned()),
        ]
    };
    let expected: Vec<(String, String)> = unresolved("Shared.kt")
        .into_iter()
        .chain(unresolved("Web.kt"))
        .collect();
    assert_eq!(diagnostics(project.path()), expected);
}

/// With `jsMain` its one platform compilation, resolving the library to
/// its js variant, `commonMain` reads every source set the js variant
/// includes, as Gradle transforms the archive for it.
#[test]
fn a_metadata_compilation_reads_the_source_sets_its_platforms_resolve() {
    let project = project(Some(serde_json::json!({
        "fixture:kmplib": ["jsApiElements-published"],
        "fixture:kmplib-js": ["jsApiElements-published"]
    })));
    assert_eq!(diagnostics(project.path()), []);
}
